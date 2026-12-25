//! Zakładka BENCH ("Tune Mark"): test wydajności procesora, test karty
//! graficznej (osobny program pobierany na żądanie - `tunemark`) oraz osobne
//! historie wyników.
//!
//! Układ: baner, pod nim dwa wiersze po dwie karty o równej szerokości -
//! testy (procesor | karta) i historie (procesor | karta). Przy wąskim oknie
//! karty idą jedna pod drugą.

use std::time::Duration;

use eframe::egui::{self, vec2, Color32, CornerRadius, RichText, Sense};

use crate::bench::{self, Phase, Record};
use crate::tunemark::{self, TuneMark};
use crate::i18n::tr;
use crate::icons::Icon;
use crate::theme::{self, accent, muted, warn};

/// Ile wyników trzyma każda historia.
const HISTORY: usize = 10;
/// Wysokość kart w wierszu (równe karty obok siebie).
const ROW1_H: f32 = 300.0;
const ROW2_H: f32 = 260.0;
/// Odstęp między kartami i wewnętrzny margines karty.
const GAP: f32 = 18.0;
const PAD: f32 = 16.0;
/// Baner zakładki (`assets/bench-banner.rgba`, grafika autora programu).
const BANNER_SIZE: [usize; 2] = [1496, 181];
const BANNER_MAX_H: f32 = 181.0;

pub struct BenchTab {
    bench: bench::Bench,
    gpu: TuneMark,
    /// Wynik już zapisany do historii (żeby nie dopisywać co klatkę).
    saved: bool,
    gpu_saved: bool,
    cpu: crate::cpu::CpuInfo,
    banner: Option<egui::TextureHandle>,
}

pub struct Histories<'a> {
    pub cpu: &'a mut Vec<Record>,
    pub gpu: &'a mut Vec<tunemark::Record>,
}

impl BenchTab {
    pub fn new() -> Self {
        Self {
            bench: bench::Bench::new(),
            gpu: TuneMark::new(),
            saved: true,
            gpu_saved: true,
            cpu: crate::cpu::cpu_info(),
            banner: None,
        }
    }

    /// Co sekundę z `App::logic`: odczyty procesora i karty.
    pub fn observe(&mut self, temp: Option<f32>, watts: Option<f32>, gpu_temp: Option<f32>, gpu_watts: Option<f32>) {
        self.bench.observe(temp, watts);
        self.gpu.observe(gpu_temp, gpu_watts);
    }

