//! Wygląd strony TUNE > Power plan: dwie karty obok siebie (procesor i karta
//! graficzna) w kolorach obu części, z grafiką w nagłówku.

use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, vec2, Color32, CornerRadius, Mesh, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind};

use super::{active, plans, PowerPlan, Settings};
use crate::gpu::eco::Stage;
use crate::gpu_plan::{self, Maker};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme;

/// Rozmiary grafik nagłówków (`assets/plan-*.rgba`, z projektu autora programu).
const ART: [([usize; 2], &[u8]); 2] = [
    ([297, 117], include_bytes!("../../assets/plan-cpu.rgba")),
    ([248, 117], include_bytes!("../../assets/plan-gpu.rgba")),
];
const HEADER: f32 = 112.0;
const CUT: f32 = 14.0;
const PAD: f32 = 24.0;
/// Poniżej tej szerokości karty stoją jedna pod drugą.
const TWO_COLUMNS: f32 = 860.0;

/// Kolor karty graficznej: zielony, dla Radeona czerwony.
fn gpu_color(maker: Option<Maker>) -> Color32 {
    match (maker, theme::is_light()) {
        (Some(Maker::Amd), false) => Color32::from_rgb(255, 84, 60),
        (Some(Maker::Amd), true) => Color32::from_rgb(190, 40, 20),
        (_, false) => Color32::from_rgb(124, 252, 30),
        (_, true) => Color32::from_rgb(52, 130, 0),
    }
}

/// Opis pod opcją: tekst i kolor.
type Status = Option<(String, Color32)>;

/// Obrys karty ze ściętymi rogami.
fn outline(r: Rect) -> Vec<Pos2> {
    vec![
        pos2(r.left() + CUT, r.top()),
        pos2(r.right() - CUT, r.top()),
        pos2(r.right(), r.top() + CUT),
        pos2(r.right(), r.bottom() - CUT),
        pos2(r.right() - CUT, r.bottom()),
        pos2(r.left() + CUT, r.bottom()),
        pos2(r.left(), r.bottom() - CUT),
        pos2(r.left(), r.top() + CUT),
    ]
}

/// Nagłówek karty: grafika, ikona i napisy.
struct Head<'a> {
    color: Color32,
    art: &'a egui::TextureHandle,
    icon: Icon,
    title: &'a str,
    subtitle: &'a str,
}

/// Karta z nagłówkiem; zwraca wysokość potrzebną na treść.
fn card(ui: &mut egui::Ui, rect: Rect, head: Head, body: impl FnOnce(&mut egui::Ui)) -> f32 {
    let Head { color, art, icon, title, subtitle } = head;
    let p = ui.painter().clone();
    let points = outline(rect);
    p.add(Shape::convex_polygon(points.clone(), theme::card_fill(), Stroke::NONE));
    // Nagłówek: kolor karty wygaszany w dół.
    let split = rect.top() + HEADER;
    let mut mesh = Mesh::default();
    let top = color.gamma_multiply(if theme::is_light() { 0.14 } else { 0.24 });
    for (pos, c) in [
        (pos2(rect.left(), rect.top() + CUT), top),
        (pos2(rect.left() + CUT, rect.top()), top),
        (pos2(rect.right() - CUT, rect.top()), top),
        (pos2(rect.right(), rect.top() + CUT), top),
        (pos2(rect.right(), split), Color32::TRANSPARENT),
        (pos2(rect.left(), split), Color32::TRANSPARENT),
    ] {
        mesh.colored_vertex(pos, c);
    }
    for i in 1..5 {
        mesh.add_triangle(0, i, i + 1);
    }
    p.add(mesh);
    // Grafika po prawej, ze ściętym rogiem jak karta; w wąskiej karcie węższa.
    let aspect = art.size_vec2().x / art.size_vec2().y;
    let width = (HEADER * aspect).min(rect.width() * 0.45);
    if !theme::is_light() && !theme::plain() {
        let a = Rect::from_min_max(pos2(rect.right() - width, rect.top()), pos2(rect.right(), split));
        let shown = width / (HEADER * aspect);
        let mut mesh = Mesh::with_texture(art.id());
        for pos in [a.left_top(), pos2(a.right() - CUT, a.top()), pos2(a.right(), a.top() + CUT), a.right_bottom(), a.left_bottom()] {
            let uv = pos2((pos.x - a.left()) / a.width() * shown, (pos.y - a.top()) / a.height());
            mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: Color32::WHITE });
        }
        for i in 1..4 {
            mesh.add_triangle(0, i, i + 1);
        }
        p.add(mesh);
    }
    // Linia pod nagłówkiem, jaśniejsza w środku, opadająca przy brzegach.
    let line = [
        pos2(rect.left(), split + CUT),
        pos2(rect.left() + CUT, split),
        pos2(rect.right() - CUT, split),
        pos2(rect.right(), split + CUT),
    ];
    p.line(line.to_vec(), Stroke::new(1.0_f32, color.gamma_multiply(0.45)));
    let mid = rect.center().x;
    for (y, w) in [(split, 2.0), (rect.bottom(), 3.0)] {
        theme::gradient_line(&p, y, rect.left() + CUT, mid, w, color.gamma_multiply(0.15), color);
        theme::gradient_line(&p, y, mid, rect.right() - CUT, w, color, color.gamma_multiply(0.15));
    }
    // Obrys z poświatą i znaczniki w rogach.
    let mut closed = points;
    closed.push(closed[0]);
    theme::glow_line(&p, &closed, color, 0.8);
    for i in 0..6 {
        let x = rect.right() - CUT - 10.0 - i as f32 * 9.0;
        let y = rect.top() - 3.0;
        p.add(Shape::convex_polygon(
            vec![pos2(x, y), pos2(x + 6.0, y), pos2(x + 3.0, y + 5.0), pos2(x - 3.0, y + 5.0)],
            color,
            Stroke::NONE,
        ));
    }
    for (x, dir) in [(rect.left(), 1.0), (rect.right(), -1.0)] {
        let b = rect.bottom();
        let corner = [
            pos2(x + dir * 5.0, b - 34.0),
            pos2(x + dir * 5.0, b - CUT - 2.0),
            pos2(x + dir * (CUT + 2.0), b - 5.0),
            pos2(x + dir * 44.0, b - 5.0),
        ];
        p.line(corner.to_vec(), Stroke::new(2.0_f32, color.gamma_multiply(0.7)));
    }
    // Ikona, tytuł i podtytuł.
    let size = 64.0;
    let middle = rect.top() + HEADER / 2.0;
    let center = pos2(rect.left() + PAD + 6.0 + size / 2.0, middle);
    icons::paint(&p, Rect::from_center_size(center, vec2(size, size)), icon, color);
    let x = rect.left() + PAD + size + 26.0;
    let room = rect.right() - 12.0 - x;
    let title = p.layout(title.to_owned(), egui::FontId::proportional(22.0), theme::text(), room);
    let subtitle = p.layout(subtitle.to_owned(), egui::FontId::proportional(13.5), theme::text(), room);
    let y = middle - (title.size().y + subtitle.size().y + 4.0) / 2.0;
    let under = y + title.size().y + 4.0;
    p.galley(pos2(x, y), title, theme::text());
    p.galley(pos2(x, under), subtitle, theme::text());

    let inner = Rect::from_min_max(pos2(rect.left() + PAD, split + CUT), pos2(rect.right() - PAD, rect.bottom() - 12.0));
    let layout = egui::Layout::top_down(egui::Align::Min);
    let used = ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(layout), |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        body(ui);
        ui.min_rect().bottom()
    });
    used.inner - rect.top() + 24.0
}

