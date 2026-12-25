//! Pip-Boy 3000 Mk V (The Wand Company) podłączony kablem USB jako dodatkowy
//! ekran z odczytami programu.
//!
//! Pip-Boy to komputerek z interpreterem JavaScript (Espruino) na porcie
//! szeregowym. Program wysyła mu ekran `osd.js`, a potem co sekundę odczyty.
//! Ekran działa tylko w pamięci RAM: na kartę SD i do firmware nic nie jest
//! zapisywane. Port obsługuje osobny wątek.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::companion::server::Metric;
use crate::i18n::tr;
use crate::panel::proto::Lines;
use crate::panel::CpuLoad;
use crate::theme::{accent, muted, ok, warn};

/// Port USB Pip-Boya.
const VID: u16 = 0x0483;
const PID: u16 = 0xA4F1;
const BAUD: u32 = 115_200;
/// Wiersze na zakładkach KARTA i SYSTEM.
const ROWS: usize = 6;
/// Tyle znaków mieści wiersz listy (opis, odstęp i wartość).
const ROW_CHARS: usize = 26;
/// Tyle znaków mieszczą pola stopki: dwa z odczytami.
const FOOT_CHARS: [usize; 2] = [11, 15];
/// Tyle czeka się na odpowiedź Pip-Boya.
const REPLY: Duration = Duration::from_secs(5);

const SCREEN: &str = include_str!("osd.js");
/// Czy po drugiej stronie jest Pip-Boy z potrzebnymi funkcjami.
const PROBE: &str = "print('TC'+(global.Pip&&Pip.blitImage&&typeof showMainMenu=='function'?'P':'X'))";
const LOADED: &str = "print('TC'+(global.tc?'L':'E'))";
/// Zamknięcie ekranu, tak jak wciśnięciem lewego pokrętła.
const CLOSE: &str = "if(global.tc)Pip.emit('knob1',0)";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    /// Identyfikatory odczytów na zakładce KARTA; pusty - wolny wiersz.
    pub card: Vec<String>,
    /// Identyfikatory odczytów na zakładce SYSTEM.
    pub system: Vec<String>,
    /// Dwa odczyty w stopce, obok zegara.
    pub foot: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let list = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect();
        Self {
            enabled: false,
            card: list(&["gpu.mem_used", "gpu.power", "gpu.core_clock", "gpu.hotspot", "gpu.mem_temp", "gpu.fan"]),
            system: list(&["ram.used", "cpu.power", "power.total", "plug.power", "sys.uptime", ""]),
            foot: list(&["gpu.power", "gpu.mem_used"]),
        }
    }
}

