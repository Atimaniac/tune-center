//! Proste ikony rysowane wektorowo (bez czcionki z ikonami i bez plików):
//! zakładki, nagłówki sekcji, przyciski i pasek stanu.

use std::f32::consts::{PI, TAU};

use eframe::egui::{self, pos2, vec2, Color32, Painter, Pos2, Rect, Sense, Shape, Stroke};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Gpu,
    Cpu,
    Fan,
    Sensors,
    Power,
    Options,
    About,
    Refresh,
    Download,
    Thermo,
    Target,
    Check,
    Swap,
    Gauge,
    Chip,
    Bench,
    Rgb,
    Cube,
    Sync,
    Monitor,
    Code,
    Clock,
    Curve,
    Flask,
    Save,
    Upload,
    Shield,
    Memory,
    Database,
    Bus,
    /// Oprogramowanie (sterownik): okno programu ze znacznikami kodu.
    Driver,
    /// Oszczędzanie energii.
    Leaf,
    /// Stan bieżący (trójkąt).
    Play,
}

/// Rysuje ikonę wpisaną w kwadrat `rect`.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    // Punkt we współrzędnych ikony: (-0.5..0.5) względem środka.
    let p = |x: f32, y: f32| pos2(c.x + x * s, c.y + y * s);
    let w = (s * 0.085).max(1.3);
    let stroke = Stroke::new(w, color);

    match icon {
        Icon::Cpu | Icon::Chip => {
            let body = Rect::from_center_size(c, vec2(s * 0.56, s * 0.56));
            painter.rect_stroke(
                body,
                egui::CornerRadius::same((s * 0.08) as u8),
                stroke,
                egui::StrokeKind::Middle,
            );
            if icon == Icon::Cpu {
                let inner = Rect::from_center_size(c, vec2(s * 0.22, s * 0.22));
                painter.rect_filled(inner, egui::CornerRadius::same(1), color);
            }
            for i in [-0.16, 0.0, 0.16] {
                painter.line_segment([p(i, -0.28), p(i, -0.44)], stroke);
                painter.line_segment([p(i, 0.28), p(i, 0.44)], stroke);
                painter.line_segment([p(-0.28, i), p(-0.44, i)], stroke);
                painter.line_segment([p(0.28, i), p(0.44, i)], stroke);
            }
        }
        Icon::Gpu => {
            let body = Rect::from_min_max(p(-0.44, -0.24), p(0.44, 0.2));
            painter.rect_stroke(
                body,
                egui::CornerRadius::same((s * 0.06) as u8),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.circle_stroke(p(-0.12, -0.02), s * 0.13, stroke);
            painter.circle_stroke(p(0.2, -0.02), s * 0.09, stroke);
            // Złącze PCIe pod kartą.
            painter.line_segment([p(-0.3, 0.32), p(0.18, 0.32)], stroke);
        }
        Icon::Fan => {
            // Obudowa i trzy pełne łopatki (koła wokół piasty).
            painter.circle_stroke(c, s * 0.46, Stroke::new(w * 0.9, color));
            for k in 0..3 {
                let a = k as f32 * TAU / 3.0 - PI / 2.0;
                painter.circle_filled(c + vec2(a.cos(), a.sin()) * s * 0.21, s * 0.15, color);
            }
            painter.circle_filled(c, s * 0.1, color);
        }
        Icon::Sensors => {
            for (i, h) in [0.35, 0.6, 0.85, 0.5].iter().enumerate() {
                let x = -0.3 + i as f32 * 0.2;
                painter.line_segment(
                    [p(x, 0.42), p(x, 0.42 - h * 0.8)],
                    Stroke::new(w * 1.3, color),
                );
            }
        }
        Icon::Power => {
            painter.add(Shape::convex_polygon(
                vec![p(0.12, -0.48), p(-0.28, 0.08), p(0.04, 0.08)],
                color,
                Stroke::NONE,
            ));
            painter.add(Shape::convex_polygon(
                vec![p(-0.04, -0.08), p(0.28, -0.08), p(-0.12, 0.48)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Leaf => {
            // Liść: dwa łuki od nasady do czubka i nerw.
            let mut outline = Vec::new();
            for (bx, by) in [(-0.42, -0.34), (0.36, 0.44)] {
                for i in 0..=14 {
                    let t = if bx < 0.0 { i as f32 / 14.0 } else { 1.0 - i as f32 / 14.0 };
                    let (a, b, d) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
                    outline.push(p(-0.3 * a + bx * b + 0.42 * d, 0.3 * a + by * b - 0.42 * d));
                }
            }
            painter.add(Shape::closed_line(outline, stroke));
            painter.line_segment([p(-0.46, 0.46), p(0.12, -0.12)], stroke);
        }
        Icon::Play => {
            painter.add(Shape::closed_line(vec![p(-0.3, -0.42), p(0.4, 0.0), p(-0.3, 0.42)], stroke));
        }
        Icon::Options => {
            for k in 0..8 {
                let a = k as f32 * TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                painter.line_segment(
                    [c + d * s * 0.26, c + d * s * 0.44],
                    Stroke::new(w * 1.6, color),
                );
            }
            painter.circle_stroke(c, s * 0.28, stroke);
            painter.circle_stroke(c, s * 0.1, stroke);
        }
        Icon::About => {
            painter.circle_stroke(c, s * 0.42, stroke);
            painter.circle_filled(p(0.0, -0.2), w * 0.8, color);
            painter.line_segment([p(0.0, -0.06), p(0.0, 0.24)], stroke);
        }
        Icon::Refresh => {
            arc(painter, c, s * 0.32, 0.35 * PI, 1.9 * PI, stroke);
            let a = 1.9 * PI;
            let tip = c + vec2(a.cos(), a.sin()) * s * 0.32;
            painter.add(Shape::convex_polygon(
                vec![
                    tip + vec2(-s * 0.16, -s * 0.02),
                    tip + vec2(s * 0.04, -s * 0.16),
                    tip + vec2(s * 0.06, s * 0.06),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Download => {
            painter.line_segment([p(0.0, -0.42), p(0.0, 0.14)], stroke);
            painter.line(vec![p(-0.2, -0.06), p(0.0, 0.16), p(0.2, -0.06)], stroke);
            painter.line(
                vec![p(-0.38, 0.12), p(-0.38, 0.38), p(0.38, 0.38), p(0.38, 0.12)],
                stroke,
            );
        }
        Icon::Thermo => {
            painter.circle_stroke(p(0.0, 0.26), s * 0.15, stroke);
            painter.circle_filled(p(0.0, 0.26), s * 0.08, color);
            painter.line_segment([p(-0.08, 0.13), p(-0.08, -0.36)], stroke);
            painter.line_segment([p(0.08, 0.13), p(0.08, -0.36)], stroke);
            arc(painter, p(0.0, -0.36), s * 0.08, PI, TAU, stroke);
            painter.line_segment([p(0.0, 0.2), p(0.0, -0.18)], stroke);
        }
        Icon::Target => {
            painter.circle_stroke(c, s * 0.3, stroke);
            painter.circle_filled(c, s * 0.07, color);
            for (a, b) in [
                ((0.0, -0.48), (0.0, -0.16)),
                ((0.0, 0.16), (0.0, 0.48)),
                ((-0.48, 0.0), (-0.16, 0.0)),
                ((0.16, 0.0), (0.48, 0.0)),
            ] {
                painter.line_segment([p(a.0, a.1), p(b.0, b.1)], stroke);
            }
        }
        Icon::Check => {
            painter.line(
                vec![p(-0.34, 0.0), p(-0.1, 0.24), p(0.36, -0.24)],
                Stroke::new(w * 1.2, color),
            );
        }
        Icon::Swap => {
            painter.line_segment([p(-0.36, -0.14), p(0.36, -0.14)], stroke);
            painter.line(vec![p(0.18, -0.3), p(0.36, -0.14), p(0.18, 0.02)], stroke);
            painter.line_segment([p(0.36, 0.16), p(-0.36, 0.16)], stroke);
            painter.line(vec![p(-0.18, 0.0), p(-0.36, 0.16), p(-0.18, 0.32)], stroke);
        }
        Icon::Bench => {
            // Stoper: tarcza, wskazówka, przycisk u góry.
            painter.circle_stroke(p(0.0, 0.1), s * 0.34, stroke);
            painter.line_segment([p(0.0, 0.1), p(0.14, -0.06)], stroke);
            painter.circle_filled(p(0.0, 0.1), w, color);
            painter.line_segment([p(0.0, -0.24), p(0.0, -0.36)], stroke);
            painter.line_segment([p(-0.1, -0.38), p(0.1, -0.38)], stroke);
            painter.line_segment([p(0.26, -0.18), p(0.33, -0.25)], stroke);
        }
        Icon::Gauge => {
            arc(painter, p(0.0, 0.12), s * 0.4, PI, TAU, stroke);
            painter.line_segment([p(0.0, 0.12), p(0.22, -0.14)], stroke);
            painter.circle_filled(p(0.0, 0.12), w, color);
            painter.line_segment([p(-0.4, 0.12), p(-0.3, 0.12)], stroke);
            painter.line_segment([p(0.3, 0.12), p(0.4, 0.12)], stroke);
        }
        Icon::Rgb => {
            // Trzy nakładające się okręgi (mieszanie kolorów światła).
            painter.circle_stroke(p(0.0, -0.13), s * 0.22, stroke);
            painter.circle_stroke(p(-0.14, 0.11), s * 0.22, stroke);
            painter.circle_stroke(p(0.14, 0.11), s * 0.22, stroke);
        }
        Icon::Cube => {
            // Sześcian w rzucie izometrycznym.
            painter.line(
                vec![
                    p(0.0, -0.42),
                    p(0.36, -0.21),
                    p(0.36, 0.21),
                    p(0.0, 0.42),
                    p(-0.36, 0.21),
                    p(-0.36, -0.21),
                    p(0.0, -0.42),
                ],
                stroke,
            );
            painter.line(vec![p(-0.36, -0.21), p(0.0, 0.0), p(0.36, -0.21)], stroke);
            painter.line_segment([p(0.0, 0.0), p(0.0, 0.42)], stroke);
        }
        Icon::Sync => {
            // Dwa łuki ze strzałkami (synchronizacja, ponowny odczyt).
            let r = s * 0.34;
            for (from, to) in [(1.1 * PI, 1.85 * PI), (0.1 * PI, 0.85 * PI)] {
                arc(painter, c, r, from, to, stroke);
                let tip = c + vec2(to.cos(), to.sin()) * r;
                let dir = vec2(-to.sin(), to.cos());
                let side = vec2(to.cos(), to.sin());
                painter.add(Shape::convex_polygon(
                    vec![
                        tip + dir * s * 0.16,
                        tip + side * s * 0.12,
                        tip - side * s * 0.12,
                    ],
                    color,
                    Stroke::NONE,
                ));
            }
        }
        Icon::Monitor => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.42, -0.34), p(0.42, 0.2)),
                egui::CornerRadius::same((s * 0.06) as u8),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.line_segment([p(0.0, 0.2), p(0.0, 0.38)], stroke);
            painter.line_segment([p(-0.2, 0.38), p(0.2, 0.38)], stroke);
        }
        Icon::Code => {
            painter.line(vec![p(-0.14, -0.26), p(-0.4, 0.0), p(-0.14, 0.26)], stroke);
            painter.line(vec![p(0.14, -0.26), p(0.4, 0.0), p(0.14, 0.26)], stroke);
        }
        Icon::Clock => {
            painter.circle_stroke(c, s * 0.4, stroke);
            painter.line(vec![p(0.0, -0.24), p(0.0, 0.0), p(0.17, 0.1)], stroke);
        }
        Icon::Curve => {
            let pts = vec![p(-0.42, 0.26), p(-0.16, -0.04), p(0.06, 0.14), p(0.4, -0.26)];
            painter.line(pts.clone(), stroke);
            for pt in pts {
                painter.circle_filled(pt, w * 1.3, color);
            }
        }
        Icon::Flask => {
            painter.line(
                vec![
                    p(-0.1, -0.42),
                    p(-0.1, -0.1),
                    p(-0.36, 0.38),
                    p(0.36, 0.38),
                    p(0.1, -0.1),
                    p(0.1, -0.42),
                ],
                stroke,
            );
            painter.line_segment([p(-0.18, -0.42), p(0.18, -0.42)], stroke);
            painter.line_segment([p(-0.24, 0.16), p(0.24, 0.16)], stroke);
        }
        Icon::Save => {
            // Kartka z zagiętym rogiem.
            painter.line(
                vec![
                    p(-0.3, -0.42),
                    p(0.1, -0.42),
                    p(0.3, -0.22),
                    p(0.3, 0.42),
                    p(-0.3, 0.42),
                    p(-0.3, -0.42),
                ],
                stroke,
            );
            painter.line_segment([p(-0.14, 0.02), p(0.14, 0.02)], stroke);
            painter.line_segment([p(-0.14, 0.22), p(0.14, 0.22)], stroke);
        }
        Icon::Upload => {
            painter.line_segment([p(0.0, 0.14), p(0.0, -0.42)], stroke);
            painter.line(vec![p(-0.2, -0.2), p(0.0, -0.42), p(0.2, -0.2)], stroke);
            painter.line(
                vec![p(-0.38, 0.12), p(-0.38, 0.38), p(0.38, 0.38), p(0.38, 0.12)],
                stroke,
            );
        }
        Icon::Shield => {
            painter.line(
                vec![
                    p(0.0, -0.44),
                    p(0.36, -0.3),
                    p(0.36, 0.04),
                    p(0.22, 0.3),
                    p(0.0, 0.44),
                    p(-0.22, 0.3),
                    p(-0.36, 0.04),
                    p(-0.36, -0.3),
                    p(0.0, -0.44),
                ],
                stroke,
            );
            painter.line(vec![p(-0.15, 0.0), p(-0.03, 0.13), p(0.17, -0.11)], stroke);
        }
        Icon::Memory => {
            // Moduł pamięci ze stykami.
            painter.rect_stroke(
                Rect::from_min_max(p(-0.44, -0.22), p(0.44, 0.18)),
                egui::CornerRadius::same((s * 0.05) as u8),
                stroke,
                egui::StrokeKind::Middle,
            );
            for x in [-0.3, -0.15, 0.0, 0.15, 0.3] {
                painter.line_segment([p(x, 0.18), p(x, 0.34)], stroke);
            }
            for x in [-0.24, 0.0, 0.24] {
                painter.line_segment([p(x, -0.1), p(x, 0.04)], stroke);
            }
        }
        Icon::Database => {
            // Walec: elipsa u góry, półelipsy w środku i na dole.
            let ellipse = |cy: f32, from: f32, to: f32| {
                let n = 20;
                let pts: Vec<Pos2> = (0..=n)
                    .map(|i| {
                        let a = from + (to - from) * i as f32 / n as f32;
                        p(a.cos() * 0.34, cy + a.sin() * 0.12)
                    })
                    .collect();
                painter.line(pts, stroke);
            };
            ellipse(-0.28, 0.0, TAU);
            ellipse(0.0, 0.0, PI);
            ellipse(0.28, 0.0, PI);
            painter.line_segment([p(-0.34, -0.28), p(-0.34, 0.28)], stroke);
            painter.line_segment([p(0.34, -0.28), p(0.34, 0.28)], stroke);
        }
        Icon::Bus => {
            // Drzewko połączeń: węzeł u góry i trzy na dole.
            let node = |x: f32, y: f32| {
                painter.rect_stroke(
                    Rect::from_center_size(p(x, y), vec2(s * 0.2, s * 0.2)),
                    egui::CornerRadius::same(1),
                    stroke,
                    egui::StrokeKind::Middle,
                );
            };
            node(0.0, -0.32);
            for x in [-0.32, 0.0, 0.32] {
                node(x, 0.32);
                painter.line_segment([p(x, 0.0), p(x, 0.22)], stroke);
            }
            painter.line_segment([p(0.0, -0.22), p(0.0, 0.0)], stroke);
            painter.line_segment([p(-0.32, 0.0), p(0.32, 0.0)], stroke);
        }
        Icon::Driver => {
            // Okno programu: pasek tytułu z kropkami, w środku znaczniki </>.
            painter.rect_stroke(
                Rect::from_min_max(p(-0.44, -0.38), p(0.44, 0.38)),
                egui::CornerRadius::same((s * 0.07) as u8),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.line_segment([p(-0.44, -0.18), p(0.44, -0.18)], stroke);
            for x in [-0.32, -0.2] {
                painter.circle_filled(p(x, -0.28), w * 0.6, color);
            }
            painter.line(vec![p(-0.12, 0.0), p(-0.26, 0.1), p(-0.12, 0.2)], stroke);
            painter.line(vec![p(0.12, 0.0), p(0.26, 0.1), p(0.12, 0.2)], stroke);
            painter.line_segment([p(0.05, -0.04), p(-0.05, 0.24)], stroke);
        }
    }
}

fn arc(painter: &Painter, c: Pos2, r: f32, from: f32, to: f32, stroke: Stroke) {
    let n = 24;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = from + (to - from) * i as f32 / n as f32;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    painter.line(pts, stroke);
}

/// Ikona jako osobny element układu.
pub fn show(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint(ui.painter(), rect, icon, color);
    }
    response
}
