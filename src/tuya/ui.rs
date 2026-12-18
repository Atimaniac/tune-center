//! Interfejs gniazdka Tuya w zakładce POWER: kafelek całego stanowiska,
//! sekcja w karcie ustawień i okno parowania.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui::{self, Pos2, Rect, RichText, Stroke, Vec2};

use super::cloud::{self, Plug};
use super::live::{Reading, WINDOW};
use super::store::{self, Paired};
use super::Tuya;
use crate::i18n::tr;
use crate::theme::{self, accent, muted};

fn stat(ui: &mut egui::Ui, label: &str, value: String) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(RichText::new(label).size(11.0).color(muted()));
        ui.label(RichText::new(value).size(13.5).strong().color(theme::text()));
    });
}

fn ago(t: Instant) -> String {
    let s = t.elapsed().as_secs();
    if s < 60 {
        crate::trf!("zgłoszone {s} s temu", "reported {s} s ago")
    } else {
        crate::trf!("zgłoszone {} min temu", "reported {} min ago", s / 60)
    }
}

/// Kafelek całego stanowiska (gdy gniazdko jest sparowane).
pub fn plug_tile(ui: &mut egui::Ui, inner: Vec2, tuya: &Tuya, cpu_gpu_w: f32, today_kwh: Option<f64>) {
    let Some(p) = tuya.live.paired() else { return };
    let r = tuya.live.reading();
    theme::card(12, 14).show(ui, |ui| {
        ui.set_width(inner.x);
        ui.set_height(inner.y);
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("CAŁE STANOWISKO", "WHOLE DESK")).size(13.0).strong().color(theme::text()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    crate::history::badge(ui, "TUYA", theme::accent2());
                });
            });
            let via = if p.zigbee {
                crate::trf!("gniazdko {} · Zigbee, bramka {}", "plug {} · Zigbee, gateway {}", p.plug_name, p.host_ip)
            } else {
                crate::trf!("gniazdko {} · Wi-Fi, {}", "plug {} · Wi-Fi, {}", p.plug_name, p.host_ip)
            };
            ui.add(egui::Label::new(RichText::new(via).size(11.5).color(muted())).truncate());
            ui.add_space(4.0);
            // Główna wartość: świeże zgłoszenie gniazdka (do 2 min), a gdy go
            // nie ma - moc średnia z licznika energii (niezawodna); na końcu
            // ostatnia, zapamiętana wartość z bramki.
            let fresh = r.changed.is_some_and(|t| t.elapsed().as_secs() < 120);
            let avg = r.meter_avg();
            let shown = match (fresh, avg) {
                (false, Some((w, _))) => Some(w),
                _ => r.power_w,
            };
            let hint = tr(
                "Gniazdko Zigbee samo zgłasza moc rzadko i nieregularnie (czasem przez kilka minut wcale), a bramka podaje wtedy ostatnią zapamiętaną wartość. Dlatego, gdy zgłoszenie jest starsze niż 2 minuty, program pokazuje moc średnią z licznika energii - licznik rośnie co 10 Wh i jest zgłaszany niezawodnie.",
                "A Zigbee plug reports power rarely and irregularly on its own (sometimes not for minutes), and the gateway then gives the last stored value. So when the report is older than 2 minutes, the program shows the average power from the energy counter - the counter grows in 10 Wh steps and is reported reliably.",
            );
            ui.horizontal(|ui| {
                let w = shown.map_or("-".to_owned(), |w| format!("{w:.1} W"));
                ui.label(RichText::new(w).size(26.0).strong().color(accent())).on_hover_text(hint);
                let note = match (&r.error, fresh, avg, r.changed) {
                    (Some(e), ..) => RichText::new(e).size(11.5).color(theme::warn()),
                    (None, true, _, Some(t)) => RichText::new(ago(t)).size(11.5).color(muted()),
                    (None, false, Some((_, span)), _) => RichText::new(crate::trf!(
                        "średnio z licznika, ostatnie {} min",
                        "average from the counter, last {} min",
                        (span.as_secs() + 30) / 60
                    ))
                    .size(11.5)
                    .color(muted()),
                    (None, false, None, _) if r.power_w.is_some() => RichText::new(tr("ostatnia wartość z bramki", "last value from the gateway")).size(11.5).color(muted()),
                    _ => RichText::new(tr("łączenie…", "connecting…")).size(11.5).color(muted()),
                };
                ui.label(note).on_hover_text(hint);
            });
            if !fresh && avg.is_some() {
                if let Some(w) = r.power_w {
                    let when = r.changed.map_or(tr("wartość z bramki", "value from the gateway").to_owned(), ago);
                    ui.label(RichText::new(crate::trf!("gniazdko zgłosiło {w:.1} W ({when})", "the plug reported {w:.1} W ({when})")).size(11.0).color(muted()));
                }
            }
            ui.add_space(4.0);
            ui.columns(3, |cols| {
                stat(&mut cols[0], tr("Napięcie", "Voltage"), r.voltage_v.map_or("-".into(), |v| format!("{v:.1} V")));
                stat(&mut cols[1], tr("Prąd", "Current"), r.current_a.map_or("-".into(), |a| format!("{a:.2} A")));
                stat(&mut cols[2], tr("Dziś", "Today"), today_kwh.map_or("-".into(), |k| format!("{k:.2} kWh")));
            });
            ui.add_space(6.0);
            if let Some(w) = shown {
                ui.label(
                    RichText::new(crate::trf!(
                        "Reszta stanowiska: {:.0} W  (gniazdko − procesor − karta)",
                        "Rest of the desk: {:.0} W  (plug − CPU − card)",
                        (w - cpu_gpu_w).max(0.0)
                    ))
                    .size(11.5)
                    .color(muted()),
                );
            }
            ui.add_space(6.0);
            let h = (ui.available_height() - 18.0).max(24.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(inner.x, h), egui::Sense::hover());
            step_chart(ui.painter(), rect, &r);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("30 min temu", "30 min ago")).size(11.0).color(muted()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(tr("teraz", "now")).size(11.0).color(muted()));
                });
            });
        });
    });
}