impl Settings {
    /// Stała liczba wierszy, także po ręcznej zmianie pliku ustawień.
    fn repair(&mut self) {
        self.card.resize_with(ROWS, Default::default);
        self.system.resize_with(ROWS, Default::default);
        self.foot.resize_with(FOOT_CHARS.len(), Default::default);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Link {
    #[default]
    Off,
    NoDevice,
    /// Port otwarty, trwa wgrywanie ekranu.
    Starting(String),
    Connected(String),
    /// Ekran zamknięty na Pip-Boyu; wraca po przycisku albo po podłączeniu.
    Closed,
    Error(String),
}

#[derive(Default)]
struct Shared {
    enabled: bool,
    /// Ekran w bieżącym języku.
    code: String,
    data: String,
    /// Rośnie przy każdych nowych danych.
    data_no: u64,
    link: Link,
}

/// Odczyt w postaci dla ekranu i listy wyboru.
#[derive(Clone, Debug, PartialEq)]
struct Reading {
    id: String,
    short: String,
    full: String,
    value: Option<f32>,
    /// Wartość z jednostką, np. "45 W"; "--" bez odczytu.
    text: String,
}

pub struct PipBoy {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    published: Option<Instant>,
    readings: Vec<Reading>,
    seen: HashSet<String>,
    cpu: CpuLoad,
    disabled: bool,
}

impl PipBoy {
    /// `disabled` - tryb `--demo`, port nie jest otwierany.
    pub fn new(disabled: bool) -> Self {
        Self {
            shared: Default::default(),
            stop: Default::default(),
            worker: None,
            published: None,
            readings: Vec::new(),
            seen: HashSet::new(),
            cpu: CpuLoad::default(),
            disabled,
        }
    }

    /// Włącza albo wyłącza obsługę portu według ustawień.
    pub fn sync(&mut self, s: &Settings, wake: impl Fn() + Send + 'static) {
        if self.disabled {
            return;
        }
        if let Ok(mut shared) = self.shared.lock() {
            shared.enabled = s.enabled;
        }
        if s.enabled && self.worker.is_none() {
            let (shared, stop) = (self.shared.clone(), self.stop.clone());
            self.worker = Some(crate::spawn("pipboy", move || run(&shared, &stop, wake)));
        }
    }

    /// Koniec programu: zamyka ekran na Pip-Boyu, żeby wróciło jego menu.
    /// Czeka najwyżej sekundę.
    pub fn close(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let end = Instant::now() + Duration::from_secs(1);
            while !worker.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    pub fn connected(&self) -> bool {
        self.shared.lock().is_ok_and(|s| matches!(s.link, Link::Connected(_)))
    }

    pub fn due(&self, s: &Settings) -> bool {
        s.enabled && !self.disabled && self.published.is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
    }

    /// Lista znanych odczytów dla `companion::readings`.
    pub fn seen(&mut self) -> &mut HashSet<String> {
        &mut self.seen
    }

    pub fn publish(&mut self, s: &mut Settings, readings: Vec<(Metric, Value)>) {
        self.published = Some(Instant::now());
        s.repair();
        self.readings = list(readings, self.cpu.read(), memory(), uptime());
        // SAFETY: odczyt czasu lokalnego bez argumentów.
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let data = data(s, &self.readings, &format!("{:02}:{:02}", t.wHour, t.wMinute));
        if let Ok(mut shared) = self.shared.lock() {
            shared.code = code();
            shared.data = data;
            shared.data_no += 1;
        }
    }

    /// Ustawienia w zakładce OSD; `true` - coś się zmieniło.
    pub fn ui(&mut self, ui: &mut egui::Ui, s: &mut Settings) -> bool {
        s.repair();
        let before = s.clone();
        ui.label(RichText::new(tr("Pip-Boy 3000 Mk V (USB)", "Pip-Boy 3000 Mk V (USB)")).strong().color(accent()));
        ui.label(
            RichText::new(tr(
                "Odczyty na ekranie Pip-Boya. Górne pokrętło zmienia zakładkę, wciśnięcie lewego wraca do zwykłego menu. Ekran działa tylko w pamięci Pip-Boya: na jego kartę SD i do firmware nic nie jest zapisywane.",
                "Readings on the Pip-Boy screen. The top knob changes the tab, pressing the left one returns to the normal menu. The screen runs only in the Pip-Boy's memory: nothing is written to its SD card or firmware.",
            ))
            .small()
            .color(muted()),
        );
        ui.add_space(4.0);
        ui.add_enabled_ui(!self.disabled, |ui| {
            ui.checkbox(&mut s.enabled, tr("Używaj Pip-Boya", "Use the Pip-Boy"));
        });
        if s.enabled {
            self.status(ui);
            ui.add_space(6.0);
            egui::Grid::new("pipboy_rows").num_columns(3).spacing([12.0, 5.0]).show(ui, |ui| {
                ui.label("");
                for text in [tr("Zakładka KARTA", "CARD tab"), tr("Zakładka SYSTEM", "SYSTEM tab")] {
                    ui.label(RichText::new(text).small().color(muted()));
                }
                ui.end_row();
                for i in 0..ROWS {
                    ui.label(format!("{}.", i + 1));
                    self.choice(ui, ("pipboy_card", i), &mut s.card[i]);
                    self.choice(ui, ("pipboy_system", i), &mut s.system[i]);
                    ui.end_row();
                }
                ui.label(tr("Stopka", "Footer"));
                for (i, id) in s.foot.iter_mut().enumerate() {
                    self.choice(ui, ("pipboy_foot", i), id);
                }
                ui.end_row();
            });
            ui.label(
                RichText::new(tr(
                    "Zakładka GRA zawsze pokazuje FPS, 1% low oraz temperaturę i użycie procesora i karty. Wiersze bez odczytu na tym komputerze są pomijane.",
                    "The GAME tab always shows FPS, 1% low and the temperature and usage of the processor and graphics card. Rows with no such reading on this PC are skipped.",
                ))
                .small()
                .color(muted()),
            );
        }
        let changed = *s != before;
        if changed {
            self.published = None;
        }
        changed
    }

    fn status(&self, ui: &mut egui::Ui) {
        let link = self.shared.lock().map(|s| s.link.clone()).unwrap_or_default();
        let closed = link == Link::Closed;
        let (text, color) = match link {
            Link::Off => (tr("Uruchamianie...", "Starting...").to_owned(), muted()),
            Link::NoDevice => (tr("Nie widać Pip-Boya. Podłącz go kablem USB i włącz.", "No Pip-Boy found. Connect it with a USB cable and turn it on.").to_owned(), muted()),
            Link::Starting(port) => (crate::trf!("{port}: uruchamiam ekran...", "{port}: starting the screen..."), muted()),
            Link::Connected(port) => (crate::trf!("Połączono ({port}).", "Connected ({port})."), ok()),
            Link::Closed => (tr("Ekran zamknięty na Pip-Boyu. Wróci po ponownym podłączeniu albo po naciśnięciu przycisku.", "The screen was closed on the Pip-Boy. It returns after reconnecting or with the button.").to_owned(), muted()),
            Link::Error(e) => (e, warn()),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(text).color(color));
            if closed && ui.button(tr("Pokaż na Pip-Boyu", "Show on the Pip-Boy")).clicked() {
                if let Ok(mut s) = self.shared.lock() {
                    s.link = Link::Off;
                }
            }
        });
    }

    fn choice(&self, ui: &mut egui::Ui, salt: (&str, usize), id: &mut String) {
        let selected = match self.readings.iter().find(|r| r.id == *id) {
            Some(r) => r.full.clone(),
            None if id.is_empty() => "-".to_owned(),
            None => {
                let name = default_name(id);
                crate::trf!("{name} (brak odczytu)", "{name} (no reading)")
            }
        };
        egui::ComboBox::from_id_salt(salt).width(240.0).selected_text(selected).show_ui(ui, |ui| {
            ui.selectable_value(id, String::new(), "-");
            for r in &self.readings {
                ui.selectable_value(id, r.id.clone(), &r.full);
            }
        });
    }
}

/// Nazwa odczytu z ustawień domyślnych, którego ten komputer nie podaje.
fn default_name(id: &str) -> &str {
    match id {
        "gpu.mem_used" => tr("GPU: Pamięć zajęta", "GPU: Memory used"),
        "gpu.power" => tr("GPU: Moc", "GPU: Power"),
        "gpu.core_clock" => tr("GPU: Zegar rdzenia", "GPU: Core clock"),
        "gpu.hotspot" => "GPU: Hotspot",
        "gpu.mem_temp" => tr("GPU: Temperatura pamięci", "GPU: Memory temperature"),
        "gpu.fan" => tr("GPU: Wentylator", "GPU: Fan"),
        "cpu.power" => tr("CPU: Moc", "CPU: Power"),
        "power.total" => tr("Moc: Razem", "Power: Total"),
        "plug.power" => tr("Gniazdko: Moc", "Wall plug: Power"),
        other => other,
    }
}

/// Odczyty programu oraz pamięć RAM (zajęta, cała; GB) i czas pracy Windows.
fn list(readings: Vec<(Metric, Value)>, cpu_load: Option<f32>, ram: Option<(f32, f32)>, uptime: Duration) -> Vec<Reading> {
    let entries = crate::panel::entries(readings, cpu_load);
    let vram_total = entries.iter().find(|e| e.id == "gpu.mem_total").and_then(|e| e.value);
    let of_total = |used: f32, total: f32| format!("{used:.1} / {total:.0} GB");
    let mut out: Vec<Reading> = entries
        .into_iter()
        .map(|e| {
            let value = e.value.filter(|v| v.is_finite());
            let text = match (value, vram_total) {
                (None, _) => "--".to_owned(),
                (Some(v), Some(total)) if e.id == "gpu.mem_used" => of_total(v, total),
                (Some(v), _) => {
                    let gap = if e.unit.is_empty() || e.unit == "%" { "" } else { " " };
                    format!("{v:.*}{gap}{}", e.decimals as usize, e.unit)
                }
            };
            let short = if e.id == "power.total" { tr("Moc razem", "Total power").to_owned() } else { e.short };
            Reading { id: e.id, short, full: e.full, value, text }
        })
        .collect();
    if let Some((used, total)) = ram {
        let full = tr("System: Pamięć RAM zajęta (GB)", "System: RAM used (GB)");
        out.push(Reading { id: "ram.used".into(), short: "RAM".into(), full: full.into(), value: Some(used), text: of_total(used, total) });
    }
    let min = uptime.as_secs() / 60;
    out.push(Reading {
        id: "sys.uptime".into(),
        short: tr("Czas pracy", "Uptime").into(),
        full: tr("System: Czas pracy Windows", "System: Windows uptime").into(),
        value: None,
        text: format!("{}d {:02}:{:02}", min / 1440, min / 60 % 24, min % 60),
    });
    out
}

/// Zajęta i cała pamięć RAM w GB.
fn memory() -> Option<(f32, f32)> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: struktura z ustawionym rozmiarem żyje do końca wywołania.
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    let gb = |b: u64| b as f32 / (1u64 << 30) as f32;
    Some((gb(m.ullTotalPhys.saturating_sub(m.ullAvailPhys)), gb(m.ullTotalPhys)))
}

