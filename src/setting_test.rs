//! Test ustawień na wbudowanym teście Tune Mark (TUNE > Test ustawień).
//!
//! Dla każdego wybranego ustawienia program robi przebiegi naprzemiennie:
//! bez zmiany - ze zmianą - bez zmiany - ze zmianą (ABAB). Naprzemienność
//! usuwa wpływ nagrzewania się karty i procesora, a dwa przebiegi każdego
//! wariantu pokazują rozrzut między przebiegami. Po teście każde ustawienie
//! wraca do stanu sprzed testu.
//!
//! W każdym przebiegu, obok wyniku testu, w tle działają:
//!
//! - pomiar klatek i opóźnienia przez ETW (jak na stronie FPS): średni FPS,
//!   1% low, płynność, opóźnienie Present → ekran,
//! - sonda reakcji systemu: wątek o wysokim priorytecie budzony co 1 ms
//!   przez zegar wysokiej rozdzielczości mierzy, o ile Windows spóźnia się
//!   z obudzeniem (średnio, 99. percentyl, maksimum). Na to wpływają timer,
//!   stany uśpienia procesora, parkowanie rdzeni i priorytety - to samo,
//!   co opóźnia obsługę myszy i klawiatury w grze,
//! - DPC i ISR sterowników dłuższe niż 0,25 ms (sesja jądra),
//! - moc karty graficznej pod obciążeniem,
//! - opcjonalnie obciążenie w tle: wątki udające programy w tle
//!   (przeglądarka, komunikator) - po 3 ms pracy i 3 ms przerwy, na
//!   czwartej części procesorów logicznych,
//! - opcjonalnie tryb „ograniczenie przez procesor”: test w oknie 640×360
//!   (`-ResX`, `-ResY`, `-windowed`), żeby karta graficzna nie zasłaniała
//!   zmian ustawień Windows (RTX 5070: 960×540 dało 97 FPS zamiast 43).
//!
//! Testowane są tylko ustawienia ze strony System, które działają bez
//! restartu komputera.

use serde::{Deserialize, Serialize};

/// Przebiegi każdego wariantu (bez zmiany i ze zmianą).
pub const RUNS: usize = 2;
/// Czas jednego przebiegu z wczytaniem (do szacowania czasu testu), s.
const RUN_SECS: u64 = 80;
const FILE: &str = "setting-tests.json";

/// Odczyty z jednego przebiegu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    pub score: f64,
    pub fps: f32,
    pub low1: f32,
    /// Płynność: średnia różnica czasu między kolejnymi klatkami (ms).
    pub jitter: f32,
    /// Opóźnienie (ms) i jego rodzaj (`latency::Summary::headline`).
    pub latency: Option<f32>,
    pub latency_kind: u8,
    /// Spóźnienie obudzenia wątku co 1 ms (ms).
    pub wake_mean: f32,
    pub wake_p99: f32,
    pub wake_max: f32,
    /// DPC/ISR dłuższe niż 0,25 ms: liczba i najdłuższe (ms).
    pub dpc_count: u32,
    pub dpc_max: f32,
    /// Średnia moc karty pod obciążeniem (W).
    pub watts: Option<f32>,
}

/// Wynik jednego ustawienia.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub key: String,
    pub name: String,
    /// Wariant ze zmianą to wartość zalecana (`true`) albo powrót do
    /// oryginału, gdy zalecana była już ustawiona (`false`).
    pub to_optimized: bool,
    pub base: Vec<Measure>,
    pub changed: Vec<Measure>,
    #[serde(default)]
    pub error: Option<String>,
    /// Kiedy (tekst lokalny) i z jakimi opcjami.
    #[serde(default)]
    pub when: String,
    #[serde(default)]
    pub load: bool,
    #[serde(default)]
    pub cpu_bound: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub results: Vec<Outcome>,
}

impl Saved {
    fn path() -> Option<std::path::PathBuf> {
        Some(std::env::current_exe().ok()?.parent()?.join(FILE))
    }

    pub fn load() -> Self {
        Self::path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn save(&self) {
        if let (Some(p), Ok(json)) = (Self::path(), serde_json::to_string_pretty(self)) {
            let _ = std::fs::write(p, json);
        }
    }
}

/// Porównanie jednej miary: zmiana w procentach (ze zmianą wobec bez) i czy
/// jest wyraźna - większa niż próg i niż rozrzut między przebiegami tego
/// samego wariantu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Diff {
    pub before: f32,
    pub after: f32,
    pub pct: f32,
    pub clear: bool,
}

pub fn diff(base: &[f32], changed: &[f32], threshold_pct: f32) -> Option<Diff> {
    let mean = |v: &[f32]| (!v.is_empty()).then(|| v.iter().sum::<f32>() / v.len() as f32);
    let spread = |v: &[f32], m: f32| if v.len() > 1 && m > 0.0 { (v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min)) / m * 100.0 } else { 0.0 };
    let (b, a) = (mean(base)?, mean(changed)?);
    if b <= 0.0 {
        return None;
    }
    let pct = (a / b - 1.0) * 100.0;
    let noise = spread(base, b).max(spread(changed, a));
    Some(Diff { before: b, after: a, pct, clear: pct.abs() > threshold_pct.max(noise) })
}

