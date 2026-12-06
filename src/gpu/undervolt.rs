//! Automatyczne szukanie undervoltu karty NVIDIA (Overclock > Krzywa V/F).
//!
//! Cel: ta sama wydajność przy niższym napięciu rdzenia, czyli lepszy
//! stosunek wydajności do poboru mocy. Zmieniana jest tylko krzywa
//! napięcie/częstotliwość rdzenia; pamięć karty zostaje nietknięta.
//!
//! Przebieg (obciążenie i wynik: wbudowany test Tune Mark, ok. minuty):
//!
//! 1. Punkt odniesienia na krzywej fabrycznej: wynik, moc, typowy zegar
//!    i napięcie pod obciążeniem. Ten zegar jest celem całego szukania -
//!    program nigdy nie ustawia wyższego (to nie jest podkręcanie).
//! 2. Schodzenie co 25 mV: punkt krzywej o niższym napięciu dostaje zegar
//!    docelowy, a wszystkie punkty o wyższym napięciu są do niego wyrównane,
//!    więc karta nie sięga po wyższe napięcie. Po każdym kroku test.
//! 3. Po pierwszym nieudanym kroku: krok pośredni (12,5 mV).
//! 4. Wynik: najniższe napięcie, które przeszło, plus 12,5 mV zapasu,
//!    potwierdzone drugim przebiegiem testu.
//!
//! Krok jest nieudany, gdy test się wysypał, zawiesił, sterownik zgłosił
//! błąd w dzienniku Windows albo wynik spadł o więcej niż 3 %.
//!
//! Bezpieczeństwo: napięcie nigdy nie rośnie ponad fabryczne, zegar nie
//! przekracza fabrycznego zegara pod obciążeniem, a krzywa ustawiona przez
//! sterownik nie przeżywa restartu komputera - po zawieszeniu karta wraca
//! do ustawień fabrycznych. Stan szukania jest zapisywany przed każdym
//! krokiem (`gpu-undervolt.json`), więc po zawieszeniu program wie, który
//! krok je spowodował, i kontynuuje od tego miejsca.

use serde::{Deserialize, Serialize};

use super::curve_editor::MAX_DELTA_KHZ;

/// Krok zgrubny, pośredni i zapas w punktach krzywej (punkt = 6,25 mV).
const COARSE_MV: f32 = 25.0;
const FINE_MV: f32 = 12.5;
const MARGIN_MV: f32 = 12.5;
/// Wynik poniżej tej części punktu odniesienia oznacza nieudany krok.
const SCORE_FLOOR: f64 = 0.97;
/// Ile razy punkt końcowy musi przejść test.
const CONFIRM: usize = 2;
const FILE: &str = "gpu-undervolt.json";

/// Punkt krzywej fabrycznej.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub index: usize,
    pub mv: f32,
    /// Zegar fabryczny punktu (bez offsetu).
    pub base_khz: i64,
}

/// Odczyty z jednego przebiegu testu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    pub score: f64,
    pub watts: f32,
    pub temp: f32,
    /// Typowy (mediana) zegar i napięcie pod obciążeniem.
    pub mhz: f32,
    pub mv: f32,
}

