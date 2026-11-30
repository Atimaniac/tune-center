//! Okno programu: stan pamięci podręcznej, dyski, ustawienia i zestawienie
//! najczęściej czytanych plików. Wygląd jak w Tune Center (motyw Tune).

use std::time::{Duration, Instant};

use eframe::egui::{
    self, vec2, Color32, CornerRadius, FontFamily, FontId, Margin, Rect, RichText, Sense, Stroke,
};

use crate::engine::{Engine, Refresh, State, Status};
use crate::heat::{FileStat, Stats};
use crate::i18n::tr;
use crate::settings::{max_limit_gb, Config, INTERVALS};
use crate::sys::{DriveKind, Volume, GIB};
use crate::trf;

const BG: Color32 = Color32::from_rgb(5, 10, 20);
const CARD: Color32 = Color32::from_rgb(9, 19, 36);
const CARD_EDGE: Color32 = Color32::from_rgb(30, 66, 112);
const WELL: Color32 = Color32::from_rgb(5, 12, 24);
const TRACK: Color32 = Color32::from_rgb(22, 40, 66);
const ACCENT: Color32 = Color32::from_rgb(56, 182, 255);
const MUTED: Color32 = Color32::from_rgb(180, 194, 216);
const OK: Color32 = Color32::from_rgb(64, 220, 120);
const WARN: Color32 = Color32::from_rgb(255, 176, 64);
const FONT_SEMIBOLD: &str = "inter-semibold";

fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FONT_SEMIBOLD.into()))
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let files: [(&str, &'static [u8]); 2] = [
        ("inter", include_bytes!("../../assets/Inter-Regular.ttf")),
        (FONT_SEMIBOLD, include_bytes!("../../assets/Inter-SemiBold.ttf")),
    ];
    for (name, bytes) in files {
        fonts.font_data.insert(name.to_owned(), std::sync::Arc::new(egui::FontData::from_static(bytes)));
    }
    let text = fonts.families.entry(FontFamily::Proportional).or_default();
    text.insert(0, "inter".to_owned());
    let mut family = vec![FONT_SEMIBOLD.to_owned()];
    family.extend(text.iter().cloned());
    fonts.families.insert(FontFamily::Name(FONT_SEMIBOLD.into()), family);
    ctx.set_fonts(fonts);
}

fn apply_theme(ctx: &egui::Context) {
    // Motyw nie idzie za ustawieniem Windows - program ma własne kolory.
    ctx.set_theme(egui::Theme::Dark);
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = Color32::from_rgb(8, 17, 32);
    v.window_stroke = Stroke::new(1.0, CARD_EDGE);
    v.extreme_bg_color = WELL;
    v.faint_bg_color = Color32::from_rgb(10, 22, 40);
    v.selection.bg_fill = ACCENT.linear_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.hyperlink_color = ACCENT;
    let radius = CornerRadius::same(8);
    let w = &mut v.widgets;
    w.inactive.bg_fill = Color32::from_rgb(10, 24, 46);
    w.inactive.weak_bg_fill = w.inactive.bg_fill;
    w.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(36, 82, 138));
    w.hovered.bg_fill = Color32::from_rgb(16, 40, 74);
    w.hovered.weak_bg_fill = w.hovered.bg_fill;
    w.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    w.active.bg_fill = Color32::from_rgb(20, 52, 96);
    w.active.weak_bg_fill = w.active.bg_fill;
    w.active.bg_stroke = Stroke::new(1.5, ACCENT);
    w.open.weak_bg_fill = w.hovered.bg_fill;
    w.open.bg_stroke = Stroke::new(1.0, ACCENT);
    w.noninteractive.bg_stroke = Stroke::new(1.0, CARD_EDGE);
    w.noninteractive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(214, 222, 236));
    w.inactive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(226, 232, 242));
    w.hovered.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    w.active.fg_stroke = Stroke::new(2.0, Color32::WHITE);
    for s in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open, &mut w.noninteractive] {
        s.corner_radius = radius;
    }
    ctx.set_visuals(v);
    ctx.global_style_mut(|style| {
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.spacing.interact_size.y = 26.0;
        style.spacing.item_spacing = vec2(8.0, 7.0);
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        style.spacing.scroll.bar_width = 10.0;
        style.spacing.scroll.foreground_color = true;
    });
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / GIB as f64)
}

