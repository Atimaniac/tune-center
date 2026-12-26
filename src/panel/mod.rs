//! Panel na biurku: ekran ESP32-S3 5" (Elecrow CrowPanel Advance) podłączony
//! kablem USB. Pokazuje odczyty programu, a dotykiem zmienia profil i obroty
//! wentylatorów.
//!
//! Port obsługuje osobny wątek; polecenia panelu wykonuje pętla programu.
//! Obroty ustawione na panelu nie trafiają do zapisanych profili i znikają po
//! zmianie profilu, odłączeniu panelu albo zamknięciu programu.

pub mod proto;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};

use crate::bridge::{Fan, Temp};
use crate::companion::server::{slug, Metric};
use crate::config::{Config, FanConfig, Mode, Profile, MIN_PCT};
use crate::i18n::tr;
use crate::theme::{accent, muted, ok, warn};
use proto::{Data, FanSlot, Lines, Message, FANS, PROFILES, SLOTS};

/// Układ CH340K, czyli port USB panelu.
const VID: u16 = 0x1A86;
const PID: u16 = 0x7522;
const BAUD: u32 = 115_200;
/// Góra wykresu mocy z gniazdka: cały zestaw bierze więcej niż sama karta.
const PLUG_MAX_W: f32 = 800.0;
/// Najniższe obroty wentylatora karty do wybrania na panelu.
const GPU_MIN: u32 = 30;

/// Domyślna temperatura, od której cały ekran robi się czerwony.
const ALARM_C: f32 = 90.0;
/// O ile temperatura musi spaść poniżej progu, żeby wrócił zwykły wygląd.
const ALARM_BACK: f32 = 5.0;
/// Od tej wartości odczyt to błąd czujnika (np. niepodłączone wejście płyty).
const TEMP_INVALID: f32 = 120.0;

/// Odczyt w jednym polu ekranu.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlotSetting {
    /// Identyfikator odczytu (jak w `companion`), np. "gpu.temp".
    pub id: String,
    /// Własny podpis; pusty - podpis z nazwy odczytu.
    pub label: String,
    pub warn: Option<f32>,
}

/// Wentylator na ekranie.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FanSetting {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub slots: Vec<SlotSetting>,
    /// Puste - program wybierze wentylatory przy pierwszym odczycie.
    pub fans: Vec<FanSetting>,
    /// Profile na przyciskach; puste - trzy pierwsze.
    pub profiles: Vec<String>,
    /// Czerwony wygląd od tej temperatury dowolnego podzespołu; `None` - nigdy.
    pub alarm: Option<f32>,
}

impl Default for Settings {
    fn default() -> Self {
        let slot = |id: &str, warn: Option<f32>| SlotSetting { id: id.into(), label: String::new(), warn };
        Self {
            enabled: false,
            slots: vec![
                slot("cpu.temp", Some(80.0)),
                slot("gpu.temp", Some(80.0)),
                slot("fps.avg", None),
                slot("fps.low1", None),
                slot("gpu.mem_used", None),
                slot("", None),
            ],
            fans: Vec::new(),
            profiles: Vec::new(),
            alarm: Some(ALARM_C),
        }
    }
}