    /// Baner na całą szerokość, z zachowaniem proporcji i zaokrąglonymi rogami.
    fn banner(&mut self, ui: &mut egui::Ui) {
        let texture = self.banner.get_or_insert_with(|| {
            ui.ctx().load_texture(
                "bench-banner",
                egui::ColorImage::from_rgba_unmultiplied(BANNER_SIZE, include_bytes!("../assets/bench-banner.rgba")),
                egui::TextureOptions::LINEAR,
            )
        });
        let aspect = BANNER_SIZE[0] as f32 / BANNER_SIZE[1] as f32;
        let width = ui.available_width();
        let height = (width / aspect).min(BANNER_MAX_H);
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        // Szersze okno niż grafika: środek banera, przycięty z góry i z dołu.
        let shown = (height * aspect / width).min(1.0);
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, (1.0 - shown) / 2.0), egui::pos2(1.0, (1.0 + shown) / 2.0));
        egui::Image::new((texture.id(), rect.size()))
            .uv(uv)
            .corner_radius(CornerRadius::same(10))
            .paint_at(ui, rect);
        ui.painter().rect_stroke(rect, CornerRadius::same(10), egui::Stroke::new(1.0, theme::card_edge()), egui::StrokeKind::Inside);
    }

    /// Zwraca `true`, gdy zmieniła się historia (do zapisania ustawień).
    pub fn ui(&mut self, ui: &mut egui::Ui, h: Histories) -> bool {
        let state = self.bench.state();
        let gstate = self.gpu.state();
        let mut changed = false;
        if state.running() || gstate.busy() {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        // Zakończony test procesora trafia do historii (raz).
        if let (Phase::BenchDone, Some(s), Some(m), false) = (
            &state.phase,
            state.scores.single,
            state.scores.multi,
            self.saved,
        ) {
            h.cpu.insert(
                0,
                Record {
                    when: bench::now_text(),
                    single: s,
                    multi: m,
                    threads: state.threads,
                    temp_max: state.max_temp,
                    whea: state.whea.clone(),
                    plan: state.plan.clone(),
                },
            );
            h.cpu.truncate(HISTORY);
            self.saved = true;
            changed = true;
        }
        // Zakończony test karty trafia do historii (raz).
        if let (tunemark::Phase::Done, Some(r), false) = (&gstate.phase, &gstate.result, self.gpu_saved) {
            h.gpu.insert(
                0,
                tunemark::Record {
                    when: bench::now_text(),
                    gpu: r.gpu.clone().unwrap_or_else(|| crate::hw_names::gpu_label().unwrap_or_default().to_owned()),
                    version: r.benchmark.clone().or(gstate.version.clone()).unwrap_or_default(),
                    score: r.score,
                    avg_fps: r.fps_avg,
                    low1_fps: r.fps_low_1,
                    ray_tracing: r.ray_tracing,
                    ray_tracing_supported: r.ray_tracing_supported,
                    temp_max: gstate.temp_max,
                    watts_avg: gstate.watts_avg(),
                    whea: gstate.whea.clone(),
                },
            );
            h.gpu.truncate(HISTORY);
            self.gpu_saved = true;
            changed = true;
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.banner(ui);
                ui.add_space(GAP);

                let full = ui.available_width();
                let two = full >= 980.0;
                // Szerokość treści karty (bez marginesów i obwódki).
                let w = if two { (full - GAP) / 2.0 } else { full } - 2.0 * PAD - 4.0;
                if two {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        ui.vertical(|ui| self.cpu_card(ui, &state, w, ROW1_H));
                        ui.vertical(|ui| self.gpu_card(ui, &gstate, w, ROW1_H));
                    });
                    ui.add_space(GAP);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        ui.vertical(|ui| changed |= cpu_history(ui, h.cpu, w, ROW2_H));
                        ui.vertical(|ui| changed |= gpu_history(ui, h.gpu, w, ROW2_H));
                    });
                } else {
                    self.cpu_card(ui, &state, w, 0.0);
                    ui.add_space(GAP);
                    self.gpu_card(ui, &gstate, w, 0.0);
                    ui.add_space(GAP);
                    changed |= cpu_history(ui, h.cpu, w, 0.0);
                    ui.add_space(GAP);
                    changed |= gpu_history(ui, h.gpu, w, 0.0);
                }
            });

        changed
    }

    fn cpu_card(&mut self, ui: &mut egui::Ui, state: &bench::State, w: f32, h: f32) {
        theme::card(10, PAD as i8).show(ui, |ui| {
            ui.set_width(w);
            ui.set_min_height(h);
            card_header(
                ui,
                Icon::Cpu,
                "CPU Benchmark",
                &crate::trf!(
                    "{} - {} wątków{}. Po 10 s na jednym wątku (rdzenie P) i na wszystkich wątkach. Skala własna: porównuj wyniki na tym komputerze, np. przed i po zmianie ustawień procesora.",
                    "{} - {} threads{}. 10 s on one thread (P-cores) and on all threads. Own scale: compare results on this PC, e.g. before and after changing CPU settings.",
                    self.cpu.name,
                    bench::threads(),
                    if self.cpu.hybrid { tr(", rdzenie P + E", ", P + E cores") } else { "" }
                ),
            );
            // Postęp obu części: jeden wątek to pierwsza połowa paska.
            let progress = match state.phase {
                Phase::Bench { multi: false, progress } => progress / 2.0,
                Phase::Bench { multi: true, progress } => 0.5 + progress / 2.0,
                Phase::BenchDone => 1.0,
                Phase::Idle => 0.0,
            };
            progress_bar(ui, w, progress);
            let status = match state.phase {
                Phase::Idle => tr("Gotowy.", "Ready."),
                Phase::Bench { multi: false, .. } => tr("Test trwa - jeden wątek. Nie używaj komputera w trakcie testu.", "Running - single thread. Don't use the PC during the test."),
                Phase::Bench { multi: true, .. } => tr("Test trwa - wszystkie wątki. Nie używaj komputera w trakcie testu.", "Running - all threads. Don't use the PC during the test."),
                Phase::BenchDone => tr("Zakończony.", "Finished."),
            };
            ui.label(RichText::new(status).size(12.0).color(if state.running() { warn() } else { muted() }));
            whea_warning(ui, state.whea.as_deref());
            ui.add_space(8.0);

            let score = |v: Option<f64>| v.map_or("-".to_owned(), |v| format!("{v:.0}"));
            let reading = |v: Option<f32>, unit: &str| v.map_or("-".to_owned(), |v| format!("{v:.0} {unit}"));
            tiles(
                ui,
                w,
                &[
                    (tr("Wynik (Single)", "Score (Single)"), score(state.scores.single), theme::text()),
                    (tr("Wynik (Multi)", "Score (Multi)"), score(state.scores.multi), theme::text()),
                    (tr("Maks. temp.", "Max temp."), reading(state.max_temp, "°C"), theme::text()),
                    (tr("Maks. moc", "Max power"), reading(state.max_watts, "W"), theme::text()),
                ],
            );
            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                if state.running() {
                    if theme::primary_button(ui, None, tr("Zatrzymaj", "Stop"), true).clicked() {
                        self.bench.stop();
                    }
                } else if theme::primary_button(ui, Some(Icon::Bench), tr("Uruchom test CPU", "Run CPU test"), !self.gpu.state().busy()).clicked() {
                    self.saved = false;
                    let ctx = ui.ctx().clone();
                    self.bench.start_bench(move || ctx.request_repaint());
                }
            });
        });
    }

    fn gpu_card(&mut self, ui: &mut egui::Ui, s: &tunemark::State, w: f32, h: f32) {
        use tunemark::Phase as P;
        theme::card(10, PAD as i8).show(ui, |ui| {
            ui.set_width(w);
            ui.set_min_height(h);
            card_header(
                ui,
                Icon::Gpu,
                "GPU Benchmark",
                &match &s.version {
                    Some(v) => crate::trf!(
                        "Tune Mark {v} - test karty graficznej w osobnym oknie (Unreal Engine 5). W trakcie testu program zbiera temperaturę i pobór mocy karty. Wyników z ray tracingiem (RT) i bez nie wolno porównywać.",
                        "Tune Mark {v} - a graphics card test in its own window (Unreal Engine 5). During the test the program records the card's temperature and power draw. Results with ray tracing (RT) and without it must not be compared."
                    ),
                    None => tr(
                        "Test karty graficznej w osobnym oknie (Unreal Engine 5). Nie jest dołączony do programu - pobierz go, żeby uruchomić (około 8 GB; na czas instalacji potrzeba około 16 GB wolnego miejsca).",
                        "A graphics card test in its own window (Unreal Engine 5). It is not bundled with the program - download it to run it (about 8 GB; about 16 GB of free space is needed while it installs).",
                    )
                    .to_owned(),
                },
            );
            progress_bar(ui, w, s.progress());
            let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
            let status = match &s.phase {
                P::Missing => tr("Test nie jest pobrany.", "The benchmark is not downloaded.").to_owned(),
                P::Fetching => tr("Sprawdzanie dostępnej wersji...", "Checking the available version...").to_owned(),
                P::Downloading { part, parts, done, total } if *total > 0 => crate::trf!(
                    "Pobieranie części {part} z {parts}: {:.1} z {:.1} GB",
                    "Downloading part {part} of {parts}: {:.1} of {:.1} GB",
                    gb(*done),
                    gb(*total)
                ),
                P::Downloading { part, parts, done, .. } => crate::trf!("Pobieranie części {part} z {parts}: {:.1} GB", "Downloading part {part} of {parts}: {:.1} GB", gb(*done)),
                P::Verifying => tr("Sprawdzanie sumy kontrolnej pobranej części...", "Verifying the downloaded part's checksum...").to_owned(),
                P::Unpacking { done, total } if *total > 0 => crate::trf!("Rozpakowywanie: {:.1} z {:.1} GB", "Unpacking: {:.1} of {:.1} GB", gb(*done), gb(*total)),
                P::Unpacking { .. } => tr("Rozpakowywanie...", "Unpacking...").to_owned(),
                P::Ready => tr("Gotowy.", "Ready.").to_owned(),
                P::Running if s.warmup => tr(
                    "Przebieg rozgrzewkowy (nie liczy się): po zmianie sterownika, Windows albo testu shadery kompilują się od nowa i zaniżają wynik. Właściwy test ruszy zaraz po nim.",
                    "Warm-up run (not counted): after a driver, Windows or benchmark change the shaders compile anew and lower the score. The real test starts right after it.",
                )
                .to_owned(),
                P::Running => tr("Test trwa w osobnym oknie. Nie używaj komputera w trakcie testu.", "The test is running in its own window. Don't use the PC during the test.").to_owned(),
                P::Done => match s.result.as_ref() {
                    Some(r) => crate::trf!("Zakończony. {}", "Finished. {}", tunemark::Mode::of(r.ray_tracing, r.ray_tracing_supported).describe()),
                    None => tr("Zakończony.", "Finished.").to_owned(),
                },
                P::Failed(e) => crate::trf!("Błąd: {e}", "Error: {e}"),
            };
            let color = match s.phase {
                P::Failed(_) => theme::hot(),
                P::Running => warn(),
                _ => muted(),
            };
            ui.label(RichText::new(status).size(12.0).color(color));
            if !s.busy() {
                whea_warning(ui, s.whea.as_deref());
            }
            ui.add_space(8.0);

            let number = |v: Option<f64>, decimals: usize| v.map_or("-".to_owned(), |v| format!("{v:.decimals$}"));
            let reading = |v: Option<f32>, unit: &str| v.map_or("-".to_owned(), |v| format!("{v:.0} {unit}"));
            let r = s.result.as_ref();
            tiles(
                ui,
                w,
                &[
                    (tr("Wynik (Score)", "Score"), number(r.map(|r| r.score), 0), theme::text()),
                    (tr("Tryb", "Mode"), r.map_or("-", |r| tunemark::Mode::of(r.ray_tracing, r.ray_tracing_supported).short()).to_owned(), theme::text()),
                    (tr("Średnie FPS", "Average FPS"), number(r.and_then(|r| r.fps_avg), 1), theme::text()),
                    (tr("Maks. temp.", "Max temp."), reading(s.temp_max, "°C"), theme::text()),
                    (tr("Pobór mocy", "Power draw"), reading(s.watts_avg(), "W"), theme::text()),
                ],
            );
            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                let ctx = ui.ctx().clone();
                if s.busy() {
                    let label = if s.running() { tr("Zamknij test", "Close the test") } else { tr("Przerwij pobieranie", "Cancel the download") };
                    if theme::primary_button(ui, None, label, true).clicked() {
                        self.gpu.stop();
                    }
                } else if s.installed() {
                    let cpu_busy = self.bench.state().running();
                    if theme::primary_button(ui, Some(Icon::Bench), tr("Uruchom test GPU", "Run GPU test"), !cpu_busy).clicked() {
                        self.gpu_saved = false;
                        self.gpu.run(move || ctx.request_repaint());
                    }
                    // Nowsza wersja testu w wydaniach: pobranie zastępuje zainstalowaną.
                    let wake = ui.ctx().clone();
                    self.gpu.check_latest(move || wake.request_repaint());
                    if let Some(v) = self.gpu.update_available() {
                        ui.add_space(6.0);
                        let wake = ui.ctx().clone();
                        if ui
                            .button(crate::trf!("Aktualizuj Tune Mark do {v}", "Update Tune Mark to {v}"))
                            .on_hover_text(tr(
                                "Pobiera nową wersję testu (około 8 GB; na czas instalacji potrzeba około 16 GB wolnego miejsca) i zastępuje nią zainstalowaną. Wyniki zapisane w historii zostają.",
                                "Downloads the new benchmark version (about 8 GB; about 16 GB of free space is needed while it installs) and replaces the installed one. Results saved in the history stay.",
                            ))
                            .clicked()
                        {
                            self.gpu.download(move || wake.request_repaint());
                        }
                    }
                } else if theme::primary_button(ui, Some(Icon::Download), tr("Pobierz test GPU", "Download GPU test"), true).clicked() {
                    self.gpu.download(move || ctx.request_repaint());
                }
            });
        });
    }
}

