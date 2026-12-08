//! Drugi ekran: odczyty programu (FPS, temperatury, moc, wentylatory...)
//! udostępniane tabletowi albo telefonowi podłączonemu po USB lub
//! przeglądarce. Program tylko podaje dane - co i jak pokazać, wybiera się
//! na urządzeniu. Szczegóły API w `server.rs`.

pub mod adb;
pub mod server;

use std::collections::HashSet;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::i18n::{tr, tr_dyn};
use crate::theme::{accent, muted, ok, warn};
use server::{slug, Board, Metric, Server};

/// Domyślny port serwera.
pub const DEFAULT_PORT: u16 = 47800;

/// Ustawienia drugiego ekranu w pliku ustawień programu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Serwer danych działa.
    pub enabled: bool,
    pub port: u16,
    /// Przekierowanie portu na tablety podłączone po USB (`adb reverse`).
    pub usb: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: false, port: DEFAULT_PORT, usb: true }
    }
}

/// Gra i odczyty klatek z OSD.
pub struct Game<'a> {
    pub name: &'a str,
    pub data: &'a crate::osd::Data,
}

/// Wszystko, co program wie w tej chwili.
pub struct Input<'a> {
    pub game: Option<Game<'a>>,
    pub gpu: &'a crate::gpu::backend::Monitor,
    pub gpu_name: Option<&'a str>,
    pub cpu_temp: Option<f32>,
    /// Kafelki temperatur zakładki SENSORS.
    pub temps: &'a [crate::sensors::Tile],
    /// Wiersze zakładki POWER i suma.
    pub power: &'a [crate::power::Row],
    pub power_total: Option<f32>,
    pub fans: &'a [crate::bridge::Fan],
}