/// Rozmiar w MB, GB albo TB, zależnie od wielkości.
fn size(bytes: u64) -> String {
    if bytes >= 1000 * GIB {
        format!("{:.1} TB", bytes as f64 / (1024 * GIB) as f64)
    } else if bytes >= GIB {
        gb(bytes)
    } else {
        format!("{} MB", bytes >> 20)
    }
}

fn ago(at: Instant) -> String {
    let secs = at.elapsed().as_secs();
    if secs < 60 {
        trf!("{secs} s temu", "{secs} s ago")
    } else {
        let min = secs / 60;
        trf!("{min} min temu", "{min} min ago")
    }
}

/// Udział odczytów obsłużonych z danych trzymanych w pamięci.
pub fn hit_rate(stats: &Stats) -> Option<f32> {
    (stats.read > 0).then(|| stats.hit as f32 / stats.read as f32)
}

fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::NONE
        .fill(CARD)
        .stroke(Stroke::new(1.0, CARD_EDGE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
        .show(ui, add)
        .inner
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).font(semibold(12.0)).color(ACCENT));
    ui.add_space(2.0);
}

/// Pasek wypełnienia na całą szerokość.
fn bar(ui: &mut egui::Ui, fraction: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(3), TRACK);
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction > 0.0 {
        let fill = Rect::from_min_size(rect.min, vec2((rect.width() * fraction).max(6.0), rect.height()));
        p.rect_filled(fill, CornerRadius::same(3), color);
    }
}

/// Kafel z jedną liczbą: nagłówek, wartość, opis i opcjonalny pasek.
fn tile(ui: &mut egui::Ui, title: &str, value: &str, sub: &str, fraction: Option<f32>, hover: &str) {
    let response = card(ui, |ui| {
        ui.set_min_height(86.0);
        ui.set_width(ui.available_width());
        section(ui, title);
        ui.label(RichText::new(value).font(semibold(26.0)).color(Color32::WHITE));
        ui.label(RichText::new(sub).size(12.5).color(MUTED));
        if let Some(f) = fraction {
            ui.add_space(2.0);
            bar(ui, f, ACCENT);
        }
        ui.response()
    });
    if !hover.is_empty() {
        response.on_hover_text(hover);
    }
}

/// Znaczek stanu w nagłówku.
fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::NONE
        .fill(color.linear_multiply(0.14))
        .stroke(Stroke::new(1.0, color.linear_multiply(0.7)))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).font(semibold(12.0)).color(color));
        });
}

