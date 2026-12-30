//! NVIDIA > Wideo: RTX Video Super Resolution i RTX Video HDR (filmy w
//! przeglądarce i odtwarzaczu, nie gry - te są w ustawieniach 3D i DLSS).
//!
//! NVIDIA nie udostępnia do tego publicznego API. Sterownik (`nvlddmkm.sys`)
//! trzyma te opcje w swoim kluczu karty jako pary wartości:
//! `_User_Global_VAL_<nazwa>` (wartość) i `_User_Global_XEN_<nazwa>` (znacznik
//! „ustawione przez użytkownika”). Czyta je przy starcie, więc zmiana działa po
//! resecie sterownika karty albo po ponownym uruchomieniu Windows.
//!
//! Zapisywane są tylko opcje, które użytkownik zmienił. Przed pierwszą zmianą
//! powstaje kopia (`rtx-video.json` obok programu), z której działa „Cofnij”.

use eframe::egui::{self, RichText};

use crate::i18n::tr;
use crate::theme::{self, accent, muted, warn};
use crate::tune::reg;

const STATE_FILE: &str = "rtx-video.json";
const SR: &str = "SuperResolution";
const SR_PRIORITY: &str = "SuperResolution_Auto";
const HDR: &str = "TrueHDR";
const FLAGS: &str = "RTXVideoFlags";

/// Znacznik „ustawione przez użytkownika”.
const SET_BY_USER: u32 = 0x8000_0001;
/// Super Resolution: jakość dobiera sterownik (1-4 to stałe poziomy).
const SR_AUTO: u32 = 5;
const HDR_ON: u32 = 5;
/// Bit znacznika Super Resolution na filmie; pozostałe bity zostają bez zmian.
const FLAG_INDICATOR: u32 = 0x100;

/// Dane, które sterownik sam dopisuje po włączeniu Super Resolution (binarne).
const SR_DATA: &str = "_User_Global_DAT_SuperResolution";

fn val(name: &str) -> String {
    format!("_User_Global_VAL_{name}")
}

fn xen(name: &str) -> String {
    format!("_User_Global_XEN_{name}")
}

/// Wartości z rejestru (`None` = brak wpisu, czyli domyślne sterownika).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Raw {
    sr: Option<u32>,
    priority: Option<u32>,
    hdr: Option<u32>,
    flags: Option<u32>,
}

/// To, co widać na stronie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Choice {
    /// 0 wyłączone, 1-4 jakość, 5 automatycznie.
    sr: u32,
    /// 0 niski, 1 zrównoważony, 2 wysoki; `None` = domyślny sterownika.
    priority: Option<u32>,
    hdr: bool,
    indicator: bool,
}

impl Raw {
    fn read(root: reg::Hkey, path: &str) -> Self {
        let get = |name| reg::get_dword(root, path, &val(name));
        Self {
            sr: get(SR),
            priority: get(SR_PRIORITY),
            hdr: get(HDR),
            flags: get(FLAGS),
        }
    }

    fn choice(&self) -> Choice {
        Choice {
            sr: self.sr.unwrap_or(0),
            priority: self.priority,
            hdr: self.hdr.unwrap_or(0) != 0,
            indicator: self.flags.unwrap_or(0) & FLAG_INDICATOR != 0,
        }
    }

    /// Opcje do zapisania: tylko te, które różnią się od obecnych.
    fn changes(&self, want: &Choice) -> Vec<(&'static str, u32)> {
        let now = self.choice();
        let mut out = Vec::new();
        if want.sr != now.sr {
            out.push((SR, want.sr));
        }
        if let Some(p) = want.priority.filter(|_| want.priority != now.priority) {
            out.push((SR_PRIORITY, p));
        }
        if want.hdr != now.hdr {
            out.push((HDR, if want.hdr { HDR_ON } else { 0 }));
        }
        if want.indicator != now.indicator {
            let flags = self.flags.unwrap_or(0);
            out.push((
                FLAGS,
                if want.indicator {
                    flags | FLAG_INDICATOR
                } else {
                    flags & !FLAG_INDICATOR
                },
            ));
        }
        out
    }
}

/// Stan jednej karty sprzed pierwszej zmiany.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
struct Backup {
    /// Ścieżka klucza karty.
    path: String,
    values: Vec<(String, Option<u32>)>,
    /// Czy sterownik miał już własne dane Super Resolution.
    data: bool,
}