/// Zbiera odczyty. Odczyt, którego komputer nie podaje, pojawia się w
/// katalogu dopiero po pierwszej wartości i potem już w nim zostaje
/// (`seen`), żeby lista na tablecie nie skakała przy chwilowym braku.
pub fn readings(input: &Input, seen: &mut HashSet<String>) -> Vec<(Metric, Value)> {
    let mut out: Vec<(Metric, Value)> = Vec::new();
    let num = |v: Option<f32>| v.filter(|v| v.is_finite()).map(|v| json!(v)).unwrap_or(Value::Null);
    // Odczyt zawsze w katalogu.
    let always = |out: &mut Vec<(Metric, Value)>, m: Metric, v: Value| out.push((m, v));
    // Odczyt w katalogu od pierwszej wartości.
    let optional = |out: &mut Vec<(Metric, Value)>, seen: &mut HashSet<String>, m: Metric, v: Value| {
        if !v.is_null() {
            seen.insert(m.id.clone());
        }
        if seen.contains(&m.id) {
            out.push((m, v));
        }
    };

    // Gra: klatki tylko w trakcie gry (pomiar to część OSD).
    let fps = tr("Gra", "Game");
    let d = input.game.as_ref().map(|g| g.data);
    always(&mut out, Metric::number("fps.avg", "FPS", fps, "", 0), num(d.and_then(|d| d.fps)));
    always(&mut out, Metric::number("fps.low1", "1% low", fps, "", 0), num(d.and_then(|d| d.low)));
    always(&mut out, Metric::number("fps.hitches", tr("Zacięcia", "Hitches"), fps, "", 0), d.and_then(|d| d.hitches).map(|v| json!(v)).unwrap_or(Value::Null));
    always(&mut out, Metric::text("game.name", tr("Gra", "Game"), fps), input.game.as_ref().map(|g| json!(g.name)).unwrap_or(Value::Null));
    always(
        &mut out,
        Metric::text("game.dlss", "DLSS", fps),
        d.filter(|d| !d.dlss.is_empty()).map(|d| json!(d.dlss.join(" · "))).unwrap_or(Value::Null),
    );

    // Karta graficzna (wprost ze sterownika).
    let g = input.gpu;
    let gpu = "GPU";
    let gpu_temp = g.details.core_precise_c.or(g.temp_c.map(|t| t as f32));
    always(&mut out, Metric::text("gpu.name", tr("Karta", "Card"), gpu), input.gpu_name.map(|n| json!(n)).unwrap_or(Value::Null));
    always(&mut out, Metric::number("gpu.usage", tr("Użycie", "Usage"), gpu, "%", 0), g.usage_pct.map(|v| json!(v)).unwrap_or(Value::Null));
    always(&mut out, Metric::number("gpu.temp", tr("Temperatura", "Temperature"), gpu, "°C", 0), num(gpu_temp));
    optional(&mut out, seen, Metric::number("gpu.hotspot", "Hotspot", gpu, "°C", 0), num(g.hotspot_c));
    optional(&mut out, seen, Metric::number("gpu.mem_temp", tr("Temperatura pamięci", "Memory temperature"), gpu, "°C", 0), num(g.details.mem_temp_c));
    optional(
        &mut out,
        seen,
        Metric::number("gpu.mem_used", tr("Pamięć zajęta", "Memory used"), gpu, "GB", 1),
        num(g.details.mem_used_mb.map(|v| v as f32 / 1024.0)),
    );
    optional(
        &mut out,
        seen,
        Metric::number("gpu.mem_total", tr("Pamięć", "Memory"), gpu, "GB", 0),
        num(g.details.mem_total_mb.map(|v| v as f32 / 1024.0)),
    );
    optional(&mut out, seen, Metric::number("gpu.core_clock", tr("Zegar rdzenia", "Core clock"), gpu, "MHz", 0), num(g.core_mhz));
    optional(&mut out, seen, Metric::number("gpu.mem_clock", tr("Zegar pamięci", "Memory clock"), gpu, "MHz", 0), num(g.mem_mhz));
    optional(&mut out, seen, Metric::number("gpu.voltage", tr("Napięcie", "Voltage"), gpu, "mV", 0), num(g.voltage_mv));
    optional(&mut out, seen, Metric::number("gpu.power", tr("Moc", "Power"), gpu, "W", 0), num(g.power_w));
    optional(&mut out, seen, Metric::number("gpu.fan", tr("Wentylator", "Fan"), gpu, "%", 0), g.fan_pct.map(|v| json!(v)).unwrap_or(Value::Null));
    optional(&mut out, seen, Metric::number("gpu.fan_rpm", tr("Wentylator", "Fan"), gpu, "rpm", 0), g.fan_rpm.map(|v| json!(v)).unwrap_or(Value::Null));

    // Procesor: temperatura z kafelków SENSORS, moc z zakładki POWER.
    let cpu = "CPU";
    always(&mut out, Metric::number("cpu.temp", tr("Temperatura", "Temperature"), cpu, "°C", 0), num(input.cpu_temp));
    let cpu_power = input.power.iter().find(|r| r.title == "Procesor").map(|r| r.watts);
    optional(&mut out, seen, Metric::number("cpu.power", tr("Moc", "Power"), cpu, "W", 0), num(cpu_power));

    // Wszystkie temperatury, moc podzespołów i wentylatory płyty.
    let named = |title: &'static str, hw: &str| if hw.is_empty() { tr_dyn(title).to_owned() } else { format!("{} ({hw})", tr_dyn(title)) };
    let temps = tr("Temperatury", "Temperatures");
    for t in input.temps {
        let id = format!("temp.{}", slug(&format!("{} {}", t.title, t.hw)));
        always(&mut out, Metric::number(&id, &named(t.title, &t.hw), temps, "°C", 0), num(Some(t.value)));
    }
    let power = tr("Moc", "Power");
    for r in input.power {
        let id = format!("power.{}", slug(&format!("{} {}", r.title, r.hw)));
        always(&mut out, Metric::number(&id, &named(r.title, &r.hw), power, "W", 0), num(Some(r.watts)));
    }
    optional(&mut out, seen, Metric::number("power.total", tr("Razem", "Total"), power, "W", 0), num(input.power_total.filter(|w| *w > 0.0)));
    let fans = tr("Wentylatory", "Fans");
    for f in input.fans {
        let id = format!("fan.{}", slug(&f.id));
        let name = if f.name.is_empty() { &f.id } else { &f.name };
        if f.rpm.is_some() {
            always(&mut out, Metric::number(&id, name, fans, "rpm", 0), num(f.rpm));
        }
        if f.percent.is_some() {
            always(&mut out, Metric::number(&format!("{id}.pct"), name, fans, "%", 0), num(f.percent));
        }
    }
    out
}

/// Serwer, połączenie USB i panel ustawień.
pub struct Companion {
    board: Board,
    server: Option<Server>,
    /// Ustawienia, według których działa serwer.
    applied: Option<Settings>,
    /// Błąd uruchomienia (np. port zajęty) i kiedy można spróbować ponownie.
    error: Option<(String, Instant)>,
    usb: Option<adb::Usb>,
    published: Option<Instant>,
    seen: HashSet<String>,
    /// Tryb `--demo`: nic nie jest uruchamiane.
    disabled: bool,
}

