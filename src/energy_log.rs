//! Trwały licznik energii zakładki POWER: suma procesora i karty graficznej
//! w podziale na dni (do kafelków "dziś", "ten tydzień", "łącznie") oraz
//! godziny bieżącego dnia (do wykresu). Zapis w `energy-log.json` obok
//! programu co minutę i przy zamknięciu.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const FILE: &str = "energy-log.json";
/// Ile dni historii trzymać w pliku.
const KEEP_DAYS: i64 = 400;
const SAVE_EVERY: Duration = Duration::from_secs(60);

/// Czy licznik działa (opcja "Włącz licznik zużycia energii").
static ON: AtomicBool = AtomicBool::new(true);
/// Księgi: komputer (procesor + karta) i gniazdko z pomiarem (Tuya).
static LOG: Mutex<Option<(Ledger, Instant)>> = Mutex::new(None);
static PLUG: Mutex<Option<(Ledger, Instant)>> = Mutex::new(None);
const PLUG_FILE: &str = "energy-log-plug.json";

#[derive(Serialize, Deserialize, Default, Clone)]
struct Ledger {
    /// Energia na dzień w Wh, klucz "RRRR-MM-DD".
    days: BTreeMap<String, f64>,
    /// Energia w godzinach dnia `hours_day` (24 wartości).
    hours: Vec<f64>,
    hours_day: String,
    /// Energia od ostatniego wyzerowania.
    total_wh: f64,
    /// Dzień wyzerowania albo pierwszego pomiaru.
    since: String,
    /// Gniazdko: jego id i ostatni stan licznika (kWh) - przyrosty licznika
    /// to energia, także między uruchomieniami programu.
    #[serde(default)]
    meter: Option<(String, f64)>,
}

/// Data lokalna: (rok, miesiąc, dzień, godzina, dzień tygodnia 0 = niedziela).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Local {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub weekday: u32,
}

#[cfg(windows)]
fn local_now() -> Local {
    // SAFETY: wypełnia strukturę czasu lokalnego.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    Local { year: t.wYear as i32, month: t.wMonth as u32, day: t.wDay as u32, hour: t.wHour as u32, weekday: t.wDayOfWeek as u32 }
}

#[cfg(not(windows))]
fn local_now() -> Local {
    Local { year: 2026, month: 1, day: 1, hour: 0, weekday: 4 }
}

/// Numer dnia od 1970-01-01 (kalendarz gregoriański).
fn day_number(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Data z numeru dnia, "RRRR-MM-DD".
fn date_text(n: i64) -> String {
    let z = n + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

fn parse_day(text: &str) -> Option<i64> {
    let mut it = text.split('-');
    let y = it.next()?.parse().ok()?;
    let m = it.next()?.parse().ok()?;
    let d = it.next()?.parse().ok()?;
    Some(day_number(y, m, d))
}

impl Ledger {
    fn add(&mut self, wh: f64, now: Local) {
        let today = date_text(day_number(now.year, now.month, now.day));
        if self.since.is_empty() {
            self.since = today.clone();
        }
        if self.hours_day != today || self.hours.len() != 24 {
            self.hours = vec![0.0; 24];
            self.hours_day = today.clone();
        }
        *self.days.entry(today).or_default() += wh;
        self.hours[now.hour.min(23) as usize] += wh;
        self.total_wh += wh;
        let oldest = day_number(now.year, now.month, now.day) - KEEP_DAYS;
        self.days.retain(|k, _| parse_day(k).is_some_and(|n| n >= oldest));
    }

    fn summary(&self, now: Local) -> Summary {
        let today_n = day_number(now.year, now.month, now.day);
        let today = date_text(today_n);
        let day = |n: i64| self.days.get(&date_text(n)).copied().unwrap_or(0.0);
        // Tydzień od poniedziałku.
        let monday = today_n - ((now.weekday + 6) % 7) as i64;
        let week_days: Vec<f64> = (0..=today_n - monday).map(|i| day(monday + i)).collect();
        let hours = if self.hours_day == today && self.hours.len() == 24 {
            self.hours[..=now.hour.min(23) as usize].to_vec()
        } else {
            vec![0.0; now.hour.min(23) as usize + 1]
        };
        Summary {
            today_wh: day(today_n),
            week_wh: week_days.iter().sum(),
            total_wh: self.total_wh,
            today_hours: hours,
            week_days,
            recent_days: (0..30).rev().map(|i| day(today_n - i)).collect(),
            since: self.since.clone(),
        }
    }
}

/// Dane do kafelków podsumowania.
#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub today_wh: f64,
    pub week_wh: f64,
    pub total_wh: f64,
    /// Godziny dzisiejszego dnia do bieżącej włącznie.
    pub today_hours: Vec<f64>,
    /// Dni tygodnia od poniedziałku do dziś.
    pub week_days: Vec<f64>,
    /// Ostatnie 30 dni, od najstarszego.
    pub recent_days: Vec<f64>,
    /// Od kiedy liczy się "łącznie".
    pub since: String,
}

fn path(file: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.join(file))
}

