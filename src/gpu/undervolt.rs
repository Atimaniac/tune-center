//! Szukanie undervoltu karty NVIDIA z pomiarem sprawności
//! (Overclock > Krzywa V/F).
//!
//! Zasady wzięte z pomiarów na RTX 5070 (grudzień 2026):
//!
//! - Przy stałym napięciu wyższy zegar prawie nie zmienia wyniku na wat
//!   (moc rośnie tak samo jak wydajność). Dobry undervolt to więc
//!   najniższe stabilne napięcie i najwyższy stabilny zegar przy nim -
//!   nie obniżanie zegara razem z napięciem.
//! - Karta zbija zegar o kilka stopni po 15 MHz, gdy się grzeje (GPU Boost
//!   przesuwa się w lewo po krzywej). Zmierzony zegar nie jest więc miarą
//!   stabilności i nie może być celem następnego kroku.
//! - Zegar celu musi być wielokrotnością 15 MHz (krok sterownika). Cel
//!   spoza siatki sterownik zaokrągla tak, że część punktów krzywej trafia
//!   wyżej i karta sięga po wyższe napięcie (2850 MHz: 855 mV, 2875 MHz:
//!   885 mV przy tej samej krzywej od 860 mV).
//! - Przy granicy jeden przebieg nie wystarcza (ten sam cel raz przeszedł,
//!   raz nie) - wynik jest potwierdzany dwoma przebiegami i ma zapas.
//!
//! Przebieg (obciążenie i wynik: wbudowany test Tune Mark, ok. minuty):
//!
//! 1. Punkt odniesienia na krzywej fabrycznej: wynik, moc, zegar i napięcie
//!    pod obciążeniem. Zegar celu = zmierzony zegar zaokrąglony w dół do 15 MHz.
//! 2. Faza „napięcie”: krzywa płaska od punktu o krok (25 mV) niżej, potem
//!    o kolejne kroki, zawsze na tym samym zegarze celu. Koniec przy
//!    pierwszym niestabilnym kroku, gdy sterownik nie pozwala już ustawić
//!    krzywej (offset punktu ponad +1000 MHz) albo gdy zmierzone napięcie
//!    przestaje spadać.
//! 3. Faza „zegar”: przy najniższym stabilnym napięciu zegar w górę co
//!    30 MHz do pierwszego niestabilnego kroku albo granicy sterownika.
//! 4. Faza „potwierdzenie”: najwyższy stabilny zegar minus 30 MHz zapasu,
//!    dwa przebiegi, po każdym 15 s skoków obciążenia (`pulse`) i 30 s
//!    obciążenia zmiennego (`pulse::ramp`); niestabilny
//!    przebieg obniża zegar o 15 MHz.
//!
//! Krok jest niestabilny, gdy test się wysypał, zawiesił, sterownik zgłosił
//! błąd w dzienniku Windows albo 15 s kontroli obliczeń po przebiegu
//! (`pulse::sustained`, na tej samej krzywej) dało zły wynik. Gdy karta
//! pracowała na napięciu wyższym o ponad 25 mV od testowanego punktu (sama je
//! podniosła), przebieg jest powtarzany po ochłodzeniu; drugi raz - krok
//! odpada. Po pomiarach karta wraca do ustawień sprzed nich; wynik albo
//! dowolny wiersz tabeli stosuje się przyciskiem (zwykła krzywa - profil 1-5
//! zapamiętuje ją na stałe). Pamięć karty nie
//! jest zmieniana. Stan jest zapisywany przed każdym krokiem
//! (`gpu-undervolt.json`); krok zapisany jako „w trakcie” po ponownym
//! uruchomieniu oznacza zawieszenie i liczy się jako niestabilny.

use serde::{Deserialize, Serialize};

use super::curve_editor::{delta_range, SLOPE_POINTS};

/// Domyślny krok napięcia i dozwolone kroki.
pub const STEPS_MV: [f32; 3] = [25.0, 12.5, 50.0];
/// Krok zegara sterownika, krok fazy „zegar” i zapas wyniku (MHz).
const GRID_MHZ: u32 = 15;
const CLOCK_STEP_MHZ: u32 = 30;
const MARGIN_MHZ: u32 = 30;
/// Faza „zegar” nie wychodzi wyżej niż tyle ponad zegar celu.
const CLOCK_RANGE_MHZ: u32 = 450;
/// Potwierdzenie schodzi najwyżej tyle poniżej zegaru celu.
const CONFIRM_FLOOR_MHZ: u32 = 150;
/// Liczba udanych przebiegów wyniku.
const CONFIRM: usize = 2;
/// Najniższy limit napięcia i najwięcej kroków.
const MIN_MV: f32 = 650.0;
const MAX_STEPS: usize = 40;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Voltage,
    Clock,
    Confirm,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub phase: Phase,
    /// Limit napięcia (mV, napięcie punktu krzywej) i zegar celu (MHz).
    pub mv: f32,
    pub mhz: u32,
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
    #[serde(default = "default_step")]
    pub step_mv: f32,
    #[serde(default)]
    pub steps: Vec<Step>,
    pub previous: Previous,
    pub finished: bool,
    /// Wynik szukania: limit napięcia i zegar.
    #[serde(default)]
    pub result: Option<(f32, u32)>,
    /// Krzywa z łagodnym zejściem pod limitem. Wyniki zapisane przez starszą
    /// wersję (brak pola) zostają przy krzywej, na której były testowane.
    #[serde(default)]
    pub slope: bool,
}

fn default_step() -> f32 {
    STEPS_MV[0]
}

impl Default for State {
    fn default() -> Self {
        Self { gpu: String::new(), points: Vec::new(), baseline: None, step_mv: default_step(), steps: Vec::new(), previous: Previous::default(), finished: false, result: None, slope: true }
    }
}

/// Co zrobić dalej.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    Baseline,
    Test(Phase, f32, u32),
    /// Koniec; wynik (limit napięcia, zegar) albo `None` - bez undervoltu.
    Done(Option<(f32, u32)>),
}

/// Zegar zaokrąglony w dół do kroku sterownika.
pub fn grid(mhz: u32) -> u32 {
    mhz - mhz % GRID_MHZ
}

impl State {
    /// Najwyższa pozycja o napięciu nie większym niż `mv`.
    fn at_or_below(&self, mv: f32) -> Option<usize> {
        self.points.iter().rposition(|p| p.mv <= mv + 0.01)
    }

    /// Napięcie punktu krzywej dla limitu `mv`.
    fn snap(&self, mv: f32) -> Option<f32> {
        self.at_or_below(mv).map(|p| self.points[p].mv)
    }

    /// Offsety krzywej: od limitu `mv` w prawo płasko na `mhz`, kilka punktów
    /// tuż poniżej z offsetem punktu limitu (`SLOPE_POINTS`), niższe fabryczne. `None`, gdy sterownik nie pozwoli tego
    /// ustawić (offset punktu poza zakresem sterownika) albo nie ma takiego punktu.
    pub fn deltas(&self, mv: f32, mhz: u32) -> Option<Vec<(usize, i32)>> {
        let pos = self.at_or_below(mv)?;
        let target = mhz as i64 * 1000;
        let (lo, hi) = delta_range();
        let slope = if self.slope { (target - self.points[pos].base_khz).max(0) } else { 0 };
        let mut out = Vec::with_capacity(self.points.len());
        for (i, p) in self.points.iter().enumerate() {
            let d = if i >= pos {
                target - p.base_khz
            } else if i + SLOPE_POINTS >= pos {
                slope
            } else {
                0
            };
            if d < lo as i64 || d > hi as i64 {
                return None;
            }
            out.push((p.index, d as i32));
        }
        Some(out)
    }