/// Schodki zgłoszonych wartości z ostatnich 30 minut (kropka - nowa wartość).
fn step_chart(painter: &egui::Painter, rect: Rect, r: &Reading) {
    painter.rect_filled(rect, 6, theme::well());
    if r.history.is_empty() {
        return;
    }
    let max = r.history.iter().map(|p| p.1).fold(10.0f32, f32::max) * 1.15;
    let span = WINDOW.as_secs_f32();
    let x = |t: Instant| rect.right() - 6.0 - (rect.width() - 12.0) * (t.elapsed().as_secs_f32() / span).min(1.0);
    let y = |w: f32| rect.bottom() - 6.0 - (rect.height() - 12.0) * w / max;
    let mut line: Vec<Pos2> = Vec::new();
    for (i, (t, w)) in r.history.iter().enumerate() {
        let x0 = x(*t);
        let x1 = r.history.get(i + 1).map_or(rect.right() - 6.0, |n| x(n.0));
        painter.rect_filled(Rect::from_min_max(Pos2::new(x0, y(*w)), Pos2::new(x1, rect.bottom() - 6.0)), 0, accent().gamma_multiply(0.14));
        if let Some(prev) = line.last().copied() {
            line.push(Pos2::new(x0, prev.y));
        }
        line.push(Pos2::new(x0, y(*w)));
        line.push(Pos2::new(x1, y(*w)));
    }
    for (width, alpha) in [(5.0, 0.15), (2.0, 1.0)] {
        painter.add(egui::Shape::line(line.clone(), Stroke::new(width, accent().gamma_multiply(alpha))));
    }
    for (t, w) in &r.history {
        painter.circle_filled(Pos2::new(x(*t), y(*w)), 3.0, accent());
    }
}