/// Miary do porównania: (nazwa, wartości, próg %, więcej = lepiej, jednostka).
pub fn metrics(o: &Outcome) -> Vec<(&'static str, Option<Diff>, bool, &'static str)> {
    use crate::i18n::tr;
    let col = |v: &[Measure], f: &dyn Fn(&Measure) -> Option<f32>| v.iter().filter_map(f).collect::<Vec<f32>>();
    let d = |f: &dyn Fn(&Measure) -> Option<f32>, th: f32| diff(&col(&o.base, f), &col(&o.changed, f), th);
    // Opóźnienie porównujemy tylko tą samą miarą we wszystkich przebiegach.
    let kinds: Vec<u8> = o.base.iter().chain(&o.changed).filter(|m| m.latency.is_some()).map(|m| m.latency_kind).collect();
    let same_kind = !kinds.is_empty() && kinds.iter().all(|k| *k == kinds[0]);
    vec![
        (tr("Wynik testu", "Benchmark score"), d(&|m| Some(m.score as f32), 2.0), true, ""),
        (tr("Średni FPS", "Average FPS"), d(&|m| Some(m.fps).filter(|v| *v > 0.0), 2.0), true, ""),
        ("1% low", d(&|m| Some(m.low1).filter(|v| *v > 0.0), 3.0), true, ""),
        (tr("Płynność", "Smoothness"), d(&|m| Some(m.jitter).filter(|v| *v > 0.0), 5.0), false, " ms"),
        (tr("Opóźnienie", "Latency"), if same_kind { d(&|m| m.latency, 5.0) } else { None }, false, " ms"),
        (tr("Reakcja systemu (średnio)", "System response (mean)"), d(&|m| Some(m.wake_mean), 10.0), false, " ms"),
        (tr("Reakcja systemu (99%)", "System response (99%)"), d(&|m| Some(m.wake_p99), 10.0), false, " ms"),
        (tr("Najdłuższe DPC/ISR", "Longest DPC/ISR"), d(&|m| Some(m.dpc_max).filter(|v| *v > 0.0), 15.0), false, " ms"),
        (tr("Moc karty", "GPU power"), d(&|m| m.watts, 3.0), false, " W"),
    ]
}

/// Ocena ustawienia: liczba wyraźnych zmian na lepsze i na gorsze.
pub fn verdict(o: &Outcome) -> (u32, u32) {
    let mut better = 0;
    let mut worse = 0;
    for (_, d, higher, _) in metrics(o) {
        if let Some(d) = d.filter(|d| d.clear) {
            if (d.pct > 0.0) == higher {
                better += 1;
            } else {
                worse += 1;
            }
        }
    }
    (better, worse)
}

/// Spóźnienia obudzeń: (średnio, 99. percentyl, maksimum), ms.
pub fn wake_stats(v: &mut [f32]) -> (f32, f32, f32) {
    if v.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    let p99 = v[((v.len() - 1) as f32 * 0.99).round() as usize];
    (mean, p99, v[v.len() - 1])
}

// ------------------------------ sondy w tle ----------------------------------

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
mod sys {
    #[link(name = "kernel32")]
    extern "system" {
        pub fn CreateWaitableTimerExW(attributes: *const core::ffi::c_void, name: *const u16, flags: u32, access: u32) -> isize;
        pub fn SetWaitableTimer(timer: isize, due: *const i64, period: i32, routine: *const core::ffi::c_void, arg: *const core::ffi::c_void, resume: i32) -> i32;
        pub fn WaitForSingleObject(handle: isize, ms: u32) -> u32;
        pub fn CloseHandle(handle: isize) -> i32;
        pub fn GetCurrentThread() -> isize;
        pub fn SetThreadPriority(thread: isize, priority: i32) -> i32;
    }
    pub const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 0x2;
    pub const TIMER_ALL_ACCESS: u32 = 0x1F_0003;
    pub const THREAD_PRIORITY_HIGHEST: i32 = 2;
}

/// Sonda reakcji systemu: wątek budzony co 1 ms.
pub struct Wake {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<Vec<f32>>>,
}