fn snapshot(root: reg::Hkey, path: &str) -> Backup {
    Backup {
        path: path.to_owned(),
        values: [SR, SR_PRIORITY, HDR, FLAGS]
            .iter()
            .flat_map(|n| [val(n), xen(n)])
            .map(|n| {
                let v = reg::get_dword(root, path, &n);
                (n, v)
            })
            .collect(),
        data: reg::get_bytes(root, path, SR_DATA).is_some(),
    }
}

/// Przywraca stan z kopii i sprawdza go odczytem.
fn restore(root: reg::Hkey, b: &Backup) -> Result<(), String> {
    for (name, value) in &b.values {
        if reg::get_dword(root, &b.path, name) != *value {
            reg::set_dword(root, &b.path, name, *value)?;
        }
    }
    if !b.data && reg::get_bytes(root, &b.path, SR_DATA).is_some() {
        reg::set_dword(root, &b.path, SR_DATA, None)?;
    }
    if snapshot(root, &b.path).values == b.values {
        Ok(())
    } else {
        Err(tr(
            "Odczyt po przywróceniu się nie zgadza.",
            "Read-back after restoring does not match.",
        )
        .to_owned())
    }
}

/// Zapisuje zmienione opcje i sprawdza je odczytem; przy błędzie wraca do
/// stanu sprzed zapisu. Zwraca, czy coś się zmieniło.
fn write(root: reg::Hkey, path: &str, want: &Choice) -> Result<bool, String> {
    let changes = Raw::read(root, path).changes(want);
    if changes.is_empty() {
        return Ok(false);
    }
    let before = snapshot(root, path);
    let result = changes.iter().try_for_each(|(name, value)| {
        for (n, v) in [(val(name), *value), (xen(name), SET_BY_USER)] {
            reg::set_dword(root, path, &n, Some(v))?;
            if reg::get_dword(root, path, &n) != Some(v) {
                return Err(tr(
                    "Odczyt po zapisie się nie zgadza - przywrócono poprzednie wartości.",
                    "Read-back after the write does not match - the previous values were restored.",
                )
                .to_owned());
            }
        }
        Ok(())
    });
    if let Err(e) = result {
        let _ = restore(root, &before);
        return Err(e);
    }
    Ok(true)
}

fn state_path() -> Option<std::path::PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(STATE_FILE))
}

fn load_backup() -> Vec<Backup> {
    state_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn store_backup(b: &[Backup]) -> Result<(), String> {
    let path = state_path().ok_or_else(|| STATE_FILE.to_owned())?;
    let json = serde_json::to_string_pretty(b).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| {
        crate::trf!(
            "Nie udało się zapisać kopii ustawień ({e}) - nic nie zmieniono.",
            "Could not save the settings backup ({e}) - nothing was changed."
        )
    })
}

/// Karta z obsługą RTX Video (nazwa ze sterownika: GeForce RTX, RTX A2000...).
fn supported(name: &str) -> bool {
    name.split_whitespace().any(|w| w.eq_ignore_ascii_case("RTX"))
}

struct Card {
    name: String,
    path: String,
}

fn cards(driver: Option<&str>) -> Vec<Card> {
    crate::oled_fix::targets(&crate::oled_fix::adapters(), driver)
        .into_iter()
        .filter(|a| supported(&a.desc))
        .map(|a| Card {
            path: a.path(),
            name: a.desc,
        })
        .collect()
}

fn sr_name(v: u32) -> String {
    match v {
        0 => tr("Wyłączone", "Off").to_owned(),
        1 => tr("Jakość 1 (najlżejsza dla karty)", "Quality 1 (lightest on the card)").to_owned(),
        2 | 3 => crate::trf!("Jakość {v}", "Quality {v}"),
        4 => tr("Jakość 4 (najlepszy obraz)", "Quality 4 (best picture)").to_owned(),
        SR_AUTO => tr("Automatycznie", "Automatic").to_owned(),
        _ => crate::trf!("Nieznana wartość ({v})", "Unknown value ({v})"),
    }
}