pub struct App {
    cfg: Config,
    engine: Engine,
    elevated: bool,
    autostart: bool,
    _tray: Option<crate::tray::Tray>,
    tray_error: Option<String>,
    icon: egui::TextureHandle,
    /// Okno ma się zminimalizować przy pierwszej klatce (start z systemem).
    minimize: bool,
    message: Option<String>,
    /// Pierwsze kliknięcie "Wyczyść" - czekamy na potwierdzenie.
    confirm_clear: Option<Instant>,
    new_excluded: String,
    demo: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, minimized: bool, demo: bool) -> Self {
        let cfg = Config::load();
        crate::i18n::set_english(cfg.english());
        install_fonts(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx);
        let elevated = crate::elevation::is_elevated();
        let icon = crate::window_icon();
        let texture = cc.egui_ctx.load_texture(
            "icon",
            egui::ColorImage::from_rgba_unmultiplied([128, 128], &icon.rgba),
            egui::TextureOptions::LINEAR,
        );
        let (tray, tray_error) = match crate::tray::Tray::new(cfg.tray, icon.rgba, icon.width, icon.height) {
            Ok(t) => (Some(t), None),
            Err(e) if cfg!(windows) => (None, Some(e)),
            Err(_) => (None, None),
        };
        let ctx = cc.egui_ctx.clone();
        // Tryb demo niczego nie śledzi i nie wczytuje - silnik stoi wstrzymany.
        let engine_cfg = Config { paused: cfg.paused || demo, ..cfg.clone() };
        let engine = Engine::new(engine_cfg, elevated && !demo, crate::first_load_delay(minimized, &cfg), move || {
            ctx.request_repaint()
        });
        Self {
            autostart: crate::autostart::is_enabled(),
            cfg,
            engine,
            elevated,
            _tray: tray,
            tray_error,
            icon: texture,
            minimize: minimized,
            message: None,
            confirm_clear: None,
            new_excluded: String::new(),
            demo,
        }
    }

    /// Zapisuje ustawienia i przekazuje je silnikowi.
    fn apply(&mut self) {
        if self.demo {
            return;
        }
        self.cfg.save();
        self.engine.set_config(self.cfg.clone());
    }

    fn header(&mut self, ui: &mut egui::Ui, status: &Status) {
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&self.icon).fit_to_exact_size(vec2(34.0, 34.0)));
            ui.label(RichText::new("TUNE").font(semibold(22.0)).color(Color32::from_rgb(214, 232, 252)));
            ui.label(RichText::new("CACHE").font(semibold(22.0)).color(ACCENT));
            ui.add_space(8.0);
            match status.state {
                State::Paused => pill(ui, tr("WSTRZYMANY", "PAUSED"), WARN),
                State::Waiting(secs) => pill(ui, &trf!("START ZA {secs} S", "STARTING IN {secs} S"), MUTED),
                State::Loading { done, total } => {
                    let pct = if total > 0 { done * 100 / total } else { 100 };
                    pill(ui, &trf!("ODŚWIEŻANIE {pct}%", "REFRESHING {pct}%"), ACCENT);
                }
                State::Active => pill(ui, tr("AKTYWNY", "ACTIVE"), OK),
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let english = crate::i18n::english();
                if ui.button(if english { "PL" } else { "EN" }).on_hover_text(tr("Zmień język", "Change language")).clicked() {
                    crate::i18n::set_english(!english);
                    self.cfg.language = Some(crate::i18n::code().to_owned());
                    self.cfg.save();
                }
                let label = if self.cfg.paused { tr("Wznów", "Resume") } else { tr("Wstrzymaj", "Pause") };
                if ui
                    .button(label)
                    .on_hover_text(tr(
                        "Wstrzymanie zatrzymuje śledzenie odczytów i odświeżanie danych. Dane, które są już w pamięci, Windows zwolni sam, gdy będzie jej potrzebował.",
                        "Pausing stops read tracking and refreshing. Windows frees the data already in memory by itself when it needs the memory.",
                    ))
                    .clicked()
                {
                    self.cfg.paused = !self.cfg.paused;
                    self.apply();
                }
            });
        });
    }

    /// Ostrzeżenia: brak uprawnień, błąd śledzenia, błąd zasobnika.
    fn notices(&mut self, ui: &mut egui::Ui, status: &Status) {
        let note = |ui: &mut egui::Ui, text: &str, button: Option<&str>| -> bool {
            let mut clicked = false;
            egui::Frame::NONE
                .fill(WARN.linear_multiply(0.08))
                .stroke(Stroke::new(1.0, WARN.linear_multiply(0.6)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(text).color(WARN));
                        if let Some(b) = button {
                            clicked = ui.button(b).clicked();
                        }
                    });
                });
            clicked
        };
        if !self.elevated {
            let text = tr(
                "Bez uprawnień administratora program nie widzi, co jest czytane z dysków, więc nie poznaje nowych danych. W pamięci trzyma tylko dane poznane wcześniej.",
                "Without administrator rights the program cannot see what is read from the drives, so it learns no new data. It keeps only previously learned data in memory.",
            );
            if note(ui, text, Some(tr("Uruchom jako administrator", "Restart as administrator"))) {
                match crate::elevation::relaunch_as_admin() {
                    Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(e) => self.message = Some(e),
                }
            }
        } else if let Some(e) = &status.trace_error {
            note(ui, &trf!("Śledzenie odczytów nie działa: {e}.", "Read tracking is not working: {e}."), None);
        }
        if let Some(e) = &self.tray_error {
            note(ui, &trf!("Ikona w zasobniku niedostępna: {e}", "Tray icon unavailable: {e}"), None);
        }
        if let Some(m) = self.message.clone() {
            if note(ui, &m, Some("OK")) {
                self.message = None;
            }
        }
    }

    fn tiles(&self, ui: &mut egui::Ui, status: &Status) {
        let limit = self.cfg.limit_bytes(status.ram_total);
        ui.columns(4, |cols| {
            // Limit z ustawień; przy braku wolnej pamięci program używa mniej.
            let reduced = status.limit > 0 && status.limit < limit;
            let sub = if reduced {
                trf!("limit {} (teraz {})", "limit {} (now {})", gb(limit), gb(status.limit))
            } else {
                trf!("limit {}", "limit {}", gb(limit))
            };
            tile(
                &mut cols[0],
                tr("DANE W PAMIĘCI RAM", "DATA IN RAM"),
                &gb(status.cached),
                &sub,
                Some(status.cached as f32 / limit.max(1) as f32),
                tr(
                    "Dane z dysków wczytane do pamięci przy ostatnim odświeżeniu. Gdy programom brakuje pamięci, program trzyma mniej, niż pozwala limit.",
                    "Drive data loaded into memory at the last refresh. When programs are short of memory, the program keeps less than the limit allows.",
                ),
            );
            let (value, sub, fraction) = match hit_rate(&status.stats) {
                Some(rate) => (
                    format!("{:.0}%", rate * 100.0),
                    trf!("{} z {} odczytów", "{} of {} read", gb(status.stats.hit), gb(status.stats.read)),
                    Some(rate),
                ),
                None => ("-".to_owned(), tr("brak odczytów", "no reads yet").to_owned(), Some(0.0)),
            };
            tile(
                &mut cols[1],
                tr("ODCZYTY Z PAMIĘCI", "READS FROM RAM"),
                &value,
                &sub,
                fraction,
                tr(
                    "Jaka część danych czytanych przez programy z obserwowanych dysków (od startu programu) pochodziła z fragmentów trzymanych w pamięci.",
                    "The share of data read by programs from the watched drives (since the program started) that came from fragments kept in memory.",
                ),
            );
            let files = status.files;
            tile(
                &mut cols[2],
                tr("POZNANE DANE", "LEARNED DATA"),
                &gb(status.tracked),
                &trf!("plików: {files}", "files: {files}"),
                None,
                tr(
                    "Fragmenty plików, które programy czytały z obserwowanych dysków. Z nich wybierane są najczęściej używane, do limitu.",
                    "File fragments that programs read from the watched drives. The most used of them are chosen, up to the limit.",
                ),
            );
            let used = status.ram_total.saturating_sub(status.ram_avail);
            tile(
                &mut cols[3],
                tr("PAMIĘĆ RAM", "RAM"),
                &gb(status.ram_avail),
                &trf!("dostępne z {}", "available of {}", gb(status.ram_total)),
                Some(used as f32 / status.ram_total.max(1) as f32),
                tr(
                    "Pamięć dostępna obejmuje wolną i pamięć podręczną Windows - także dane trzymane przez ten program. Programy dostają ją od razu, gdy jej potrzebują.",
                    "Available memory covers free memory and the Windows cache - including the data kept by this program. Programs get it at once when they need it.",
                ),
            );
        });
    }

    fn status_line(&self, ui: &mut egui::Ui, status: &Status) {
        ui.horizontal_wrapped(|ui| {
            let (text, color) = if self.cfg.paused {
                (tr("Śledzenie odczytów: wstrzymane", "Read tracking: paused"), WARN)
            } else if status.tracing {
                (tr("Śledzenie odczytów: działa", "Read tracking: on"), OK)
            } else {
                (tr("Śledzenie odczytów: wyłączone", "Read tracking: off"), WARN)
            };
            ui.label(RichText::new(text).size(12.5).color(color));
            if let Some(Refresh { bytes, secs, at }) = status.last {
                let speed = bytes as f64 / secs.max(0.001) / GIB as f64;
                ui.label(RichText::new("·").color(MUTED));
                ui.label(
                    RichText::new(trf!(
                        "Ostatnie odświeżenie: {} w {secs:.1} s ({speed:.1} GB/s), {}",
                        "Last refresh: {} in {secs:.1} s ({speed:.1} GB/s), {}",
                        gb(bytes),
                        ago(at)
                    ))
                    .size(12.5)
                    .color(MUTED),
                )
                .on_hover_text(tr(
                    "Szybkość kilku GB/s oznacza, że dane były już w pamięci. Niższa - że część została doczytana z dysku.",
                    "A speed of several GB/s means the data was already in memory. A lower one means part of it was read from the drive again.",
                ));
            }
        });
    }

    fn volumes(&mut self, ui: &mut egui::Ui, volumes: &[Volume]) {
        section(ui, tr("DYSKI", "DRIVES"));
        if volumes.is_empty() {
            ui.label(RichText::new(tr("Nie znaleziono stałych dysków.", "No fixed drives found.")).color(MUTED));
        }
        let mut changed = false;
        for v in volumes {
            let mut on = self.cfg.volume_on(&v.letter);
            ui.horizontal(|ui| {
                let name = if v.label.is_empty() { v.letter.clone() } else { format!("{}  {}", v.letter, v.label) };
                if ui.checkbox(&mut on, RichText::new(name).color(Color32::WHITE)).changed() {
                    self.cfg.volumes_off.retain(|l| !l.eq_ignore_ascii_case(&v.letter));
                    if !on {
                        self.cfg.volumes_off.push(v.letter.clone());
                    }
                    changed = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(size(v.size)).size(12.5).color(MUTED));
                    let color = if v.kind == DriveKind::Hdd { OK } else { MUTED };
                    ui.label(RichText::new(v.kind.label()).size(12.5).color(color)).on_hover_text(tr(
                        "Najwięcej zyskują dyski talerzowe (HDD) i SATA SSD. Dysk NVMe jest szybki sam z siebie - zysk jest mniejszy.",
                        "Hard drives (HDD) and SATA SSDs gain the most. An NVMe drive is fast on its own - the gain is smaller.",
                    ));
                });
            });
        }
        ui.add_space(6.0);
        section(ui, tr("WYŁĄCZONE FOLDERY", "EXCLUDED FOLDERS"));
        let mut remove = None;
        for (i, folder) in self.cfg.excluded.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button("×").on_hover_text(tr("Usuń z listy", "Remove from the list")).clicked() {
                    remove = Some(i);
                }
                ui.add(egui::Label::new(RichText::new(folder).size(12.5)).truncate());
            });
        }
        if let Some(i) = remove {
            self.cfg.excluded.remove(i);
            changed = true;
        }
        ui.horizontal(|ui| {
            let add = ui.button(tr("Dodaj", "Add"));
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.new_excluded)
                    .hint_text(r"D:\Folder")
                    .desired_width(f32::INFINITY),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let folder = self.new_excluded.trim().trim_matches('"').to_owned();
            if (add.clicked() || enter) && !folder.is_empty() {
                if !self.cfg.excluded.iter().any(|e| e.eq_ignore_ascii_case(&folder)) {
                    self.cfg.excluded.push(folder);
                    changed = true;
                }
                self.new_excluded.clear();
            }
        });
        if changed {
            self.apply();
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui, status: &Status) {
        section(ui, tr("USTAWIENIA", "SETTINGS"));
        let max = max_limit_gb(status.ram_total);
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label(tr("Limit danych w pamięci", "Limit of data in memory"));
            let mut auto = self.cfg.limit_gb == 0;
            if ui
                .checkbox(&mut auto, tr("automatycznie", "automatic"))
                .on_hover_text(tr("Ćwierć pamięci RAM komputera.", "A quarter of the computer's RAM."))
                .changed()
            {
                self.cfg.limit_gb = if auto { 0 } else { (self.cfg.limit_bytes(status.ram_total) / GIB) as u32 };
                changed = true;
            }
        });
        let mut limit = (self.cfg.limit_bytes(status.ram_total) / GIB) as u32;
        ui.spacing_mut().slider_width = 220.0;
        let slider = ui.add_enabled(
            self.cfg.limit_gb != 0,
            egui::Slider::new(&mut limit, 1..=max.max(1)).suffix(" GB").trailing_fill(true),
        );
        // Zapis po puszczeniu suwaka, nie przy każdym ruchu.
        if slider.changed() {
            self.cfg.limit_gb = limit;
        }
        if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
            changed = true;
        }
        ui.horizontal(|ui| {
            ui.label(tr("Odświeżanie danych co", "Refresh the data every"));
            egui::ComboBox::from_id_salt("interval")
                .selected_text(format!("{} min", self.cfg.interval_min))
                .show_ui(ui, |ui| {
                    for m in INTERVALS {
                        changed |= ui.selectable_value(&mut self.cfg.interval_min, m, format!("{m} min")).changed();
                    }
                });
        })
        .response
        .on_hover_text(tr(
            "Odświeżenie to ponowny odczyt danych, które są już w pamięci - trwa chwilę i nie obciąża dysku. Dzięki niemu Windows nie usuwa ich jako dawno nieużywanych.",
            "A refresh reads the data that is already in memory again - it takes a moment and does not load the drive. It keeps Windows from dropping the data as long unused.",
        ));
        let autostart = ui
            .add_enabled(self.elevated, egui::Checkbox::new(&mut self.autostart, tr("Uruchamiaj z Windows", "Start with Windows")))
            .on_hover_text(tr(
                "Po starcie systemu program po cichu wczytuje poznane dane do pamięci, zanim będą potrzebne.",
                "After the system starts, the program quietly loads the learned data into memory before it is needed.",
            ))
            .on_disabled_hover_text(tr("Wymaga uprawnień administratora.", "Needs administrator rights."));
        if autostart.changed() {
            if let Err(e) = crate::autostart::set(self.autostart) {
                self.autostart = !self.autostart;
                self.message = Some(e);
            }
        }
        if ui.checkbox(&mut self.cfg.tray, tr("Minimalizuj do zasobnika", "Minimize to the tray")).changed() {
            if let Some(t) = &self._tray {
                t.set_enabled(self.cfg.tray);
            }
            changed = true;
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let can_refresh = !self.cfg.paused && !self.demo;
            if ui.add_enabled(can_refresh, egui::Button::new(tr("Odśwież teraz", "Refresh now"))).clicked() {
                self.engine.refresh_now();
            }
            // Drugie kliknięcie w ciągu 5 s potwierdza.
            let armed = self.confirm_clear.is_some_and(|t| t.elapsed() < Duration::from_secs(5));
            let label = if armed {
                RichText::new(tr("Kliknij ponownie, aby wyczyścić", "Click again to clear")).color(WARN)
            } else {
                RichText::new(tr("Wyczyść poznane dane", "Clear learned data"))
            };
            if ui
                .button(label)
                .on_hover_text(tr(
                    "Program zapomina, co było czytane z dysków, i uczy się od nowa. Pliki na dyskach nie są zmieniane.",
                    "The program forgets what was read from the drives and learns again. Files on the drives are not changed.",
                ))
                .clicked()
            {
                if armed && !self.demo {
                    self.engine.clear();
                    self.confirm_clear = None;
                } else {
                    self.confirm_clear = Some(Instant::now());
                }
            }
        });
        if changed {
            self.apply();
        }
    }

    fn files(&self, ui: &mut egui::Ui, top: &[FileStat]) {
        section(ui, tr("NAJCZĘŚCIEJ CZYTANE PLIKI", "MOST READ FILES"));
        if top.is_empty() {
            ui.label(
                RichText::new(tr(
                    "Jeszcze nic - lista wypełni się, gdy programy zaczną czytać pliki z obserwowanych dysków.",
                    "Nothing yet - the list fills up when programs start reading files from the watched drives.",
                ))
                .color(MUTED),
            );
            return;
        }
        let hottest = top.iter().map(|f| f.rank).fold(0.0f32, f32::max).max(0.001);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for f in top {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(12.0);
                        let (rect, _) = ui.allocate_exact_size(vec2(90.0, 6.0), Sense::hover());
                        ui.painter().rect_filled(rect, CornerRadius::same(3), TRACK);
                        let width = (rect.width() * (f.rank / hottest).clamp(0.0, 1.0)).max(4.0);
                        ui.painter().rect_filled(
                            Rect::from_min_size(rect.min, vec2(width, rect.height())),
                            CornerRadius::same(3),
                            ACCENT,
                        );
                        let color = if f.cached > 0 { OK } else { MUTED };
                        ui.label(
                            RichText::new(trf!(
                                "w pamięci {} z {}",
                                "in memory {} of {}",
                                size(f.cached),
                                size(f.tracked)
                            ))
                            .size(12.5)
                            .color(color),
                        );
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(&f.path).size(12.5)).truncate());
                        });
                    });
                });
            }
        });
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.minimize {
            self.minimize = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.engine.shutdown();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let status = if self.demo { demo_status() } else { self.engine.status() };
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(BG).inner_margin(Margin::same(16))).show(ui, |ui| {
            self.header(ui, &status);
            ui.add_space(6.0);
            self.notices(ui, &status);
            self.tiles(ui, &status);
            self.status_line(ui, &status);
            ui.add_space(2.0);
            ui.columns(2, |cols| {
                // Obie karty tej samej wysokości.
                let height = 214.0;
                card(&mut cols[0], |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(height);
                    egui::ScrollArea::vertical().id_salt("volumes").max_height(height).show(ui, |ui| {
                        self.volumes(ui, &status.volumes);
                    });
                });
                card(&mut cols[1], |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(height);
                    self.settings(ui, &status);
                });
            });
            ui.add_space(2.0);
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height((ui.available_height() - 34.0).max(80.0));
                ui.set_max_height((ui.available_height() - 34.0).max(80.0));
                self.files(ui, &status.top);
            });
            ui.add_space(2.0);
            ui.label(
                RichText::new(tr(
                    "Program korzysta z pamięci podręcznej Windows: nie instaluje sterownika, nie zmienia plików i nie opóźnia zapisów na dysk. Nie przyspiesza programów, które czytają dysk z pominięciem tej pamięci (np. gier z DirectStorage).",
                    "The program uses the Windows cache: it installs no driver, changes no files and does not delay writes to the drive. It does not speed up programs that read the drive bypassing that cache (e.g. DirectStorage games).",
                ))
                .size(11.5)
                .color(MUTED),
            );
        });
        // Odczyty pamięci i liczniki odświeżamy co sekundę, gdy okno jest widoczne.
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }
}