    /// Wyniki kroków przy `mv`/`mhz`; `phase` - tylko z tej fazy (fazy
    /// „napięcie” nie cofa nieudane potwierdzenie na tym samym zegarze).
    fn outcomes(&self, mv: f32, mhz: u32, phase: Option<Phase>) -> impl Iterator<Item = &Outcome> {
        self.steps
            .iter()
            .filter(move |s| (s.mv - mv).abs() < 0.01 && s.mhz == mhz && phase.is_none_or(|p| p == s.phase))
            .map(|s| &s.outcome)
    }

    fn passes(&self, mv: f32, mhz: u32) -> usize {
        self.outcomes(mv, mhz, None).filter(|o| matches!(o, Outcome::Pass(_))).count()
    }

    fn failed(&self, mv: f32, mhz: u32, phase: Option<Phase>) -> bool {
        self.outcomes(mv, mhz, phase).any(|o| !matches!(o, Outcome::Pass(_)))
    }

    fn measure(&self, mv: f32, mhz: u32) -> Option<Measure> {
        self.outcomes(mv, mhz, None).find_map(|o| match o {
            Outcome::Pass(m) => Some(*m),
            _ => None,
        })
    }

    /// Zegar celu: zegar pod obciążeniem na krzywej fabrycznej, w siatce 15 MHz.
    pub fn target_mhz(&self) -> Option<u32> {
        self.baseline.map(|b| grid(b.mhz.max(0.0) as u32))
    }

    /// Następny krok - czysta funkcja stanu, więc pomiary można przerwać
    /// (także zawieszeniem komputera) i podjąć w tym samym miejscu.
    pub fn next(&self) -> Next {
        let Some(base) = self.baseline else {
            return Next::Baseline;
        };
        let target = grid(base.mhz.max(0.0) as u32);
        let step = if self.step_mv > 0.0 { self.step_mv } else { default_step() };
        if self.steps.len() >= MAX_STEPS {
            return Next::Done(None);
        }

        // Faza „napięcie”: coraz niższy limit na zegarze celu.
        let mut low: Option<(f32, Measure)> = None;
        for k in 1..64 {
            let raw = base.mv - step * k as f32;
            let Some(mv) = self.snap(raw).filter(|_| raw >= MIN_MV) else { break };
            if low.is_some_and(|(prev, _)| (prev - mv).abs() < 0.01) || self.deltas(mv, target).is_none() {
                break;
            }
            if self.failed(mv, target, Some(Phase::Voltage)) {
                break;
            }
            let Some(m) = self.measure(mv, target) else {
                return Next::Test(Phase::Voltage, mv, target);
            };
            // Zmierzone napięcie przestało spadać - niżej nic się nie zmieni.
            let flat = low.is_some_and(|(_, prev)| m.mv >= prev.mv - 1.0);
            low = Some((mv, m));
            if flat {
                break;
            }
        }
        let Some((mv, _)) = low else {
            return Next::Done(None);
        };

        // Faza „zegar”: w górę co 30 MHz przy najniższym stabilnym napięciu.
        let mut top = target;
        let mut f = target + CLOCK_STEP_MHZ;
        while f <= target + CLOCK_RANGE_MHZ && self.deltas(mv, f).is_some() {
            if self.failed(mv, f, Some(Phase::Clock)) {
                break;
            }
            if self.passes(mv, f) == 0 {
                return Next::Test(Phase::Clock, mv, f);
            }
            top = f;
            f += CLOCK_STEP_MHZ;
        }

        // Faza „potwierdzenie”: zapas i dwa udane przebiegi.
        let mut fin = top.saturating_sub(MARGIN_MHZ).max(target);
        loop {
            if !self.failed(mv, fin, None) {
                if self.passes(mv, fin) >= CONFIRM {
                    return Next::Done(Some((mv, fin)));
                }
                return Next::Test(Phase::Confirm, mv, fin);
            }
            if fin <= target.saturating_sub(CONFIRM_FLOOR_MHZ) {
                return Next::Done(None);
            }
            fin -= GRID_MHZ;
        }
    }

