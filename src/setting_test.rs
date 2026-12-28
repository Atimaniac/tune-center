//! Test ustawień na wbudowanym teście Tune Mark (TUNE > Test ustawień).
//!
//! Dla każdego wybranego ustawienia program robi przebieg rozgrzewkowy (nie liczy się), potem `PAIRS` par
//! przebiegów w kolejności ABBA (A B, B A, A B...; A - bez zmiany, B - ze zmianą).
//! Taka kolejność usuwa wpływ nagrzewania się karty i procesora (także liniowy
//! dryf w czasie). Zmianę liczymy ze średnich całych przebiegów (klatki w
//! przebiegu są od siebie zależne, więc nie są niezależnymi próbkami), z 95 %
//! przedziałem ufności z bootstrapu par przebiegów. Ustawienie jest „lepsze”
//! albo „gorsze” tylko wtedy, gdy przedział nie obejmuje zera i zmiana
//! przekracza próg praktycznego znaczenia. Po teście każde ustawienie wraca do
//! stanu sprzed testu.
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
//!   czwartej części procesorów logicznych.
//!
//! Tune Mark mierzy kartę graficzną: w oknie 640×360 karta dalej pracuje na
//! 96-97 %, a zegar rdzeni P 3,8 zamiast 4,2-5,0 GHz nie zmienia wyniku (RTX 5070,
//! i7-13850HX), dlatego strona nie ma trybu „ograniczenie przez procesor”.
//!
//! Testowane są tylko ustawienia ze strony System, które działają bez
//! restartu komputera.

use serde::{Deserialize, Serialize};

/// Pary przebiegów (w każdej jeden bez zmiany i jeden ze zmianą), kolejność ABBA.
pub const PAIRS: usize = 3;
/// Losowania bootstrapu przedziału ufności.
const BOOT: usize = 2000;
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
    /// Zacięcia w przebiegu (próg zależny od tempa, jak na stronie FPS).
    #[serde(default)]
    pub hitches: u32,
    /// Wynik procesora (benchmark CPU): jeden wątek i wszystkie wątki.
    #[serde(default)]
    pub cpu_single: Option<f64>,
    #[serde(default)]
    pub cpu_multi: Option<f64>,
    /// Łączny czas DPC/ISR od 0,25 ms w przebiegu (ms) - jak w pomiarze FPS.
    #[serde(default)]
    pub dpc_total: f32,
    /// Najdłuższe czekanie wątku testu na procesor (ms) - diagnostyka z pomiaru FPS.
    #[serde(default)]
    pub wait_max: f32,
    /// 95. percentyl czasu klatki w przebiegu (ms); brak w wynikach starszych wersji.
    #[serde(default)]
    pub frame_p95: Option<f32>,
}

/// Wynik jednego ustawienia.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub key: String,
    pub name: String,
    /// Wariant ze zmianą to wartość zalecana (`true`) albo powrót do
    /// oryginału, gdy zalecana była już ustawiona (`false`).
    pub to_optimized: bool,
    /// Przebiegi bez zmiany i ze zmianą; `base[i]` i `changed[i]` są z tej samej pary.
    pub base: Vec<Measure>,
    pub changed: Vec<Measure>,
    #[serde(default)]
    pub error: Option<String>,
    /// Kiedy (tekst lokalny) i z jakimi opcjami.
    #[serde(default)]
    pub when: String,
    #[serde(default)]
    pub load: bool,
    /// Wynik starszej wersji programu z okna 640×360 (usunięta opcja).
    #[serde(default, alias = "cpu_bound")]
    pub small_window: bool,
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

/// Porównanie jednej miary: zmiana w procentach (ze zmianą wobec bez), jej
/// 95 % przedział ufności, czy efekt jest dowiedziony (przedział nie obejmuje
/// zera) i czy jest wyraźny - dowiedziony i większy niż próg.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Diff {
    pub before: f32,
    pub after: f32,
    pub pct: f32,
    /// 95 % przedział ufności zmiany (%); brak, gdy wariant ma mniej niż 2 przebiegi.
    pub ci: Option<(f32, f32)>,
    pub proven: bool,
    pub clear: bool,
}

/// Wartości jednej miary: jedna na przebieg (średnia albo percentyl z całego
/// przebiegu). Próg to minimalna zmiana o praktycznym znaczeniu (%).
pub fn diff(base: &[f32], changed: &[f32], threshold_pct: f32) -> Option<Diff> {
    let mean = |v: &[f32]| (!v.is_empty()).then(|| v.iter().sum::<f32>() / v.len() as f32);
    let (b, a) = (mean(base)?, mean(changed)?);
    if b <= 0.0 {
        return None;
    }
    let pct = (a / b - 1.0) * 100.0;
    let ci = interval(base, changed, b as f64);
    let proven = ci.is_some_and(|(lo, hi)| lo > 0.0 || hi < 0.0);
    Some(Diff { before: b, after: a, pct, ci, proven, clear: proven && pct.abs() > threshold_pct })
}

/// 95 % przedział ufności różnicy średnich (ze zmianą - bez zmiany) w %
/// średniej `b`: bootstrap percentylowy po przebiegach. Przy równej liczbie
/// przebiegów losowane są całe pary (ten sam indeks z obu wariantów - pary
/// ABBA dzielą warunki), inaczej każdy wariant osobno. Ziarno stałe, więc
/// wynik jest powtarzalny. Przy 3 parach dolna i górna granica to w praktyce
/// najmniejsza i największa różnica w parze: efekt jest dowiedziony, gdy
/// wszystkie pary pokazują zmianę w tę samą stronę.
pub fn interval(base: &[f32], changed: &[f32], b: f64) -> Option<(f32, f32)> {
    if base.len() < 2 || changed.len() < 2 || b <= 0.0 {
        return None;
    }
    let paired = base.len() == changed.len();
    // xorshift64 - wystarczy do losowania indeksów, bez dodatkowych bibliotek.
    let mut rng = 0x2545_F491_4F6C_DD1Du64;
    let mut pick = |n: usize| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng % n as u64) as usize
    };
    let mut est = Vec::with_capacity(BOOT);
    for _ in 0..BOOT {
        let (mut sa, mut sb) = (0.0f64, 0.0f64);
        if paired {
            for _ in 0..base.len() {
                let k = pick(base.len());
                sa += base[k] as f64;
                sb += changed[k] as f64;
            }
        } else {
            for _ in 0..base.len() {
                sa += base[pick(base.len())] as f64;
            }
            for _ in 0..changed.len() {
                sb += changed[pick(changed.len())] as f64;
            }
        }
        est.push((sb / changed.len() as f64 - sa / base.len() as f64) / b * 100.0);
    }
    est.sort_by(f64::total_cmp);
    let q = |p: f64| est[((est.len() - 1) as f64 * p).round() as usize] as f32;
    Some((q(0.025), q(0.975)))
}

/// Kolejność przebiegów (`false` - bez zmiany, `true` - ze zmianą): pary na
/// zmianę AB i BA, czyli A B B A A B... Każda para daje jeden przebieg wariantu.
pub fn order(pairs: usize) -> Vec<bool> {
    (0..pairs).flat_map(|i| if i % 2 == 0 { [false, true] } else { [true, false] }).collect()
}

/// 95. percentyl czasu klatki (ms); przerwy od 1 s pomijane jak w `fps::stats`.
pub fn frame_p95(frame_ms: &[f32]) -> Option<f32> {
    let mut v: Vec<f32> = frame_ms.iter().copied().filter(|v| *v > 0.0 && *v < 1000.0).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    Some(v[((v.len() - 1) as f32 * 0.95).round() as usize])
}

