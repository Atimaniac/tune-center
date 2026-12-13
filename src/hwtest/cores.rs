//! Test procesora rdzeń po rdzeniu.
//!
//! Test wszystkich rdzeni naraz nie wykrywa typowego błędu obniżonego
//! napięcia: pojedynczy rdzeń pod lekkim obciążeniem osiąga wtedy najwyższy
//! zegar, a reszta śpi. Ten test przypina obliczenia do jednego rdzenia,
//! przeplata trzy rodzaje pracy z krótkimi przerwami i porównuje każdy wynik
//! z wzorcem co do bitu. Inny wynik to dowód niestabilności; jego brak nie
//! jest gwarancją. Pomysł: CoreCycler; kod własny.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Rodzaje pracy: wektorowa, transformata Fouriera, całkowitoliczbowa.
const KINDS: usize = 3;

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29)
}

/// Mnożenie z dodawaniem na 16 KB danych (pierwszy poziom pamięci podręcznej).
#[inline(always)]
fn vector_work(seed: u64) -> u64 {
    let mut a = [0.0f64; 1024];
    let mut b = [0.0f64; 1024];
    for i in 0..1024 {
        a[i] = 1.0 + ((seed ^ i as u64 * 7919) % 1000) as f64 / 1000.0;
        b[i] = 0.5 + (i % 97) as f64 / 211.0;
    }
    for _ in 0..90_000 {
        for (x, y) in a.iter_mut().zip(&b) {
            *x = x.mul_add(0.999_43, *y * 0.000_57);
        }
    }
    a.iter().fold(seed, |h, v| mix(h, v.to_bits()))
}

/// Szybka transformata Fouriera 4096 punktów tam i z powrotem.
#[inline(always)]
fn fourier_work(seed: u64) -> u64 {
    const N: usize = 4096;
    let (mut re, mut im) = (vec![0.0f64; N], vec![0.0f64; N]);
    let mut x = seed | 1;
    for v in &mut re {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *v = (x % 2001) as f64 - 1000.0;
    }
    for round in 0..200 {
        let sign = if round % 2 == 0 { -1.0 } else { 1.0 };
        let mut j = 0;
        for i in 1..N {
            let mut bit = N >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j |= bit;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= N {
            let angle = sign * std::f64::consts::TAU / len as f64;
            let half = len / 2;
            // Wspólny czynnik dla całej grupy motylków: pętla się wektoryzuje.
            let twiddle: Vec<(f64, f64)> = (0..half).map(|k| ((angle * k as f64).cos(), (angle * k as f64).sin())).collect();
            for start in (0..N).step_by(len) {
                let (r0, r1) = re[start..start + len].split_at_mut(half);
                let (i0, i1) = im[start..start + len].split_at_mut(half);
                for (k, (wr, wi)) in twiddle.iter().enumerate() {
                    let tr = r1[k] * wr - i1[k] * wi;
                    let ti = r1[k] * wi + i1[k] * wr;
                    (r1[k], i1[k]) = (r0[k] - tr, i0[k] - ti);
                    r0[k] += tr;
                    i0[k] += ti;
                }
            }
            len *= 2;
        }
        if round % 2 == 1 {
            for v in re.iter_mut().chain(&mut im) {
                *v /= N as f64;
            }
        }
    }
    re.iter().chain(&im).fold(seed, |h, v| mix(h, v.to_bits()))
}

/// Mnożenia, dzielenia i skoki po 256 KB danych - lekka praca, najwyższy zegar.
#[inline(always)]
fn integer_work(seed: u64) -> u64 {
    let mut table: Vec<u64> = (0..32_768u64).map(|i| i.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ seed).collect();
    let mut h = seed | 1;
    for i in 0..1_500_000u64 {
        let at = (h >> 40) as usize & 32_767;
        let v = table[at];
        h = if v & 1 == 0 { mix(h, v) } else { h.wrapping_add(v / ((h & 0xFFFF) | 1)) };
        table[at] = v.rotate_left(7) ^ i;
    }
    table.iter().fold(h, |h, v| mix(h, *v))
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn fast(kind: usize, seed: u64) -> u64 {
    match kind {
        0 => vector_work(seed),
        1 => fourier_work(seed),
        _ => integer_work(seed),
    }
}

/// Jeden kawałek pracy (kilkanaście-kilkadziesiąt ms); wynik zależy tylko od
/// rodzaju i ziarna.
fn work(kind: usize, seed: u64) -> u64 {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma") {
        // SAFETY: rozkazy sprawdzone w linii wyżej.
        return unsafe { fast(kind, seed) };
    }
    match kind {
        0 => vector_work(seed),
        1 => fourier_work(seed),
        _ => integer_work(seed),
    }
}

const SEEDS: [u64; 4] = [0x5EED_0001, 0x1234_5678_9ABC, 0xDEAD_BEEF_77, 0x7777_1111_3333];

type Reference = [[u64; SEEDS.len()]; KINDS];

/// Wzorzec, na który zgadzają się co najmniej dwa z trzech rdzeni.
fn reference(masks: &[usize]) -> Option<Reference> {
    let pick = [masks.first()?, masks.get(masks.len() / 2)?, masks.last()?];
    let runs: Vec<Reference> = pick
        .iter()
        .map(|m| crate::cpu::monitor::on_cpu(**m, || std::array::from_fn(|k| std::array::from_fn(|s| work(k, SEEDS[s])))))
        .collect();
    agree(&runs)
}

fn agree(runs: &[Reference]) -> Option<Reference> {
    runs.iter().find(|r| runs.iter().filter(|o| o == r).count() >= 2).copied()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Waiting,
    Running,
    Ok,
    /// Zły wynik obliczeń: rodzaj pracy.
    Wrong(u8),
    /// Windows zapisał w tym czasie błąd sprzętowy procesora (WHEA).
    Whea,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Core {
    pub name: String,
    pub state: State,
    pub checks: u32,
}

/// Rdzenie procesora z nazwami: P i E przy dwóch rodzajach, inaczej numery
/// takie jak w zakładce CPU.
pub fn list() -> (Vec<Core>, Vec<usize>) {
    let topo = crate::cpu::monitor::topology();
    let (low, high) = (topo.iter().map(|t| t.class).min(), topo.iter().map(|t| t.class).max());
    let (mut p, mut e) = (0, 0);
    let cores = topo
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let name = if low == high {
                format!("{i}")
            } else if Some(t.class) == high {
                p += 1;
                format!("P{p}")
            } else {
                e += 1;
                format!("E{e}")
            };
            Core { name, state: State::Waiting, checks: 0 }
        })
        .collect();
    (cores, topo.iter().map(|t| t.mask).collect())
}

