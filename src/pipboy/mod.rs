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

use crate::bridge::Fan;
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

/// Najwięcej profili i wentylatorów na zakładce STEROWANIE.
const PROFILES: usize = 12;
const FANS: usize = 8;
/// Tak długo komunikat po naciśnięciu przycisku zastępuje stopkę.
const NOTE: Duration = Duration::from_secs(3);
/// Tyle znaków mieści komunikat.
const NOTE_CHARS: usize = 34;

const SCREEN: &str = include_str!("osd.js");
/// Czy po drugiej stronie jest Pip-Boy z potrzebnymi funkcjami.
const PROBE: &str = "print('TC'+(global.Pip&&Pip.blitImage&&typeof showMainMenu=='function'?'P':'X'))";
const LOADED: &str = "print('TC'+(global.tc?'L':'E'))";
/// Zamknięcie ekranu z dowolnej zakładki.
const CLOSE: &str = "if(global.tc)tc.x()";

/// Co robi przycisk PLAY.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    #[default]
    Nothing,
    NextProfile,
    PreviousProfile,
    /// Start i stop pomiaru na stronie FPS.
    Fps,
    /// Nakładka OSD w grze.
    Osd,
}

impl Action {
    const ALL: [Action; 5] = [Action::Nothing, Action::NextProfile, Action::PreviousProfile, Action::Fps, Action::Osd];

    fn name(self) -> &'static str {
        match self {
            Action::Nothing => tr("nic", "nothing"),
            Action::NextProfile => tr("następny profil wentylatorów", "next fan profile"),
            Action::PreviousProfile => tr("poprzedni profil wentylatorów", "previous fan profile"),
            Action::Fps => tr("start / stop pomiaru FPS", "start / stop the FPS measurement"),
            Action::Osd => tr("włącz / wyłącz OSD w grze", "turn the in-game OSD on / off"),
        }
    }
}

/// Zdarzenie z Pip-Boya (linie `TC!...`, opis w `osd.js`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    Profile(usize),
    Fan(usize, u32),
    Play,
}

/// Polecenie dla programu.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Profile(String),
    Fan(String, f32),
    Do(Action),
}

/// Stan sterowania wentylatorami dla zakładki STEROWANIE.
pub struct Control<'a> {
    pub profiles: Vec<String>,
    pub active: &'a str,
    pub fans: &'a [Fan],
    /// Obroty ustawione z ekranu na biurku.
    pub manual: &'a std::collections::HashMap<String, f32>,
}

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
    /// Zakładka STEROWANIE i przycisk PLAY.
    pub control: bool,
    pub play: Action,
}

