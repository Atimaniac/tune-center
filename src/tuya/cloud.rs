//! Chmura Tuya (OpenAPI) - tylko przy parowaniu: lista urządzeń konta,
//! klucz lokalny urządzenia (bramki), numer podurządzenia za bramką i opis
//! punktów danych (DP). Zapytania wykonuje `curl.exe`; nagłówki z podpisem i
//! tokenem idą przez standardowe wejście, nie w wierszu polecenia.

use super::crypto;

/// Centra danych Tuya: adres i nazwa (pl, en).
pub const REGIONS: [(&str, &str, &str); 5] = [
    ("https://openapi.tuyaeu.com", "Europa Środkowa", "Central Europe"),
    ("https://openapi-weaz.tuyaeu.com", "Europa Zachodnia", "Western Europe"),
    ("https://openapi.tuyaus.com", "Ameryka Zachodnia", "Western America"),
    ("https://openapi-ueaz.tuyaus.com", "Ameryka Wschodnia", "Eastern America"),
    ("https://openapi.tuyain.com", "Indie", "India"),
];

/// Gniazdko (albo inny miernik) z konta.
#[derive(Clone, Debug, Default)]
pub struct Plug {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub power_w: Option<f32>,
    /// Urządzenie, z którym łączy się program: bramka albo samo gniazdko.
    pub host_id: String,
    pub host_name: String,
    pub local_key: String,
    /// Numer podurządzenia za bramką (`cid`); `None` - gniazdko Wi-Fi.
    pub cid: Option<String>,
    pub zigbee: bool,
    /// Numery DP i skale: moc, napięcie, prąd, licznik energii.
    pub dps: super::store::Dps,
}

struct Client {
    base: String,
    id: String,
    secret: String,
    token: String,
}

