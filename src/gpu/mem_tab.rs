//! Podzakładka „Pamięć” karty NVIDIA (obok krzywej V/F): szukanie offsetu
//! pamięci po przepustowości, wykres, tabela wszystkich sprawdzonych offsetów
//! i zalecenie. Ostatni wynik zostaje w `gpu-mem-scan.json`.

use std::time::Duration;

use eframe::egui::{self, pos2, vec2, Align2, FontId, Pos2, RichText, Sense, Stroke};
use serde::{Deserialize, Serialize};

use super::mem_scan::{self, Mode, Progress, Verdict};
use crate::hwtest::{vram, Job};
use crate::i18n::tr;
use crate::icons::Icon;
use crate::theme;

/// Czas testu potwierdzającego.
const CONFIRM: Duration = Duration::from_secs(300);

/// Test potwierdzający jednego offsetu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Confirmed {
    offset_mhz: i32,
    secs: f32,
    errors: u64,
}

/// Ostatni wynik: na jakiej karcie, sterowniku i kiedy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Saved {
    card: String,
    driver: Option<u32>,
    date: String,
    progress: Progress,
    #[serde(default)]
    confirmed: Option<Confirmed>,
}

/// Stan karty potrzebny stronie.
pub struct View<'a> {
    pub card: &'a str,
    /// Offset w karcie teraz (MHz) i najwyższy dozwolony; `None`: bez regulacji.
    pub offset: Option<(i32, i32)>,
    pub min_mhz: i32,
    pub clock_mhz: Option<f32>,
    pub temp_c: Option<f32>,
    pub total_mb: Option<u32>,
    /// Inny test karty trwa albo to druga karta w komputerze.
    pub blocked: Option<&'static str>,
}

pub enum Action {
    None,
    /// Ustaw offset pamięci (MHz) w karcie.
    Set(i32),
    /// Zapytaj o numer profilu.
    Save,
}

pub struct MemTab {
    demo: bool,
    scan: Job<Progress, Progress>,
    confirm: Job<vram::Progress, vram::Progress>,
    /// Offset sprawdzany testem potwierdzającym.
    confirming: i32,
    mode: Mode,
    saved: Option<Saved>,
    card: String,
    driver: Option<u32>,
    error: Option<String>,
    /// Offset, przy którym urwał się poprzedni test, i offset sprzed testu.
    interrupted: Option<(i32, i32)>,
}

fn file() -> Option<std::path::PathBuf> {
    super::data_file("gpu-mem-scan.json")
}

fn driver_text(v: u32) -> String {
    format!("{}.{:02}", v / 100, v % 100)
}

/// „0” bez znaku, reszta ze znakiem.
fn signed(mhz: i32) -> String {
    if mhz == 0 { "0".to_owned() } else { format!("{mhz:+}") }
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(theme::muted())).wrap());
}

fn warn(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(theme::warn())).wrap());
}