fn uptime() -> Duration {
    // SAFETY: odczyt licznika bez argumentów.
    Duration::from_millis(unsafe { windows::Win32::System::SystemInformation::GetTickCount64() })
}

/// Czcionki Pip-Boya mają tylko ASCII: polskie litery tracą ogonki, a reszta
/// (np. znak stopnia) znika. Dzięki temu do interpretera nie trafia też żaden
/// znak sterujący.
fn ascii(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            ' '..='~' => Some(c),
            'ą' => Some('a'),
            'ć' => Some('c'),
            'ę' => Some('e'),
            'ł' => Some('l'),
            'ń' => Some('n'),
            'ó' => Some('o'),
            'ś' => Some('s'),
            'ź' | 'ż' => Some('z'),
            'Ą' => Some('A'),
            'Ć' => Some('C'),
            'Ę' => Some('E'),
            'Ł' => Some('L'),
            'Ń' => Some('N'),
            'Ó' => Some('O'),
            'Ś' => Some('S'),
            'Ź' | 'Ż' => Some('Z'),
            _ => None,
        })
        .collect()
}

/// Dane jednego odświeżenia ekranu (opis pól w `osd.js`).
fn data(s: &Settings, readings: &[Reading], clock: &str) -> String {
    let find = |id: &str| readings.iter().find(|r| r.id == id);
    let whole = |id: &str| find(id).and_then(|r| r.value).map(|v| v.round() as i64);
    let label = |r: &Reading, card: bool| {
        // Na zakładce karty "GPU" przy każdym opisie nic nie wnosi.
        let short = if card { r.short.strip_prefix("GPU ").unwrap_or(&r.short) } else { &r.short };
        ascii(&short.to_uppercase())
    };
    let rows = |ids: &[String], card: bool| -> Vec<Value> {
        ids.iter()
            .filter_map(|id| find(id))
            .map(|r| {
                let value = ascii(&r.text);
                let room = ROW_CHARS.saturating_sub(value.len() + 1);
                json!([label(r, card).chars().take(room).collect::<String>().trim_end(), value])
            })
            .collect()
    };
    let foot = |i: usize| {
        let Some(r) = s.foot.get(i).and_then(|id| find(id)) else { return String::new() };
        // Bez "/ całość": pole stopki jest wąskie.
        let value = match r.text.split_once(" / ") {
            Some((used, _)) => format!("{used} GB"),
            None => ascii(&r.text),
        };
        // Moc i zegar karty podpisane krótko, np. "GPU 45 W".
        let name = if r.id.starts_with("gpu.") && r.id != "gpu.mem_used" { "GPU".to_owned() } else { label(r, false) };
        let room = FOOT_CHARS[i].saturating_sub(value.len() + 1);
        let name: String = name.chars().take(room).collect();
        format!("{} {value}", name.trim_end()).trim_start().to_owned()
    };
    json!({
        "f": whole("fps.avg"),
        "l": whole("fps.low1"),
        "c": [whole("cpu.temp"), whole("cpu.usage")],
        "g": [whole("gpu.temp"), whole("gpu.usage")],
        "k": rows(&s.card, true),
        "s": rows(&s.system, false),
        "b": [foot(0), foot(1), clock.to_owned()],
    })
    .to_string()
}