/// Ostrzeżenie o błędach sprzętowych (WHEA) zapisanych w trakcie testu.
fn whea_warning(ui: &mut egui::Ui, whea: Option<&str>) {
    if let Some(w) = whea {
        ui.label(
            RichText::new(crate::trf!(
                "⚠ W trakcie testu Windows zapisał błąd sprzętowy (WHEA): {w}. Sprzęt pracował na granicy stabilności - wynik jest niewiarygodny, sprawdź ustawienia podkręcenia i undervoltu.",
                "⚠ Windows logged a hardware error (WHEA) during the test: {w}. The hardware ran at the edge of stability - the result is unreliable; check the overclock and undervolt settings."
            ))
            .size(12.0)
            .color(theme::hot()),
        );
    }
}

/// Wynik w historii z ostrzeżeniem, gdy w trakcie testu był błąd WHEA.
fn score_cell(ui: &mut egui::Ui, text: RichText, whea: Option<&str>) {
    match whea {
        Some(w) => {
            ui.label(text.color(theme::hot()).strikethrough()).on_hover_text(crate::trf!(
                "W trakcie testu Windows zapisał błąd sprzętowy (WHEA): {w}. Wynik niewiarygodny.",
                "Windows logged a hardware error (WHEA) during the test: {w}. The result is unreliable."
            ));
        }
        None => {
            ui.label(text);
        }
    }
}