fn priority_name(v: Option<u32>) -> String {
    match v {
        None => tr("Domyślny sterownika", "Driver default").to_owned(),
        Some(0) => tr("Niski", "Low").to_owned(),
        Some(1) => tr("Zrównoważony", "Balanced").to_owned(),
        Some(2) => tr("Wysoki", "High").to_owned(),
        Some(v) => crate::trf!("Nieznana wartość ({v})", "Unknown value ({v})"),
    }
}

/// Podzakładka NVIDIA > Wideo.
#[derive(Default)]
pub struct Panel {
    /// Karty i odczyt pierwszej z nich (odświeżane po zmianie).
    loaded: Option<(Vec<Card>, Raw)>,
    edit: Choice,
    has_backup: bool,
    /// Zapisano zmianę, której sterownik jeszcze nie wczytał.
    waiting: bool,
    confirm_reset: bool,
    status: Option<(String, bool)>,
}

impl Panel {
    fn load(&mut self, driver: Option<&str>) {
        let cards = cards(driver);
        let raw = cards
            .first()
            .map(|c| Raw::read(reg::HKLM, &c.path))
            .unwrap_or_default();
        self.edit = raw.choice();
        self.has_backup = !load_backup().is_empty();
        self.loaded = Some((cards, raw));
    }

    fn save(&mut self) -> Result<bool, String> {
        let Some((cards, _)) = &self.loaded else {
            return Ok(false);
        };
        let mut backup = load_backup();
        let known = backup.len();
        for c in cards {
            if !backup.iter().any(|b| b.path == c.path) {
                backup.push(snapshot(reg::HKLM, &c.path));
            }
        }
        if backup.len() != known {
            store_backup(&backup)?;
        }
        let mut changed = false;
        for c in cards {
            match write(reg::HKLM, &c.path, &self.edit) {
                Ok(c) => changed |= c,
                Err(e) => {
                    // Nic nie zapisano: świeża kopia nie ma czego cofać.
                    if !changed && known == 0 {
                        let _ = state_path().map(std::fs::remove_file);
                    }
                    return Err(crate::oled_fix::error_text(e));
                }
            }
        }
        Ok(changed)
    }