fn divider(ui: &mut egui::Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 13.0), Sense::hover());
    let (c, faint) = (color.gamma_multiply(0.6), color.gamma_multiply(0.08));
    theme::gradient_line(ui.painter(), r.center().y, r.left(), r.center().x, 1.0, faint, c);
    theme::gradient_line(ui.painter(), r.center().y, r.center().x, r.right(), 1.0, c, faint);
}

fn note(ui: &mut egui::Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        icons::show(ui, Icon::About, 28.0, color);
        ui.add(egui::Label::new(RichText::new(text).size(13.5).color(theme::text())).wrap());
    });
}

/// Pole wyboru w kolorze karty, z opisem stanu pod spodem.
fn check(ui: &mut egui::Ui, color: Color32, value: &mut bool, label: &str, enabled: bool, status: Status) -> egui::Response {
    const BOX: f32 = 20.0;
    let indent = BOX + 14.0;
    let room = (ui.available_width() - indent).max(60.0);
    let ink = if enabled { theme::text() } else { theme::muted() };
    let text = ui.painter().layout(label.to_owned(), egui::FontId::proportional(14.5), ink, room);
    let status = status.map(|(t, c)| (ui.painter().layout(t, egui::FontId::proportional(12.0), c, room), c));
    let below = status.as_ref().map_or(0.0, |s| s.0.size().y + 1.0);
    let height = (text.size().y + below).max(BOX) + 5.0;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, mut response) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let checked = *value;
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, checked, label));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let b = Rect::from_min_size(pos2(rect.left(), rect.top() + 2.0), vec2(BOX, BOX));
        let edge = if enabled { color } else { theme::card_edge() };
        let hot = enabled && (response.hovered() || response.has_focus());
        if checked && enabled && !theme::plain() {
            p.rect_stroke(b.expand(1.5), CornerRadius::same(5), Stroke::new(3.0_f32, edge.gamma_multiply(0.22)), StrokeKind::Middle);
        }
        let fill = edge.gamma_multiply(if checked { 0.28 } else if hot { 0.16 } else { 0.05 });
        let stroke = Stroke::new(1.5_f32, edge.gamma_multiply(if checked || hot { 1.0 } else { 0.6 }));
        p.rect(b, CornerRadius::same(4), fill, stroke, StrokeKind::Inside);
        if checked {
            let c = b.center();
            p.line(vec![c + vec2(-5.0, 0.0), c + vec2(-1.5, 4.0), c + vec2(5.5, -4.5)], Stroke::new(2.4_f32, ink));
        }
        let x = rect.left() + indent;
        // Jedna linia tekstu stoi na środku pola, kilka zaczyna się od góry.
        let y = rect.top() + 2.0 + ((BOX - text.size().y) / 2.0).max(0.0);
        let under = y + text.size().y + 1.0;
        p.galley(pos2(x, y), text, ink);
        if let Some((s, c)) = status {
            p.galley(pos2(x, under), s, c);
        }
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Wiersz "ikona, nazwa, wartość"; `add` rysuje wartość.
fn row(ui: &mut egui::Ui, color: Color32, icon: Icon, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    const LABEL: f32 = 178.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        icons::show(ui, icon, 22.0, color);
        let width = LABEL.min(ui.available_width() * 0.45);
        let galley = ui.painter().layout(label.to_owned(), egui::FontId::proportional(14.0), theme::text(), width);
        let (r, _) = ui.allocate_exact_size(vec2(width, galley.size().y.max(30.0)), Sense::hover());
        ui.painter().galley(pos2(r.left(), r.center().y - galley.size().y / 2.0), galley, theme::text());
        add(ui);
    });
}

