//! Resizable BAR dla wybranej gry (podzakładka NVIDIA > ReBAR).
//!
//! Z włączonym ReBAR procesor zapisuje dane dla karty (bufory wierzchołków,
//! stałe, tekstury do wysłania) prosto do VRAM przez PCIe, zamiast najpierw
//! do RAM, skąd karta musi je skopiować. Sterownik NVIDIA korzysta z tego
//! tylko w grach, którym ustawił to w ich profilu; pozostałe gry idą starą
//! drogą przez RAM, nawet gdy ReBAR jest włączony w BIOS.
//!
//! Włącznik to ustawienie profilu 0x000F00BA (1 = ReBAR, 0 = wyłączony).
//! Sterownik nie podaje jego nazwy. Identyfikator potwierdza baza profili
//! sterownika (wersja 5xx): NVIDIA ma w niej 1 w kilkudziesięciu profilach
//! gier (np. Cyberpunk 2077, Dead Space) i 0 w kilkunastu, w których ReBAR
//! szkodzi (np. Delta Force, Battlefield 6).
//!
//! Zmiana dotyczy tylko profilu sterownika, nie plików gry. Każda zmiana
//! jest zapisywana (`rebar-games.json` obok programu) z poprzednią wartością
//! i informacją, czy profil powstał dla niej, żeby „Cofnij” przywrócił
//! dokładnie poprzedni stan. Skutek widać w porównaniu pomiarów FPS tej
//! samej gry sprzed zmiany i po niej.

use serde::{Deserialize, Serialize};

use crate::fps::Run;

/// Włącznik ReBAR w profilu sterownika (1 = włączony).
pub const RBAR_ENABLE: u32 = 0x000F_00BA;
/// Plik z wprowadzonymi zmianami, obok programu.
const FILE: &str = "rebar-games.json";
/// Okno pamięci karty bez Resizable BAR.
const REBAR_OFF_MB: u64 = 256;

/// Jedna zmiana wprowadzona przez program.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub game: String,
    /// Nazwa pliku gry (małymi literami), po której liczą się pomiary.
    pub exe: String,
    pub profile: String,
    /// Profil powstał dla tej zmiany (cofnięcie go usuwa).
    pub created: bool,
    /// Wartość ustawiona w profilu przed zmianą (`None` - nieustawiona).
    pub previous: Option<u32>,
    /// Chwila zmiany (sekundy od 1970) - granica pomiarów przed i po.
    pub at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub changes: Vec<Change>,
}

impl Saved {
    fn path() -> Option<std::path::PathBuf> {
        Some(std::env::current_exe().ok()?.parent()?.join(FILE))
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or("brak katalogu programu / no program folder")?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    pub fn change(&self, exe: &str) -> Option<&Change> {
        self.changes.iter().find(|c| c.exe.eq_ignore_ascii_case(exe))
    }
}

/// Stan ReBAR gry w sterowniku.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Włączony przez Tune Center.
    Ours,
    /// Włączony przez NVIDIA (albo ręcznie w profilu).
    On,
    /// NVIDIA wyłączyła go celowo w profilu gry.
    NvidiaOff,
    /// Gra spoza listy NVIDIA - stara droga przez RAM.
    Off,
}

/// Stan z odczytu profilu: `value` - bieżąca wartość, `predefined` -
/// wartość przygotowana przez NVIDIA, `ours` - zmiana Tune Center.
pub fn status(value: Option<u32>, predefined: Option<u32>, ours: bool) -> Status {
    if ours && value == Some(1) {
        Status::Ours
    } else if value == Some(1) {
        Status::On
    } else if predefined == Some(0) {
        Status::NvidiaOff
    } else {
        Status::Off
    }
}

/// Gra na liście.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub game: String,
    /// Nazwa pliku gry, małymi literami.
    pub exe: String,
    pub profile: Option<String>,
    pub status: Status,
    /// Liczba pomiarów FPS tej gry.
    pub runs: usize,
}

