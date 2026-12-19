//! Limit offsetu rdzenia kart RTX 50 zapisany w rejestrze sterownika.
//!
//! Sterownik NVIDIA przy starcie karty wczytuje wartość `romOverride00`
//! z klucza karty i nakłada ją jako łatkę na obraz BIOS-u w pamięci
//! (BIOS w karcie się nie zmienia). Format łatki:
//! `[wersja BIOS-u, 5 B][adres u32 LE][długość u8][dane]...`.
//!
//! Program zmienia wyłącznie maksymalny offset rdzenia i tylko dla BIOS-ów,
//! których adres tego pola został sprawdzony na prawdziwym obrazie BIOS-u
//! (tabela [`KNOWN`]). Inne łatki w tej wartości (np. zapisane przez inne
//! narzędzie) zostają nietknięte.

/// Nazwa wartości w kluczu karty.
pub const VALUE: &str = "romOverride00";
/// Zwykły maksymalny offset rdzenia (MHz).
pub const STOCK_MHZ: i32 = 1000;
/// Najwyższa wartość dostępna w programie (MHz).
pub const MAX_MHZ: i32 = 1500;

/// BIOS z potwierdzonym adresem pola „maksymalny offset rdzenia”
/// (int16 LE, MHz) w tabeli zakresów zegarów.
pub struct KnownBios {
    pub version: [u8; 5],
    pub core_max_addr: u32,
    pub name: &'static str,
}

/// RTX 5070 (MSI, 10de:2f04) z BIOS-em 98.05.4A.00.11: tabela zakresów
/// zegarów pod 0x59C6D (min, max), obraz od 0x35C00 w pełnym zrzucie.
pub const KNOWN: &[KnownBios] = &[KnownBios {
    version: [0x98, 0x05, 0x4A, 0x00, 0x11],
    core_max_addr: 0x59C6F,
    name: "RTX 5070 · 98.05.4A.00.11",
}];

#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    pub addr: u32,
    pub data: Vec<u8>,
}

/// Rozkłada wartość rejestru na wersję BIOS-u i łatki.
/// `None`, gdy dane nie układają się dokładnie w ten format.
pub fn parse(raw: &[u8]) -> Option<([u8; 5], Vec<Patch>)> {
    let version: [u8; 5] = raw.get(..5)?.try_into().ok()?;
    let mut rest = &raw[5..];
    let mut patches = Vec::new();
    while !rest.is_empty() {
        let addr = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?);
        let len = *rest.get(4)? as usize;
        if len == 0 {
            return None;
        }
        let data = rest.get(5..5 + len)?.to_vec();
        patches.push(Patch { addr, data });
        rest = &rest[5 + len..];
    }
    Some((version, patches))
}

pub fn build(version: [u8; 5], patches: &[Patch]) -> Vec<u8> {
    let mut out = version.to_vec();
    for p in patches {
        out.extend_from_slice(&p.addr.to_le_bytes());
        out.push(p.data.len() as u8);
        out.extend_from_slice(&p.data);
    }
    out
}