impl Wake {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = crate::spawn("wake-probe", move || {
            let mut late = Vec::with_capacity(200_000);
            #[cfg(windows)]
            unsafe {
                sys::SetThreadPriority(sys::GetCurrentThread(), sys::THREAD_PRIORITY_HIGHEST);
            }
            #[cfg(windows)]
            let timer = unsafe { sys::CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), sys::CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, sys::TIMER_ALL_ACCESS) };
            #[cfg(not(windows))]
            let timer = 0isize;
            while !flag.load(Relaxed) && late.len() < 1_000_000 {
                let t = Instant::now();
                #[cfg(windows)]
                {
                    if timer != 0 {
                        // Względnie 1 ms (jednostka 100 ns, wartość ujemna).
                        let due = -10_000i64;
                        unsafe {
                            sys::SetWaitableTimer(timer, &due, 0, std::ptr::null(), std::ptr::null(), 0);
                            sys::WaitForSingleObject(timer, 1000);
                        }
                    } else {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                #[cfg(not(windows))]
                std::thread::sleep(Duration::from_millis(1));
                late.push((t.elapsed().as_secs_f64() * 1000.0 - 1.0).max(0.0) as f32);
            }
            #[cfg(windows)]
            if timer != 0 {
                unsafe { sys::CloseHandle(timer) };
            }
            late
        });
        Self { stop, handle: Some(handle) }
    }

    /// Kończy sondę: (średnio, 99. percentyl, maksimum).
    pub fn finish(mut self) -> (f32, f32, f32) {
        self.stop.store(true, Relaxed);
        let mut v = self.handle.take().and_then(|h| h.join().ok()).unwrap_or_default();
        wake_stats(&mut v)
    }
}

impl Drop for Wake {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Obciążenie w tle: wątki po 3 ms pracy i 3 ms przerwy.
pub struct Load {
    stop: Arc<AtomicBool>,
    handles: Vec<std::thread::JoinHandle<()>>,
}

impl Load {
    pub fn start() -> Self {
        let threads = (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) / 4).max(1);
        let stop = Arc::new(AtomicBool::new(false));
        let handles = (0..threads)
            .map(|i| {
                let flag = stop.clone();
                crate::spawn("background-load", move || {
                    let mut x = 0x9E37_79B9_7F4A_7C15u64 ^ i as u64;
                    while !flag.load(Relaxed) {
                        let t = Instant::now();
                        while t.elapsed() < Duration::from_millis(3) {
                            for _ in 0..1000 {
                                x ^= x << 13;
                                x ^= x >> 7;
                                x ^= x << 17;
                            }
                            std::hint::black_box(x);
                        }
                        std::thread::sleep(Duration::from_millis(3));
                    }
                })
            })
            .collect();
        Self { stop, handles }
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
}

// ---------------------------------- test -------------------------------------

use crate::i18n::tr;
use crate::tunemark::{self, Ran};

/// Najdłuższy czas jednego przebiegu (z wczytaniem); dłużej = zawieszenie.
const RUN_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Options {
    pub load: bool,
    pub cpu_bound: bool,
}

/// Jeden przebieg testu z pomiarami w tle.
#[cfg(windows)]
fn run_once(opts: Options, stop: &AtomicBool) -> Result<Measure, String> {
    let trace = crate::fps::Trace::start()?;
    let wake = Wake::start();
    let load = opts.load.then(Load::start);
    let mut backend = crate::gpu::load_drivers();
    let mut watts = Vec::new();
    let mut last = Instant::now();
    let args: Vec<String> = if opts.cpu_bound { vec!["-ResX=640".into(), "-ResY=360".into(), "-windowed".into()] } else { Vec::new() };
    let ran = tunemark::run_blocking_with(stop, RUN_TIMEOUT, &args, || {
        if last.elapsed() < Duration::from_secs(1) {
            return;
        }
        last = Instant::now();
        if let Some(b) = backend.as_mut() {
            let m = b.monitor(0);
            if m.usage_pct.is_some_and(|u| u >= 80) {
                watts.extend(m.power_w);
            }
        }
    });
    drop(load);
    let (wake_mean, wake_p99, wake_max) = wake.finish();
    let r = match ran? {
        Ran::Result(r) => r,
        Ran::Stopped | Ran::Closed => return Err(tr("przerwano", "stopped").to_owned()),
        Ran::Crashed => return Err(tr("test zakończył się awarią", "the benchmark crashed").to_owned()),
        Ran::TimedOut => return Err(tr("test się zawiesił", "the benchmark hung").to_owned()),
    };
    let c = trace.collector.lock().map_err(|_| "trace".to_owned())?;
    // Proces testu: najwięcej wyświetlonych klatek.
    let pid = c.counts().into_iter().max_by_key(|(_, n)| *n).map(|(p, _)| p);
    let stats = pid.map(|p| crate::fps::stats(c.frames(p))).unwrap_or_default();
    let latency = pid.and_then(|p| c.context.latency.summary(p)).and_then(|l| l.headline());
    let (dpc_count, dpc_max) = c.context.dpc_summary();
    Ok(Measure {
        score: r.score,
        fps: r.fps_avg.map(|v| v as f32).unwrap_or(stats.avg),
        low1: r.fps_low_1.map(|v| v as f32).unwrap_or(stats.low1),
        jitter: stats.jitter_ms,
        latency: latency.map(|l| l.0),
        latency_kind: latency.map_or(0, |l| l.1),
        wake_mean,
        wake_p99,
        wake_max,
        dpc_count,
        dpc_max,
        watts: (!watts.is_empty()).then(|| watts.iter().sum::<f32>() / watts.len() as f32),
    })
}

#[cfg(not(windows))]
fn run_once(_opts: Options, _stop: &AtomicBool) -> Result<Measure, String> {
    Err("Windows".into())
}

/// Ustawienie do testu: klucz, nazwa i czy zalecana wartość jest ustawiona.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub key: String,
    pub name: String,
    pub desc: &'static str,
    pub optimized: bool,
}

