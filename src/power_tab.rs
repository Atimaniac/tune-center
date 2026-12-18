//! Zakładka "Power": pobór mocy procesora i karty graficznej oraz suma -
//! kafelki z plakietką obciążenia, zmianą z 5 s, średnią, maksimum, energią
//! sesji i wykresem z ostatnich 120 s. Pod nimi kafelki trwałego licznika
//! energii (dziś, ten tydzień, łącznie, z kosztem) i karta ustawień licznika:
//! włączenie, podsumowanie w pasku stanu, start z Windows, waluta, cena
//! i zerowanie.

use std::time::Instant;

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Vec2};

use crate::config::Config;
use crate::energy_log::{self, Summary};
use crate::history::{self, History};
use crate::power::{Row, SharedMeter};
use crate::theme::{self, accent, muted, warn};

const GAP: f32 = 12.0;
const MARGIN: f32 = 14.0;
/// Wysokość kafelka podsumowania i karty ustawień.
const SUMMARY_H: f32 = 108.0;
const SETTINGS_H: f32 = 122.0;

/// Klucz sumy w historii mocy.
pub const TOTAL_KEY: &str = "Razem";

/// Klucz podzespołu w historii mocy.
pub fn row_key(row: &Row) -> String {
    format!("{}|{}", row.title, row.hw)
}

/// Limity mocy do plakietki obciążenia (`None` = nieznany, bez plakietki).
pub struct Limits {
    /// Procesor: PL2 (Intel) albo PPT (AMD).
    pub cpu_w: Option<f32>,
    /// Karta graficzna: domyślny limit (TDP) ze sterownika.
    pub gpu_w: Option<f32>,
}

/// Waluty do wyboru: kod, nazwa (pl, en), symbol.
const CURRENCIES: [(&str, &str, &str, &str); 5] = [
    ("PLN", "polski złoty", "Polish złoty", "zł"),
    ("EUR", "euro", "Euro", "€"),
    ("USD", "dolar amerykański", "US Dollar", "$"),
    ("GBP", "funt brytyjski", "British Pound", "£"),
    ("JPY", "jen japoński", "Japanese Yen", "¥"),
];

/// Kod waluty z ustawienia (starsze wersje zapisywały "zł").
pub fn currency_code(saved: &str) -> String {
    let t = saved.trim();
    CURRENCIES
        .iter()
        .find(|c| c.0.eq_ignore_ascii_case(t) || c.3 == t || (c.0 == "PLN" && t.eq_ignore_ascii_case("zl")))
        .map(|c| c.0.to_owned())
        .unwrap_or_else(|| t.to_owned())
}

fn fmt_watts(w: f32) -> String {
    format!("{w:.1} W")
}

fn fmt_energy(wh: f64) -> String {
    if wh >= 1000.0 {
        format!("{:.3} kWh", wh / 1000.0)
    } else {
        format!("{wh:.2} Wh")
    }
}

fn fmt_kwh(wh: f64) -> String {
    format!("{:.2} kWh", wh / 1000.0)
}

/// Koszt energii z dwoma miejscami po przecinku.
fn fmt_cost(wh: f64, price_kwh: f32, currency: &str) -> String {
    format!("{:.2} {currency}", wh / 1000.0 * price_kwh as f64)
}

/// Plakietka obciążenia: udział bieżącej mocy w limicie.
pub fn load_state(watts: f32, limit: Option<f32>) -> Option<(&'static str, Color32)> {
    let frac = watts / limit.filter(|l| *l > 0.0)?;
    Some(if frac >= 0.8 {
        (crate::i18n::tr("WYSOKI", "HIGH"), warn())
    } else if frac >= 0.35 {
        (crate::i18n::tr("ŚREDNI", "MEDIUM"), accent())
    } else {
        (crate::i18n::tr("NISKI", "LOW"), theme::ok())
    })
}

/// Dane jednego kafelka.
struct Tile {
    title: String,
    hw: String,
    watts: f32,
    avg_w: f32,
    max_w: f32,
    wh: f64,
    key: String,
    limit: Option<f32>,
}

/// Fiolet kafelka "ten tydzień" i morski kolor "łącznie".
fn violet() -> Color32 {
    Color32::from_rgb(170, 120, 255)
}

