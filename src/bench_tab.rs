//! Zakładka BENCH ("Tune Mark"): test wydajności procesora, test
//! stabilności karty graficznej (2 min, okno z wynikiem i wykresami) oraz
//! osobne historie wyników.
//!
//! Układ: baner, pod nim dwa wiersze po dwie karty o równej szerokości -
//! testy (procesor | karta) i historie (procesor | karta). Przy wąskim oknie
//! karty idą jedna pod drugą.

use std::time::Duration;

use eframe::egui::{self, vec2, Color32, CornerRadius, RichText, Sense};

use crate::bench::{self, Phase, Record};
use crate::gpu_bench::{self, GpuBench};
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
    gpu: GpuBench,
    /// Wynik już zapisany do historii (żeby nie dopisywać co klatkę).
    saved: bool,
    gpu_saved: bool,
    /// Okno z wynikiem testu karty (stan z chwili zakończenia).
    popup: Option<gpu_bench::State>,
    /// Wynik ostatniego testu jest pierwszy w historii - porównania z najlepszym
    /// pomijają go (inaczej test porównywałby się sam ze sobą).
    just_saved: bool,
    cpu: crate::cpu::CpuInfo,
    banner: Option<egui::TextureHandle>,
}

pub struct Histories<'a> {
    pub cpu: &'a mut Vec<Record>,
    pub gpu: &'a mut Vec<gpu_bench::Record>,
}

impl BenchTab {
    pub fn new() -> Self {
        Self {
            bench: bench::Bench::new(),
            gpu: GpuBench::new(),
            saved: true,
            gpu_saved: true,
            popup: None,
            just_saved: false,
            cpu: crate::cpu::cpu_info(),
            banner: None,
        }
    }

    /// Co sekundę z `App::logic`: odczyty procesora i karty.
    pub fn observe(
        &mut self,
        temp: Option<f32>,
        watts: Option<f32>,
        gpu: gpu_bench::Sample,
        gpu_limit: Option<&str>,
    ) {
        self.bench.observe(temp, watts);
        self.gpu.observe(gpu, gpu_limit);
    }

