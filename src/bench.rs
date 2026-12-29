//! Zakładka BENCH: test wydajności procesora (jeden wątek / wszystkie wątki,
//! w stylu CPU-Z).
//!
//! Obciążenie (jednostka pracy) to własna mieszanka: liczby całkowite
//! (generator xorshift), sortowanie (rozgałęzienia, pamięć L1/L2), skrót FNV
//! i obliczenia zmiennoprzecinkowe (pierwiastek, sinus). Wynik = jednostki na
//! sekundę × stała skali. Skala jest własna - liczby nie są porównywalne
//! z CPU-Z ani innymi programami, służą do porównań na tym samym komputerze
//! (np. przed i po undervoltingu).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Czas każdej części testu wydajności (bez rozgrzewki).
pub const BENCH_TIME: Duration = Duration::from_secs(10);
const WARMUP: Duration = Duration::from_secs(1);
/// Skala wyniku: jednostki/s × SCALE.
const SCALE: f64 = 0.02;

/// Jednostka pracy testu wydajności (deterministyczna dla ziarna).
#[inline(never)]
pub fn unit(seed: u64) -> u64 {
    let mut buf = [0u32; 2048];
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for v in buf.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *v = (x >> 16) as u32;
    }
    buf.sort_unstable();
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for &v in buf.iter() {
        h = (h ^ v as u64).wrapping_mul(0x100_0000_01B3);
    }
    let mut f = [0f64; 256];
    let mut acc = 0.0f64;
    for (i, a) in f.iter_mut().enumerate() {
        *a = ((i as f64 + (seed & 0xFF) as f64) * 0.37).sqrt();
    }
    for _ in 0..4 {
        for a in f.iter_mut() {
            *a = (*a * 1.000_001 + 0.25).sin() * 2.0 + 3.0;
            acc += *a;
        }
    }
    std::hint::black_box(h ^ acc.to_bits())
}

/// Maska procesorów logicznych rdzeni wydajnych (P) - test jednego wątku
/// działa na nich (Windows wybiera najszybszy rdzeń). 0 = bez ograniczenia.
fn performance_mask() -> usize {
    let topo = crate::cpu::monitor::topology();
    let best = topo.iter().map(|t| t.class).max().unwrap_or(0);
    let mask = topo
        .iter()
        .filter(|t| t.class == best)
        .fold(0usize, |m, t| m | t.mask);
    if topo.iter().any(|t| t.class != best) {
        mask
    } else {
        0
    }
}

#[cfg(windows)]
fn pin(mask: usize, n: usize) {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadAffinityMask, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };
    // SAFETY: zmiana powinowactwa i priorytetu bieżącego wątku.
    unsafe {
        if mask != 0 {
            SetThreadAffinityMask(GetCurrentThread(), mask);
        }
        // Wyższy priorytet tylko dla testu jednego wątku: przy wszystkich wątkach
        // zagłodziłby okno programu (pasek postępu stałby w miejscu).
        if n == 1 {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
        }
    }
}

#[cfg(not(windows))]
fn pin(_mask: usize, _n: usize) {}

pub fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// Wyniki testu wydajności.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scores {
    pub single: Option<f64>,
    pub multi: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub enum Phase {
    #[default]
    Idle,
    /// Test wydajności: część (`multi`), postęp 0..1.
    Bench {
        multi: bool,
        progress: f32,
    },
    BenchDone,
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub phase: Phase,
    pub scores: Scores,
    pub threads: usize,
    /// Najwyższa temperatura i moc procesora w trakcie testu.
    pub max_temp: Option<f32>,
    pub max_watts: Option<f32>,
    /// Błędy sprzętowe (WHEA) zapisane przez Windows w trakcie testu.
    pub whea: Option<String>,
    /// Plan zasilania, na którym działał test.
    pub plan: Option<String>,
}

/// Plan z początku i końca testu: jedna nazwa, a gdy się zmienił - obie.
fn plan_text(before: Option<String>, after: Option<String>) -> Option<String> {
    match (before, after) {
        (Some(b), Some(a)) if a != b => Some(format!("{b} → {a}")),
        (b, a) => b.or(a),
    }
}

impl State {
    pub fn running(&self) -> bool {
        matches!(self.phase, Phase::Bench { .. })
    }
}

/// Uruchamianie testów w tle.
#[derive(Default)]
pub struct Bench {
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
}

