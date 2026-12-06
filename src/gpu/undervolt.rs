//! Sprawność karty NVIDIA: wydajność na wat przy kolejnych limitach napięcia
//! (Overclock > Krzywa V/F).
//!
//! Przebieg (obciążenie i wynik: wbudowany test Tune Mark, ok. minuty):
//!
//! 1. Punkt odniesienia na krzywej fabrycznej: wynik, moc, typowy zegar
//!    i napięcie pod obciążeniem.
//! 2. Kolejne limity napięcia co 100 mV (albo 50 mV) w dół od napięcia pod
//!    obciążeniem. Przy każdym limicie karta dostaje blokadę zegara (NVML,
//!    `nvmlDeviceSetGpuLockedClocks`) na fabrycznym zegarze dla tego
//!    napięcia; krzywa zostaje fabryczna, więc napięcie spada razem z
//!    zegarem. Sama krzywa tu nie wystarcza: sterownik przesuwa punkt
//!    najwyżej o 1000 MHz, a przy 800 mV punkty wysokiego napięcia trzeba by
//!    obniżyć o ponad 1700 MHz. Każda para
//!    napięcie/zegar pochodzi z krzywej fabrycznej, więc nie jest
//!    podkręcaniem i nie wymaga szukania granicy stabilności.
//! 3. Koniec, gdy zegar spadnie poniżej 30 % zegara fabrycznego albo
//!    krzywa nie ma niższego punktu.
//!
//! Tabela pokazuje dla każdego limitu wynik, moc, zegar, wynik na wat
//! i temperaturę. Program wskazuje punkt z najlepszym wynikiem na wat
//! i najlepszy kompromis (najlepszy wynik na wat przy co najmniej 95 %
//! wydajności fabrycznej). Po pomiarach karta wraca do ustawień sprzed
//! nich; wybrany wiersz stosuje się przyciskiem (krzywa fabryczna i limit
//! zegara) i zapisuje w profilu 1-5 - blokada zegara znika po restarcie,
//! a profil ustawia ją ponownie.
//!
//! Pamięć karty nie jest zmieniana. Stan jest zapisywany przed każdym
//! krokiem (`gpu-undervolt.json`); krok zapisany jako „w trakcie” po
//! ponownym uruchomieniu oznacza zawieszenie i kończy pomiary niżej.

use serde::{Deserialize, Serialize};


/// Domyślny krok i dozwolone kroki limitu napięcia.
pub const STEPS_MV: [f32; 2] = [100.0, 50.0];
/// Pomiary kończą się, gdy zegar fabryczny punktu spadnie poniżej tej części
/// zegara pod obciążeniem.
const CLOCK_FLOOR: f64 = 0.30;
/// Kompromis: najlepszy wynik na wat przy co najmniej tej części wyniku fabrycznego.
const BALANCE_SCORE: f64 = 0.95;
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
    /// Pozycja punktu (limitu) na liście `State::points`.
    pub pos: usize,
    pub outcome: Outcome,
}

/// Ustawienia karty sprzed pomiarów (do przywrócenia).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Previous {
    pub core_khz: i32,
    pub deltas: Vec<(usize, i32)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub gpu: String,
    pub points: Vec<Point>,
    pub baseline: Option<Measure>,
    /// Krok limitu napięcia (mV).
    #[serde(default = "default_step")]
    pub step_mv: f32,
    pub steps: Vec<Step>,
    pub previous: Previous,
    pub finished: bool,
}

fn default_step() -> f32 {
    STEPS_MV[0]
}

impl Default for State {
    fn default() -> Self {
        Self { gpu: String::new(), points: Vec::new(), baseline: None, step_mv: default_step(), steps: Vec::new(), previous: Previous::default(), finished: false }
    }
}

/// Co zrobić dalej.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Baseline,
    Test(usize),
    Done,
}

impl State {
    /// Najwyższa pozycja o napięciu nie większym niż `mv`.
    fn at_or_below(&self, mv: f32) -> Option<usize> {
        self.points.iter().rposition(|p| p.mv <= mv + 0.01)
    }