/// Ustawienia, które nie nadają się do testu na teście karty: sieć, mysz,
/// podświetlenie, start Windows i usługi (zmiana nie działa od razu albo
/// nie dotyczy testu).
const SKIP: &[&str] = &["nic_power", "nic_moderation", "nic_eee", "mouse_accel", "dynamic_lighting", "fast_startup", "sysmain", "mouse_background", "fth"];

/// Kandydaci z listy strony System: tylko bez restartu, z odczytanym stanem.
pub fn candidates(items: &[crate::tune::Item]) -> Vec<Candidate> {
    use crate::tune::State;
    items
        .iter()
        .filter(|i| !i.restart && !SKIP.contains(&i.key.as_str()) && !i.key.starts_with("msi:"))
        .filter_map(|i| {
            let optimized = match &i.state {
                State::Optimized(_) => true,
                State::Default(_) => false,
                _ => return None,
            };
            Some(Candidate { key: i.key.clone(), name: i.name.clone(), desc: i.desc, optimized })
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
pub struct Shared {
    pub running: bool,
    pub phase: String,
    pub message: Option<(String, bool)>,
    /// Postęp: przebiegi zrobione i wszystkie.
    pub done: usize,
    pub total: usize,
    pub saved: Saved,
}

pub struct Runner {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
}

impl Default for Runner {
    fn default() -> Self {
        Self { shared: Arc::new(Mutex::new(Shared { saved: Saved::load(), ..Default::default() })), stop: Arc::default() }
    }
}

impl Runner {
    pub fn shared(&self) -> Shared {
        self.shared.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    pub fn clear(&self) {
        if let Ok(mut s) = self.shared.lock() {
            if !s.running {
                s.saved.results.clear();
                s.saved.save();
            }
        }
    }

    pub fn start(&self, list: Vec<Candidate>, opts: Options, wake: impl Fn() + Send + Sync + 'static) {
        {
            let Ok(mut s) = self.shared.lock() else { return };
            if s.running || list.is_empty() {
                return;
            }
            s.running = true;
            s.message = None;
            s.done = 0;
            s.total = list.len() * RUNS * 2;
        }
        self.stop.store(false, Relaxed);
        let (shared, stop) = (self.shared.clone(), self.stop.clone());
        crate::spawn("setting-test", move || {
            let result = work(&shared, &stop, &list, opts, &wake);
            if let Ok(mut s) = shared.lock() {
                s.running = false;
                s.phase.clear();
                s.message = Some(match result {
                    Ok(()) => (tr("Test zakończony. Wszystkie ustawienia wróciły do stanu sprzed testu.", "Test finished. Every setting is back to its state from before the test.").to_owned(), false),
                    Err(e) => (e, true),
                });
                s.saved.save();
            }
            wake();
        });
    }
}

/// Szacowany czas testu (minuty) dla liczby ustawień.
pub fn minutes(settings: usize) -> u64 {
    (settings as u64 * RUNS as u64 * 2 * RUN_SECS).div_ceil(60)
}

/// Globalny limit FPS sterownika NVIDIA (Max Frame Rate) zdjęty na czas
/// testu - w trybie procesorowym Tune Mark dochodzi do limitu i ten
/// zasłania różnice. Poprzednia wartość wraca przy końcu testu, także po
/// przerwaniu i błędzie (Drop).
struct CapLift {
    /// Wartość ustawiona w profilu globalnym (`None` - wartość domyślna).
    previous: Option<Option<u32>>,
}

const NV_MAX_FRAME_RATE: u32 = 0x1083_5002;

impl CapLift {
    #[cfg(windows)]
    fn start() -> Self {
        use crate::nvcp::drs::{Drs, Location, Target};
        let lift = || -> Result<Option<Option<u32>>, String> {
            let mut drs = Drs::open(Arc::new(crate::nvcp::api::Api::load()?))?;
            let read = drs.get(&Target::Global, NV_MAX_FRAME_RATE)?;
            if read.as_ref().and_then(|r| r.value).unwrap_or(0) == 0 {
                return Ok(None);
            }
            let previous = read.filter(|r| r.location == Location::Current).and_then(|r| r.value);
            drs.set_many(&Target::Global, &[(NV_MAX_FRAME_RATE, 0)])?;
            Ok(Some(previous))
        };
        Self { previous: lift().ok().flatten() }
    }

    #[cfg(not(windows))]
    fn start() -> Self {
        Self { previous: None }
    }

    fn lifted(&self) -> bool {
        self.previous.is_some()
    }
}

impl Drop for CapLift {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(previous) = self.previous.take() {
            use crate::nvcp::drs::{Drs, Target};
            if let Ok(api) = crate::nvcp::api::Api::load() {
                if let Ok(mut drs) = Drs::open(Arc::new(api)) {
                    let _ = match previous {
                        Some(v) => drs.set_many(&Target::Global, &[(NV_MAX_FRAME_RATE, v)]),
                        None => drs.restore(&Target::Global, &[NV_MAX_FRAME_RATE]),
                    };
                }
            }
        }
    }
}

fn work(shared: &Arc<Mutex<Shared>>, stop: &AtomicBool, list: &[Candidate], opts: Options, wake: &impl Fn()) -> Result<(), String> {
    // Limit FPS sterownika zdejmujemy, chyba że to on jest testowany.
    let cap = (!list.iter().any(|c| c.key == "nv_fps_cap")).then(CapLift::start);
    if cap.as_ref().is_some_and(CapLift::lifted) {
        if let Ok(mut s) = shared.lock() {
            s.phase = tr("Globalny limit FPS sterownika zdjęty na czas testu", "Driver global FPS limit removed for the test").to_owned();
        }
        wake();
    }
    let set = |s: &mut Shared, phase: String| {
        s.phase = phase;
    };
    for c in list {
        let mut o = Outcome {
            key: c.key.clone(),
            name: c.name.clone(),
            to_optimized: !c.optimized,
            when: crate::fps::local_time(),
            load: opts.load,
            cpu_bound: opts.cpu_bound,
            ..Default::default()
        };
        // Naprzemiennie: bez zmiany, ze zmianą, bez zmiany, ze zmianą.
        'runs: for round in 0..RUNS {
            for changed in [false, true] {
                if stop.load(Relaxed) {
                    break 'runs;
                }
                if let Ok(mut s) = shared.lock() {
                    let variant = if changed { tr("ze zmianą", "changed") } else { tr("bez zmiany", "unchanged") };
                    set(&mut s, crate::trf!("{}: {} ({}/{})", "{}: {} ({}/{})", c.name, variant, round + 1, RUNS));
                }
                wake();
                if changed {
                    if let Err(e) = crate::tune::set(&c.key, !c.optimized) {
                        o.error = Some(e);
                        break 'runs;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
                let r = run_once(opts, stop);
                if changed {
                    // Powrót do stanu sprzed testu po każdym przebiegu ze zmianą.
                    if let Err(e) = crate::tune::set(&c.key, c.optimized) {
                        o.error = Some(crate::trf!("nie udało się przywrócić ustawienia: {e}", "could not restore the setting: {e}"));
                        break 'runs;
                    }
                }
                match r {
                    Ok(m) => {
                        if changed {
                            o.changed.push(m);
                        } else {
                            o.base.push(m);
                        }
                    }
                    Err(e) => {
                        o.error = Some(e);
                        break 'runs;
                    }
                }
                if let Ok(mut s) = shared.lock() {
                    s.done += 1;
                }
                wake();
            }
        }
        if let Ok(mut s) = shared.lock() {
            s.saved.results.retain(|r| r.key != o.key || r.load != o.load || r.cpu_bound != o.cpu_bound);
            s.saved.results.insert(0, o);
            s.saved.save();
        }
        wake();
        if stop.load(Relaxed) {
            return Err(tr("Test przerwany. Ustawienia wróciły do stanu sprzed testu.", "Test stopped. The settings are back to their state from before the test.").to_owned());
        }
    }
    Ok(())
}

// ----------------------------------- UI --------------------------------------

use eframe::egui::{self, RichText};

use crate::theme::{accent, muted, ok, warn};

/// Lista kandydatów wczytywana w tle (odczyt ustawień trwa kilka sekund).
#[derive(Default)]
pub struct Page {
    runner: Runner,
    list: Arc<Mutex<Option<Vec<Candidate>>>>,
    loading: bool,
    chosen: std::collections::BTreeSet<String>,
    opts: Options,
    was_running: bool,
}

impl Page {
    fn load_list(&mut self, ctx: &egui::Context) {
        if self.loading {
            return;
        }
        self.loading = true;
        let slot = self.list.clone();
        let ctx = ctx.clone();
        crate::spawn("setting-test-list", move || {
            #[cfg(windows)]
            let items = crate::tune::read_all(false);
            #[cfg(not(windows))]
            let items: Vec<crate::tune::Item> = Vec::new();
            if let Ok(mut s) = slot.lock() {
                *s = Some(candidates(&items));
            }
            ctx.request_repaint();
        });
    }

    /// Zwraca `true` po zakończonym teście (lista stanów ustawień do odświeżenia).
    pub fn ui(&mut self, ui: &mut egui::Ui, elevated: bool) -> bool {
        let sh = self.runner.shared();
        let mut finished = false;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.label(
                RichText::new(tr(
                    "Sprawdza, czy ustawienie naprawdę coś zmienia na tym komputerze. Dla każdego wybranego ustawienia test Tune Mark biegnie 4 razy naprzemiennie: bez zmiany, ze zmianą, bez zmiany, ze zmianą - naprzemienność usuwa wpływ nagrzewania, a dwa przebiegi wariantu pokazują rozrzut. W tle mierzone są: klatki i opóźnienie (jak na stronie FPS), reakcja systemu (wątek budzony co 1 ms - o ile Windows się spóźnia; od tego zależy też obsługa myszy), najdłuższe DPC/ISR sterowników i moc karty. Zmiana jest „wyraźna”, gdy przekracza próg i rozrzut między przebiegami. Po teście każde ustawienie wraca do stanu sprzed testu. Testowane są tylko ustawienia ze strony System działające bez restartu. Globalny limit FPS sterownika NVIDIA jest na czas testu zdejmowany i potem przywracany. Test zajmuje cały ekran - nie używaj w tym czasie komputera.",
                    "Checks whether a setting really changes anything on this computer. For each chosen setting the Tune Mark benchmark runs 4 times alternating: unchanged, changed, unchanged, changed - alternating removes the effect of warming up, and two runs per variant show the spread. In the background it measures frames and latency (as on the FPS page), system response (a thread woken every 1 ms - how late Windows is; mouse handling depends on the same), the longest driver DPC/ISR and GPU power. A change is \"clear\" when it exceeds both a threshold and the spread between runs. Afterwards every setting returns to its state from before the test. Only System page settings that work without a restart are tested. The NVIDIA driver's global FPS limit is removed for the test and restored afterwards. The benchmark takes the whole screen - do not use the computer meanwhile.",
                ))
                .small()
                .color(muted()),
            );
            ui.add_space(4.0);
            if !elevated {
                ui.label(RichText::new(tr("Test wymaga uprawnień administratora (pomiar ETW i zmiany ustawień).", "The test needs administrator rights (ETW measurement and setting changes).")).color(warn()));
            }
            let installed = tunemark::is_installed();
            if !installed {
                ui.label(RichText::new(tr("Potrzebny jest test Tune Mark - pobierz go w zakładce BENCH.", "The Tune Mark benchmark is needed - download it in the BENCH tab.")).color(warn()));
            }
            let list = self.list.lock().ok().and_then(|l| l.clone());
            let Some(list) = list else {
                self.load_list(ui.ctx());
                ui.label(RichText::new(tr("Odczytuję ustawienia...", "Reading settings...")).color(muted()));
                return;
            };

            if sh.running {
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr("Przerwij", "Stop")).clicked() {
                        self.runner.stop();
                    }
                    ui.spinner();
                    ui.label(RichText::new(crate::trf!("{} - przebieg {} z {}", "{} - run {} of {}", sh.phase, (sh.done + 1).min(sh.total), sh.total)).color(accent()));
                });
            } else {
                ui.label(RichText::new(tr("Ustawienia do testu", "Settings to test")).strong().color(accent()));
                egui::Grid::new("setting_test_list").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
                    for c in &list {
                        let mut on = self.chosen.contains(&c.key);
                        if ui.checkbox(&mut on, &c.name).on_hover_text(c.desc).changed() {
                            if on {
                                self.chosen.insert(c.key.clone());
                            } else {
                                self.chosen.remove(&c.key);
                            }
                        }
                        let state = if c.optimized { tr("teraz: zalecane - test sprawdzi powrót do oryginału", "now: recommended - the test checks going back to the original") } else { tr("teraz: oryginał - test sprawdzi zalecane", "now: original - the test checks the recommended value") };
                        ui.label(RichText::new(state).small().color(muted()));
                        ui.end_row();
                    }
                });
                ui.add_space(4.0);
                ui.checkbox(&mut self.opts.load, tr("Obciążenie w tle (udaje przeglądarkę i komunikator)", "Background load (imitates a browser and a messenger)"))
                    .on_hover_text(tr("Wątki po 3 ms pracy i 3 ms przerwy na czwartej części procesorów logicznych. Pokazuje, czy ustawienia harmonogramu i priorytetów chronią grę, gdy coś działa w tle.", "Threads working 3 ms and pausing 3 ms on a quarter of the logical processors. Shows whether scheduling and priority settings protect the game when something runs in the background."));
                ui.checkbox(&mut self.opts.cpu_bound, tr("Ograniczenie przez procesor (okno 640×360)", "CPU-bound (640×360 window)"))
                    .on_hover_text(tr("Karta graficzna ma mniej pracy, więc wynik zależy bardziej od procesora i Windows - zmiany ustawień systemu są lepiej widoczne. Wyniki z tym trybem porównuje się tylko między sobą.", "The graphics card has less work, so the result depends more on the CPU and Windows - system setting changes show better. Results in this mode are compared only with each other."));
                let n = self.chosen.len();
                ui.horizontal_wrapped(|ui| {
                    let ready = elevated && installed && n > 0;
                    let label = crate::trf!("Testuj ({} ustawień, ok. {} min)", "Test ({} settings, about {} min)", n, minutes(n));
                    if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                        let chosen: Vec<Candidate> = list.iter().filter(|c| self.chosen.contains(&c.key)).cloned().collect();
                        let ctx = ui.ctx().clone();
                        self.runner.start(chosen, self.opts, move || ctx.request_repaint());
                    }
                    if !sh.saved.results.is_empty() && ui.button(tr("Wyczyść wyniki", "Clear results")).clicked() {
                        self.runner.clear();
                    }
                });
                if let Some((text, error)) = &sh.message {
                    ui.label(RichText::new(text).color(if *error { warn() } else { ok() }));
                    finished = true;
                }
            }

            ui.add_space(8.0);
            for (i, o) in sh.saved.results.iter().enumerate() {
                results_ui(ui, o, i);
            }
        });
        // Odświeżenie stanów ustawień tylko raz, zaraz po teście.
        let _ = finished;
        let ended = self.was_running && !sh.running;
        self.was_running = sh.running;
        if ended {
            // Lista kandydatów od nowa - stany mogły się zmienić.
            self.loading = false;
            if let Ok(mut l) = self.list.lock() {
                *l = None;
            }
        }
        ended
    }
}