/// Numer rdzenia z numeru APIC: odcięte bity wątków SMT.
fn core_of(apic: u32, smt_bits: u32) -> u32 {
    apic >> smt_bits.min(31)
}

/// Numer APIC procesora, na którym działa wątek, i liczba bitów SMT (CPUID 0xB).
#[cfg(target_arch = "x86_64")]
fn own_apic() -> Option<(u32, u32)> {
    use std::arch::x86_64::{__cpuid, __cpuid_count};
    if __cpuid(0).eax < 0xB {
        return None;
    }
    let leaf = __cpuid_count(0xB, 0);
    (leaf.ebx != 0).then_some((leaf.edx, leaf.eax & 31))
}

#[cfg(not(target_arch = "x86_64"))]
fn own_apic() -> Option<(u32, u32)> {
    None
}

/// Który rdzeń zgłosił błąd: `ids` - APIC i bity SMT każdego rdzenia. Bez
/// numeru w zdarzeniu albo bez dopasowania - rdzeń `tested`.
fn blamed(apic: Option<u32>, ids: &[Option<(u32, u32)>], tested: usize) -> usize {
    let Some(apic) = apic else { return tested };
    ids.iter().position(|id| id.is_some_and(|(own, bits)| core_of(own, bits) == core_of(apic, bits))).unwrap_or(tested)
}

/// Plik z numerem właśnie badanego rdzenia: zostaje, gdy komputer się zawiesi.
fn marker() -> Option<std::path::PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("tunecenter-core-test.txt"))
}

/// Rdzeń, na którym urwał się poprzedni test (zawieszenie, restart albo
/// zamknięcie programu).
pub fn interrupted() -> Option<String> {
    let name = std::fs::read_to_string(marker()?).ok()?;
    Some(name.trim().to_owned()).filter(|n| !n.is_empty() && n.len() < 8)
}

pub fn forget() {
    if let Some(m) = marker() {
        let _ = std::fs::remove_file(m);
    }
}