fn load(file: &str) -> Ledger {
    path(file)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save(file: &str, ledger: &Ledger) {
    if let (Some(p), Ok(text)) = (path(file), serde_json::to_string_pretty(ledger)) {
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

fn with<R>(plug: bool, f: impl FnOnce(&mut Ledger, &mut Instant) -> R) -> R {
    let (cell, file) = if plug { (&PLUG, PLUG_FILE) } else { (&LOG, FILE) };
    let mut guard = cell.lock().unwrap_or_else(|e| e.into_inner());
    let (ledger, saved) = guard.get_or_insert_with(|| (load(file), Instant::now()));
    f(ledger, saved)
}

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

fn add_to(plug: bool, wh: f64) {
    if !ON.load(Ordering::Relaxed) || !(wh > 0.0) {
        return;
    }
    let now = local_now();
    with(plug, |ledger, saved| {
        ledger.add(wh, now);
        if saved.elapsed() >= SAVE_EVERY {
            *saved = Instant::now();
            save(if plug { PLUG_FILE } else { FILE }, ledger);
        }
    });
}

/// Dolicza energię (Wh) procesora i karty zużytą od poprzedniego odczytu.
pub fn add(wh: f64) {
    add_to(false, wh);
}

/// Stan licznika gniazdka (kWh): przyrost od poprzedniego stanu trafia do
/// księgi gniazdka. Pierwszy odczyt (albo inne gniazdko, cofnięty licznik,
/// nieprawdopodobny skok) tylko ustawia punkt odniesienia.
pub fn plug_meter(plug_id: &str, kwh: f64) {
    let (delta, rebase) = with(true, |ledger, _| {
        let r = match &ledger.meter {
            Some((id, last)) if id == plug_id => match kwh - last {
                // Przyrost (nieprawdopodobny skok - nowy punkt odniesienia).
                d if d >= 0.0 && d < 50.0 => (d, false),
                // Mały spadek: stary, zapamiętany stan licznika z bramki
                // (zapytanie) po nowszym zgłoszeniu - pomijamy, bez zmiany
                // punktu odniesienia, inaczej ten sam przyrost liczyłby się
                // wiele razy.
                d if d < 0.0 && d > -1.0 => return (0.0, false),
                // Duży spadek (wyzerowany licznik) albo duży skok.
                _ => (0.0, true),
            },
            _ => (0.0, true),
        };
        ledger.meter = Some((plug_id.to_owned(), kwh));
        r
    });
    if delta > 0.0 {
        add_to(true, delta * 1000.0);
    } else if rebase {
        // Nowy punkt odniesienia - zapis, żeby przetrwał restart programu.
        with(true, |ledger, _| save(PLUG_FILE, ledger));
    }
}

pub fn summary() -> Summary {
    let now = local_now();
    with(false, |ledger, _| ledger.summary(now))
}

/// Podsumowanie z gniazdka (całe stanowisko).
pub fn summary_plug() -> Summary {
    let now = local_now();
    with(true, |ledger, _| ledger.summary(now))
}

/// Zeruje oba liczniki (dni, godziny i sumy); punkt odniesienia licznika
/// gniazdka zostaje.
pub fn reset() {
    let now = local_now();
    for plug in [false, true] {
        with(plug, |ledger, saved| {
            let meter = ledger.meter.take();
            *ledger = Ledger { since: date_text(day_number(now.year, now.month, now.day)), meter, ..Default::default() };
            *saved = Instant::now();
            save(if plug { PLUG_FILE } else { FILE }, ledger);
        });
    }
}

/// Zapis przy zamknięciu programu.
pub fn flush() {
    for (cell, file) in [(&LOG, FILE), (&PLUG, PLUG_FILE)] {
        if let Ok(guard) = cell.lock() {
            if let Some((ledger, _)) = guard.as_ref() {
                save(file, ledger);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        for (y, m, d) in [(1970, 1, 1), (2024, 2, 29), (2026, 12, 18), (2027, 1, 1)] {
            let n = day_number(y, m, d);
            assert_eq!(date_text(n), format!("{y:04}-{m:02}-{d:02}"));
            assert_eq!(parse_day(&date_text(n)), Some(n));
        }
        assert_eq!(day_number(2026, 12, 19) - day_number(2026, 12, 18), 1);
        assert_eq!(day_number(1970, 1, 1), 0);
    }

    #[test]
    fn today_week_total() {
        let mut l = Ledger::default();
        // Poniedziałek 14.12.2026, potem piątek 18.12.2026.
        let mon = Local { year: 2026, month: 12, day: 14, hour: 9, weekday: 1 };
        let fri = Local { year: 2026, month: 12, day: 18, hour: 20, weekday: 5 };
        let prev_sun = Local { year: 2026, month: 12, day: 13, hour: 22, weekday: 0 };
        l.add(500.0, prev_sun);
        l.add(1000.0, mon);
        l.add(300.0, fri);
        l.add(50.0, Local { hour: 21, ..fri });
        let s = l.summary(Local { hour: 21, ..fri });
        assert_eq!(s.today_wh, 350.0);
        assert_eq!(s.week_wh, 1350.0);
        assert_eq!(s.total_wh, 1850.0);
        assert_eq!(s.week_days.len(), 5);
        assert_eq!(s.today_hours.len(), 22);
        assert_eq!(s.today_hours[20], 300.0);
        assert_eq!(s.recent_days.len(), 30);
        assert_eq!(*s.recent_days.last().unwrap(), 350.0);
        assert_eq!(s.since, "2026-12-13");
    }
}

#[cfg(test)]
mod plug_tests {
    use super::*;

    #[test]
    fn plug_meter_deltas() {
        // Księga gniazdka w pamięci (w testach bez pliku).
        plug_meter("p1", 1848.580);
        let before = summary_plug().total_wh;
        plug_meter("p1", 1848.590);
        let after = summary_plug().total_wh;
        assert!((after - before - 10.0).abs() < 1e-6, "{before} {after}");
        // Przeplatane stare (z bramki) i nowe (zgłoszenie) stany licznika
        // liczą przyrost tylko raz.
        for _ in 0..5 {
            plug_meter("p1", 1848.580);
            plug_meter("p1", 1848.590);
        }
        assert!((summary_plug().total_wh - after).abs() < 1e-6, "{}", summary_plug().total_wh);
        plug_meter("p1", 1848.600);
        assert!((summary_plug().total_wh - after - 10.0).abs() < 1e-6);
        let after = summary_plug().total_wh;
        // Cofnięty licznik i inne gniazdko nie są energią.
        plug_meter("p1", 1000.0);
        plug_meter("p2", 1200.0);
        assert!((summary_plug().total_wh - after).abs() < 1e-6);
    }
}
