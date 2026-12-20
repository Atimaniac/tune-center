//! Znane problemy zainstalowanego sterownika NVIDIA, z danych projektu
//! NvidiaWatch (https://github.com/indep-arg/NvidiaWatch, dane CC BY 4.0,
//! autor indep-arg, zebrane z informacji o wydaniu sterowników NVIDIA).
//!
//! Program ma dołączoną kopię danych; przycisk „Aktualizuj listę” pobiera
//! aktualny plik z GitHuba (tylko po kliknięciu) i zapisuje go obok programu.
//! Dla zainstalowanej wersji: problemy otwarte (w tej wersji i przeniesione
//! ze starszych), naprawione w tej wersji i naprawione w nowszych. Przy
//! resetach karty podpowiedź, czy sterownik ma otwarte problemy z awariami -
//! wtedy część resetów może pochodzić ze sterownika, a nie z undervoltu.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};
use serde::Deserialize;

use crate::i18n::tr;
use crate::theme;

const BUNDLED: &str = include_str!("../assets/nvidiawatch-drivers.json");
const FILE: &str = "nvidiawatch-drivers.json";
const URL: &str = "https://raw.githubusercontent.com/indep-arg/NvidiaWatch/main/docs/drivers.json";

#[derive(Clone, Debug, Deserialize)]
pub struct Bug {
    pub description: String,
    #[serde(default)]
    pub ids: Vec<String>,
    /// "Fixed (621.47)", "Fixed External"; `None` - otwarty.
    #[serde(default)]
    pub fixed_in: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Driver {
    pub version: String,
    #[serde(default)]
    pub release_date: String,
    /// Identyfikatory otwartych problemów ze starszych wersji, powtórzone w
    /// informacjach o tej wersji.
    #[serde(default)]
    pub still_open: Vec<String>,
    #[serde(default)]
    pub bugs: Vec<Bug>,
}

/// Wersja "621.47" jako 62147.
pub fn number(version: &str) -> Option<u32> {
    let (major, minor) = version.trim().split_once('.')?;
    let (major, minor): (u32, u32) = (major.parse().ok()?, minor.parse().ok()?);
    (minor < 100).then_some(major * 100 + minor)
}

fn text(v: u32) -> String {
    format!("{}.{:02}", v / 100, v % 100)
}

pub fn parse(json: &str) -> Option<Vec<Driver>> {
    let list: Vec<Driver> = serde_json::from_str(json).ok()?;
    (!list.is_empty()).then_some(list)
}

/// Dane: pobrane wcześniej (obok programu) albo dołączone do programu.
pub fn load() -> Vec<Driver> {
    let saved = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join(FILE))).and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| parse(&s));
    saved.or_else(|| parse(BUNDLED)).unwrap_or_default()
}

/// Problem dotyczy awarii, resetów karty albo czarnego ekranu.
pub fn crash_related(b: &Bug) -> bool {
    let d = b.description.to_ascii_lowercase();
    ["crash", "tdr", "black screen", "hang", "freeze", "stop responding", "stops responding", "blue screen", "bsod", "reboot", "driver reset", "lock up", "lockup"].iter().any(|k| d.contains(k))
}

/// Problemy zainstalowanej wersji sterownika.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub version: String,
    /// Wersja jest w danych.
    pub known: bool,
    pub release_date: String,
    /// Otwarte w tej wersji (także przeniesione ze starszych).
    pub open: Vec<Bug>,
    /// Naprawione w tej wersji.
    pub fixed_here: usize,
    /// Najnowsza wersja w danych i ile otwartych tu problemów naprawia któraś z nowszych.
    pub latest: String,
    pub fixed_later: usize,
}

pub fn report(drivers: &[Driver], installed: u32) -> Report {
    let mut r = Report { version: text(installed), ..Default::default() };
    let latest = drivers.iter().filter_map(|d| number(&d.version)).max();
    r.latest = latest.map(text).unwrap_or_default();
    let Some(current) = drivers.iter().find(|d| number(&d.version) == Some(installed)) else { return r };
    r.known = true;
    r.release_date = current.release_date.clone();
    let here = format!("({})", current.version);
    r.fixed_here = current.bugs.iter().filter(|b| b.fixed_in.as_deref().is_some_and(|f| f.contains(&here))).count();
    r.open = current.bugs.iter().filter(|b| b.fixed_in.is_none()).cloned().collect();
    // Przeniesione ze starszych wersji: pierwszy wpis o tym identyfikatorze.
    for id in &current.still_open {
        if r.open.iter().any(|b| b.ids.contains(id)) {
            continue;
        }
        let older = drivers.iter().filter(|d| number(&d.version).is_some_and(|v| v < installed)).flat_map(|d| d.bugs.iter()).find(|b| b.ids.contains(id));
        if let Some(b) = older {
            r.open.push(Bug { fixed_in: None, ..b.clone() });
        }
    }
    // Naprawione w nowszych wersjach.
    let newer: Vec<&Bug> = drivers.iter().filter(|d| number(&d.version).is_some_and(|v| v > installed)).flat_map(|d| d.bugs.iter()).filter(|b| b.fixed_in.as_deref().is_some_and(|f| f.starts_with("Fixed ("))).collect();
    r.fixed_later = r.open.iter().filter(|o| newer.iter().any(|n| n.ids.iter().any(|id| o.ids.contains(id)))).count();
    r
}