/// Przykładowy stan do zrzutów ekranu (`--demo`).
fn demo_status() -> Status {
    let file = |path: &str, tracked: u64, cached: u64, rank: f32| FileStat {
        path: path.to_owned(),
        tracked: tracked << 20,
        cached: cached << 20,
        rank,
    };
    let volume = |letter: &str, label: &str, kind, gbs: u64| Volume {
        letter: letter.to_owned(),
        device: String::new(),
        label: label.to_owned(),
        kind,
        size: gbs * GIB,
    };
    Status {
        state: State::Active,
        tracing: true,
        trace_error: None,
        ram_total: 32 * GIB,
        ram_avail: 19 * GIB + GIB / 3,
        limit: 8 * GIB,
        cached: 7 * GIB + GIB / 4,
        tracked: 41 * GIB + GIB / 2,
        files: 2318,
        stats: Stats { read: 16 * GIB + GIB / 2, hit: 12 * GIB + GIB / 5 },
        last: Some(Refresh { bytes: 7 * GIB + GIB / 4, secs: 3.4, at: Instant::now() - Duration::from_secs(140) }),
        top: vec![
            file(r"e:\games\cyberpunk 2077\archive\pc\content\basegame_4_gamedata.archive", 2890, 2890, 96.0),
            file(r"e:\games\cyberpunk 2077\archive\pc\content\basegame_3_nightcity.archive", 5120, 1740, 71.0),
            file(r"d:\projekty\renders\scene-cache.bin", 1630, 1630, 55.0),
            file(r"e:\games\the witcher 3\content\content0\bundles\blob.bundle", 3270, 610, 38.0),
            file(r"d:\photos\lightroom\catalog-2026.lrcat", 412, 412, 31.0),
            file(r"c:\users\user\appdata\local\app\cache\data_1", 96, 96, 22.0),
            file(r"d:\vm\ubuntu-24.04.vhdx", 8200, 0, 9.0),
        ],
        volumes: vec![
            volume("C:", "System", DriveKind::Nvme, 931),
            volume("D:", "Dane", DriveKind::Ssd, 1863),
            volume("E:", "Gry", DriveKind::Hdd, 3726),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(gb(3 * GIB / 2), "1.5 GB");
        assert_eq!(size(300 << 20), "300 MB");
        assert_eq!(size(2 * GIB), "2.0 GB");
        assert_eq!(size(1863 * GIB), "1.8 TB");
        assert_eq!(hit_rate(&Stats { read: 0, hit: 0 }), None);
        assert_eq!(hit_rate(&Stats { read: 4, hit: 1 }), Some(0.25));
    }
}