/// Sekcja „Gniazdko Tuya” w karcie ustawień; `true` - zmiana ustawień.
pub fn settings_section(ui: &mut egui::Ui, tuya: &mut Tuya, count_kwh: &mut bool) -> bool {
    let mut changed = false;
    let paired = tuya.live.paired();
    let r = tuya.live.reading();
    ui.vertical(|ui| {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            crate::icons::show(ui, crate::icons::Icon::Power, 20.0, accent());
            ui.label(RichText::new(tr("Gniazdko Tuya", "Tuya plug")).size(14.0).color(theme::text()));
            match &paired {
                Some(p) => {
                    let color = if r.connected { theme::ok() } else if r.error.is_some() { theme::warn() } else { muted() };
                    theme::dot(ui, color);
                    ui.label(RichText::new(&p.plug_name).size(14.0).strong().color(theme::text()));
                }
                None => {
                    ui.label(RichText::new(tr("niepołączone", "not connected")).size(14.0).color(muted()));
                }
            }
        });
        match &paired {
            Some(p) => {
                let state = match (&r.error, r.connected) {
                    (Some(e), _) => e.clone(),
                    (None, true) => crate::trf!("lokalnie przez {}, bez chmury", "locally via {}, without the cloud", p.host_ip),
                    (None, false) => tr("łączenie…", "connecting…").to_owned(),
                };
                ui.label(RichText::new(state).size(12.0).color(muted()));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .checkbox(count_kwh, RichText::new(tr("Licz kWh z gniazdka (całe stanowisko)", "Count kWh from the plug (whole desk)")).size(13.5))
                        .on_hover_text(tr(
                            "Kafelki DZIŚ, TEN TYDZIEŃ i ŁĄCZNIE liczą zużycie z licznika gniazdka - całe stanowisko, także gdy program był zamknięty. Wyłączone: tylko procesor i karta.",
                            "The TODAY, THIS WEEK and TOTAL tiles count usage from the plug's counter - the whole desk, also while the program was closed. Off: only the CPU and card.",
                        ))
                        .changed()
                    {
                        changed = true;
                    }
                    if theme::primary_button(ui, Some(crate::icons::Icon::Sync), tr("Zmień…", "Change…"), true).clicked() {
                        tuya.pairing.open_with(paired.as_ref());
                    }
                });
            }
            None => {
                ui.label(RichText::new(tr("całe stanowisko z gniazdka z pomiarem", "the whole desk from a metering plug")).size(12.0).color(muted()));
                ui.add_space(6.0);
                if theme::primary_button(ui, Some(crate::icons::Icon::Sync), tr("Połącz z Tuya…", "Connect to Tuya…"), true).clicked() {
                    tuya.pairing.open_with(None);
                }
            }
        }
    });
    changed
}

#[derive(Default)]
enum Job {
    #[default]
    Idle,
    Fetching,
    /// Mierniki z konta i urządzenia znalezione w sieci (id, ip, wersja).
    List(Vec<Plug>, Vec<(String, String, String)>),
    Error(String),
}

/// Okno parowania.
#[derive(Default)]
pub struct Pairing {
    open: bool,
    id: String,
    secret: String,
    region: usize,
    /// Klucze zapisane przy poprzednim parowaniu (bez pokazywania).
    saved: Option<(String, String, String)>,
    job: Arc<Mutex<Job>>,
    selected: Option<usize>,
    message: Option<String>,
}

impl Pairing {
    pub fn open_with(&mut self, paired: Option<&Paired>) {
        self.open = true;
        self.message = None;
        self.selected = None;
        self.saved = paired.and_then(Paired::cloud);
        if let Some((region, _, _)) = &self.saved {
            self.region = cloud::REGIONS.iter().position(|r| r.0 == region).unwrap_or(0);
        }
        *self.job.lock().unwrap() = Job::Idle;
    }

