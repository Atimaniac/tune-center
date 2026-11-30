//! Ustawienia programu w pliku `tunecache-config.json` obok programu.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::sys::GIB;

const FILE: &str = "tunecache-config.json";
/// Mapa odczytów (poznane dane) - osobny plik, bywa duży.
const STATE_FILE: &str = "tunecache-state.json";

/// Odstępy odświeżania do wyboru (minuty).
pub const INTERVALS: [u32; 5] = [2, 5, 10, 15, 30];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    /// "pl" albo "en"; `None` - jak w Tune Center albo w instalatorze.
    pub language: Option<String>,
    /// Limit danych w pamięci w GB; 0 - automatycznie (ćwierć pamięci RAM).
    pub limit_gb: u32,
    /// Co ile minut dane są odświeżane w pamięci.
    pub interval_min: u32,
    /// Opóźnienie pierwszego wczytania po starcie z systemem (sekundy).
    pub delay_s: u32,
    /// Litery dysków wyłączonych z obserwacji ("D:").
    pub volumes_off: Vec<String>,
    /// Foldery wyłączone z obserwacji.
    pub excluded: Vec<String>,
    pub paused: bool,
    /// Minimalizowanie do zasobnika systemowego.
    pub tray: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: None,
            limit_gb: 0,
            interval_min: 5,
            delay_s: 60,
            volumes_off: Vec::new(),
            excluded: Vec::new(),
            paused: false,
            tray: true,
        }
    }
}

fn dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

pub fn state_path() -> PathBuf {
    dir().unwrap_or_default().join(STATE_FILE)
}

/// Największy limit do ustawienia: pamięć RAM bez 4 GB dla systemu.
pub fn max_limit_gb(ram_total: u64) -> u32 {
    ((ram_total / GIB).saturating_sub(4)).max(1) as u32
}

impl Config {
    pub fn load() -> Self {
        let mut cfg: Config = dir()
            .and_then(|d| std::fs::read_to_string(d.join(FILE)).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        if !INTERVALS.contains(&cfg.interval_min) {
            cfg.interval_min = 5;
        }
        cfg.delay_s = cfg.delay_s.min(600);
        cfg
    }

    pub fn save(&self) {
        if let (Some(d), Ok(text)) = (dir(), serde_json::to_string_pretty(self)) {
            let _ = std::fs::write(d.join(FILE), text);
        }
    }

    /// Język: z ustawień, a bez nich - jak w Tune Center z tego samego
    /// folderu albo wybrany w instalatorze.
    pub fn english(&self) -> bool {
        if let Some(l) = self.language.as_deref() {
            return l == "en";
        }
        let Some(d) = dir() else { return false };
        let from_center = std::fs::read_to_string(d.join("tunecenter-config.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| v.get("language").and_then(|l| l.as_str().map(|l| l == "en")));
        from_center.unwrap_or_else(|| {
            std::fs::read_to_string(d.join("default-language.txt")).is_ok_and(|t| t.trim().eq_ignore_ascii_case("en"))
        })
    }

    /// Limit danych w pamięci w bajtach dla komputera z `ram_total` pamięci.
    pub fn limit_bytes(&self, ram_total: u64) -> u64 {
        let gb = match self.limit_gb {
            0 => (ram_total / GIB / 4).max(1) as u32,
            n => n.min(max_limit_gb(ram_total)),
        };
        gb as u64 * GIB
    }

    pub fn volume_on(&self, letter: &str) -> bool {
        !self.volumes_off.iter().any(|l| l.eq_ignore_ascii_case(letter))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits() {
        let mut c = Config::default();
        // Automatycznie: ćwierć pamięci.
        assert_eq!(c.limit_bytes(32 * GIB), 8 * GIB);
        assert_eq!(c.limit_bytes(2 * GIB), GIB);
        c.limit_gb = 12;
        assert_eq!(c.limit_bytes(32 * GIB), 12 * GIB);
        // Więcej niż pamięć bez 4 GB się nie da.
        c.limit_gb = 64;
        assert_eq!(c.limit_bytes(32 * GIB), 28 * GIB);
        assert_eq!(max_limit_gb(4 * GIB), 1);
    }

    #[test]
    fn volumes_and_defaults() {
        let c: Config = serde_json::from_str(r#"{"volumes_off":["d:"],"limit_gb":6}"#).unwrap();
        assert!(!c.volume_on("D:"));
        assert!(c.volume_on("C:"));
        assert_eq!((c.limit_gb, c.interval_min, c.tray), (6, 5, true));
    }
}
