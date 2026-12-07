//! Prefetchery L2 rdzeni E na czas gry (Intel Alder Lake i Raptor Lake,
//! rdzenie E Gracemont).
//!
//! Rejestr MSR 0x1A4 każdego rdzenia E: bit 0 wyłącza MLC Streamer (wczytywanie
//! kolejnych linii do L2), bit 5 - L2 AMP. Rdzenie E przestają wtedy wczytywać
//! dane "na zapas" do wspólnej pamięci L3 i RAM, więc wątki gry na rdzeniach P
//! mają mniej konkurencji o pamięć podręczną i łącze do pamięci. Na i7-13850HX
//! w Tune Mark (ograniczenie przez procesor): 1% low +4,1 %, średnie FPS +2 %,
//! czas klatki równiejszy o 13 %, opóźnienie -11 %.
//!
//! Zmiana nie przetrwa restartu ani uśpienia. Program zapamiętuje wartości
//! sprzed zmiany i przywraca je po zamknięciu gry (albo programu).

use super::intel::Msr;
use super::monitor::{on_cpu, topology};
use super::pawnio::PawnIo;

pub const MSR_PREFETCH: u64 = 0x1A4;
/// Bit 0 - MLC Streamer, bit 5 - L2 AMP (1 = wyłączony).
pub const BITS: u64 = 0x21;

/// Wartość rejestru z wyłączonymi prefetcherami L2.
pub fn disabled(old: u64) -> u64 {
    old | BITS
}

/// Czy wartość ma wyłączone oba prefetchery.
pub fn is_disabled(value: u64) -> bool {
    value & BITS == BITS
}

/// Procesor z rdzeniami E Gracemont (Alder Lake, Raptor Lake).
pub fn supported() -> bool {
    let info = super::cpu_info();
    info.intel && info.hybrid
}

/// Maski pierwszych procesorów logicznych rdzeni E.
fn e_cores() -> Vec<usize> {
    let topo = topology();
    let Some(max) = topo.iter().map(|t| t.class).max() else {
        return Vec::new();
    };
    topo.iter().filter(|t| t.class < max).map(|t| t.mask).collect()
}

fn module() -> Result<std::path::PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(exe.parent().ok_or("exe")?.join("modules").join("IntelMSR.bin"))
}

/// Prefetchery wyłączone przez program: zapamiętane wartości z każdego rdzenia E.
/// `Drop` przywraca je.
pub struct Applied {
    io: PawnIo,
    saved: Vec<(usize, u64)>,
}

impl Applied {
    /// Wyłącza prefetchery L2 na wszystkich rdzeniach E i sprawdza odczytem.
    pub fn apply() -> Result<Self, String> {
        if !supported() {
            return Err(crate::i18n::tr("Ten procesor nie ma rdzeni E Gracemont.", "This processor has no Gracemont E cores.").to_string());
        }
        if !crate::elevation::is_elevated() {
            return Err(crate::i18n::tr(
                "Wymaga uprawnień administratora (uruchom program jako administrator).",
                "Needs administrator rights (run the program as administrator).",
            )
            .to_string());
        }
        let cores = e_cores();
        if cores.is_empty() {
            return Err(crate::i18n::tr("Nie znaleziono rdzeni E.", "No E cores were found.").to_string());
        }
        let mut io = PawnIo::open(&module()?)?;
        let mut saved = Vec::new();
        for mask in cores {
            let old = on_cpu(mask, || io.read(MSR_PREFETCH))?;
            saved.push((mask, old));
        }
        let mut applied = Self { io, saved };
        let missed = applied.ensure();
        if missed == applied.saved.len() {
            return Err(crate::i18n::tr(
                "Procesor nie przyjął zmiany prefetcherów (MSR 0x1A4).",
                "The processor did not accept the prefetcher change (MSR 0x1A4).",
            )
            .to_string());
        }
        Ok(applied)
    }

    /// Liczba rdzeni E objętych zmianą.
    pub fn cores(&self) -> usize {
        self.saved.len()
    }

    /// Zakłada zmianę ponownie tam, gdzie zniknęła (np. po uśpieniu).
    /// Zwraca liczbę rdzeni, na których zapis się nie udał.
    pub fn ensure(&mut self) -> usize {
        let mut failed = 0;
        for (mask, old) in &self.saved {
            let io = &mut self.io;
            let ok = on_cpu(*mask, || match io.read(MSR_PREFETCH) {
                Ok(v) if is_disabled(v) => true,
                Ok(_) => {
                    let want = disabled(*old);
                    io.write(MSR_PREFETCH, want).is_ok() && io.read(MSR_PREFETCH).ok() == Some(want)
                }
                Err(_) => false,
            });
            if !ok {
                failed += 1;
            }
        }
        failed
    }
}

impl Drop for Applied {
    fn drop(&mut self) {
        for (mask, old) in &self.saved {
            let io = &mut self.io;
            on_cpu(*mask, || {
                let _ = io.write(MSR_PREFETCH, *old);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits() {
        assert_eq!(disabled(0), 0x21);
        assert_eq!(disabled(0x1000), 0x1021);
        assert!(is_disabled(0x21) && is_disabled(0x3F));
        assert!(!is_disabled(0x20) && !is_disabled(0x1) && !is_disabled(0));
    }

    /// Wyłączenie i przywrócenie na tym komputerze (administrator):
    /// `cargo test eprefetch_roundtrip_live -- --ignored --nocapture`
    /// (moduł w target\release\deps\modules\IntelMSR.bin).
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn eprefetch_roundtrip_live() {
        let read_all = || {
            let mut io = PawnIo::open(&module().unwrap()).unwrap();
            e_cores().into_iter().map(|m| on_cpu(m, || io.read(MSR_PREFETCH).unwrap())).collect::<Vec<u64>>()
        };
        let before = read_all();
        let mut a = Applied::apply().expect("apply");
        eprintln!("rdzenie E: {}, przed {before:x?}, po {:x?}", a.cores(), read_all());
        assert!(read_all().iter().all(|v| is_disabled(*v)));
        assert_eq!(a.ensure(), 0);
        drop(a);
        assert_eq!(read_all(), before);
    }
}