    fn fetch(&mut self, ctx: &egui::Context) {
        let (region, id, secret) = match &self.saved {
            Some(s) if self.id.trim().is_empty() && self.secret.trim().is_empty() => (cloud::REGIONS[self.region].0.to_owned(), s.1.clone(), s.2.clone()),
            _ => (cloud::REGIONS[self.region].0.to_owned(), self.id.clone(), self.secret.clone()),
        };
        *self.job.lock().unwrap() = Job::Fetching;
        let (job, ctx) = (self.job.clone(), ctx.clone());
        crate::spawn("tuya-pair", move || {
            let found = std::thread::scope(|s| {
                let net = s.spawn(|| super::protocol::discover(7));
                let plugs = cloud::plugs(&region, &id, &secret);
                (plugs, net.join().unwrap_or_default())
            });
            *job.lock().unwrap() = match found {
                (Ok(p), net) => Job::List(p, net),
                (Err(e), _) => Job::Error(e),
            };
            ctx.request_repaint();
        });
    }

    fn credentials(&self) -> (String, String, String) {
        match &self.saved {
            Some(s) if self.id.trim().is_empty() && self.secret.trim().is_empty() => (cloud::REGIONS[self.region].0.to_owned(), s.1.clone(), s.2.clone()),
            _ => (cloud::REGIONS[self.region].0.to_owned(), self.id.trim().to_owned(), self.secret.trim().to_owned()),
        }
    }
}