    /// Start testu karty (argument `--bench-gpu`).
    pub fn start_gpu(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.gpu_saved = false;
        self.popup = None;
        self.just_saved = false;
        self.gpu.start(wake);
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
        if state.running() || gstate.running() {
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
                },
            );
            h.cpu.truncate(HISTORY);
            self.saved = true;
            changed = true;
        }
        // Zakończony test karty: historia (tylko pełne 2 min) i okno z wynikiem.
        // Przy resecie sterownika (TDR) okno też się pokazuje - to wynik testu.
        if !self.gpu_saved
            && matches!(
                gstate.phase,
                gpu_bench::Phase::Done(_) | gpu_bench::Phase::Failed(_)
            )
        {
            self.gpu_saved = true;
            if gstate.phase == gpu_bench::Phase::Done(true) {
                if let Some(r) = gpu_record(&gstate) {
                    h.gpu.insert(0, r);
                    self.just_saved = true;
                    h.gpu.truncate(HISTORY);
                    changed = true;
                }
            }
            self.popup = Some(gstate.clone());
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
                let best = best_gflops(&h.gpu[usize::from(self.just_saved).min(h.gpu.len())..]);
                if two {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        ui.vertical(|ui| self.cpu_card(ui, &state, w, ROW1_H));
                        ui.vertical(|ui| self.gpu_card(ui, &gstate, best, w, ROW1_H));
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
                    self.gpu_card(ui, &gstate, best, w, 0.0);
                    ui.add_space(GAP);
                    changed |= cpu_history(ui, h.cpu, w, 0.0);
                    ui.add_space(GAP);
                    changed |= gpu_history(ui, h.gpu, w, 0.0);
                }
            });

        let skip = usize::from(self.just_saved).min(h.gpu.len());
        self.popup_ui(ui.ctx(), best_gpu(&h.gpu[skip..]));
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
                } else if theme::primary_button(ui, Some(Icon::Bench), tr("Uruchom test CPU", "Run CPU test"), !self.gpu.state().running()).clicked() {
                    self.saved = false;
                    let ctx = ui.ctx().clone();
                    self.bench.start_bench(move || ctx.request_repaint());
                }
            });
        });
    }

    fn gpu_card(&mut self, ui: &mut egui::Ui, s: &gpu_bench::State, best: f64, w: f32, h: f32) {
        theme::card(10, PAD as i8).show(ui, |ui| {
            ui.set_width(w);
            ui.set_min_height(h);
            let adapter = if s.adapter.is_empty() { String::new() } else { format!("{} - ", s.adapter) };
            card_header(
                ui,
                Icon::Gpu,
                "GPU Benchmark",
                &crate::trf!(
                    "{}2 minuty pełnego obciążenia: obliczenia FP32 na całym rdzeniu i zapis/odczyt 512 MB pamięci. Każdy wynik jest sprawdzany - błąd oznacza niestabilne zegary. Po teście pokaże się okno z wynikiem i wykresami.",
                    "{}2 minutes of full load: FP32 math on the whole GPU and 512 MB memory write/read. Every result is verified - an error means unstable clocks. A window with the result and charts opens after the test.",
                    adapter
                ),
            );
            let progress = if s.started.is_some() {
                (s.elapsed().as_secs_f32() / gpu_bench::TEST_TIME.as_secs_f32()).min(1.0)
            } else {
                0.0
            };
            progress_bar(ui, w, progress);
            let status = match &s.phase {
                gpu_bench::Phase::Idle => tr("Gotowy.", "Ready.").to_owned(),
                gpu_bench::Phase::Starting => tr("Przygotowanie (shadery, dobór obciążenia)...", "Preparing (shaders, load tuning)...").to_owned(),
                gpu_bench::Phase::Running => {
                    let left = gpu_bench::TEST_TIME.saturating_sub(s.elapsed()).as_secs();
                    crate::trf!("Test trwa - zostało {left} s", "Running - {left} s left")
                }
                gpu_bench::Phase::Done(true) => match s.gflops.filter(|_| best > 0.0) {
                    Some(g) => crate::trf!("Zakończony: {:+.1}% od najlepszego wyniku.", "Finished: {:+.1}% vs the best result.", (g / best - 1.0) * 100.0),
                    None => tr("Zakończony.", "Finished.").to_owned(),
                },
                gpu_bench::Phase::Done(false) => tr("Zatrzymany przed czasem - wynik nie trafia do historii.", "Stopped early - the result is not saved.").to_owned(),
                gpu_bench::Phase::Failed(e) => crate::trf!("Błąd: {e}", "Error: {e}"),
            };
            let color = if matches!(s.phase, gpu_bench::Phase::Failed(_)) { theme::hot() } else { muted() };
            ui.label(RichText::new(status).size(12.0).color(color));
            ui.add_space(8.0);

            let reading = |v: Option<f32>, unit: &str| v.map_or("-".to_owned(), |v| format!("{v:.0} {unit}"));
            let (err_text, err_color) = if s.started.is_none() {
                ("-".to_owned(), theme::text())
            } else if s.errors() == 0 {
                ("0".to_owned(), theme::ok())
            } else {
                (s.errors().to_string(), theme::hot())
            };
            tiles(
                ui,
                w,
                &[
                    (tr("Wynik (GFLOPS)", "Score (GFLOPS)"), s.gflops.map_or("-".to_owned(), |g| format!("{g:.0}")), theme::text()),
                    (tr("Pamięć", "Memory"), s.bandwidth.map_or("-".to_owned(), |b| format!("{b:.0} GB/s")), theme::text()),
                    (tr("Maks. temp.", "Max temp."), reading(s.stats(|x| x.temp).map(|v| v.2), "°C"), theme::text()),
                    (tr("Pobór mocy", "Power draw"), reading(s.stats(|x| x.watts).map(|v| v.0), "W"), theme::text()),
                    (tr("Błędy", "Errors"), err_text, err_color),
                ],
            );
            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                if s.running() {
                    if theme::primary_button(ui, None, tr("Zatrzymaj", "Stop"), true).clicked() {
                        self.gpu.stop();
                    }
                } else {
                    let cpu_busy = self.bench.state().running();
                    if theme::primary_button(ui, Some(Icon::Bench), tr("Uruchom test GPU", "Run GPU test"), !cpu_busy).clicked() {
                        self.gpu_saved = false;
                        self.popup = None;
                        self.just_saved = false;
                        let ctx = ui.ctx().clone();
                        self.gpu.start(move || ctx.request_repaint());
                    }
                    if matches!(s.phase, gpu_bench::Phase::Done(_)) && ui.button(tr("Pokaż wynik", "Show result")).clicked() {
                        self.popup = Some(s.clone());
                    }
                }
            });
        });
    }

    /// Okno z wynikiem testu karty: wynik, zegary, temperatura, moc i wykresy z 2 minut.
    fn popup_ui(&mut self, ctx: &egui::Context, best: Option<gpu_bench::Record>) {
        let Some(s) = &self.popup else { return };
        let mut open = true;
        let mut close = false;
        egui::Window::new(tr("Wynik testu karty graficznej", "Graphics card test result"))
            .collapsible(false)
            .resizable(false)
            .default_width(640.0)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                let w = 620.0;
                ui.set_width(w);
                ui.label(RichText::new(&s.adapter).color(muted()));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let score = s.gflops.map_or("-".to_owned(), |g| format!("{g:.0}"));
                    ui.label(RichText::new(score).size(34.0).strong().color(theme::text()));
                    ui.label(RichText::new("GFLOPS FP32").color(muted()));
                    if let Some(bw) = s.bandwidth {
                        theme::vsep(ui, 26.0);
                        ui.label(RichText::new(format!("{bw:.0} GB/s")).size(20.0).color(theme::text()));
                        ui.label(RichText::new(tr("pamięć", "memory")).color(muted()));
                    }
                });
                let (verdict, color) = if let gpu_bench::Phase::Failed(e) = &s.phase {
                    (crate::trf!("PRZERWANY - {e}", "ABORTED - {e}"), theme::hot())
                } else if s.errors() == 0 {
                    (
                        tr("STABILNA - bez błędów obliczeń i pamięci", "STABLE - no calculation or memory errors").to_owned(),
                        theme::ok(),
                    )
                } else {
                    (
                        crate::trf!(
                            "NIESTABILNA - błędy obliczeń: {}, pamięci: {}. Zmniejsz podkręcenie.",
                            "UNSTABLE - calculation errors: {}, memory errors: {}. Reduce the overclock.",
                            s.alu_errors,
                            s.mem_errors
                        ),
                        theme::hot(),
                    )
                };
                crate::history::badge(ui, &verdict, color);
                if let (Some(b), Some(g)) = (&best, s.gflops) {
                    ui.label(
                        RichText::new(crate::trf!(
                            "Najlepszy wynik: {:.0} GFLOPS ({}) - ten test {:+.1}%",
                            "Best result: {:.0} GFLOPS ({}) - this test {:+.1}%",
                            b.gflops,
                            b.when,
                            (g / b.gflops - 1.0) * 100.0
                        ))
                        .size(12.0)
                        .color(muted()),
                    );
                }
                if matches!(s.phase, gpu_bench::Phase::Done(false)) {
                    ui.label(RichText::new(tr("Test zatrzymany przed czasem.", "Test stopped early.")).size(12.0).color(warn()));
                }
                ui.add_space(10.0);

                // Wiersze: nazwa | średnio / min / maks. | wykres z 2 minut.
                let rows: [(&str, &str, Color32, crate::history::Scale, fn(&gpu_bench::Sample) -> Option<f32>); 4] = [
                    (tr("Zegar rdzenia", "Core clock"), "MHz", accent(), crate::history::Scale::Around(100.0), |x| x.core_mhz),
                    (tr("Zegar pamięci", "Memory clock"), "MHz", Color32::from_rgb(170, 120, 255), crate::history::Scale::Around(100.0), |x| x.mem_mhz),
                    (tr("Temperatura", "Temperature"), "°C", theme::hot(), crate::history::Scale::Around(10.0), |x| x.temp),
                    (tr("Pobór mocy", "Power draw"), "W", warn(), crate::history::Scale::FromZero(50.0), |x| x.watts),
                ];
                for (name, unit, color, scale, get) in rows {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(170.0);
                            ui.label(RichText::new(name).color(theme::text()));
                            match s.stats(get) {
                                Some((avg, min, max)) => {
                                    ui.label(RichText::new(format!("{avg:.0} {unit}")).size(20.0).strong().color(color));
                                    ui.label(
                                        RichText::new(crate::trf!("min. {:.0} / maks. {:.0}", "min {:.0} / max {:.0}", min, max))
                                            .size(11.5)
                                            .color(muted()),
                                    );
                                }
                                None => {
                                    ui.label(RichText::new(tr("brak odczytu", "no reading")).color(muted()));
                                }
                            }
                        });
                        let series: Vec<Option<f32>> = s.samples.iter().map(get).collect();
                        let u = unit.to_owned();
                        crate::history::chart(ui, vec2(w - 182.0, 64.0), &series, color, scale, &move |v| format!("{v:.0} {u}"));
                    });
                    ui.add_space(6.0);
                }
                if let Some((avg, min, _)) = s.stats(|x| x.core_mhz) {
                    ui.label(
                        RichText::new(crate::trf!(
                            "Stałość zegara rdzenia: najniższy {:.1}% średniego.",
                            "Core clock consistency: lowest {:.1}% of the average.",
                            min / avg * 100.0
                        ))
                        .size(12.0)
                        .color(muted()),
                    );
                }
                if !s.limits.is_empty() {
                    ui.label(
                        RichText::new(crate::trf!(
                            "Ograniczenia zegarów w teście: {}",
                            "Clock limits during the test: {}",
                            s.limits.join(", ")
                        ))
                        .size(12.0)
                        .color(muted()),
                    );
                }
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    if theme::primary_button(ui, None, tr("Zamknij", "Close"), true).clicked() {
                        close = true;
                    }
                });
            });
        if !open || close {
            self.popup = None;
        }
    }
}