/// Ekran w jednej linii, z napisami w bieżącym języku.
fn code() -> String {
    let texts = [
        tr("GRA", "GAME"),
        tr("KARTA", "CARD"),
        "SYSTEM",
        tr("BRAK SYGNALU", "NO SIGNAL"),
        tr("CZEKAM NA TUNE CENTER", "WAITING FOR TUNE CENTER"),
    ];
    let body: Vec<&str> = SCREEN.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).collect();
    format!("{}({})", body.join(" "), json!(texts))
}

/// Połączenie z Pip-Boyem; w testach udawane.
trait Wire {
    fn write(&self, data: &[u8]) -> Result<(), String>;
    /// 0 - w czasie oczekiwania nic nie przyszło.
    fn read(&self, buf: &mut [u8]) -> Result<usize, String>;
}

impl Wire for crate::rgb::serial::Port {
    fn write(&self, data: &[u8]) -> Result<(), String> {
        self.write_all(data)
    }
    fn read(&self, buf: &mut [u8]) -> Result<usize, String> {
        crate::rgb::serial::Port::read(self, buf)
    }
}

/// Jedno polecenie dla interpretera; znak 0x10 na początku linii wyłącza jej
/// powtarzanie w odpowiedzi.
fn send(wire: &impl Wire, line: &str) -> Result<(), String> {
    // Kawałkami: interpreter wstrzymuje odbiór, gdy ma pełny bufor.
    for part in format!("\x10{line}\n").as_bytes().chunks(256) {
        wire.write(part)?;
    }
    Ok(())
}