/// „Version98.5.4a.0.11” (HardwareInformation.BiosString) → 98 05 4A 00 11.
pub fn parse_bios_string(s: &str) -> Option<[u8; 5]> {
    let s = s.trim().trim_start_matches("Version").trim();
    let parts: Vec<u8> = s.split('.').map(|p| u8::from_str_radix(p, 16).ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

/// Nowa zawartość wartości po ustawieniu limitu `mhz`. `None` = usunąć
/// wartość (nie zostaje żadna łatka). Inne łatki zostają bez zmian.
pub fn with_limit(version: [u8; 5], existing: &[Patch], bios: &KnownBios, mhz: i32) -> Option<Vec<u8>> {
    let mut patches: Vec<Patch> = existing.iter().filter(|p| p.addr != bios.core_max_addr).cloned().collect();
    if mhz != STOCK_MHZ {
        patches.push(Patch { addr: bios.core_max_addr, data: (mhz as i16).to_le_bytes().to_vec() });
        patches.sort_by_key(|p| p.addr);
    }
    (!patches.is_empty()).then(|| build(version, &patches))
}

/// Limit zapisany w łatkach dla tego BIOS-u (MHz), jeśli jest.
pub fn limit_in(patches: &[Patch], bios: &KnownBios) -> Option<i32> {
    patches
        .iter()
        .find(|p| p.addr == bios.core_max_addr && p.data.len() == 2)
        .map(|p| i16::from_le_bytes([p.data[0], p.data[1]]) as i32)
}

/// Stan na tym komputerze.
#[derive(Clone)]
pub enum Status {
    /// Można zmieniać. `saved` - limit w rejestrze (zwykły, gdy brak łatki).
    Ready { key: String, bios: &'static KnownBios, saved: i32, other_patches: usize },
    /// Nie można: powód dla użytkownika.
    Unsupported(String),
}

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::i18n::tr;
    use crate::tune::reg;

    const CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

    fn text(path: &str, name: &str) -> Option<String> {
        let b = reg::get_bytes(reg::HKLM, path, name)?;
        let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        Some(String::from_utf16_lossy(&w))
    }

    /// Klucz pierwszej karty NVIDIA w rejestrze sterowników.
    fn nvidia_key() -> Option<(String, String)> {
        reg::subkeys(reg::HKLM, CLASS).into_iter().filter(|k| k.len() == 4 && k.chars().all(|c| c.is_ascii_digit())).find_map(|k| {
            let path = format!(r"{CLASS}\{k}");
            let id = text(&path, "MatchingDeviceId")?.to_ascii_lowercase();
            id.contains("ven_10de").then(|| (path.clone(), text(&path, "HardwareInformation.BiosString").unwrap_or_default()))
        })
    }

    pub fn status() -> Status {
        let Some((key, bios_string)) = nvidia_key() else {
            return Status::Unsupported(tr("Nie znaleziono karty NVIDIA w rejestrze sterowników.", "No NVIDIA card found in the driver registry.").into());
        };
        let Some(version) = parse_bios_string(&bios_string) else {
            return Status::Unsupported(crate::trf!("Nie da się odczytać wersji BIOS-u karty ({bios_string}).", "Cannot read the card's BIOS version ({bios_string})."));
        };
        let Some(bios) = KNOWN.iter().find(|b| b.version == version) else {
            return Status::Unsupported(crate::trf!(
                "BIOS karty {:02X}.{:02X}.{:02X}.{:02X}.{:02X} nie jest sprawdzony. Program zmienia limit tylko dla BIOS-ów, których adres pola został potwierdzony.",
                "The card's BIOS {:02X}.{:02X}.{:02X}.{:02X}.{:02X} is not verified. The program changes the limit only for BIOSes whose field address has been confirmed.",
                version[0], version[1], version[2], version[3], version[4]
            ));
        };
        let (saved, other_patches) = match reg::get_bytes(reg::HKLM, &key, VALUE) {
            None => (STOCK_MHZ, 0),
            Some(raw) => match parse(&raw) {
                Some((v, p)) if v == version => (limit_in(&p, bios).unwrap_or(STOCK_MHZ), p.iter().filter(|x| x.addr != bios.core_max_addr).count()),
                Some(_) => return Status::Unsupported(tr("W rejestrze jest łatka dla innej wersji BIOS-u. Usuń ją narzędziem, które ją zapisało.", "The registry holds a patch for a different BIOS version. Remove it with the tool that saved it.").into()),
                None => return Status::Unsupported(tr("W rejestrze jest łatka BIOS-u w nieznanym formacie. Program jej nie zmienia.", "The registry holds a BIOS patch in an unknown format. The program does not change it.").into()),
            },
        };
        Status::Ready { key, bios, saved, other_patches }
    }

    /// Zapisuje limit `mhz`. Przy pierwszej zmianie zostawia kopię
    /// poprzedniej wartości w `rom-override-backup.json` obok programu.
    pub fn apply(mhz: i32) -> Result<(), String> {
        if !(STOCK_MHZ..=MAX_MHZ).contains(&mhz) {
            return Err(crate::trf!("Limit poza zakresem {STOCK_MHZ}–{MAX_MHZ} MHz.", "Limit outside {STOCK_MHZ}–{MAX_MHZ} MHz."));
        }
        let Status::Ready { key, bios, .. } = status() else {
            return Err(tr("Ta karta nie jest obsługiwana.", "This card is not supported.").into());
        };
        let raw = reg::get_bytes(reg::HKLM, &key, VALUE);
        let (version, patches) = match &raw {
            Some(r) => parse(r).ok_or_else(|| tr("Nieznany format łatki.", "Unknown patch format.").to_string())?,
            None => (bios.version, Vec::new()),
        };
        if let Some(path) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("rom-override-backup.json"))) {
            if !path.exists() {
                let backup = serde_json::json!({ "key": key, "value": VALUE, "original": raw });
                let _ = std::fs::write(&path, serde_json::to_string_pretty(&backup).unwrap_or_default());
            }
        }
        let new = with_limit(version, &patches, bios, mhz);
        reg::set_binary(reg::HKLM, &key, VALUE, new.as_deref())
    }

    /// Reset sterownika karty, żeby wczytał limit z rejestru. Reset odłącza
    /// kartę od działających programów (także od okna Tune Center), więc
    /// skrypt w tle czeka, aż program się zamknie, restartuje kartę NVIDIA
    /// (`pnputil /restart-device`) i uruchamia program ponownie.
    /// Po `Ok` program powinien się zamknąć zwykłą drogą.
    pub fn reset_driver_and_restart() -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let script = format!(
            "$ErrorActionPreference = 'SilentlyContinue'\r\n\
             for ($i = 0; $i -lt 40 -and (Get-Process -Id {pid}); $i++) {{ Start-Sleep -Milliseconds 500 }}\r\n\
             $d = Get-PnpDevice -Class Display -PresentOnly | Where-Object {{ $_.InstanceId -like 'PCI\\VEN_10DE*' }} | Select-Object -First 1\r\n\
             if ($d) {{ pnputil /restart-device \"$($d.InstanceId)\" | Out-Null }}\r\n\
             Start-Sleep -Seconds 6\r\n\
             Start-Process -FilePath '{exe}'\r\n\
             Remove-Item -LiteralPath $PSCommandPath\r\n",
            pid = std::process::id(),
            exe = exe.display().to_string().replace('\'', "''"),
        );
        let path = std::env::temp_dir().join("tunecenter-gpu-reset.ps1");
        std::fs::write(&path, script).map_err(|e| e.to_string())?;
        let spawn = |flags: u32| {
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"])
                .arg(&path)
                .creation_flags(flags)
                .spawn()
        };
        // CREATE_NO_WINDOW, najpierw z wyjściem z zadania (BREAKAWAY_FROM_JOB),
        // żeby skrypt przeżył zamknięcie programu uruchomionego z Harmonogramu.
        spawn(0x0800_0000 | 0x0100_0000).or_else(|_| spawn(0x0800_0000)).map(|_| ()).map_err(|e| {
            crate::trf!("nie udało się uruchomić resetu ({e})", "could not start the reset ({e})")
        })
    }
}