/// Gry do listy: zainstalowane (nazwa, plik, profil) i zmierzone na stronie
/// FPS (plik z pomiaru). Każdy plik raz; zmierzone najpierw, potem
/// alfabetycznie.
pub fn games(installed: &[(String, String, Option<String>)], runs: &[Run]) -> Vec<(String, String, Option<String>, usize)> {
    let count = |exe: &str| runs.iter().filter(|r| file(&r.exe).eq_ignore_ascii_case(exe)).count();
    let mut out: Vec<(String, String, Option<String>, usize)> = Vec::new();
    for (game, exe, profile) in installed {
        let exe = file(exe).to_lowercase();
        if exe.is_empty() || out.iter().any(|o| o.1 == exe) {
            continue;
        }
        out.push((game.clone(), exe.clone(), profile.clone(), count(&exe)));
    }
    for r in runs {
        let exe = file(&r.exe).to_lowercase();
        if exe.is_empty() || out.iter().any(|o| o.1 == exe) {
            continue;
        }
        out.push((r.game.clone(), exe.clone(), None, count(&exe)));
    }
    out.sort_by(|a, b| (b.3 > 0).cmp(&(a.3 > 0)).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    out
}

fn file(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Najnowszy pomiar gry sprzed zmiany i najnowszy po niej.
/// `runs` - historia, najnowsze na początku.
pub fn compare(runs: &[Run], c: &Change) -> Option<crate::auto_tune::Comparison> {
    let same = |r: &&Run| file(&r.exe).eq_ignore_ascii_case(&c.exe);
    let after = runs.iter().filter(same).find(|r| r.unix > c.at)?;
    let before = runs.iter().filter(same).find(|r| r.unix <= c.at)?;
    Some(crate::auto_tune::Comparison { game: c.game.clone(), before: before.clone(), after: after.clone() })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Better,
    Worse,
    Same,
}

/// Ocena na podstawie średniego FPS i 1% low: spadek któregoś o 3 % lub
/// więcej to „gorzej”, wzrost o 3 % lub więcej (bez spadku) to „lepiej”.
/// Mniejsze różnice mieszczą się w rozrzucie między przebiegami.
pub fn verdict(c: &crate::auto_tune::Comparison) -> Verdict {
    let pct = |b: f32, a: f32| crate::auto_tune::pct(b, a).unwrap_or(0.0);
    let avg = pct(c.before.stats.avg, c.after.stats.avg);
    let low = pct(c.before.stats.low1, c.after.stats.low1);
    if avg <= -3.0 || low <= -3.0 {
        Verdict::Worse
    } else if avg >= 3.0 || low >= 3.0 {
        Verdict::Better
    } else {
        Verdict::Same
    }
}

/// Jak cofnąć zmianę: usunąć utworzony profil, przywrócić wartość
/// domyślną profilu albo wpisać poprzednią wartość.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undo {
    DeleteProfile,
    Restore,
    Set(u32),
}

/// `predefined` - wartość przygotowana przez NVIDIA w tym profilu.
pub fn undo_plan(c: &Change, predefined: Option<u32>) -> Undo {
    if c.created {
        Undo::DeleteProfile
    } else {
        match c.previous {
            Some(v) if Some(v) != predefined => Undo::Set(v),
            _ => Undo::Restore,
        }
    }
}

// ---------------------------------- UI -------------------------------------

use eframe::egui::{self, RichText};

use super::drs::{Drs, Location, Target};
use super::installed;
use crate::i18n::tr;
use crate::theme::{accent, muted, ok, warn};

pub enum Action {
    Enable(Row),
    Undo(String),
    Refresh,
}

#[derive(Default)]
pub struct Panel {
    probe: Option<crate::rebar::Probe>,
    saved: Option<Saved>,
    rows: Option<Vec<Row>>,
    filter: String,
    open: Option<String>,
}

impl Panel {
    fn saved(&mut self) -> &mut Saved {
        self.saved.get_or_insert_with(Saved::load)
    }

    /// Lista gier ze stanem ReBAR (odczyt profili sterownika).
    fn build(&mut self, drs: &Drs, list: &[installed::Game], runs: &[Run]) -> Vec<Row> {
        let installed: Vec<(String, String, Option<String>)> = installed::suggest(list, &|exe| drs.profile_of_app(exe).ok().flatten())
            .into_iter()
            .map(|s| (s.game, s.exe, s.profile))
            .collect();
        let saved = self.saved().clone();
        games(&installed, runs)
            .into_iter()
            .map(|(game, exe, profile, runs)| {
                let profile = profile.or_else(|| drs.profile_of_app(&exe).ok().flatten());
                let read = profile.as_ref().and_then(|p| drs.get(&Target::Profile(p.clone()), RBAR_ENABLE).ok().flatten());
                let value = read.as_ref().and_then(|r| r.value);
                let predefined = read.as_ref().and_then(|r| r.predefined);
                let status = status(value, predefined, saved.change(&exe).is_some());
                Row { game, exe, profile, status, runs }
            })
            .collect()
    }

    /// Włącza ReBAR w profilu gry (tworzy profil, gdy go nie ma).
    fn enable(&mut self, drs: &mut Drs, row: &Row) -> Result<(), String> {
        let existing = drs.profile_of_app(&row.exe)?;
        let created = existing.is_none();
        let profile = match existing {
            Some(p) => p,
            None => drs.add_program(&row.exe)?,
        };
        let target = Target::Profile(profile.clone());
        let previous = drs.get(&target, RBAR_ENABLE)?.filter(|r| r.location == Location::Current).and_then(|r| r.value);
        if let Err(e) = drs.set_many(&target, &[(RBAR_ENABLE, 1)]) {
            if created {
                let _ = drs.delete_profile(&profile);
            }
            return Err(e);
        }
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let saved = self.saved();
        saved.changes.retain(|c| !c.exe.eq_ignore_ascii_case(&row.exe));
        saved.changes.push(Change { game: row.game.clone(), exe: row.exe.clone(), profile, created, previous, at });
        saved.save()
    }

    /// Przywraca stan sprzed zmiany.
    fn undo(&mut self, drs: &mut Drs, exe: &str) -> Result<(), String> {
        let Some(c) = self.saved().change(exe).cloned() else {
            return Ok(());
        };
        let target = Target::Profile(c.profile.clone());
        // Profil usunięty w międzyczasie (np. w panelu NVIDIA) - nie ma czego cofać.
        if drs.info(&target).is_ok() {
            let predefined = drs.get(&target, RBAR_ENABLE)?.and_then(|r| r.predefined);
            match undo_plan(&c, predefined) {
                Undo::DeleteProfile => drs.delete_profile(&c.profile)?,
                Undo::Restore => drs.restore(&target, &[RBAR_ENABLE])?,
                Undo::Set(v) => drs.set_many(&target, &[(RBAR_ENABLE, v)])?,
            }
        }
        let saved = self.saved();
        saved.changes.retain(|x| !x.exe.eq_ignore_ascii_case(exe));
        saved.save()
    }

    /// Strona; zwraca komunikat do paska stanu (tekst, błąd).
    pub fn ui(&mut self, ui: &mut egui::Ui, drs: Result<&mut Drs, String>, loader: &installed::Loader, runs: &[Run]) -> Option<(String, bool)> {
        ui.label(
            RichText::new(tr(
                "Z Resizable BAR procesor zapisuje dane dla karty prosto do pamięci karty (VRAM) przez PCIe, zamiast najpierw do RAM, skąd karta musi je skopiować. Sterownik NVIDIA robi tak tylko w grach, którym ustawił to w ich profilu - reszta gier idzie starą drogą przez RAM, nawet gdy ReBAR jest włączony w BIOS. Tutaj możesz włączyć go dla wybranej gry. Zmiana dotyczy tylko profilu sterownika (nie plików gry) i działa od następnego uruchomienia gry. W części gier ReBAR szkodzi, dlatego zmierz grę na stronie FPS przed zmianą i po niej - porównanie pojawi się przy grze.",
                "With Resizable BAR the processor writes data for the graphics card straight into the card's memory (VRAM) over PCIe instead of into RAM first, from where the card has to copy it. The NVIDIA driver does this only in games it has enabled it for in their profile - other games take the old path through RAM even with ReBAR on in the BIOS. Here you can turn it on for a chosen game. The change only touches the driver profile (not the game's files) and takes effect the next time the game starts. ReBAR hurts some games, so measure the game on the FPS page before and after the change - the comparison appears next to the game.",
            ))
            .small()
            .color(muted()),
        );
        ui.add_space(6.0);

        // ReBAR w BIOS: bez niego ustawienie gry nic nie zmienia.
        let probe = self.probe.get_or_insert_with(crate::rebar::Probe::start);
        match probe.state() {
            crate::rebar::State::Known(mb) if mb > REBAR_OFF_MB => {
                ui.label(RichText::new(crate::trf!("Resizable BAR w systemie: włączony (okno pamięci karty {} MB).", "Resizable BAR in the system: on (graphics memory window {} MB).", mb)).color(ok()));
            }
            crate::rebar::State::Known(mb) => {
                ui.label(RichText::new(crate::trf!(
                    "Resizable BAR w systemie: wyłączony (okno {} MB). Włącz go w BIOS (Above 4G Decoding i Re-Size BAR Support) - bez tego ustawienie gry nic nie zmieni.",
                    "Resizable BAR in the system: off ({} MB window). Turn it on in the BIOS (Above 4G Decoding and Re-Size BAR Support) - without it the game setting changes nothing.",
                    mb
                ))
                .color(warn()));
            }
            crate::rebar::State::Checking => {
                ui.label(RichText::new(tr("Sprawdzam Resizable BAR...", "Checking Resizable BAR...")).color(muted()));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
            }
            crate::rebar::State::Unknown => {
                ui.label(RichText::new(tr("Nie udało się odczytać stanu Resizable BAR.", "Could not read the Resizable BAR state.")).color(muted()));
            }
        }
        ui.add_space(6.0);

        let drs = match drs {
            Ok(d) => d,
            Err(e) => {
                ui.label(RichText::new(e).color(warn()));
                return None;
            }
        };
        let ctx = ui.ctx().clone();
        let Some(list) = loader.games(move || ctx.request_repaint()) else {
            ui.label(RichText::new(tr("Szukam zainstalowanych gier...", "Looking for installed games...")).color(muted()));
            return None;
        };
        if self.rows.is_none() {
            let rows = self.build(drs, &list, runs);
            self.rows = Some(rows);
        }
        let rows = self.rows.clone().unwrap_or_default();
        let saved = self.saved().clone();

        let mut action: Option<Action> = None;
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(tr("Szukaj gry...", "Search game...")).desired_width(220.0));
            if ui.button(tr("Odśwież", "Refresh")).clicked() {
                action = Some(Action::Refresh);
            }
        });
        ui.add_space(4.0);
        if rows.is_empty() {
            ui.label(RichText::new(tr("Nie znaleziono gier. Zmierz grę na stronie FPS albo zainstaluj ją ze sklepu (Steam, Epic, GOG, Ubisoft, EA, Xbox).", "No games found. Measure a game on the FPS page or install it from a store (Steam, Epic, GOG, Ubisoft, EA, Xbox).")).color(muted()));
        }
        let filter = self.filter.to_lowercase();
        egui::Grid::new("rebar_games").num_columns(4).spacing([16.0, 6.0]).striped(true).show(ui, |ui| {
            for h in [tr("Gra", "Game"), "ReBAR", tr("Pomiary FPS", "FPS runs"), ""] {
                ui.label(RichText::new(h).strong().color(accent()));
            }
            ui.end_row();
            for row in rows.iter().filter(|r| filter.is_empty() || r.game.to_lowercase().contains(&filter) || r.exe.contains(&filter)) {
                ui.label(&row.game).on_hover_text(match &row.profile {
                    Some(p) => crate::trf!("{}, profil sterownika: {}", "{}, driver profile: {}", row.exe, p),
                    None => crate::trf!("{}, bez profilu sterownika", "{}, no driver profile", row.exe),
                });
                let (text, color) = match row.status {
                    Status::Ours => (tr("włączony przez Tune Center", "on, by Tune Center"), accent()),
                    Status::On => (tr("włączony przez NVIDIA", "on, by NVIDIA"), ok()),
                    Status::NvidiaOff => (tr("wyłączony celowo przez NVIDIA", "turned off on purpose by NVIDIA"), warn()),
                    Status::Off => (tr("wyłączony (stara droga przez RAM)", "off (old path through RAM)"), muted()),
                };
                ui.label(RichText::new(text).color(color));
                let change = saved.change(&row.exe);
                let cmp = change.and_then(|c| compare(runs, c));
                let measured = match (&cmp, change) {
                    (Some(c), _) => {
                        let (t, col) = match verdict(c) {
                            Verdict::Better => (tr("lepiej - zostaw", "better - keep it"), ok()),
                            Verdict::Worse => (tr("gorzej - cofnij", "worse - undo it"), warn()),
                            Verdict::Same => (tr("bez wyraźnej różnicy", "no clear difference"), muted()),
                        };
                        RichText::new(t).color(col)
                    }
                    (None, Some(c)) => {
                        let before = runs.iter().any(|r| file(&r.exe).eq_ignore_ascii_case(&row.exe) && r.unix <= c.at);
                        RichText::new(if before { tr("zmierz grę po zmianie", "measure the game after the change") } else { tr("brak pomiaru sprzed zmiany", "no run from before the change") }).color(muted())
                    }
                    (None, None) if row.runs > 0 => RichText::new(crate::trf!("{} - jest punkt odniesienia", "{} - a baseline exists", row.runs)).color(muted()),
                    (None, None) => RichText::new(tr("brak - zmierz przed zmianą", "none - measure before the change")).color(muted()),
                };
                ui.label(measured);
                ui.horizontal(|ui| {
                    if change.is_some() {
                        if ui.button(tr("Cofnij", "Undo")).clicked() {
                            action = Some(Action::Undo(row.exe.clone()));
                        }
                        if cmp.is_some() {
                            let open = self.open.as_deref() == Some(row.exe.as_str());
                            if ui.selectable_label(open, tr("Porównanie", "Comparison")).clicked() {
                                self.open = if open { None } else { Some(row.exe.clone()) };
                            }
                        }
                    } else if matches!(row.status, Status::Off | Status::NvidiaOff) {
                        let b = ui.button(tr("Włącz ReBAR", "Turn ReBAR on"));
                        let b = if row.status == Status::NvidiaOff {
                            b.on_hover_text(tr("NVIDIA wyłączyła ReBAR w tej grze, bo zwykle obniża w niej wydajność. Włącz tylko do testu i porównaj pomiary.", "NVIDIA turned ReBAR off in this game because it usually lowers performance there. Turn it on only to test and compare the runs."))
                        } else {
                            b
                        };
                        if b.clicked() {
                            action = Some(Action::Enable(row.clone()));
                        }
                    }
                });
                ui.end_row();
            }
        });

        if let Some(exe) = self.open.clone() {
            if let Some(c) = saved.change(&exe).and_then(|c| compare(runs, c)) {
                ui.add_space(10.0);
                crate::auto_tune::comparison_ui(ui, &c, "rebar_compare");
            }
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new(tr(
                "Jak mierzyć: uruchom grę, zmierz to samo miejsce przez minutę lub dłużej (strona FPS), włącz ReBAR, uruchom grę ponownie i zmierz to samo miejsce. „Cofnij” przywraca dokładnie poprzedni stan profilu. Przed pierwszą zmianą program robi kopię całej bazy ustawień sterownika.",
                "How to measure: start the game, measure the same place for a minute or longer (FPS page), turn ReBAR on, restart the game and measure the same place again. \"Undo\" restores the profile exactly as it was. Before the first change the program backs up the whole driver settings database.",
            ))
            .small()
            .color(muted()),
        );

        let result = match action? {
            Action::Refresh => {
                let r = drs.reload();
                self.rows = None;
                r.err().map(|e| (e, true))
            }
            Action::Enable(row) => {
                let r = self.enable(drs, &row);
                self.rows = None;
                Some(match r {
                    Ok(()) => (crate::trf!("ReBAR włączony dla gry {} - działa od następnego uruchomienia gry.", "ReBAR turned on for {} - takes effect the next time the game starts.", row.game), false),
                    Err(e) => (e, true),
                })
            }
            Action::Undo(exe) => {
                let r = self.undo(drs, &exe);
                self.rows = None;
                self.open = None;
                Some(match r {
                    Ok(()) => (tr("Przywrócono poprzedni stan ReBAR gry.", "The game's previous ReBAR state was restored.").to_owned(), false),
                    Err(e) => (e, true),
                })
            }
        };
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fps::{Run, Stats};

    fn run(exe: &str, unix: u64, avg: f32, low1: f32) -> Run {
        let mut r: Run = serde_json::from_value(serde_json::json!({
            "when": "", "unix": unix, "game": "Game", "exe": exe, "secs": 60.0,
            "stats": {"frames": 1, "avg": avg, "low1": low1, "low01": 0.0, "min": 0.0, "max": 0.0, "hitches": 0}
        }))
        .unwrap();
        r.stats = Stats { avg, low1, ..r.stats };
        r
    }

    fn change(created: bool, previous: Option<u32>) -> Change {
        Change { game: "Game".into(), exe: "game.exe".into(), profile: "Game".into(), created, previous, at: 100 }
    }

    #[test]
    fn status_from_profile() {
        assert_eq!(status(Some(1), Some(1), false), Status::On);
        assert_eq!(status(Some(1), None, true), Status::Ours);
        assert_eq!(status(Some(0), Some(0), false), Status::NvidiaOff);
        assert_eq!(status(None, None, false), Status::Off);
        // Zmiana zapisana, ale ktoś wyłączył ReBAR w panelu - pokazujemy prawdę.
        assert_eq!(status(None, None, true), Status::Off);
    }

    #[test]
    fn undo_restores_exactly() {
        assert_eq!(undo_plan(&change(true, None), None), Undo::DeleteProfile);
        assert_eq!(undo_plan(&change(false, None), Some(0)), Undo::Restore);
        assert_eq!(undo_plan(&change(false, Some(0)), Some(0)), Undo::Restore);
        assert_eq!(undo_plan(&change(false, Some(0)), None), Undo::Set(0));
    }

    #[test]
    fn compare_uses_same_game_around_change() {
        // Najnowsze na początku.
        let runs = vec![
            run("C:\\Games\\other.exe", 300, 50.0, 40.0),
            run("C:\\Games\\Game.exe", 200, 110.0, 80.0),
            run("game.exe", 150, 105.0, 79.0),
            run("game.exe", 90, 100.0, 70.0),
            run("game.exe", 50, 90.0, 60.0),
        ];
        let c = compare(&runs, &change(false, None)).unwrap();
        assert_eq!((c.before.unix, c.after.unix), (90, 200));
        assert_eq!(verdict(&c), Verdict::Better);
        assert!(compare(&runs[..1], &change(false, None)).is_none());
    }

    #[test]
    fn verdict_flags_drops() {
        let c = |a: (f32, f32), b: (f32, f32)| crate::auto_tune::Comparison { game: String::new(), before: run("g", 1, a.0, a.1), after: run("g", 2, b.0, b.1) };
        assert_eq!(verdict(&c((100.0, 70.0), (105.0, 66.0))), Verdict::Worse);
        assert_eq!(verdict(&c((100.0, 70.0), (101.0, 70.5))), Verdict::Same);
        assert_eq!(verdict(&c((100.0, 70.0), (100.0, 75.0))), Verdict::Better);
    }

    #[test]
    fn games_merge_installed_and_measured() {
        let installed = vec![("Zeta".to_owned(), "zeta.exe".to_owned(), None), ("Alpha".to_owned(), "C:\\A\\Alpha.exe".to_owned(), Some("Alpha".to_owned()))];
        let runs = vec![run("D:\\Last Epoch\\Last Epoch.exe", 5, 1.0, 1.0), run("zeta.exe", 4, 1.0, 1.0)];
        let g = games(&installed, &runs);
        let names: Vec<&str> = g.iter().map(|x| x.0.as_str()).collect();
        // Zmierzone najpierw (Game = Last Epoch z pomiaru, Zeta), potem Alpha.
        assert_eq!(names, ["Game", "Zeta", "Alpha"]);
        assert_eq!(g[0].1, "last epoch.exe");
        assert_eq!(g[2].2.as_deref(), Some("Alpha"));
    }

    /// Zapis i cofnięcie na profilu testowym (zmienia bazę sterownika i
    /// przywraca ją): `cargo test rebar_roundtrip_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn rebar_roundtrip_live() {
        let api = std::sync::Arc::new(crate::nvcp::api::Api::load().expect("NVAPI"));
        let mut drs = Drs::open(api).expect("DRS");
        let mut panel = Panel { saved: Some(Saved::default()), ..Default::default() };
        let row = Row { game: "Test".into(), exe: "tunecenter-rebar-test.exe".into(), profile: None, status: Status::Off, runs: 0 };
        // Zapis do pliku obok testu jest nieszkodliwy, ale go sprzątamy.
        let r = panel.enable(&mut drs, &row);
        let c = panel.saved().change(&row.exe).cloned();
        eprintln!("enable {r:?} change {c:?}");
        let profile = c.as_ref().map(|c| c.profile.clone()).expect("change");
        let read = drs.get(&Target::Profile(profile.clone()), RBAR_ENABLE).unwrap();
        eprintln!("read {read:?}");
        assert_eq!(read.and_then(|r| r.value), Some(1));
        panel.undo(&mut drs, &row.exe).expect("undo");
        assert!(drs.profile_of_app(&row.exe).unwrap().is_none(), "profile removed");
        if let Some(p) = Saved::path() {
            let _ = std::fs::remove_file(p);
        }
    }
}