fn teal() -> Color32 {
    Color32::from_rgb(40, 220, 190)
}

/// Zwraca `true`, gdy zmieniło się ustawienie do zapisania.
pub fn ui(
    ui: &mut egui::Ui,
    meter: &SharedMeter,
    history: &History,
    limits: Limits,
    cfg: &mut Config,
    autostart: &mut bool,
    tuya: &mut crate::tuya::Tuya,
) -> bool {
    let (rows, total) = {
        let m = meter.lock().unwrap();
        (m.rows(), m.total())
    };

    theme::heading(ui, crate::icons::Icon::Power, crate::i18n::tr("Pobór mocy", "Power usage"));
    ui.add_space(-6.0);
    ui.horizontal(|ui| {
        ui.add_space(42.0);
        ui.label(
            RichText::new(crate::i18n::tr(
                "Śledź i podsumowuj energię elektryczną zużywaną przez komputer.",
                "Track and summarize the electrical energy used by your computer.",
            ))
            .size(13.0)
            .color(muted()),
        );
    });
    ui.add_space(8.0);

    if rows.is_empty() {
        ui.label(
            RichText::new(
                crate::i18n::tr("Nie wykryto czujników mocy procesora ani karty graficznej. Odczyt mocy procesora wymaga uruchomienia jako administrator i sterownika PawnIO.", "No CPU or graphics card power sensors detected. Reading CPU power requires running as administrator and the PawnIO driver."),
            )
            .color(warn()),
        );
        return false;
    }

    let limit_of = |title: &str| match title {
        "Procesor" => limits.cpu_w,
        "Karta graficzna" => limits.gpu_w,
        _ => None,
    };
    let tile = |r: &crate::power::Row| Tile {
        title: crate::i18n::tr_dyn(r.title).to_uppercase(),
        hw: if r.system {
            crate::trf!("{} - cały komputer", "{} - whole computer", r.hw)
        } else {
            r.hw.clone()
        },
        watts: r.watts,
        avg_w: r.avg_w,
        max_w: r.max_w,
        wh: r.wh,
        key: row_key(r),
        limit: limit_of(r.title),
    };
    // Podzespoły, ich suma, potem pomiary całego komputera (zasilacz, bateria).
    let mut tiles: Vec<Tile> = rows.iter().filter(|r| !r.system).map(tile).collect();
    let system: Vec<Tile> = rows.iter().filter(|r| r.system).map(tile).collect();
    // Limit sumy tylko wtedy, gdy znamy limity wszystkich podzespołów.
    let total_limit = rows.iter().filter(|r| !r.system).map(|r| limit_of(r.title)).sum::<Option<f32>>();
    tiles.push(Tile {
        title: crate::i18n::tr("RAZEM", "TOTAL").to_owned(),
        hw: crate::i18n::tr("procesor + karta graficzna", "CPU + graphics card").to_owned(),
        watts: total.watts,
        avg_w: total.avg_w,
        max_w: total.max_w,
        wh: total.wh,
        key: TOTAL_KEY.to_owned(),
        limit: total_limit,
    });
    tiles.extend(system);

    let mut changed = false;
    egui::ScrollArea::vertical().show(ui, |ui| {
        // Kafelki obok siebie (tyle kolumn, ile się mieści), wysokość z
        // wolnego miejsca nad podsumowaniem i ustawieniami.
        let avail = ui.available_width();
        let concept = tuya.live.paired().is_some();
        let cols = (((avail + GAP) / (240.0 + GAP)).floor().max(1.0) as usize).min(tiles.len() + concept as usize);
        let rows_n = (tiles.len() + concept as usize).div_ceil(cols);
        let inner_w = (avail + GAP) / cols as f32 - GAP - 2.0 * MARGIN - 3.0;
        let below = if cfg.energy_counter && cfg.energy_summary { SUMMARY_H + GAP } else { 0.0 } + SETTINGS_H + 3.0 * GAP + 28.0;
        let free = ui.available_height() - below;
        let tile_h = ((free - GAP * (rows_n as f32 - 1.0)) / rows_n as f32).clamp(200.0, 330.0);
        let inner_h = tile_h - 2.0 * MARGIN - 3.0;

        for chunk in tiles.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(GAP);
                for tile in chunk {
                    power_tile(ui, tile, history, Vec2::new(inner_w, inner_h));
                }
                if concept && std::ptr::eq(chunk.as_ptr_range().end, tiles.as_ptr_range().end) {
                    let today = energy_log::summary_plug().today_wh / 1000.0;
                    crate::tuya::ui::plug_tile(ui, Vec2::new(inner_w, inner_h), tuya, total.watts, Some(today));
                }
            });
            ui.add_space(GAP);
        }

        if cfg.energy_counter && cfg.energy_summary {
            summary_row(ui, &energy_log::summary(), cfg, tuya);
            ui.add_space(GAP + 2.0);
        }
        changed = settings_card(ui, meter, cfg, autostart, tuya);
        crate::tuya::ui::window(ui.ctx(), tuya);
        ui.add_space(8.0);
    });
    changed
}