impl Bench {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> State {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    /// Test wydajności: 10 s jeden wątek, potem 10 s wszystkie wątki.
    pub fn start_bench(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        if self.state().running() {
            return;
        }
        self.stop.store(false, Relaxed);
        let (state, stop) = (self.state.clone(), self.stop.clone());
        if let Ok(mut s) = state.lock() {
            *s = State {
                phase: Phase::Bench {
                    multi: false,
                    progress: 0.0,
                },
                threads: threads(),
                ..Default::default()
            };
        }
        std::thread::spawn(move || {
            let _game = Running::start();
            let since = crate::whea::now();
            let wake = Arc::new(wake);
            crate::power_plan::wait_for_game_plan(Duration::from_secs(4), &stop);
            let plan = crate::power_plan::active_name();
            let single = measure(1, performance_mask(), &state, &stop, false, &wake);
            if let Ok(mut s) = state.lock() {
                s.scores.single = single;
            }
            let multi = if single.is_some() {
                measure(threads(), 0, &state, &stop, true, &wake)
            } else {
                None
            };
            let whea = crate::whea::since(since);
            let plan = plan_text(plan, crate::power_plan::active_name());
            if let Ok(mut s) = state.lock() {
                s.scores.multi = multi;
                s.plan = plan;
                s.whea = (!whea.is_empty()).then(|| crate::whea::describe(&whea));
                s.phase = if stop.load(Relaxed) {
                    Phase::Idle
                } else {
                    Phase::BenchDone
                };
            }
            wake();
        });
    }

