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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Serwer danych działa.
    pub enabled: bool,
    pub port: u16,
    /// Dostęp z sieci lokalnej (Wi-Fi) z kodem dostępu.
    pub lan: bool,
    /// Kod dostępu dla urządzeń z sieci (6 cyfr; tworzony przy pierwszym użyciu).
    pub key: String,
    /// Przekierowanie portu na tablety podłączone po USB (`adb reverse`).
    pub usb: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: false, port: DEFAULT_PORT, lan: true, key: String::new(), usb: false }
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
    /// Moc zmierzona w gniazdku Tuya (cały zestaw, nie suma podzespołów).
    pub plug_w: Option<f32>,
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
        d.filter(|d| !d.dlss.is_empty()).map(|d| json!(crate::osd::dlss_text(&d.dlss))).unwrap_or(Value::Null),
    );
    // NVIDIA Reflex gry: "1", "2 Frame Warp" albo "brak", z wersją biblioteki; bez odczytu - null.
    always(
        &mut out,
        Metric::text("game.reflex", "Reflex", fps),
        d.filter(|d| d.reflex != crate::osd::Reflex::Unknown)
            .map(|d| json!(crate::osd::reflex_values(d.reflex, d.reflex_lib.as_deref()).join(" · ")))
            .unwrap_or(Value::Null),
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
    optional(&mut out, seen, Metric::number("plug.power", tr("Moc", "Power"), tr("Gniazdko", "Wall plug"), "W", 0), num(input.plug_w));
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

/// Nazwa reguły zapory Windows dla serwera.
const FIREWALL_RULE: &str = "Tune Center Screen";

/// Reguła zapory Windows: ruch przychodzący na port serwera (TCP i UDP
/// wyszukiwania), tylko z sieci lokalnej. Wymaga uprawnień administratora.
#[cfg(windows)]
fn firewall_rule(port: u16) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let netsh = |args: &[String]| {
        std::process::Command::new("netsh").args(args).creation_flags(0x0800_0000).output().map_err(|e| e.to_string())
    };
    let name = format!("name={FIREWALL_RULE}");
    // Stara reguła (np. dla innego portu) jest usuwana; jej brak to nie błąd.
    let _ = netsh(&["advfirewall".into(), "firewall".into(), "delete".into(), "rule".into(), name.clone()]);
    for protocol in ["TCP", "UDP"] {
        let out = netsh(&[
            "advfirewall".into(),
            "firewall".into(),
            "add".into(),
            "rule".into(),
            name.clone(),
            "dir=in".into(),
            "action=allow".into(),
            format!("protocol={protocol}"),
            format!("localport={port}"),
            "remoteip=localsubnet".into(),
            "profile=any".into(),
        ])?;
        if !out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            return Err(if text.is_empty() { format!("netsh: {}", out.status) } else { text });
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn firewall_rule(_port: u16) -> Result<(), String> {
    Err("Windows only".into())
}

/// Wynik dodawania reguły zapory (w tle).
type FirewallSlot = std::sync::Arc<std::sync::Mutex<Option<Result<u16, String>>>>;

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
    firewall: FirewallSlot,
    /// Reguła zapory czeka na udany start serwera.
    rule_wanted: bool,
    elevated: bool,
    /// Tryb `--demo`: nic nie jest uruchamiane.
    disabled: bool,
}

impl Companion {
    pub fn new(demo: bool, elevated: bool) -> Self {
        Self {
            board: Board::default(),
            server: None,
            applied: None,
            error: None,
            usb: None,
            published: None,
            seen: HashSet::new(),
            firewall: Default::default(),
            rule_wanted: false,
            elevated,
            disabled: demo,
        }
    }

    /// Uruchamia albo zatrzymuje serwer i USB według ustawień; wołane z
    /// pętli programu (tanie, gdy nic się nie zmieniło). `true` - ustawienia
    /// uzupełnione (nowy kod dostępu) i trzeba je zapisać.
    pub fn sync(&mut self, s: &mut Settings) -> bool {
        if self.disabled {
            return false;
        }
        let mut changed = false;
        if s.lan && s.key.is_empty() {
            s.key = server::new_key();
            changed = true;
        }
        let retry = self.error.as_ref().is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(10));
        if self.applied.as_ref() == Some(&*s) && !retry {
            return changed;
        }
        let key = |a: &Settings| (a.enabled, a.port, a.lan, a.key.clone());
        let server_changed = self.applied.as_ref().map(key) != Some(key(s));
        if server_changed || retry || (s.enabled && self.server.is_none()) {
            self.server = None;
            self.error = None;
            if s.enabled {
                let info = server::Info { version: env!("CARGO_PKG_VERSION").to_owned(), lang: crate::i18n::code, name: computer_name() };
                let access = server::Access { lan: s.lan, key: s.key.clone() };
                match Server::start(s.port, self.board.clone(), info, access) {
                    Ok(server) => self.server = Some(server),
                    Err(e) => {
                        self.error = Some((crate::trf!("Nie udało się uruchomić serwera na porcie {}: {e}", "Could not start the server on port {}: {e}", s.port), Instant::now()))
                    }
                }
            }
        }
        // Zapora: reguła dodawana sama przy włączeniu sieci lokalnej lub
        // zmianie portu, gdy program ma uprawnienia administratora.
        let lan_before = self.applied.as_ref().map(|a| (a.enabled && a.lan, a.port));
        if lan_before.is_some() && lan_before != Some((s.enabled && s.lan, s.port)) {
            self.rule_wanted = s.enabled && s.lan;
        }
        if self.rule_wanted && self.elevated && self.server.is_some() {
            self.rule_wanted = false;
            self.add_firewall_rule(s.port);
        }
        self.applied = Some(s.clone());
        let usb_port = (s.enabled && s.usb && self.server.is_some()).then_some(s.port);
        if usb_port.is_some() && self.usb.is_none() {
            self.usb = Some(adb::Usb::start());
        }
        if let Some(usb) = &self.usb {
            usb.set(usb_port);
        }
        changed
    }

    fn add_firewall_rule(&self, port: u16) {
        let slot = self.firewall.clone();
        if let Ok(mut s) = slot.lock() {
            *s = None;
        }
        crate::spawn("companion-firewall", move || {
            let result = firewall_rule(port).map(|_| port);
            if let Ok(mut s) = slot.lock() {
                *s = Some(result);
            }
        });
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
        let before = s.clone();
        ui.label(RichText::new(tr("Drugi ekran - tablet lub telefon (Wi-Fi albo USB)", "Second screen - a tablet or phone (Wi-Fi or USB)")).strong().color(accent()));
        ui.label(
            RichText::new(tr(
                "Program udostępnia swoje odczyty (FPS, 1% low, temperatury, moc, zegary, wentylatory) aplikacji Tune Center Screen na Androidzie albo przeglądarce - co pokazać, wybiera się na urządzeniu. Serwer tylko podaje odczyty, niczego nie zmienia w komputerze. Klatki są mierzone także bez nakładki, tylko gdy urządzenie jest połączone.",
                "The program shares its readings (FPS, 1% low, temperatures, power, clocks, fans) with the Tune Center Screen app on Android or a browser - what to show is chosen on the device. The server only gives readings and changes nothing in the computer. Frames are measured even without the overlay, only while a device is connected.",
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
            ui.checkbox(&mut s.lan, tr("Przez Wi-Fi (sieć lokalna, z kodem dostępu)", "Over Wi-Fi (local network, with an access code)"));
            ui.checkbox(&mut s.usb, tr("Przez kabel USB (ADB, wymaga debugowania USB)", "Over a USB cable (ADB, needs USB debugging)"));
        });

        if !s.enabled {
            return *s != before;
        }
        if let Some((e, _)) = &self.error {
            ui.label(RichText::new(e).color(warn()));
            return *s != before;
        }
        let Some(server) = &self.server else { return *s != before };
        let port = server.port();
        let n = self.board.streams();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Serwer działa.", "Server running.")).color(ok()));
            if n > 0 {
                ui.label(RichText::new(crate::trf!("Połączone ekrany: {n}", "Screens connected: {n}")).color(ok()));
            }
        });

        if s.lan {
            ui.add_space(4.0);
            egui::Grid::new("companion_lan").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                ui.label(tr("Komputer:", "Computer:"));
                let address = server::lan_address().map(|ip| format!("{ip}:{port}")).unwrap_or_else(|| tr("brak sieci", "no network").to_owned());
                ui.label(RichText::new(format!("{}   ({address})", computer_name())).strong());
                ui.end_row();
                ui.label(tr("Kod dostępu:", "Access code:"));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&s.key).strong().size(20.0).color(accent()));
                    if ui
                        .small_button(tr("Nowy kod", "New code"))
                        .on_hover_text(tr("Urządzenia ze starym kodem stracą dostęp.", "Devices with the old code lose access."))
                        .clicked()
                    {
                        s.key = server::new_key();
                    }
                });
                ui.end_row();
            });
            ui.label(
                RichText::new(tr(
                    "Na tablecie: aplikacja Tune Center Screen > Szukaj komputerów > wybierz ten komputer i wpisz kod. Tablet i komputer muszą być w tej samej sieci. Albo w przeglądarce dowolnego urządzenia: adres komputera z dopiskiem /?key=KOD.",
                    "On the tablet: the Tune Center Screen app > Find computers > pick this computer and enter the code. The tablet and the computer must be on the same network. Or in any device's browser: the computer's address followed by /?key=CODE.",
                ))
                .small()
                .color(muted()),
            );
            ui.horizontal_wrapped(|ui| {
                let state = self.firewall.lock().ok().and_then(|f| f.clone());
                if ui
                    .add_enabled(self.elevated, egui::Button::new(tr("Zezwól w zaporze Windows", "Allow in Windows Firewall")))
                    .on_hover_text(tr(
                        "Dodaje regułę zapory Windows: połączenia na port serwera tylko z sieci lokalnej. Bez niej zapora może blokować tablet.",
                        "Adds a Windows Firewall rule: connections to the server port from the local network only. Without it the firewall may block the tablet.",
                    ))
                    .clicked()
                {
                    self.add_firewall_rule(port);
                }
                match state {
                    Some(Ok(p)) if p == port => {
                        ui.label(RichText::new(tr("reguła zapory dodana", "firewall rule added")).color(ok()));
                    }
                    Some(Err(e)) => {
                        ui.label(RichText::new(e).color(warn()));
                    }
                    _ if !self.elevated => {
                        ui.label(RichText::new(tr("wymaga uprawnień administratora", "needs administrator rights")).color(muted()));
                    }
                    _ => {}
                }
            });
        }
        if s.usb {
            self.usb_status(ui, port);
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
                    "USB: połączono ({}). W aplikacji Tune Center Screen wybierz \"USB\" (adres 127.0.0.1, port {port}).",
                    "USB: connected ({}). In the Tune Center Screen app choose \"USB\" (address 127.0.0.1, port {port}).",
                    list.join(", ")
                ),
                ok(),
            ),
            adb::State::Error(e) => (format!("USB: {e}"), warn()),
        };
        ui.label(RichText::new(text).color(color));
    }
}

