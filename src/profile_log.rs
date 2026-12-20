//! Awarie a profile: który profil karty i procesora był aktywny, gdy karta
//! zresetowała sterownik, Windows zapisał błąd sprzętowy (WHEA) albo komputer
//! nagle się wyłączył.
//!
//! Program zapisuje w `profile-log.json` (obok programu) każde zastosowanie
//! profilu karty i procesora, szukanie undervoltu oraz start komputera bez
//! profilu (ustawienia fabryczne). Awarie czyta z dzienników Windows (tylko
//! odczyt) i przypisuje każdą do profilu aktywnego w tej chwili. Profil, na
//! którym awarie się powtarzają, dostaje podpowiedź.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::theme;

const FILE: &str = "profile-log.json";
/// Jak długo trzymamy wpisy i z ilu dni czytamy awarie.
const KEEP_DAYS: u64 = 90;
const DAYS: u64 = 30;
const MAX_ENTRIES: usize = 2000;
/// Nagłe wyłączenie zapisuje się dopiero przy następnym starcie Windows - wpis
/// startu bez profilu z tego samego uruchomienia go nie opisuje.
const BOOT_WINDOW_SECS: u64 = 900;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Gpu,
    Cpu,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Entry {
    /// Sekundy od 1970 (UTC).
    pub unix: u64,
    pub kind: Kind,
    pub name: String,
    /// Start Windows bez profilu (ustawienia fabryczne / z BIOS-u).
    #[serde(default)]
    pub boot: bool,
}

static LOCK: Mutex<()> = Mutex::new(());

fn path() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.join(FILE))
}

pub fn load() -> Vec<Entry> {
    path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Dopisuje wpis (bez powtórzeń tego samego profilu tuż po sobie) i usuwa stare.
fn push(list: &mut Vec<Entry>, e: Entry) -> bool {
    if list.iter().rev().find(|x| x.kind == e.kind).is_some_and(|x| x.name == e.name && !x.boot && !e.boot) {
        return false;
    }
    list.push(e);
    let now = list.iter().map(|x| x.unix).max().unwrap_or(0);
    list.retain(|x| x.unix + KEEP_DAYS * 86_400 >= now);
    if list.len() > MAX_ENTRIES {
        list.drain(..list.len() - MAX_ENTRIES);
    }
    true
}

fn update(f: impl FnOnce(&mut Vec<Entry>) -> bool) {
    let Some(path) = path() else { return };
    let _guard = LOCK.lock();
    let mut list = load();
    if f(&mut list) {
        if let Ok(json) = serde_json::to_string_pretty(&list) {
            let _ = std::fs::write(path, json);
        }
    }
}

/// Zastosowany profil (albo ręczne ustawienia) karty lub procesora.
pub fn record(kind: Kind, name: &str) {
    let e = Entry { unix: crate::whea::now(), kind, name: name.to_owned(), boot: false };
    update(|list| push(list, e));
}

/// Ostatnio zapisany profil danego rodzaju.
pub fn last(kind: Kind) -> Option<String> {
    load().into_iter().rev().find(|e| e.kind == kind).map(|e| e.name)
}

/// Nazwa ustawień fabrycznych w dzienniku.
pub fn stock_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Gpu => tr("fabryczne", "stock"),
        Kind::Cpu => tr("ustawienia z BIOS-u", "BIOS settings"),
    }
}

/// Przy starcie programu, gdy nie zastosował on profilu: jeśli od ostatniego
/// wpisu Windows uruchomił się ponownie, sprzęt pracuje na ustawieniach
/// fabrycznych (karta) albo z BIOS-u (procesor).
pub fn started_without_profile(kind: Kind) {
    let boot = crate::crash::boot_unix();
    if boot == 0 {
        return;
    }
    update(|list| {
        let last = list.iter().rev().find(|e| e.kind == kind);
        if last.is_some_and(|e| e.unix >= boot) {
            return false;
        }
        push(list, Entry { unix: boot, kind, name: stock_name(kind).to_owned(), boot: true })
    });
}