impl Settings {
    /// Zawsze sześć pól i co najwyżej trzy wentylatory oraz profile, także
    /// gdy plik ustawień był zmieniany ręcznie.
    fn repair(&mut self) {
        self.slots.resize_with(SLOTS, Default::default);
        self.fans.truncate(FANS);
        self.profiles.truncate(PROFILES);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Link {
    #[default]
    Off,
    /// Nie ma urządzenia z układem CH340K.
    NoDevice,
    /// Port otwarty, panel jeszcze się nie zgłosił.
    Waiting(String),
    Connected(String),
    Error(String),
}

#[derive(Default)]
struct Shared {
    enabled: bool,
    layout: String,
    data: String,
    /// Rośnie przy każdych nowych danych.
    data_no: u64,
    commands: Vec<Message>,
    link: Link,
}

/// Odczyt z ostatniej publikacji, do listy wyboru.
pub(crate) struct Entry {
    pub id: String,
    /// Podpis na ekranie, np. "GPU".
    pub short: String,
    /// Pełna nazwa na liście, np. "GPU: Temperatura (°C)".
    pub full: String,
    pub unit: String,
    pub decimals: u8,
    pub value: Option<f32>,
}

/// To, co panel dostaje z programu.
pub struct Input<'a> {
    pub readings: Vec<(Metric, serde_json::Value)>,
    pub gpu_usage: Option<f32>,
    pub fans: &'a [Fan],
    /// Nazwa i temperatura każdego podzespołu.
    pub temps: Vec<(String, f32)>,
}

pub struct Panel {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    started: bool,
    published: Option<Instant>,
    entries: Vec<Entry>,
    fans: Vec<Fan>,
    /// Układ płyty, którego obroty program tylko odczytuje.
    read_only: Option<String>,
    seen: HashSet<String>,
    cpu: CpuLoad,
    /// Trwa czerwony wygląd.
    alarm: bool,
    disabled: bool,
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Panel {
    /// `disabled` - tryb `--demo`, port nie jest otwierany.
    pub fn new(disabled: bool) -> Self {
        Self {
            shared: Default::default(),
            stop: Default::default(),
            started: false,
            published: None,
            entries: Vec::new(),
            fans: Vec::new(),
            read_only: None,
            seen: HashSet::new(),
            cpu: CpuLoad::default(),
            alarm: false,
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
        if s.enabled && !self.started {
            self.started = true;
            let (shared, stop) = (self.shared.clone(), self.stop.clone());
            crate::spawn("panel", move || run(&shared, &stop, wake));
        }
    }

    pub fn connected(&self) -> bool {
        self.shared.lock().is_ok_and(|s| matches!(s.link, Link::Connected(_)))
    }

    /// Panel pokazuje klatki, więc OSD ma je mierzyć.
    pub fn wants_fps(&self, s: &Settings) -> bool {
        s.slots.iter().any(|x| x.id.starts_with("fps.")) && self.connected()
    }

    pub fn due(&self, s: &Settings) -> bool {
        s.enabled && !self.disabled && self.published.is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
    }

    /// Najniższe obroty wentylatora; `None` - nie ma go wśród sterowalnych.
    pub fn fan_min(&self, id: &str) -> Option<u32> {
        self.fans.iter().find(|f| f.id == id).map(fan_min)
    }

    /// Lista znanych odczytów dla `companion::readings`.
    pub fn seen(&mut self) -> &mut HashSet<String> {
        &mut self.seen
    }

    /// Polecenia z ekranu. Po nich dane idą do panelu od razu, bez czekania
    /// na następną sekundę.
    pub fn commands(&mut self) -> Vec<Message> {
        let list = self.shared.lock().map(|mut s| std::mem::take(&mut s.commands)).unwrap_or_default();
        if !list.is_empty() {
            self.published = None;
        }
        list
    }

    /// Przekazuje odczyty do panelu. `true` - ustawienia zostały uzupełnione
    /// (wybrane wentylatory) i trzeba je zapisać.
    pub fn publish(&mut self, config: &mut Config, manual: &std::collections::HashMap<String, f32>, input: Input) -> bool {
        self.published = Some(Instant::now());
        config.panel.repair();
        self.fans = input.fans.iter().filter(|f| !crate::bridge::read_only_chip(&f.hw)).cloned().collect();
        self.read_only = read_only_board(input.fans);
        let changed = pick_fans(&mut config.panel, &self.fans);
        let cpu_load = self.cpu.read();
        self.entries = entries(input.readings, cpu_load);
        let alarm = overheated(&input.temps, config.panel.alarm, self.alarm);
        self.alarm = alarm.is_some();

        let s = &config.panel;
        let on_screen: [Option<&Fan>; FANS] = std::array::from_fn(|i| s.fans.get(i).and_then(|x| self.fans.iter().find(|f| f.id == x.id)));
        let names = profiles(config);
        let slots: [proto::Slot; SLOTS] = std::array::from_fn(|i| {
            let x = &s.slots[i];
            let e = self.entries.iter().find(|e| e.id == x.id);
            let label = if x.label.is_empty() { e.map(|e| e.short.clone()).unwrap_or_default() } else { x.label.clone() };
            proto::Slot {
                label,
                unit: e.map(|e| e.unit.clone()).unwrap_or_default(),
                decimals: e.map_or(0, |e| e.decimals),
                warn: x.warn,
                max: (x.id == "plug.power").then_some(PLUG_MAX_W),
                fan: (i < 2).then(|| fan_for(&x.id, &on_screen)).flatten(),
            }
        });
        let fans: [FanSlot; FANS] = std::array::from_fn(|i| FanSlot {
            name: s.fans.get(i).map(|f| f.name.clone()).unwrap_or_default(),
            min: on_screen[i].map_or(MIN_PCT as u32, fan_min),
        });
        let value = |id: &str| self.entries.iter().find(|e| e.id == id).and_then(|e| e.value);
        let load = |i: usize| match s.slots[i].id.split('.').next() {
            Some("cpu") => cpu_load,
            Some("gpu") => input.gpu_usage,
            _ => None,
        };
        let data = Data {
            values: std::array::from_fn(|i| value(&s.slots[i].id)),
            load: [load(0), load(1)],
            // Przy obrotach z panelu podajemy wartość zadaną: odczyt z płyty
            // dogania ją dopiero po 1-3 s, a przycisk ma reagować od razu.
            fans: on_screen.map(|f| f.map_or((0.0, 0.0), |f| (manual.get(&f.id).copied().or(f.percent).unwrap_or(0.0), f.rpm.unwrap_or(0.0)))),
            profile: names.iter().position(|n| *n == config.active),
            manual: !manual.is_empty(),
            alarm,
        };
        let layout = proto::layout(&slots, &fans, &std::array::from_fn(|i| names.get(i).cloned().unwrap_or_default()));
        if let Ok(mut shared) = self.shared.lock() {
            shared.layout = layout;
            shared.data = proto::data(&data);
            shared.data_no += 1;
        }
        changed
    }

    /// Ustawienia w zakładce OSD; `true` - coś się zmieniło.
    pub fn ui(&mut self, ui: &mut egui::Ui, config: &mut Config) -> bool {
        config.panel.repair();
        let before = config.panel.clone();
        let mut profiles_added = false;
        ui.label(RichText::new(tr("Panel na biurku - ekran ESP32 5\" (USB)", "Desk panel - 5\" ESP32 screen (USB)")).strong().color(accent()));
        ui.label(
            RichText::new(tr(
                "Ekran pokazuje wybrane odczyty, a dotykiem zmienia profil i obroty wentylatorów. Obroty ustawione na ekranie działają do zmiany profilu, odłączenia ekranu albo zamknięcia programu - profile się nie zmieniają.",
                "The screen shows the chosen readings, and touch changes the fan profile and speeds. Speeds set on the screen last until the profile changes, the screen is unplugged or the program closes - the profiles stay unchanged.",
            ))
            .small()
            .color(muted()),
        );
        ui.add_space(4.0);
        ui.add_enabled_ui(!self.disabled, |ui| {
            ui.checkbox(&mut config.panel.enabled, tr("Używaj panelu", "Use the panel"));
        });
        if config.panel.enabled {
            self.status(ui);
            ui.add_space(6.0);
            self.slots_ui(ui, &mut config.panel);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let mut on = config.panel.alarm.is_some();
                let text = tr("Czerwony ekran, gdy dowolny podzespół osiągnie", "Red screen when any component reaches");
                let hover = tr(
                    "Dotyczy procesora, karty graficznej, dysków, pamięci i płyty, także gdy ich temperatury nie ma na ekranie. Zwykły wygląd wraca, gdy temperatura spadnie 5 °C poniżej progu. Wymaga firmware panelu 1.1.",
                    "Covers the processor, graphics card, drives, memory and motherboard, also when their temperature is not on the screen. The normal look returns once the temperature falls 5 °C below the limit. Needs panel firmware 1.1.",
                );
                if ui.checkbox(&mut on, text).on_hover_text(hover).changed() {
                    config.panel.alarm = on.then_some(ALARM_C);
                }
                if let Some(limit) = &mut config.panel.alarm {
                    ui.add(egui::DragValue::new(limit).range(40.0..=110.0).speed(1.0).max_decimals(0).suffix(" °C"));
                }
            });
            ui.add_space(8.0);
            self.fans_ui(ui, &mut config.panel);
            ui.add_space(8.0);
            profiles_added = profiles_ui(ui, config, &self.fans);
        }
        let changed = config.panel != before || profiles_added;
        if changed {
            self.published = None;
        }
        changed
    }