    /// Co sekundę z `App::logic` (także przy ukrytym oknie): najwyższa
    /// temperatura i moc procesora w trakcie testu.
    pub fn observe(&mut self, temp: Option<f32>, watts: Option<f32>) {
        let Ok(mut s) = self.state.lock() else { return };
        if !s.running() {
            return;
        }
        if let Some(t) = temp {
            s.max_temp = Some(s.max_temp.map_or(t, |m| m.max(t)));
        }
        if let Some(w) = watts {
            s.max_watts = Some(s.max_watts.map_or(w, |m| m.max(w)));
        }
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Trwające testy z zakładki BENCH: plan zasilania traktuje je jak grę
/// (plany wysokiej wydajności na czas testu).
static RUNNING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Czy trwa test procesora z zakładki BENCH.
pub fn running() -> bool {
    RUNNING.load(Relaxed) > 0
}

/// Znacznik trwającego testu; zdjęty przy końcu wątku testu.
struct Running;

impl Running {
    fn start() -> Self {
        RUNNING.fetch_add(1, Relaxed);
        Running
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Relaxed);
    }
}

/// Jednorazowy pomiar wyniku procesora (1 wątek i wszystkie wątki), bez
/// okna - do testów ustawień. Trwa ok. 2 × (rozgrzewka + BENCH_TIME).
pub fn run_scores() -> Scores {
    let state = Arc::new(Mutex::new(State::default()));
    let stop = Arc::new(AtomicBool::new(false));
    let wake = Arc::new(|| {});
    let single = measure(1, performance_mask(), &state, &stop, false, &wake);
    let multi = measure(threads(), 0, &state, &stop, true, &wake);
    Scores { single, multi }
}

/// Wynik procesora na jednym wątku (rdzenie wydajne), bez okna.
#[cfg_attr(not(test), allow(dead_code))]
pub fn run_single() -> f64 {
    let state = Arc::new(Mutex::new(State::default()));
    let stop = Arc::new(AtomicBool::new(false));
    let wake = Arc::new(|| {});
    measure(1, performance_mask(), &state, &stop, false, &wake).unwrap_or(0.0)
}

/// Wynik procesora na wszystkich wątkach, bez okna.
#[cfg(test)]
pub fn run_multi() -> f64 {
    let state = Arc::new(Mutex::new(State::default()));
    let stop = Arc::new(AtomicBool::new(false));
    measure(threads(), 0, &state, &stop, true, &Arc::new(|| {})).unwrap_or(0.0)
}

/// Pomiar: `n` wątków przez rozgrzewkę + BENCH_TIME; wynik w punktach.
fn measure(
    n: usize,
    mask: usize,
    state: &Arc<Mutex<State>>,
    stop: &Arc<AtomicBool>,
    multi: bool,
    wake: &Arc<impl Fn() + Send + Sync + 'static>,
) -> Option<f64> {
    let done = Arc::new(AtomicBool::new(false));
    let counts: Vec<Arc<AtomicU64>> = (0..n).map(|_| Arc::new(AtomicU64::new(0))).collect();
    let workers: Vec<_> = counts
        .iter()
        .enumerate()
        .map(|(t, c)| {
            let (c, done, stop) = (c.clone(), done.clone(), stop.clone());
            std::thread::spawn(move || {
                pin(mask, n);
                let mut seed = (t as u64) << 32;
                while !done.load(Relaxed) && !stop.load(Relaxed) {
                    unit(seed);
                    seed += 1;
                    c.fetch_add(1, Relaxed);
                }
            })
        })
        .collect();
    let total = |c: &[Arc<AtomicU64>]| c.iter().map(|x| x.load(Relaxed)).sum::<u64>();
    let start = Instant::now();
    let mut base: Option<(Instant, u64)> = None;
    let mut result = None;
    loop {
        std::thread::sleep(Duration::from_millis(100));
        if stop.load(Relaxed) {
            break;
        }
        let el = start.elapsed();
        if base.is_none() && el >= WARMUP {
            base = Some((Instant::now(), total(&counts)));
        }
        let progress = (el.as_secs_f32() / (WARMUP + BENCH_TIME).as_secs_f32()).min(1.0);
        if let Ok(mut s) = state.lock() {
            s.phase = Phase::Bench { multi, progress };
        }
        wake();
        if el >= WARMUP + BENCH_TIME {
            if let Some((t0, u0)) = base {
                let secs = t0.elapsed().as_secs_f64();
                result = Some((total(&counts) - u0) as f64 / secs * SCALE);
            }
            break;
        }
    }
    done.store(true, Relaxed);
    for w in workers {
        let _ = w.join();
    }
    result
}

/// Zapisany wynik (historia w ustawieniach).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Record {
    pub when: String,
    pub single: f64,
    pub multi: f64,
    pub threads: usize,
    /// Najwyższa temperatura procesora w trakcie testu (wyniki sprzed 0.52 jej nie mają).
    #[serde(default)]
    pub temp_max: Option<f32>,
    /// Błędy sprzętowe (WHEA) w trakcie testu - wynik niewiarygodny.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whea: Option<String>,
    /// Plan zasilania w trakcie testu (starsze wyniki go nie mają).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
}

/// Bieżąca data i godzina (czas lokalny), np. "2026-11-22 18:05".
pub fn now_text() -> String {
    #[cfg(windows)]
    {
        // SAFETY: wypełnia strukturę czasu lokalnego.
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute
        )
    }
    #[cfg(not(windows))]
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_plan_of_a_run() {
        let p = |s: &str| Some(s.to_owned());
        assert_eq!(plan_text(p("Eco"), p("Eco")), p("Eco"));
        assert_eq!(plan_text(p("Eco"), p("Intel")), p("Eco → Intel"));
        assert_eq!(plan_text(None, p("Eco")), p("Eco"));
        // Wynik starszej wersji programu nadal się wczytuje.
        let old: Record = serde_json::from_str(r#"{"when":"x","single":1.0,"multi":2.0,"threads":4}"#).unwrap();
        assert_eq!(old.plan, None);
    }

    #[test]
    fn units_are_deterministic() {
        assert_eq!(unit(5), unit(5));
        assert_ne!(unit(5), unit(6));
    }

    /// Kalibracja: `cargo test bench_calibrate --release -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_calibrate() {
        let t = Instant::now();
        let mut n = 0u64;
        while t.elapsed() < Duration::from_secs(3) {
            unit(n);
            n += 1;
        }
        println!(
            "jednostki/s (1 wątek, bez przypięcia): {:.0}",
            n as f64 / 3.0
        );
    }
}

#[cfg(test)]
mod run {
    use super::*;

    /// Pełny test wydajności:
    /// `cargo test bench_run --release -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_run() {
        let mut b = Bench::new();
        b.start_bench(|| {});
        std::thread::sleep(Duration::from_millis(300));
        while b.state().running() {
            std::thread::sleep(Duration::from_millis(200));
        }
        let s = b.state();
        println!(
            "jeden wątek {:?}, wszystkie {:?} ({} wątków)",
            s.scores.single, s.scores.multi, s.threads
        );
    }
}