// ------------------------------- awarie --------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CrashKind {
    /// Reset sterownika karty (TDR, zawieszenie karty).
    GpuReset,
    /// Błąd sprzętowy zapisany przez Windows.
    Whea { part: crate::whea::Part, fatal: bool },
    /// Komputer wyłączył się albo zrestartował bez zamknięcia systemu.
    Restart,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Crash {
    pub unix: u64,
    pub kind: CrashKind,
}

/// Profil aktywny w chwili awarii (`None`: sprzed dziennika).
pub fn active(log: &[Entry], kind: Kind, crash: &Crash) -> Option<String> {
    log.iter()
        .filter(|e| e.kind == kind && e.unix <= crash.unix)
        // Wpis startu bez profilu z uruchomienia, przy którym Windows zapisał
        // nagłe wyłączenie, nie opisuje chwili awarii (była przed startem).
        .filter(|e| !(crash.kind == CrashKind::Restart && e.boot && crash.unix - e.unix < BOOT_WINDOW_SECS))
        .max_by_key(|e| e.unix)
        .map(|e| e.name.clone())
}

/// Podsumowanie awarii na jednym profilu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub gpu_resets: usize,
    pub whea_cpu: usize,
    pub whea_other: usize,
    pub restarts: usize,
    pub last: u64,
}

impl Tally {
    fn add(&mut self, c: &Crash) {
        match c.kind {
            CrashKind::GpuReset => self.gpu_resets += 1,
            CrashKind::Whea { part: crate::whea::Part::Cpu | crate::whea::Part::Memory, .. } => self.whea_cpu += 1,
            CrashKind::Whea { .. } => self.whea_other += 1,
            CrashKind::Restart => self.restarts += 1,
        }
        self.last = self.last.max(c.unix);
    }
}

/// Awarie zliczone dla każdego profilu danego rodzaju (`None` w nazwie: sprzed
/// dziennika), od najczęstszych.
pub fn tally(log: &[Entry], kind: Kind, crashes: &[Crash]) -> Vec<(Option<String>, Tally)> {
    let mut out: Vec<(Option<String>, Tally)> = Vec::new();
    for c in crashes {
        let name = active(log, kind, c);
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some((_, t)) => t.add(c),
            None => {
                let mut t = Tally::default();
                t.add(c);
                out.push((name, t));
            }
        }
    }
    out.sort_by_key(|(_, t)| std::cmp::Reverse(t.gpu_resets + t.whea_cpu + t.whea_other + t.restarts));
    out
}

/// Podpowiedź dla profilu, na którym awarie się powtarzają.
pub fn advice(kind: Kind, name: &str, t: &Tally) -> Option<String> {
    if name == stock_name(kind) {
        return None;
    }
    match kind {
        Kind::Gpu if t.gpu_resets >= 2 => Some(crate::trf!(
            "Karta resetowała się {} razy na profilu „{name}”. Podnieś napięcie krzywej o krok (25 mV) albo obniż zegar, ewentualnie wróć do profilu bez awarii.",
            "The card reset {} times on profile “{name}”. Raise the curve voltage one step (25 mV) or lower the clock, or go back to a profile without crashes.",
            t.gpu_resets
        )),
        Kind::Cpu if t.whea_cpu >= 1 || t.restarts >= 2 => Some(crate::trf!(
            "Na profilu procesora „{name}”: błędy WHEA procesora/pamięci {}, nagłe restarty {}. Zmniejsz undervolt o 5-10 mV i sprawdź stabilność testem rdzeni.",
            "On CPU profile “{name}”: CPU/memory WHEA errors {}, sudden restarts {}. Reduce the undervolt by 5-10 mV and check stability with the per-core test.",
            t.whea_cpu,
            t.restarts
        )),
        _ => None,
    }
}