/// Lista wyboru na całą szerokość wiersza, z obwódką w kolorze karty.
fn combo<T: PartialEq + Clone>(ui: &mut egui::Ui, color: Color32, id: &str, value: &mut T, shown: &str, options: &[(T, String)]) {
    let w = &mut ui.visuals_mut().widgets;
    w.inactive.bg_stroke = Stroke::new(1.0_f32, color.gamma_multiply(0.7));
    w.hovered.bg_stroke = Stroke::new(1.5_f32, color);
    w.open.bg_stroke = Stroke::new(1.5_f32, color);
    ui.spacing_mut().interact_size.y = 30.0;
    let width = ui.available_width() - 2.0;
    egui::ComboBox::from_id_salt(id).width(width).truncate().selected_text(RichText::new(shown).size(14.0)).show_ui(ui, |ui| {
        for (v, name) in options {
            ui.selectable_value(value, v.clone(), name);
        }
    });
}

fn value(ui: &mut egui::Ui, text: &str, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(14.5).strong().color(color)).truncate());
}

/// Opcje na czas gry ze strony System: programy w tle i Wi-Fi. `true` po zmianie.
#[cfg(windows)]
pub fn game_time_ui(ui: &mut egui::Ui, c: &mut crate::config::Config, plan: &PowerPlan) -> bool {
    let waiting = || (tr("czeka na grę", "waiting for a game").to_owned(), theme::muted());
    let mut changed = false;
    let mut option = |ui: &mut egui::Ui, on: &mut bool, label: &str, hover: &str, status: (String, Color32)| {
        ui.horizontal_wrapped(|ui| {
            changed |= ui.checkbox(on, label).on_hover_text(hover).changed();
            if *on {
                ui.label(RichText::new(status.0).size(12.5).color(status.1));
            }
        });
    };
    let background = || match plan.restrained() {
        Some(n) => (crate::trf!("aktywne: {n} programów w tle", "active: {n} background programs"), theme::ok()),
        None => waiting(),
    };
    option(
        ui,
        &mut c.game_bg_io,
        tr("W trakcie gry: niski priorytet dysku i pamięci dla programów w tle", "While a game runs: low disk and memory priority for background programs"),
        tr(
            "Odczyty gry z dysku wyprzedzają programy w tle, także pobieranie w Steam, a gdy brakuje RAM, Windows najpierw zabiera pamięć im, a nie grze. Zmierzone na dysku NVMe, gdy program w tle czytał ten sam dysk bez przerwy: typowy odczyt 64 KB trwał 5,3 ms, a z tą opcją 0,37 ms, czyli tyle, co bez obciążenia. Skutek uboczny: pobieranie i kopiowanie w tle zwalnia, gdy gra czyta z dysku. Bez pracy dysku w tle nic się nie zmienia. Po zamknięciu gry priorytety wracają.",
            "The game's disk reads go ahead of background programs, including Steam downloads, and when RAM runs short Windows takes memory from them first, not from the game. Measured on an NVMe drive while a background program was reading the same drive non-stop: a typical 64 KB read took 5.3 ms, and 0.37 ms with this option - the same as with no load. Side effect: background downloads and copying slow down while the game reads the drive. With no disk work in the background nothing changes. Priorities return after the game closes.",
        ),
        background(),
    );
    option(
        ui,
        &mut c.game_wifi_quiet,
        tr("W trakcie gry: Wi-Fi nie szuka innych sieci", "While a game runs: Wi-Fi does not look for other networks"),
        tr(
            "Połączona karta Wi-Fi co jakiś czas sama szuka sieci w okolicy i na chwilę zmienia kanał; pakiety gry wtedy czekają, a ping skacze. Na czas gry program włącza w Windows tryb strumieniowania i wyłącza skanowanie w tle (udokumentowane opcje Windows), a po grze przywraca poprzednie wartości. Sterownik karty może tego nie obsługiwać - wtedy program to pokaże. Przełączanie między punktami dostępu w domu może w tym czasie działać wolniej. Przy połączeniu kablem nic nie robi. Nie sprawdzone na karcie Wi-Fi.",
            "A connected Wi-Fi card looks for nearby networks by itself from time to time and briefly changes channel; the game's packets then wait and ping jumps. While a game runs the program turns on the streaming mode in Windows and turns background scanning off (documented Windows options), and restores the previous values afterwards. The card's driver may not support this - the program shows it then. Switching between access points at home may be slower meanwhile. With a cable connection it does nothing. Not tested on a Wi-Fi card.",
        ),
        match plan.wifi() {
            None => waiting(),
            Some(None) => (tr("brak połączenia Wi-Fi", "no Wi-Fi connection").to_owned(), theme::muted()),
            Some(Some(Ok(()))) => (tr("aktywne", "active").to_owned(), theme::ok()),
            Some(Some(Err(e))) => (e, theme::warn()),
        },
    );
    changed
}