fn note(ui: &mut egui::Ui, text: &str) {
    if !text.is_empty() {
        ui.label(RichText::new(text).size(12.0).color(muted()));
    }
}


/// Odczyty w równych kolumnach na całą szerokość karty.
fn stats_row(ui: &mut egui::Ui, w: f32, items: &[(&str, String, Color32)]) {
    let col = w / items.len() as f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (title, value, color) in items {
            ui.allocate_ui_with_layout(
                vec2(col, 44.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(col);
                    ui.label(RichText::new(*title).size(11.5).color(muted()));
                    ui.label(RichText::new(value).size(19.0).strong().color(*color));
                },
            );
        }
    });
}


/// Nagłówek karty testu: duża ikona, tytuł kursywą i opis.
fn card_header(ui: &mut egui::Ui, icon: Icon, title: &str, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        crate::icons::show(ui, icon, 46.0, theme::glow());
        ui.vertical(|ui| {
            ui.label(RichText::new(title).size(24.0).strong().italics().color(theme::text()));
            ui.label(RichText::new(text).size(12.0).color(muted()));
        });
    });
    ui.add_space(10.0);
}

fn progress_bar(ui: &mut egui::Ui, w: f32, progress: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(w, 10.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), theme::track());
    if progress > 0.0 {
        let mut fill = rect;
        fill.set_width(rect.width() * progress.clamp(0.0, 1.0));
        ui.painter().rect_filled(fill, CornerRadius::same(4), accent());
    }
    ui.add_space(4.0);
}