    fn status(&self, ui: &mut egui::Ui) {
        let link = self.shared.lock().map(|s| s.link.clone()).unwrap_or_default();
        let (text, color) = match link {
            Link::Off => (tr("Uruchamianie...", "Starting...").to_owned(), muted()),
            Link::NoDevice => (tr("Nie widać panelu. Podłącz go kablem USB; Windows musi mieć sterownik CH340.", "No panel found. Connect it with a USB cable; Windows needs the CH340 driver.").to_owned(), muted()),
            Link::Waiting(port) => (crate::trf!("{port}: czekam, aż panel się zgłosi...", "{port}: waiting for the panel to respond..."), muted()),
            Link::Connected(port) => (crate::trf!("Połączono ({port}).", "Connected ({port})."), ok()),
            Link::Error(e) => (e, warn()),
        };
        ui.label(RichText::new(text).color(color));
    }

    fn slots_ui(&self, ui: &mut egui::Ui, s: &mut Settings) {
        ui.label(RichText::new(tr("Odczyty na ekranie", "Readings on the screen")).strong());
        egui::Grid::new("panel_slots").num_columns(4).spacing([12.0, 5.0]).show(ui, |ui| {
            for text in ["", tr("Odczyt", "Reading"), tr("Własny podpis", "Custom label"), tr("Ostrzegaj od", "Warn from")] {
                ui.label(RichText::new(text).small().color(muted()));
            }
            ui.end_row();
            for (i, slot) in s.slots.iter_mut().enumerate() {
                ui.label(if i < 2 { crate::trf!("Duże pole {}", "Large field {}", i + 1) } else { crate::trf!("Małe pole {}", "Small field {}", i - 1) });
                let entry = self.entries.iter().find(|e| e.id == slot.id);
                let selected = entry.map_or(if slot.id.is_empty() { "-" } else { slot.id.as_str() }, |e| e.full.as_str()).to_owned();
                egui::ComboBox::from_id_salt(("panel_slot", i)).width(280.0).selected_text(selected).show_ui(ui, |ui| {
                    for e in &self.entries {
                        if ui.selectable_label(slot.id == e.id, &e.full).clicked() && slot.id != e.id {
                            // Podpis i próg dotyczyły poprzedniego odczytu.
                            *slot = SlotSetting { id: e.id.clone(), label: String::new(), warn: (e.unit == "°C").then_some(80.0) };
                        }
                    }
                });
                let hint = entry.map(|e| e.short.clone()).unwrap_or_default();
                ui.add(egui::TextEdit::singleline(&mut slot.label).hint_text(hint).char_limit(14).desired_width(120.0));
                ui.horizontal(|ui| {
                    let mut on = slot.warn.is_some();
                    if ui.checkbox(&mut on, "").changed() {
                        slot.warn = on.then_some(80.0);
                    }
                    if let Some(w) = &mut slot.warn {
                        ui.add(egui::DragValue::new(w).range(0.0..=10_000.0).speed(1.0).suffix(entry.map(|e| format!(" {}", e.unit)).unwrap_or_default()));
                    }
                });
                ui.end_row();
            }
        });
    }