/// Okno parowania (gdy otwarte).
pub fn window(ctx: &egui::Context, tuya: &mut Tuya) {
    if !tuya.pairing.open {
        return;
    }
    let mut open = true;
    let mut close = false;
    egui::Window::new(RichText::new(tr("Połącz z miernikiem Tuya", "Connect to a Tuya meter")).size(17.0).strong())
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(560.0)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            let pr = &mut tuya.pairing;
            ui.spacing_mut().item_spacing.y = 8.0;
            step(ui, "1", tr("Klucze projektu z iot.tuya.com (zakładka Overview)", "Project keys from iot.tuya.com (Overview tab)"));
            let busy = matches!(*pr.job.lock().unwrap(), Job::Fetching);
            egui::Grid::new("tuya-keys").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                let hint = if pr.saved.is_some() { tr("zapisany - zostaw puste", "saved - leave empty") } else { "" };
                ui.label("Access ID");
                ui.add_enabled(!busy, egui::TextEdit::singleline(&mut pr.id).hint_text(hint).desired_width(300.0));
                ui.end_row();
                ui.label("Access Secret");
                ui.add_enabled(!busy, egui::TextEdit::singleline(&mut pr.secret).password(true).hint_text(if hint.is_empty() { tr("nie jest pokazywany", "not shown") } else { hint }).desired_width(300.0));
                ui.end_row();
                ui.label(tr("Centrum danych", "Data center"));
                let name = |i: usize| tr(cloud::REGIONS[i].1, cloud::REGIONS[i].2);
                egui::ComboBox::from_id_salt("tuya-dc").width(300.0).selected_text(name(pr.region)).show_ui(ui, |ui| {
                    for i in 0..cloud::REGIONS.len() {
                        ui.selectable_value(&mut pr.region, i, name(i));
                    }
                });
                ui.end_row();
            });
            let ready = !pr.id.trim().is_empty() && !pr.secret.trim().is_empty() || pr.saved.is_some();
            ui.horizontal(|ui| {
                if theme::primary_button(ui, Some(crate::icons::Icon::Download), tr("Pobierz urządzenia", "Get devices"), ready && !busy).clicked() {
                    pr.selected = None;
                    pr.message = None;
                    pr.fetch(ui.ctx());
                }
                if busy {
                    ui.spinner();
                    ui.label(RichText::new(tr("chmura Tuya i szukanie bramki w sieci…", "Tuya cloud and looking for the gateway on the network…")).size(12.5).color(muted()));
                }
            });

            let job = pr.job.lock().unwrap();
            match &*job {
                Job::Error(e) => {
                    ui.label(RichText::new(e).color(theme::warn()));
                }
                Job::List(plugs, net) => {
                    ui.add_space(4.0);
                    step(ui, "2", tr("Wybierz gniazdko, przez które zasilany jest komputer", "Choose the plug that powers the computer"));
                    for (i, p) in plugs.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.radio(pr.selected == Some(i), RichText::new(&p.name).size(14.0)).clicked() {
                                pr.selected = Some(i);
                            }
                            if let Some(w) = p.power_w {
                                ui.label(RichText::new(format!("{w:.1} W")).size(13.0).color(accent()));
                            }
                            let via = if p.zigbee { crate::trf!("· za bramką {}", "· behind gateway {}", p.host_name) } else { tr("· Wi-Fi", "· Wi-Fi").to_owned() };
                            let lan = net.iter().any(|n| n.0 == p.host_id);
                            ui.label(RichText::new(via).size(12.0).color(muted()));
                            if !p.online {
                                ui.label(RichText::new(tr("offline", "offline")).size(12.0).color(theme::warn()));
                            } else if !lan {
                                ui.label(RichText::new(tr("nie widać w sieci", "not seen on the network")).size(12.0).color(theme::warn()));
                            }
                        });
                    }
                }
                _ => {}
            }
            let picked = match (&*job, pr.selected) {
                (Job::List(plugs, net), Some(i)) => plugs.get(i).cloned().map(|p| (p.clone(), net.iter().find(|n| n.0 == p.host_id).cloned())),
                _ => None,
            };
            drop(job);
            ui.add_space(4.0);
            theme::info(
                ui,
                tr(
                    "Program tylko czyta pomiary - niczego nie włącza ani nie wyłącza. Klucze są zapisane zaszyfrowane, tylko dla Twojego konta Windows. Po połączeniu odczyt idzie lokalnie przez bramkę, chmura nie jest już potrzebna.",
                    "The program only reads measurements - it turns nothing on or off. The keys are stored encrypted, only for your Windows account. Once connected, readings go locally through the gateway and the cloud is no longer needed.",
                ),
            );
            if let Some(m) = &pr.message {
                ui.label(RichText::new(m).color(theme::warn()));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, Some(crate::icons::Icon::Check), tr("Połącz", "Connect"), picked.is_some()).clicked() {
                    if let Some((plug, lan)) = &picked {
                        match lan {
                            None => pr.message = Some(tr("Urządzenia nie widać w sieci lokalnej - sprawdź, czy komputer i bramka są w tej samej sieci.", "The device is not visible on the local network - check that the computer and the gateway are on the same network.").to_owned()),
                            Some((_, _, v)) if v != "3.3" => pr.message = Some(crate::trf!("Protokół {v} nie jest jeszcze obsługiwany (obsługiwany: 3.3).", "Protocol {v} is not supported yet (supported: 3.3).")),
                            Some((_, ip, v)) => {
                                let (region, id, secret) = pr.credentials();
                                match store::from_plug(plug, ip, v, &region, &id, &secret).and_then(|p| tuya.live.set(Some(p))) {
                                    Ok(()) => close = true,
                                    Err(e) => pr.message = Some(e),
                                }
                            }
                        }
                    }
                }
                if ui.button(RichText::new(tr("Anuluj", "Cancel")).size(14.0)).clicked() {
                    close = true;
                }
                if tuya.live.paired().is_some() && ui.button(RichText::new(tr("Odłącz gniazdko", "Disconnect plug")).size(14.0)).clicked() {
                    let _ = tuya.live.set(None);
                    close = true;
                }
            });
        });
    if !open || close {
        let pr = &mut tuya.pairing;
        pr.open = false;
        pr.id.clear();
        pr.secret.clear();
    }
}

fn step(ui: &mut egui::Ui, n: &str, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
        ui.painter().circle_stroke(r.center(), 10.0, Stroke::new(1.5, theme::glow()));
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, n, egui::FontId::proportional(13.0), theme::glow());
        ui.label(RichText::new(text).size(14.0).strong().color(theme::text()));
    });
}