    /// Udane kroki (indeks kroku, pomiar).
    pub fn results(&self) -> Vec<(usize, Measure)> {
        self.steps
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match s.outcome {
                Outcome::Pass(m) => Some((i, m)),
                _ => None,
            })
            .collect()
    }

    fn best_by(&self, keep: impl Fn(&Measure) -> bool) -> Option<Option<usize>> {
        let base = self.baseline?;
        let mut best = (None, base.per_watt());
        for (i, m) in self.results() {
            if keep(&m) && m.per_watt() > best.1 {
                best = (Some(i), m.per_watt());
            }
        }
        Some(best.0)
    }

    /// Najlepszy wynik na wat: `None` - fabryczne, `Some(i)` - krok.
    pub fn best(&self) -> Option<Option<usize>> {
        self.best_by(|_| true)
    }

    /// Najlepszy wynik na wat przy co najmniej 95 % wyniku fabrycznego.
    pub fn balanced(&self) -> Option<Option<usize>> {
        let floor = self.baseline?.score * BALANCE_SCORE;
        self.best_by(|m| m.score >= floor)
    }

    /// Szacowana liczba pozostałych przebiegów (każdy krok przechodzi).
    pub fn runs_left(&self) -> usize {
        let mut sim = self.clone();
        for n in 0..MAX_STEPS {
            match sim.next() {
                Next::Baseline => return 12,
                Next::Test(phase, mv, mhz) => {
                    // Napięcie przechodzi i spada; zegar przechodzi do granicy sterownika.
                    let m = Measure { mv: mv - 5.0, score: 1.0, watts: 1.0, mhz: mhz as f32, temp: 0.0 };
                    sim.steps.push(Step { phase, mv, mhz, outcome: Outcome::Pass(m) });
                }
                Next::Done(_) => return n,
            }
        }
        MAX_STEPS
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
/// Plik z poprzedniej wersji modułu (inny format) jest pomijany.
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
/// Skoki obciążenia po każdym przebiegu potwierdzenia.
const PULSES: Duration = Duration::from_secs(15);
/// Obciążenie zmienne po skokach obciążenia w fazie potwierdzenia.
const RAMP: Duration = Duration::from_secs(30);
/// Ciągła kontrola obliczeń co do bitu po każdym przebiegu testu.
const COMPUTE_CHECK: Duration = Duration::from_secs(15);
/// Napięcie pod obciążeniem wyższe od testowanego punktu o więcej niż tyle
/// (mV) znaczy, że karta sama podniosła napięcie - przebieg nie sprawdził
/// testowanego ustawienia.
const VOLT_TOLERANCE_MV: f32 = 25.0;
/// Chłodzenie przed powtórką przebiegu z za wysokim napięciem.
const VOLT_RETRY_COOL: Duration = Duration::from_secs(60);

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

/// Zapisuje krzywą (`None`: fabryczna) i sprawdza odczytem, że żaden punkt
/// powyżej limitu nie ma wyższego zegara (sterownik zaokrągla zegary).
fn apply_curve(b: &mut dyn Backend, gpu: usize, state: &State, limit: Option<(f32, u32)>) -> Result<(), String> {
    // Na czas zapisu sufit zegara równy celowi (z zapasem kroku sterownika):
    // w trakcie zapisu punkt po punkcie krzywa nie może chwilowo sięgnąć
    // wyżej niż testowany zegar. Zdejmowany po sprawdzeniu krzywej.
    let guarded = limit.is_some_and(|(_, mhz)| b.set_clock_limit(gpu, Some(mhz + GRID_MHZ)).is_ok());
    if !guarded {
        let _ = b.set_clock_limit(gpu, None);
    }
    let result = write_curve(b, gpu, state, limit);
    if guarded {
        let _ = b.set_clock_limit(gpu, None);
    }
    result
}

fn write_curve(b: &mut dyn Backend, gpu: usize, state: &State, limit: Option<(f32, u32)>) -> Result<(), String> {
    let Some((mv, mhz)) = limit else {
        let stock: Vec<(usize, i32)> = state.points.iter().map(|p| (p.index, 0)).collect();
        return b.set_curve(gpu, &stock);
    };
    let mut deltas = state.deltas(mv, mhz).ok_or_else(|| tr("sterownik nie pozwala ustawić takiej krzywej", "the driver does not allow such a curve").to_owned())?;
    b.set_curve(gpu, &deltas)?;
    let pos = state.at_or_below(mv).unwrap_or(0);
    let anchor_index = state.points[pos].index;
    for round in 0..4 {
        let read = b.curve(gpu)?;
        let Some(anchor) = read.iter().find(|p| p.index == anchor_index).map(|p| p.freq_khz as i64) else {
            return Err(tr("karta nie zwróciła punktu krzywej", "the card did not return the curve point").to_owned());
        };
        let mut lowered = false;
        for p in read.iter().filter(|p| p.index > anchor_index && p.freq_khz as i64 > anchor) {
            if let Some(d) = deltas.iter_mut().find(|d| d.0 == p.index) {
                d.1 = (d.1 - (p.freq_khz as i64 - anchor) as i32 - round * 7_500).clamp(delta_range().0, delta_range().1);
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
    /// Użytkownik przerwał pomiary albo zamknął okno testu.
    Cancelled,
}

/// Jeden przebieg testu z odczytami karty co sekundę.
fn run_test(b: &mut dyn Backend, gpu: usize, stop: &AtomicBool) -> Result<Run, String> {
    let since_unix = crate::whea::now();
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
    let r = match ran {
        Ran::Stopped | Ran::Closed => return Ok(Run::Cancelled),
        Ran::Crashed => return Ok(Run::Fail(tr("test zakończył się awarią", "the benchmark crashed").to_owned())),
        Ran::TimedOut => return Ok(Run::Fail(tr("test się zawiesił", "the benchmark hung").to_owned())),
        Ran::Result(_) if error => return Ok(Run::Fail(tr("sterownik karty zgłosił błąd", "the graphics driver reported an error").to_owned())),
        Ran::Result(r) => r,
    };
    if mhz.is_empty() || mv.is_empty() {
        return Err(tr("brak odczytów zegara i napięcia karty pod obciążeniem", "no clock and voltage readings from the card under load").to_owned());
    }
    // Kontrola obliczeń co do bitu zaraz po teście, na tej samej krzywej
    // (osobno, żeby nie zaniżać wyniku testu).
    let checked = Instant::now();
    match super::pulse::sustained(COMPUTE_CHECK, stop) {
        Err(e) => return Ok(Run::Fail(e)),
        Ok(o) if o.wrong > 0 => {
            return Ok(Run::Fail(crate::trf!("karta źle policzyła {} z {} porcji kontroli obliczeń", "the card miscalculated {} of {} compute-check batches", o.wrong, o.pulses)));
        }
        Ok(_) if driver_error(checked.elapsed() + Duration::from_secs(2)) => {
            return Ok(Run::Fail(tr("sterownik karty zgłosił błąd przy kontroli obliczeń", "the graphics driver reported an error during the compute check").to_owned()));
        }
        Ok(_) if stop.load(Relaxed) => return Ok(Run::Cancelled),
        Ok(_) => {}
    }
    // Błąd sprzętowy zapisany przez Windows (WHEA) w trakcie przebiegu: sprzęt
    // pracował na granicy, nawet jeśli test przeszedł.
    let whea = crate::whea::since(since_unix);
    if !whea.is_empty() {
        return Ok(Run::Fail(crate::trf!(
            "Windows zapisał błąd sprzętowy w trakcie testu: {}",
            "Windows logged a hardware error during the test: {}",
            crate::whea::describe(&whea)
        )));
    }
    let avg = if watts.is_empty() { 0.0 } else { watts.iter().sum::<f32>() / watts.len() as f32 };
    Ok(Run::Ok(Measure { score: r.score, watts: avg, temp, mhz: median(&mut mhz), mv: median(&mut mv) }))
}

/// Czy karta pracowała pod obciążeniem na wyraźnie wyższym napięciu niż
/// testowany punkt krzywej (sama je podniosła).
fn voltage_too_high(load_mv: f32, tested_mv: f32) -> bool {
    load_mv > tested_mv + VOLT_TOLERANCE_MV
}

/// Przebieg testu ustawienia `mv`: gdy karta pracowała na wyższym napięciu,
/// przebieg jest powtarzany po ochłodzeniu; drugi raz to samo - ustawienie
/// odpada (karta nie utrzymuje tego zegara przy tym napięciu).
fn run_at(b: &mut dyn Backend, gpu: usize, stop: &AtomicBool, tested_mv: f32) -> Result<Run, String> {
    for attempt in 0..2 {
        match run_test(b, gpu, stop)? {
            Run::Ok(m) if voltage_too_high(m.mv, tested_mv) => {
                if attempt == 1 {
                    return Ok(Run::Fail(crate::trf!(
                        "karta pracowała na {:.0} mV zamiast {:.0} mV (sama podniosła napięcie)",
                        "the card ran at {:.0} mV instead of {:.0} mV (it raised the voltage itself)",
                        m.mv,
                        tested_mv
                    )));
                }
                let until = Instant::now() + VOLT_RETRY_COOL;
                while Instant::now() < until {
                    if stop.load(Relaxed) {
                        return Ok(Run::Cancelled);
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
            other => return Ok(other),
        }
    }
    unreachable!()
}

/// Skoki obciążenia po udanym przebiegu: `Some` - ustawienie odpada.
fn jumps(stop: &AtomicBool) -> Option<String> {
    let since_unix = crate::whea::now();
    let started = Instant::now();
    let result = super::pulse::run(PULSES, stop);
    if driver_error(started.elapsed() + Duration::from_secs(2)) {
        return Some(tr("sterownik karty zgłosił błąd przy skokach obciążenia", "the graphics driver reported an error during load jumps").to_owned());
    }
    match result {
        Ok(o) if o.wrong > 0 => Some(crate::trf!("karta źle policzyła {} z {} skoków obciążenia", "the card miscalculated {} of {} load jumps", o.wrong, o.pulses)),
        Ok(_) => {
            let whea = crate::whea::since(since_unix);
            if !whea.is_empty() {
                return Some(crate::trf!(
                    "Windows zapisał błąd sprzętowy przy skokach obciążenia: {}",
                    "Windows logged a hardware error during load jumps: {}",
                    crate::whea::describe(&whea)
                ));
            }
            varying_load(stop)
        }
        Err(e) => Some(e),
    }
}

/// Obciążenie zmienne (20-100 % i z powrotem) po skokach obciążenia: przy
/// częściowym obciążeniu karta sięga po najwyższe zegary. `Some` - ustawienie odpada.
fn varying_load(stop: &AtomicBool) -> Option<String> {
    if stop.load(Relaxed) {
        return None;
    }
    let since_unix = crate::whea::now();
    let started = Instant::now();
    let result = super::pulse::ramp(RAMP, stop);
    if driver_error(started.elapsed() + Duration::from_secs(2)) {
        return Some(tr("sterownik karty zgłosił błąd przy zmiennym obciążeniu", "the graphics driver reported an error during varying load").to_owned());
    }
    match result {
        Ok(o) if o.wrong > 0 => Some(crate::trf!("karta źle policzyła {} z {} porcji przy zmiennym obciążeniu", "the card miscalculated {} of {} batches during varying load", o.wrong, o.pulses)),
        Ok(_) => {
            let whea = crate::whea::since(since_unix);
            (!whea.is_empty()).then(|| {
                crate::trf!(
                    "Windows zapisał błąd sprzętowy przy zmiennym obciążeniu: {}",
                    "Windows logged a hardware error during varying load: {}",
                    crate::whea::describe(&whea)
                )
            })
        }
        Err(e) => Some(e),
    }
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

    /// Zaczyna szukanie od nowa (`resume` = false) albo podejmuje przerwane.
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
        crate::spawn("gpu-undervolt", move || {
            // Pomiary potrzebują pełnych zegarów - bez planu Eco.
            let full = super::eco::Hold::new();
            let result = work(&shared, &stop, gpu, &wake);
            drop(full);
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

fn phase_name(p: Phase) -> &'static str {
    match p {
        Phase::Voltage => tr("napięcie", "voltage"),
        Phase::Clock => tr("zegar", "clock"),
        Phase::Confirm => tr("potwierdzenie", "confirmation"),
    }
}

fn work(shared: &Arc<Mutex<Shared>>, stop: &AtomicBool, gpu: usize, wake: &impl Fn()) -> Result<String, String> {
    let no_driver = || tr("brak sterownika karty", "no graphics driver").to_owned();
    let mut backend = super::load_drivers().ok_or_else(no_driver)?;
    let mut state = shared.lock().map(|s| s.state.clone()).map_err(|_| no_driver())?;

    super::curve_editor::set_delta_range(backend.offsets(gpu)?.core);
    // Nowe szukanie: zapamiętujemy ustawienia karty i krzywą fabryczną.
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

    // Dziennik profili (awarie a profile): na czas szukania osobny wpis,
    // po przywróceniu ustawień znowu profil sprzed szukania.
    use crate::profile_log::{self, Kind};
    let before = profile_log::last(Kind::Gpu).unwrap_or_else(|| profile_log::stock_name(Kind::Gpu).to_owned());
    profile_log::record(Kind::Gpu, tr("szukanie undervoltu (testy)", "undervolt search (tests)"));

    let restore = |b: &mut dyn Backend, state: &State| {
        let _ = b.set_curve(gpu, &state.previous.deltas);
        let _ = b.set_offset(gpu, Domain::Core, state.previous.core_khz);
        profile_log::record(Kind::Gpu, &before);
    };

    loop {
        if stop.load(Relaxed) {
            restore(&mut *backend, &state);
            return Err(tr("Szukanie przerwane. Przywrócono poprzednie ustawienia karty; „Wznów” podejmie je w tym samym miejscu.", "Search stopped. The card's previous settings were restored; \"Resume\" continues from the same place.").to_owned());
        }
        match state.next() {
            Next::Baseline => {
                update(shared, wake, |s| s.phase = tr("Ustawienia fabryczne: punkt odniesienia", "Stock settings: baseline").to_owned());
                apply_curve(&mut *backend, gpu, &state, None)?;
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
            Next::Test(phase, mv, mhz) => {
                state = update(shared, wake, |s| {
                    s.phase = crate::trf!("Faza: {} - test {:.1} mV / {} MHz", "Phase: {} - testing {:.1} mV / {} MHz", phase_name(phase), mv, mhz);
                    // Zapis przed testem: po zawieszeniu wiadomo, który krok je spowodował.
                    s.state.steps.push(Step { phase, mv, mhz, outcome: Outcome::Testing });
                });
                let outcome = match apply_curve(&mut *backend, gpu, &state, Some((mv, mhz))) {
                    Err(e) => Outcome::Fail(e),
                    Ok(()) => {
                        std::thread::sleep(Duration::from_secs(2));
                        match run_at(&mut *backend, gpu, stop, mv) {
                            Ok(Run::Ok(m)) => match (phase == Phase::Confirm).then(|| jumps(stop)).flatten() {
                                Some(e) => Outcome::Fail(e),
                                None => Outcome::Pass(m),
                            },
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
                    let _ = backend.set_offset(gpu, Domain::Core, 0);
                }
            }
            Next::Done(result) => {
                state = update(shared, wake, |s| {
                    s.state.finished = true;
                    s.state.result = result;
                });
                restore(&mut *backend, &state);
                return match result {
                    Some((mv, mhz)) => Ok(crate::trf!(
                        "Gotowe: {:.1} mV / {} MHz (najwyższy stabilny zegar minus {} MHz zapasu, potwierdzony {} razy). Przywrócono ustawienia sprzed szukania - wynik zastosujesz przyciskiem „Zastosuj wynik”.",
                        "Done: {:.1} mV / {} MHz (highest stable clock minus {} MHz margin, confirmed {} times). The settings from before the search were restored - apply the result with \"Apply result\".",
                        mv, mhz, MARGIN_MHZ, CONFIRM
                    )),
                    None => Err(tr("Nie znaleziono stabilnego undervoltu. Przywrócono ustawienia sprzed szukania.", "No stable undervolt was found. The settings from before the search were restored.").to_owned()),
                };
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
    /// Krzywa: offsety i punkt wyrównania (indeks w tabeli sterownika).
    Apply(Vec<(usize, i32)>, usize),
    /// Krzywa fabryczna.
    Stock,
    /// Zdjęcie limitu zegara (z profilu z wersji 0.62.0).
    ClearLimit,
}

fn apply_action(st: &State, mv: f32, mhz: u32) -> Option<Action> {
    let anchor = st.at_or_below(mv).map(|p| st.points[p].index)?;
    st.deltas(mv, mhz).map(|d| Action::Apply(d, anchor))
}

/// Panel nad krzywą V/F. Zwraca akcję i `true`, gdy trwa szukanie (edycja
/// krzywej jest wtedy zablokowana).
pub fn ui(search: &Search, ui: &mut egui::Ui, gpu: usize, gpu_name: &str, step_choice: &mut f32, active: Option<u32>) -> (Action, bool) {
    let sh = search.shared();
    let st = &sh.state;
    let mut action = Action::None;
    egui::CollapsingHeader::new(RichText::new(tr("Szukanie undervoltu - najniższe napięcie, najwyższy stabilny zegar", "Undervolt search - lowest voltage, highest stable clock")).strong())
        .id_salt("gpu_efficiency")
        .default_open(sh.running || st.baseline.is_some())
        .show(ui, |ui| {
            ui.label(
                RichText::new(tr(
                    "Najpierw test Tune Mark na ustawieniach fabrycznych: zegar, który karta trzyma pod obciążeniem, staje się celem (w krokach po 15 MHz, jak w sterowniku). Faza „napięcie”: krzywa płaska od coraz niższego napięcia (co 25 mV) na tym samym zegarze, aż do pierwszej niestabilności, granicy sterownika albo gdy napięcie pracy przestaje spadać. Faza „zegar”: przy najniższym stabilnym napięciu zegar w górę co 30 MHz do pierwszej niestabilności. Wynik to najwyższy stabilny zegar minus 30 MHz zapasu, potwierdzony dwoma przebiegami; po każdym z nich 15 s skoków obciążenia (praca włączana i wyłączana do kilkuset razy na sekundę), bo część niestabilnych ustawień zawiesza się dopiero wtedy, a potem 30 s zmiennego obciążenia (od 20 do 100 % i z powrotem - przy częściowym obciążeniu karta sięga po najwyższe zegary). Po każdym przebiegu 15 s kontroli obliczeń na tej samej krzywej: karta bez przerwy liczy zadanie ze znanym wynikiem, a jeden zły bit oznacza niestabilność (osobno, więc nie zaniża wyniku testu). Jeśli karta pracowała na napięciu wyższym o ponad 25 mV od testowanego, przebieg jest powtarzany po ochłodzeniu, a za drugim razem krok odpada. Karta zbija zegar o kilka kroków, gdy się grzeje - to normalne i nie zmienia celu. Pamięci karty program nie dotyka. Każdy krok to około półtorej minuty testu na pełnym ekranie, razem zwykle 10-15 kroków. Po szukaniu karta wraca do ustawień sprzed niego, a wynik albo dowolny wiersz stosujesz przyciskiem i zapisujesz w profilu 1-5.",
                    "First a Tune Mark run on stock settings: the clock the card holds under load becomes the target (in 15 MHz steps, like the driver). Voltage phase: the curve is flat from a lower and lower voltage (25 mV steps) at the same clock, until the first instability, the driver limit or until the working voltage stops dropping. Clock phase: at the lowest stable voltage the clock goes up in 30 MHz steps until the first instability. The result is the highest stable clock minus a 30 MHz margin, confirmed by two runs, each followed by 15 s of load jumps (work switched on and off up to a few hundred times a second), because some unstable settings only fail then, followed by 30 s of varying load (20 to 100 % and back - at partial load the card reaches its highest clocks). After every run, 15 s of compute check on the same curve: the card keeps solving a task with a known result, and a single wrong bit means instability (run separately, so it does not lower the benchmark score). If the card ran more than 25 mV above the tested voltage, the run is repeated after a cool-down, and a second time the step fails. The card lowers its clock by a few steps as it warms up - that is normal and does not change the target. The card's memory is not touched. Each step is about a minute and a half of full-screen benchmark, usually 10-15 steps in total. Afterwards the card returns to its settings from before; apply the result or any row with its button and save it to profiles 1-5.",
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
                    ui.label(RichText::new(crate::trf!("{} - zostało co najmniej {} kroków", "{} - at least {} steps left", sh.phase, st.runs_left())).color(accent()));
                    return;
                }
                ui.label(tr("Krok napięcia:", "Voltage step:"));
                for s in STEPS_MV {
                    ui.selectable_value(step_choice, s, format!("{s} mV"));
                }
                let resumable = !st.finished && st.baseline.is_some() && !other_card;
                if resumable && ui.add_enabled(installed, egui::Button::new(tr("Wznów", "Resume"))).clicked() {
                    search.start(gpu, gpu_name.to_owned(), st.step_mv, true, wake.clone());
                }
                let label = if st.baseline.is_none() { tr("Szukaj undervoltu", "Find undervolt") } else { tr("Szukaj od nowa", "Search again") };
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
            let pct = |a: f64, b: f64| if b > 0.0 { (a / b - 1.0) * 100.0 } else { 0.0 };
            // Wynik szukania z jego pomiarem.
            if let (false, Some((mv, mhz))) = (sh.running, st.result) {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let m = st.measure(mv, mhz);
                    let text = match m {
                        Some(m) => crate::trf!(
                            "Wynik: krzywa płaska od {:.1} mV na {} MHz - pod obciążeniem {:.0} MHz przy {:.0} mV, wydajność {:+.1} %, moc {:+.0} %, wynik na wat {:+.0} %.",
                            "Result: curve flat from {:.1} mV at {} MHz - under load {:.0} MHz at {:.0} mV, performance {:+.1} %, power {:+.0} %, score per watt {:+.0} %.",
                            mv, mhz, m.mhz, m.mv, pct(m.score, base.score), pct(m.watts as f64, base.watts as f64), pct(m.per_watt(), base.per_watt())
                        ),
                        None => crate::trf!("Wynik: krzywa płaska od {:.1} mV na {} MHz.", "Result: curve flat from {:.1} mV at {} MHz.", mv, mhz),
                    };
                    ui.label(RichText::new(text).color(ok()).strong());
                    if let Some(a) = ui.button(tr("Zastosuj wynik", "Apply result")).clicked().then(|| apply_action(st, mv, mhz)).flatten() {
                        action = a;
                    }
                });
            }
            ui.add_space(6.0);
            let (best, balanced) = (st.best(), st.balanced());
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
            egui::Grid::new("gpu_efficiency_steps").num_columns(10).spacing([12.0, 4.0]).striped(true).show(ui, |ui| {
                for h in [tr("Faza", "Phase"), tr("Limit / cel", "Limit / target"), tr("Zegar", "Clock"), tr("Napięcie", "Voltage"), tr("Wynik", "Score"), tr("Moc", "Power"), tr("Wynik / W", "Score / W"), tr("Temp. maks.", "Max temp."), "", ""] {
                    ui.label(RichText::new(h).strong().color(accent()));
                }
                ui.end_row();
                let mut row = |ui: &mut egui::Ui, phase: &str, limit: String, m: Option<&Measure>, note: RichText, which: Option<usize>| {
                    ui.label(RichText::new(phase).color(muted()));
                    ui.label(limit);
                    match m {
                        Some(m) => {
                            ui.label(format!("{:.0} MHz", m.mhz));
                            ui.label(format!("{:.0} mV", m.mv));
                            ui.label(format!("{:.0} ({:+.1} %)", m.score, pct(m.score, base.score)));
                            ui.label(format!("{:.0} W ({:+.0} %)", m.watts, pct(m.watts as f64, base.watts as f64)));
                            let tag = mark(which);
                            let text = RichText::new(format!("{:.1} ({:+.0} %)", m.per_watt(), pct(m.per_watt(), base.per_watt())));
                            ui.label(if tag.is_empty() { text } else { text.color(ok()).strong() });
                            ui.label(format!("{:.0} °C", m.temp));
                            ui.label(if tag.is_empty() { note } else { RichText::new(tag).color(ok()) });
                            let clicked = match which {
                                Some(i) => {
                                    let s = &st.steps[i];
                                    let a = apply_action(st, s.mv, s.mhz);
                                    ui.add_enabled(a.is_some(), egui::Button::new(tr("Zastosuj", "Apply"))).clicked().then_some(a).flatten()
                                }
                                None => ui.button(tr("Fabryczne", "Stock")).clicked().then_some(Action::Stock),
                            };
                            if let Some(a) = clicked {
                                action = a;
                            }
                        }
                        None => {
                            for _ in 0..6 {
                                ui.label("-");
                            }
                            ui.label(note);
                            ui.label("");
                        }
                    }
                    ui.end_row();
                };
                row(ui, "", tr("fabryczne", "stock").to_owned(), Some(&base), RichText::new(tr("punkt odniesienia", "baseline")).color(muted()), None);
                for (i, s) in st.steps.iter().enumerate() {
                    let limit = format!("{:.1} mV / {} MHz", s.mv, s.mhz);
                    let phase = phase_name(s.phase);
                    match &s.outcome {
                        Outcome::Pass(m) => row(ui, phase, limit, Some(m), RichText::new(""), Some(i)),
                        Outcome::Fail(e) => row(ui, phase, limit, None, RichText::new(crate::trf!("niestabilne: {e}", "unstable: {e}")).color(warn()), Some(i)),
                        Outcome::Testing => row(ui, phase, limit, None, RichText::new(tr("test trwa...", "testing...")).color(accent()), Some(i)),
                    }
                }
            });
            ui.label(
                RichText::new(tr(
                    "„Zegar” i „Napięcie” to mediana odczytów pod obciążeniem. Zegar bywa o 60-150 MHz niższy niż cel, bo karta zbija go przy wyższej temperaturze i przy krótkich spadkach napięcia. Minutowy test nie zastąpi długiej gry: jeśli gra się wysypie, obniż zegar o 15-30 MHz.",
                    "\"Clock\" and \"Voltage\" are the median of readings under load. The clock can be 60-150 MHz below the target because the card lowers it at higher temperature and during short voltage dips. A one-minute run does not replace long play: if a game crashes, lower the clock by 15-30 MHz.",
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

    /// Krzywa jak w RTX 5070: punkty co 6,25 mV, zegar fabryczny rośnie
    /// z napięciem (6 MHz na mV) do 3250 MHz.
    fn state(load_mv: f32, load_mhz: f32) -> State {
        let points = (0..128)
            .map(|i| {
                let mv = 450.0 + i as f32 * 6.25;
                let mhz = (180 + ((mv - 450.0) * 6.0) as i64).min(3250);
                Point { index: i, mv, base_khz: mhz * 1000 }
            })
            .collect();
        State { points, baseline: Some(Measure { score: 3900.0, watts: 220.0, temp: 78.0, mhz: load_mhz, mv: load_mv }), ..Default::default() }
    }

    /// Karta: stabilna, gdy zegar celu nie przekracza `limit(mv)`;
    /// napięcie pracy nie schodzi poniżej `floor`.
    fn drive(mut s: State, limit: impl Fn(f32) -> u32, floor: f32) -> (Option<(f32, u32)>, Vec<(Phase, f32, u32, bool)>) {
        let mut log = Vec::new();
        for _ in 0..80 {
            match s.next() {
                Next::Baseline => panic!("baseline"),
                Next::Test(phase, mv, mhz) => {
                    let ok = mhz <= limit(mv);
                    log.push((phase, mv, mhz, ok));
                    let outcome = if ok { Outcome::Pass(Measure { score: 3800.0, watts: 150.0, mhz: mhz as f32 - 100.0, mv: mv.max(floor), temp: 68.0 }) } else { Outcome::Fail("x".into()) };
                    s.steps.push(Step { phase, mv, mhz, outcome });
                }
                Next::Done(r) => return (r, log),
            }
        }
        panic!("search does not end");
    }

    #[test]
    fn starts_with_baseline() {
        assert_eq!(State::default().next(), Next::Baseline);
    }

    #[test]
    fn target_clock_is_on_driver_grid() {
        let s = state(1050.0, 2820.4);
        assert_eq!(s.target_mhz(), Some(2820));
        assert_eq!(grid(2875), 2865);
        assert_eq!(s.next(), Next::Test(Phase::Voltage, 1025.0, 2820));
    }

    #[test]
    fn voltage_phase_keeps_the_clock() {
        // Stabilna wszędzie do 2900 MHz: napięcie schodzi przy 2820 MHz
        // aż sterownik nie pozwoli ustawić krzywej.
        let (_, log) = drive(state(1050.0, 2820.0), |_| 2900, 0.0);
        let volts: Vec<&(Phase, f32, u32, bool)> = log.iter().filter(|l| l.0 == Phase::Voltage).collect();
        assert!(volts.iter().all(|l| l.2 == 2820));
        // Granica sterownika: 2820 - (180 + (mv - 450) * 6) <= 1000 -> mv >= 723,3.
        let lowest = volts.last().unwrap().1;
        assert!(lowest >= 723.0 && lowest < 750.0, "{lowest}");
    }

    #[test]
    fn clock_phase_finds_the_limit_and_keeps_a_margin() {
        // Napięcie: niestabilne poniżej 860 mV; zegar: granica 2895 MHz.
        let card = |mv: f32| if mv < 859.0 { 0 } else { 2895 };
        let (result, log) = drive(state(1050.0, 2820.0), card, 0.0);
        let clocks: Vec<u32> = log.iter().filter(|l| l.0 == Phase::Clock).map(|l| l.2).collect();
        // 2850, 2880 przechodzą, 2910 nie.
        assert_eq!(clocks, [2850, 2880, 2910]);
        // 2880 - 30 MHz zapasu, dwa udane przebiegi.
        let (mv, mhz) = result.unwrap();
        assert!((mv - 875.0).abs() < 0.01 && mhz == 2850, "{mv} {mhz}");
        assert_eq!(s_passes(&log, mv, mhz), 2);
    }

    fn s_passes(log: &[(Phase, f32, u32, bool)], mv: f32, mhz: u32) -> usize {
        log.iter().filter(|l| (l.1 - mv).abs() < 0.01 && l.2 == mhz && l.3).count()
    }

    #[test]
    fn stops_when_working_voltage_stops_dropping() {
        // Napięcie pracy nie schodzi poniżej 885 mV.
        let (_, log) = drive(state(1050.0, 2820.0), |_| 2900, 885.0);
        let volts: Vec<f32> = log.iter().filter(|l| l.0 == Phase::Voltage).map(|l| l.1).collect();
        // Pierwszy krok z napięciem pracy 885 i kolejny bez spadku kończą fazę.
        assert!(*volts.last().unwrap() >= 850.0, "{volts:?}");
    }

    #[test]
    fn failed_confirmation_lowers_the_clock() {
        let mut s = state(1050.0, 2820.0);
        let pass = |mv: f32| Outcome::Pass(Measure { score: 3800.0, watts: 150.0, mhz: 2700.0, mv, temp: 68.0 });
        for mv in [1025.0, 1000.0] {
            s.steps.push(Step { phase: Phase::Voltage, mv, mhz: 2820, outcome: pass(mv) });
        }
        s.steps.push(Step { phase: Phase::Voltage, mv: 975.0, mhz: 2820, outcome: Outcome::Fail("x".into()) });
        s.steps.push(Step { phase: Phase::Clock, mv: 1000.0, mhz: 2850, outcome: pass(1000.0) });
        s.steps.push(Step { phase: Phase::Clock, mv: 1000.0, mhz: 2880, outcome: Outcome::Fail("x".into()) });
        // Wynik 2850 - 30 = 2820: jeden przebieg już jest, potrzebny drugi.
        assert_eq!(s.next(), Next::Test(Phase::Confirm, 1000.0, 2820));
        s.steps.push(Step { phase: Phase::Confirm, mv: 1000.0, mhz: 2820, outcome: Outcome::Fail("x".into()) });
        assert_eq!(s.next(), Next::Test(Phase::Confirm, 1000.0, 2805));
    }

    #[test]
    fn no_undervolt_when_first_step_fails() {
        let (result, _) = drive(state(1050.0, 2820.0), |_| 0, 0.0);
        assert_eq!(result, None);
    }

    #[test]
    fn interrupted_step_counts_as_failed() {
        let mut s = state(1050.0, 2820.0);
        s.steps.push(Step { phase: Phase::Voltage, mv: 1025.0, mhz: 2820, outcome: Outcome::Testing });
        assert!(interrupted(&mut s));
        assert_eq!(s.next(), Next::Done(None));
    }

    #[test]
    fn deltas_are_flat_from_limit() {
        let s = state(1050.0, 2820.0);
        let d = s.deltas(900.0, 2970).unwrap();
        let pos = s.at_or_below(900.0).unwrap();
        for (i, p) in s.points.iter().enumerate() {
            let khz = p.base_khz + d[i].1 as i64;
            if i + SLOPE_POINTS < pos {
                assert_eq!(d[i].1, 0);
            } else if i < pos {
                assert!(d[i].1 == 90_000 && khz < 2_970_000, "{i}");
            } else {
                assert_eq!(khz, 2_970_000, "{i}");
            }
        }
        // Zegar limitu poniżej fabrycznego: punktów poniżej nie obniżamy.
        let low = s.deltas(900.0, 2700).unwrap();
        assert!(low[pos].1 < 0 && low[..pos].iter().all(|x| x.1 == 0));
    }

    #[test]
    fn results_of_an_older_version_keep_their_curve() {
        let mut json = serde_json::to_value(state(1050.0, 2820.0)).unwrap();
        json.as_object_mut().unwrap().remove("slope");
        let old: State = serde_json::from_value(json).unwrap();
        let pos = old.at_or_below(900.0).unwrap();
        assert!(old.deltas(900.0, 2700).unwrap()[..pos].iter().all(|d| d.1 == 0));
    }

    #[test]
    fn voltage_forced_up_is_detected() {
        // Punkt 820 mV: karta zwykle pokazuje 815, czasem sama skacze na 885.
        assert!(!voltage_too_high(815.0, 820.0));
        assert!(!voltage_too_high(845.0, 820.0));
        assert!(voltage_too_high(885.0, 820.0));
        assert!(voltage_too_high(885.0, 800.0));
        assert!(!voltage_too_high(855.0, 860.0));
    }

    #[test]
    fn median_of_readings() {
        assert_eq!(median(&mut [3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&mut []), 0.0);
    }
}

/// Pełne szukanie na karcie (zmienia krzywą i przywraca ją na końcu):
/// `cargo test undervolt_search_live -- --ignored --nocapture`.
#[cfg(all(test, windows))]
mod live {
    use super::*;

    #[test]
    #[ignore]
    fn undervolt_search_live() {
        let name = super::super::load_drivers().expect("driver").gpus().first().cloned().unwrap_or_default();
        let step = std::env::var("TC_STEP").ok().and_then(|s| s.parse().ok()).unwrap_or(STEPS_MV[0]);
        let shared = Arc::new(Mutex::new(Shared { state: State { gpu: name, step_mv: step, ..Default::default() }, running: true, ..Default::default() }));
        let stop = AtomicBool::new(false);
        let r = work(&shared, &stop, 0, &|| {});
        let s = shared.lock().unwrap().state.clone();
        eprintln!("result: {r:?}");
        if let Some(b) = s.baseline {
            eprintln!("stock: {:.0} MHz {:.0} mV score {:.0} {:.1} W {:.0} C per_watt {:.2}", b.mhz, b.mv, b.score, b.watts, b.temp, b.per_watt());
        }
        for st in &s.steps {
            match &st.outcome {
                Outcome::Pass(m) => eprintln!("{:?} {:.1} mV / {} MHz: {:.0} MHz {:.0} mV score {:.0} {:.1} W {:.0} C per_watt {:.2}", st.phase, st.mv, st.mhz, m.mhz, m.mv, m.score, m.watts, m.temp, m.per_watt()),
                o => eprintln!("{:?} {:.1} mV / {} MHz: {o:?}", st.phase, st.mv, st.mhz),
            }
        }
        eprintln!("result {:?} best {:?} balanced {:?}", s.result, s.best(), s.balanced());
    }
}

/// Seria pomiarów wybranych krzywych (zmienia ustawienia karty i przywraca je):
/// `TC_SERIES="885:2400,885:2500,m0:850:2400" cargo test efficiency_series_live -- --ignored --nocapture`.
/// `mv:mhz` - krzywa płaska od mv na mhz; prefiks `m0:` - na czas testu
/// pamięć bez offsetu. Koniec serii przy pierwszym niestabilnym teście.
#[cfg(all(test, windows))]
mod series {
    use super::*;

    #[test]
    #[ignore]
    fn efficiency_series_live() {
        let mut b = super::super::load_drivers().expect("driver");
        let curve = b.curve(0).unwrap();
        let offsets = b.offsets(0).unwrap();
        let (core, mem) = (offsets.core.map(|c| c.value_khz).unwrap_or(0), offsets.mem.map(|c| c.value_khz).unwrap_or(0));
        let state = State {
            points: curve.iter().map(|p| Point { index: p.index, mv: p.volt_uv as f32 / 1000.0, base_khz: p.freq_khz as i64 - p.delta_khz as i64 }).collect(),
            previous: Previous { core_khz: core, deltas: curve.iter().map(|p| (p.index, p.delta_khz)).collect() },
            ..Default::default()
        };
        b.set_offset(0, Domain::Core, 0).unwrap();
        let stop = AtomicBool::new(false);
        for item in std::env::var("TC_SERIES").expect("TC_SERIES").split(',') {
            let (mem0, rest) = match item.strip_prefix("m0:") {
                Some(r) => (true, r),
                None => (false, item),
            };
            let (mv, mhz) = rest.split_once(':').map(|(a, c)| (a.parse::<f32>().unwrap(), c.parse::<u32>().unwrap())).unwrap();
            let _ = b.set_offset(0, Domain::Memory, if mem0 { 0 } else { mem });
            if let Err(e) = apply_curve(&mut *b, 0, &state, Some((mv, mhz))) {
                eprintln!("{item}: setup {e}");
                continue;
            }
            std::thread::sleep(Duration::from_secs(3));
            let fail = match run_test(&mut *b, 0, &stop) {
                Ok(Run::Ok(m)) => {
                    eprintln!("{item}: {:.0} MHz {:.0} mV score {:.0} {:.1} W {:.0} C per_watt {:.2}", m.mhz, m.mv, m.score, m.watts, m.temp, m.per_watt());
                    false
                }
                Ok(Run::Fail(e)) => {
                    eprintln!("{item}: FAIL {e}");
                    true
                }
                Ok(Run::Cancelled) => {
                    eprintln!("{item}: cancelled");
                    true
                }
                Err(e) => {
                    eprintln!("{item}: ERR {e}");
                    true
                }
            };
            if fail {
                std::thread::sleep(RECOVERY);
                b = super::super::load_drivers().expect("driver");
                break;
            }
        }
        b.set_curve(0, &state.previous.deltas).unwrap();
        b.set_offset(0, Domain::Core, core).unwrap();
        b.set_offset(0, Domain::Memory, mem).unwrap();
        eprintln!("restored core {core} mem {mem}");
    }
}

/// Tylko odczyt: zegar, napięcie, temperatura, powód ograniczenia i zegar
/// płaskiej części krzywej (przesuwa się z temperaturą) w trakcie Tune Mark:
/// `cargo test uv_watch_live -- --ignored --nocapture`. TC_SMALL=1 - małe okno.
#[cfg(all(test, windows))]
mod watch {
    use super::*;

    #[test]
    #[ignore]
    fn uv_watch_live() {
        let mut b = super::super::load_drivers().expect("driver");
        let args: Vec<String> = if std::env::var("TC_SMALL").is_ok() { vec!["-ResX=640".into(), "-ResY=360".into(), "-windowed".into()] } else { Vec::new() };
        let curve = |b: &mut dyn Backend| {
            let c = b.curve(0).unwrap();
            let at = |mv: u32| c.iter().rfind(|p| p.volt_uv <= mv * 1000).map(|p| (p.volt_uv / 1000, p.freq_khz / 1000, p.delta_khz / 1000));
            let top = c.iter().map(|p| p.freq_khz).max().unwrap_or(0);
            let first = c.iter().find(|p| p.freq_khz == top).map(|p| p.volt_uv / 1000);
            format!("840 {:?} 850 {:?} 900 {:?} 1000 {:?} maks {} MHz od {first:?} mV", at(845), at(850), at(900), at(1000), top / 1000)
        };
        eprintln!("krzywa przed: {}", curve(&mut *b));
        let start = Instant::now();
        let mut last = start - Duration::from_secs(1);
        let mut n = 0u32;
        let ran = tunemark::run_blocking_with(&AtomicBool::new(false), RUN_TIMEOUT, &args, || {
            if last.elapsed() < Duration::from_millis(900) {
                return;
            }
            last = Instant::now();
            let m = b.monitor(0);
            let c = if n % 10 == 0 { curve(&mut *b) } else { String::new() };
            n += 1;
            eprintln!(
                "{:>4.0}s {:?} MHz {:?} mV {:?} C {:?} % {:?} W mem {:?} P{:?} {:?} {c}",
                start.elapsed().as_secs_f32(), m.core_mhz, m.voltage_mv, m.temp_c, m.usage_pct, m.power_w.map(|w| w.round()), m.mem_mhz, m.details.pstate, m.details.limit
            );
        });
        eprintln!("krzywa po: {}\n{ran:?}", curve(&mut *b));
    }
}

/// Punkty tuż poniżej płaskiej części krzywej (bez nich karta stoi na skoku
/// zegara i nie osiąga celu). TC_VARIANTS: warianty po `;`, każdy to pary
/// `indeks:offset MHz` po `,` (pusty - krzywa bez zmian). Krzywa i pamięć
/// wracają na końcu, także po błędzie:
/// `TC_VARIANTS=";63:944,62:944" cargo test uv_step_live -- --ignored --nocapture`.
#[cfg(all(test, windows))]
mod step {
    use super::*;

    struct Back(Vec<(usize, i32)>, i32);
    impl Drop for Back {
        fn drop(&mut self) {
            let Some(mut b) = super::super::load_drivers() else { return eprintln!("NIE PRZYWRÓCONO: brak sterownika") };
            let m = b.set_offset(0, Domain::Memory, self.1);
            let c = b.set_curve(0, &self.0);
            let _ = b.set_clock_limit(0, None);
            std::thread::sleep(Duration::from_millis(500));
            let same = b.curve(0).is_ok_and(|c| c.iter().map(|p| (p.index, p.delta_khz)).eq(self.0.iter().copied()));
            let mem = b.offsets(0).ok().and_then(|o| o.mem).map(|m| m.value_khz);
            eprintln!("przywrócenie: krzywa {c:?} zgodna {same}, pamięć {m:?} {mem:?}");
        }
    }

    /// Zapis tak jak z przycisku „Wyrównaj w prawo”: TC_FLAT=mV:MHz, przebiegi
    /// w TC_STARTS po przecinku: `now` od bieżącej krzywej, `stock` od fabrycznej,
    /// `old` od fabrycznej bez łagodnego zejścia (dawny kształt).
    #[test]
    #[ignore]
    fn uv_editor_live() {
        use crate::gpu::curve_editor::CurveEditor;
        let flat = std::env::var("TC_FLAT").expect("TC_FLAT");
        let (mv, mhz) = flat.split_once(':').map(|(a, b)| (a.parse::<u32>().unwrap(), b.parse::<i64>().unwrap())).unwrap();
        let mut b = super::super::load_drivers().expect("driver");
        let start = b.curve(0).unwrap();
        let mem = b.offsets(0).unwrap().mem.unwrap().value_khz;
        let _back = Back(start.iter().map(|p| (p.index, p.delta_khz)).collect(), mem);
        for from in std::env::var("TC_STARTS").unwrap_or_else(|_| "now,stock".into()).split(',') {
            if from != "now" {
                b.set_curve(0, &start.iter().map(|p| (p.index, 0)).collect::<Vec<_>>()).unwrap();
                std::thread::sleep(Duration::from_millis(500));
            }
            let mut e = CurveEditor::default();
            e.load(&b.curve(0).unwrap());
            let i = e.points.iter().position(|p| p.volt_uv / 1000 == mv).expect("punkt");
            e.points[i].delta_khz = (mhz * 1000 - e.points[i].base_khz) as i32;
            e.flatten_above(i);
            if from == "old" {
                e.points[..i].iter_mut().for_each(|p| p.delta_khz = 0);
            }
            b.set_clock_limit(0, Some(mhz as u32 + GRID_MHZ)).unwrap();
            for round in 0..4 {
                b.set_curve(0, &e.deltas()).unwrap();
                std::thread::sleep(Duration::from_millis(500));
                e.load(&b.curve(0).unwrap());
                if e.enforce_flat(round) == 0 {
                    break;
                }
            }
            let c = b.curve(0).unwrap();
            let near: Vec<_> = c[i - 7..i + 3].iter().map(|p| (p.volt_uv / 1000, p.freq_khz / 1000, p.delta_khz / 1000)).collect();
            eprintln!("== {from}: {near:?}, maks {}", c.iter().map(|p| p.freq_khz).max().unwrap() / 1000);
            assert!(c.iter().all(|p| p.freq_khz as i64 <= mhz * 1000 + 1000), "krzywa wyższa niż cel");
            b.set_clock_limit(0, None).unwrap();
            match run_test(&mut *b, 0, &AtomicBool::new(false)) {
                Ok(Run::Ok(m)) => eprintln!("  {:.0} MHz {:.0} mV, wynik {:.0}, {:.1} W, {:.0} C", m.mhz, m.mv, m.score, m.watts, m.temp),
                Ok(Run::Fail(e)) | Err(e) => panic!("{e}"),
                Ok(Run::Cancelled) => panic!("przerwane"),
            }
            // Ciepła karta: krzywa mogła się przesunąć od zapisu.
            let c = b.curve(0).unwrap();
            let above: Vec<_> = c.iter().skip(i).filter(|p| p.freq_khz != c[i].freq_khz).map(|p| (p.volt_uv / 1000, p.freq_khz as f32 / 1000.0)).collect();
            eprintln!("  po teście: limit {:.1} MHz, inne punkty wyżej {above:?}", c[i].freq_khz as f32 / 1000.0);
        }
    }

    #[test]
    #[ignore]
    fn uv_step_live() {
        let mut b = super::super::load_drivers().expect("driver");
        let deltas: Vec<(usize, i32)> = b.curve(0).unwrap().iter().map(|p| (p.index, p.delta_khz)).collect();
        let mem = b.offsets(0).unwrap().mem.unwrap().value_khz;
        let top = b.curve(0).unwrap().iter().map(|p| p.freq_khz).max().unwrap() / 1000;
        eprintln!("zakres offsetu {:?}", b.offsets(0).unwrap().core.map(|c| (c.min_khz, c.max_khz)));
        let _back = Back(deltas.clone(), mem);
        let stop = AtomicBool::new(false);
        for v in std::env::var("TC_VARIANTS").expect("TC_VARIANTS").split(';') {
            let mut d = deltas.clone();
            for pair in v.split(',').filter(|s| !s.is_empty()) {
                let (i, mhz) = pair.split_once(':').unwrap();
                let i: usize = i.parse().unwrap();
                d.iter_mut().find(|p| p.0 == i).unwrap().1 = mhz.parse::<i32>().unwrap() * 1000;
            }
            // Sufit zegara na czas zapisu, jak w programie.
            b.set_clock_limit(0, Some(top + GRID_MHZ)).unwrap();
            let set = b.set_curve(0, &d);
            std::thread::sleep(Duration::from_millis(500));
            let read = b.curve(0).unwrap();
            let max = read.iter().map(|p| p.freq_khz).max().unwrap() / 1000;
            eprintln!("== [{v}] zapis {set:?}, maks {max} MHz");
            eprintln!("  {:?}", read.iter().filter(|p| (820_000..=860_000).contains(&p.volt_uv)).map(|p| (p.index, p.volt_uv / 1000, p.freq_khz / 1000, p.delta_khz / 1000)).collect::<Vec<_>>());
            set.unwrap();
            assert!(max <= top + 1, "krzywa wyższa niż cel");
            b.set_clock_limit(0, None).unwrap();
            std::thread::sleep(Duration::from_secs(3));
            match run_test(&mut *b, 0, &stop) {
                Ok(Run::Ok(m)) => {
                    eprintln!("  {:.0} MHz {:.0} mV, wynik {:.0}, {:.1} W, {:.0} C", m.mhz, m.mv, m.score, m.watts, m.temp);
                    // TC_LOAD=1: jak w fazie potwierdzenia szukania undervoltu.
                    if std::env::var("TC_LOAD").is_ok() {
                        if let Some(e) = jumps(&stop) {
                            panic!("niestabilne przy skokach: {e}");
                        }
                        if let Some(e) = varying_load(&stop) {
                            panic!("niestabilne przy obciążeniu zmiennym: {e}");
                        }
                        eprintln!("  skoki i obciążenie zmienne: bez błędów");
                    }
                }
                Ok(Run::Fail(e)) => panic!("niestabilne: {e}"),
                Ok(Run::Cancelled) => panic!("przerwane"),
                Err(e) => panic!("{e}"),
            }
        }
    }
}