/// Podpowiedź przy resetach karty: otwarte problemy sterownika z awariami.
pub fn crash_note(r: &Report) -> Option<String> {
    let crashes: Vec<&Bug> = r.open.iter().filter(|b| crash_related(b)).collect();
    (!crashes.is_empty()).then(|| {
        crate::trf!(
            "Sterownik {} ma {} otwartych problemów z awariami lub czarnym ekranem (np. „{}”) - część resetów karty może pochodzić ze sterownika, a nie z ustawień karty.",
            "Driver {} has {} open issues with crashes or a black screen (e.g. “{}”) - some card resets may come from the driver rather than the card settings.",
            r.version,
            crashes.len(),
            crashes[0].description
        )
    })
}

/// Raport dla zainstalowanego sterownika (`None` - brak sterownika NVIDIA).
pub fn installed_report() -> Option<Report> {
    let v = crate::sys_checks::nvidia_driver()?;
    Some(report(&load(), v))
}

/// Pobiera aktualne dane z GitHuba i zapisuje je obok programu.
fn update() -> Result<usize, String> {
    let path = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join(FILE))).ok_or("folder programu")?;
    let tmp = path.with_extension("json.new");
    let out = crate::update::curl()
        .args(["-fsSL", "--max-time", "30", "-A", "TuneCenter", "-o"])
        .arg(&tmp)
        .arg(URL)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    let text = std::fs::read_to_string(&tmp).map_err(|e| e.to_string())?;
    let Some(list) = parse(&text) else {
        let _ = std::fs::remove_file(&tmp);
        return Err(tr("pobrany plik nie jest listą sterowników", "the downloaded file is not a driver list").to_owned());
    };
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(list.len())
}

// ------------------------------ interfejs ------------------------------------

#[derive(Clone, Default)]
enum State {
    #[default]
    Idle,
    Loading,
    Ready(Option<Report>, Option<Result<usize, String>>),
}

/// Sekcja w TUNE > System.
#[derive(Default)]
pub struct Panel {
    state: Arc<Mutex<State>>,
}