fn best_gpu(list: &[gpu_bench::Record]) -> Option<gpu_bench::Record> {
    list.iter()
        .max_by(|a, b| a.gflops.total_cmp(&b.gflops))
        .cloned()
}

fn gpu_record(s: &gpu_bench::State) -> Option<gpu_bench::Record> {
    Some(gpu_bench::Record {
        when: bench::now_text(),
        gpu: s.adapter.clone(),
        gflops: s.gflops?,
        bandwidth: s.bandwidth.unwrap_or(0.0),
        errors: s.errors(),
        core_avg: s.stats(|x| x.core_mhz).map_or(0.0, |v| v.0),
        mem_avg: s.stats(|x| x.mem_mhz).map_or(0.0, |v| v.0),
        temp_max: s.stats(|x| x.temp).map_or(0.0, |v| v.2),
        watts_avg: s.stats(|x| x.watts).map_or(0.0, |v| v.0),
    })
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


fn best_gflops(list: &[gpu_bench::Record]) -> f64 {
    list.iter().map(|r| r.gflops).fold(0.0, f64::max)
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
        let best_s = list.iter().map(|r| r.single).fold(0.0, f64::max);
        let best_m = list.iter().map(|r| r.multi).fold(0.0, f64::max);
        egui::ScrollArea::vertical().id_salt("bench_cpu_history_scroll").max_height((min_h - 60.0).max(160.0)).show(ui, |ui| {
            egui::Grid::new("bench_cpu_history").num_columns(4).spacing([28.0, 5.0]).striped(true).show(ui, |ui| {
                column_titles(ui, &[tr("Data", "Date"), tr("Wynik (Single)", "Score (Single)"), tr("Wynik (Multi)", "Score (Multi)"), tr("Maks. temp.", "Max temp.")]);
                for r in list.iter() {
                    ui.label(RichText::new(&r.when).size(12.5));
                    ui.label(best_mark(r.single, best_s));
                    ui.label(best_mark(r.multi, best_m));
                    ui.label(RichText::new(r.temp_max.map_or("-".to_owned(), |t| format!("{t:.0} °C"))).size(12.5));
                    ui.end_row();
                }
            });
        });
    });
    cleared
}