/// Mała statystyka: opis nad wartością.
fn stat(ui: &mut egui::Ui, label: &str, value: String) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(RichText::new(label).size(11.0).color(muted()));
        ui.label(RichText::new(value).size(13.5).strong().color(theme::text()));
    });
}

fn power_tile(ui: &mut egui::Ui, tile: &Tile, history: &History, inner: Vec2) {
    let series = history.get(&tile.key);
    let delta = series.map(|s| history::stats(s).2).unwrap_or(0.0);
    theme::card(12, MARGIN as i8).show(ui, |ui| {
        ui.set_width(inner.x);
        ui.set_height(inner.y);
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&tile.title).size(13.0).strong().color(theme::text()));
                if let Some((text, color)) = load_state(tile.watts, tile.limit) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        history::badge(ui, text, color).on_hover_text(crate::trf!(
                            "{:.0}% limitu {:.0} W",
                            "{:.0}% of the {:.0} W limit",
                            tile.watts / tile.limit.unwrap_or(1.0) * 100.0,
                            tile.limit.unwrap_or(0.0)
                        ));
                    });
                }
            });
            ui.add(egui::Label::new(RichText::new(&tile.hw).size(11.5).color(muted())).truncate());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(fmt_watts(tile.watts)).size(26.0).strong().color(accent()));
                history::delta(ui, delta, " W", 1);
            });
            ui.add_space(4.0);
            ui.columns(3, |cols| {
                stat(&mut cols[0], crate::i18n::tr("Średnio", "Average"), fmt_watts(tile.avg_w));
                stat(&mut cols[1], crate::i18n::tr("Maks.", "Max"), fmt_watts(tile.max_w));
                stat(&mut cols[2], crate::i18n::tr("Energia", "Energy"), fmt_energy(tile.wh));
            });
            ui.add_space(6.0);
            let chart_h = (ui.available_height() - 18.0).max(24.0);
            history::bar_chart(
                ui,
                Vec2::new(inner.x, chart_h),
                &history::as_points(series),
                accent(),
                history::Scale::FromZero(10.0),
                &|v| fmt_watts(v),
            );
            history::time_axis(ui);
        });
    });
}

// ------------------------------------------------------ kafelki podsumowania

#[derive(Clone, Copy)]
enum Mark {
    Calendar,
    Week,
    Infinity,
}