/// Nagłe wyłączenia (Kernel-Power 41) od `since`.
fn restarts(since: u64) -> Vec<u64> {
    let from = crate::fps_watch::utc_text(since);
    let query = format!("*[System[Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=41 and TimeCreated[@SystemTime>='{from}']]]");
    let mut out = Vec::new();
    let _ = crate::whea::query_xml("System", &query, 500, &mut |xml| {
        if let Some(r) = crate::fps_watch::parse_log(xml) {
            out.push(r.time / 10_000_000);
        }
        true
    });
    out
}

/// Awarie z ostatnich `DAYS` dni ze wszystkich źródeł, od najnowszych.
pub fn crashes() -> Vec<Crash> {
    let since = crate::whea::now().saturating_sub(DAYS * 86_400);
    let mut out: Vec<Crash> = crate::chain_check::group_resets(crate::chain_check::gpu_reset_times(since))
        .into_iter()
        .map(|unix| Crash { unix, kind: CrashKind::GpuReset })
        .collect();
    out.extend(
        crate::whea::read(300)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.unix >= since)
            .map(|e| Crash { unix: e.unix, kind: CrashKind::Whea { part: e.part, fatal: e.fatal } }),
    );
    out.extend(restarts(since).into_iter().map(|unix| Crash { unix, kind: CrashKind::Restart }));
    out.sort_by_key(|c| std::cmp::Reverse(c.unix));
    out
}

// ------------------------------ interfejs ------------------------------------

#[derive(Clone, Default)]
enum State {
    #[default]
    Idle,
    Loading,
    /// Wpisy dziennika, awarie i podpowiedź o problemach sterownika (przy resetach karty).
    Ready(Vec<Entry>, Vec<Crash>, Option<String>),
}

/// Sekcja w TUNE > System.
#[derive(Default)]
pub struct Panel {
    state: Arc<Mutex<State>>,
}

fn crash_text(k: CrashKind) -> String {
    match k {
        CrashKind::GpuReset => tr("reset karty", "card reset").to_owned(),
        CrashKind::Whea { part, fatal } => crate::trf!(
            "WHEA: {}{}",
            "WHEA: {}{}",
            crate::whea::part_name(part),
            if fatal { tr(" (krytyczny)", " (fatal)") } else { "" }
        ),
        CrashKind::Restart => tr("nagłe wyłączenie", "sudden shutdown").to_owned(),
    }
}