impl PowerPlan {
    /// Strona w zakładce TUNE. Zwraca `true`, gdy ustawienia się zmieniły.
    pub fn ui(&mut self, ui: &mut egui::Ui, settings: &mut Settings) -> bool {
        if self.read.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
            self.read = Some(Instant::now());
            self.plans = plans();
            self.active = active();
        }
        if let Ok(mut s) = self.shared.lock() {
            s.gpu_looked = Some(Instant::now());
        }
        // Plan na czas gry dla procesora tego komputera ("Intel Power Plan" albo
        // "AMD Power Plan"): instalowany razem z programem; bez wybranego planu
        // gry program podpowiada ten plan.
        let own = crate::tune_plan::for_this_cpu();
        let has = |guid: &str| self.plans.iter().any(|p| p.id.eq_ignore_ascii_case(guid));
        let installed = has(own.guid);
        // Brakujące plany Tune Center (na czas gry i Eco).
        let missing: Vec<&str> = [own, &crate::tune_plan::ECO].iter().filter(|p| !has(p.guid)).map(|p| p.name).collect();
        let before = settings.clone();
        if installed && settings.game.is_empty() {
            settings.game = own.guid.to_owned();
        }

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            icons::show(ui, Icon::Power, 30.0, theme::glow());
            ui.label(RichText::new("Power plan").size(22.0).strong().color(theme::text()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (r, response) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                ui.painter().circle_stroke(r.center(), 11.0, Stroke::new(1.5_f32, theme::glow()));
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "?", egui::FontId::proportional(15.0), theme::glow());
                response.on_hover_text(tr(
                    "Gdy uruchomisz grę, program włącza wybrany plan zasilania Windows, a po jej zamknięciu wraca na drugi wybrany plan. Na czas gry najlepszy jest plan z wyłączonym parkowaniem rdzeni i pełnym taktowaniem, np. Najwyższa wydajność (Ultimate Performance) - można go utworzyć na stronie System - albo plan instalowany z programem: Intel Power Plan lub AMD Power Plan (ten zostawia parkowanie rdzeni, którego potrzebuje sterownik chipsetu AMD). Gra to każdy program uruchomiony z folderu gry wykrytej w Steam, Epic, GOG, Ubisoft, EA, Xbox, Battle.net i Riot Games, a także testy z zakładki BENCH (procesor i Tune Mark). Zmianę planu ręcznie w Windows między grami program zostawia w spokoju.", "When you start a game, the program turns on the chosen Windows power plan, and when the game closes it returns to the second chosen plan. For gaming the best plan has core parking off and full clock speed, e.g. Ultimate Performance - you can create it on the System page - or the plan installed with the program: Intel Power Plan or AMD Power Plan (the latter keeps core parking, which the AMD chipset driver needs). A game is any program started from the folder of a game detected in Steam, Epic, GOG, Ubisoft, EA, Xbox, Battle.net and Riot Games, as well as the BENCH tests (processor and Tune Mark). A plan you change by hand in Windows between games is left alone.",
                ));
            });
        });
        let y = ui.cursor().top() + 1.0;
        let full = ui.max_rect();
        theme::gradient_line(ui.painter(), y, full.left(), full.right(), 1.0, theme::card_edge(), theme::card_edge());
        theme::gradient_line(ui.painter(), y, full.left(), full.left() + 270.0, 2.5, theme::glow(), theme::glow().gamma_multiply(0.1));
        ui.add_space(8.0);

        let art = self
            .art
            .get_or_insert_with(|| {
                ART.map(|(size, data)| {
                    let image = egui::ColorImage::from_rgba_unmultiplied(size, data);
                    ui.ctx().load_texture("plan-art", image, egui::TextureOptions::LINEAR)
                })
            })
            .clone();
        let height = ui.available_height();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Miejsce na poświatę, którą przycina obszar przewijania.
            const EDGE: f32 = 8.0;
            const GAP: f32 = 20.0;
            let area = ui.available_width() - 2.0 * EDGE;
            let two = area >= TWO_COLUMNS;
            let w = if two { (area - GAP) / 2.0 } else { area };
            let h = if two { self.content.max(height - 2.0 * EDGE) } else { self.content }.max(HEADER + 200.0);
            let origin = ui.cursor().left_top() + vec2(EDGE, EDGE);
            let first = Rect::from_min_size(origin, vec2(w, h));
            let second = first.translate(if two { vec2(w + GAP, 0.0) } else { vec2(0.0, h + GAP) });
            let cpu = self.cpu_card(ui, first, &art[0], settings, &missing.join(", "));
            let needed = cpu.max(self.gpu_card(ui, second, &art[1], settings));
            let all = Rect::from_min_max(origin - vec2(EDGE, EDGE), second.right_bottom() + vec2(EDGE, EDGE));
            ui.advance_cursor_after_rect(all);
            if (needed - self.content).abs() > 0.5 {
                self.content = needed;
                ui.ctx().request_repaint();
            }
        });

        let changed = *settings != before;
        if changed {
            self.set(settings.clone());
        }
        changed
    }

    fn cpu_card(&mut self, ui: &mut egui::Ui, rect: Rect, art: &egui::TextureHandle, settings: &mut Settings, missing: &str) -> f32 {
        let color = theme::glow();
        let (running, error) = self.shared.lock().map(|s| (s.running.clone(), s.error.clone())).unwrap_or_default();
        // Rdzenie dla gry: rdzenie P (procesor hybrydowy) albo pierwszy blok
        // rdzeni z własną pamięcią L3 (np. Ryzen z dwoma CCD).
        let cores = crate::irq::game_cores().map(|g| g.1);
        let block = cores == Some(crate::irq::GameCores::CacheBlock);
        // Prefetchery rdzeni E: tylko Intel z rdzeniami E Gracemont.
        let gracemont = *self.gracemont.get_or_insert_with(crate::cpu::eprefetch::supported);
        let options: Vec<(String, String)> = self.plans.iter().map(|p| (p.id.clone(), p.name.clone())).collect();
        let name_of = |id: &str| options.iter().find(|p| p.0 == id).map(|p| p.1.clone());
        let (p_cores, prefetch, eco) = (self.p_cores(), self.prefetch(), self.eco_cleared());
        let now = self.active.as_deref().and_then(name_of).unwrap_or_else(|| "?".to_owned());
        let mut create = false;
        let message = self.install_message.clone();

        let head = Head {
            color,
            art,
            icon: Icon::Cpu,
            title: "CPU Power Plan",
            subtitle: tr("Zarządzanie planem zasilania procesora", "Processor power plan management"),
        };
        let used = card(ui, rect, head, |ui| {
            note(ui, color, tr(
                "Wybierz plan zasilania dla procesora (CPU). Określa on sposób zarządzania wydajnością, taktowaniem i oszczędzaniem energii podczas gry i w spoczynku.",
                "Choose the power plan for the processor (CPU). It sets how performance, clock speed and power saving are managed while gaming and at idle.",
            ));
            divider(ui, color);
            let label = tr("Przełącz plan zasilania podczas uruchamiania gry", "Switch the power plan when a game starts");
            check(ui, color, &mut settings.enabled, label, true, None);

            let status = match p_cores.filter(|_| settings.p_cores) {
                Some((ok, 0)) => Some((crate::trf!("przypisane procesy: {ok}", "assigned processes: {ok}"), theme::ok())),
                Some((ok, refused)) => Some((
                    crate::trf!("przypisane: {ok}, odrzucone przez system: {refused}", "assigned: {ok}, refused by the system: {refused}"),
                    theme::warn(),
                )),
                None => None,
            };
            let label = if block {
                tr("Przypisz grę do jednego bloku rdzeni (CCD)", "Assign the game to one core block (CCD)")
            } else {
                tr("Przypisz grę do rdzeni wydajnościowych (P-cores)", "Assign the game to the performance cores (P-cores)")
            };
            check(ui, color, &mut settings.p_cores, label, cores.is_some(), status).on_hover_text(match (cores.is_some(), block) {
                (false, _) => tr("Ten procesor nie ma rdzeni E ani kilku bloków rdzeni.", "This processor has neither E cores nor several core blocks."),
                (_, true) => tr(
                    "Procesor ma kilka bloków rdzeni, każdy z własną pamięcią podręczną L3. Wątek gry przenoszony między blokami traci dane z pamięci podręcznej. Procesy uruchomionej gry dostają tylko blok z największą L3 (w modelach X3D to blok z 3D V-Cache, przy równych - pierwszy); drugi zostaje dla reszty systemu. W grach używających więcej rdzeni niż ma jeden blok może to zaszkodzić, więc sprawdź na stronie FPS przed i po. Sterownik chipsetu AMD robi podobną rzecz parkowaniem drugiego bloku - nie potrzebujesz obu naraz. Używa zestawów procesorów Windows (CPU Sets); po zamknięciu gry albo wyłączeniu opcji nic nie zostaje. Ta opcja nie była sprawdzona na sprzęcie AMD.", "The processor has several core blocks, each with its own L3 cache. A game thread moved between blocks loses its cached data. The running game's processes get only the block with the largest L3 (on X3D models the one with 3D V-Cache, the first one if they are equal); the second stays for the rest of the system. In games that use more cores than one block has this can hurt, so check on the FPS page before and after. The AMD chipset driver does a similar thing by parking the second block - you do not need both. Uses Windows CPU Sets; nothing stays after the game closes or the option is turned off. This option has not been tested on AMD hardware.",
                ),
                _ => tr(
                    "Procesy uruchomionej gry dostają do dyspozycji tylko rdzenie wydajne (P); rdzenie E zostają dla reszty systemu. Pomaga w grach, których wątki Windows przenosi na rdzenie E - w innych nic nie zmienia albo szkodzi, więc sprawdź na stronie FPS przed i po. Zmierzone na i7-13850HX w teście Tune Mark (Unreal Engine 5, tryb ograniczony przez procesor): po przypisaniu do rdzeni P średni FPS spadł o 4-5 %, 1 % low o 4-8 %, a wahania czasu klatki wzrosły prawie dwukrotnie - silnik używał rdzeni E do pracy pomocniczej. Używa zestawów procesorów Windows (CPU Sets); po zamknięciu gry albo wyłączeniu opcji nic nie zostaje. Gra chroniona przez anticheat może odrzucić zmianę - wtedy program to pokaże.", "The running game's processes get only the performance (P) cores; the E cores stay for the rest of the system. Helps in games whose threads Windows moves to E cores - in others it changes nothing or hurts, so check on the FPS page before and after. Measured on an i7-13850HX in the Tune Mark benchmark (Unreal Engine 5, CPU-bound mode): after assigning it to the P cores average FPS fell by 4-5 %, 1 % low by 4-8 % and frame-time jitter almost doubled - the engine was using the E cores for helper work. Uses Windows CPU Sets; nothing stays after the game closes or the option is turned off. A game protected by anti-cheat may reject the change - the program shows it then.",
                ),
            });

            let status = (settings.no_eco && eco > 0).then(|| (crate::trf!("zdjęto w tej grze: {eco}", "removed in this game: {eco}"), theme::ok()));
            let label = tr("Wyłącz tryb wydajności energooszczędnej Windows podczas gry", "Turn off Windows efficiency mode for the game");
            check(ui, color, &mut settings.no_eco, label, true, status).on_hover_text(tr(
                "Tryb wydajności (Efficiency Mode, zielony listek w Menedżerze zadań) obniża procesowi priorytet do najniższego, kieruje go na rdzenie energooszczędne i najniższe taktowanie. Windows 11 lub użytkownik może nałożyć go także na proces gry. Program sprawdza procesy uruchomionej gry i zdejmuje z nich ten tryb, przywracając zwykły priorytet. Używa udokumentowanej funkcji Windows; nie zmienia niczego na stałe. Gra chroniona przez anticheat może nie pozwolić na odczyt - wtedy nic się nie dzieje.", "Efficiency mode (the green leaf in Task Manager) drops a process to the lowest priority and steers it to efficient cores and the lowest clock speed. Windows 11 or the user can put a game's process into it too. The program checks the running game's processes and removes this mode, restoring normal priority. It uses a documented Windows function and changes nothing permanently. A game protected by anti-cheat may not allow reading its state - then nothing happens.",
            ));

            let status = match prefetch {
                _ if !settings.e_prefetch => None,
                (Some(n), _) => Some((crate::trf!("wyłączone na rdzeniach E: {n}", "off on E cores: {n}"), theme::ok())),
                (None, Some(e)) => Some((e, theme::warn())),
                _ => None,
            };
            let label = tr("Wyłącz prefetcher E-cores L2 podczas gry", "Turn off the E-cores' L2 prefetcher while gaming");
            check(ui, color, &mut settings.e_prefetch, label, gracemont, status).on_hover_text(if gracemont {
                tr(
                    "Rdzenie E same wczytują dane \"na zapas\" do wspólnej pamięci L3 i RAM (MLC Streamer i L2 AMP). Wątki gry na rdzeniach P konkurują wtedy z nimi o pamięć podręczną i łącze do pamięci. Program wyłącza te dwa prefetchery na rdzeniach E (rejestr MSR 0x1A4, opisany przez Intela), dopóki działa gra, i przywraca poprzednie wartości po jej zamknięciu. Na i7-13850HX w Tune Mark: 1% low +4 %, średnie FPS +2 %, czas klatki równiejszy o 13 %, opóźnienie -11 %. Programy obciążające rdzenie E (kompilacja, kodowanie wideo) uruchomione w trakcie gry mogą działać wolniej. Wymaga sterownika PawnIO; restart przywraca wartości fabryczne.", "E cores fetch data \"ahead\" into the shared L3 cache and RAM on their own (MLC Streamer and L2 AMP). Game threads on the P cores then compete with them for cache and the memory link. The program turns these two prefetchers off on the E cores (MSR 0x1A4, documented by Intel) while a game runs and restores the previous values after it closes. On an i7-13850HX in Tune Mark: 1% low +4 %, average FPS +2 %, frame time 13 % steadier, latency -11 %. Programs loading the E cores (compiling, video encoding) started during the game may run slower. Needs the PawnIO driver; a restart restores the factory values.",
                )
            } else {
                tr(
                    "Dotyczy procesorów Intel z rdzeniami E Gracemont (Core 12. i 13./14. generacji).",
                    "Applies to Intel processors with Gracemont E cores (12th and 13th/14th gen Core).",
                )
            });
            divider(ui, color);

            if !missing.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(crate::trf!("Brakuje planu: {missing}.", "Missing plan: {missing}.")).color(theme::muted()));
                    create = ui.button(tr("Utwórz plan", "Create the plan")).clicked();
                });
            }
            if let Some(m) = &message {
                ui.label(RichText::new(m).size(12.5).color(theme::muted()));
            }
            let none = || tr("(nie wybrano)", "(not chosen)").to_owned();
            row(ui, color, Icon::Power, tr("Plan podczas gry", "Plan while gaming"), |ui| {
                let shown = name_of(&settings.game).unwrap_or_else(none);
                combo(ui, color, "power_plan_game", &mut settings.game, &shown, &options);
            });
            row(ui, color, Icon::Leaf, tr("Plan po zakończeniu gry", "Plan after the game"), |ui| {
                let shown = name_of(&settings.idle).unwrap_or_else(none);
                combo(ui, color, "power_plan_idle", &mut settings.idle, &shown, &options);
            });
            row(ui, color, Icon::Play, tr("Aktywny plan teraz", "Active plan now"), |ui| value(ui, &now, color));
            row(ui, color, Icon::Target, tr("Uruchomiona gra", "Running game"), |ui| match &running {
                Some(g) => value(ui, g, theme::ok()),
                None => value(ui, tr("brak", "none"), theme::muted()),
            });
            if settings.enabled && (settings.game.is_empty() || settings.idle.is_empty()) {
                ui.label(
                    RichText::new(tr("Wybierz oba plany - bez nich program niczego nie przełącza.", "Choose both plans - without them the program switches nothing."))
                        .color(theme::warn()),
                );
            }
            if let Some(e) = &error {
                ui.label(RichText::new(e).color(theme::warn()));
            }
        });
        if create {
            self.install_message = Some(match crate::tune_plan::install() {
                Ok(_) => tr("Plan utworzony.", "Plan created.").to_owned(),
                Err(e) => e,
            });
            self.read = None;
        }
        used
    }

    fn gpu_card(&self, ui: &mut egui::Ui, rect: Rect, art: &egui::TextureHandle, settings: &mut Settings) -> f32 {
        let maker = gpu_plan::maker();
        let color = gpu_color(maker);
        let (now, error) = self.shared.lock().map(|s| (s.gpu_active.clone(), s.gpu_error.clone())).unwrap_or_default();
        let current = now.as_ref().and_then(|n| n.as_ref().ok()).copied().flatten();
        let (eco, eco_error) = self.shared.lock().map(|s| s.gpu_eco.clone()).unwrap_or_default();
        let background = self.gpu_bg().filter(|_| settings.gpu_bg_idle);
        let (_, awake, awake_error) = self.awake();

        let head = Head {
            color,
            art,
            icon: Icon::Gpu,
            title: "GPU Power Plan",
            subtitle: tr("Zarządzanie planem zasilania karty graficznej", "Graphics card power plan management"),
        };
        card(ui, rect, head, |ui| {
            note(ui, color, tr(
                "Wybierz plan zasilania dla karty graficznej (GPU). Pozwala on kontrolować wydajność, zegary i zużycie energii podczas gry oraz w spoczynku.",
                "Choose the power plan for the graphics card (GPU). It controls performance, clocks and power use while gaming and at idle.",
            ));
            divider(ui, color);
            let was = settings.gpu_plan;
            let label = tr("Przełącz plan zasilania GPU podczas uruchamiania gry", "Switch the GPU power plan when a game starts");
            check(ui, color, &mut settings.gpu_plan, label, maker.is_some(), None).on_hover_text(match maker {
                Some(Maker::Nvidia) => tr(
                    "Zmienia globalne ustawienie sterownika NVIDIA „Tryb zarządzania energią” - to samo, co w Panelu sterowania NVIDIA. Sterownik czyta je, gdy gra uruchamia grafikę, dlatego program szuka nowej gry co 0,2 s. Na grę uruchomioną przed Tune Center zmiana zadziała dopiero po jej ponownym włączeniu. Ustawienie w profilu samej gry ma pierwszeństwo. Zmierzone na RTX 5070 w grze ograniczonej do 30 FPS: zegar 2542 zamiast 2397 MHz. Gdy karta jest mocno obciążona, różnicy nie ma.",
                    "Changes the global NVIDIA driver setting \"Power management mode\" - the same one as in the NVIDIA Control Panel. The driver reads it when a game starts its graphics, so the program looks for a new game every 0.2 s. For a game started before Tune Center the change works only after the game is restarted. The setting in the game's own profile takes precedence. Measured on an RTX 5070 in a game capped at 30 FPS: clock 2542 instead of 2397 MHz. When the card is heavily loaded there is no difference.",
                ),
                Some(Maker::Amd) => tr(
                    "Przełącza gotowe ustawienia strojenia karty z AMD Software (Power Saver, Quiet, Balanced, Turbo, Rage). Jeśli masz tam własne strojenie, program niczego nie zmienia, bo gotowe ustawienie by je skasowało.",
                    "Switches the card's tuning presets from AMD Software (Power Saver, Quiet, Balanced, Turbo, Rage). If you have custom tuning there, the program changes nothing, because a preset would erase it.",
                ),
                None => tr("Sterownik tej karty nie udostępnia planów zasilania.", "This card's driver has no power plans to switch."),
            });

            let label = tr("Przywróć plan GPU po zakończeniu gry", "Restore the GPU plan after the game");
            check(ui, color, &mut settings.gpu_restore, label, maker.is_some(), None).on_hover_text(tr(
                "Po zamknięciu gry karta wraca na plan wybrany niżej. Bez tej opcji zostaje na planie gry.",
                "When the game closes, the card returns to the plan chosen below. Without this option it stays on the game plan.",
            ));

            #[cfg(windows)]
            let hags = super::gpu_bg::hags();
            #[cfg(not(windows))]
            let hags: Option<bool> = None;
            let status = if settings.gpu_bg_idle && hags == Some(false) {
                Some((
                    tr(
                        "nie działa: włącz „Sprzętowo przyspieszone planowanie GPU” (Ustawienia > System > Ekran > Grafika)",
                        "not working: turn on \"Hardware-accelerated GPU scheduling\" (Settings > System > Display > Graphics)",
                    )
                    .to_owned(),
                    theme::warn(),
                ))
            } else {
                background.map(|n| (crate::trf!("aktywne: {n} programów w tle", "active: {n} background programs"), theme::ok()))
            };
            let label = tr("Daj grze pierwszeństwo na karcie przed programami w tle", "Give the game priority on the card over background programs");
            check(ui, color, &mut settings.gpu_bg_idle, label, true, status).on_hover_text(tr(
                "Programy w tle (przeglądarka z wideo, animowana tapeta, komunikator) dostają na czas gry najniższy priorytet karty. Zmierzone na i7-13850HX z RTX 5070, gdy program w tle mocno obciąża kartę: gra w pełnym ekranie +44 % FPS, 1 % low +50 %, opóźnienie -45 %, zacięcia -39 %; gra ograniczona przez procesor +34 % FPS i 1 % low, płynność lepsza o 38 % (opóźnienie +23 %, bo karta wyświetla więcej klatek). Gdy nic w tle nie używa karty, wynik się nie zmienia. Wymaga sprzętowo przyspieszonego planowania GPU (HAGS). Gra, nagrywanie (OBS, NVIDIA, pasek gry), Steam i procesy systemowe nie są ruszane; priorytety wracają po zamknięciu gry.",
                "Background programs (a browser playing video, an animated wallpaper, a messenger) get the lowest graphics card priority while the game runs. Measured on an i7-13850HX with an RTX 5070 while a background program loads the card heavily: a full-screen game +44 % FPS, 1 % low +50 %, latency -45 %, hitches -39 %; a CPU-bound game +34 % FPS and 1 % low, smoothness 38 % better (latency +23 %, because the card shows more frames). When nothing in the background uses the card, the result does not change. Needs hardware-accelerated GPU scheduling (HAGS). The game, recording (OBS, NVIDIA, Game Bar), Steam and system processes are not touched; priorities return when the game closes.",
            ));

            let status = match (awake, awake_error) {
                _ if !settings.keep_awake => None,
                (Some(cpu), _) => {
                    let core = crate::irq::core_label(crate::irq::classes(), cpu);
                    let text = if crate::irq::core_kind(crate::irq::classes(), cpu) == Some('E') {
                        crate::trf!("aktywne: rdzeń {core} - przenieś kartę na rdzeń P na stronie Stutter", "active: core {core} - move the card to a P core on the Stutter page")
                    } else {
                        crate::trf!("aktywne: rdzeń {core}", "active: core {core}")
                    };
                    Some((text, theme::ok()))
                }
                (None, Some(e)) => Some((e, theme::warn())),
                _ => None,
            };
            let label = tr("Nie usypiaj rdzenia procesora obsługującego kartę", "Keep the processor core serving the card awake");
            check(ui, color, &mut settings.keep_awake, label, true, status).on_hover_text(tr(
                "Sterownik karty graficznej wykonuje swoje procedury DPC na jednym rdzeniu procesora. Gdy ten rdzeń zasypia między przerwaniami, po wybudzeniu działa wolniej i te same procedury trwają kilka razy dłużej. Po uruchomieniu gry program sprawdza, który to rdzeń (2 s, wymaga administratora), i uruchamia na nim pustą pętlę o najniższym priorytecie, dopóki gra działa. Gra i inne programy mają przed nią pierwszeństwo. Koszt: ten jeden rdzeń pokazuje 100 % użycia i pobiera więcej energii. W pomiarach na i7-13850HX z RTX 5070 najdłuższe DPC sterownika pod obciążeniem spadło z 229-280 µs do 113-144 µs. Sprawdź u siebie na stronie Stutter.",
                "The graphics driver runs its DPC routines on one processor core. When that core sleeps between interrupts, it runs slower after waking and the same routines take several times longer. When a game starts, the program finds that core (2 s, needs administrator rights) and runs an empty loop on it at the lowest priority while the game runs. The game and other programs take precedence over it. Cost: that one core shows 100 % usage and draws more power. Measured on an i7-13850HX with an RTX 5070, the driver's longest DPC under load fell from 229-280 µs to 113-144 µs. Check on your PC on the Stutter page.",
            ));
            divider(ui, color);

            let Some(maker) = maker else {
                ui.label(RichText::new(tr("Plany zasilania działają na kartach NVIDIA i AMD Radeon.", "Power plans work on NVIDIA and AMD Radeon cards.")).color(theme::muted()));
                return;
            };
            let options: Vec<(u32, String)> = gpu_plan::plans(maker).into_iter().map(|p| (p.0, p.1.to_owned())).collect();
            let idle_options: Vec<(u32, String)> = gpu_plan::idle_plans(maker).into_iter().map(|p| (p.0, p.1.to_owned())).collect();
            let mut game = gpu_plan::game_plan(maker, settings.gpu_game);
            let mut idle = gpu_plan::idle_plan(maker, settings.gpu_idle, current, game);
            let picked = (game, idle);
            row(ui, color, Icon::Power, tr("Plan podczas gry", "Plan while gaming"), |ui| {
                combo(ui, color, "gpu_plan_game", &mut game, gpu_plan::name(maker, picked.0), &options);
            });
            row(ui, color, Icon::Leaf, tr("Plan po zakończeniu gry", "Plan after the game"), |ui| {
                combo(ui, color, "gpu_plan_idle", &mut idle, gpu_plan::name(maker, picked.1), &idle_options);
            });
            if picked.1 == gpu_plan::ECO {
                ui.add(egui::Label::new(RichText::new(tr(
                    "Eco: poza grą rdzeń karty do 900 MHz i niski tryb pamięci. Gra od razu przywraca pełne zegary razem z podkręceniem, a inne duże obciążenie karty - w kilka sekund.",
                    "Eco: outside games the card's core runs at up to 900 MHz with memory in a low mode. A game brings back full clocks, overclock included, right away; any other heavy load on the card does so within a few seconds.",
                )).size(12.0).color(theme::muted())).wrap());
            }
            // Pokazany wybór zapisujemy przy włączeniu opcji albo zmianie planu.
            if (game, idle) != picked || (settings.gpu_plan && !was) {
                settings.gpu_game = Some(game);
                settings.gpu_idle = Some(idle);
            }
            row(ui, color, Icon::Play, tr("Aktywny plan teraz", "Active plan now"), |ui| match &now {
                _ if eco == Stage::On => value(ui, gpu_plan::name(maker, gpu_plan::ECO), color),
                _ if eco == Stage::Busy => value(ui, tr("Eco wstrzymane - karta jest obciążona", "Eco paused - the card is busy"), theme::warn()),
                Some(Ok(Some(p))) => value(ui, gpu_plan::name(maker, *p), color),
                Some(Ok(None)) => value(ui, tr("własne strojenie", "custom tuning"), color),
                Some(Err(_)) => value(ui, "?", theme::warn()),
                None => value(ui, "…", theme::muted()),
            });
            if let Some(e) = error.or(eco_error).or_else(|| now.as_ref().and_then(|n| n.as_ref().err().cloned())) {
                ui.label(RichText::new(e).color(theme::warn()));
            }
        })
    }
}