    /// Limity do zmierzenia, od najwyższego: co `step_mv` poniżej napięcia
    /// pod obciążeniem, dopóki zegar fabryczny punktu nie spadnie poniżej
    /// progu. Każdy punkt krzywej najwyżej raz.
    pub fn plan(&self) -> Vec<usize> {
        let Some(base) = self.baseline else {
            return Vec::new();
        };
        let floor = base.mhz as f64 * 1000.0 * CLOCK_FLOOR;
        let step = if self.step_mv > 0.0 { self.step_mv } else { default_step() };
        let mut out: Vec<usize> = Vec::new();
        for k in 1..64 {
            let Some(pos) = self.at_or_below(base.mv - step * k as f32) else {
                break;
            };
            let p = self.points[pos];
            if (p.base_khz as f64) < floor {
                break;
            }
            if !out.contains(&pos) {
                out.push(pos);
            }
        }
        out
    }

    /// Następny krok - czysta funkcja stanu, więc pomiary można przerwać
    /// (także zawieszeniem komputera) i podjąć w tym samym miejscu.
    pub fn next(&self) -> Next {
        if self.baseline.is_none() {
            return Next::Baseline;
        }
        for pos in self.plan() {
            match self.steps.iter().find(|s| s.pos == pos).map(|s| &s.outcome) {
                None => return Next::Test(pos),
                Some(Outcome::Pass(_)) => {}
                // Niepowodzenie przy fabrycznej parze napięcie/zegar: niżej
                // nie schodzimy.
                Some(_) => return Next::Done,
            }
        }
        Next::Done
    }

    /// Limit zegara (MHz) dla limitu napięcia `pos`: fabryczny zegar punktu.
    pub fn clock_mhz(&self, pos: usize) -> u32 {
        (self.points[pos].base_khz / 1000).max(0) as u32
    }

    /// Udane pomiary limitów (pozycja, pomiar), od najwyższego napięcia.
    pub fn results(&self) -> Vec<(usize, Measure)> {
        self.steps
            .iter()
            .filter_map(|s| match s.outcome {
                Outcome::Pass(m) => Some((s.pos, m)),
                _ => None,
            })
            .collect()
    }

    /// Najlepszy wynik na wat: `None` - fabryczne, `Some(pos)` - limit.
    pub fn best(&self) -> Option<Option<usize>> {
        let base = self.baseline?;
        let mut best = (None, base.per_watt());
        for (pos, m) in self.results() {
            if m.per_watt() > best.1 {
                best = (Some(pos), m.per_watt());
            }
        }
        Some(best.0)
    }

    /// Najlepszy wynik na wat przy co najmniej 95 % wyniku fabrycznego.
    pub fn balanced(&self) -> Option<Option<usize>> {
        let base = self.baseline?;
        let mut best = (None, base.per_watt());
        for (pos, m) in self.results() {
            if m.score >= base.score * BALANCE_SCORE && m.per_watt() > best.1 {
                best = (Some(pos), m.per_watt());
            }
        }
        Some(best.0)
    }