    fn undo(&mut self) -> Result<(), String> {
        for b in load_backup() {
            restore(reg::HKLM, &b).map_err(crate::oled_fix::error_text)?;
        }
        if let Some(p) = state_path() {
            std::fs::remove_file(p).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn finish(&mut self, result: Result<&str, String>) {
        self.status = Some(match result {
            Ok(text) => {
                self.waiting = true;
                (text.to_owned(), false)
            }
            Err(e) => (e, true),
        });
        self.confirm_reset = false;
        self.loaded = None;
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, driver: Option<&str>) {
        if self.loaded.is_none() {
            self.load(driver);
        }
        let Some((cards, raw)) = &self.loaded else {
            return;
        };
        let raw = *raw;
        let names: Vec<&str> = cards.iter().map(|c| c.name.as_str()).collect();
        let names = names.join(", ");
        let ready = !cards.is_empty();

        theme::heading(
            ui,
            crate::icons::Icon::Play,
            tr("Wideo - RTX Video", "Video - RTX Video"),
        );
        ui.add_space(4.0);
        ui.label(tr(
            "Poprawianie filmów w przeglądarce i odtwarzaczu. RTX HDR i Super Resolution dla gier są w Ustawieniach 3D i DLSS.",
            "Enhances videos in the browser and video player. RTX HDR and Super Resolution for games are in 3D settings and DLSS.",
        ));
        ui.add_space(8.0);

        if !ready {
            ui.label(
                RichText::new(tr(
                    "Te funkcje wymagają karty NVIDIA RTX.",
                    "These features need an NVIDIA RTX card.",
                ))
                .color(warn()),
            );
            return;
        }

        let width = ui.available_width() - 2.0 * 14.0 - 4.0;
        let mut save = false;
        let mut undo = false;
        theme::card(10, 14).show(ui, |ui| {
            ui.set_width(width);
            ui.label(RichText::new(names).color(muted()));
            ui.add_space(6.0);

            ui.label(RichText::new("RTX Video Super Resolution").strong().color(accent()));
            ui.label(tr(
                "Wyostrza i powiększa film o rozdzielczości niższej niż okno, w którym jest odtwarzany.",
                "Sharpens and upscales a video whose resolution is lower than the window it plays in.",
            ));
            ui.horizontal(|ui| {
                ui.label(tr("Jakość:", "Quality:"));
                egui::ComboBox::from_id_salt("rtx_video_sr")
                    .width(230.0)
                    .selected_text(sr_name(self.edit.sr))
                    .show_ui(ui, |ui| {
                        for v in [0, SR_AUTO, 1, 2, 3, 4] {
                            ui.selectable_value(&mut self.edit.sr, v, sr_name(v));
                        }
                    });
            });
            ui.add_enabled_ui(self.edit.sr == SR_AUTO, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("Udział karty (tylko automatycznie):", "GPU priority (automatic only):"));
                    egui::ComboBox::from_id_salt("rtx_video_priority")
                        .width(180.0)
                        .selected_text(priority_name(self.edit.priority))
                        .show_ui(ui, |ui| {
                            for v in [Some(0), Some(1), Some(2)] {
                                ui.selectable_value(&mut self.edit.priority, v, priority_name(v));
                            }
                        });
                });
            });
            ui.checkbox(
                &mut self.edit.indicator,
                tr(
                    "Znacznik na filmie, gdy Super Resolution działa",
                    "On-video indicator while Super Resolution is working",
                ),
            );

            ui.add_space(12.0);
            ui.label(RichText::new("RTX Video HDR").strong().color(accent()));
            ui.label(tr(
                "Zamienia zwykły film (SDR) na HDR. Wymaga monitora HDR i włączonego HDR w Windows.",
                "Converts a regular (SDR) video to HDR. Needs an HDR monitor and HDR turned on in Windows.",
            ));
            ui.checkbox(&mut self.edit.hdr, tr("Włącz RTX Video HDR", "Turn on RTX Video HDR"));

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let dirty = !raw.changes(&self.edit).is_empty();
                save = theme::primary_button(ui, None, tr("Zapisz", "Save"), dirty).clicked();
                undo = ui
                    .add_enabled(
                        self.has_backup,
                        egui::Button::new(tr("Cofnij zmiany programu", "Undo the program's changes")),
                    )
                    .clicked();
                if ui.button(tr("Odśwież", "Refresh")).clicked() {
                    self.status = None;
                    self.loaded = None;
                }
            });
            if let Some((text, error)) = &self.status {
                ui.add_space(4.0);
                ui.label(RichText::new(text).color(if *error { warn() } else { accent() }));
            }
            if self.waiting {
                self.reset_ui(ui);
            }
        });

        ui.add_space(10.0);
        theme::card(10, 14).show(ui, |ui| {
            ui.set_width(width);
            theme::info(ui, tr(
                "Zmiana działa po resecie sterownika karty albo po ponownym uruchomieniu Windows. Potem otwórz przeglądarkę lub odtwarzacz od nowa.",
                "A change takes effect after a graphics driver reset or a Windows restart. Then reopen the browser or player.",
            ));
            theme::info(ui, tr(
                "Program do filmów musi obsługiwać te funkcje i mieć włączoną akcelerację sprzętową.",
                "The video program must support these features and have hardware acceleration turned on.",
            ));
            theme::info(ui, tr(
                "Super Resolution obciąża kartę podczas odtwarzania - wyższa jakość to wyższy pobór mocy.",
                "Super Resolution loads the card during playback - higher quality means higher power draw.",
            ));
            theme::info(ui, tr(
                "To ustawienia sterownika bez publicznej dokumentacji NVIDIA. Nowy sterownik może je zmienić, a jego czysta instalacja je usuwa.",
                "These driver settings are not publicly documented by NVIDIA. A new driver may change them and a clean install removes them.",
            ));
        });

        if save {
            let result = self.save().map(|_| tr("Zapisano i sprawdzono odczytem.", "Saved and verified."));
            self.finish(result);
        } else if undo {
            let result = self.undo().map(|_| tr("Przywrócono ustawienia sprzed zmian.", "The original settings were restored."));
            self.finish(result);
        }
    }

    /// Reset sterownika karty (z potwierdzeniem), żeby wczytał zapisane opcje.
    fn reset_ui(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let label = if self.confirm_reset {
                tr("Potwierdź reset sterownika", "Confirm driver reset")
            } else {
                tr("Zresetuj sterownik karty", "Reset graphics driver")
            };
            if ui.button(label).clicked() {
                if self.confirm_reset {
                    self.confirm_reset = false;
                    match crate::gpu::rom_override::reset_driver_and_restart() {
                        Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                        Err(e) => self.status = Some((e, true)),
                    }
                } else {
                    self.confirm_reset = true;
                }
            }
            if self.confirm_reset && ui.button(tr("Anuluj", "Cancel")).clicked() {
                self.confirm_reset = false;
            }
        });
        if self.confirm_reset {
            ui.colored_label(warn(), tr(
                "Ekran zgaśnie na kilka sekund, a gry i programy używające karty mogą się zamknąć. Tune Center zamknie się i uruchomi ponownie sam.",
                "The screen goes blank for a few seconds and games or programs using the card may close. Tune Center closes and starts again by itself.",
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_options_are_written() {
        let raw = Raw::default();
        let mut want = raw.choice();
        assert_eq!(want, Choice::default());
        assert!(raw.changes(&want).is_empty());
        want.sr = SR_AUTO;
        want.hdr = true;
        assert_eq!(raw.changes(&want), vec![(SR, 5), (HDR, 5)]);
    }

    #[test]
    fn indicator_keeps_other_flags() {
        let raw = Raw { flags: Some(0x5), ..Default::default() };
        let mut want = raw.choice();
        assert!(!want.indicator);
        want.indicator = true;
        assert_eq!(raw.changes(&want), vec![(FLAGS, 0x105)]);
        let raw = Raw { flags: Some(0x105), ..Default::default() };
        want.indicator = false;
        assert_eq!(raw.changes(&want), vec![(FLAGS, 0x5)]);
    }

    #[test]
    fn cards_with_rtx_video() {
        assert!(supported("NVIDIA GeForce RTX 5070"));
        assert!(supported("NVIDIA RTX A2000"));
        assert!(!supported("NVIDIA GeForce GTX 1660"));
    }

    /// To samo w kluczu karty; bez resetu sterownik nie zauważa zmiany.
    /// Wymaga administratora.
    #[test]
    #[ignore]
    fn rtx_video_roundtrip() {
        let cards = cards(None);
        assert!(!cards.is_empty(), "brak karty RTX");
        for c in &cards {
            let before = snapshot(reg::HKLM, &c.path);
            println!("{} {before:?}", c.name);
            let now = Raw::read(reg::HKLM, &c.path).choice();
            let want = Choice { sr: if now.sr == 1 { 2 } else { 1 }, hdr: !now.hdr, ..now };
            let written = write(reg::HKLM, &c.path, &want);
            let read = Raw::read(reg::HKLM, &c.path).choice();
            restore(reg::HKLM, &before).unwrap();
            assert_eq!(written, Ok(true));
            assert_eq!(read, want);
            assert_eq!(snapshot(reg::HKLM, &c.path), before);
        }
    }

    /// Zapis, odczyt i cofnięcie na prawdziwym rejestrze (własny klucz w HKCU).
    #[test]
    fn write_and_undo() {
        let path = format!(r"Software\TuneCenterTest-rtx-video-{}", std::process::id());
        let root = reg::HKCU;
        reg::set_dword(root, &path, &val(FLAGS), Some(0x1)).unwrap();
        let before = snapshot(root, &path);
        let want = Choice { sr: 4, priority: Some(1), hdr: true, indicator: true };
        assert!(write(root, &path, &want).unwrap());
        assert_eq!(Raw::read(root, &path).choice(), want);
        assert_eq!(reg::get_dword(root, &path, &val(FLAGS)), Some(0x101));
        assert_eq!(reg::get_dword(root, &path, &xen(HDR)), Some(SET_BY_USER));
        assert!(!write(root, &path, &want).unwrap());
        // Sterownik dopisuje swoje dane; cofnięcie je usuwa.
        reg::set_binary(root, &path, SR_DATA, Some(&[1, 2, 3, 4, 5, 6])).unwrap();
        assert!(snapshot(root, &path).data);
        restore(root, &before).unwrap();
        assert_eq!(snapshot(root, &path), before);
        reg::set_dword(root, &path, &val(FLAGS), None).unwrap();
        reg::delete_empty(root, &path);
        assert!(!reg::exists(root, &path));
    }
}