impl Measure {
    /// Punkty testu na wat.
    pub fn per_watt(&self) -> f64 {
        if self.watts > 0.0 {
            self.score / self.watts as f64
        } else {
            0.0
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Outcome {
    /// Krok w trakcie testu; po wczytaniu z pliku oznacza zawieszenie.
    Testing,
    Pass(Measure),
    Fail(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Pozycja punktu na liście `State::points`.
    pub pos: usize,
    pub outcome: Outcome,
}

/// Ustawienia karty sprzed szukania (do przywrócenia).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Previous {
    pub core_khz: i32,
    pub deltas: Vec<(usize, i32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub gpu: String,
    pub points: Vec<Point>,
    pub baseline: Option<Measure>,
    /// Zegar docelowy (kHz): typowy zegar pod obciążeniem na krzywej fabrycznej.
    pub target_khz: i64,
    pub steps: Vec<Step>,
    pub previous: Previous,
    /// Szukanie zakończone; `result` - pozycja zastosowanego punktu.
    pub finished: bool,
    pub result: Option<usize>,
}

/// Co zrobić dalej.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Baseline,
    Test(usize),
    /// Koniec; pozycja punktu do zastosowania albo `None` (bez undervoltu).
    Done(Option<usize>),
}

impl State {
    fn passes(&self, pos: usize) -> usize {
        self.steps.iter().filter(|s| s.pos == pos && matches!(s.outcome, Outcome::Pass(_))).count()
    }

    fn failed(&self, pos: usize) -> bool {
        self.steps.iter().any(|s| s.pos == pos && !matches!(s.outcome, Outcome::Pass(_)))
    }

    /// Punkt może dostać zegar docelowy: fabrycznie ma niższy, a potrzebny
    /// offset mieści się w zakresie sterownika.
    fn feasible(&self, pos: usize) -> bool {
        self.points.get(pos).is_some_and(|p| {
            let d = self.target_khz - p.base_khz;
            d > 0 && d <= MAX_DELTA_KHZ as i64
        })
    }

    /// Najwyższa pozycja o napięciu nie większym niż `mv`.
    fn at_or_below(&self, mv: f32) -> Option<usize> {
        self.points.iter().rposition(|p| p.mv <= mv + 0.01)
    }

    /// Pozycja o `mv` niżej/wyżej od punktu `pos` (krzywa bywa nierówna,
    /// więc liczymy napięciem, nie liczbą punktów).
    fn below(&self, pos: usize, mv: f32) -> Option<usize> {
        self.at_or_below(self.points[pos].mv - mv).filter(|p| *p < pos)
    }

    fn above(&self, pos: usize, mv: f32) -> Option<usize> {
        let want = self.points[pos].mv + mv - 0.01;
        self.points.iter().position(|p| p.mv >= want).filter(|p| *p > pos)
    }

    /// Następny krok szukania - czysta funkcja stanu, więc szukanie można
    /// przerwać (także zawieszeniem komputera) i podjąć w tym samym miejscu.
    pub fn next(&self) -> Next {
        let Some(base) = self.baseline else {
            return Next::Baseline;
        };
        // Pierwszy kandydat: 25 mV poniżej napięcia fabrycznego pod obciążeniem.
        let Some(start) = self.at_or_below(base.mv - COARSE_MV).filter(|p| self.feasible(*p)) else {
            return Next::Done(None);
        };
        // Schodzenie zgrubne.
        let mut lowest: Option<usize> = None;
        let mut failed: Option<usize> = None;
        let mut pos = start;
        loop {
            if self.failed(pos) {
                failed = Some(pos);
                break;
            }
            if self.passes(pos) == 0 {
                return Next::Test(pos);
            }
            lowest = Some(pos);
            match self.below(pos, COARSE_MV).filter(|p| self.feasible(*p)) {
                Some(p) => pos = p,
                None => break,
            }
        }
        // Krok pośredni między ostatnim udanym a nieudanym.
        if let Some(f) = failed {
            let fine = match lowest {
                Some(p) => self.below(p, FINE_MV).filter(|x| *x > f),
                // Pierwszy kandydat zawiódł: próba 12,5 mV wyżej.
                None => self.above(f, FINE_MV).filter(|x| self.points[*x].mv < base.mv - FINE_MV + 0.01 && self.feasible(*x)),
            };
            if let Some(x) = fine {
                if !self.failed(x) {
                    if self.passes(x) == 0 {
                        return Next::Test(x);
                    }
                    lowest = Some(x);
                }
            }
        }
        let Some(low) = lowest else {
            return Next::Done(None);
        };
        // Zapas i potwierdzenie; nieudane potwierdzenie przesuwa wynik wyżej.
        let mut fin = self.above(low, MARGIN_MV).filter(|p| self.points[*p].mv < base.mv - 0.01 && self.feasible(*p)).unwrap_or(low);
        loop {
            if !self.failed(fin) {
                return if self.passes(fin) >= CONFIRM { Next::Done(Some(fin)) } else { Next::Test(fin) };
            }
            match self.above(fin, MARGIN_MV).filter(|p| self.points[*p].mv < base.mv - 0.01 && self.feasible(*p)) {
                Some(p) => fin = p,
                None => return Next::Done(None),
            }
        }
    }

    /// Offsety krzywej dla kandydata: punkty poniżej fabryczne, punkt `pos`
    /// i wszystkie wyższe na zegarze docelowym (krzywa płaska od `pos`).
    pub fn deltas(&self, pos: usize) -> Vec<(usize, i32)> {
        self.points
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let d = if i < pos { 0 } else { (self.target_khz - p.base_khz).clamp(-(MAX_DELTA_KHZ as i64), MAX_DELTA_KHZ as i64) as i32 };
                (p.index, d)
            })
            .collect()
    }

    /// Najniższy punkt, który przeszedł test (bez zapasu).
    pub fn lowest_pass(&self) -> Option<usize> {
        self.steps.iter().filter(|s| matches!(s.outcome, Outcome::Pass(_)) && !self.failed(s.pos)).map(|s| s.pos).min()
    }

    /// Ostatni udany pomiar punktu.
    pub fn measure(&self, pos: usize) -> Option<Measure> {
        self.steps.iter().rev().find_map(|s| match s.outcome {
            Outcome::Pass(m) if s.pos == pos => Some(m),
            _ => None,
        })
    }

    /// Szacowana liczba pozostałych przebiegów testu (do paska postępu).
    pub fn runs_left(&self) -> usize {
        let mut sim = self.clone();
        let mut n = 0;
        // Symulacja optymistyczna: każdy kolejny krok przechodzi.
        while n < 40 {
            match sim.next() {
                Next::Baseline => {
                    return 8;
                }
                Next::Test(pos) => {
                    sim.steps.push(Step { pos, outcome: Outcome::Pass(Measure::default()) });
                    n += 1;
                }
                Next::Done(_) => break,
            }
        }
        n
    }
}

/// Mediana odczytów (pusta lista: 0).
pub fn median(values: &mut [f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    values[values.len() / 2]
}

fn path() -> Option<std::path::PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(FILE))
}