/// Miary do porównania: (nazwa, wartości, próg %, więcej = lepiej, jednostka).
pub fn metrics(o: &Outcome) -> Vec<(&'static str, Option<Diff>, bool, &'static str)> {
    use crate::i18n::tr;
    let col = |v: &[Measure], f: &dyn Fn(&Measure) -> Option<f32>| v.iter().filter_map(f).collect::<Vec<f32>>();
    // Przy równej liczbie przebiegów pary zostają razem (bootstrap losuje
    // całe pary); para bez wartości po jednej stronie odpada w całości.
    let d = |f: &dyn Fn(&Measure) -> Option<f32>, th: f32| {
        if o.base.len() == o.changed.len() {
            let (b, c): (Vec<f32>, Vec<f32>) = o.base.iter().zip(&o.changed).filter_map(|(x, y)| Some((f(x)?, f(y)?))).unzip();
            diff(&b, &c, th)
        } else {
            diff(&col(&o.base, f), &col(&o.changed, f), th)
        }
    };
    // Opóźnienie porównujemy tylko tą samą miarą we wszystkich przebiegach.
    let kinds: Vec<u8> = o.base.iter().chain(&o.changed).filter(|m| m.latency.is_some()).map(|m| m.latency_kind).collect();
    let same_kind = !kinds.is_empty() && kinds.iter().all(|k| *k == kinds[0]);
    vec![
        (tr("Wynik testu", "Benchmark score"), d(&|m| Some(m.score as f32), 2.0), true, ""),
        (tr("Średni FPS", "Average FPS"), d(&|m| Some(m.fps).filter(|v| *v > 0.0), 2.0), true, ""),
        ("1% low", d(&|m| Some(m.low1).filter(|v| *v > 0.0), 3.0), true, ""),
        (tr("Czas klatki (95%)", "Frame time (95%)"), d(&|m| m.frame_p95, 3.0), false, " ms"),
        (tr("Płynność", "Smoothness"), d(&|m| Some(m.jitter).filter(|v| *v > 0.0), 5.0), false, " ms"),
        (tr("Opóźnienie", "Latency"), if same_kind { d(&|m| m.latency, 5.0) } else { None }, false, " ms"),
        (tr("Reakcja systemu (średnio)", "System response (mean)"), d(&|m| Some(m.wake_mean), 10.0), false, " ms"),
        (tr("Reakcja systemu (99%)", "System response (99%)"), d(&|m| Some(m.wake_p99), 10.0), false, " ms"),
        (tr("Najdłuższe DPC/ISR", "Longest DPC/ISR"), d(&|m| Some(m.dpc_max).filter(|v| *v > 0.0), 15.0), false, " ms"),
        (tr("Moc karty", "GPU power"), d(&|m| m.watts, 3.0), false, " W"),
        (tr("Zacięcia", "Hitches"), d(&|m| Some(m.hitches as f32), 25.0), false, ""),
        (tr("DPC/ISR od 0,25 ms (liczba)", "DPC/ISR over 0.25 ms (count)"), d(&|m| Some(m.dpc_count as f32).filter(|v| *v > 0.0), 15.0), false, ""),
        (tr("DPC/ISR łącznie", "DPC/ISR total"), d(&|m| Some(m.dpc_total).filter(|v| *v > 0.0), 15.0), false, " ms"),
        (tr("Czekanie na procesor (najdłuższe)", "Waiting for the CPU (longest)"), d(&|m| Some(m.wait_max).filter(|v| *v > 0.0), 25.0), false, " ms"),
        (tr("Procesor: 1 wątek", "CPU: 1 thread"), d(&|m| m.cpu_single.map(|v| v as f32), 2.0), true, ""),
        (tr("Procesor: wszystkie wątki", "CPU: all threads"), d(&|m| m.cpu_multi.map(|v| v as f32), 2.0), true, ""),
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
    /// Okno 640×360 - tylko w testach deweloperskich.
    pub small_window: bool,
    /// Po Tune Mark także benchmark procesora (test wszystkich ustawień naraz).
    pub cpu_bench: bool,
    /// NVIDIA Reflex w Tune Mark (argument `-TCBenchReflex`): 0 - same znaczniki
    /// opóźnienia, 1 - tryb niskiego opóźnienia; `None` - test bez Reflex.
    pub reflex: Option<u8>,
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
    let mut args: Vec<String> = if opts.small_window { vec!["-ResX=640".into(), "-ResY=360".into(), "-windowed".into()] } else { Vec::new() };
    args.extend(opts.reflex.map(|mode| format!("-TCBenchReflex={mode}")));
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
    let mut c = trace.collector.lock().map_err(|_| "trace".to_owned())?;
    // Proces testu: najwięcej wyświetlonych klatek.
    let pid = c.counts().into_iter().max_by_key(|(_, n)| *n).map(|(p, _)| p);
    let stats = pid.map(|p| crate::fps::stats(c.frames(p))).unwrap_or_default();
    let p95 = pid.and_then(|p| frame_p95(c.frames(p)));
    let latency = pid.and_then(|p| c.context.latency.summary(p)).and_then(|l| l.headline());
    let (dpc_count, dpc_max) = c.context.dpc_summary();
    let hitches = pid.map(|p| c.hitch_count(p)).unwrap_or(0);
    let dpc_total = c.context.dpc_total_ms();
    let wait_max = pid
        .map(|p| {
            let owners = crate::fps_watch::thread_owners();
            let mut s = std::mem::take(&mut c.context.sched);
            s.resolve(&owners, std::iter::empty());
            crate::stutter::starved(&s, p, i64::MIN, i64::MAX).map_or(0.0, |w| w.0)
        })
        .unwrap_or(0.0);
    drop(c);
    let cpu = opts.cpu_bench.then(crate::bench::run_scores);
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
        hitches,
        cpu_single: cpu.and_then(|s| s.single),
        cpu_multi: cpu.and_then(|s| s.multi),
        dpc_total,
        wait_max,
        frame_p95: p95,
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
    /// Test wszystkich ustawień naraz: klucze pozycji ustawionych przez program.
    pub group: Vec<String>,
    /// Plan zasilania wariantu z ustawieniami programu (GUID); brak - plan aktywny
    /// przed testem. `e_unpark` - w tym planie bez parkowania rdzeni E.
    pub plan_a: Option<String>,
    pub e_unpark: bool,
}

/// Klucz testu wszystkich ustawień naraz (Tune Center wobec ustawień Windows).
pub const ALL: &str = "all";
/// Klucz testu NVIDIA Reflex w Tune Mark: to ustawienie samego testu, w systemie nic się nie zmienia.
pub const REFLEX: &str = "reflex";
/// Pierwsza wersja Tune Mark z argumentem `-TCBenchReflex`.
const REFLEX_SINCE: [u32; 2] = [1, 2];

/// Czy wersja Tune Mark ma Reflex.
pub fn has_reflex(version: &str) -> bool {
    crate::update::parse_version(version).is_some_and(|v| v.as_slice() >= REFLEX_SINCE.as_slice())
}

/// Test Reflex: przebiegi „bez zmiany” wysyłają same znaczniki opóźnienia (Reflex
/// wyłączony), przebiegi „ze zmianą” włączają tryb niskiego opóźnienia. Dostępny
/// z Tune Mark od 1.2 na karcie NVIDIA.
pub fn reflex_candidate(tunemark_version: Option<&str>, nvidia: bool) -> Option<Candidate> {
    (nvidia && tunemark_version.is_some_and(has_reflex)).then(|| Candidate {
        key: REFLEX.to_owned(),
        name: tr("NVIDIA Reflex w Tune Mark (wyłączony wobec włączonego)", "NVIDIA Reflex in Tune Mark (off versus on)").to_owned(),
        desc: tr(
            "Mierzy, ile na tym komputerze daje NVIDIA Reflex. Tune Mark biegnie na zmianę z Reflex wyłączonym i włączonym; w obu wariantach wysyła znaczniki, więc porównywane jest opóźnienie od początku klatki do obrazu na ekranie, a nie sam odcinek Present → ekran. To ustawienie samego testu - w systemie i sterowniku nic się nie zmienia. Największą różnicę widać, gdy kartę graficzną ogranicza obciążenie (bez trybu „Ograniczenie przez procesor”).",
            "Measures what NVIDIA Reflex gives on this computer. Tune Mark runs in turns with Reflex off and on; both variants send the markers, so the latency from the start of a frame to the picture on screen is compared, not just the Present → screen part. It is a setting of the benchmark itself - nothing changes in the system or the driver. The difference is largest when the graphics card is the limit (without the \"CPU-bound\" mode).",
        ),
        optimized: false,
        group: Vec::new(),
        plan_a: None,
        e_unpark: false,
    })
}
/// Jak `ALL`, ale wariant programu na planie „Intel Power Plan” bez parkowania rdzeni E.
pub const ALL_INTEL: &str = "all_intel";
/// Ustawienia procesora: podgrupa i minimalna liczba niezaparkowanych rdzeni E (CPMINCORES1).
const SUB_PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
const E_PARKING: &str = "0cc5b647-c1df-4637-891a-dec35c318584";

/// Ustawienia pomijane w teście wszystkich naraz: sieć (zmiana zrywa połączenie)
/// i usługi.
const ALL_SKIP: &[&str] = &["nic_power", "nic_moderation", "nic_eee", "fast_startup", "sysmain", "nv_telemetry"];

/// Plan zasilania Zrównoważony (domyślny Windows).
const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

/// Ustawienia, które nie nadają się do testu na teście karty: sieć, mysz,
/// podświetlenie, start Windows i usługi (zmiana nie działa od razu albo
/// nie dotyczy testu).
const SKIP: &[&str] = &["nic_power", "nic_moderation", "nic_eee", "mouse_accel", "dynamic_lighting", "fast_startup", "sysmain", "mouse_background", "fth", "audio_latency", "nv_telemetry"];

/// Kandydaci z listy strony System: tylko bez restartu, z odczytanym stanem.
pub fn candidates(items: &[crate::tune::Item]) -> Vec<Candidate> {
    use crate::tune::State;
    items
        .iter()
        .filter(|i| !i.restart && !SKIP.contains(&i.key.as_str()) && !i.key.starts_with("msi:") && !i.key.starts_with("spread:"))
        .filter_map(|i| {
            let optimized = match &i.state {
                State::Optimized(_) => true,
                State::Default(_) => false,
                _ => return None,
            };
            Some(Candidate { key: i.key.clone(), name: i.name.clone(), desc: i.desc, optimized, group: Vec::new(), plan_a: None, e_unpark: false })
        })
        .collect()
}

/// Test wszystkich ustawień naraz: pozycje bez restartu ustawione teraz na
/// wartość zalecaną. Wariant „ze zmianą” to ustawienia Windows: te pozycje
/// wracają do wartości sprzed programu, a plan zasilania - do Zrównoważonego.
pub fn all_candidate(items: &[crate::tune::Item]) -> Option<Candidate> {
    use crate::tune::State;
    let group: Vec<String> = items
        .iter()
        .filter(|i| !i.restart && matches!(i.state, State::Optimized(_)) && !ALL_SKIP.contains(&i.key.as_str()))
        .map(|i| i.key.clone())
        .collect();
    (!group.is_empty()).then(|| Candidate {
        key: ALL.into(),
        name: crate::trf!(
            "Wszystkie ustawienia Tune Center naraz ({}) wobec ustawień Windows",
            "All Tune Center settings at once ({}) against Windows settings",
            group.len()
        ),
        desc: crate::i18n::tr(
            "Porównuje obecny stan komputera z ustawieniami Windows: wszystkie pozycje strony System działające bez restartu, które program ustawił, wracają na czas przebiegu do wartości sprzed programu, a plan zasilania do Zrównoważonego. Ustawienia wymagające restartu (np. Memory Integrity, MSI) i zakładki CPU/GPU zostają bez zmian. Poza Tune Mark mierzy też wynik procesora. Po teście wszystko wraca.",
            "Compares the computer's current state with Windows settings: every System page item that works without a restart and was set by the program returns to its pre-program value for the run, and the power plan to Balanced. Settings that need a restart (e.g. Memory Integrity, MSI) and the CPU/GPU tabs stay unchanged. Besides Tune Mark it also measures the processor score. Everything returns afterwards.",
        ),
        optimized: true,
        group,
        plan_a: None,
        e_unpark: false,
    })
}

/// Test wszystkich ustawień naraz z planem „Intel Power Plan” Tune Center bez
/// parkowania rdzeni E (gdy plan jest zainstalowany).
pub fn all_intel_candidate(items: &[crate::tune::Item]) -> Option<Candidate> {
    let plan = crate::tune::power::Guid::parse(crate::tune_plan::INTEL.guid);
    if crate::tune::power::name(&plan).is_empty() {
        return None;
    }
    let mut c = all_candidate(items)?;
    c.key = ALL_INTEL.into();
    c.name = crate::trf!(
        "Wszystkie ustawienia Tune Center naraz ({}) + Intel Power Plan bez parkowania rdzeni E, wobec ustawień Windows",
        "All Tune Center settings at once ({}) + Intel Power Plan without E-core parking, against Windows settings",
        c.group.len()
    );
    c.plan_a = Some(crate::tune_plan::INTEL.guid.into());
    c.e_unpark = true;
    Some(c)
}

/// Przełącza testowane ustawienie: pojedyncze albo (test wszystkich naraz)
/// całą grupę i plan zasilania. `optimized` - stan z ustawieniami programu.
/// `plan` - plan zasilania z ustawieniami programu (przywracany).
fn apply(c: &Candidate, optimized: bool, plan: Option<&crate::tune::power::Guid>) -> Result<(), String> {
    use crate::tune::power::{self, Guid};
    // Reflex to argument testu, nie ustawienie systemu.
    if c.key == REFLEX {
        return Ok(());
    }
    if c.key != ALL && c.key != ALL_INTEL {
        return crate::tune::set(&c.key, optimized);
    }
    let mut errors = Vec::new();
    let mut set_group = |on: bool, errors: &mut Vec<String>| {
        for key in &c.group {
            if let Err(e) = crate::tune::set(key, on) {
                errors.push(format!("{key}: {e}"));
            }
        }
    };
    if optimized {
        // Ustawienia programu zapisują się w aktywnym planie (Zrównoważony z
        // wariantu Windows), potem plan wariantu programu.
        set_group(true, &mut errors);
        let a_plan = c.plan_a.as_deref().map(Guid::parse).or(plan.copied());
        if let Some(g) = a_plan {
            if let Err(e) = power::set_active(&g) {
                errors.push(e);
            }
            if c.e_unpark {
                if let Err(e) = power::write_ac_in(&g, &Guid::parse(SUB_PROCESSOR), &Guid::parse(E_PARKING), 100) {
                    errors.push(e);
                }
            }
        }
    } else {
        // Najpierw plan Zrównoważony, potem powrót ustawień - zapisują się w nim.
        if let Err(e) = power::set_active(&Guid::parse(BALANCED)) {
            errors.push(e);
        }
        set_group(false, &mut errors);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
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
            s.total = list.len() * (PAIRS * 2 + 1);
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
    (settings as u64 * (PAIRS as u64 * 2 + 1) * RUN_SECS).div_ceil(60)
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
        // Plan zasilania z ustawieniami programu (test wszystkich naraz go przełącza).
        let plan = crate::tune::power::active();
        let reflex = c.key == REFLEX;
        // Test Reflex: rozgrzewka i przebiegi „bez zmiany” z samymi znacznikami.
        let opts = Options { cpu_bench: c.key == ALL || c.key == ALL_INTEL, reflex: reflex.then_some(0), ..opts };
        // Wariant programu na innym planie: zapamiętane parkowanie rdzeni E tego planu.
        let a_plan = c.plan_a.as_deref().map(crate::tune::power::Guid::parse);
        let e_orig = a_plan.and_then(|g| {
            crate::tune::power::read_ac_in(&g, &crate::tune::power::Guid::parse(SUB_PROCESSOR), &crate::tune::power::Guid::parse(E_PARKING))
        });
        let mut o = Outcome {
            key: c.key.clone(),
            name: c.name.clone(),
            to_optimized: !c.optimized,
            when: crate::fps::local_time(),
            load: opts.load,
            small_window: opts.small_window,
            ..Default::default()
        };
        // Wariant programu z innym planem trzeba włączyć przed pierwszym przebiegiem.
        if a_plan.is_some() {
            if let Err(e) = apply(c, true, plan.as_ref()) {
                o.error = Some(e);
            }
        }
        // Rozgrzewka (nie liczy się): pierwszy przebieg wychodzi o kilka %
        // gorzej niż kolejne (zmierzone: ok. 4 % niższy wynik Tune Mark), co
        // zawyżało każdą zmianę testowaną po nim.
        if !stop.load(Relaxed) {
            if let Ok(mut s) = shared.lock() {
                set(&mut s, crate::trf!("{}: rozgrzewka (nie liczy się)", "{}: warm-up (not counted)", c.name));
            }
            wake();
            if let Err(e) = run_once(opts, stop) {
                o.error = Some(e);
            }
            if let Ok(mut s) = shared.lock() {
                s.done += 1;
            }
            wake();
        }
        // Pary w kolejności ABBA: bez zmiany, ze zmianą, ze zmianą, bez zmiany...
        let runs = if o.error.is_some() { Vec::new() } else { order(PAIRS) };
        for (i, changed) in runs.into_iter().enumerate() {
            if stop.load(Relaxed) {
                break;
            }
            if let Ok(mut s) = shared.lock() {
                let variant = if changed { tr("ze zmianą", "changed") } else { tr("bez zmiany", "unchanged") };
                set(&mut s, crate::trf!("{}: {} ({}/{})", "{}: {} ({}/{})", c.name, variant, i + 1, PAIRS * 2));
            }
            wake();
            if changed {
                if let Err(e) = apply(c, !c.optimized, plan.as_ref()) {
                    o.error = Some(e);
                    break;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
            let r = run_once(Options { reflex: reflex.then_some(changed as u8), ..opts }, stop);
            if changed {
                // Powrót do stanu sprzed testu po każdym przebiegu ze zmianą.
                if let Err(e) = apply(c, c.optimized, plan.as_ref()) {
                    o.error = Some(crate::trf!("nie udało się przywrócić ustawienia: {e}", "could not restore the setting: {e}"));
                    break;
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
                    break;
                }
            }
            if let Ok(mut s) = shared.lock() {
                s.done += 1;
            }
            wake();
        }
        // Po teście: plan sprzed testu i parkowanie rdzeni E planu wariantu jak przed nim.
        if let Some(g) = a_plan {
            if let Some(p) = plan {
                let _ = crate::tune::power::set_active(&p);
            }
            if let Some(v) = e_orig {
                let _ = crate::tune::power::write_ac_in(&g, &crate::tune::power::Guid::parse(SUB_PROCESSOR), &crate::tune::power::Guid::parse(E_PARKING), v);
            }
        }
        if let Ok(mut s) = shared.lock() {
            s.saved.results.retain(|r| r.key != o.key || r.load != o.load || r.small_window != o.small_window);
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
            // Na początku listy: wszystkie ustawienia programu naraz wobec Windows.
            let nvidia = crate::shaders::pick_adapter().is_ok_and(|a| a.1 == crate::shaders::Vendor::Nvidia);
            let reflex = reflex_candidate(tunemark::installed_version().as_deref(), nvidia);
            let list: Vec<Candidate> = all_candidate(&items).into_iter().chain(all_intel_candidate(&items)).chain(reflex).chain(candidates(&items)).collect();
            if let Ok(mut s) = slot.lock() {
                *s = Some(list);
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
                    "Sprawdza, czy ustawienie naprawdę coś zmienia na tym komputerze. Dla każdego wybranego ustawienia test Tune Mark biegnie najpierw raz na rozgrzewkę (nie liczy się - pierwszy przebieg wychodzi o kilka % gorzej), potem 6 razy w kolejności ABBA: bez zmiany, ze zmianą, ze zmianą, bez zmiany, bez zmiany, ze zmianą - taka kolejność usuwa wpływ nagrzewania. W tle mierzone są: klatki i opóźnienie (jak na stronie FPS), reakcja systemu (wątek budzony co 1 ms - o ile Windows się spóźnia; od tego zależy też obsługa myszy), najdłuższe DPC/ISR sterowników i moc karty. Zmiana liczona jest ze średnich całych przebiegów, z 95 % przedziałem ufności (bootstrap par przebiegów). Jest „wyraźna”, gdy przedział nie obejmuje zera i zmiana przekracza próg; gdy obejmuje zero - brak dowiedzionego efektu. Po teście każde ustawienie wraca do stanu sprzed testu. Testowane są tylko ustawienia ze strony System działające bez restartu. Globalny limit FPS sterownika NVIDIA jest na czas testu zdejmowany i potem przywracany. Test zajmuje cały ekran - nie używaj w tym czasie komputera.",
                    "Checks whether a setting really changes anything on this computer. For each chosen setting the Tune Mark benchmark first runs once to warm up (not counted - the first run comes out a few % worse), then 6 times in ABBA order: unchanged, changed, changed, unchanged, unchanged, changed - this order removes the effect of warming up. In the background it measures frames and latency (as on the FPS page), system response (a thread woken every 1 ms - how late Windows is; mouse handling depends on the same), the longest driver DPC/ISR and GPU power. The change is computed from whole-run averages, with a 95 % confidence interval (bootstrap over run pairs). It is \"clear\" when the interval excludes zero and the change exceeds a threshold; when the interval includes zero - no proven effect. Afterwards every setting returns to its state from before the test. Only System page settings that work without a restart are tested. The NVIDIA driver's global FPS limit is removed for the test and restored afterwards. The benchmark takes the whole screen - do not use the computer meanwhile.",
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
            if tunemark::installed_version().is_some_and(|v| !has_reflex(&v)) {
                ui.label(
                    RichText::new(tr(
                        "Test NVIDIA Reflex wymaga Tune Mark 1.2 lub nowszego - zaktualizuj test w zakładce BENCH.",
                        "The NVIDIA Reflex test needs Tune Mark 1.2 or newer - update the benchmark in the BENCH tab.",
                    ))
                    .small()
                    .color(muted()),
                );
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
                        let state = if c.key == REFLEX {
                            tr("ustawienie samego testu: Reflex wyłączony wobec włączonego - w systemie nic się nie zmienia", "a setting of the benchmark itself: Reflex off versus on - nothing changes in the system")
                        } else if c.optimized { tr("teraz: zalecane - test sprawdzi powrót do oryginału", "now: recommended - the test checks going back to the original") } else { tr("teraz: oryginał - test sprawdzi zalecane", "now: original - the test checks the recommended value") };
                        ui.label(RichText::new(state).small().color(muted()));
                        ui.end_row();
                    }
                });
                ui.add_space(4.0);
                ui.checkbox(&mut self.opts.load, tr("Obciążenie w tle (udaje przeglądarkę i komunikator)", "Background load (imitates a browser and a messenger)"))
                    .on_hover_text(tr("Wątki po 3 ms pracy i 3 ms przerwy na czwartej części procesorów logicznych. Pokazuje, czy ustawienia harmonogramu i priorytetów chronią grę, gdy coś działa w tle.", "Threads working 3 ms and pausing 3 ms on a quarter of the logical processors. Shows whether scheduling and priority settings protect the game when something runs in the background."));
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
    if o.small_window {
        opts.push(tr("okno 640×360", "640×360 window"));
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
                    // Np. „+3.1 % (95 %: +1.2…+5.0)”; bez dowodu albo poniżej progu - dopisek.
                    let ci = d.ci.map(|(lo, hi)| format!(" (95 %: {lo:+.1}…{hi:+.1})")).unwrap_or_default();
                    let tag = if !d.proven {
                        tr(" - brak dowiedzionego efektu", " - no proven effect")
                    } else if !d.clear {
                        tr(" - poniżej progu", " - below threshold")
                    } else {
                        ""
                    };
                    ui.label(RichText::new(format!("{:+.1} %{ci}{tag}", d.pct)).color(color));
                    ui.end_row();
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflex_test_needs_tune_mark_1_2_and_nvidia() {
        assert!(!has_reflex("1.1") && has_reflex("1.2") && has_reflex("1.2.1") && has_reflex("2.0") && !has_reflex("x"));
        assert!(reflex_candidate(Some("1.1"), true).is_none());
        assert!(reflex_candidate(Some("1.2"), false).is_none());
        assert!(reflex_candidate(None, true).is_none());
        let c = reflex_candidate(Some("1.2"), true).unwrap();
        // Zmiana to włączenie Reflex; w systemie nic nie jest ustawiane.
        assert_eq!((c.key.as_str(), c.optimized), (REFLEX, false));
        assert_eq!(apply(&c, true, None), Ok(()));
    }

    #[test]
    fn diff_needs_proven_effect_above_threshold() {
        // Wszystkie pary +4..+5 % - dowiedzione i ponad próg.
        let d = diff(&[100.0, 101.0, 99.0], &[105.0, 106.0, 103.5], 2.0).unwrap();
        assert!(d.proven && d.clear && (d.pct - 4.83).abs() < 0.01);
        let (lo, hi) = d.ci.unwrap();
        assert!(lo > 0.0 && lo <= d.pct && hi >= d.pct);
        // Średnio +3 %, ale jedna para w drugą stronę - brak dowodu.
        let d = diff(&[100.0, 100.0, 100.0], &[106.0, 105.0, 98.0], 2.0).unwrap();
        assert!(!d.proven && !d.clear);
        // Dowiedzione, ale poniżej progu praktycznego znaczenia.
        let d = diff(&[100.0, 100.0, 100.0], &[101.0, 101.2, 100.9], 2.0).unwrap();
        assert!(d.proven && !d.clear);
        // Jeden przebieg wariantu - nie ma przedziału ani dowodu.
        let d = diff(&[100.0], &[110.0], 2.0).unwrap();
        assert!(d.ci.is_none() && !d.clear);
        assert!(diff(&[], &[1.0], 2.0).is_none());
    }

    #[test]
    fn bootstrap_interval() {
        // Sam szum (te same wartości w obu wariantach, inaczej sparowane) - przedział obejmuje 0.
        let noise = [100.2, 99.1, 100.9, 99.6, 100.4, 99.8];
        let shuffled = [99.8, 100.9, 99.1, 100.4, 100.2, 99.6];
        let (lo, hi) = interval(&noise, &shuffled, 100.0).unwrap();
        assert!(lo < 0.0 && hi > 0.0, "{lo} {hi}");
        let (lo, hi) = interval(&noise[..3], &noise[3..], 100.0).unwrap();
        assert!(lo < 0.0 && hi > 0.0, "{lo} {hi}");
        // Wyraźne przesunięcie o 5 - przedział nie obejmuje 0.
        let shifted: Vec<f32> = noise.iter().map(|v| v + 5.0).collect();
        let (lo, hi) = interval(&noise, &shifted, 100.0).unwrap();
        assert!(lo > 0.0 && hi >= lo && (lo - 5.0).abs() < 0.01 && (hi - 5.0).abs() < 0.01);
        let (lo, _) = interval(&noise[..3], &shifted[..4], 100.0).unwrap();
        assert!(lo > 0.0);
        // Powtarzalny (stałe ziarno) i za mało przebiegów - brak przedziału.
        assert_eq!(interval(&noise, &shuffled, 100.0), interval(&noise, &shuffled, 100.0));
        assert_eq!(diff(&noise, &shuffled, 2.0), diff(&noise, &shuffled, 2.0));
        assert!(interval(&[1.0], &[2.0, 3.0], 1.0).is_none());
    }

    #[test]
    fn abba_order() {
        let a = false;
        let b = true;
        assert_eq!(order(3), [a, b, b, a, a, b]);
        assert_eq!(order(4), [a, b, b, a, a, b, b, a]);
        // Każda para daje jeden przebieg każdego wariantu.
        let o = order(PAIRS);
        assert_eq!(o.len(), PAIRS * 2);
        assert!(o.chunks(2).all(|p| p[0] != p[1]));
        assert!(PAIRS >= 3);
    }

    #[test]
    fn frame_time_p95() {
        let v: Vec<f32> = (1..=100).map(|i| i as f32).chain([0.0, 5000.0]).collect();
        assert_eq!(frame_p95(&v), Some(95.0));
        assert_eq!(frame_p95(&[]), None);
    }

    #[test]
    fn old_saved_results_still_load() {
        // Wynik starszej wersji: bez frame_p95, hitches, cpu_*, dpc_total, wait_max.
        let json = r#"{"results":[{"key":"game_mode","name":"Game Mode","to_optimized":true,
            "base":[{"score":3900.0,"fps":390.0,"low1":200.0,"jitter":0.5,"latency":8.0,"latency_kind":2,"wake_mean":0.1,"wake_p99":0.5,"wake_max":1.0,"dpc_count":0,"dpc_max":0.0,"watts":null},
                    {"score":3905.0,"fps":390.5,"low1":201.0,"jitter":0.5,"latency":8.1,"latency_kind":2,"wake_mean":0.1,"wake_p99":0.5,"wake_max":1.0,"dpc_count":0,"dpc_max":0.0,"watts":null}],
            "changed":[{"score":3950.0,"fps":395.0,"low1":205.0,"jitter":0.4,"latency":7.0,"latency_kind":2,"wake_mean":0.1,"wake_p99":0.2,"wake_max":1.0,"dpc_count":0,"dpc_max":0.0,"watts":null},
                       {"score":3960.0,"fps":396.0,"low1":206.0,"jitter":0.4,"latency":7.1,"latency_kind":2,"wake_mean":0.1,"wake_p99":0.2,"wake_max":1.0,"dpc_count":0,"dpc_max":0.0,"watts":null}],
            "cpu_bound":true}]}"#;
        let s: Saved = serde_json::from_str(json).unwrap();
        let o = &s.results[0];
        assert!(o.small_window && o.base[0].frame_p95.is_none() && o.base[0].hitches == 0);
        // Stare wyniki ABAB (2 pary) dalej dają ocenę.
        let score = metrics(o).into_iter().next().unwrap().1.unwrap();
        assert!(score.ci.is_some() && score.proven);
        let _ = verdict(o);
    }

    fn m(score: f64, wake_p99: f32, latency: f32) -> Measure {
        Measure { score, fps: score as f32 / 10.0, low1: 0.0, jitter: 0.0, latency: Some(latency), latency_kind: 2, wake_mean: 0.1, wake_p99, wake_max: 1.0, dpc_count: 0, dpc_max: 0.0, watts: None, hitches: 0, cpu_single: None, cpu_multi: None, dpc_total: 0.0, wait_max: 0.0, frame_p95: None }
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
    fn all_settings_group() {
        use crate::tune::{Group, Item, State};
        let item = |key: &str, restart: bool, state: State| Item { key: key.into(), name: key.into(), desc: "", group: Group::Proven, restart, state, warning: None };
        let items = [
            item("game_mode", false, State::Optimized(String::new())),
            item("hvci", true, State::Optimized(String::new())),
            item("priority", false, State::Default(String::new())),
            item("nic_power", false, State::Optimized(String::new())),
            item("cpu_parking_p", false, State::Optimized(String::new())),
        ];
        // Tylko ustawione przez program, bez restartu, bez sieci.
        let c = all_candidate(&items).unwrap();
        assert_eq!((c.key.as_str(), c.group.clone(), c.optimized), (ALL, vec!["game_mode".to_owned(), "cpu_parking_p".to_owned()], true));
        assert!(all_candidate(&items[1..4]).is_none());
    }

    #[test]
    fn time_estimate() {
        // Rozgrzewka i 3 pary po 80 s.
        assert_eq!(minutes(1), 10);
        assert_eq!(minutes(10), 94);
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
        let items = crate::tune::read_all(false);
        let all: Vec<Candidate> = all_candidate(&items).into_iter().chain(all_intel_candidate(&items)).chain(reflex_candidate(tunemark::installed_version().as_deref(), true)).chain(candidates(&items)).collect();
        let c = all.iter().find(|c| c.key == key).cloned().expect("candidate");
        eprintln!("candidate {c:?}");
        let shared = Arc::new(Mutex::new(Shared::default()));
        let stop = AtomicBool::new(false);
        let opts = Options { load: std::env::var("TC_LOAD").is_ok(), small_window: std::env::var("TC_CPU").is_ok(), cpu_bench: std::env::var("TC_KEY").is_ok_and(|k| k == ALL || k == ALL_INTEL), reflex: None };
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
        let items = crate::tune::read_all(false);
        let restored = if key == REFLEX {
            true
        } else if key == ALL || key == ALL_INTEL {
            all_candidate(&items).is_some_and(|x| x.group == c.group)
        } else {
            candidates(&items).into_iter().find(|x| x.key == key).map(|x| x.optimized) == Some(c.optimized)
        };
        eprintln!("state restored: {restored}");
    }

    /// Wynik procesora na 1 wątku z ustawieniem i bez (naprzemiennie, 3 razy),
    /// dla kluczy z `TC_KEYS` (po przecinku); stan wraca po każdym kluczu:
    /// `TC_KEYS=cpu_perfcheck,priority cargo test cpu_single_ab_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn cpu_single_ab_live() {
        use crate::tune::State;
        let keys = std::env::var("TC_KEYS").unwrap_or_default();
        let items = crate::tune::read_all(false);
        // Rozgrzewka procesora przed pierwszym pomiarem.
        let _ = crate::bench::run_scores();
        for key in keys.split(',').map(str::trim).filter(|k| !k.is_empty()) {
            let Some(item) = items.iter().find(|i| i.key == key) else {
                eprintln!("{key}: no such item");
                continue;
            };
            let on = matches!(item.state, State::Optimized(_));
            let single = || crate::bench::run_single();
            let (mut a, mut b) = (Vec::new(), Vec::new());
            for _ in 0..3 {
                a.push(single());
                crate::tune::set(key, !on).expect("switch");
                std::thread::sleep(std::time::Duration::from_secs(2));
                b.push(single());
                crate::tune::set(key, on).expect("restore");
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
            let (ma, mb) = (mean(&a), mean(&b));
            eprintln!(
                "{key}: now ({}) {ma:.0} {a:.0?} | switched {mb:.0} {b:.0?} | switched vs now {:+.1}%",
                if on { "Tune Center value" } else { "Windows value" },
                (mb / ma - 1.0) * 100.0
            );
        }
    }

    /// Wartości Win32PrioritySeparation: wynik procesora na 1 wątku (bez
    /// obciążenia) i reakcja wątku przy zajętych wszystkich rdzeniach (wątek o
    /// zwykłym priorytecie śpi 1 ms - o ile Windows budzi go później), 3 rundy w
    /// zmiennej kolejności; wartość sprzed testu wraca na końcu:
    /// `cargo test priority_values_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn priority_values_live() {
        use crate::tune::reg;
        const PATH: &str = r"SYSTEM\CurrentControlSet\Control\PriorityControl";
        const VALUE: &str = "Win32PrioritySeparation";
        let original = reg::get_dword(reg::HKLM, PATH, VALUE);
        let values = [0x2u32, 0x26, 0x2A, 0x28];
        // Reakcja przy pełnym obciążeniu: (średnio, 99. percentyl, najdłużej) w ms.
        let response = || -> (f32, f32, f32) {
            let stop = Arc::new(AtomicBool::new(false));
            let n = std::thread::available_parallelism().map_or(4, |n| n.get()) * 2;
            let hogs: Vec<_> = (0..n)
                .map(|i| {
                    let s = stop.clone();
                    std::thread::spawn(move || {
                        let mut x = 0x9E37_79B9u64 ^ i as u64;
                        while !s.load(Relaxed) {
                            x ^= x << 13;
                            x ^= x >> 7;
                            x ^= x << 17;
                            std::hint::black_box(x);
                        }
                    })
                })
                .collect();
            let mut late = Vec::new();
            let until = Instant::now() + Duration::from_secs(10);
            while Instant::now() < until {
                let t = Instant::now();
                std::thread::sleep(Duration::from_millis(1));
                late.push((t.elapsed().as_secs_f32() * 1000.0 - 1.0).max(0.0));
            }
            stop.store(true, Relaxed);
            for h in hogs {
                let _ = h.join();
            }
            late.sort_by(|a, b| a.total_cmp(b));
            let mean = late.iter().sum::<f32>() / late.len().max(1) as f32;
            (mean, late[late.len() * 99 / 100], *late.last().unwrap_or(&0.0))
        };
        let _ = crate::bench::run_single();
        let mut results: Vec<(u32, Vec<f64>, Vec<(f32, f32, f32)>)> = values.iter().map(|v| (*v, Vec::new(), Vec::new())).collect();
        for round in 0..3 {
            for k in 0..values.len() {
                let i = (k + round) % values.len();
                reg::set_dword(reg::HKLM, PATH, VALUE, Some(values[i])).expect("write");
                std::thread::sleep(Duration::from_secs(1));
                let single = crate::bench::run_single();
                let r = response();
                eprintln!("round {round} 0x{:02X}: single {single:.0}, response mean {:.2} p99 {:.2} max {:.1} ms", values[i], r.0, r.1, r.2);
                results[i].1.push(single);
                results[i].2.push(r);
            }
        }
        reg::set_dword(reg::HKLM, PATH, VALUE, original).expect("restore");
        eprintln!("restored: {:?} (was {:?})", reg::get_dword(reg::HKLM, PATH, VALUE), original);
        for (v, s, r) in &results {
            let n = r.len() as f32;
            eprintln!(
                "0x{v:02X}: single {:.0} | response mean {:.2} ms, p99 {:.2} ms, max {:.1} ms",
                s.iter().sum::<f64>() / s.len() as f64,
                r.iter().map(|x| x.0).sum::<f32>() / n,
                r.iter().map(|x| x.1).sum::<f32>() / n,
                r.iter().map(|x| x.2).fold(0.0f32, f32::max)
            );
        }
    }

    /// Rozstrzygający test Win32PrioritySeparation 2 wobec 0x28: Tune Mark na
    /// pierwszym planie z obciążeniem w tle, sonda o zwykłym priorytecie (śpi
    /// 1 ms, mierzone spóźnienie) i wynik procesora na 1 wątku; rozgrzewka i 6
    /// rund w kolejności A-B, B-A...; wartość sprzed testu wraca na końcu:
    /// `cargo test priority_decisive_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn priority_decisive_live() {
        use crate::tune::reg;
        const PATH: &str = r"SYSTEM\CurrentControlSet\Control\PriorityControl";
        const VALUE: &str = "Win32PrioritySeparation";
        let original = reg::get_dword(reg::HKLM, PATH, VALUE);
        let opts = Options { load: true, small_window: true, cpu_bench: false, reflex: None };
        let stop = AtomicBool::new(false);
        // Sonda: wątek o zwykłym priorytecie budzony co 1 ms przez cały przebieg.
        let probed = |v: u32| -> (Measure, f64, f32, f32) {
            reg::set_dword(reg::HKLM, PATH, VALUE, Some(v)).expect("write");
            std::thread::sleep(Duration::from_secs(2));
            let done = Arc::new(AtomicBool::new(false));
            let d = done.clone();
            let probe = std::thread::spawn(move || {
                let mut late = Vec::new();
                while !d.load(Relaxed) {
                    let t = Instant::now();
                    std::thread::sleep(Duration::from_millis(1));
                    late.push((t.elapsed().as_secs_f32() * 1000.0 - 1.0).max(0.0));
                }
                late.sort_by(|a, b| a.total_cmp(b));
                (late[late.len() * 99 / 100], *late.last().unwrap_or(&0.0))
            });
            let m = run_once(opts, &stop).expect("run");
            done.store(true, Relaxed);
            let (p99, max) = probe.join().unwrap();
            let single = crate::bench::run_single();
            (m, single, p99, max)
        };
        let _ = probed(0x28);
        let mut a: Vec<(Measure, f64, f32, f32)> = Vec::new();
        let mut b = Vec::new();
        for round in 0..6 {
            let order = if round % 2 == 0 { [0x2u32, 0x28] } else { [0x28, 0x2] };
            for v in order {
                let r = probed(v);
                eprintln!(
                    "round {round} 0x{v:02X}: score {:.0} fps {:.1} low1 {:.1} jitter {:.3} latency {:?} | wake(high) p99 {:.2} | probe(normal) p99 {:.2} max {:.1} ms | single {:.0}",
                    r.0.score, r.0.fps, r.0.low1, r.0.jitter, r.0.latency, r.0.wake_p99, r.2, r.3, r.1
                );
                if v == 0x2 { a.push(r) } else { b.push(r) }
            }
        }
        reg::set_dword(reg::HKLM, PATH, VALUE, original).expect("restore");
        eprintln!("restored: {:?} (was {:?})", reg::get_dword(reg::HKLM, PATH, VALUE), original);
        let mean = |v: &[(Measure, f64, f32, f32)], f: &dyn Fn(&(Measure, f64, f32, f32)) -> f64| v.iter().map(f).sum::<f64>() / v.len() as f64;
        for (name, f) in [
            ("score", &(|r: &(Measure, f64, f32, f32)| r.0.score) as &dyn Fn(&(Measure, f64, f32, f32)) -> f64),
            ("fps", &|r| r.0.fps as f64),
            ("1% low", &|r| r.0.low1 as f64),
            ("jitter ms", &|r| r.0.jitter as f64),
            ("latency ms", &|r| r.0.latency.unwrap_or(0.0) as f64),
            ("wake(high) p99 ms", &|r| r.0.wake_p99 as f64),
            ("probe(normal) p99 ms", &|r| r.2 as f64),
            ("probe(normal) max ms", &|r| r.3 as f64),
            ("cpu single", &|r| r.1),
        ] {
            let (x, y) = (mean(&a, f), mean(&b, f));
            let spread = |v: &[(Measure, f64, f32, f32)]| {
                let vals: Vec<f64> = v.iter().map(f).collect();
                vals.iter().cloned().fold(f64::MIN, f64::max) - vals.iter().cloned().fold(f64::MAX, f64::min)
            };
            eprintln!("{name}: 0x02 {x:.3} (spread {:.3}) | 0x28 {y:.3} (spread {:.3}) | 0x28 vs 0x02 {:+.1}%", spread(&a), spread(&b), (y / x - 1.0) * 100.0);
        }
    }

    /// Stan po teście wszystkich ustawień: grupa ustawionych pozycji i plan zasilania:
    /// `cargo test all_state_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn all_state_live() {
        let items = crate::tune::read_all(false);
        eprintln!("group: {:?}", all_candidate(&items).map(|c| c.group));
        eprintln!("active plan: {:?}", crate::tune::power::active().map(|g| g.text()));
        let intel = crate::tune::power::Guid::parse(crate::tune_plan::INTEL.guid);
        eprintln!("Intel plan E-core parking: {:?}", crate::tune::power::read_ac_in(&intel, &crate::tune::power::Guid::parse(SUB_PROCESSOR), &crate::tune::power::Guid::parse(E_PARKING)));
    }

    /// Przebieg Tune Mark z próbkami procesora: (pomiar, opis temperatur/mocy/zegarów).
    fn sampled_run(mon: &crate::cpu::monitor::Monitor, opts: Options, stop: &AtomicBool) -> (Result<Measure, String>, String) {
        type S = (f32, f32, f32, f32);
        let samples = Arc::new(Mutex::new(Vec::<S>::new()));
        let done = Arc::new(AtomicBool::new(false));
        let (s2, d2, lat) = (samples.clone(), done.clone(), mon.latest.clone());
        let h = std::thread::spawn(move || {
            while !d2.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
                if let Some(r) = lat.lock().unwrap().clone() {
                    s2.lock().unwrap().push((r.package_c.unwrap_or(0.0), r.package_w.unwrap_or(0.0), r.max_core(false).unwrap_or(0.0), r.ring_ghz.unwrap_or(0.0)));
                }
            }
        });
        let m = run_once(opts, stop);
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        h.join().unwrap();
        let s = samples.lock().unwrap();
        let busy: Vec<&S> = s.iter().filter(|x| x.1 > 20.0).collect();
        let avg = |f: &dyn Fn(&S) -> f32| busy.iter().map(|x| f(x)).sum::<f32>() / busy.len().max(1) as f32;
        let maxv = |f: &dyn Fn(&S) -> f32| busy.iter().map(|x| f(x)).fold(0.0, f32::max);
        let text = format!(
            "temp śr {:.0} max {:.0} °C, moc śr {:.0} max {:.0} W, P śr {:.0} MHz, ring śr {:.2} GHz",
            avg(&|x| x.0), maxv(&|x| x.0), avg(&|x| x.1), maxv(&|x| x.1), avg(&|x| x.2), avg(&|x| x.3)
        );
        (m, text)
    }

    /// Obciążenie `threads` wątkami przez `secs` s z kontrolą wyników obliczeń
    /// (ta sama praca musi dać ten sam wynik). Zwraca liczbę błędnych wyników.
    fn checked_load(threads: usize, secs: u64) -> usize {
        fn work() -> u64 {
            let mut x = 0x9E37_79B9_7F4A_7C15u64;
            let mut acc = 0u64;
            let mut f = 1.000_001f64;
            for i in 0..2_000_000u64 {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                f = (f * 1.000_000_3 + (i & 7) as f64 * 1e-9).sqrt() + 0.5;
                acc = acc.wrapping_add(x.rotate_left((i & 63) as u32) ^ f.to_bits());
            }
            acc
        }
        let expected = work();
        let end = Instant::now() + Duration::from_secs(secs);
        let hs: Vec<_> = (0..threads)
            .map(|_| std::thread::spawn(move || {
                let mut bad = 0;
                while Instant::now() < end {
                    if std::hint::black_box(work()) != expected {
                        bad += 1;
                    }
                }
                bad
            }))
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).sum()
    }

    /// Offsety napięcia rdzeni P i cache oraz opcjonalnie limity mocy: najpierw
    /// test stabilności (obciążenie z kontrolą wyników), potem A/B Tune Mark (ABBA).
    /// Offsety i MSR 0x610 przywracane w Drop:
    /// `TC_MV=-150 TC_RING=-50 TC_PL=85:105 cargo test voltage_ab_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn voltage_ab_live() {
        use crate::cpu::intel::{read_power_limits, read_voltage, set_power_limits, set_voltage_offset, Msr, DOMAINS};
        use crate::cpu::pawnio::PawnIo;
        let module = std::env::current_exe().unwrap().parent().unwrap().join("modules").join("IntelMSR.bin");
        let env_i = |k: &str| std::env::var(k).ok().and_then(|s| s.parse::<i32>().ok());
        let (p, e, ring) = (DOMAINS[0], DOMAINS[1], DOMAINS[2]);
        struct Restore(PawnIo, Vec<(crate::cpu::intel::Domain, i32)>, u64);
        impl Drop for Restore {
            fn drop(&mut self) {
                for (d, mv) in self.1.clone() {
                    eprintln!("offset {} przywrócony: {:?}", d.label(), set_voltage_offset(&mut self.0, d, mv));
                }
                let ok = self.0.write(0x610, self.2).is_ok() && self.0.read(0x610).ok() == Some(self.2);
                eprintln!("MSR 0x610 przywrócony: {ok} {:?}", read_power_limits(&mut self.0));
            }
        }
        let mut io = PawnIo::open(&module).expect("PawnIO");
        let base_p = read_voltage(&mut io, p).expect("odczyt").offset_mv;
        let base_r = read_voltage(&mut io, ring).expect("odczyt").offset_mv;
        let base_e = read_voltage(&mut io, e).expect("odczyt").offset_mv;
        let raw = io.read(0x610).expect("odczyt");
        let base_pl = read_power_limits(&mut io).unwrap();
        let mv = env_i("TC_MV").unwrap_or(base_p);
        let mv_r = env_i("TC_RING").unwrap_or(base_r);
        let mv_e = env_i("TC_E").unwrap_or(base_e);
        let pl = std::env::var("TC_PL").ok().and_then(|s| s.split_once(':').map(|(a, b)| (a.parse::<f64>().unwrap(), b.parse::<f64>().unwrap())));
        eprintln!("A: P {base_p} mV, E {base_e} mV, cache {base_r} mV, {base_pl:?}\nB: P {mv} mV, E {mv_e} mV, cache {mv_r} mV, PL {pl:?}");
        let mut g = Restore(io, vec![(p, base_p), (e, base_e), (ring, base_r)], raw);
        let apply = |g: &mut Restore, b: bool| {
            let (a, r, ee) = if b { (mv, mv_r, mv_e) } else { (base_p, base_r, base_e) };
            // Kolejność: najpierw wyższe napięcie, potem niższe.
            let ra = set_voltage_offset(&mut g.0, ring, r);
            let pa = set_voltage_offset(&mut g.0, p, a);
            let ea = set_voltage_offset(&mut g.0, e, ee);
            let la = match (b, pl) {
                (true, Some((l1, l2))) => set_power_limits(&mut g.0, l1, l2, base_pl.tau_s).map(|_| ()),
                _ => g.0.write(0x610, raw),
            };
            eprintln!("ustawiono P {pa:?} E {ea:?} cache {ra:?} PL {la:?}");
        };
        let mon = crate::cpu::monitor::Monitor::start(module.clone());
        std::thread::sleep(Duration::from_secs(2));
        apply(&mut g, true);
        let all = std::thread::available_parallelism().unwrap().get();
        for (threads, secs) in [(2, 30), (all, 60), (1, 20), (8, 30)] {
            let bad = checked_load(threads, secs);
            let r = mon.get();
            eprintln!(
                "stabilność {threads} wątki {secs} s: błędów {bad}, {:?} °C {:?} W P max {:?} MHz ring {:?}",
                r.as_ref().and_then(|r| r.package_c), r.as_ref().and_then(|r| r.package_w.map(|w| w.round())),
                r.as_ref().and_then(|r| r.max_core(false).map(|m| m.round())), r.as_ref().and_then(|r| r.ring_ghz)
            );
            assert_eq!(bad, 0, "błędy obliczeń");
        }
        let _cap = CapLift::start();
        let stop = AtomicBool::new(false);
        let opts = Options { load: false, small_window: true, cpu_bench: false, reflex: None };
        let mut o = Outcome::default();
        for (i, b) in [false, true, true, false].into_iter().enumerate() {
            apply(&mut g, b);
            let (m, text) = sampled_run(&mon, opts, &stop);
            eprintln!("{i} {} {text}", if b { "B" } else { "A" });
            let m = m.expect("przebieg");
            eprintln!("  {m:?}");
            if b { o.changed.push(m) } else { o.base.push(m) }
        }
        drop(g);
        for (name, d, higher, unit) in metrics(&o) {
            eprintln!("{name}: {d:?} higher_better={higher} {unit}");
        }
        eprintln!("verdict {:?}", verdict(&o));
    }

    /// Dodatkowy offset w punktach V/F rdzeni P i cache (ponad offset globalny):
    /// test stabilności, potem A/B Tune Mark (ABBA). Punkty przywracane w Drop.
    /// TC_VF_ONLY=1 kończy po zapisie i odczycie kontrolnym:
    /// `TC_VF=4:-30,5:-30,6:-30 cargo test vf_points_ab_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn vf_points_ab_live() {
        use crate::cpu::codec::{offset_mv_to_field, vf_max_ratio, vf_offset_mv, DOMAIN_P_CORE, DOMAIN_RING, OC_READ_VF, OC_WRITE_VF};
        use crate::cpu::intel::mailbox;
        use crate::cpu::pawnio::PawnIo;
        let module = std::env::current_exe().unwrap().parent().unwrap().join("modules").join("IntelMSR.bin");
        let want: Vec<(u8, i32)> = std::env::var("TC_VF")
            .expect("TC_VF")
            .split(',')
            .map(|s| {
                let (a, b) = s.split_once(':').unwrap();
                (a.trim().parse().unwrap(), b.trim().parse().unwrap())
            })
            .collect();
        assert!(want.iter().all(|(p, mv)| (1..=11).contains(p) && (-80..=0).contains(mv)));
        let doms = [("P", DOMAIN_P_CORE), ("cache", DOMAIN_RING)];
        fn set(io: &mut PawnIo, dom: u8, point: u8, mv: i32) -> Result<i32, String> {
            mailbox(io, OC_WRITE_VF, dom, point, offset_mv_to_field(mv) << 21)?;
            Ok(vf_offset_mv(mailbox(io, OC_READ_VF, dom, point, 0)?))
        }
        struct Restore(PawnIo, Vec<(u8, u8, i32)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                for (dom, point, mv) in self.1.clone() {
                    eprintln!("punkt {point} domeny {dom} przywrócony: {:?}", set(&mut self.0, dom, point, mv));
                }
            }
        }
        let mut io = PawnIo::open(&module).expect("PawnIO");
        let mut base = Vec::new();
        for (label, dom) in doms {
            for (point, _) in &want {
                let d = mailbox(&mut io, OC_READ_VF, dom, *point, 0).expect("odczyt punktu");
                eprintln!("A: {label} punkt {point} (x{}) offset {} mV", vf_max_ratio(d), vf_offset_mv(d));
                base.push((dom, *point, vf_offset_mv(d)));
            }
        }
        let mut g = Restore(io, base.clone());
        let apply = |g: &mut Restore, b: bool| {
            for (dom, point, old) in &base {
                let mv = if b { want.iter().find(|w| w.0 == *point).unwrap().1 } else { *old };
                let r = set(&mut g.0, *dom, *point, mv);
                eprintln!("  domena {dom} punkt {point}: zadano {mv} mV, odczyt {r:?}");
                assert!(matches!(r, Ok(v) if (v - mv).abs() <= 1), "procesor nie przyjął zapisu punktu");
            }
        };
        apply(&mut g, true);
        if std::env::var("TC_VF_ONLY").is_ok() {
            return;
        }
        let mon = crate::cpu::monitor::Monitor::start(module.clone());
        std::thread::sleep(Duration::from_secs(2));
        let all = std::thread::available_parallelism().unwrap().get();
        for (threads, secs) in [(2, 30), (all, 60), (1, 20), (8, 30), (4, 30)] {
            let bad = checked_load(threads, secs);
            let r = mon.get();
            eprintln!(
                "stabilność {threads} wątki {secs} s: błędów {bad}, {:?} °C {:?} W P max {:?} MHz ring {:?}",
                r.as_ref().and_then(|r| r.package_c), r.as_ref().and_then(|r| r.package_w.map(|w| w.round())),
                r.as_ref().and_then(|r| r.max_core(false).map(|m| m.round())), r.as_ref().and_then(|r| r.ring_ghz)
            );
            assert_eq!(bad, 0, "błędy obliczeń");
        }
        let _cap = CapLift::start();
        let stop = AtomicBool::new(false);
        let opts = Options { load: false, small_window: true, cpu_bench: false, reflex: None };
        let mut o = Outcome::default();
        for (i, b) in [false, true, true, false].into_iter().enumerate() {
            apply(&mut g, b);
            let (m, text) = sampled_run(&mon, opts, &stop);
            eprintln!("{i} {} {text}", if b { "B" } else { "A" });
            let m = m.expect("przebieg");
            eprintln!("  {m:?}");
            if b { o.changed.push(m) } else { o.base.push(m) }
        }
        drop(g);
        for (name, d, higher, unit) in metrics(&o) {
            eprintln!("{name}: {d:?} higher_better={higher} {unit}");
        }
        eprintln!("verdict {:?}", verdict(&o));
    }

    /// A/B prefetcherów rdzeni E: ustawia bity TC_PF (domyślnie 0x21 - MLC Streamer
    /// i L2 AMP wyłączone) w MSR 0x1A4 na każdym rdzeniu E, kolejność ABBA,
    /// oryginalne wartości przywracane w Drop. TC_PF_READ=1 tylko odczytuje:
    /// `TC_PF=0x21 cargo test eprefetch_ab_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn eprefetch_ab_live() {
        use crate::cpu::intel::Msr;
        use crate::cpu::monitor::{on_cpu, topology};
        use crate::cpu::pawnio::PawnIo;
        const MSR: u64 = 0x1A4;
        let module = std::env::current_exe().unwrap().parent().unwrap().join("modules").join("IntelMSR.bin");
        let topo = topology();
        let max_class = topo.iter().map(|t| t.class).max().unwrap();
        let mut io = PawnIo::open(&module).expect("PawnIO");
        let vals: Vec<(usize, bool, u64, u64, u64)> = topo
            .iter()
            .map(|t| {
                on_cpu(t.mask, || {
                    (t.mask, t.class < max_class, io.read(MSR).unwrap_or(u64::MAX), io.read(0x1320).unwrap_or(u64::MAX), io.read(0x1321).unwrap_or(u64::MAX))
                })
            })
            .collect();
        for (m, e, v, a, b) in &vals {
            eprintln!("cpu mask {m:#x} {} 0x1A4={v:#x} 0x1320={a:#x} 0x1321={b:#x}", if *e { "E" } else { "P" });
        }
        if std::env::var("TC_PF_READ").is_ok() {
            return;
        }
        let bits = std::env::var("TC_PF").ok().and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok()).unwrap_or(0x21);
        let e_cores: Vec<(usize, u64)> = vals.iter().filter(|x| x.1).map(|x| (x.0, x.2)).collect();
        assert!(!e_cores.is_empty() && e_cores.iter().all(|x| x.1 != u64::MAX));
        struct Restore(PawnIo, Vec<(usize, u64)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                let mut ok = true;
                for (mask, v) in self.1.clone() {
                    ok &= on_cpu(mask, || self.0.write(0x1A4, v).is_ok() && self.0.read(0x1A4).ok() == Some(v));
                }
                eprintln!("prefetchery rdzeni E przywrócone: {ok}");
            }
        }
        let mut g = Restore(io, e_cores.clone());
        let mut apply = |g: &mut Restore, b: bool| {
            let mut got = Vec::new();
            for (mask, v) in &e_cores {
                let want = if b { v | bits } else { *v };
                got.push(on_cpu(*mask, || {
                    let _ = g.0.write(MSR, want);
                    g.0.read(MSR).ok() == Some(want)
                }));
            }
            eprintln!("ustawiono {} (bity {bits:#x}): zapis OK {}/{}", if b { "B" } else { "A" }, got.iter().filter(|x| **x).count(), got.len());
        };
        let mon = crate::cpu::monitor::Monitor::start(module);
        let _cap = CapLift::start();
        let stop = AtomicBool::new(false);
        let opts = Options { load: std::env::var("TC_LOAD").is_ok(), small_window: true, cpu_bench: false, reflex: None };
        let mut o = Outcome::default();
        for (i, b) in [false, true, true, false].into_iter().enumerate() {
            apply(&mut g, b);
            let (m, text) = sampled_run(&mon, opts, &stop);
            eprintln!("{i} {} {text}", if b { "B" } else { "A" });
            let m = m.expect("przebieg");
            eprintln!("  {m:?}");
            if b { o.changed.push(m) } else { o.base.push(m) }
        }
        drop(g);
        for (name, d, higher, unit) in metrics(&o) {
            eprintln!("{name}: {d:?} higher_better={higher} {unit}");
        }
        eprintln!("verdict {:?}", verdict(&o));
    }

    /// Offset zegara pamięci karty graficznej: Tune Mark w pełnej rozdzielczości
    /// (ograniczenie przez kartę) dla każdej wartości z TC_MEM (MHz, po
    /// przecinku), w kolejności tam i z powrotem - po 2 przebiegi na wartość.
    /// Offset sprzed testu wraca na końcu (także po błędzie):
    /// `TC_MEM=3000,2500,2000 cargo test gpu_mem_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn gpu_mem_live() {
        use crate::gpu::backend::Domain;
        let list: Vec<i32> = std::env::var("TC_MEM").expect("TC_MEM").split(',').map(|s| s.trim().parse().unwrap()).collect();
        let mut b = crate::gpu::load_drivers().expect("sterownik karty");
        let info = b.offsets(0).unwrap().mem.expect("offset pamięci");
        eprintln!("offset pamięci teraz {} MHz (zakres {}..{} MHz)", info.value_khz / 1000, info.min_khz / 1000, info.max_khz / 1000);
        struct Restore(Box<dyn crate::gpu::backend::Backend>, i32);
        impl Drop for Restore {
            fn drop(&mut self) {
                let r = self.0.set_offset(0, Domain::Memory, self.1);
                let now = self.0.offsets(0).ok().and_then(|o| o.mem).map(|m| m.value_khz / 1000);
                eprintln!("offset pamięci przywrócony: {r:?}, odczyt {now:?} MHz");
            }
        }
        let mut g = Restore(b, info.value_khz);
        let errors = || {
            let out = std::process::Command::new("wevtutil.exe")
                .args(["qe", "System", "/c:5", "/f:text", "/q:*[System[Provider[@Name='nvlddmkm'] and (Level=1 or Level=2) and TimeCreated[timediff(@SystemTime) <= 120000]]]"])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).matches("Event[").count())
                .unwrap_or(0);
            out
        };
        let _cap = CapLift::start();
        let stop = AtomicBool::new(false);
        let opts = Options { load: false, small_window: false, cpu_bench: false, reflex: None };
        let order: Vec<i32> = list.iter().chain(list.iter().rev()).copied().collect();
        let mut results: Vec<(i32, Measure)> = Vec::new();
        for mhz in order {
            if let Err(e) = g.0.set_offset(0, Domain::Memory, mhz * 1000) {
                eprintln!("+{mhz} MHz: nie ustawiono ({e})");
                continue;
            }
            std::thread::sleep(Duration::from_secs(3));
            match run_once(opts, &stop) {
                Ok(m) => {
                    eprintln!(
                        "+{mhz} MHz: wynik {:.0}, FPS {:.2}, 1% low {:.2}, płynność {:.3} ms, opóźnienie {:?} ms, karta {:?} W, błędy sterownika {}",
                        m.score, m.fps, m.low1, m.jitter, m.latency.map(|l| (l * 100.0).round() / 100.0), m.watts.map(|w| w.round()), errors()
                    );
                    results.push((mhz, m));
                }
                Err(e) => {
                    eprintln!("+{mhz} MHz: BŁĄD {e}, błędy sterownika {}", errors());
                    break;
                }
            }
        }
        drop(g);
        for mhz in &list {
            let runs: Vec<&Measure> = results.iter().filter(|r| r.0 == *mhz).map(|r| &r.1).collect();
            if runs.is_empty() {
                continue;
            }
            let avg = |f: &dyn Fn(&Measure) -> f64| runs.iter().map(|m| f(m)).sum::<f64>() / runs.len() as f64;
            eprintln!(
                "ŚREDNIO +{mhz} MHz ({} przebiegi): wynik {:.0}, FPS {:.2}, 1% low {:.2}, płynność {:.3} ms, karta {:.0} W",
                runs.len(),
                avg(&|m| m.score),
                avg(&|m| m.fps as f64),
                avg(&|m| m.low1 as f64),
                avg(&|m| m.jitter as f64),
                avg(&|m| m.watts.unwrap_or(0.0) as f64)
            );
        }
    }

    /// A/B "programy w tle na rdzeniach E": obciążenie w tle chodzące po dużej
    /// tablicy (jak przeglądarka - zajmuje pamięć podręczną) działa na dowolnych
    /// rdzeniach (A) albo jest przypięte do rdzeni E (B), kolejność ABBA.
    /// TC_BG = liczba wątków (domyślnie 8), TC_BG_MB = MB na wątek (domyślnie 64):
    /// `cargo test bg_ecores_ab_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bg_ecores_ab_live() {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadAffinityMask};
        let topo = crate::cpu::monitor::topology();
        let max = topo.iter().map(|t| t.class).max().unwrap();
        let e_mask: usize = topo.iter().filter(|t| t.class < max).map(|t| t.mask).fold(0, |a, m| a | m);
        assert!(e_mask != 0, "brak rdzeni E");
        let threads: usize = std::env::var("TC_BG").ok().and_then(|s| s.parse().ok()).unwrap_or(8);
        let mb: usize = std::env::var("TC_BG_MB").ok().and_then(|s| s.parse().ok()).unwrap_or(64);
        // TC_BG_MODE=eco: wariant B to tryb wydajności (EcoQoS) zamiast przypięcia.
        let eco = std::env::var("TC_BG_MODE").is_ok_and(|m| m == "eco");
        eprintln!("rdzenie E: maska {e_mask:#x}, obciążenie: {threads} wątków po {mb} MB, 3 ms pracy / 3 ms przerwy, B = {}", if eco { "tryb wydajności" } else { "rdzenie E" });
        let start_load = |pin: bool| {
            let stop = Arc::new(AtomicBool::new(false));
            let handles: Vec<_> = (0..threads)
                .map(|i| {
                    let flag = stop.clone();
                    std::thread::spawn(move || {
                        if pin && eco {
                            // Tryb wydajności Windows (EcoQoS) dla wątku: najniższy
                            // priorytet i zgoda na wolniejsze, oszczędne taktowanie.
                            #[repr(C)]
                            struct Throttling {
                                version: u32,
                                control: u32,
                                state: u32,
                            }
                            #[link(name = "kernel32")]
                            extern "system" {
                                fn SetThreadInformation(thread: isize, class: i32, info: *const core::ffi::c_void, size: u32) -> i32;
                                fn SetThreadPriority(thread: isize, priority: i32) -> i32;
                                fn GetCurrentThread() -> isize;
                            }
                            let t = Throttling { version: 1, control: 1, state: 1 };
                            // SAFETY: ustawienia bieżącego wątku; klasa 3 = ThreadPowerThrottling, -15 = IDLE.
                            unsafe {
                                SetThreadInformation(GetCurrentThread(), 3, &t as *const _ as *const _, 12);
                                SetThreadPriority(GetCurrentThread(), -15);
                            }
                        } else if pin {
                            // SAFETY: powinowactwo bieżącego wątku.
                            unsafe { SetThreadAffinityMask(GetCurrentThread(), e_mask) };
                        }
                        let n = mb * 1024 * 1024 / 8;
                        let mut data = vec![1u64; n];
                        let mut x = 0x9E37_79B9_7F4A_7C15u64 ^ i as u64;
                        while !flag.load(Relaxed) {
                            let t = Instant::now();
                            while t.elapsed() < Duration::from_millis(3) {
                                for _ in 0..2000 {
                                    x ^= x << 13;
                                    x ^= x >> 7;
                                    x ^= x << 17;
                                    let k = (x as usize) % n;
                                    data[k] = data[k].wrapping_add(x);
                                }
                            }
                            std::thread::sleep(Duration::from_millis(3));
                        }
                        std::hint::black_box(&data);
                    })
                })
                .collect();
            (stop, handles)
        };
        let module = std::env::current_exe().unwrap().parent().unwrap().join("modules").join("IntelMSR.bin");
        let mon = crate::cpu::monitor::Monitor::start(module);
        let _cap = CapLift::start();
        let stop = AtomicBool::new(false);
        let opts = Options { load: false, small_window: true, cpu_bench: false, reflex: None };
        let mut o = Outcome::default();
        for (i, b) in [false, true, true, false].into_iter().enumerate() {
            let (flag, handles) = start_load(b);
            let (m, text) = sampled_run(&mon, opts, &stop);
            flag.store(true, Relaxed);
            for h in handles {
                let _ = h.join();
            }
            eprintln!("{i} {} {text}", if b { "B" } else { "A" });
            let m = m.expect("przebieg");
            eprintln!("  {m:?}");
            if b { o.changed.push(m) } else { o.base.push(m) }
        }
        for (name, d, higher, unit) in metrics(&o) {
            eprintln!("{name}: {d:?} higher_better={higher} {unit}");
        }
        eprintln!("verdict {:?}", verdict(&o));
    }

    /// A/B wartości DWORD w rejestrze, która działa bez restartu (np.
    /// Win32PrioritySeparation), kolejność ABBA, poprzednia wartość wraca w Drop:
    /// `TC_REG="HKLM\SYSTEM\CurrentControlSet\Control\PriorityControl|Win32PrioritySeparation|40" cargo test reg_ab_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn reg_ab_live() {
        fn read(key: &str, name: &str) -> u32 {
            let out = std::process::Command::new("reg").args(["query", key, "/v", name]).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            let hex = text.split("0x").nth(1).expect("REG_DWORD").trim().to_owned();
            u32::from_str_radix(hex.split_whitespace().next().unwrap(), 16).unwrap()
        }
        fn write(key: &str, name: &str, v: u32) {
            let ok = std::process::Command::new("reg").args(["add", key, "/v", name, "/t", "REG_DWORD", "/d", &v.to_string(), "/f"]).output().unwrap().status.success();
            assert!(ok && read(key, name) == v, "zapis {name}={v}");
        }
        let spec = std::env::var("TC_REG").expect("TC_REG");
        let parts: Vec<&str> = spec.split('|').collect();
        let (key, name, value) = (parts[0].to_owned(), parts[1].to_owned(), parts[2].parse::<u32>().unwrap());
        let base = read(&key, &name);
        eprintln!("A: {name} = {base:#x}, B: {value:#x}");
        struct Restore(String, String, u32);
        impl Drop for Restore {
            fn drop(&mut self) {
                write(&self.0, &self.1, self.2);
                eprintln!("przywrócone: {:#x}", read(&self.0, &self.1));
            }
        }
        let g = Restore(key.clone(), name.clone(), base);
        let module = std::env::current_exe().unwrap().parent().unwrap().join("modules").join("IntelMSR.bin");
        let mon = crate::cpu::monitor::Monitor::start(module);
        let _cap = CapLift::start();
        let stop = AtomicBool::new(false);
        let opts = Options { load: std::env::var("TC_LOAD").is_ok(), small_window: true, cpu_bench: false, reflex: None };
        let mut o = Outcome::default();
        for (i, b) in [false, true, true, false].into_iter().enumerate() {
            write(&key, &name, if b { value } else { base });
            let (m, text) = sampled_run(&mon, opts, &stop);
            eprintln!("{i} {} {text}", if b { "B" } else { "A" });
            let m = m.expect("przebieg");
            eprintln!("  {m:?}");
            if b { o.changed.push(m) } else { o.base.push(m) }
        }
        drop(g);
        for (name, d, higher, unit) in metrics(&o) {
            eprintln!("{name}: {d:?} higher_better={higher} {unit}");
        }
        eprintln!("verdict {:?}", verdict(&o));
    }

    /// A/B ustawień w "Tune Power Plan" (podgrupa procesora, prąd sieciowy):
    /// na czas testu plan jest aktywny, ustawienia TC_SET ("guid=wartość,...")
    /// zmieniane w przebiegach B; poprzednie wartości i aktywny plan wracają w Drop:
    /// `TC_SET=4d2b0152-7d5c-498b-88e2-34345392a2c5=15 cargo test plan_ab_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn plan_ab_live() {
        const PLAN: &str = crate::tune_plan::GUID;
        const SUB: &str = "54533251-82be-4824-96c1-47b60b740d00";
        fn read(key: &str) -> u32 {
            let out = std::process::Command::new("powercfg").args(["/qh", PLAN, SUB, key]).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            let line = text.lines().find(|l| l.contains("Current AC")).expect("AC");
            u32::from_str_radix(line.rsplit("0x").next().unwrap().trim(), 16).unwrap()
        }
        fn write(vals: &[(String, u32)]) {
            for (k, v) in vals {
                std::process::Command::new("powercfg").args(["/setacvalueindex", PLAN, SUB, k, &v.to_string()]).status().unwrap();
            }
            std::process::Command::new("powercfg").args(["/setactive", PLAN]).status().unwrap();
        }
        let set: Vec<(String, u32)> = std::env::var("TC_SET")
            .expect("TC_SET")
            .split(',')
            .map(|p| {
                let (k, v) = p.split_once('=').unwrap();
                (k.trim().to_owned(), v.trim().parse().unwrap())
            })
            .collect();
        let base: Vec<(String, u32)> = set.iter().map(|(k, _)| (k.clone(), read(k))).collect();
        let active = crate::power_plan::active().expect("active");
        eprintln!("A: {base:?}\nB: {set:?}\nplan przed testem: {active}");
        struct Restore(Vec<(String, u32)>, String);
        impl Drop for Restore {
            fn drop(&mut self) {
                write(&self.0);
                std::process::Command::new("powercfg").args(["/setactive", &self.1]).status().unwrap();
                let now: Vec<(String, u32)> = self.0.iter().map(|(k, _)| (k.clone(), read(k))).collect();
                eprintln!("przywrócone: {} plan {:?}", now == self.0, crate::power_plan::active());
            }
        }
        let g = Restore(base.clone(), active);
        let module = std::env::current_exe().unwrap().parent().unwrap().join("modules").join("IntelMSR.bin");
        let mon = crate::cpu::monitor::Monitor::start(module);
        let _cap = CapLift::start();
        let stop = AtomicBool::new(false);
        let opts = Options { load: std::env::var("TC_LOAD").is_ok(), small_window: true, cpu_bench: false, reflex: None };
        let mut o = Outcome::default();
        for (i, b) in [false, true, true, false].into_iter().enumerate() {
            write(if b { &set } else { &base });
            let (m, text) = sampled_run(&mon, opts, &stop);
            eprintln!("{i} {} {text}", if b { "B" } else { "A" });
            let m = m.expect("przebieg");
            eprintln!("  {m:?}");
            if b { o.changed.push(m) } else { o.base.push(m) }
        }
        drop(g);
        for (name, d, higher, unit) in metrics(&o) {
            eprintln!("{name}: {d:?} higher_better={higher} {unit}");
        }
        eprintln!("verdict {:?}", verdict(&o));
    }

    /// A/B preferencji EPP planu zasilania (PERFEPP i PERFEPP1, prąd sieciowy),
    /// kolejność ABBA, poprzednie wartości przywracane w Drop:
    /// `TC_EPP=0 cargo test epp_ab_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn epp_ab_live() {
        const SUB: &str = "54533251-82be-4824-96c1-47b60b740d00";
        const KEYS: [&str; 2] = ["36687f9e-e3a5-4dbf-b1dc-15eb381c6863", "36687f9e-e3a5-4dbf-b1dc-15eb381c6864"];
        fn read(key: &str) -> u32 {
            let out = std::process::Command::new("powercfg").args(["/qh", "scheme_current", SUB, key]).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            let line = text.lines().find(|l| l.contains("Current AC")).expect("AC");
            u32::from_str_radix(line.rsplit("0x").next().unwrap().trim(), 16).unwrap()
        }
        fn set(vals: [u32; 2]) {
            for (k, v) in KEYS.iter().zip(vals) {
                std::process::Command::new("powercfg").args(["/setacvalueindex", "scheme_current", SUB, k, &v.to_string()]).status().unwrap();
            }
            std::process::Command::new("powercfg").args(["/setactive", "scheme_current"]).status().unwrap();
        }
        struct Restore([u32; 2]);
        impl Drop for Restore {
            fn drop(&mut self) {
                set(self.0);
                eprintln!("EPP przywrócone: {:?} -> {:?}", self.0, [read(KEYS[0]), read(KEYS[1])]);
            }
        }
        let epp: u32 = std::env::var("TC_EPP").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
        let base = [read(KEYS[0]), read(KEYS[1])];
        eprintln!("A: EPP {base:?}, B: EPP {epp}");
        let _g = Restore(base);
        let module = std::env::current_exe().unwrap().parent().unwrap().join("modules").join("IntelMSR.bin");
        let mon = crate::cpu::monitor::Monitor::start(module);
        let _cap = CapLift::start();
        let stop = AtomicBool::new(false);
        let opts = Options { load: false, small_window: true, cpu_bench: false, reflex: None };
        let mut o = Outcome::default();
        for (i, b) in [false, true, true, false].into_iter().enumerate() {
            set(if b { [epp, epp] } else { base });
            eprintln!("ustawiono EPP {:?}", [read(KEYS[0]), read(KEYS[1])]);
            let (m, text) = sampled_run(&mon, opts, &stop);
            eprintln!("{i} {} {text}", if b { "B" } else { "A" });
            let m = m.expect("przebieg");
            eprintln!("  {m:?}");
            if b { o.changed.push(m) } else { o.base.push(m) }
        }
        drop(_g);
        for (name, d, higher, unit) in metrics(&o) {
            eprintln!("{name}: {d:?} higher_better={higher} {unit}");
        }
        eprintln!("verdict {:?}", verdict(&o));
    }

    /// A/B limitów mocy procesora (PL1/PL2) w trybie CPU-bound, kolejność ABBA,
    /// surowa wartość MSR 0x610 przywracana w Drop:
    /// `TC_PL=110:130 cargo test power_limit_ab_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn power_limit_ab_live() {
        use crate::cpu::intel::{read_power_limits, set_power_limits, Msr};
        use crate::cpu::pawnio::PawnIo;
        let module = std::env::current_exe().unwrap().parent().unwrap().join("modules").join("IntelMSR.bin");
        let pl = std::env::var("TC_PL").unwrap_or_else(|_| "110:130".into());
        let (pl1, pl2) = pl.split_once(':').map(|(a, b)| (a.parse::<f64>().unwrap(), b.parse::<f64>().unwrap())).unwrap();
        struct Restore(PawnIo, u64);
        impl Drop for Restore {
            fn drop(&mut self) {
                let ok = self.0.write(0x610, self.1).is_ok() && self.0.read(0x610).ok() == Some(self.1);
                eprintln!("MSR 0x610 przywrócony: {ok} {:?}", read_power_limits(&mut self.0));
            }
        }
        let mut io = PawnIo::open(&module).expect("PawnIO");
        let raw = io.read(0x610).expect("odczyt");
        let base = read_power_limits(&mut io).unwrap();
        eprintln!("bazowe {base:?}");
        let mut g = Restore(io, raw);
        let mon = crate::cpu::monitor::Monitor::start(module.clone());
        let _cap = CapLift::start();
        let stop = AtomicBool::new(false);
        let opts = Options { load: std::env::var("TC_LOAD").is_ok(), small_window: true, cpu_bench: false, reflex: None };
        let mut o = Outcome::default();
        for (i, b) in [false, true, true, false].into_iter().enumerate() {
            if b {
                eprintln!("ustawiono {:?}", set_power_limits(&mut g.0, pl1, pl2, base.tau_s));
            } else {
                g.0.write(0x610, raw).unwrap();
            }
            let samples = Arc::new(Mutex::new(Vec::<(f32, f32, f32, f32)>::new()));
            let done = Arc::new(AtomicBool::new(false));
            let (s2, d2, lat) = (samples.clone(), done.clone(), mon.latest.clone());
            let h = std::thread::spawn(move || {
                while !d2.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(500));
                    if let Some(r) = lat.lock().unwrap().clone() {
                        s2.lock().unwrap().push((r.package_c.unwrap_or(0.0), r.package_w.unwrap_or(0.0), r.max_core(false).unwrap_or(0.0), r.ring_ghz.unwrap_or(0.0)));
                    }
                }
            });
            let m = run_once(opts, &stop);
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            h.join().unwrap();
            let s = samples.lock().unwrap();
            let busy: Vec<_> = s.iter().filter(|x| x.1 > 20.0).collect();
            let avg = |f: &dyn Fn(&(f32, f32, f32, f32)) -> f32| busy.iter().map(|x| f(x)).sum::<f32>() / busy.len().max(1) as f32;
            let maxv = |f: &dyn Fn(&(f32, f32, f32, f32)) -> f32| busy.iter().map(|x| f(x)).fold(0.0, f32::max);
            eprintln!(
                "{i} {} temp śr {:.0} max {:.0} °C, moc śr {:.0} max {:.0} W, P śr {:.0} MHz, ring śr {:.2} GHz",
                if b { "B" } else { "A" }, avg(&|x| x.0), maxv(&|x| x.0), avg(&|x| x.1), maxv(&|x| x.1), avg(&|x| x.2), avg(&|x| x.3)
            );
            let m = m.expect("przebieg");
            eprintln!("  {m:?}");
            if b { o.changed.push(m) } else { o.base.push(m) }
        }
        drop(g);
        for (name, d, higher, unit) in metrics(&o) {
            eprintln!("{name}: {d:?} higher_better={higher} {unit}");
        }
        eprintln!("verdict {:?}", verdict(&o));
    }
}

/// Zdjęcie i przywrócenie limitu FPS sterownika (bez testu Tune Mark):
/// `cargo test cap_lift_live -- --ignored --nocapture`.
#[cfg(all(test, windows))]
#[path = "ms_ab_test.rs"]
mod ms_ab;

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