/// Historia wyników karty; zwraca `true`, gdy wyczyszczono.
fn gpu_history(ui: &mut egui::Ui, list: &mut Vec<gpu_bench::Record>, w: f32, min_h: f32) -> bool {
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
        let best = best_gflops(list);
        egui::ScrollArea::vertical().id_salt("bench_gpu_history_scroll").max_height((min_h - 60.0).max(160.0)).show(ui, |ui| {
            egui::Grid::new("bench_gpu_history").num_columns(6).spacing([22.0, 5.0]).striped(true).show(ui, |ui| {
                column_titles(ui, &[tr("Data", "Date"), tr("Wynik (GFLOPS)", "Score (GFLOPS)"), "GB/s", tr("Maks. temp.", "Max temp."), tr("Moc", "Power"), tr("Błędy", "Errors")]);
                for r in list.iter() {
                    ui.label(RichText::new(&r.when).size(12.5));
                    ui.label(best_mark(r.gflops, best));
                    ui.label(RichText::new(format!("{:.0}", r.bandwidth)).size(12.5));
                    ui.label(RichText::new(format!("{:.0} °C", r.temp_max)).size(12.5));
                    ui.label(RichText::new(format!("{:.0} W", r.watts_avg)).size(12.5));
                    let color = if r.errors == 0 { theme::ok() } else { theme::hot() };
                    ui.label(RichText::new(r.errors.to_string()).size(12.5).color(color));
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