/// Stan z pliku. Krok zapisany jako „w trakcie” oznacza, że komputer
/// zawiesił się albo zrestartował w czasie testu - liczy się jako nieudany.
pub fn load() -> Option<State> {
    let mut s: State = serde_json::from_str(&std::fs::read_to_string(path()?).ok()?).ok()?;
    interrupted(&mut s);
    Some(s)
}

/// Zamienia krok „w trakcie” na nieudany; `true`, gdy taki był.
pub fn interrupted(s: &mut State) -> bool {
    let mut any = false;
    for step in &mut s.steps {
        if step.outcome == Outcome::Testing {
            step.outcome = Outcome::Fail(crate::i18n::tr("komputer zawiesił się albo zrestartował w trakcie testu", "the computer froze or restarted during the test").to_owned());
            any = true;
        }
    }
    any
}

fn save(s: &State) {
    if let (Some(p), Ok(json)) = (path(), serde_json::to_string_pretty(s)) {
        let _ = std::fs::write(p, json);
    }
}

// ------------------------------- wątek szukania ------------------------------

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::backend::{Backend, Domain};
use crate::i18n::tr;
use crate::tunemark::{self, Ran};

/// Najdłuższy czas jednego przebiegu testu (z wczytaniem); dłużej = zawieszenie.
const RUN_TIMEOUT: Duration = Duration::from_secs(300);
/// Przerwa po nieudanym kroku, żeby sterownik wrócił do pracy.
const RECOVERY: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default)]
pub struct Shared {
    pub state: State,
    pub running: bool,
    /// Co się teraz dzieje (tekst dla użytkownika).
    pub phase: String,
    /// Komunikat końcowy albo błąd.
    pub message: Option<(String, bool)>,
    /// Krzywa karty zmieniła się - zakładka ma ją wczytać ponownie.
    pub changed: bool,
}

/// Zapisuje krzywą i sprawdza odczytem, że żaden punkt powyżej `pos` nie ma
/// wyższego zegara (sterownik zaokrągla zegary do własnego kroku).
fn apply_curve(b: &mut dyn Backend, gpu: usize, state: &State, pos: Option<usize>) -> Result<(), String> {
    let mut deltas = match pos {
        Some(p) => state.deltas(p),
        None => state.points.iter().map(|p| (p.index, 0)).collect(),
    };
    b.set_curve(gpu, &deltas)?;
    let Some(pos) = pos else {
        return Ok(());
    };
    let anchor_index = state.points[pos].index;
    for round in 0..4 {
        let read = b.curve(gpu)?;
        let Some(anchor) = read.iter().find(|p| p.index == anchor_index).map(|p| p.freq_khz as i64) else {
            return Err(tr("karta nie zwróciła punktu krzywej", "the card did not return the curve point").to_owned());
        };
        let mut lowered = false;
        for p in read.iter().filter(|p| p.index > anchor_index && p.freq_khz as i64 > anchor) {
            if let Some(d) = deltas.iter_mut().find(|d| d.0 == p.index) {
                d.1 = (d.1 - (p.freq_khz as i64 - anchor) as i32 - round * 7_500).clamp(-MAX_DELTA_KHZ, MAX_DELTA_KHZ);
                lowered = true;
            }
        }
        if !lowered {
            return Ok(());
        }
        b.set_curve(gpu, &deltas)?;
    }
    Err(tr("sterownik ustawia wyższy zegar powyżej limitu napięcia", "the driver sets a higher clock above the voltage limit").to_owned())
}