/// Wyniki w ramce, w równych kolumnach.
fn tiles(ui: &mut egui::Ui, w: f32, items: &[(&str, String, Color32)]) {
    egui::Frame::NONE
        .stroke(egui::Stroke::new(1.0, theme::card_edge()))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 10))
        .show(ui, |ui| stats_row(ui, w - 22.0, items));
}

/// Nagłówek karty historii z przyciskiem czyszczenia; zwraca `true` po kliknięciu.
fn history_header(ui: &mut egui::Ui, title: &str, empty: bool) -> bool {
    let mut clear = false;
    ui.horizontal(|ui| {
        theme::subheading(ui, Icon::Sensors, title);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            clear = !empty && ui.button(tr("Wyczyść", "Clear")).clicked();
        });
    });
    ui.add_space(4.0);
    clear
}

fn column_titles(ui: &mut egui::Ui, titles: &[&str]) {
    for t in titles {
        ui.label(RichText::new(*t).size(11.5).color(muted()));
    }
    ui.end_row();
}

/// Historia wyników procesora; zwraca `true`, gdy wyczyszczono.
fn cpu_history(ui: &mut egui::Ui, list: &mut Vec<Record>, w: f32, min_h: f32) -> bool {
    let mut cleared = false;
    theme::card(10, PAD as i8).show(ui, |ui| {
        ui.set_width(w);
        ui.set_min_height(min_h);
        if history_header(ui, tr("Historia wyników - CPU", "Result history - CPU"), list.is_empty()) {
            list.clear();
            cleared = true;
        }
        if list.is_empty() {
            note(ui, tr("Brak wyników.", "No results yet."));
            return;
        }
        // Wyniki z błędem sprzętowym (WHEA) nie są brane pod uwagę jako najlepsze.
        // Najlepszy wynik osobno dla każdego planu zasilania - plan potrafi
        // zmienić wynik jednego wątku o kilkadziesiąt procent.
        let best = |plan: &Option<String>, score: fn(&Record) -> f64| list.iter().filter(|r| r.whea.is_none() && r.plan == *plan).map(score).fold(0.0, f64::max);
        egui::ScrollArea::vertical().id_salt("bench_cpu_history_scroll").max_height((min_h - 60.0).max(160.0)).show(ui, |ui| {
            egui::Grid::new("bench_cpu_history").num_columns(5).spacing([28.0, 5.0]).striped(true).show(ui, |ui| {
                column_titles(ui, &[tr("Data", "Date"), tr("Wynik (Single)", "Score (Single)"), tr("Wynik (Multi)", "Score (Multi)"), tr("Maks. temp.", "Max temp."), tr("Plan zasilania", "Power plan")]);
                for r in list.iter() {
                    ui.label(RichText::new(&r.when).size(12.5));
                    score_cell(ui, best_mark(r.single, best(&r.plan, |r| r.single)), r.whea.as_deref());
                    score_cell(ui, best_mark(r.multi, best(&r.plan, |r| r.multi)), r.whea.as_deref());
                    ui.label(RichText::new(r.temp_max.map_or("-".to_owned(), |t| format!("{t:.0} °C"))).size(12.5));
                    ui.label(RichText::new(r.plan.as_deref().unwrap_or("-")).size(12.5))
                        .on_hover_text(tr("Porównuj tylko wyniki z tego samego planu zasilania.", "Compare only results from the same power plan."));
                    ui.end_row();
                }
            });
        });
    });
    cleared
}

