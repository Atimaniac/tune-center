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

    /// Tylko odczyt: czy procesor ma Intel RDT (podział pamięci podręcznej,
    /// CAT) - CPUID 7 i 0x10 na rdzeniu P i E oraz rejestry klas (MSR 0xC8F,
    /// 0xC90.., 0xD10..): `cargo test rdt_probe_live -- --ignored --nocapture`.
    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    #[ignore]
    #[allow(unused_unsafe)]
    fn rdt_probe_live() {
        use std::arch::x86_64::__cpuid_count;
        let topo = topology();
        let max = topo.iter().map(|t| t.class).max().unwrap();
        let p = topo.iter().find(|t| t.class == max).unwrap().mask;
        let e = topo.iter().find(|t| t.class < max).map(|t| t.mask);
        let mut io = PawnIo::open(&module().unwrap()).unwrap();
        for (name, mask) in [("P", Some(p)), ("E", e)] {
            let Some(mask) = mask else { continue };
            on_cpu(mask, || {
                let l7 = unsafe { __cpuid_count(7, 0) };
                let l10 = unsafe { __cpuid_count(0x10, 0) };
                eprintln!(
                    "rdzeń {name}: CPUID.7.EBX bit12 (monitoring) {} bit15 (alokacja) {}; CPUID.10.0.EBX = {:#x} (bit1 L3 CAT, bit2 L2 CAT, bit3 MBA)",
                    l7.ebx >> 12 & 1, l7.ebx >> 15 & 1, l10.ebx
                );
                for (sub, what) in [(1u32, "L3"), (2, "L2"), (3, "MBA")] {
                    if l10.ebx >> sub & 1 == 1 {
                        let r = unsafe { __cpuid_count(0x10, sub) };
                        eprintln!("  {what}: długość maski {} bitów, wspólne bity {:#x}, ECX {:#x}, klas {}", (r.eax & 0x1F) + 1, r.ebx, r.ecx, (r.edx & 0xFFFF) + 1);
                    }
                }
                for msr in [0xC8Fu64, 0xC90, 0xC91, 0xD10, 0xD11] {
                    eprintln!("  MSR {msr:#x} = {:x?}", io.read(msr));
                }
                let l4 = (0..5).map(|i| unsafe { __cpuid_count(4, i) }).filter(|r| r.eax & 0x1F != 0);
                for r in l4 {
                    let ways = (r.ebx >> 22) + 1;
                    let size = ways * ((r.ebx >> 12 & 0x3FF) + 1) * ((r.ebx & 0xFFF) + 1) * (r.ecx + 1) / 1024;
                    eprintln!("  cache L{} typ {}: {} KB, {} dróg, wspólna dla {} wątków", r.eax >> 5 & 7, r.eax & 0x1F, size, ways, (r.eax >> 14 & 0xFFF) + 1);
                }
            });
        }
    }
}