/// Nazwa komputera (Windows: COMPUTERNAME).
fn computer_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "PC".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input<'a>(gpu: &'a crate::gpu::backend::Monitor, game: Option<Game<'a>>, temps: &'a [crate::sensors::Tile]) -> Input<'a> {
        Input { game, gpu, gpu_name: Some("RTX 4070"), cpu_temp: Some(70.4), temps, power: &[], power_total: None, plug_w: None, fans: &[] }
    }

    #[test]
    fn catalog_is_stable_and_sticky() {
        let mut seen = HashSet::new();
        let mut gpu = crate::gpu::backend::Monitor::default();
        let temps = [crate::sensors::Tile { title: "Pamięć RAM", hw: "DDR5".into(), value: 41.0, note: String::new() }];
        let first = readings(&input(&gpu, None, &temps), &mut seen);
        let ids: Vec<&str> = first.iter().map(|(m, _)| m.id.as_str()).collect();
        assert!(ids.contains(&"fps.avg") && ids.contains(&"cpu.temp") && ids.contains(&"temp.pamiec_ram_ddr5"));
        assert!(!ids.contains(&"gpu.hotspot"));
        assert!(first.iter().find(|(m, _)| m.id == "fps.avg").unwrap().1.is_null());

        gpu.hotspot_c = Some(80.0);
        let data = crate::osd::Data { fps: Some(144.0), dlss: vec![crate::osd::Dlss::new(crate::nvcp::upscalers::Kind::Dlss, "", Some([310, 5, 0, 0])), crate::osd::Dlss::new(crate::nvcp::upscalers::Kind::DlssFg, "FG ", Some([310, 4, 0, 0]))], ..Default::default() };
        let second = readings(&input(&gpu, Some(Game { name: "Test", data: &data }), &temps), &mut seen);
        let value = |list: &[(Metric, Value)], id: &str| list.iter().find(|(m, _)| m.id == id).map(|(_, v)| v.clone());
        assert_eq!(value(&second, "fps.avg"), Some(json!(144.0)));
        assert_eq!(value(&second, "game.dlss"), Some(json!("4.5 (310.5.0) · FG 4 (310.4.0)")));
        // Reflex bez odczytu to null; z odczytem - wersja i biblioteka.
        assert_eq!(value(&second, "game.reflex"), Some(Value::Null));
        let with_reflex = crate::osd::Data { reflex: crate::osd::Reflex::FrameWarp, reflex_lib: Some("SL 2.14.16".into()), ..data.clone() };
        let fourth = readings(&input(&gpu, Some(Game { name: "Test", data: &with_reflex }), &temps), &mut seen);
        assert_eq!(value(&fourth, "game.reflex"), Some(json!("2 Frame Warp · SL 2.14.16")));
        assert_eq!(value(&second, "gpu.hotspot"), Some(json!(80.0)));

        // Hotspot znika na chwilę - zostaje w katalogu z wartością null.
        gpu.hotspot_c = None;
        let third = readings(&input(&gpu, None, &temps), &mut seen);
        assert_eq!(value(&third, "gpu.hotspot"), Some(Value::Null));

        // Gniazdko: na liście dopiero po pierwszym odczycie, bez połączenia null.
        assert_eq!(value(&third, "plug.power"), None);
        let plug = readings(&Input { plug_w: Some(312.0), ..input(&gpu, None, &temps) }, &mut seen);
        assert_eq!(value(&plug, "plug.power"), Some(json!(312.0)));
        let lost = readings(&input(&gpu, None, &temps), &mut seen);
        assert_eq!(value(&lost, "plug.power"), Some(Value::Null));
    }
}