impl MemTab {
    pub fn new(demo: bool) -> Self {
        let saved = if demo {
            Some(Saved { card: String::new(), driver: None, date: crate::bench::now_text(), progress: mem_scan::demo(Mode::Quick, Duration::ZERO, &Default::default(), |_| {}), confirmed: None })
        } else {
            file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok())
        };
        Self {
            demo,
            scan: Job::new(),
            confirm: Job::new(),
            confirming: 0,
            mode: Mode::Quick,
            saved,
            card: String::new(),
            driver: if demo { None } else { crate::sys_checks::nvidia_driver() },
            error: None,
            interrupted: if demo { None } else { mem_scan::interrupted() },
        }
    }

    pub fn running(&self) -> bool {
        self.scan.running || self.confirm.running
    }

    /// Prosi trwający test o koniec; zwraca offset do przywrócenia.
    pub fn abort(&mut self) -> Option<i32> {
        if !self.running() || self.demo {
            return None;
        }
        self.scan.cancel();
        self.confirm.cancel();
        mem_scan::interrupted().map(|(_, original)| original)
    }

    fn store(&mut self) {
        if self.demo {
            return;
        }
        if let (Some(path), Some(Ok(json))) = (file(), self.saved.as_ref().map(serde_json::to_string_pretty)) {
            if let Err(e) = std::fs::write(path, json) {
                self.error = Some(crate::trf!("nie udało się zapisać wyniku: {e}", "could not save the result: {e}"));
            }
        }
    }

    /// Odbiera wynik zakończonego testu (także gdy strona jest niewidoczna).
    pub fn poll(&mut self) {
        if self.scan.running {
            match self.scan.read().1 {
                Some(Ok(p)) if !p.steps.is_empty() => {
                    self.saved = Some(Saved { card: self.card.clone(), driver: self.driver, date: crate::bench::now_text(), progress: p, confirmed: None });
                    self.store();
                }
                Some(Err(e)) => self.error = Some(e),
                _ => {}
            }
        }
        if self.confirm.running {
            match self.confirm.read().1 {
                Some(Ok(p)) if p.passes > 0 => {
                    if let Some(s) = &mut self.saved {
                        s.confirmed = Some(Confirmed { offset_mhz: self.confirming, secs: p.secs, errors: p.errors });
                    }
                    self.store();
                }
                Some(Err(e)) => self.error = Some(e),
                _ => {}
            }
        }
    }

    /// `edit`: offset w suwaku (do karty trafia po „Zastosuj”); `lock`:
    /// „Przywróć fabryczne” go nie zmienia.
    pub fn ui(&mut self, ui: &mut egui::Ui, view: &View, edit: &mut i32, lock: &mut bool) -> Action {
        let mut action = Action::None;
        self.tiles(ui, view);
        ui.add_space(8.0);
        let Some((offset, max)) = view.offset else {
            warn(ui, tr("Sterownik tej karty nie pozwala zmieniać zegara pamięci.", "This card's driver does not allow changing the memory clock."));
            return action;
        };
        if let Some((at, original)) = self.interrupted {
            ui.horizontal_wrapped(|ui| {
                warn(
                    ui,
                    &crate::trf!(
                        "Poprzedni test urwał się przy {at:+} MHz. Jeśli komputer się wtedy zawiesił albo zrestartował, ten offset jest za wysoki.",
                        "The previous test broke off at {at:+} MHz. If the computer froze or restarted then, this offset is too high."
                    ),
                );
                if offset == at && at != original && ui.small_button(crate::trf!("Przywróć {original:+} MHz", "Restore {original:+} MHz")).clicked() {
                    action = Action::Set(original);
                    self.interrupted = None;
                    mem_scan::forget();
                }
                if ui.small_button("OK").clicked() {
                    self.interrupted = None;
                    mem_scan::forget();
                }
            });
            ui.add_space(6.0);
        }
        let running = self.running();
        ui.add_enabled_ui(!running, |ui| {
            ui.horizontal(|ui| {
                ui.label(tr("Offset", "Offset"));
                ui.spacing_mut().slider_width = (ui.available_width() - 130.0).clamp(120.0, 620.0);
                ui.add(egui::Slider::new(edit, view.min_mhz..=max).suffix(" MHz"))
                    .on_hover_text(tr("Zmiana trafia do karty po kliknięciu „Zastosuj” na dole.", "The change goes to the card after you click “Apply” at the bottom."));
            });
            ui.checkbox(lock, tr("Zablokuj offset pamięci: „Przywróć fabryczne” zeruje krzywą V/F i rdzeń, a pamięć zostawia", "Lock the memory offset: “Restore stock” resets the V/F curve and the core, and keeps the memory"))
                .on_hover_text(tr(
                    "Zostaje offset, na którym karta pracuje w chwili kliknięcia. Wczytanie i zastosowanie profilu nadal ustawia offset z profilu, a restart komputera lub sterownika zeruje wszystko. Przy zacięciach albo awariach wyłącz blokadę, żeby wrócić do pełnych ustawień fabrycznych.",
                    "The offset the card runs at when you click stays. Loading and applying a profile still sets the profile's offset, and restarting the computer or the driver clears everything. If you get hitches or crashes, turn the lock off to return to full stock settings.",
                ));
        });
        ui.add_space(6.0);
        self.controls(ui, view, offset, max);
        if let Some(e) = &self.error {
            warn(ui, e);
        }
        ui.add_space(8.0);

        let live = self.scan.running.then(|| self.scan.progress());
        let Some(p) = live.clone().or_else(|| self.saved.as_ref().map(|s| s.progress.clone())) else {
            note(ui, tr("Brak wyniku. Uruchom test, żeby zobaczyć wykres i tabelę.", "No result yet. Run the test to see the chart and the table."));
            return action;
        };
        if live.is_none() {
            self.age(ui, view);
            self.verdict(ui, view, &p, offset, &mut action);
            ui.add_space(8.0);
        }
        if p.steps.len() > 1 {
            theme::card(8, 12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                chart(ui, &p, offset);
            });
            ui.add_space(8.0);
        }
        theme::card(8, 12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            table(ui, &p, offset);
        });
        action
    }

    fn tiles(&self, ui: &mut egui::Ui, view: &View) {
        let none = || "-".to_owned();
        let last = self.saved.as_ref().map(|s| s.date.clone()).unwrap_or_else(none);
        let tiles = [
            (tr("Offset teraz", "Offset now"), view.offset.map_or_else(none, |(o, _)| format!("{} MHz", signed(o)))),
            (tr("Zegar teraz", "Clock now"), view.clock_mhz.map_or_else(none, |c| format!("{c:.0} MHz"))),
            (tr("Temperatura pamięci", "Memory temperature"), view.temp_c.map_or_else(none, |t| format!("{t:.0} °C"))),
            (tr("Ilość pamięci", "Memory size"), view.total_mb.map_or_else(none, |m| format!("{:.0} GB", m as f32 / 1024.0))),
            (tr("Ostatni test", "Last test"), last),
        ];
        ui.columns(tiles.len(), |cols| {
            for (ui, (label, value)) in cols.iter_mut().zip(tiles) {
                theme::card(8, 10).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(label).size(12.5).color(theme::muted()));
                    ui.label(RichText::new(value).size(16.0).strong());
                });
            }
        });
    }

    fn controls(&mut self, ui: &mut egui::Ui, view: &View, offset: i32, max: i32) {
        let running = self.running();
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!running, |ui| {
                for (mode, label) in [(Mode::Quick, tr("Szybki", "Quick")), (Mode::Thorough, tr("Dokładny", "Thorough"))] {
                    ui.selectable_value(&mut self.mode, mode, label).on_hover_text(match mode {
                        Mode::Quick => tr("Co 500 MHz do +2000, dalej co 250 MHz; 20 s szukania błędów na krok.", "Every 500 MHz up to +2000, then every 250 MHz; 20 s of error search per step."),
                        Mode::Thorough => tr("Co 250 MHz do +2000, dalej co 125 MHz; 60 s szukania błędów na krok.", "Every 250 MHz up to +2000, then every 125 MHz; 60 s of error search per step."),
                    });
                }
            });
            let steps = mem_scan::plan(max, offset, self.mode).len() as u64;
            let minutes = (steps * (self.mode.each().as_secs() + 8)).div_ceil(60);
            let free = view.blocked.is_none() && !vram::busy();
            if self.scan.buttons(ui, tr("Szukaj offsetu", "Find the offset"), free && !self.confirm.running) {
                self.error = None;
                self.interrupted = None;
                self.card = view.card.to_owned();
                let (mode, demo) = (self.mode, self.demo);
                self.scan.start(ui.ctx(), move |stop, progress| {
                    if demo {
                        Ok(mem_scan::demo(mode, Duration::from_millis(400), stop, |p| progress(p.clone())))
                    } else {
                        mem_scan::run(mode, stop, |p| progress(p.clone()))
                    }
                });
            }
            if self.scan.running {
                let p = self.scan.progress();
                if let Some(o) = p.testing {
                    ui.label(crate::trf!("{o:+} MHz, krok {} z najwyżej {}", "{o:+} MHz, step {} of at most {}", p.steps.len() + 1, p.planned));
                }
            } else {
                ui.label(RichText::new(crate::trf!("0 do {max:+} MHz, najwyżej ok. {minutes} min", "0 to {max:+} MHz, about {minutes} min at most")).color(theme::muted()));
            }
        });
        if let Some(why) = view.blocked {
            warn(ui, why);
        }
        note(
            ui,
            tr(
                "Zamknij grę i zapisz pracę: przy za wysokim offsecie obraz może na chwilę zniknąć, a komputer się zawiesić. Test kończy się po błędzie albo gdy pamięć zwalnia. Potem wraca offset sprzed testu.",
                "Close the game and save your work: at too high an offset the screen may go blank for a moment and the computer may freeze. The test ends on an error or when the memory slows down. The offset from before the test then returns.",
            ),
        );
    }

    /// Wynik z innej karty albo sterownika może już nie pasować.
    fn age(&self, ui: &mut egui::Ui, view: &View) {
        let Some(s) = &self.saved else { return };
        if self.demo {
            note(ui, tr("Wynik przykładowy (tryb demo).", "Sample result (demo mode)."));
        } else if s.card != view.card {
            warn(ui, &crate::trf!("Ten wynik pochodzi z innej karty: {}. Powtórz test.", "This result comes from another card: {}. Repeat the test.", s.card));
        } else if let (Some(then), Some(now)) = (s.driver, self.driver) {
            if then != now {
                warn(ui, &crate::trf!("Wynik ze sterownika {}, teraz jest {}. Warto powtórzyć test.", "Result from driver {}, now it is {}. Repeating the test is worthwhile.", driver_text(then), driver_text(now)));
            }
        }
    }

    fn verdict(&mut self, ui: &mut egui::Ui, view: &View, p: &Progress, offset: i32, action: &mut Action) {
        if p.stopped {
            warn(ui, tr("Test przerwany - zalecenie dotyczy tylko sprawdzonych offsetów.", "Test stopped - the recommendation covers only the offsets tested."));
        }
        if !p.stopped && p.original > 0 && p.steps.iter().all(|s| s.offset_mhz != p.original) {
            warn(
                ui,
                &crate::trf!(
                    "Offset sprzed testu ({:+} MHz) nie był sprawdzany, bo błąd pojawił się już przy niższym.",
                    "The offset from before the test ({:+} MHz) was not tested, because an error appeared at a lower one already.",
                    p.original
                ),
            );
        }
        let Some(r) = p.recommended else {
            warn(ui, tr("Brak zalecenia - żaden krok nie przeszedł bez błędów.", "No recommendation - no step passed without errors."));
            return;
        };
        ui.label(RichText::new(crate::trf!("Zalecany offset pamięci: {r:+} MHz", "Recommended memory offset: {r:+} MHz")).size(16.0).strong().color(theme::ok()));
        note(
            ui,
            tr(
                "Najniższy bez błędów, który daje przepustowość w granicach 0,5 % najlepszej. Wyżej rośnie tylko ryzyko. Brak błędów w teście to dobry znak, nie gwarancja.",
                "The lowest one without errors that gives bandwidth within 0.5 % of the best. Higher up only the risk grows. No errors in the test is a good sign, not a guarantee.",
            ),
        );
        let same_card = self.demo || self.saved.as_ref().is_some_and(|s| s.card == view.card);
        let free = same_card && view.blocked.is_none() && !vram::busy() && !self.running();
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if offset == r {
                ui.label(RichText::new(crate::trf!("Ustawione: {r:+} MHz", "Set: {r:+} MHz")).color(theme::ok()));
            } else if theme::icon_button(ui, Icon::Check, &crate::trf!("Ustaw {r:+} MHz", "Set {r:+} MHz"), free, true).clicked() {
                *action = Action::Set(r);
            }
            if self.confirm.buttons(ui, tr("Potwierdź testem 5 min", "Confirm with a 5 min test"), free) {
                self.error = None;
                self.confirming = r;
                let demo = self.demo;
                self.confirm.start(ui.ctx(), move |stop, progress| {
                    if demo {
                        return Ok(vram::Progress { passes: 1, secs: CONFIRM.as_secs_f32(), ..Default::default() });
                    }
                    mem_scan::confirm(r, CONFIRM, stop, |p| progress(p.clone()))
                });
            }
            if theme::icon_button(ui, Icon::Save, tr("Zapisz w profilu", "Save to a profile"), offset == r && !self.running(), false)
                .on_hover_text(tr("Najpierw ustaw offset, potem wybierz na dole numer profilu od 1 do 5.", "Set the offset first, then choose a profile number from 1 to 5 at the bottom."))
                .clicked()
            {
                *action = Action::Save;
            }
        });
        if self.confirm.running {
            let c = self.confirm.progress();
            note(ui, &crate::trf!("Sprawdzanie {:+} MHz: {:.0} z {} s, błędów: {}", "Checking {:+} MHz: {:.0} of {} s, errors: {}", self.confirming, c.secs, CONFIRM.as_secs(), c.errors));
        } else if let Some(c) = self.saved.as_ref().and_then(|s| s.confirmed.as_ref()) {
            if c.errors > 0 {
                warn(ui, &crate::trf!("Test potwierdzający {:+} MHz znalazł błędy ({}). Ustaw niższy offset z tabeli.", "The confirming test at {:+} MHz found errors ({}). Set a lower offset from the table.", c.offset_mhz, c.errors));
            } else {
                ui.label(RichText::new(crate::trf!("Potwierdzone: {:+} MHz bez błędów przez {:.0} s.", "Confirmed: {:+} MHz without errors for {:.0} s.", c.offset_mhz, c.secs)).color(theme::ok()));
            }
        }
    }
}