/// Historia wyników karty; zwraca `true`, gdy wyczyszczono.
fn gpu_history(ui: &mut egui::Ui, list: &mut Vec<tunemark::Record>, w: f32, min_h: f32) -> bool {
    let mut cleared = false;
    theme::card(10, PAD as i8).show(ui, |ui| {
        ui.set_width(w);
        ui.set_min_height(min_h);
        if history_header(ui, tr("Historia wyników - GPU", "Result history - GPU"), list.is_empty()) {
            list.clear();
            cleared = true;
        }
        if list.is_empty() {
            note(ui, tr("Brak wyników.", "No results yet."));
            return;
        }
        // Najlepszy wynik osobno dla każdego trybu - wyników z ray tracingiem
        // i bez nie wolno porównywać.
        let best = |mode: tunemark::Mode| list.iter().filter(|o| o.mode().comparable(mode) && o.whea.is_none()).map(|o| o.score).fold(0.0, f64::max);
        egui::ScrollArea::vertical().id_salt("bench_gpu_history_scroll").max_height((min_h - 60.0).max(160.0)).show(ui, |ui| {
            egui::Grid::new("bench_gpu_history").num_columns(6).spacing([22.0, 5.0]).striped(true).show(ui, |ui| {
                column_titles(ui, &[tr("Data", "Date"), tr("Wynik (Score)", "Score"), tr("Tryb", "Mode"), tr("Średnie FPS", "Average FPS"), tr("Maks. temp.", "Max temp."), tr("Moc", "Power")]);
                for r in list.iter() {
                    let mode = r.mode();
                    ui.label(RichText::new(&r.when).size(12.5)).on_hover_text(format!("{} - Tune Mark {}", r.gpu, r.version));
                    // Bez trybu (nie powinno się zdarzyć od Tune Mark 1.1) - bez porównania.
                    let mark = if mode == tunemark::Mode::Unknown { f64::INFINITY } else { best(mode) };
                    score_cell(ui, best_mark(r.score, mark), r.whea.as_deref());
                    ui.label(RichText::new(mode.short()).size(12.5)).on_hover_text(mode.describe());
                    ui.label(RichText::new(r.avg_fps.map_or("-".to_owned(), |v| format!("{v:.1}"))).size(12.5));
                    ui.label(RichText::new(r.temp_max.map_or("-".to_owned(), |t| format!("{t:.0} °C"))).size(12.5));
                    ui.label(RichText::new(r.watts_avg.map_or("-".to_owned(), |v| format!("{v:.0} W"))).size(12.5));
                    ui.end_row();
                }
            });
        });
    });
    cleared
}

fn best_mark(v: f64, best: f64) -> RichText {
    RichText::new(format!("{v:.0}"))
        .size(12.5)
        .color(if v >= best {
            theme::ok()
        } else {
            theme::text()
        })
}