#[cfg(windows)]
pub use sys::{apply, reset_driver_and_restart, status};

#[cfg(not(windows))]
pub fn reset_driver_and_restart() -> Result<(), String> {
    Err(String::new())
}

#[cfg(not(windows))]
pub fn status() -> Status {
    Status::Unsupported(String::new())
}
#[cfg(not(windows))]
pub fn apply(_mhz: i32) -> Result<(), String> {
    Err(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wartość zapisana przez mVolt+ na RTX 5070 (limit +1200).
    const MVOLT: [u8; 12] = [0x98, 0x05, 0x4A, 0x00, 0x11, 0x6F, 0x9C, 0x05, 0x00, 0x02, 0xB0, 0x04];

    #[test]
    fn reads_mvolt_patch() {
        let (v, p) = parse(&MVOLT).unwrap();
        assert_eq!(v, KNOWN[0].version);
        assert_eq!(p, vec![Patch { addr: 0x59C6F, data: vec![0xB0, 0x04] }]);
        assert_eq!(limit_in(&p, &KNOWN[0]), Some(1200));
        assert_eq!(build(v, &p), MVOLT.to_vec());
    }

    #[test]
    fn rejects_malformed() {
        assert!(parse(&MVOLT[..11]).is_none());
        assert!(parse(&[0x98, 0x05]).is_none());
        let mut zero_len = MVOLT.to_vec();
        zero_len[9] = 0;
        assert!(parse(&zero_len).is_none());
    }

    #[test]
    fn changes_only_core_limit() {
        let other = Patch { addr: 0x1000, data: vec![1, 2, 3] };
        let core = Patch { addr: 0x59C6F, data: vec![0xB0, 0x04] };
        let v = KNOWN[0].version;
        // 1200 -> 1300, inna łatka zostaje.
        let out = with_limit(v, &[other.clone(), core.clone()], &KNOWN[0], 1300).unwrap();
        let (_, p) = parse(&out).unwrap();
        assert_eq!(p, vec![other.clone(), Patch { addr: 0x59C6F, data: 1300i16.to_le_bytes().to_vec() }]);
        // Powrót do 1000 usuwa tylko łatkę rdzenia.
        let out = with_limit(v, &[other.clone(), core.clone()], &KNOWN[0], STOCK_MHZ).unwrap();
        assert_eq!(parse(&out).unwrap().1, vec![other]);
        // Bez innych łatek - wartość do usunięcia.
        assert_eq!(with_limit(v, &[core], &KNOWN[0], STOCK_MHZ), None);
        // Od zera - ten sam zapis co mVolt+.
        assert_eq!(with_limit(v, &[], &KNOWN[0], 1200).unwrap(), MVOLT.to_vec());
    }

    #[test]
    fn bios_string() {
        assert_eq!(parse_bios_string("Version98.5.4a.0.11"), Some([0x98, 0x05, 0x4A, 0x00, 0x11]));
        assert_eq!(parse_bios_string("98.05.4A.00.11"), Some([0x98, 0x05, 0x4A, 0x00, 0x11]));
        assert_eq!(parse_bios_string("Version98.5.4a"), None);
        assert_eq!(parse_bios_string(""), None);
    }
}