impl Panel {
    fn load(&self, download: bool, repaint: impl Fn() + Send + 'static) {
        if let Ok(mut s) = self.state.lock() {
            if matches!(*s, State::Loading) {
                return;
            }
            *s = State::Loading;
        }
        let state = self.state.clone();
        crate::spawn("driver-issues", move || {
            let updated = download.then(update);
            let ready = State::Ready(installed_report(), updated);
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
            self.load(false, move || ctx.request_repaint());
        }
        let State::Ready(report, updated) = &state else {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Znane problemy sterownika:", "Known driver issues:")).strong());
                ui.spinner();
            });
            return;
        };
        let Some(r) = report else { return };
        let source = tr(
            "Dane: NvidiaWatch (indep-arg, github.com/indep-arg/NvidiaWatch), licencja CC BY 4.0 - zebrane z informacji o wydaniu sterowników NVIDIA. Obejmują tylko problemy opisane przez NVIDIĘ; nieopisane regresje się w nich nie znajdą.",
            "Data: NvidiaWatch (indep-arg, github.com/indep-arg/NvidiaWatch), CC BY 4.0 licence - collected from NVIDIA driver release notes. Only issues NVIDIA describes are included; undocumented regressions are not.",
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(crate::trf!("Znane problemy sterownika {}:", "Known issues of driver {}:", r.version)).strong()).on_hover_text(source);
            let (text, color) = if !r.known {
                (crate::trf!("brak tej wersji w danych (najnowsza na liście: {})", "this version is not in the data (newest on the list: {})", r.latest), theme::muted())
            } else if r.open.is_empty() {
                (crate::trf!("brak otwartych, naprawione w tej wersji: {}", "none open, fixed in this version: {}", r.fixed_here), theme::ok())
            } else {
                (crate::trf!("otwarte: {}, naprawione w tej wersji: {}", "open: {}, fixed in this version: {}", r.open.len(), r.fixed_here), theme::warn())
            };
            ui.label(RichText::new(text).color(color)).on_hover_text(source);
            if ui.small_button(tr("Aktualizuj listę", "Update the list")).on_hover_text(tr("Pobiera aktualne dane NvidiaWatch z GitHuba (raw.githubusercontent.com). Tylko po kliknięciu.", "Downloads the current NvidiaWatch data from GitHub (raw.githubusercontent.com). Only when clicked.")).clicked() {
                let ctx = ui.ctx().clone();
                self.load(true, move || ctx.request_repaint());
            }
        });
        if r.fixed_later > 0 {
            ui.label(RichText::new(crate::trf!("Nowsze sterowniki (do {}) naprawiają {} z tych problemów.", "Newer drivers (up to {}) fix {} of these issues.", r.latest, r.fixed_later)).size(12.0).color(theme::muted()));
        }
        if let Some(n) = crash_note(r) {
            ui.label(RichText::new(format!("⚠ {n}")).size(12.0).color(theme::warn()));
        }
        match updated {
            Some(Ok(n)) => {
                ui.label(RichText::new(crate::trf!("Lista zaktualizowana: {n} wersji sterowników.", "List updated: {n} driver versions.")).size(12.0).color(theme::ok()));
            }
            Some(Err(e)) => {
                ui.label(RichText::new(crate::trf!("Nie udało się pobrać listy: {e}", "Could not download the list: {e}")).size(12.0).color(theme::warn()));
            }
            None => {}
        }
        if !r.open.is_empty() {
            egui::CollapsingHeader::new(crate::trf!("Otwarte problemy ({})", "Open issues ({})", r.open.len())).id_salt("driver_issues_open").show(ui, |ui| {
                for b in &r.open {
                    let color = if crash_related(b) { theme::warn() } else { theme::text() };
                    ui.label(RichText::new(format!("• {}", b.description)).size(12.0).color(color)).on_hover_text(b.ids.join(", "));
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bug(d: &str, id: &str, fixed: Option<&str>) -> Bug {
        Bug { description: d.into(), ids: vec![id.into()], fixed_in: fixed.map(Into::into) }
    }

    fn data() -> Vec<Driver> {
        vec![
            Driver { version: "620.10".into(), release_date: String::new(), still_open: vec![], bugs: vec![bug("Game may crash after Alt+Tab", "1", None), bug("Old thing", "2", Some("Fixed (620.10)"))] },
            Driver { version: "621.47".into(), release_date: "2026-12-01".into(), still_open: vec!["1".into()], bugs: vec![bug("Colors wrong", "3", Some("Fixed (621.47)")), bug("Flicker in menu", "4", None)] },
            Driver { version: "622.00".into(), release_date: String::new(), still_open: vec![], bugs: vec![bug("Game may crash after Alt+Tab", "1", Some("Fixed (622.00)"))] },
        ]
    }

    #[test]
    fn versions() {
        assert_eq!(number("621.47"), Some(62147));
        assert_eq!(number("526.98"), Some(52698));
        assert_eq!(number("abc"), None);
        assert_eq!(text(62147), "621.47");
        assert_eq!(text(62105), "621.05");
    }

    #[test]
    fn report_for_installed_driver() {
        let r = report(&data(), 62147);
        assert!(r.known);
        assert_eq!(r.fixed_here, 1);
        // Otwarty w tej wersji i przeniesiony ze starszej.
        assert_eq!(r.open.len(), 2);
        assert_eq!(r.latest, "622.00");
        assert_eq!(r.fixed_later, 1);
        assert!(crash_note(&r).is_some_and(|n| n.contains("621.47")));
        let unknown = report(&data(), 61000);
        assert!(!unknown.known && unknown.open.is_empty());
    }

    #[test]
    fn bundled_data_parses() {
        let list = parse(BUNDLED).unwrap();
        assert!(list.len() >= 90);
        let r = report(&list, 62147);
        assert!(r.known && r.fixed_here >= 1);
    }

    #[test]
    fn crash_keywords() {
        assert!(crash_related(&bug("Game may randomly crash after extended gameplay", "1", None)));
        assert!(crash_related(&bug("Black screen when resuming", "1", None)));
        assert!(!crash_related(&bug("Colors may appear incorrect", "1", None)));
    }
}