/// Błąd sterownika karty w dzienniku Windows w ostatnich `since` sekundach.
#[cfg(windows)]
fn driver_error(since: Duration) -> bool {
    use std::os::windows::process::CommandExt;
    let query = format!("*[System[Provider[@Name='nvlddmkm'] and (Level=1 or Level=2) and TimeCreated[timediff(@SystemTime) <= {}]]]", since.as_millis());
    std::process::Command::new("wevtutil.exe")
        .args(["qe", "System", "/c:1", "/f:text", &format!("/q:{query}")])
        .creation_flags(0x0800_0000)
        .output()
        .map(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty())
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn driver_error(_since: Duration) -> bool {
    false
}

enum Run {
    Ok(Measure),
    Fail(String),
    /// Użytkownik przerwał szukanie albo zamknął okno testu.
    Cancelled,
}

/// Jeden przebieg testu z odczytami karty co sekundę.
fn run_test(b: &mut dyn Backend, gpu: usize, stop: &AtomicBool) -> Result<Run, String> {
    let started = Instant::now();
    let (mut mhz, mut mv, mut watts, mut temp) = (Vec::new(), Vec::new(), Vec::new(), 0.0f32);
    let mut last = Instant::now() - Duration::from_secs(1);
    let ran = tunemark::run_blocking(stop, RUN_TIMEOUT, || {
        if last.elapsed() < Duration::from_secs(1) {
            return;
        }
        last = Instant::now();
        let m = b.monitor(gpu);
        if let Some(t) = m.temp_c {
            temp = temp.max(t as f32);
        }
        // Tylko pod obciążeniem: wczytywanie testu nie wchodzi do odczytów.
        if m.usage_pct.is_some_and(|u| u >= 90) {
            mhz.extend(m.core_mhz);
            mv.extend(m.voltage_mv);
            watts.extend(m.power_w);
        }
    })?;
    let error = driver_error(started.elapsed() + Duration::from_secs(2));
    Ok(match ran {
        Ran::Stopped | Ran::Closed => Run::Cancelled,
        Ran::Crashed => Run::Fail(tr("test zakończył się awarią", "the benchmark crashed").to_owned()),
        Ran::TimedOut => Run::Fail(tr("test się zawiesił", "the benchmark hung").to_owned()),
        Ran::Result(_) if error => Run::Fail(tr("sterownik karty zgłosił błąd", "the graphics driver reported an error").to_owned()),
        Ran::Result(r) => {
            if mhz.is_empty() || mv.is_empty() {
                return Err(tr("brak odczytów zegara i napięcia karty pod obciążeniem", "no clock and voltage readings from the card under load").to_owned());
            }
            let avg = if watts.is_empty() { 0.0 } else { watts.iter().sum::<f32>() / watts.len() as f32 };
            Run::Ok(Measure { score: r.score, watts: avg, temp, mhz: median(&mut mhz), mv: median(&mut mv) })
        }
    })
}

pub struct Search {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
}

impl Default for Search {
    fn default() -> Self {
        let mut shared = Shared::default();
        if let Some(s) = load() {
            shared.state = s;
        }
        Self { shared: Arc::new(Mutex::new(shared)), stop: Arc::default() }
    }
}

impl Search {
    pub fn shared(&self) -> Shared {
        self.shared.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Zakładka wczytała krzywą po zmianie.
    pub fn seen(&self) {
        if let Ok(mut s) = self.shared.lock() {
            s.changed = false;
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    /// Usuwa zapisany stan (wynik zostaje na karcie do restartu albo zmiany).
    pub fn clear(&self) {
        if let Ok(mut s) = self.shared.lock() {
            if !s.running {
                s.state = State::default();
                s.message = None;
                if let Some(p) = path() {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }

    /// Zaczyna szukanie od nowa (`resume` = false) albo podejmuje przerwane.
    pub fn start(&self, gpu: usize, gpu_name: String, resume: bool, wake: impl Fn() + Send + Sync + 'static) {
        {
            let Ok(mut s) = self.shared.lock() else { return };
            if s.running {
                return;
            }
            s.running = true;
            s.message = None;
            s.phase = tr("Przygotowanie...", "Preparing...").to_owned();
            if !resume {
                s.state = State { gpu: gpu_name, ..Default::default() };
            }
        }
        self.stop.store(false, Relaxed);
        let (shared, stop) = (self.shared.clone(), self.stop.clone());
        crate::spawn("gpu-undervolt", move || {
            let result = work(&shared, &stop, gpu, &wake);
            if let Ok(mut s) = shared.lock() {
                s.running = false;
                s.changed = true;
                s.phase.clear();
                s.message = Some(match result {
                    Ok(text) => (text, false),
                    Err(e) => (e, true),
                });
                save(&s.state);
            }
            wake();
        });
    }
}

/// Zmienia stan pod blokadą, zapisuje go do pliku i budzi interfejs.
fn update(shared: &Arc<Mutex<Shared>>, wake: &impl Fn(), f: impl FnOnce(&mut Shared)) -> State {
    let state = match shared.lock() {
        Ok(mut s) => {
            f(&mut s);
            save(&s.state);
            s.state.clone()
        }
        Err(_) => State::default(),
    };
    wake();
    state
}

fn work(shared: &Arc<Mutex<Shared>>, stop: &AtomicBool, gpu: usize, wake: &impl Fn()) -> Result<String, String> {
    let no_driver = || tr("brak sterownika karty", "no graphics driver").to_owned();
    let mut backend = super::load_drivers().ok_or_else(no_driver)?;
    let mut state = shared.lock().map(|s| s.state.clone()).map_err(|_| no_driver())?;

    // Nowe szukanie: zapamiętujemy ustawienia karty i krzywą fabryczną.
    if state.points.is_empty() {
        let curve = backend.curve(gpu)?;
        let core = backend.offsets(gpu)?.core.map(|c| c.value_khz).unwrap_or(0);
        state = update(shared, wake, |s| {
            s.state.previous = Previous { core_khz: core, deltas: curve.iter().map(|p| (p.index, p.delta_khz)).collect() };
            s.state.points = curve.iter().map(|p| Point { index: p.index, mv: p.volt_uv as f32 / 1000.0, base_khz: p.freq_khz as i64 - p.delta_khz as i64 }).collect();
        });
    }
    // Offset rdzenia przesuwa całą krzywą - na czas szukania zero.
    backend.set_offset(gpu, Domain::Core, 0)?;

    let restore = |b: &mut dyn Backend, state: &State| {
        let _ = b.set_curve(gpu, &state.previous.deltas);
        let _ = b.set_offset(gpu, Domain::Core, state.previous.core_khz);
    };

    loop {
        if stop.load(Relaxed) {
            restore(&mut *backend, &state);
            return Err(tr("Szukanie przerwane. Przywrócono poprzednie ustawienia karty; „Wznów” podejmie je w tym samym miejscu.", "Search stopped. The card's previous settings were restored; \"Resume\" continues from the same place.").to_owned());
        }
        match state.next() {
            Next::Baseline => {
                update(shared, wake, |s| s.phase = tr("Punkt odniesienia: test na krzywej fabrycznej", "Baseline: benchmark on the stock curve").to_owned());
                apply_curve(&mut *backend, gpu, &state, None)?;
                std::thread::sleep(Duration::from_secs(2));
                match run_test(&mut *backend, gpu, stop) {
                    Ok(Run::Ok(m)) => {
                        state = update(shared, wake, |s| {
                            s.state.baseline = Some(m);
                            s.state.target_khz = (m.mhz * 1000.0) as i64;
                        });
                    }
                    Ok(Run::Cancelled) => stop.store(true, Relaxed),
                    Ok(Run::Fail(e)) | Err(e) => {
                        restore(&mut *backend, &state);
                        return Err(crate::trf!("Test na ustawieniach fabrycznych się nie powiódł ({e}). Szukanie nie ma punktu odniesienia.", "The benchmark failed on stock settings ({e}). The search has no baseline."));
                    }
                }
            }
            Next::Test(pos) => {
                let mv = state.points[pos].mv;
                state = update(shared, wake, |s| {
                    s.phase = crate::trf!("Test przy {:.1} mV", "Testing at {:.1} mV", mv);
                    // Zapis przed testem: po zawieszeniu wiadomo, który krok je spowodował.
                    s.state.steps.push(Step { pos, outcome: Outcome::Testing });
                });
                let outcome = match apply_curve(&mut *backend, gpu, &state, Some(pos)) {
                    Err(e) => Outcome::Fail(e),
                    Ok(()) => {
                        std::thread::sleep(Duration::from_secs(2));
                        match run_test(&mut *backend, gpu, stop) {
                            Ok(Run::Ok(m)) => {
                                let floor = state.baseline.map_or(0.0, |b| b.score * SCORE_FLOOR);
                                if m.score < floor {
                                    Outcome::Fail(crate::trf!("wynik spadł do {:.0}", "the score dropped to {:.0}", m.score))
                                } else {
                                    Outcome::Pass(m)
                                }
                            }
                            Ok(Run::Fail(e)) => Outcome::Fail(e),
                            Ok(Run::Cancelled) => {
                                // Przerwany krok nie jest wynikiem - usuwamy go.
                                stop.store(true, Relaxed);
                                state = update(shared, wake, |s| {
                                    s.state.steps.pop();
                                });
                                continue;
                            }
                            Err(e) => {
                                state = update(shared, wake, |s| {
                                    s.state.steps.pop();
                                });
                                restore(&mut *backend, &state);
                                return Err(e);
                            }
                        }
                    }
                };
                let failed = !matches!(outcome, Outcome::Pass(_));
                state = update(shared, wake, |s| {
                    if let Some(last) = s.state.steps.last_mut() {
                        last.outcome = outcome;
                    }
                });
                if failed {
                    // Po awarii sterownik mógł się zrestartować: fabryczna
                    // krzywa, przerwa i nowe połączenie ze sterownikiem.
                    let _ = apply_curve(&mut *backend, gpu, &state, None);
                    std::thread::sleep(RECOVERY);
                    backend = super::load_drivers().ok_or_else(no_driver)?;
                    let _ = backend.set_offset(gpu, Domain::Core, 0);
                }
            }
            Next::Done(result) => {
                update(shared, wake, |s| {
                    s.state.finished = true;
                    s.state.result = result;
                });
                return match result {
                    Some(pos) => {
                        apply_curve(&mut *backend, gpu, &state, Some(pos))?;
                        Ok(crate::trf!(
                            "Gotowe: zastosowano limit {:.1} mV. Zapisz wynik w jednym z profili 1-5, żeby został po restarcie.",
                            "Done: a {:.1} mV limit was applied. Save the result to one of profiles 1-5 to keep it after a restart.",
                            state.points[pos].mv
                        ))
                    }
                    None => {
                        restore(&mut *backend, &state);
                        Err(tr("Nie znaleziono stabilnego napięcia niższego niż fabryczne przy tym zegarze. Przywrócono poprzednie ustawienia karty.", "No stable voltage below stock was found at this clock. The card's previous settings were restored.").to_owned())
                    }
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Krzywa jak w RTX 5070: punkty co 6,25 mV, zegar rośnie z napięciem.
    fn state(load_mv: f32, target_mhz: i64) -> State {
        let points = (0..128)
            .map(|i| {
                let mv = 450.0 + i as f32 * 6.25;
                Point { index: i, mv, base_khz: ((mv as i64 - 450) * 4 + 180) * 1000 }
            })
            .collect();
        State {
            points,
            baseline: Some(Measure { score: 3600.0, watts: 100.0, temp: 70.0, mhz: target_mhz as f32, mv: load_mv }),
            target_khz: target_mhz * 1000,
            ..Default::default()
        }
    }

    /// Prowadzi szukanie do końca; `stable_mv` - najniższe napięcie, przy
    /// którym karta przechodzi test. Zwraca (wynik w mV, liczba testów).
    fn drive(mut s: State, stable_mv: f32) -> (Option<f32>, usize) {
        for n in 0..60 {
            match s.next() {
                Next::Baseline => panic!("baseline"),
                Next::Test(pos) => {
                    let ok = s.points[pos].mv >= stable_mv - 0.01;
                    let outcome = if ok { Outcome::Pass(Measure { score: 3600.0, ..Default::default() }) } else { Outcome::Fail("x".into()) };
                    s.steps.push(Step { pos, outcome });
                }
                Next::Done(r) => return (r.map(|p| s.points[p].mv), n),
            }
        }
        panic!("search does not end");
    }

    #[test]
    fn starts_with_baseline() {
        assert_eq!(State::default().next(), Next::Baseline);
    }

    #[test]
    fn finds_lowest_stable_plus_margin() {
        // Fabrycznie 1000 mV; karta stabilna od 900 mV.
        let (result, runs) = drive(state(1000.0, 2400), 900.0);
        // 975, 950, 925, 900 przechodzą, 875 nie, 887,5 nie -> 900 + 12,5.
        assert_eq!(result, Some(912.5));
        // 5 zgrubnych + pośredni + 2 potwierdzenia.
        assert_eq!(runs, 8);
    }

    #[test]
    fn fine_step_lowers_the_result() {
        // Stabilna od 887,5 mV: pośredni krok przechodzi, wynik to 900 mV
        // (zapas 12,5 mV), już raz sprawdzone - jedno potwierdzenie.
        let (result, runs) = drive(state(1000.0, 2400), 887.5);
        assert_eq!(result, Some(900.0));
        assert_eq!(runs, 7);
    }

    #[test]
    fn never_goes_to_or_above_stock_voltage() {
        // Karta niestabilna poniżej fabrycznego: brak wyniku.
        let (result, _) = drive(state(1000.0, 2400), 1000.0);
        assert_eq!(result, None);
        // Stabilna dopiero 12,5 mV poniżej fabrycznego: to jest wynik
        // (zapas nie może dojść do napięcia fabrycznego).
        let (result, _) = drive(state(1000.0, 2400), 987.5);
        assert_eq!(result, Some(987.5));
    }

    #[test]
    fn failed_confirmation_moves_up() {
        let mut s = state(1000.0, 2400);
        let pass = Outcome::Pass(Measure { score: 3600.0, ..Default::default() });
        let pos = |s: &State, mv: f32| s.at_or_below(mv).unwrap();
        for mv in [975.0, 950.0] {
            let p = pos(&s, mv);
            s.steps.push(Step { pos: p, outcome: pass.clone() });
        }
        for mv in [925.0, 937.5] {
            let p = pos(&s, mv);
            s.steps.push(Step { pos: p, outcome: Outcome::Fail("x".into()) });
        }
        // Najniższy udany 950 -> wynik 962,5 (nietestowany).
        assert_eq!(s.next(), Next::Test(pos(&s, 962.5)));
        let p = pos(&s, 962.5);
        s.steps.push(Step { pos: p, outcome: Outcome::Fail("x".into()) });
        // Nieudane potwierdzenie: 975 (ma jeden udany test, potrzebuje drugiego).
        assert_eq!(s.next(), Next::Test(pos(&s, 975.0)));
    }

    #[test]
    fn stops_at_driver_offset_limit() {
        // Zegar docelowy 2400 MHz; punkt 700 mV ma fabrycznie 1180 MHz, czyli
        // potrzebowałby ponad +1000 MHz - szukanie kończy się wcześniej.
        let (result, _) = drive(state(1000.0, 2400), 0.0);
        let mv = result.unwrap();
        let s = state(1000.0, 2400);
        let p = s.at_or_below(mv).unwrap();
        assert!(s.feasible(p));
        assert!(mv > 700.0, "{mv}");
    }

    #[test]
    fn deltas_flatten_above_candidate() {
        let s = state(1000.0, 2400);
        let pos = s.at_or_below(900.0).unwrap();
        let d = s.deltas(pos);
        assert!(d[..pos].iter().all(|x| x.1 == 0));
        for (i, p) in s.points.iter().enumerate().skip(pos) {
            let khz = p.base_khz + d[i].1 as i64;
            // Płasko na zegarze docelowym (albo niżej przy granicy offsetu).
            assert!(khz <= s.target_khz, "{i}");
        }
        assert_eq!(s.points[pos].base_khz + d[pos].1 as i64, s.target_khz);
    }

    #[test]
    fn interrupted_step_counts_as_failed() {
        let mut s = state(1000.0, 2400);
        let p = s.at_or_below(975.0).unwrap();
        s.steps.push(Step { pos: p, outcome: Outcome::Testing });
        assert!(interrupted(&mut s));
        assert!(s.failed(p));
        // Pierwszy kandydat zawiódł: próba 12,5 mV wyżej.
        assert_eq!(s.next(), Next::Test(s.at_or_below(987.5).unwrap()));
    }

    #[test]
    fn median_of_readings() {
        assert_eq!(median(&mut [3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&mut []), 0.0);
    }
}

// ---------------------------------- UI -------------------------------------

use eframe::egui::{self, RichText};

use crate::theme::{accent, muted, ok, warn};

/// Panel nad krzywą V/F. Zwraca `true`, gdy trwa szukanie (edycja krzywej
/// jest wtedy zablokowana).
pub fn ui(search: &Search, ui: &mut egui::Ui, gpu: usize, gpu_name: &str) -> bool {
    let sh = search.shared();
    let st = &sh.state;
    egui::CollapsingHeader::new(RichText::new(tr("Auto undervolt - szukanie najniższego stabilnego napięcia", "Auto undervolt - search for the lowest stable voltage")).strong())
        .id_salt("gpu_undervolt")
        .default_open(sh.running || !st.steps.is_empty())
        .show(ui, |ui| {
            ui.label(
                RichText::new(tr(
                    "Program szuka najniższego napięcia rdzenia, przy którym karta trzyma fabryczny zegar pod obciążeniem: ta sama wydajność, mniejszy pobór mocy i niższa temperatura. Zmienia tylko krzywą rdzenia - pamięci karty nie dotyka, zegara nie podnosi ponad fabryczny, napięcia nie podnosi wcale. Każdy krok sprawdza testem Tune Mark (ok. minuty), razem 8-12 przebiegów. Schodzi co 25 mV do pierwszego nieudanego kroku, a wynik to najniższe udane napięcie plus 12,5 mV zapasu, potwierdzone dwa razy. Nie używaj komputera w trakcie - test zajmuje cały ekran. Jeśli komputer się zawiesi, po restarcie karta ma ustawienia fabryczne, a „Wznów” podejmie szukanie z pominięciem tego kroku.",
                    "The program looks for the lowest core voltage at which the card holds its stock clock under load: the same performance, lower power draw and temperature. It only changes the core curve - it does not touch the card's memory, never raises the clock above stock and never raises the voltage. Each step is checked with the Tune Mark benchmark (about a minute), 8-12 runs in total. It goes down in 25 mV steps until the first failed step; the result is the lowest passing voltage plus a 12.5 mV margin, confirmed twice. Do not use the computer meanwhile - the benchmark takes the whole screen. If the computer freezes, the card is back on stock settings after the restart and \"Resume\" continues the search, skipping that step.",
                ))
                .small()
                .color(muted()),
            );
            ui.add_space(4.0);
            let installed = tunemark::is_installed();
            if !installed {
                ui.label(RichText::new(tr("Potrzebny jest test Tune Mark - pobierz go w zakładce BENCH.", "The Tune Mark benchmark is needed - download it in the BENCH tab.")).color(warn()));
            }
            let other_card = !st.gpu.is_empty() && st.gpu != gpu_name;
            ui.horizontal_wrapped(|ui| {
                let wake = {
                    let ctx = ui.ctx().clone();
                    move || ctx.request_repaint()
                };
                if sh.running {
                    if ui.button(tr("Przerwij", "Stop")).clicked() {
                        search.stop();
                    }
                    ui.spinner();
                    let left = st.runs_left();
                    ui.label(RichText::new(crate::trf!("{} - zostało około {} przebiegów", "{} - about {} runs left", sh.phase, left)).color(accent()));
                } else {
                    let resumable = !st.finished && (st.baseline.is_some() || !st.steps.is_empty()) && !other_card;
                    if resumable && ui.add_enabled(installed, egui::Button::new(tr("Wznów", "Resume"))).clicked() {
                        search.start(gpu, gpu_name.to_owned(), true, wake.clone());
                    }
                    let label = if st.steps.is_empty() && st.baseline.is_none() { tr("Szukaj undervoltu", "Find undervolt") } else { tr("Szukaj od nowa", "Search again") };
                    if ui.add_enabled(installed, egui::Button::new(label)).clicked() {
                        search.start(gpu, gpu_name.to_owned(), false, wake);
                    }
                    if (st.baseline.is_some() || !st.steps.is_empty()) && ui.button(tr("Wyczyść wyniki", "Clear results")).clicked() {
                        search.clear();
                    }
                }
            });
            if let Some((text, error)) = &sh.message {
                ui.label(RichText::new(text).color(if *error { warn() } else { ok() }));
            }
            let Some(base) = st.baseline else {
                return;
            };
            ui.add_space(6.0);
            let pct = |a: f64, b: f64| if b > 0.0 { (a / b - 1.0) * 100.0 } else { 0.0 };
            egui::Grid::new("gpu_undervolt_steps").num_columns(7).spacing([16.0, 4.0]).striped(true).show(ui, |ui| {
                for h in [tr("Napięcie", "Voltage"), tr("Zegar", "Clock"), tr("Wynik", "Score"), tr("Moc", "Power"), tr("Wynik / W", "Score / W"), tr("Temp. maks.", "Max temp."), tr("Stan", "State")] {
                    ui.label(RichText::new(h).strong().color(accent()));
                }
                ui.end_row();
                let row = |ui: &mut egui::Ui, mv: String, m: Option<&Measure>, state: RichText| {
                    ui.label(mv);
                    match m {
                        Some(m) => {
                            ui.label(format!("{:.0} MHz", m.mhz));
                            ui.label(format!("{:.0}", m.score));
                            ui.label(format!("{:.0} W ({:+.0} %)", m.watts, pct(m.watts as f64, base.watts as f64)));
                            ui.label(format!("{:.1} ({:+.0} %)", m.per_watt(), pct(m.per_watt(), base.per_watt())));
                            ui.label(format!("{:.0} °C", m.temp));
                        }
                        None => {
                            for _ in 0..5 {
                                ui.label("-");
                            }
                        }
                    }
                    ui.label(state);
                    ui.end_row();
                };
                row(ui, crate::trf!("{:.1} mV (fabryczne)", "{:.1} mV (stock)", base.mv), Some(&base), RichText::new(tr("punkt odniesienia", "baseline")).color(muted()));
                for s in &st.steps {
                    let mv = format!("{:.1} mV", st.points.get(s.pos).map_or(0.0, |p| p.mv));
                    match &s.outcome {
                        Outcome::Pass(m) => {
                            let chosen = st.finished && st.result == Some(s.pos);
                            let text = if chosen { RichText::new(tr("stabilne - zastosowane", "stable - applied")).color(ok()).strong() } else { RichText::new(tr("stabilne", "stable")).color(ok()) };
                            row(ui, mv, Some(m), text);
                        }
                        Outcome::Fail(e) => row(ui, mv, None, RichText::new(e).color(warn())),
                        Outcome::Testing => row(ui, mv, None, RichText::new(tr("test trwa...", "testing...")).color(accent())),
                    }
                }
            });
            if let (true, Some(m)) = (st.finished, st.result.and_then(|p| st.measure(p))) {
                ui.add_space(4.0);
                let low = st.lowest_pass().and_then(|p| st.points.get(p)).map_or(0.0, |p| p.mv);
                ui.label(
                    RichText::new(crate::trf!(
                        "Wynik: {:.1} mV zamiast {:.1} mV (najniższe udane {:.1} mV + zapas). Moc {:+.0} %, wynik {:+.1} %, wynik na wat {:+.0} %, temperatura {:+.0} °C. Test trwa minutę i nie zastąpi dłuższej gry: jeśli jakaś gra się wysypie, zaznacz na krzywej punkt o 12,5 mV wyższy i wyrównaj w prawo.",
                        "Result: {:.1} mV instead of {:.1} mV (lowest passing {:.1} mV + margin). Power {:+.0} %, score {:+.1} %, score per watt {:+.0} %, temperature {:+.0} °C. The benchmark runs for a minute and does not replace longer play: if a game crashes, select the point 12.5 mV higher on the curve and flatten to the right.",
                        st.result.and_then(|p| st.points.get(p)).map_or(m.mv, |p| p.mv),
                        base.mv,
                        low,
                        pct(m.watts as f64, base.watts as f64),
                        pct(m.score, base.score),
                        pct(m.per_watt(), base.per_watt()),
                        m.temp - base.temp
                    ))
                    .color(ok()),
                );
            }
        });
    sh.running
}