fn look(v: Verdict) -> (&'static str, egui::Color32) {
    match v {
        Verdict::Pass => ("PASS", theme::ok()),
        Verdict::NoGain => (tr("PASS, bez zysku", "PASS, no gain"), theme::muted()),
        Verdict::Slower => (tr("zwalnia", "slows down"), theme::warn()),
        Verdict::Errors => (tr("BŁĘDY", "ERRORS"), theme::hot()),
        Verdict::Failed => (tr("awaria", "failed"), theme::hot()),
    }
}

fn table(ui: &mut egui::Ui, p: &Progress, now: i32) {
    let base = p.steps.iter().find(|s| s.offset_mhz == 0 && s.bandwidth > 0.0).map(|s| s.bandwidth);
    let hot = p.steps.iter().any(|s| s.temp_c.is_some());
    egui::Grid::new("gpu_mem_steps").striped(true).num_columns(6 + hot as usize).spacing([30.0, 5.0]).show(ui, |ui| {
        let mut heads = vec![tr("Offset", "Offset"), tr("Zegar", "Clock"), tr("Przepustowość", "Bandwidth"), tr("Zysk", "Gain"), tr("Błędy", "Errors")];
        if hot {
            heads.push(tr("Temperatura", "Temperature"));
        }
        heads.push(tr("Wynik", "Result"));
        for h in heads {
            ui.label(RichText::new(h).color(theme::muted()));
        }
        ui.end_row();
        for s in &p.steps {
            let best = p.recommended == Some(s.offset_mhz);
            let ink = if best { theme::ok() } else { theme::text() };
            let cell = |ui: &mut egui::Ui, t: String| {
                let t = RichText::new(t).color(ink);
                ui.label(if best { t.strong() } else { t });
            };
            let mark = if s.offset_mhz == now { tr(" (teraz)", " (now)") } else { "" };
            cell(ui, format!("{} MHz{mark}", signed(s.offset_mhz)));
            cell(ui, s.clock_mhz.map_or("-".into(), |c| format!("{c:.0} MHz")));
            let ran = s.failed.is_none();
            cell(ui, if ran { format!("{:.0} GB/s", s.bandwidth) } else { "-".into() });
            cell(ui, match base {
                Some(b) if ran && s.offset_mhz != 0 => format!("{:+.1} %", (s.bandwidth / b - 1.0) * 100.0),
                _ => "-".into(),
            });
            cell(ui, if ran { s.errors.to_string() } else { "-".into() });
            if hot {
                cell(ui, s.temp_c.map_or("-".into(), |t| format!("{t:.0} °C")));
            }
            let (text, color) = look(mem_scan::verdict(p, s));
            let text = if best { crate::trf!("{text}, zalecany", "{text}, recommended") } else { text.to_owned() };
            let r = ui.label(RichText::new(text).strong().color(color));
            if let Some(e) = &s.failed {
                r.on_hover_text(e);
            }
            ui.end_row();
        }
        if let Some(o) = p.testing {
            ui.label(format!("{} MHz", signed(o)));
            ui.label(RichText::new(tr("sprawdzanie...", "testing...")).color(theme::muted()));
            ui.end_row();
        }
    });
}