fn summary_row(ui: &mut egui::Ui, s: &Summary, cfg: &Config, tuya: &crate::tuya::Tuya) {
    // Sparowane gniazdko i opcja „Licz kWh z gniazdka”: jego licznik i plakietka źródła.
    let source = tuya.badge().filter(|_| cfg.tuya_kwh);
    let plug = source.map(|_| energy_log::summary_plug());
    let s = plug.as_ref().unwrap_or(s);
    let code = currency_code(&cfg.energy_currency);
    let cost = |wh: f64| (cfg.energy_price > 0.0).then(|| format!("≈ {}", fmt_cost(wh, cfg.energy_price, &code)));
    let w = (ui.available_width() - 2.0 * GAP) / 3.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        summary_card(
            ui,
            Vec2::new(w, SUMMARY_H),
            Mark::Calendar,
            crate::i18n::tr("DZIŚ", "TODAY"),
            s.today_wh,
            cost(s.today_wh),
            &s.today_hours,
            accent(),
            false,
            crate::i18n::tr("Wykres: kolejne godziny dzisiejszego dnia", "Chart: the hours of today"),
            source,
        );
        summary_card(
            ui,
            Vec2::new(w, SUMMARY_H),
            Mark::Week,
            crate::i18n::tr("TEN TYDZIEŃ", "THIS WEEK"),
            s.week_wh,
            cost(s.week_wh),
            &s.week_days,
            violet(),
            true,
            crate::i18n::tr("Od poniedziałku; wykres: kolejne dni tygodnia", "Since Monday; chart: the days of the week"),
            source,
        );
        summary_card(
            ui,
            Vec2::new(w, SUMMARY_H),
            Mark::Infinity,
            crate::i18n::tr("ŁĄCZNIE", "TOTAL"),
            s.total_wh,
            cost(s.total_wh),
            &s.recent_days,
            teal(),
            false,
            &crate::trf!(
                "Od {}; wykres: ostatnie 30 dni",
                "Since {}; chart: the last 30 days",
                if s.since.is_empty() { "-" } else { s.since.as_str() }
            ),
            source,
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn summary_card(
    ui: &mut egui::Ui,
    size: Vec2,
    mark: Mark,
    label: &str,
    wh: f64,
    cost: Option<String>,
    series: &[f64],
    color: Color32,
    highlight: bool,
    hint: &str,
    source: Option<&str>,
) {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    response.on_hover_text(hint);
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter_at(rect.expand(8.0));
    let radius = 14u8;
    // Tło z odcieniem koloru kafelka i poświata obwódki.
    let fill = blend(theme::card_fill(), color, if highlight { 0.22 } else { 0.10 });
    for (grow, alpha) in [(5.0, 0.05), (2.5, 0.10)] {
        painter.rect_stroke(
            rect.expand(grow),
            radius + grow as u8,
            Stroke::new(2.0, color.gamma_multiply(alpha)),
            egui::StrokeKind::Middle,
        );
    }
    painter.rect_filled(rect, radius, fill);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.2, color.gamma_multiply(if highlight { 0.9 } else { 0.55 })),
        egui::StrokeKind::Inside,
    );

    // Wykres w prawej dolnej części, pod tekstem.
    let chart = Rect::from_min_max(
        Pos2::new(rect.left() + rect.width() * 0.56, rect.top() + rect.height() * 0.36),
        Pos2::new(rect.right() - 2.0, rect.bottom() - 10.0),
    );
    sparkline(&painter, chart, series, color);

    // Ikona, etykieta, wartość i koszt.
    let icon = Rect::from_min_size(Pos2::new(rect.left() + 20.0, rect.top() + 22.0), Vec2::splat(30.0));
    draw_mark(&painter, icon, mark, color);
    let x = icon.right() + 22.0;
    let text = theme::text();
    painter.text(Pos2::new(x, rect.top() + 16.0), egui::Align2::LEFT_TOP, label, egui::FontId::proportional(13.5), color);
    painter.text(
        Pos2::new(x, rect.top() + 34.0),
        egui::Align2::LEFT_TOP,
        fmt_kwh(wh),
        egui::FontId::proportional(26.0),
        if highlight { color.lerp_to_gamma(text, 0.45) } else { text },
    );
    if let Some(cost) = cost {
        painter.text(Pos2::new(x, rect.top() + 68.0), egui::Align2::LEFT_TOP, cost, egui::FontId::proportional(14.0), text.gamma_multiply(0.85));
    }
    // Źródło pomiaru (np. gniazdko Tuya) w prawym górnym rogu.
    if let Some(source) = source {
        let galley = painter.layout_no_wrap(source.to_owned(), egui::FontId::proportional(11.0), color);
        let pad = Vec2::new(8.0, 3.0);
        let chip = Rect::from_min_size(
            Pos2::new(rect.right() - 14.0 - galley.size().x - 2.0 * pad.x, rect.top() + 14.0),
            galley.size() + 2.0 * pad,
        );
        painter.rect_filled(chip, 8, color.gamma_multiply(0.16));
        painter.rect_stroke(chip, 8, Stroke::new(1.0, color.gamma_multiply(0.7)), egui::StrokeKind::Inside);
        painter.galley(chip.min + pad, galley, color);
    }
}

fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// Gładka, świecąca linia z wypełnieniem znikającym ku dołowi.
fn sparkline(painter: &egui::Painter, rect: Rect, series: &[f64], color: Color32) {
    if series.is_empty() {
        return;
    }
    let max = series.iter().copied().fold(0.0f64, f64::max);
    let values: Vec<f32> = if series.len() == 1 { vec![series[0] as f32, series[0] as f32] } else { series.iter().map(|v| *v as f32).collect() };
    let y_of = |v: f32| {
        let t = if max > 0.0 { v / max as f32 } else { 0.0 };
        rect.bottom() - 4.0 - t * (rect.height() - 8.0)
    };
    let step = rect.width() / (values.len() - 1) as f32;
    let knots: Vec<Pos2> = values.iter().enumerate().map(|(i, v)| Pos2::new(rect.left() + i as f32 * step, y_of(*v))).collect();
    // Catmull-Rom: kilka punktów pośrednich na każdy odcinek.
    let mut line = Vec::new();
    for i in 0..knots.len() - 1 {
        let p0 = knots[i.saturating_sub(1)];
        let p1 = knots[i];
        let p2 = knots[i + 1];
        let p3 = knots[(i + 2).min(knots.len() - 1)];
        for k in 0..8 {
            let t = k as f32 / 8.0;
            let t2 = t * t;
            let t3 = t2 * t;
            let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
            let y = f(p0.y, p1.y, p2.y, p3.y).clamp(rect.top(), rect.bottom());
            line.push(Pos2::new(f(p0.x, p1.x, p2.x, p3.x), y));
        }
    }
    line.push(*knots.last().unwrap());

    // Wypełnienie: pionowe paski siatki z kolorem od linii do przezroczystości.
    let mut mesh = egui::Mesh::default();
    let top = color.gamma_multiply(0.30);
    let bottom = color.gamma_multiply(0.0);
    for p in &line {
        mesh.colored_vertex(*p, top);
        mesh.colored_vertex(Pos2::new(p.x, rect.bottom()), bottom);
    }
    for i in 0..line.len() as u32 - 1 {
        let a = i * 2;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 1, a + 3, a + 2);
    }
    painter.add(egui::Shape::mesh(mesh));
    for (width, alpha) in [(7.0, 0.10), (4.0, 0.25), (2.0, 1.0)] {
        painter.add(egui::Shape::line(line.clone(), Stroke::new(width, color.gamma_multiply(alpha))));
    }
}

/// Ikony kafelków: kalendarz, kalendarz z "7", nieskończoność.
fn draw_mark(painter: &egui::Painter, r: Rect, mark: Mark, color: Color32) {
    let stroke = Stroke::new(2.2, color);
    match mark {
        Mark::Calendar | Mark::Week => {
            let body = Rect::from_min_max(Pos2::new(r.left(), r.top() + 4.0), r.max);
            painter.rect_stroke(body, 5, stroke, egui::StrokeKind::Middle);
            painter.line_segment([Pos2::new(body.left(), body.top() + 9.0), Pos2::new(body.right(), body.top() + 9.0)], stroke);
            for x in [body.left() + 9.0, body.right() - 9.0] {
                painter.line_segment([Pos2::new(x, r.top()), Pos2::new(x, r.top() + 8.0)], stroke);
            }
            if let Mark::Week = mark {
                painter.text(Pos2::new(body.center().x, body.top() + 20.5), egui::Align2::CENTER_CENTER, "7", egui::FontId::proportional(17.0), color);
            } else {
                for row in 0..2 {
                    for col in 0..3 {
                        let c = Pos2::new(body.left() + 9.0 + col as f32 * 8.0, body.top() + 16.0 + row as f32 * 7.0);
                        painter.circle_filled(c, 1.7, color);
                    }
                }
            }
        }
        Mark::Infinity => {
            let c = r.center();
            let a = r.width() * 0.55;
            let pts: Vec<Pos2> = (0..=64)
                .map(|i| {
                    let t = i as f32 / 64.0 * std::f32::consts::TAU;
                    let d = 1.0 + t.sin() * t.sin();
                    Pos2::new(c.x + a * t.cos() / d, c.y + a * t.sin() * t.cos() / d)
                })
                .collect();
            painter.add(egui::Shape::line(pts, Stroke::new(2.6, color)));
        }
    }
}

