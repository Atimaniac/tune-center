//! Hotspot i temperatury układów pamięci kart Nvidia, czytane prosto z
//! rejestrów karty przez sterownik PawnIO i oficjalny moduł `Nvidia.bin`
//! (github.com/namazso/PawnIO.Modules, LGPL-2.1, autorzy CapFrameX i
//! Blacktempel). Sterownik Nvidii nie podaje hotspotu kart RTX 50 w swoim API,
//! a temperatury pamięci tych kart nie podaje NVML.
//!
//! Moduł tylko czyta: hotspot z rejestrów termicznych układów GB202-GB207
//! (RTX 50), temperatury pamięci z układów RTX 30, 40 i 50. Sam sprawdza,
//! czy karta pod podanym adresem PCI jest kartą Nvidia tej generacji.

use std::path::PathBuf;

use crate::cpu::pawnio::{NamedLock, PawnIo};

/// Brak odczytu danego układu pamięci (INT32_MIN w module).
const UNAVAILABLE: i64 = i32::MIN as i64;
/// STATUS_NOT_SUPPORTED - karta nie ma tego czujnika (np. hotspot przed RTX 50).
const NOT_SUPPORTED: &str = "0xC00000BB";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Temps {
    pub hotspot_c: Option<f32>,
    /// Najcieplejszy układ pamięci.
    pub mem_c: Option<f32>,
}

pub struct NvThermal {
    io: PawnIo,
    hotspot: bool,
    memory: bool,
}

fn module() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join("modules").join("Nvidia.bin"))
}

impl NvThermal {
    pub fn open() -> Result<Self, String> {
        let path = module().ok_or_else(|| "Nvidia.bin".to_string())?;
        Ok(Self { io: PawnIo::open(&path)?, hotspot: true, memory: true })
    }

    /// `false`, gdy karta nie ma żadnego z czujników - nie ma po co pytać dalej.
    pub fn useful(&self) -> bool {
        self.hotspot || self.memory
    }

    /// Odczyt karty pod adresem PCI `bus:device.function`.
    pub fn read(&mut self, bus: u32, device: u32, function: u32) -> Temps {
        let mut t = Temps::default();
        // Ta sama blokada co w innych programach czytających PCI (HWiNFO,
        // LibreHardwareMonitor). Krótko: przy zajętej pomijamy jeden odczyt.
        let Ok(_lock) = NamedLock::acquire("Global\\Access_PCI", 50) else { return t };
        let input = [bus as u64, device as u64, function as u64];
        if self.hotspot {
            let mut out = [0u64; 6];
            match self.io.call(b"ioctl_read_thermal_registers\0", &input, &mut out) {
                Ok(()) => t.hotspot_c = hotspot(out[0]),
                Err(e) if e.contains(NOT_SUPPORTED) => self.hotspot = false,
                Err(_) => {}
            }
        }
        if self.memory {
            let mut out = [0u64; 50];
            match self.io.call(b"ioctl_read_memory_temperatures\0", &input, &mut out) {
                Ok(()) => t.mem_c = memory_max(&out),
                Err(e) if e.contains(NOT_SUPPORTED) => self.memory = false,
                Err(_) => {}
            }
        }
        t
    }
}

/// Kanał 0 rejestrów termicznych: bit 30 - odczyt ważny, młodsze 16 bitów -
/// temperatura w 1/256 °C.
pub fn hotspot(raw: u64) -> Option<f32> {
    if raw & (1 << 30) == 0 {
        return None;
    }
    let c = (raw & 0xFFFF) as f32 / 256.0;
    (1.0..=150.0).contains(&c).then_some(c)
}

/// `out[2..]` - temperatury kolejnych układów pamięci (°C, liczby ze znakiem
/// w komórkach modułu); zwraca najwyższą sensowną.
pub fn memory_max(out: &[u64]) -> Option<f32> {
    let count = (out.get(1).copied().unwrap_or(0) as usize).min(out.len().saturating_sub(2));
    out[2..2 + count]
        .iter()
        .map(|&v| v as i64)
        .filter(|&v| v != UNAVAILABLE && (1..=150).contains(&v))
        .max()
        .map(|v| v as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotspot_needs_valid_bit() {
        assert_eq!(hotspot((1 << 30) | (65 * 256 + 128)), Some(65.5));
        assert_eq!(hotspot(65 * 256), None);
        assert_eq!(hotspot(1 << 30), None);
    }

    #[test]
    fn memory_takes_hottest_valid_chip() {
        let mut out = [UNAVAILABLE as u64; 50];
        out[0] = 0x1234;
        out[1] = 48;
        out[2] = 52;
        out[5] = 58;
        out[9] = 500;
        assert_eq!(memory_max(&out), Some(58.0));
        out[1] = 2;
        assert_eq!(memory_max(&out), Some(52.0));
        let none = [0u64, 48].into_iter().chain([UNAVAILABLE as u64; 48]).collect::<Vec<_>>();
        assert_eq!(memory_max(&none), None);
    }
}

/// Odczyt na żywo: `cargo test nv_thermal_live -- --ignored --nocapture`
/// (jako administrator, z modules\Nvidia.bin obok pliku testu).
#[cfg(all(test, windows))]
mod live {
    use super::*;

    #[test]
    #[ignore]
    fn nv_thermal_live() {
        let bus: u32 = std::env::var("TC_BUS").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
        let mut t = NvThermal::open().expect("open");
        for _ in 0..5 {
            eprintln!("{:?} hotspot={} memory={}", t.read(bus, 0, 0), t.hotspot, t.memory);
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
}