/// Wysyła polecenie i czeka na znak po "TC" w odpowiedzi. `None` - brak
/// odpowiedzi w terminie albo koniec pracy.
fn ask(wire: &impl Wire, line: &str, limit: Duration, enabled: &impl Fn() -> bool) -> Result<Option<char>, String> {
    send(wire, line)?;
    let end = Instant::now() + limit;
    let mut lines = Lines::default();
    let mut buf = [0u8; 256];
    while enabled() && Instant::now() < end {
        let n = wire.read(&mut buf)?;
        for reply in lines.push(&buf[..n]) {
            // Powtórzone polecenie ma po "TC" cudzysłów, a nie literę.
            if let Some(c) = reply.split("TC").skip(1).filter_map(|r| r.chars().next()).find(char::is_ascii_alphanumeric) {
                return Ok(Some(c));
            }
        }
    }
    Ok(None)
}

/// Dlaczego skończyło się połączenie.
#[derive(Debug, PartialEq)]
enum End {
    /// Wyłączone w ustawieniach albo koniec programu.
    Disabled,
    /// Ekran zamknięty na Pip-Boyu.
    Closed,
}

/// Jedno połączenie: rozpoznanie Pip-Boya, wgranie ekranu i odczyty.
fn session(wire: &impl Wire, name: &str, shared: &Mutex<Shared>, limit: Duration, enabled: &impl Fn() -> bool, set: &impl Fn(Link)) -> Result<End, String> {
    let silent = || crate::trf!("{name}: Pip-Boy nie odpowiada. Jeśli to się powtarza, wyłącz go i włącz.", "{name}: the Pip-Boy does not respond. If this repeats, turn it off and on.");
    match ask(wire, PROBE, limit, enabled)? {
        Some('P') => {}
        Some(_) => return Err(crate::trf!("{name}: to urządzenie nie ma funkcji Pip-Boya 3000 Mk V.", "{name}: this device lacks the Pip-Boy 3000 Mk V functions.")),
        None if !enabled() => return Ok(End::Disabled),
        None => {
            // Niedokończona linia po przerwanym połączeniu: Ctrl+C ją czyści.
            wire.write(b"\x03\n")?;
            return Err(silent());
        }
    }
    let (mut loaded, mut sent_no) = (String::new(), 0);
    while enabled() {
        let Ok((code, data, no)) = shared.lock().map(|s| (s.code.clone(), s.data.clone(), s.data_no)) else { break };
        if no == sent_no {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        // Pierwszy raz albo po zmianie języka.
        if loaded != code {
            send(wire, &code)?;
            match ask(wire, LOADED, limit, enabled)? {
                Some('L') => {}
                Some(_) => return Err(crate::trf!("{name}: ekran nie uruchomił się na Pip-Boyu.", "{name}: the screen did not start on the Pip-Boy.")),
                None => break,
            }
            loaded = code;
        }
        match ask(wire, &format!("print('TC'+(global.tc?(tc({data}),1):0))"), limit, enabled)? {
            Some('1') => set(Link::Connected(name.to_owned())),
            Some(_) => return Ok(End::Closed),
            None => break,
        }
        sent_no = no;
    }
    if enabled() {
        return Err(silent());
    }
    send(wire, CLOSE)?;
    Ok(End::Disabled)
}

/// Wątek portu: szuka Pip-Boya, trzyma połączenie i wznawia je po odłączeniu.
fn run(shared: &Mutex<Shared>, stop: &AtomicBool, wake: impl Fn()) {
    use crate::rgb::serial::{find_port, OpenError, Port};
    let set = |link: Link| {
        let changed = shared.lock().is_ok_and(|mut s| std::mem::replace(&mut s.link, link.clone()) != link);
        if changed {
            wake();
        }
    };
    let enabled = || !stop.load(Ordering::Relaxed) && shared.lock().is_ok_and(|s| s.enabled);
    while !stop.load(Ordering::Relaxed) {
        let closed = shared.lock().is_ok_and(|s| s.link == Link::Closed);
        if !enabled() {
            set(Link::Off);
        } else {
            match find_port(VID, PID) {
                None => set(Link::NoDevice),
                // Zamknięty pokrętłem: zostaje w spokoju do odłączenia.
                Some(_) if closed => {}
                Some(name) => {
                    let result = match Port::open(&name, BAUD, 100) {
                        Ok(port) => {
                            port.clear_input();
                            // Przy ponawianiu zostaje na widoku powód błędu.
                            if !shared.lock().is_ok_and(|s| matches!(s.link, Link::Error(_))) {
                                set(Link::Starting(name.clone()));
                            }
                            let end = session(&port, &name, shared, REPLY, &enabled, &set);
                            let _ = port.flush();
                            end
                        }
                        Err(OpenError::Busy) => Err(crate::trf!("{name} jest zajęty przez inny program.", "{name} is used by another program.")),
                        Err(OpenError::Other(e)) => Err(e),
                    };
                    match result {
                        Ok(End::Disabled) => set(Link::Off),
                        Ok(End::Closed) => set(Link::Closed),
                        Err(e) => set(Link::Error(e)),
                    }
                }
            }
        }
        // Przerwa przed następną próbą.
        for _ in 0..10 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests;