/// Stos monet obok opisów waluty i ceny.
fn coins(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(22.0, 22.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let stroke = Stroke::new(1.5, color);
    let ellipse = |cy: f32| -> Vec<Pos2> {
        (0..=24)
            .map(|i| {
                let t = i as f32 / 24.0 * std::f32::consts::TAU;
                Pos2::new(rect.center().x + 8.0 * t.cos(), cy + 3.0 * t.sin())
            })
            .collect()
    };
    for (i, cy) in [rect.bottom() - 5.0, rect.bottom() - 10.0, rect.bottom() - 15.0].into_iter().enumerate() {
        if i < 2 {
            painter.line_segment([Pos2::new(rect.center().x - 8.0, cy), Pos2::new(rect.center().x - 8.0, cy - 5.0)], stroke);
            painter.line_segment([Pos2::new(rect.center().x + 8.0, cy), Pos2::new(rect.center().x + 8.0, cy - 5.0)], stroke);
        }
        painter.add(egui::Shape::line(ellipse(cy), stroke));
    }
}

// ------------------------------------------------------------ karta ustawień

fn settings_card(ui: &mut egui::Ui, meter: &SharedMeter, cfg: &mut Config, autostart: &mut bool, tuya: &mut crate::tuya::Tuya) -> bool {
    let mut changed = false;
    let width = ui.available_width() - 2.0 * MARGIN - 3.0;
    let reset_id = ui.make_persistent_id("power-reset-confirm");
    theme::card(12, MARGIN as i8).show(ui, |ui| {
        ui.set_width(width);
        ui.set_min_height(SETTINGS_H - 2.0 * MARGIN);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            // Opcje licznika (większe pola wyboru).
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.spacing_mut().icon_width = 20.0;
                ui.spacing_mut().icon_width_inner = 12.0;
                ui.spacing_mut().icon_spacing = 10.0;
                ui.add_space(6.0);
                if ui
                    .checkbox(&mut cfg.energy_counter, RichText::new(crate::i18n::tr("Włącz licznik zużycia energii (kWh)", "Enable energy usage counter (kWh)")).size(14.0))
                    .changed()
                {
                    energy_log::set_enabled(cfg.energy_counter);
                    changed = true;
                }
                if ui
                    .add_enabled(
                        cfg.energy_counter,
                        egui::Checkbox::new(&mut cfg.energy_summary, RichText::new(crate::i18n::tr("Pokazuj podsumowanie w oknie głównym", "Show summary on the main window")).size(14.0)),
                    )
                    .on_hover_text(crate::i18n::tr("Kafelki: dziś, ten tydzień i łącznie", "Tiles: today, this week and total"))
                    .changed()
                {
                    changed = true;
                }
                let mut on = *autostart;
                if ui
                    .checkbox(&mut on, RichText::new(crate::i18n::tr("Licz od startu Windows", "Start counting with Windows")).size(14.0))
                    .on_hover_text(crate::i18n::tr(
                        "Program uruchamia się przy logowaniu (zminimalizowany) i od razu liczy energię. To ta sama opcja co „Uruchamiaj z Windows” w OPTIONS.",
                        "The program starts at sign-in (minimized) and counts energy right away. This is the same option as \"Start with Windows\" in OPTIONS.",
                    ))
                    .changed()
                    && crate::autostart::set(on).is_ok()
                {
                    *autostart = on;
                }
            });
            theme::vsep(ui, SETTINGS_H - 2.0 * MARGIN - 8.0);

            // Waluta.
            ui.vertical(|ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    coins(ui, accent());
                    ui.label(RichText::new(crate::i18n::tr("Waluta", "Currency")).size(14.0).color(theme::text()));
                    let code = currency_code(&cfg.energy_currency);
                    let name = |c: &(&'static str, &'static str, &'static str, &'static str)| format!("{} – {}", c.0, crate::i18n::tr(c.1, c.2));
                    let shown = CURRENCIES.iter().find(|c| c.0 == code).map(name).unwrap_or_else(|| code.clone());
                    egui::ComboBox::from_id_salt("power-currency")
                        .width(220.0)
                        .selected_text(RichText::new(shown).size(14.0))
                        .show_ui(ui, |ui| {
                            for c in &CURRENCIES {
                                let label = format!("{}   {}", c.3, name(c));
                                if ui.selectable_label(code == c.0, RichText::new(label).size(14.0)).clicked() && code != c.0 {
                                    cfg.energy_currency = c.0.to_owned();
                                    changed = true;
                                }
                            }
                        });
                });
            });
            theme::vsep(ui, SETTINGS_H - 2.0 * MARGIN - 8.0);

            // Cena i zerowanie.
            ui.vertical(|ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    coins(ui, accent());
                    ui.label(RichText::new(crate::i18n::tr("Cena energii", "Energy cost")).size(14.0).color(theme::text()));
                    if ui
                        .add(egui::DragValue::new(&mut cfg.energy_price).range(0.0..=100.0).speed(0.01).max_decimals(2).min_decimals(2))
                        .on_hover_text(crate::i18n::tr("0 ukrywa koszt", "0 hides the cost"))
                        .changed()
                    {
                        changed = true;
                    }
                    ui.label(RichText::new(format!("{} / kWh", currency_code(&cfg.energy_currency))).size(14.0).color(theme::text()));
                });
                ui.add_space(10.0);
                let armed = ui.ctx().data(|d| d.get_temp::<f64>(reset_id)).is_some_and(|t| ui.input(|i| i.time) - t < 4.0);
                let text = if armed {
                    crate::i18n::tr("Kliknij ponownie, aby wyzerować", "Click again to reset")
                } else {
                    crate::i18n::tr("Wyzeruj licznik", "Reset counter")
                };
                if theme::primary_button(ui, Some(crate::icons::Icon::Refresh), text, true)
                    .on_hover_text(crate::i18n::tr(
                        "Zeruje licznik dzisiejszy, tygodniowy i łączny oraz energię, średnie i maksima kafelków",
                        "Resets today's, this week's and the total counter as well as the tiles' energy, averages and maximums",
                    ))
                    .clicked()
                {
                    if armed {
                        energy_log::reset();
                        meter.lock().unwrap().reset(Instant::now());
                        ui.ctx().data_mut(|d| d.remove::<f64>(reset_id));
                    } else {
                        let now = ui.input(|i| i.time);
                        ui.ctx().data_mut(|d| d.insert_temp(reset_id, now));
                    }
                }
            });
            theme::vsep(ui, SETTINGS_H - 2.0 * MARGIN - 8.0);
            changed |= crate::tuya::ui::settings_section(ui, tuya, &mut cfg.tuya_kwh);
        });
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::{currency_code, fmt_cost, fmt_kwh, load_state};

    #[test]
    fn cost_and_load() {
        assert_eq!(fmt_cost(1000.0, 0.9, "zł"), "0.90 zł");
        assert_eq!(fmt_cost(10.0, 0.9, "zł"), "0.01 zł");
        assert_eq!(fmt_cost(0.0, 0.9, "zł"), "0.00 zł");
        assert!(load_state(50.0, None).is_none());
        assert_eq!(load_state(10.0, Some(100.0)).unwrap().0, "NISKI");
        assert_eq!(load_state(50.0, Some(100.0)).unwrap().0, "ŚREDNI");
        assert_eq!(load_state(90.0, Some(100.0)).unwrap().0, "WYSOKI");
    }

    #[test]
    fn currency_and_kwh() {
        assert_eq!(currency_code("zł"), "PLN");
        assert_eq!(currency_code("pln"), "PLN");
        assert_eq!(currency_code("€"), "EUR");
        assert_eq!(currency_code("CHF"), "CHF");
        assert_eq!(fmt_kwh(1350.0), "1.35 kWh");
        assert_eq!(fmt_kwh(142_730.0), "142.73 kWh");
    }
}