/// Bada każdy rdzeń przez `each`; `progress` po każdej zmianie.
#[cfg(windows)]
pub fn run(each: Duration, stop: &AtomicBool, progress: impl Fn(&[Core])) -> Result<Vec<Core>, String> {
    use std::io::Write;
    let (mut cores, masks) = list();
    let wanted = reference(&masks).ok_or_else(|| {
        crate::i18n::tr(
            "trzy rdzenie policzyły to samo trzy razy inaczej - procesor jest niestabilny już na starcie",
            "three cores gave three different results for the same work - the processor is unstable from the start",
        )
        .to_owned()
    })?;
    let ids: Vec<Option<(u32, u32)>> = masks.iter().map(|m| crate::cpu::monitor::on_cpu(*m, own_apic)).collect();
    // Rdzenie z błędem sprzętowym w dzienniku - także inne niż badany.
    let mut faulty = std::collections::BTreeSet::new();
    for i in 0..cores.len() {
        if stop.load(Relaxed) {
            break;
        }
        // Zapis od razu na dysk: ma przetrwać zawieszenie.
        if let Some(Ok(mut f)) = marker().map(std::fs::File::create) {
            let _ = f.write_all(cores[i].name.as_bytes());
            let _ = f.sync_all();
        }
        cores[i].state = State::Running;
        progress(&cores);
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let started = Instant::now();
        let (checks, wrong) = crate::cpu::monitor::on_cpu(masks[i], || {
            let (mut n, mut burst) = (0u32, Instant::now());
            while !stop.load(Relaxed) && started.elapsed() < each {
                let (kind, seed) = (n as usize % KINDS, n as usize / KINDS % SEEDS.len());
                if work(kind, SEEDS[seed]) != wanted[kind][seed] {
                    return (n + 1, Some(kind as u8));
                }
                n += 1;
                // Przerwa po ok. sekundzie: skok napięcia i zegara z bezczynności.
                if burst.elapsed() > Duration::from_millis(900) {
                    std::thread::sleep(Duration::from_millis(80));
                    burst = Instant::now();
                }
            }
            (n, None)
        });
        cores[i].checks = checks;
        for e in crate::whea::read(20).unwrap_or_default() {
            if e.unix >= since && e.part == crate::whea::Part::Cpu {
                faulty.insert(blamed(e.apic, &ids, i));
            }
        }
        cores[i].state = match wrong {
            Some(kind) => State::Wrong(kind),
            None if faulty.contains(&i) => State::Whea,
            None if stop.load(Relaxed) => State::Waiting,
            None => State::Ok,
        };
        for f in &faulty {
            if matches!(cores[*f].state, State::Ok | State::Waiting) {
                cores[*f].state = State::Whea;
            }
        }
        progress(&cores);
    }
    forget();
    Ok(cores)
}

pub fn kind_name(kind: u8) -> &'static str {
    use crate::i18n::tr;
    match kind {
        0 => tr("obliczenia wektorowe AVX2", "AVX2 vector work"),
        1 => tr("transformata Fouriera", "Fourier transform"),
        _ => tr("obliczenia całkowite przy najwyższym zegarze", "integer work at the highest clock"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_repeats_exactly() {
        for kind in 0..KINDS {
            assert_eq!(work(kind, SEEDS[0]), work(kind, SEEDS[0]));
            assert_ne!(work(kind, SEEDS[0]), work(kind, SEEDS[1]));
        }
    }

    #[test]
    fn two_of_three_decide() {
        let (a, mut b) = ([[1u64; 4]; KINDS], [[1u64; 4]; KINDS]);
        b[2][3] = 9;
        assert_eq!(agree(&[b, a, a]), Some(a));
        assert_eq!(agree(&[a, b, a]), Some(a));
        let mut c = a;
        c[0][0] = 5;
        assert_eq!(agree(&[a, b, c]), None);
    }

    #[test]
    fn hardware_error_belongs_to_its_core() {
        // P1 (APIC 0 i 1), P2 (8 i 9), E1 (16, bez SMT), rdzeń bez numeru.
        let ids = [Some((0, 1)), Some((8, 1)), Some((16, 0)), None];
        assert_eq!(blamed(Some(9), &ids, 0), 1);
        assert_eq!(blamed(Some(16), &ids, 0), 2);
        assert_eq!(blamed(Some(0), &ids, 2), 0);
        // Bez numeru albo nieznany numer: badany rdzeń.
        assert_eq!((blamed(None, &ids, 2), blamed(Some(99), &ids, 1)), (2, 1));
    }

    /// Każdy rdzeń tego komputera ma własny numer.
    #[cfg(windows)]
    #[test]
    fn core_numbers_differ() {
        let (_, masks) = list();
        let ids: Vec<u32> = masks.iter().filter_map(|m| crate::cpu::monitor::on_cpu(*m, own_apic)).map(|(a, b)| core_of(a, b)).collect();
        assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), ids.len(), "{ids:?}");
    }

    /// Wszystkie rdzenie tego komputera po 1 s.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn cores_live() {
        let t = Instant::now();
        for k in 0..KINDS {
            let t = Instant::now();
            work(k, SEEDS[0]);
            println!("praca {k}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        }
        let r = run(Duration::from_secs(1), &AtomicBool::new(false), |_| {}).unwrap();
        for c in &r {
            println!("{} {:?} {}", c.name, c.state, c.checks);
        }
        println!("{:.1} s", t.elapsed().as_secs_f32());
        assert!(r.iter().all(|c| c.state == State::Ok) && interrupted().is_none());
    }
}