impl Default for Settings {
    fn default() -> Self {
        let list = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect();
        Self {
            enabled: false,
            card: list(&["gpu.mem_used", "gpu.power", "gpu.core_clock", "gpu.hotspot", "gpu.mem_temp", "gpu.fan"]),
            system: list(&["ram.used", "cpu.power", "power.total", "plug.power", "sys.uptime", ""]),
            foot: list(&["gpu.power", "gpu.mem_used"]),
            control: false,
            play: Action::Fps,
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
    events: Vec<Event>,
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
    /// Profile i wentylatory w kolejności z ekranu. Wentylatory tylko
    /// przybywają, więc numer z Pip-Boya zawsze wskazuje ten sam.
    profiles: Vec<String>,
    fans: Vec<Fan>,
    note: Option<(String, Instant)>,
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
            profiles: Vec::new(),
            fans: Vec::new(),
            note: None,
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

    /// Obroty ustawione z Pip-Boya jeszcze obowiązują.
    pub fn controls(&self, s: &Settings) -> bool {
        s.enabled && s.control && self.connected()
    }

    /// Polecenia z Pip-Boya. Po nich ekran odświeża się od razu.
    pub fn commands(&mut self, s: &Settings) -> Vec<Command> {
        let events = self.shared.lock().map(|mut s| std::mem::take(&mut s.events)).unwrap_or_default();
        if events.is_empty() || !s.control {
            return Vec::new();
        }
        self.published = None;
        events.into_iter().filter_map(|e| self.command(s, e)).collect()
    }

    fn command(&self, s: &Settings, e: Event) -> Option<Command> {
        match e {
            Event::Profile(i) => self.profiles.get(i).cloned().map(Command::Profile),
            Event::Fan(i, pct) => {
                let fan = self.fans.get(i)?;
                Some(Command::Fan(fan.id.clone(), pct.clamp(crate::panel::fan_min(fan), 100) as f32))
            }
            Event::Play => Some(s.play).filter(|a| *a != Action::Nothing).map(Command::Do),
        }
    }

    /// Nazwa wentylatora do komunikatu.
    pub fn fan_name(&self, id: &str) -> String {
        self.fans.iter().find(|f| f.id == id).map(fan_label).unwrap_or_default()
    }

    /// Krótki komunikat na Pip-Boyu, zamiast stopki.
    pub fn say(&mut self, text: &str) {
        self.note = Some((ascii(&text.to_uppercase()).chars().take(NOTE_CHARS).collect(), Instant::now()));
        self.published = None;
    }

    /// Nowe wentylatory, którymi da się sterować: kręcące się i karty graficznej.
    fn add_fans(&mut self, fans: &[Fan]) {
        for f in fans.iter().filter(|f| !crate::bridge::read_only_chip(&f.hw)) {
            if let Some(known) = self.fans.iter_mut().find(|k| k.id == f.id) {
                *known = f.clone();
            } else if self.fans.len() < FANS && (crate::panel::is_gpu(f) || f.rpm.is_some_and(|r| r > 0.0)) {
                self.fans.push(f.clone());
            }
        }
    }

    pub fn publish(&mut self, s: &mut Settings, readings: Vec<(Metric, Value)>, control: Control) {
        self.published = Some(Instant::now());
        s.repair();
        self.add_fans(control.fans);
        self.profiles = control.profiles.iter().take(PROFILES).cloned().collect();
        self.note = self.note.take().filter(|(_, at)| at.elapsed() < NOTE);
        self.readings = list(readings, self.cpu.read(), memory(), uptime());
        // SAFETY: odczyt czasu lokalnego bez argumentów.
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let mut data = data(s, &self.readings, &format!("{:02}:{:02}", t.wHour, t.wMinute));
        if s.control {
            data["p"] = profile_rows(&self.profiles, control.active);
            data["w"] = fan_rows(&self.fans, control.manual);
        }
        if let Some((text, _)) = &self.note {
            data["m"] = json!(text);
        }
        let data = data.to_string();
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
                "Odczyty na ekranie Pip-Boya. Górne pokrętło zmienia zakładkę, wciśnięcie lewego wraca do zwykłego menu (przy sterowaniu: ostatnia pozycja listy). Ekran działa tylko w pamięci Pip-Boya: na jego kartę SD i do firmware nic nie jest zapisywane.",
                "Readings on the Pip-Boy screen. The top knob changes the tab, pressing the left one returns to the normal menu (with control on: the last item on the list). The screen runs only in the Pip-Boy's memory: nothing is written to its SD card or firmware.",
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
            ui.add_space(6.0);
            self.control_ui(ui, s);
        }
        let changed = *s != before;
        if changed {
            self.published = None;
        }
        changed
    }

    fn control_ui(&self, ui: &mut egui::Ui, s: &mut Settings) {
        ui.checkbox(&mut s.control, tr("Sterowanie z Pip-Boya", "Control from the Pip-Boy"));
        if !s.control {
            return;
        }
        ui.label(
            RichText::new(tr(
                "Dodaje zakładkę STEROWANIE; przenosi na nią też lewe pokrętło. Obrót lewego pokrętła wybiera profil albo wentylator, wciśnięcie zatwierdza. Przy wentylatorze pierwsze wciśnięcie włącza zmianę obrotów, a drugie je ustawia. Obroty nie zmieniają zapisanego profilu i obowiązują do zmiany profilu, zamknięcia ekranu albo odłączenia Pip-Boya. Do menu Pip-Boya wraca ostatnia pozycja na liście.",
                "Adds the CONTROL tab; the left knob also switches to it. Turning the left knob selects a profile or a fan, pressing it confirms. On a fan the first press starts changing the speed and the second one sets it. Speeds do not change the saved profile and last until the profile changes, the screen is closed or the Pip-Boy is disconnected. The last item on the list returns to the Pip-Boy menu.",
            ))
            .small()
            .color(muted()),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(tr("Przycisk PLAY:", "PLAY button:"));
            egui::ComboBox::from_id_salt("pipboy_play").width(240.0).selected_text(s.play.name()).show_ui(ui, |ui| {
                for a in Action::ALL {
                    ui.selectable_value(&mut s.play, a, a.name());
                }
            });
        });
        ui.label(
            RichText::new(tr(
                "PLAY działa na każdej zakładce. Gdy gra radio Pip-Boya albo przełącznik trybów stoi na RADIO, steruje radiem.",
                "PLAY works on every tab. While the Pip-Boy radio is on or the mode switch is set to RADIO, it controls the radio.",
            ))
            .small()
            .color(muted()),
        );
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

/// Następny albo poprzedni profil wentylatorów, w kółko; `None` - nie ma innego.
pub fn neighbour(c: &crate::config::Config, next: bool) -> Option<String> {
    let names: Vec<&String> = c.profiles.keys().collect();
    if names.len() < 2 {
        return None;
    }
    let step = if next { 1 } else { names.len() - 1 };
    let i = names.iter().position(|n| **n == c.active).map_or(0, |i| (i + step) % names.len());
    Some(names[i].clone())
}

/// Nazwa profilu albo wentylatora na zakładce STEROWANIE; `room` - miejsce
/// na wartość po prawej.
fn control_label(name: &str, room: usize) -> String {
    let text: String = ascii(&name.to_uppercase()).chars().take(ROW_CHARS - 1 - room).collect();
    text.trim_end().to_owned()
}

fn fan_label(f: &Fan) -> String {
    if crate::panel::is_gpu(f) {
        tr("Wentylator GPU", "GPU fan").to_owned()
    } else {
        f.name.clone()
    }
}

fn profile_rows(profiles: &[String], active: &str) -> Value {
    profiles.iter().map(|p| json!([control_label(p, 7), u8::from(p == active)])).collect()
}

/// Przy obrotach z ekranu na biurku wartość zadana: odczyt dogania ją po 1-3 s.
fn fan_rows(fans: &[Fan], manual: &std::collections::HashMap<String, f32>) -> Value {
    fans.iter()
        .map(|f| {
            let pct = manual.get(&f.id).copied().or(f.percent).filter(|v| v.is_finite()).map(|v| v.round() as i64);
            json!([control_label(&fan_label(f), 8), pct, crate::panel::fan_min(f)])
        })
        .collect()
}

/// Dane jednego odświeżenia ekranu (opis pól w `osd.js`).
fn data(s: &Settings, readings: &[Reading], clock: &str) -> Value {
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
}

/// Ekran w jednej linii, z napisami w bieżącym języku.
fn code() -> String {
    let texts = [
        tr("GRA", "GAME"),
        tr("KARTA", "CARD"),
        "SYSTEM",
        tr("STEROWANIE", "CONTROL"),
        tr("BRAK SYGNALU", "NO SIGNAL"),
        tr("CZEKAM NA TUNE CENTER", "WAITING FOR TUNE CENTER"),
        tr("AKTYWNY", "ACTIVE"),
        tr("WYJSCIE DO MENU", "EXIT TO MENU"),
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

/// Zdarzenie z linii od Pip-Boya; `None` - to nie jest pełne zdarzenie.
fn event(line: &str) -> Option<Event> {
    let text = line.split_once("TC!")?.1.trim_end();
    let kind = text.chars().next()?;
    let args = text.get(1..)?;
    let number = |t: &str| t.parse::<usize>().ok().filter(|_| t.bytes().all(|b| b.is_ascii_digit()));
    match kind {
        'P' => number(args).map(Event::Profile),
        'B' if args.is_empty() => Some(Event::Play),
        'F' => {
            let (i, pct) = args.split_once(',')?;
            Some(Event::Fan(number(i)?, number(pct).filter(|p| *p <= 100)? as u32))
        }
        _ => None,
    }
}

/// Czyta z portu raz: zdarzenia przekazuje dalej, a zwraca znak po "TC"
/// z odpowiedzi na polecenie.
fn listen(wire: &impl Wire, lines: &mut Lines, on_event: &impl Fn(Event)) -> Result<Option<char>, String> {
    let mut buf = [0u8; 256];
    let n = wire.read(&mut buf)?;
    let mut answer = None;
    for line in lines.push(&buf[..n]) {
        if let Some(e) = event(&line) {
            on_event(e);
        }
        // Powtórzone polecenie ma po "TC" cudzysłów, a nie literę.
        answer = answer.or_else(|| line.split("TC").skip(1).filter_map(|r| r.chars().next()).find(char::is_ascii_alphanumeric));
    }
    Ok(answer)
}

/// Wysyła polecenie i czeka na znak po "TC" w odpowiedzi. `None` - brak
/// odpowiedzi w terminie albo koniec pracy.
fn ask(wire: &impl Wire, lines: &mut Lines, line: &str, limit: Duration, enabled: &impl Fn() -> bool, on_event: &impl Fn(Event)) -> Result<Option<char>, String> {
    send(wire, line)?;
    let end = Instant::now() + limit;
    while enabled() && Instant::now() < end {
        if let Some(c) = listen(wire, lines, on_event)? {
            return Ok(Some(c));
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
fn session(wire: &impl Wire, name: &str, shared: &Mutex<Shared>, limit: Duration, enabled: &impl Fn() -> bool, set: &impl Fn(Link), wake: &impl Fn()) -> Result<End, String> {
    let on_event = |e: Event| {
        if let Ok(mut s) = shared.lock() {
            s.events.push(e);
        }
        wake();
    };
    let mut lines = Lines::default();
    let silent = || crate::trf!("{name}: Pip-Boy nie odpowiada. Jeśli to się powtarza, wyłącz go i włącz.", "{name}: the Pip-Boy does not respond. If this repeats, turn it off and on.");
    match ask(wire, &mut lines, PROBE, limit, enabled, &on_event)? {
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
            // Czeka na przycisk najwyżej tyle, ile limit odczytu portu.
            listen(wire, &mut lines, &on_event)?;
            continue;
        }
        // Pierwszy raz albo po zmianie języka.
        if loaded != code {
            send(wire, &code)?;
            match ask(wire, &mut lines, LOADED, limit, enabled, &on_event)? {
                Some('L') => {}
                Some(_) => return Err(crate::trf!("{name}: ekran nie uruchomił się na Pip-Boyu.", "{name}: the screen did not start on the Pip-Boy.")),
                None => break,
            }
            loaded = code;
        }
        match ask(wire, &mut lines, &format!("print('TC'+(global.tc?(tc({data}),1):0))"), limit, enabled, &on_event)? {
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
                            let end = session(&port, &name, shared, REPLY, &enabled, &set, &wake);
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