impl Companion {
    pub fn new(demo: bool) -> Self {
        Self { board: Board::default(), server: None, applied: None, error: None, usb: None, published: None, seen: HashSet::new(), disabled: demo }
    }

    /// Uruchamia albo zatrzymuje serwer i USB według ustawień; wołane z
    /// pętli programu (tanie, gdy nic się nie zmieniło).
    pub fn sync(&mut self, s: &Settings) {
        if self.disabled {
            return;
        }
        let retry = self.error.as_ref().is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(10));
        if self.applied != Some(*s) || retry {
            let port_changed = self.applied.map(|a| (a.enabled, a.port)) != Some((s.enabled, s.port));
            if port_changed || retry || (s.enabled && self.server.is_none()) {
                self.server = None;
                self.error = None;
                if s.enabled {
                    let info = server::Info { version: env!("CARGO_PKG_VERSION").to_owned(), lang: crate::i18n::code };
                    match Server::start(s.port, self.board.clone(), info) {
                        Ok(server) => self.server = Some(server),
                        Err(e) => {
                            self.error = Some((crate::trf!("Nie udało się uruchomić serwera na porcie {}: {e}", "Could not start the server on port {}: {e}", s.port), Instant::now()))
                        }
                    }
                }
            }
            self.applied = Some(*s);
            let usb_port = (s.enabled && s.usb && self.server.is_some()).then_some(s.port);
            if usb_port.is_some() && self.usb.is_none() {
                self.usb = Some(adb::Usb::start());
            }
            if let Some(usb) = &self.usb {
                usb.set(usb_port);
            }
        }
    }

    /// Ktoś odbiera odczyty - wtedy OSD mierzy klatki także bez nakładki.
    pub fn active(&self) -> bool {
        self.server.is_some() && self.board.active()
    }

    /// Pora na nowe odczyty (dwa razy na sekundę, tylko przy działającym serwerze).
    pub fn due(&self) -> bool {
        self.server.is_some() && self.published.is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
    }

    pub fn publish(&mut self, input: &Input) {
        self.published = Some(Instant::now());
        let readings = readings(input, &mut self.seen);
        self.board.publish(readings);
    }

    /// Panel w zakładce OSD; `true`, gdy ustawienia się zmieniły.
    pub fn ui(&mut self, ui: &mut egui::Ui, s: &mut Settings) -> bool {
        let before = *s;
        ui.label(RichText::new(tr("Drugi ekran - tablet lub telefon po USB", "Second screen - a tablet or phone over USB")).strong().color(accent()));
        ui.label(
            RichText::new(tr(
                "Program udostępnia swoje odczyty (FPS, 1% low, temperatury, moc, zegary, wentylatory) urządzeniu podłączonemu kablem USB - co pokazać, wybiera się na urządzeniu. Serwer słucha tylko na tym komputerze (127.0.0.1); tablet łączy się z nim przez ADB (adb reverse), więc nie trzeba Wi-Fi. Klatki są mierzone także bez nakładki, tylko gdy urządzenie jest połączone.",
                "The program shares its readings (FPS, 1% low, temperatures, power, clocks, fans) with a device connected by a USB cable - what to show is chosen on the device. The server listens on this computer only (127.0.0.1); the tablet reaches it through ADB (adb reverse), so no Wi-Fi is needed. Frames are measured even without the overlay, only while a device is connected.",
            ))
            .small()
            .color(muted()),
        );
        ui.add_space(4.0);
        ui.add_enabled_ui(!self.disabled, |ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.enabled, tr("Udostępniaj odczyty", "Share readings"));
                ui.separator();
                ui.label(tr("Port:", "Port:"));
                ui.add(egui::DragValue::new(&mut s.port).range(1024..=65535).speed(0.0));
                if s.port != DEFAULT_PORT && ui.small_button(tr("domyślny", "default")).clicked() {
                    s.port = DEFAULT_PORT;
                }
            });
            ui.checkbox(&mut s.usb, tr("Łącz tablety po USB (ADB)", "Connect tablets over USB (ADB)"));
        });

        if s.enabled {
            if let Some((e, _)) = &self.error {
                ui.label(RichText::new(e).color(warn()));
            } else if let Some(server) = &self.server {
                let url = format!("http://127.0.0.1:{}/", server.port());
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tr("Serwer działa:", "Server running:")).color(ok()));
                    ui.hyperlink_to(&url, &url).on_hover_text(tr("Podgląd w przeglądarce na tym komputerze.", "A preview in the browser on this computer."));
                    let n = self.board.streams();
                    if n > 0 {
                        ui.label(RichText::new(crate::trf!("połączone ekrany: {n}", "screens connected: {n}")).color(ok()));
                    }
                });
            }
            if s.usb {
                self.usb_status(ui, s.port);
            }
        }
        *s != before
    }

    fn usb_status(&self, ui: &mut egui::Ui, port: u16) {
        let state = self.usb.as_ref().map(adb::Usb::state).unwrap_or_default();
        let (text, color) = match &state {
            adb::State::Off | adb::State::Starting => (tr("USB: szukanie urządzeń...", "USB: looking for devices...").to_owned(), muted()),
            adb::State::NoAdb => (
                tr(
                    "USB: nie znaleziono adb.exe. Pobierz Android SDK Platform Tools i rozpakuj folder platform-tools obok programu (albo dodaj go do PATH).",
                    "USB: adb.exe not found. Download Android SDK Platform Tools and unpack the platform-tools folder next to the program (or add it to PATH).",
                )
                .to_owned(),
                warn(),
            ),
            adb::State::NoDevice => (
                tr(
                    "USB: brak urządzenia. Na tablecie: Ustawienia > Informacje o tablecie > 7 razy \"Numer kompilacji\", potem Opcje programisty > Debugowanie USB.",
                    "USB: no device. On the tablet: Settings > About tablet > tap \"Build number\" 7 times, then Developer options > USB debugging.",
                )
                .to_owned(),
                muted(),
            ),
            adb::State::Unauthorized => (
                tr("USB: zezwól na debugowanie USB w okienku na ekranie tabletu (zaznacz \"Zawsze zezwalaj\").", "USB: allow USB debugging in the prompt on the tablet screen (tick \"Always allow\").").to_owned(),
                warn(),
            ),
            adb::State::Connected(list) => (
                crate::trf!(
                    "USB: połączono ({}). Na tablecie otwórz http://localhost:{port}/ albo aplikację Tune Center Screen.",
                    "USB: connected ({}). On the tablet open http://localhost:{port}/ or the Tune Center Screen app.",
                    list.join(", ")
                ),
                ok(),
            ),
            adb::State::Error(e) => (format!("USB: {e}"), warn()),
        };
        ui.label(RichText::new(text).color(color));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input<'a>(gpu: &'a crate::gpu::backend::Monitor, game: Option<Game<'a>>, temps: &'a [crate::sensors::Tile]) -> Input<'a> {
        Input { game, gpu, gpu_name: Some("RTX 4070"), cpu_temp: Some(70.4), temps, power: &[], power_total: None, fans: &[] }
    }

    #[test]
    fn catalog_is_stable_and_sticky() {
        let mut seen = HashSet::new();
        let mut gpu = crate::gpu::backend::Monitor::default();
        let temps = [crate::sensors::Tile { title: "Pamięć RAM", hw: "DDR5".into(), value: 41.0 }];
        let first = readings(&input(&gpu, None, &temps), &mut seen);
        let ids: Vec<&str> = first.iter().map(|(m, _)| m.id.as_str()).collect();
        assert!(ids.contains(&"fps.avg") && ids.contains(&"cpu.temp") && ids.contains(&"temp.pamiec_ram_ddr5"));
        assert!(!ids.contains(&"gpu.hotspot"));
        assert!(first.iter().find(|(m, _)| m.id == "fps.avg").unwrap().1.is_null());

        gpu.hotspot_c = Some(80.0);
        let data = crate::osd::Data { fps: Some(144.0), dlss: vec!["310.4.0".into(), "FG 310.4.0".into()], ..Default::default() };
        let second = readings(&input(&gpu, Some(Game { name: "Test", data: &data }), &temps), &mut seen);
        let value = |list: &[(Metric, Value)], id: &str| list.iter().find(|(m, _)| m.id == id).map(|(_, v)| v.clone());
        assert_eq!(value(&second, "fps.avg"), Some(json!(144.0)));
        assert_eq!(value(&second, "game.dlss"), Some(json!("310.4.0 · FG 310.4.0")));
        assert_eq!(value(&second, "gpu.hotspot"), Some(json!(80.0)));

        // Hotspot znika na chwilę - zostaje w katalogu z wartością null.
        gpu.hotspot_c = None;
        let third = readings(&input(&gpu, None, &temps), &mut seen);
        assert_eq!(value(&third, "gpu.hotspot"), Some(Value::Null));
    }
}