impl Client {
    fn get(&self, path: &str) -> Result<serde_json::Value, String> {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis().to_string();
        let empty = crypto::hex(&crypto::sha256(b""));
        let text = format!("{}{}{}GET\n{}\n\n{}", self.id, self.token, t, empty, path);
        let sign = crypto::hex(&crypto::hmac_sha256(self.secret.as_bytes(), text.as_bytes())).to_uppercase();
        let mut config = format!(
            "url = \"{}{}\"\nsilent\nshow-error\nmax-time = 20\nheader = \"client_id: {}\"\nheader = \"sign: {}\"\nheader = \"t: {}\"\nheader = \"sign_method: HMAC-SHA256\"\n",
            self.base, path, self.id, sign, t
        );
        if !self.token.is_empty() {
            config += &format!("header = \"access_token: {}\"\n", self.token);
        }
        let mut child = crate::update::curl()
            .args(["-K", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| crate::trf!("nie udało się uruchomić curl ({e})", "could not run curl ({e})"))?;
        {
            use std::io::Write;
            let mut stdin = child.stdin.take().ok_or("curl stdin")?;
            stdin.write_all(config.as_bytes()).map_err(|e| e.to_string())?;
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(crate::trf!(
                "brak połączenia z chmurą Tuya: {}",
                "no connection to the Tuya cloud: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
        if v["success"].as_bool() != Some(true) {
            return Err(explain(v["code"].as_i64().unwrap_or(0), v["msg"].as_str().unwrap_or("")));
        }
        Ok(v["result"].clone())
    }
}

/// Czytelny opis najczęstszych błędów chmury.
fn explain(code: i64, msg: &str) -> String {
    match code {
        1004 => crate::i18n::tr("Zły Access Secret (podpis się nie zgadza).", "Wrong Access Secret (the signature does not match).").into(),
        1005 | 2009 => crate::i18n::tr("Zły Access ID.", "Wrong Access ID.").into(),
        1106 | 1100 | 28841105 => crate::i18n::tr(
            "Brak uprawnień: w projekcie na iot.tuya.com włącz usługę „IoT Core” i połącz konto aplikacji (Devices > Link App Account).",
            "No permission: in the iot.tuya.com project enable the \"IoT Core\" service and link the app account (Devices > Link App Account).",
        )
        .into(),
        2406 => crate::i18n::tr("Inne centrum danych: wybierz to, w którym jest konto aplikacji.", "Different data center: choose the one where the app account is.").into(),
        _ => crate::trf!("Chmura Tuya odmówiła: {code} {msg}", "The Tuya cloud refused: {code} {msg}"),
    }
}

/// Numery DP i skale z modelu urządzenia; brak modelu - typowe numery gniazdek.
fn dps_of(c: &Client, id: &str) -> super::store::Dps {
    let mut d = super::store::Dps::default();
    if let Ok(r) = c.get(&format!("/v2.0/cloud/thing/{id}/model")) {
        let model: serde_json::Value = r["model"].as_str().and_then(|m| serde_json::from_str(m).ok()).unwrap_or_default();
        for svc in model["services"].as_array().into_iter().flatten() {
            for p in svc["properties"].as_array().into_iter().flatten() {
                let (Some(code), Some(dp)) = (p["code"].as_str(), p["abilityId"].as_u64()) else { continue };
                let scale = p["typeSpec"]["scale"].as_i64().unwrap_or(0) as i32;
                let unit = p["typeSpec"]["unit"].as_str().unwrap_or("").to_ascii_lowercase();
                let slot = (dp as u32, scale);
                match code {
                    "cur_power" | "power" => d.power = Some(slot),
                    "cur_voltage" | "voltage" => d.voltage = Some(slot),
                    "cur_current" | "current" => d.current = Some((slot.0, if unit == "ma" { slot.1 + 3 } else { slot.1 })),
                    "add_ele" | "total_ele" | "total_forward_energy" => d.energy = Some(slot),
                    _ => {}
                }
            }
        }
    }
    if d.power.is_none() {
        d = super::store::Dps::default_plug();
    }
    d
}

/// Mierniki z konta (urządzenia z odczytem mocy) wraz z danymi do połączenia.
pub fn plugs(region: &str, id: &str, secret: &str) -> Result<Vec<Plug>, String> {
    let mut c = Client { base: region.trim_end_matches('/').to_owned(), id: id.trim().to_owned(), secret: secret.trim().to_owned(), token: String::new() };
    let tok = c.get("/v1.0/token?grant_type=1")?;
    c.token = tok["access_token"].as_str().ok_or("brak tokenu")?.to_owned();
    let list = c.get("/v1.0/iot-01/associated-users/devices?size=100")?;
    let devices: Vec<serde_json::Value> = list["devices"].as_array().cloned().unwrap_or_default();
    if devices.is_empty() {
        return Err(crate::i18n::tr(
            "Na koncie nie ma urządzeń: połącz konto aplikacji w projekcie (Devices > Link App Account) i wybierz właściwe centrum danych.",
            "There are no devices on the account: link the app account in the project (Devices > Link App Account) and choose the right data center.",
        )
        .into());
    }
    let power_codes = ["cur_power", "power", "active_power", "phase_a"];
    let mut out = Vec::new();
    let gateways: Vec<&serde_json::Value> = devices.iter().filter(|d| d["sub"].as_bool() != Some(true)).collect();
    for d in &devices {
        let status = d["status"].as_array().cloned().unwrap_or_default();
        let Some(p) = status.iter().find(|s| s["code"].as_str().is_some_and(|c| power_codes.contains(&c))) else { continue };
        let id = d["id"].as_str().unwrap_or_default().to_owned();
        let mut plug = Plug {
            id: id.clone(),
            name: d["name"].as_str().unwrap_or_default().trim().to_owned(),
            online: d["online"].as_bool().unwrap_or(false),
            host_id: id.clone(),
            host_name: d["name"].as_str().unwrap_or_default().trim().to_owned(),
            local_key: d["local_key"].as_str().unwrap_or_default().to_owned(),
            ..Default::default()
        };
        plug.dps = dps_of(&c, &id);
        plug.power_w = p["value"].as_f64().map(|v| (v / 10f64.powi(plug.dps.power.map_or(1, |s| s.1))) as f32);
        if d["sub"].as_bool() == Some(true) {
            plug.zigbee = true;
            for g in &gateways {
                let gid = g["id"].as_str().unwrap_or_default();
                if let Ok(subs) = c.get(&format!("/v1.0/devices/{gid}/sub-devices")) {
                    if let Some(s) = subs.as_array().into_iter().flatten().find(|s| s["id"].as_str() == Some(&id)) {
                        plug.host_id = gid.to_owned();
                        plug.host_name = g["name"].as_str().unwrap_or_default().trim().to_owned();
                        plug.local_key = g["local_key"].as_str().unwrap_or_default().to_owned();
                        plug.cid = s["node_id"].as_str().map(str::to_owned);
                        break;
                    }
                }
            }
        }
        out.push(plug);
    }
    if out.is_empty() {
        return Err(crate::i18n::tr("Na koncie nie ma gniazdka z pomiarem mocy.", "There is no plug with power metering on the account.").into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn errors_are_explained() {
        assert!(super::explain(1004, "sign invalid").contains("Secret"));
        assert!(super::explain(42, "x").contains("42"));
    }
}
