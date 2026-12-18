//! Zapis sparowanego gniazdka (`tuya.json` obok programu). Klucz lokalny
//! oraz Access ID i Secret są zaszyfrowane dla bieżącego konta Windows
//! (DPAPI) - plik skopiowany na inny komputer albo konto jest bezużyteczny.

use serde::{Deserialize, Serialize};

use super::crypto;

const FILE: &str = "tuya.json";

/// Numer DP i skala (wartość / 10^skala) dla odczytów gniazdka.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Dps {
    pub power: Option<(u32, i32)>,
    pub voltage: Option<(u32, i32)>,
    /// Prąd w amperach (skala uwzględnia mA).
    pub current: Option<(u32, i32)>,
    /// Licznik energii w kWh.
    pub energy: Option<(u32, i32)>,
}

impl Dps {
    /// Typowe gniazdka Tuya: 19 moc (0,1 W), 20 napięcie (0,1 V), 18 prąd
    /// (mA), 17 licznik (0,001 kWh).
    pub fn default_plug() -> Self {
        Self { power: Some((19, 1)), voltage: Some((20, 1)), current: Some((18, 3)), energy: Some((17, 3)) }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Paired {
    pub plug_id: String,
    pub plug_name: String,
    /// Urządzenie, z którym łączy się program (bramka albo gniazdko Wi-Fi).
    pub host_id: String,
    pub host_name: String,
    /// Ostatni znany adres w sieci (odświeżany z rozgłoszeń).
    pub host_ip: String,
    #[serde(default = "v33")]
    pub version: String,
    pub cid: Option<String>,
    pub zigbee: bool,
    pub dps: Dps,
    /// Klucz lokalny (DPAPI, szesnastkowo).
    pub key: String,
    /// Klucze chmury do ponownego pobrania listy (DPAPI).
    #[serde(default)]
    pub cloud_id: String,
    #[serde(default)]
    pub cloud_secret: String,
    #[serde(default)]
    pub region: String,
}

fn v33() -> String {
    "3.3".to_owned()
}

impl Paired {
    pub fn local_key(&self) -> Result<String, String> {
        crypto::unseal(&self.key)
    }

    /// Zapisane klucze chmury: (region, id, secret).
    pub fn cloud(&self) -> Option<(String, String, String)> {
        Some((self.region.clone(), crypto::unseal(&self.cloud_id).ok()?, crypto::unseal(&self.cloud_secret).ok()?))
    }
}

fn path() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.join(FILE))
}

pub fn load() -> Option<Paired> {
    serde_json::from_str(&std::fs::read_to_string(path()?).ok()?).ok()
}

pub fn save(p: &Paired) -> Result<(), String> {
    let path = path().ok_or("brak folderu programu")?;
    let text = serde_json::to_string_pretty(p).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

pub fn remove() {
    if let Some(p) = path() {
        let _ = std::fs::remove_file(p);
    }
}

/// Parowanie z wybranego gniazdka i kluczy chmury.
pub fn from_plug(plug: &super::cloud::Plug, ip: &str, version: &str, region: &str, id: &str, secret: &str) -> Result<Paired, String> {
    Ok(Paired {
        plug_id: plug.id.clone(),
        plug_name: plug.name.clone(),
        host_id: plug.host_id.clone(),
        host_name: plug.host_name.clone(),
        host_ip: ip.to_owned(),
        version: version.to_owned(),
        cid: plug.cid.clone(),
        zigbee: plug.zigbee,
        dps: plug.dps,
        key: crypto::seal(&plug.local_key)?,
        cloud_id: crypto::seal(id.trim())?,
        cloud_secret: crypto::seal(secret.trim())?,
        region: region.to_owned(),
    })
}