/// Zakres osi: pełne dziesiątki z zapasem.
fn axis(values: impl Iterator<Item = f32>) -> (f32, f32) {
    let (lo, hi) = values.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let (lo, hi) = (((lo - 3.0) / 10.0).floor() * 10.0, ((hi + 3.0) / 10.0).ceil() * 10.0);
    (lo, hi.max(lo + 20.0))
}

fn chart(ui: &mut egui::Ui, p: &Progress, now: i32) {
    ui.label(RichText::new(tr("Przepustowość (GB/s) przy kolejnych offsetach", "Bandwidth (GB/s) at each offset")).size(12.5).color(theme::muted()));
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 180.0), Sense::hover());
    let steps: Vec<_> = p.steps.iter().filter(|s| s.failed.is_none()).collect();
    if steps.is_empty() || !ui.is_rect_visible(rect) {
        return;
    }
    let plot = egui::Rect::from_min_max(rect.min + vec2(44.0, 14.0), rect.max - vec2(24.0, 22.0));
    let (lo, hi) = axis(steps.iter().map(|s| s.bandwidth));
    let first = p.steps.first().map_or(0, |s| s.offset_mhz) as f32;
    let span = (p.steps.last().map_or(0, |s| s.offset_mhz) as f32 - first).max(1.0);
    let x = |o: i32| plot.left() + (o as f32 - first) / span * plot.width();
    let y = |v: f32| plot.bottom() - (v - lo) / (hi - lo) * plot.height();
    let paint = ui.painter();
    let small = FontId::proportional(11.5);
    for i in 0..3 {
        let v = lo + (hi - lo) * i as f32 / 2.0;
        paint.line_segment([pos2(plot.left(), y(v)), pos2(plot.right(), y(v))], Stroke::new(1.0_f32, theme::card_edge()));
        paint.text(pos2(plot.left() - 8.0, y(v)), Align2::RIGHT_CENTER, format!("{v:.0}"), small.clone(), theme::muted());
    }
    // Podpisy osi: bez nachodzenia na siebie, ostatni zawsze.
    let mut right = f32::MIN;
    let last = x(p.steps.last().map_or(0, |s| s.offset_mhz));
    for s in &p.steps {
        let at = x(s.offset_mhz);
        if at - right >= 52.0 && (at == last || last - at >= 52.0) {
            paint.text(pos2(at, plot.bottom() + 6.0), Align2::CENTER_TOP, signed(s.offset_mhz), small.clone(), theme::muted());
            right = at;
        }
    }
    if let Some(s) = steps.iter().find(|s| s.offset_mhz == now) {
        paint.extend(egui::Shape::dashed_line(&[pos2(x(now), plot.top()), pos2(x(now), plot.bottom())], Stroke::new(1.0_f32, theme::muted()), 4.0, 4.0));
        let below = y(s.bandwidth) < plot.center().y;
        let at = if below { plot.bottom() - 4.0 } else { plot.top() + 12.0 };
        // Przy lewej krawędzi napis nachodziłby na oś.
        let (shift, align) = if x(now) - plot.left() < 40.0 { (5.0, Align2::LEFT_BOTTOM) } else { (-5.0, Align2::RIGHT_BOTTOM) };
        paint.text(pos2(x(now) + shift, at), align, tr("teraz", "now"), small.clone(), theme::muted());
    }
    let points: Vec<Pos2> = steps.iter().map(|s| pos2(x(s.offset_mhz), y(s.bandwidth))).collect();
    paint.add(egui::Shape::line(points.clone(), Stroke::new(2.0_f32, theme::accent())));
    for (s, at) in steps.iter().zip(&points) {
        let best = p.recommended == Some(s.offset_mhz);
        let color = match mem_scan::verdict(p, s) {
            _ if best => theme::ok(),
            Verdict::Pass | Verdict::NoGain => theme::accent(),
            v => look(v).1,
        };
        paint.circle_filled(*at, if best { 6.5 } else { 4.0 }, color);
    }
    let Some(mouse) = response.hover_pos() else { return };
    let near = steps.iter().zip(&points).min_by(|a, b| (a.1.x - mouse.x).abs().total_cmp(&(b.1.x - mouse.x).abs()));
    if let Some((s, at)) = near {
        paint.circle_stroke(*at, 8.0, Stroke::new(1.5_f32, theme::text()));
        let text = format!("{} MHz: {:.1} GB/s, {}", signed(s.offset_mhz), s.bandwidth, look(mem_scan::verdict(p, s)).0);
        response.on_hover_text_at_pointer(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_result_round_trips() {
        let progress = mem_scan::demo(Mode::Quick, Duration::ZERO, &Default::default(), |_| {});
        let s = Saved { card: "RTX".into(), driver: Some(63505), date: "2026-12-28".into(), progress, confirmed: Some(Confirmed { offset_mhz: 1500, secs: 300.0, errors: 0 }) };
        let back: Saved = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        assert_eq!(driver_text(63505), "635.05");
    }

    /// Strona bez okna: rysuje, znajduje napis i klika w niego.
    struct Page {
        ctx: egui::Context,
        tab: MemTab,
        offset: i32,
        edit: i32,
        lock: bool,
        texts: Vec<(String, Pos2)>,
    }

    impl Page {
        fn new() -> Self {
            let ctx = egui::Context::default();
            theme::install_fonts(&ctx);
            let mut p = Self { ctx, tab: MemTab::new(true), offset: 0, edit: 0, lock: false, texts: Vec::new() };
            p.frame(Vec::new());
            p.frame(Vec::new());
            p
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Action {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1240.0, 1400.0))), events, ..Default::default() };
            let mut action = Action::None;
            self.tab.poll();
            let mut out = self.ctx.run_ui(input, |ui| {
                let view = View { card: "demo", offset: Some((self.offset, 2000)), min_mhz: -1000, clock_mhz: None, temp_c: None, total_mb: None, blocked: None };
                action = self.tab.ui(ui, &view, &mut self.edit, &mut self.lock);
            });
            out.textures_delta.clear();
            self.texts = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.0)),
                    _ => None,
                })
                .collect();
            action
        }

        fn find(&self, text: &str) -> Option<Pos2> {
            self.texts.iter().find(|(t, _)| t.contains(text)).map(|(_, at)| *at)
        }

        fn click(&mut self, text: &str) -> Action {
            let pos = self.find(text).unwrap_or_else(|| panic!("brak {text}: {:?}", self.texts));
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)])
        }

        fn wait(&mut self) {
            for _ in 0..500 {
                if !self.tab.running() {
                    self.frame(Vec::new());
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
                self.frame(Vec::new());
            }
            panic!("test się nie skończył");
        }
    }

    #[test]
    fn buttons_run_the_scan_and_use_its_result() {
        let mut p = Page::new();
        p.tab.saved = None;
        p.frame(Vec::new());
        p.click(tr("Zablokuj offset", "Lock the memory"));
        assert!(p.lock);
        assert!(p.find(tr("Zalecany offset", "Recommended memory")).is_none());

        p.click(tr("Szukaj offsetu", "Find the offset"));
        assert!(p.tab.scan.running);
        p.frame(Vec::new());
        // W trakcie testu: postęp i przerwanie, bez ustawiania wyniku.
        assert!(p.find(tr("Przerwij", "Stop")).is_some());
        assert!(p.find(tr("Ustaw +", "Set +")).is_none());
        p.wait();
        assert_eq!(p.tab.saved.as_ref().unwrap().progress.recommended, Some(1500));

        // Zapis w profilu dopiero po ustawieniu.
        assert!(matches!(p.click(tr("Zapisz w profilu", "Save to a profile")), Action::None));
        assert!(matches!(p.click(tr("Ustaw +1500", "Set +1500")), Action::Set(1500)));
        p.offset = 1500;
        p.frame(Vec::new());
        assert!(matches!(p.click(tr("Zapisz w profilu", "Save to a profile")), Action::Save));

        p.click(tr("Potwierdź testem", "Confirm with"));
        p.wait();
        assert_eq!(p.tab.saved.as_ref().unwrap().confirmed.as_ref().unwrap().offset_mhz, 1500);
        assert!(p.find(tr("Potwierdzone", "Confirmed")).is_some());
    }

    #[test]
    fn stopping_keeps_what_was_measured() {
        let mut p = Page::new();
        p.click(tr("Szukaj offsetu", "Find the offset"));
        std::thread::sleep(Duration::from_millis(600));
        p.frame(Vec::new());
        p.click(tr("Przerwij", "Stop"));
        p.wait();
        let done = &p.tab.saved.as_ref().unwrap().progress;
        assert!(done.stopped && !done.steps.is_empty() && done.steps.len() < done.planned);
        assert!(p.find(tr("Test przerwany", "Test stopped")).is_some());
    }

    #[test]
    fn axis_has_room_around_the_values() {
        assert_eq!(axis([598.0, 687.0].into_iter()), (590.0, 690.0));
        assert_eq!(axis([600.0, 600.0].into_iter()), (590.0, 610.0));
    }
}