fn results_ui(ui: &mut egui::Ui, o: &Outcome, i: usize) {
    let (better, worse) = verdict(o);
    let (text, color) = match (better, worse) {
        _ if o.error.is_some() && o.changed.is_empty() => (tr("brak wyniku", "no result"), warn()),
        (0, 0) => (tr("bez wyraźnej różnicy", "no clear difference"), muted()),
        (_, 0) => (tr("lepiej", "better"), ok()),
        (0, _) => (tr("gorzej", "worse"), warn()),
        _ => (tr("mieszane", "mixed"), accent()),
    };
    let change = if o.to_optimized { tr("zalecane wobec oryginału", "recommended vs original") } else { tr("oryginał wobec zalecanego", "original vs recommended") };
    let mut opts = Vec::new();
    if o.load {
        opts.push(tr("obciążenie w tle", "background load"));
    }
    if o.cpu_bound {
        opts.push(tr("ograniczenie przez procesor", "CPU-bound"));
    }
    let opts = if opts.is_empty() { String::new() } else { format!(", {}", opts.join(", ")) };
    egui::CollapsingHeader::new(RichText::new(format!("{} - {}", o.name, text)).color(color).strong())
        .id_salt(("setting_test_result", i))
        .show(ui, |ui| {
            ui.label(RichText::new(format!("{} ({change}{opts})", o.when)).small().color(muted()));
            if let Some(e) = &o.error {
                ui.label(RichText::new(e).color(warn()));
            }
            egui::Grid::new(("setting_test_grid", i)).num_columns(4).spacing([16.0, 3.0]).striped(true).show(ui, |ui| {
                for h in ["", tr("Bez zmiany", "Unchanged"), tr("Ze zmianą", "Changed"), tr("Zmiana", "Change")] {
                    ui.label(RichText::new(h).strong().color(accent()));
                }
                ui.end_row();
                for (name, d, higher, unit) in metrics(o) {
                    let Some(d) = d else { continue };
                    let fmt = |v: f32| if unit.is_empty() && v >= 100.0 { format!("{v:.0}") } else if unit == " ms" { format!("{v:.2}{unit}") } else { format!("{v:.1}{unit}") };
                    ui.label(name);
                    ui.label(fmt(d.before));
                    ui.label(RichText::new(fmt(d.after)).strong());
                    let good = (d.pct > 0.0) == higher;
                    let color = if !d.clear { muted() } else if good { ok() } else { warn() };
                    let tag = if d.clear { "" } else { tr(" (w rozrzucie)", " (within spread)") };
                    ui.label(RichText::new(format!("{:+.1} %{tag}", d.pct)).color(color));
                    ui.end_row();
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_needs_more_than_threshold_and_spread() {
        // Rozrzut 1 %, zmiana 5 % - wyraźna.
        let d = diff(&[100.0, 101.0], &[105.0, 106.0], 2.0).unwrap();
        assert!(d.clear && (d.pct - 4.975).abs() < 0.01);
        // Zmiana 3 %, ale rozrzut 6 % - w rozrzucie.
        let d = diff(&[100.0, 106.0], &[106.0, 106.0], 2.0).unwrap();
        assert!(!d.clear);
        // Poniżej progu.
        assert!(!diff(&[100.0, 100.0], &[101.0, 101.0], 2.0).unwrap().clear);
        assert!(diff(&[], &[1.0], 2.0).is_none());
    }

    fn m(score: f64, wake_p99: f32, latency: f32) -> Measure {
        Measure { score, fps: score as f32 / 10.0, low1: 0.0, jitter: 0.0, latency: Some(latency), latency_kind: 2, wake_mean: 0.1, wake_p99, wake_max: 1.0, dpc_count: 0, dpc_max: 0.0, watts: None }
    }

    #[test]
    fn verdict_counts_clear_changes() {
        let o = Outcome { base: vec![m(3900.0, 0.50, 8.0), m(3905.0, 0.52, 8.1)], changed: vec![m(3902.0, 0.20, 7.0), m(3903.0, 0.21, 7.1)], ..Default::default() };
        // Reakcja systemu i opóźnienie lepiej, wynik bez zmian.
        assert_eq!(verdict(&o), (2, 0));
        let worse = Outcome { base: o.changed.clone(), changed: o.base.clone(), ..Default::default() };
        assert_eq!(verdict(&worse), (0, 2));
    }

    #[test]
    fn latency_compared_only_with_one_measure() {
        let mut o = Outcome { base: vec![m(1.0, 0.1, 8.0)], changed: vec![m(1.0, 0.1, 7.0)], ..Default::default() };
        o.changed[0].latency_kind = 1;
        let lat = metrics(&o).into_iter().find(|x| x.3 == " ms" && x.2 == false && x.0 == tr("Opóźnienie", "Latency")).unwrap();
        assert!(lat.1.is_none());
    }

    #[test]
    fn wake_statistics() {
        let mut v: Vec<f32> = (0..100).map(|i| i as f32 / 100.0).collect();
        let (mean, p99, max) = wake_stats(&mut v);
        assert!((mean - 0.495).abs() < 1e-4);
        assert_eq!((p99, max), (0.98, 0.99));
        assert_eq!(wake_stats(&mut []), (0.0, 0.0, 0.0));
    }

    #[test]
    fn candidates_skip_restart_and_side_effects() {
        use crate::tune::{Group, Item, State};
        let item = |key: &str, restart: bool, state: State| Item { key: key.into(), name: key.into(), desc: "", group: Group::Proven, restart, state, warning: None };
        let items = vec![
            item("game_mode", false, State::Default(String::new())),
            item("hvci", true, State::Default(String::new())),
            item("nic_power", false, State::Default(String::new())),
            item("pcie_aspm", false, State::Optimized(String::new())),
            item("mpo", false, State::Unsupported(String::new())),
        ];
        let c = candidates(&items);
        let keys: Vec<(&str, bool)> = c.iter().map(|c| (c.key.as_str(), c.optimized)).collect();
        assert_eq!(keys, [("game_mode", false), ("pcie_aspm", true)]);
    }

    #[test]
    fn time_estimate() {
        assert_eq!(minutes(1), 6);
        assert_eq!(minutes(10), 54);
    }
}

/// Test jednego ustawienia na żywo (4 przebiegi Tune Mark, przywraca stan):
/// `TC_KEY=game_mode cargo test setting_test_live -- --ignored --nocapture`.
#[cfg(all(test, windows))]
mod live {
    use super::*;

    #[test]
    #[ignore]
    fn setting_test_live() {
        let key = std::env::var("TC_KEY").unwrap_or_else(|_| "game_mode".into());
        let all = candidates(&crate::tune::read_all(false));
        let c = all.iter().find(|c| c.key == key).cloned().expect("candidate");
        eprintln!("candidate {c:?}");
        let shared = Arc::new(Mutex::new(Shared::default()));
        let stop = AtomicBool::new(false);
        let opts = Options { load: std::env::var("TC_LOAD").is_ok(), cpu_bound: std::env::var("TC_CPU").is_ok() };
        let r = work(&shared, &stop, &[c.clone()], opts, &|| {});
        eprintln!("work {r:?}");
        let s = shared.lock().unwrap();
        let o = &s.saved.results[0];
        eprintln!("error {:?}", o.error);
        for m in o.base.iter().map(|m| ("A", m)).chain(o.changed.iter().map(|m| ("B", m))) {
            eprintln!("{} {:?}", m.0, m.1);
        }
        for (name, d, higher, unit) in metrics(o) {
            eprintln!("{name}: {d:?} higher_better={higher} {unit}");
        }
        eprintln!("verdict {:?}", verdict(o));
        let after = candidates(&crate::tune::read_all(false)).into_iter().find(|x| x.key == key).map(|x| x.optimized);
        eprintln!("state restored: {}", after == Some(c.optimized));
    }
}

/// Zdjęcie i przywrócenie limitu FPS sterownika (bez testu Tune Mark):
/// `cargo test cap_lift_live -- --ignored --nocapture`.
#[cfg(all(test, windows))]
mod cap_live {
    use super::*;

    #[test]
    #[ignore]
    fn cap_lift_live() {
        use crate::nvcp::drs::{Drs, Target};
        let read = || {
            let drs = Drs::open(Arc::new(crate::nvcp::api::Api::load().unwrap())).unwrap();
            drs.get(&Target::Global, NV_MAX_FRAME_RATE).unwrap().map(|r| (r.value, r.location))
        };
        let before = read();
        let cap = CapLift::start();
        let during = read();
        drop(cap);
        let after = read();
        eprintln!("before {before:?} during {during:?} after {after:?}");
        assert_eq!(before, after);
    }
}