impl Panel {
    fn load(&self, repaint: impl Fn() + Send + 'static) {
        if let Ok(mut s) = self.state.lock() {
            if matches!(*s, State::Loading) {
                return;
            }
            *s = State::Loading;
        }
        let state = self.state.clone();
        crate::spawn("profile-crashes", move || {
            let found = crashes();
            let note = found.iter().any(|c| c.kind == CrashKind::GpuReset).then(crate::driver_issues::installed_report).flatten().and_then(|r| crate::driver_issues::crash_note(&r));
            let ready = State::Ready(load(), found, note);
            if let Ok(mut s) = state.lock() {
                *s = ready;
            }
            repaint();
        });
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let state = self.state.lock().map(|s| s.clone()).unwrap_or_default();
        if matches!(state, State::Idle) {
            let ctx = ui.ctx().clone();
            self.load(move || ctx.request_repaint());
        }
        let hover = tr(
            "Resety karty (sterownik zawiesił się i wznowił), błędy sprzętowe WHEA i nagłe wyłączenia komputera z ostatnich 30 dni, każde przypisane do profilu karty i procesora aktywnego w tej chwili. Program zapisuje zastosowane profile od wersji 0.75.41 - starsze awarie są oznaczone „sprzed dziennika”.",
            "Card resets (the driver hung and recovered), WHEA hardware errors and sudden shutdowns from the last 30 days, each matched to the card and CPU profile active at that moment. The program logs applied profiles since version 0.75.41 - older crashes are marked “before the log”.",
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Awarie a profile:", "Crashes and profiles:")).strong()).on_hover_text(hover);
            match &state {
                State::Idle | State::Loading => {
                    ui.spinner();
                }
                State::Ready(_, crashes, _) if crashes.is_empty() => {
                    ui.label(RichText::new(tr("brak awarii w ostatnich 30 dniach", "no crashes in the last 30 days")).color(theme::ok())).on_hover_text(hover);
                }
                State::Ready(_, crashes, _) => {
                    ui.label(RichText::new(crate::trf!("ostatnie 30 dni: {} zdarzeń", "last 30 days: {} events", crashes.len())).color(theme::warn())).on_hover_text(hover);
                }
            }
            if matches!(state, State::Ready(..)) && ui.small_button(tr("Odśwież", "Refresh")).clicked() {
                let ctx = ui.ctx().clone();
                self.load(move || ctx.request_repaint());
            }
        });
        let State::Ready(log, crashes, driver_note) = &state else { return };
        if crashes.is_empty() {
            return;
        }
        if let Some(n) = driver_note {
            ui.label(RichText::new(format!("⚠ {n}")).size(12.0).color(theme::warn()));
        }
        let before = tr("sprzed dziennika", "before the log");
        for (kind, title) in [(Kind::Gpu, tr("Profil karty", "Card profile")), (Kind::Cpu, tr("Profil procesora", "CPU profile"))] {
            let rows = tally(log, kind, crashes);
            for (name, t) in &rows {
                if let Some(a) = name.as_deref().and_then(|n| advice(kind, n, t)) {
                    ui.label(RichText::new(format!("⚠ {a}")).size(12.0).color(theme::warn()));
                }
            }
            egui::CollapsingHeader::new(title).id_salt(("profile_crashes", kind as u8)).default_open(true).show(ui, |ui| {
                egui::Grid::new(("profile_crash_grid", kind as u8)).striped(true).num_columns(5).spacing([18.0, 4.0]).show(ui, |ui| {
                    for h in [tr("Profil", "Profile"), tr("Resety karty", "Card resets"), "WHEA", tr("Nagłe wyłączenia", "Sudden shutdowns"), tr("Ostatnio", "Last")] {
                        ui.label(RichText::new(h).color(theme::muted()));
                    }
                    ui.end_row();
                    for (name, t) in &rows {
                        ui.label(name.as_deref().unwrap_or(before));
                        ui.label(t.gpu_resets.to_string());
                        ui.label(crate::trf!("{} CPU/RAM, {} inne", "{} CPU/RAM, {} other", t.whea_cpu, t.whea_other));
                        ui.label(t.restarts.to_string());
                        ui.label(crate::whea::local(t.last));
                        ui.end_row();
                    }
                });
            });
        }
        egui::CollapsingHeader::new(crate::trf!("Ostatnie zdarzenia ({})", "Latest events ({})", crashes.len().min(20))).id_salt("profile_crash_events").show(ui, |ui| {
            egui::Grid::new("profile_crash_events_grid").striped(true).num_columns(4).spacing([18.0, 4.0]).show(ui, |ui| {
                for c in crashes.iter().take(20) {
                    ui.label(crate::whea::local(c.unix));
                    ui.label(crash_text(c.kind));
                    ui.label(RichText::new(crate::trf!("karta: {}", "card: {}", active(log, Kind::Gpu, c).as_deref().unwrap_or(before))).color(theme::muted()));
                    ui.label(RichText::new(crate::trf!("CPU: {}", "CPU: {}", active(log, Kind::Cpu, c).as_deref().unwrap_or(before))).color(theme::muted()));
                    ui.end_row();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::whea::Part;

    fn e(unix: u64, kind: Kind, name: &str, boot: bool) -> Entry {
        Entry { unix, kind, name: name.into(), boot }
    }

    #[test]
    fn same_profile_twice_is_logged_once() {
        let mut l = Vec::new();
        assert!(push(&mut l, e(100, Kind::Gpu, "Profil 4", false)));
        assert!(!push(&mut l, e(200, Kind::Gpu, "Profil 4", false)));
        assert!(push(&mut l, e(300, Kind::Cpu, "70_70_230", false)));
        assert!(push(&mut l, e(400, Kind::Gpu, "Profil 1", false)));
        // Po restarcie ten sam profil zapisuje się znowu.
        assert!(push(&mut l, e(500, Kind::Gpu, "fabryczne", true)));
        assert!(push(&mut l, e(560, Kind::Gpu, "Profil 1", false)));
        assert_eq!(l.len(), 5);
    }

    #[test]
    fn old_entries_are_dropped() {
        let mut l = vec![e(0, Kind::Gpu, "stary", false)];
        push(&mut l, e(KEEP_DAYS * 86_400 + 10, Kind::Gpu, "nowy", false));
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].name, "nowy");
    }

    #[test]
    fn crash_goes_to_the_profile_active_then() {
        let log = [e(100, Kind::Gpu, "Profil 1", false), e(1000, Kind::Gpu, "Profil 4", false), e(50, Kind::Cpu, "80_100_230", false)];
        let reset = |unix| Crash { unix, kind: CrashKind::GpuReset };
        assert_eq!(active(&log, Kind::Gpu, &reset(10)), None);
        assert_eq!(active(&log, Kind::Gpu, &reset(500)).as_deref(), Some("Profil 1"));
        assert_eq!(active(&log, Kind::Gpu, &reset(1500)).as_deref(), Some("Profil 4"));
        assert_eq!(active(&log, Kind::Cpu, &reset(1500)).as_deref(), Some("80_100_230"));
    }

    #[test]
    fn sudden_shutdown_belongs_to_the_session_before_boot() {
        // Profil 4 działał, komputer padł, przy starcie (1000) program nie
        // zastosował profilu, Windows zapisał zdarzenie 41 w 1060.
        let log = [e(100, Kind::Gpu, "Profil 4", false), e(1000, Kind::Gpu, "fabryczne", true)];
        let restart = Crash { unix: 1060, kind: CrashKind::Restart };
        assert_eq!(active(&log, Kind::Gpu, &restart).as_deref(), Some("Profil 4"));
        let reset = Crash { unix: 1060, kind: CrashKind::GpuReset };
        assert_eq!(active(&log, Kind::Gpu, &reset).as_deref(), Some("fabryczne"));
    }

    #[test]
    fn tally_and_advice() {
        let log = [e(100, Kind::Gpu, "Profil 5", false), e(100, Kind::Cpu, "70_70_230", false)];
        let crashes = [
            Crash { unix: 200, kind: CrashKind::GpuReset },
            Crash { unix: 300, kind: CrashKind::GpuReset },
            Crash { unix: 400, kind: CrashKind::Whea { part: Part::Cpu, fatal: false } },
            Crash { unix: 50, kind: CrashKind::GpuReset },
        ];
        let gpu = tally(&log, Kind::Gpu, &crashes);
        assert_eq!(gpu[0].0.as_deref(), Some("Profil 5"));
        assert_eq!(gpu[0].1.gpu_resets, 2);
        assert_eq!(gpu[0].1.last, 400);
        assert_eq!(gpu[1].0, None);
        assert!(advice(Kind::Gpu, "Profil 5", &gpu[0].1).is_some());
        let cpu = tally(&log, Kind::Cpu, &crashes);
        assert!(advice(Kind::Cpu, "70_70_230", &cpu[0].1).is_some());
        // Ustawienia fabryczne nie dostają podpowiedzi.
        assert!(advice(Kind::Gpu, stock_name(Kind::Gpu), &gpu[0].1).is_none());
        // Jeden reset to jeszcze nie wzorzec.
        let one = Tally { gpu_resets: 1, ..Default::default() };
        assert!(advice(Kind::Gpu, "Profil 5", &one).is_none());
    }
}