    /// Szacowana liczba pozostałych przebiegów testu.
    pub fn runs_left(&self) -> usize {
        if self.baseline.is_none() {
            return 1 + (400.0 / self.step_mv.max(1.0)) as usize;
        }
        self.plan().iter().filter(|p| !self.steps.iter().any(|s| s.pos == **p)).count()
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

// --------------------------------- pomiary -----------------------------------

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

/// Krzywa fabryczna i limit zegara dla limitu `pos` (`None`: bez limitu).
fn apply_limit(b: &mut dyn Backend, gpu: usize, state: &State, pos: Option<usize>) -> Result<(), String> {
    let stock: Vec<(usize, i32)> = state.points.iter().map(|p| (p.index, 0)).collect();
    b.set_curve(gpu, &stock)?;
    b.set_clock_limit(gpu, pos.map(|p| state.clock_mhz(p)))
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
    /// Użytkownik przerwał pomiary albo zamknął okno testu.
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

    /// Zaczyna pomiary od nowa (`resume` = false) albo podejmuje przerwane.
    pub fn start(&self, gpu: usize, gpu_name: String, step_mv: f32, resume: bool, wake: impl Fn() + Send + Sync + 'static) {
        {
            let Ok(mut s) = self.shared.lock() else { return };
            if s.running {
                return;
            }
            s.running = true;
            s.message = None;
            s.phase = tr("Przygotowanie...", "Preparing...").to_owned();
            if !resume {
                s.state = State { gpu: gpu_name, step_mv, ..Default::default() };
            }
        }
        self.stop.store(false, Relaxed);
        let (shared, stop) = (self.shared.clone(), self.stop.clone());
        crate::spawn("gpu-efficiency", move || {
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

    // Nowe pomiary: zapamiętujemy ustawienia karty i krzywą fabryczną.
    if state.points.is_empty() {
        let curve = backend.curve(gpu)?;
        let core = backend.offsets(gpu)?.core.map(|c| c.value_khz).unwrap_or(0);
        state = update(shared, wake, |s| {
            s.state.previous = Previous { core_khz: core, deltas: curve.iter().map(|p| (p.index, p.delta_khz)).collect() };
            s.state.points = curve.iter().map(|p| Point { index: p.index, mv: p.volt_uv as f32 / 1000.0, base_khz: p.freq_khz as i64 - p.delta_khz as i64 }).collect();
        });
    }
    // Offset rdzenia przesuwa całą krzywą - na czas pomiarów zero.
    backend.set_offset(gpu, Domain::Core, 0)?;

    let restore = |b: &mut dyn Backend, state: &State| {
        let _ = b.set_clock_limit(gpu, None);
        let _ = b.set_curve(gpu, &state.previous.deltas);
        let _ = b.set_offset(gpu, Domain::Core, state.previous.core_khz);
    };

    loop {
        if stop.load(Relaxed) {
            restore(&mut *backend, &state);
            return Err(tr("Pomiary przerwane. Przywrócono poprzednie ustawienia karty; „Wznów” podejmie je w tym samym miejscu.", "Measurements stopped. The card's previous settings were restored; \"Resume\" continues from the same place.").to_owned());
        }
        match state.next() {
            Next::Baseline => {
                update(shared, wake, |s| s.phase = tr("Ustawienia fabryczne: punkt odniesienia", "Stock settings: baseline").to_owned());
                apply_limit(&mut *backend, gpu, &state, None)?;
                std::thread::sleep(Duration::from_secs(2));
                match run_test(&mut *backend, gpu, stop) {
                    Ok(Run::Ok(m)) => {
                        state = update(shared, wake, |s| s.state.baseline = Some(m));
                    }
                    Ok(Run::Cancelled) => stop.store(true, Relaxed),
                    Ok(Run::Fail(e)) | Err(e) => {
                        restore(&mut *backend, &state);
                        return Err(crate::trf!("Test na ustawieniach fabrycznych się nie powiódł ({e}).", "The benchmark failed on stock settings ({e})."));
                    }
                }
            }
            Next::Test(pos) => {
                let p = state.points[pos];
                state = update(shared, wake, |s| {
                    s.phase = crate::trf!("Limit {:.0} mV, {} MHz", "Limit {:.0} mV, {} MHz", p.mv, state.clock_mhz(pos));
                    // Zapis przed testem: po zawieszeniu wiadomo, który krok je spowodował.
                    s.state.steps.push(Step { pos, outcome: Outcome::Testing });
                });
                let outcome = match apply_limit(&mut *backend, gpu, &state, Some(pos)) {
                    Err(e) => Outcome::Fail(e),
                    Ok(()) => {
                        std::thread::sleep(Duration::from_secs(2));
                        match run_test(&mut *backend, gpu, stop) {
                            Ok(Run::Ok(m)) => Outcome::Pass(m),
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
                    // Po awarii sterownik mógł się zrestartować.
                    std::thread::sleep(RECOVERY);
                    backend = super::load_drivers().ok_or_else(no_driver)?;
                }
            }
            Next::Done => {
                state = update(shared, wake, |s| s.state.finished = true);
                restore(&mut *backend, &state);
                return Ok(tr("Pomiary zakończone. Przywrócono ustawienia karty sprzed pomiarów - wybrany limit zastosujesz przyciskiem w tabeli.", "Measurements finished. The card's settings from before were restored - apply a chosen limit with the button in the table.").to_owned());
            }
        }
    }
}

// ---------------------------------- UI -------------------------------------

use eframe::egui::{self, RichText};

use crate::theme::{accent, muted, ok, warn};

/// Co zakładka ma zrobić po kliknięciu.
pub enum Action {
    None,
    /// Krzywa fabryczna i limit zegara (MHz).
    Apply(u32),
    /// Krzywa fabryczna bez limitu zegara.
    Stock,
    /// Zdjęcie limitu zegara (krzywa bez zmian).
    ClearLimit,
}

/// Panel nad krzywą V/F. Zwraca akcję i `true`, gdy trwają pomiary (edycja
/// krzywej jest wtedy zablokowana).
pub fn ui(search: &Search, ui: &mut egui::Ui, gpu: usize, gpu_name: &str, step_choice: &mut f32, active: Option<u32>) -> (Action, bool) {
    let sh = search.shared();
    let st = &sh.state;
    let mut action = Action::None;
    egui::CollapsingHeader::new(RichText::new(tr("Sprawność - wydajność na wat przy kolejnych limitach napięcia", "Efficiency - performance per watt at stepped voltage limits")).strong())
        .id_salt("gpu_efficiency")
        .default_open(sh.running || st.baseline.is_some())
        .show(ui, |ui| {
            ui.label(
                RichText::new(tr(
                    "Program mierzy kartę testem Tune Mark najpierw na ustawieniach fabrycznych, a potem przy kolejnych limitach napięcia co 100 mV (albo 50 mV) w dół. Przy każdym limicie karta dostaje limit zegara równy fabrycznemu zegarowi przy tym napięciu, a krzywa zostaje fabryczna - napięcie i zegar spadają razem, więc to nie jest podkręcanie. Tabela pokazuje wynik, pobór mocy, zegar i wynik na wat; program wskazuje najlepszy wynik na wat i najlepszy kompromis (najwięcej na wat przy co najmniej 95 % wydajności). Pamięci karty nie dotyka. Każdy pomiar trwa około minuty, test zajmuje cały ekran. Po pomiarach karta wraca do ustawień sprzed nich. „Zastosuj” w tabeli ustawia krzywą fabryczną i limit zegara; zapisz to w profilu 1-5, bo limit zegara znika po restarcie komputera. Wymaga administratora.",
                    "The program measures the card with the Tune Mark benchmark, first on stock settings and then at voltage limits stepped down by 100 mV (or 50 mV). At every limit the card gets a clock limit equal to its stock clock at that voltage and the curve stays stock - voltage and clock drop together, so this is not overclocking. The table shows score, power draw, clock and score per watt; the program marks the best score per watt and the best balance (most per watt at 95 % of performance or more). It does not touch the card's memory. Each measurement takes about a minute and the benchmark takes the whole screen. Afterwards the card returns to its settings from before. \"Apply\" in the table sets the stock curve and the clock limit; save it to profiles 1-5, because the clock limit is cleared by a restart. Needs administrator rights.",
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
                    ui.label(RichText::new(crate::trf!("{} - zostało około {} pomiarów", "{} - about {} runs left", sh.phase, st.runs_left())).color(accent()));
                    return;
                }
                ui.label(tr("Krok:", "Step:"));
                for s in STEPS_MV {
                    ui.selectable_value(step_choice, s, format!("{s:.0} mV"));
                }
                let resumable = !st.finished && st.baseline.is_some() && !other_card;
                if resumable && ui.add_enabled(installed, egui::Button::new(tr("Wznów", "Resume"))).clicked() {
                    search.start(gpu, gpu_name.to_owned(), st.step_mv, true, wake.clone());
                }
                let label = if st.baseline.is_none() { tr("Zmierz sprawność", "Measure efficiency") } else { tr("Zmierz od nowa", "Measure again") };
                if ui.add_enabled(installed, egui::Button::new(label)).clicked() {
                    search.start(gpu, gpu_name.to_owned(), *step_choice, false, wake);
                }
                if st.baseline.is_some() && ui.button(tr("Wyczyść wyniki", "Clear results")).clicked() {
                    search.clear();
                }
            });
            if let Some((text, error)) = &sh.message {
                ui.label(RichText::new(text).color(if *error { warn() } else { ok() }));
            }
            if let (Some(mhz), false) = (active, sh.running) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(crate::trf!("Aktywny limit zegara: {} MHz.", "Active clock limit: {} MHz.", mhz)).color(accent()));
                    if ui.button(tr("Zdejmij limit", "Remove limit")).clicked() {
                        action = Action::ClearLimit;
                    }
                });
            }
            let Some(base) = st.baseline else {
                return;
            };
            ui.add_space(6.0);
            let pct = |a: f64, b: f64| if b > 0.0 { (a / b - 1.0) * 100.0 } else { 0.0 };
            let best = st.best();
            let balanced = st.balanced();
            let mark = |which: Option<usize>| {
                let mut tags = Vec::new();
                if best == Some(which) {
                    tags.push(tr("najlepszy wynik na wat", "best score per watt"));
                }
                if balanced == Some(which) {
                    tags.push(tr("najlepszy kompromis", "best balance"));
                }
                tags.join(", ")
            };
            egui::Grid::new("gpu_efficiency_steps").num_columns(8).spacing([14.0, 4.0]).striped(true).show(ui, |ui| {
                for h in [tr("Limit", "Limit"), tr("Zegar", "Clock"), tr("Wynik", "Score"), tr("Moc", "Power"), tr("Wynik / W", "Score / W"), tr("Temp. maks.", "Max temp."), "", ""] {
                    ui.label(RichText::new(h).strong().color(accent()));
                }
                ui.end_row();
                let mut row = |ui: &mut egui::Ui, limit: String, m: Option<&Measure>, note: RichText, which: Option<usize>| {
                    ui.label(limit);
                    match m {
                        Some(m) => {
                            ui.label(format!("{:.0} MHz", m.mhz));
                            ui.label(format!("{:.0} ({:+.0} %)", m.score, pct(m.score, base.score)));
                            ui.label(format!("{:.0} W ({:+.0} %)", m.watts, pct(m.watts as f64, base.watts as f64)));
                            let tag = mark(which);
                            let text = RichText::new(format!("{:.1} ({:+.0} %)", m.per_watt(), pct(m.per_watt(), base.per_watt())));
                            ui.label(if tag.is_empty() { text } else { text.color(ok()).strong() });
                            ui.label(format!("{:.0} °C", m.temp));
                            ui.label(if tag.is_empty() { note } else { RichText::new(tag).color(ok()) });
                            let clicked = match which {
                                Some(pos) => ui.button(tr("Zastosuj", "Apply")).clicked().then(|| Action::Apply(st.clock_mhz(pos))),
                                None => ui.button(tr("Fabryczne", "Stock")).clicked().then_some(Action::Stock),
                            };
                            if let Some(a) = clicked {
                                action = a;
                            }
                        }
                        None => {
                            for _ in 0..5 {
                                ui.label("-");
                            }
                            ui.label(note);
                            ui.label("");
                        }
                    }
                    ui.end_row();
                };
                row(ui, crate::trf!("fabryczne ({:.0} mV)", "stock ({:.0} mV)", base.mv), Some(&base), RichText::new(tr("punkt odniesienia", "baseline")).color(muted()), None);
                for s in &st.steps {
                    let limit = st.points.get(s.pos).map_or(String::new(), |p| format!("{:.0} mV / {} MHz", p.mv, st.clock_mhz(s.pos)));
                    match &s.outcome {
                        Outcome::Pass(m) => row(ui, limit, Some(m), RichText::new(""), Some(s.pos)),
                        Outcome::Fail(e) => row(ui, limit, None, RichText::new(e).color(warn()), Some(s.pos)),
                        Outcome::Testing => row(ui, limit, None, RichText::new(tr("test trwa...", "testing...")).color(accent()), Some(s.pos)),
                    }
                }
            });
            ui.label(
                RichText::new(tr(
                    "Wynik na wat to punkty testu na wat poboru karty. Moc to średnia z odczytów pod obciążeniem. Na laptopie limit mocy karty ustawia producent - przy limitach blisko fabrycznego karta może i tak pracować na tym samym poborze.",
                    "Score per watt is benchmark points per watt of card power. Power is the average of readings under load. On a laptop the maker sets the card's power limit - at limits close to stock the card may still run at the same power draw.",
                ))
                .small()
                .color(muted()),
            );
        });
    (action, sh.running)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Krzywa jak w RTX 5070 Laptop: punkty co 6,25 mV, zegar rośnie z napięciem.
    fn state(load_mv: f32, load_mhz: f32, step: f32) -> State {
        let points = (0..128)
            .map(|i| {
                let mv = 450.0 + i as f32 * 6.25;
                Point { index: i, mv, base_khz: ((mv as i64 - 450) * 4 + 180) * 1000 }
            })
            .collect();
        State { points, baseline: Some(Measure { score: 3600.0, watts: 100.0, temp: 70.0, mhz: load_mhz, mv: load_mv }), step_mv: step, ..Default::default() }
    }

    fn pass(score: f64, watts: f32) -> Outcome {
        Outcome::Pass(Measure { score, watts, ..Default::default() })
    }

    #[test]
    fn starts_with_baseline() {
        assert_eq!(State::default().next(), Next::Baseline);
    }

    #[test]
    fn plan_steps_down_until_clock_floor() {
        // 1000 mV i 2400 MHz: próg zegara 720 MHz, czyli punkt >= 585 mV.
        let s = state(1000.0, 2400.0, 100.0);
        let mvs: Vec<f32> = s.plan().iter().map(|p| s.points[*p].mv).collect();
        assert_eq!(mvs, [900.0, 800.0, 700.0, 600.0]);
        let s = state(1000.0, 2400.0, 50.0);
        assert_eq!(s.plan().len(), 8);
    }

    #[test]
    fn tests_in_order_and_stops_after_failure() {
        let mut s = state(1000.0, 2400.0, 100.0);
        let plan = s.plan();
        assert_eq!(s.next(), Next::Test(plan[0]));
        s.steps.push(Step { pos: plan[0], outcome: pass(3500.0, 80.0) });
        assert_eq!(s.next(), Next::Test(plan[1]));
        s.steps.push(Step { pos: plan[1], outcome: Outcome::Testing });
        assert!(interrupted(&mut s));
        assert_eq!(s.next(), Next::Done);
        assert_eq!(s.runs_left(), 2);
    }

    #[test]
    fn clock_limit_is_stock_clock_at_voltage() {
        let s = state(1000.0, 2400.0, 100.0);
        let pos = s.plan()[0];
        // 900 mV: (450 * 4 + 180) MHz.
        assert_eq!(s.clock_mhz(pos), 1980);
    }

    #[test]
    fn best_and_balanced() {
        let mut s = state(1000.0, 2400.0, 100.0);
        let plan = s.plan();
        // Fabryczne: 3600 / 100 W = 36 pkt/W.
        s.steps.push(Step { pos: plan[0], outcome: pass(3500.0, 80.0) }); // 43,75, 97 %
        s.steps.push(Step { pos: plan[1], outcome: pass(2800.0, 55.0) }); // 50,9, 78 %
        s.steps.push(Step { pos: plan[2], outcome: pass(1800.0, 40.0) }); // 45
        assert_eq!(s.best(), Some(Some(plan[1])));
        assert_eq!(s.balanced(), Some(Some(plan[0])));
        // Żaden limit nie jest lepszy od fabrycznych.
        let mut s = state(1000.0, 2400.0, 100.0);
        s.steps.push(Step { pos: plan[0], outcome: pass(3000.0, 100.0) });
        assert_eq!(s.best(), Some(None));
    }

    #[test]
    fn median_of_readings() {
        assert_eq!(median(&mut [3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&mut []), 0.0);
    }
}