    fn fans_ui(&self, ui: &mut egui::Ui, s: &mut Settings) {
        ui.label(RichText::new(tr("Wentylatory na ekranie", "Fans on the screen")).strong());
        if s.fans.is_empty() && self.fans.is_empty() {
            if let Some(hw) = &self.read_only {
                ui.label(RichText::new(crate::trf!(
                    "Układ {hw} na tej płycie ma firmware producenta i pozwala tylko na odczyt. Panel pokazuje odczyty, ale obroty i profile z ekranu tu nie działają.",
                    "The {hw} chip on this motherboard runs the maker's firmware and is read-only. The panel shows readings, but fan speeds and profiles from the screen do not work here."
                )).color(warn()));
                return;
            }
            ui.label(RichText::new(tr(
                "Nie ma wentylatorów, którymi program może sterować. Wentylatory płyty wymagają uruchomienia jako administrator, sterownika PawnIO i folderu modules obok programu.",
                "There are no fans the program can control. Motherboard fans need the program run as administrator, the PawnIO driver and the modules folder next to the program.",
            )).color(muted()));
            return;
        }
        // Puste wiersze trafiają do ustawień dopiero po wyborze, żeby nie
        // zablokować automatycznego wyboru przy pierwszym odczycie obrotów.
        let mut list = s.fans.clone();
        list.resize_with(FANS, Default::default);
        let before = list.clone();
        egui::Grid::new("panel_fans").num_columns(3).spacing([12.0, 5.0]).show(ui, |ui| {
            for (i, x) in list.iter_mut().enumerate() {
                ui.label(format!("{}.", i + 1));
                let text = |f: &Fan| format!("{} - {} ({:.0} RPM)", f.name, f.hw, f.rpm.unwrap_or(0.0));
                let selected = self.fans.iter().find(|f| f.id == x.id).map(text).unwrap_or_else(|| "-".to_owned());
                egui::ComboBox::from_id_salt(("panel_fan", i)).width(380.0).selected_text(selected).show_ui(ui, |ui| {
                    if ui.selectable_label(x.id.is_empty(), "-").clicked() {
                        *x = FanSetting::default();
                    }
                    for f in &self.fans {
                        if ui.selectable_label(x.id == f.id, text(f)).clicked() && x.id != f.id {
                            *x = FanSetting { id: f.id.clone(), name: short_name(f) };
                        }
                    }
                });
                ui.add_enabled(!x.id.is_empty(), egui::TextEdit::singleline(&mut x.name).hint_text(tr("Nazwa na ekranie", "Name on the screen")).char_limit(9).desired_width(120.0));
                ui.end_row();
            }
        });
        if list != before {
            s.fans = list;
        }
    }
}

/// Profile na przyciskach. `true` - utworzono nowe profile.
fn profiles_ui(ui: &mut egui::Ui, config: &mut Config, fans: &[Fan]) -> bool {
    ui.label(RichText::new(tr("Profile na przyciskach", "Profiles on the buttons")).strong());
    let mut shown = profiles(config);
    let names: Vec<String> = config.profiles.keys().cloned().collect();
    let mut changed = false;
    ui.horizontal(|ui| {
        for i in 0..PROFILES {
            let mut chosen = shown.get(i).cloned().unwrap_or_default();
            egui::ComboBox::from_id_salt(("panel_profile", i)).width(150.0).selected_text(if chosen.is_empty() { "-" } else { &chosen }).show_ui(ui, |ui| {
                for n in &names {
                    ui.selectable_value(&mut chosen, n.clone(), n.as_str());
                }
            });
            if !chosen.is_empty() && shown.get(i) != Some(&chosen) {
                match shown.get_mut(i) {
                    Some(s) => *s = chosen,
                    None => shown.push(chosen),
                }
                changed = true;
            }
        }
    });
    if changed {
        let mut unique = HashSet::new();
        shown.retain(|n| unique.insert(n.clone()));
        config.panel.profiles = shown;
    }
    let wanted = preset_names();
    if wanted.iter().all(|n| config.profiles.contains_key(*n)) {
        return false;
    }
    let ready = config.panel.fans.iter().any(|f| !f.id.is_empty());
    let clicked = ui
        .add_enabled(ready, egui::Button::new(crate::trf!("Utwórz profile {}", "Create the profiles {}", wanted.join(", "))))
        .on_hover_text(tr(
            "Dwa pierwsze to krzywe zależne od temperatury procesora albo karty, Turbo to stałe 100 %. Dotyczą tylko wentylatorów wybranych wyżej. Istniejące profile zostają bez zmian, a krzywe można potem zmienić w zakładce FAN.",
            "The first two are curves based on the processor or card temperature, Turbo is a constant 100 %. They cover only the fans chosen above. Existing profiles stay unchanged, and the curves can be edited later in the FAN tab.",
        ))
        .on_disabled_hover_text(tr("Najpierw wybierz wyżej co najmniej jeden wentylator.", "First choose at least one fan above."))
        .clicked();
    if clicked {
        add_presets(config, fans);
    }
    clicked
}

fn preset_names() -> [&'static str; PROFILES] {
    [tr("Cichy", "Quiet"), tr("Balans", "Balanced"), "Turbo"]
}

/// Dodaje brakujące profile. Czujnik krzywej jest pusty tylko do uzupełnienia
/// w `fill_sources`; bez niego wentylatorem steruje płyta albo karta.
fn add_presets(config: &mut Config, fans: &[Fan]) {
    let quiet = vec![[40.0, 30.0], [60.0, 40.0], [75.0, 65.0], [85.0, 100.0]];
    let balanced = vec![[35.0, 35.0], [55.0, 50.0], [70.0, 75.0], [82.0, 100.0]];
    for (i, name) in preset_names().into_iter().enumerate() {
        let mut profile = Profile::default();
        for x in config.panel.fans.iter().filter(|x| !x.id.is_empty()) {
            // Karty AMD nie obsługują krzywej w programie: zostaje automat.
            let amd = fans.iter().any(|f| f.id == x.id && f.kind == "GpuAmd");
            let (mode, points) = match i {
                0 if !amd => (Mode::Curve, quiet.clone()),
                1 if !amd => (Mode::Curve, balanced.clone()),
                2 => (Mode::Manual, balanced.clone()),
                _ => (Mode::Auto, balanced.clone()),
            };
            profile.fans.insert(x.id.clone(), FanConfig { mode, manual: 100.0, source: None, points });
        }
        config.profiles.entry(name.to_owned()).or_insert(profile);
    }
    config.panel.profiles = preset_names().iter().map(|n| n.to_string()).collect();
}

/// Uzupełnia czujnik krzywych bez źródła (świeżo utworzone profile): karta
/// graficzna według własnej temperatury, reszta według procesora.
/// `true` - coś zostało uzupełnione.
pub fn fill_sources(config: &mut Config, temps: &[Temp]) -> bool {
    let cpu = crate::sensors::key_temps(temps).iter().find(|(title, _)| *title == "Procesor").map(|(_, t)| t.id.clone());
    let names: Vec<String> = config.panel.profiles.clone();
    let mut changed = false;
    for name in names {
        let Some(profile) = config.profiles.get_mut(&name) else { continue };
        for (id, cfg) in &mut profile.fans {
            if cfg.mode != Mode::Curve || cfg.source.is_some() {
                continue;
            }
            let own = format!("{id}/temp");
            cfg.source = temps.iter().find(|t| t.id == own).map(|t| t.id.clone()).or_else(|| cpu.clone());
            changed |= cfg.source.is_some();
        }
    }
    changed
}

/// Profile na przyciskach: wybrane i nadal istniejące, a bez wyboru trzy pierwsze.
pub fn profiles(config: &Config) -> Vec<String> {
    let chosen: Vec<String> = config.panel.profiles.iter().filter(|n| config.profiles.contains_key(*n)).take(PROFILES).cloned().collect();
    if chosen.is_empty() {
        config.profiles.keys().take(PROFILES).cloned().collect()
    } else {
        chosen
    }
}

pub(crate) fn is_gpu(f: &Fan) -> bool {
    f.kind.starts_with("Gpu")
}

pub(crate) fn fan_min(f: &Fan) -> u32 {
    if is_gpu(f) {
        GPU_MIN
    } else {
        MIN_PCT as u32
    }
}

fn is_cpu(f: &Fan) -> bool {
    f.name.to_ascii_uppercase().contains("CPU")
}

fn short_name(f: &Fan) -> String {
    if is_gpu(f) {
        "GPU".to_owned()
    } else if is_cpu(f) {
        "CPU".to_owned()
    } else {
        f.name.chars().take(9).collect()
    }
}

/// Układ płyty tylko do odczytu; pompy na USB się nie liczą.
fn read_only_board(fans: &[Fan]) -> Option<String> {
    use crate::bridge::{read_only_chip, read_only_cooler};
    fans.iter().find(|f| read_only_chip(&f.hw) && !read_only_cooler(&f.hw)).map(|f| f.hw.clone())
}

/// Pierwszy wybór wentylatorów: kręcący się z płyty, procesora i karty.
/// Czeka na pierwszy odczyt obrotów. `true` - wybrano.
fn pick_fans(s: &mut Settings, fans: &[Fan]) -> bool {
    let spinning = |f: &&Fan| f.rpm.is_some_and(|r| r > 0.0);
    if !s.fans.is_empty() || !fans.iter().any(|f| spinning(&f) && !is_gpu(f)) {
        return false;
    }
    let case = fans.iter().find(|f| spinning(f) && !is_gpu(f) && !is_cpu(f));
    let cpu = fans.iter().find(|f| spinning(f) && !is_gpu(f) && is_cpu(f));
    // Wentylatory karty stoją przy niskiej temperaturze.
    let gpu = fans.iter().find(|f| is_gpu(f));
    s.fans = [case, cpu, gpu].into_iter().flatten().map(|f| FanSetting { id: f.id.clone(), name: short_name(f) }).collect();
    if let (Some(last), Some(f)) = (s.slots.last_mut().filter(|x| x.id.is_empty()), case.or(cpu)) {
        last.id = format!("fan.{}", slug(&f.id));
    }
    true
}

/// Wentylator przy dużym polu: karty przy odczytach GPU, procesora przy CPU.
fn fan_for(id: &str, fans: &[Option<&Fan>; FANS]) -> Option<usize> {
    let find = |want: fn(&Fan) -> bool| fans.iter().position(|f| f.is_some_and(want));
    if id.starts_with("gpu.") {
        find(is_gpu)
    } else if id.starts_with("cpu.") {
        find(|f| is_cpu(f) && !is_gpu(f))
    } else {
        None
    }
}

/// Odczyty liczbowe z `companion` w postaci dla panelu.
pub(crate) fn entries(readings: Vec<(Metric, serde_json::Value)>, cpu_load: Option<f32>) -> Vec<Entry> {
    let mut list: Vec<Entry> = readings
        .into_iter()
        .filter(|(m, _)| matches!(m.kind, crate::companion::server::Kind::Number))
        .map(|(m, v)| {
            let unit = if m.unit == "rpm" { "RPM".to_owned() } else { m.unit };
            let part = m.group == "CPU" || m.group == "GPU";
            let short = match m.id.as_str() {
                "cpu.temp" | "gpu.temp" => m.group.clone(),
                "gpu.mem_used" => "VRAM".to_owned(),
                "plug.power" => m.group.clone(),
                _ if part => format!("{} {}", m.group, m.label.to_lowercase()),
                _ => m.label.clone(),
            };
            let suffix = if unit.is_empty() { String::new() } else { format!(" ({unit})") };
            Entry { full: format!("{}: {}{suffix}", m.group, m.label), id: m.id, short, unit, decimals: m.decimals, value: v.as_f64().map(|v| v as f32) }
        })
        .collect();
    let at = list.iter().position(|e| e.id == "cpu.temp").map_or(0, |i| i + 1);
    let label = tr("Użycie", "Usage");
    list.insert(at, Entry { id: "cpu.usage".into(), short: format!("CPU {}", label.to_lowercase()), full: format!("CPU: {label} (%)"), unit: "%".into(), decimals: 0, value: cpu_load });
    list
}

/// Najgorętszy podzespół, gdy przekroczył próg. Raz włączony alarm gaśnie
/// dopiero `ALARM_BACK` stopni niżej, żeby ekran nie migał przy progu.
fn overheated(temps: &[(String, f32)], limit: Option<f32>, was_on: bool) -> Option<String> {
    let from = limit? - if was_on { ALARM_BACK } else { 0.0 };
    temps
        .iter()
        .filter(|(_, t)| *t < TEMP_INVALID)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        // Przy wyłączonym alarmie próg jest włącznie, przy włączonym - wyłącznie.
        .filter(|(_, t)| if was_on { *t > from } else { *t >= from })
        .map(|(name, _)| name.clone())
}

/// Użycie procesora z różnicy czasów systemowych (GetSystemTimes).
#[derive(Default)]
pub(crate) struct CpuLoad {
    last: Option<(u64, u64)>,
}

impl CpuLoad {
    /// Procent od poprzedniego odczytu; pierwszy odczyt nie ma z czym porównać.
    pub fn read(&mut self) -> Option<f32> {
        let now = system_times()?;
        let (idle, total) = self.last.replace(now).map(|(i, t)| (now.0.saturating_sub(i), now.1.saturating_sub(t)))?;
        (total > 0).then(|| (100.0 * (1.0 - idle as f32 / total as f32)).clamp(0.0, 100.0))
    }
}

/// Czas bezczynności i cały czas procesora (jądro zawiera bezczynność).
fn system_times() -> Option<(u64, u64)> {
    use windows::Win32::Foundation::FILETIME;
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: trzy struktury na wynik żyją do końca wywołania.
    unsafe { windows::Win32::System::Threading::GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let n = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    Some((n(idle), n(kernel) + n(user)))
}

/// Wątek portu: szuka panelu, trzyma połączenie i wznawia je po odłączeniu.
fn run(shared: &Mutex<Shared>, stop: &AtomicBool, wake: impl Fn()) {
    let set = |link: Link| {
        let changed = shared.lock().is_ok_and(|mut s| {
            let changed = s.link != link;
            if !matches!(link, Link::Connected(_)) {
                s.commands.clear();
            }
            s.link = link;
            changed
        });
        if changed {
            wake();
        }
    };
    let enabled = || !stop.load(Ordering::Relaxed) && shared.lock().is_ok_and(|s| s.enabled);
    while !stop.load(Ordering::Relaxed) {
        if !enabled() {
            set(Link::Off);
        } else {
            match crate::rgb::serial::find_port(VID, PID) {
                None => set(Link::NoDevice),
                Some(name) => {
                    if let Err(e) = session(&name, shared, &enabled, &set, &wake) {
                        set(Link::Error(e));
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

/// Jedno połączenie, do wyłączenia panelu w ustawieniach albo błędu portu.
/// Nic nie jest wysyłane, zanim urządzenie nie przedstawi się jako panel: na
/// tym samym układzie USB mogą działać inne urządzenia.
fn session(name: &str, shared: &Mutex<Shared>, enabled: &impl Fn() -> bool, set: &impl Fn(Link), wake: &impl Fn()) -> Result<(), String> {
    use crate::rgb::serial::{OpenError, Port};
    let port = Port::open(name, BAUD, 100).map_err(|e| match e {
        OpenError::Busy => crate::trf!("{name} jest zajęty przez inny program (np. monitor portu albo symulator).", "{name} is used by another program (e.g. a port monitor or the simulator)."),
        OpenError::Other(e) => e,
    })?;
    port.clear_input();
    set(Link::Waiting(name.to_owned()));
    let mut lines = Lines::default();
    let mut buf = [0u8; 256];
    let mut known = false;
    let (mut sent_layout, mut sent_no) = (String::new(), 0);
    let send = |line: &str| port.write_all(format!("{line}\n").as_bytes());
    while enabled() {
        let n = port.read(&mut buf)?;
        for line in lines.push(&buf[..n]) {
            match proto::parse(&line) {
                // Panel uruchomił się od nowa: układ trzeba wysłać jeszcze raz.
                Some(Message::Hello) => {
                    known = true;
                    sent_layout.clear();
                    sent_no = 0;
                    set(Link::Connected(name.to_owned()));
                }
                Some(m) if known => {
                    if let Ok(mut s) = shared.lock() {
                        s.commands.push(m);
                    }
                    wake();
                }
                _ => {}
            }
        }
        if !known {
            continue;
        }
        let (layout, data, no) = match shared.lock() {
            Ok(s) => ((s.layout != sent_layout).then(|| s.layout.clone()), (s.data_no != sent_no).then(|| s.data.clone()), s.data_no),
            Err(_) => return Ok(()),
        };
        if let Some(l) = layout {
            send(&l)?;
            sent_layout = l;
        }
        if let Some(d) = data {
            send(&d)?;
            sent_no = no;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fan(id: &str, name: &str, kind: &str, rpm: f32) -> Fan {
        Fan { id: id.into(), name: name.into(), hw: "x".into(), kind: kind.into(), rpm: Some(rpm), percent: Some(30.0) }
    }

    #[test]
    fn picks_spinning_fans_once() {
        let fans = [fan("/lpc/1", "Fan #1", "SuperIO", 0.0), fan("/lpc/2", "CPU Fan", "SuperIO", 600.0), fan("/lpc/3", "Fan #3", "SuperIO", 420.0), fan("driver-gpu-0", "GPU Fan", "GpuNvidia", 0.0)];
        let mut s = Settings::default();
        assert!(!pick_fans(&mut s, &fans[..1]));
        assert!(pick_fans(&mut s, &fans));
        let got: Vec<(&str, &str)> = s.fans.iter().map(|f| (f.id.as_str(), f.name.as_str())).collect();
        assert_eq!(got, [("/lpc/3", "Fan #3"), ("/lpc/2", "CPU"), ("driver-gpu-0", "GPU")]);
        assert_eq!(s.slots[5].id, "fan.lpc_3");
        assert!(!pick_fans(&mut s, &fans));
        let shown = [Some(&fans[2]), Some(&fans[1]), Some(&fans[3])];
        assert_eq!((fan_for("cpu.temp", &shown), fan_for("gpu.temp", &shown), fan_for("fps.avg", &shown)), (Some(1), Some(2), None));
        assert_eq!((fan_min(&fans[2]), fan_min(&fans[3])), (20, 30));
    }

    #[test]
    fn names_read_only_board_chip() {
        let mut f = fan("/lpc/nct6683d/0/control/0", "Fan #1", "SuperIO", 900.0);
        assert_eq!(read_only_board(std::slice::from_ref(&f)), None);
        f.hw = "Nuvoton NCT6683D".into();
        assert_eq!(read_only_board(&[f]).as_deref(), Some("Nuvoton NCT6683D"));
    }

    #[test]
    fn alarm_turns_on_at_limit_and_off_below() {
        let t = |cpu: f32, gpu: f32| [("CPU".to_owned(), cpu), ("GPU".to_owned(), gpu)];
        let limit = Settings::default().alarm;
        assert_eq!(limit, Some(90.0));
        assert_eq!(overheated(&t(89.9, 70.0), limit, false), None);
        assert_eq!(overheated(&t(90.0, 70.0), limit, false).as_deref(), Some("CPU"));
        assert_eq!(overheated(&t(91.0, 94.0), limit, false).as_deref(), Some("GPU"));
        assert_eq!(overheated(&t(86.0, 70.0), limit, true).as_deref(), Some("CPU"));
        assert_eq!(overheated(&t(85.0, 70.0), limit, true), None);
        // Błędny czujnik nie zasłania prawdziwego i sam nie włącza alarmu.
        assert_eq!(overheated(&t(127.0, 60.0), limit, false), None);
        assert_eq!(overheated(&t(127.0, 92.0), limit, false).as_deref(), Some("GPU"));
        assert_eq!(overheated(&t(99.0, 99.0), None, true), None);
        assert_eq!(overheated(&[], limit, true), None);
    }

    #[test]
    fn presets_keep_existing_profiles_and_get_sources() {
        let mut c = Config::default();
        let gpu = fan("driver-gpu-0", "GPU Fan", "GpuNvidia", 0.0);
        c.panel.fans = vec![FanSetting { id: "/lpc/2".into(), name: "CPU".into() }, FanSetting { id: gpu.id.clone(), name: "GPU".into() }];
        c.profiles.insert("Turbo".into(), Profile::default());
        add_presets(&mut c, &[gpu]);
        assert!(c.profiles["Turbo"].fans.is_empty());
        let temp = |id: &str, name: &str, kind: &str| Temp { id: id.into(), name: name.into(), hw: "h".into(), kind: kind.into(), value: Some(50.0) };
        assert!(fill_sources(&mut c, &[temp("/cpu/t", "CPU Package", "Cpu"), temp("driver-gpu-0/temp", "GPU Core", "GpuNvidia")]));
        let quiet = &c.profiles[preset_names()[0]].fans;
        assert_eq!(quiet["/lpc/2"].source.as_deref(), Some("/cpu/t"));
        assert_eq!(quiet["driver-gpu-0"].source.as_deref(), Some("driver-gpu-0/temp"));
        assert_eq!(profiles(&c).len(), 3);
    }
}
