//! Zakładka "Karta graficzna": zegary kart Nvidia i AMD, krzywa V/F kart Nvidia.
//! Podzakładki wzorowane na LACT.

mod amd;
pub mod backend;
mod curve_editor;
pub mod eco;
mod mem_scan;
mod mem_tab;
mod nvapi;
pub mod rom_override;
pub mod client_locks;
mod nv_thermal;
pub(crate) mod nvml;
mod sampler;
pub use sampler::USAGE as GPU_USAGE;
mod sensors_view;
mod pulse;
mod undervolt;

use crate::bridge::Snapshot;
use crate::icons::Icon;
use crate::theme;
use backend::{Backend, Demo, Domain, Monitor, Multi, Offsets, Vendor};
use curve_editor::CurveEditor;
use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

/// Ładuje sterowniki kart obecnych w komputerze (Nvidia i AMD); `None`,
/// gdy nie ma żadnej. Każdy wątek korzystający ze sterownika ładuje własny
/// egzemplarz.
pub fn load_drivers() -> Option<Box<dyn Backend>> {
    let mut parts: Vec<Box<dyn Backend>> = Vec::new();
    if let Ok(api) = nvapi::NvApi::load() {
        parts.push(Box::new(api));
    }
    if let Ok(api) = amd::Amd::load() {
        parts.push(Box::new(api));
    }
    (!parts.is_empty()).then(|| Box::new(Multi::new(parts)) as Box<dyn Backend>)
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Info,
    Clocks,
    Curve,
    Memory,
}

/// Znacznik formatu w pliku eksportu.
const EXPORT_FORMAT: &str = "tune-center-gpu-profile";

/// Plik eksportu: profil z opisem, z jakiej karty pochodzi.
#[derive(Serialize, Deserialize)]
struct ExportFile {
    format: String,
    version: u32,
    #[serde(default)]
    gpu: String,
    profile: Profile,
}

/// Liczba slotów profili karty graficznej (przyciski 1-5).
const SLOTS: usize = 5;

/// Zapas sufitu zegara na czas zapisu krzywej (MHz, krok sterownika).
const CEILING_MARGIN_MHZ: u32 = 15;

/// Co ile sekund sprawdzamy, czy sterownik nie wyczyścił ustawień karty.
const WATCH_SECS: u64 = 15;

/// Sterownik wyczyścił ustawienia karty: krzywa i offsety wróciły do fabrycznych.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wipe {
    /// Tuż przed tym karta się zresetowała (awaria, TDR) - profil mógł być niestabilny.
    after_crash: bool,
    /// Zmieniła się wersja sterownika: (poprzednia, obecna), np. 62147.
    new_driver: Option<(u32, u32)>,
}

/// Czy karta straciła zastosowane ustawienia: profil miał krzywą albo
/// offsety, a w karcie krzywa jest zerowa i offsety wróciły do zera.
fn settings_wiped(expected: &Profile, curve_zero: bool, core_mhz: i32, mem_mhz: i32) -> bool {
    let had_curve = expected.curve.iter().any(|(_, d)| *d != 0);
    let lost_curve = had_curve && curve_zero;
    let lost_core = expected.core_offset_mhz != 0 && core_mhz == 0;
    let lost_mem = expected.mem_offset_mhz != 0 && mem_mhz == 0;
    // Wszystko, co profil zmieniał, jest znowu fabryczne.
    (had_curve || expected.core_offset_mhz != 0 || expected.mem_offset_mhz != 0)
        && (!had_curve || lost_curve)
        && (expected.core_offset_mhz == 0 || lost_core)
        && (expected.mem_offset_mhz == 0 || lost_mem)
}

#[derive(Serialize, Deserialize, Default, Clone)]
struct Profile {
    /// "nvidia" (offsety) albo "amd" (bezwzględne maksymalne zegary).
    /// Brak pola oznacza profil ze starszej wersji, czyli Nvidię.
    #[serde(default)]
    vendor: String,
    core_offset_mhz: i32,
    mem_offset_mhz: i32,
    /// (indeks punktu, offset w MHz)
    curve: Vec<(usize, i32)>,
    /// Punkt, od którego krzywa jest wyrównana w prawo (limit napięcia).
    #[serde(default)]
    flat_from: Option<usize>,
    /// Limit zegara rdzenia (MHz) z pomiarów sprawności; znika po restarcie,
    /// więc profil ustawia go ponownie.
    #[serde(default)]
    clock_limit_mhz: Option<u32>,
}

pub struct GpuTab {
    backend: Box<dyn Backend>,
    demo: bool,
    /// Brak karty Nvidia i AMD (tryb demo bez `--demo`): zakładka Overclock
    /// jest ukryta, a symulowane dane nie trafiają nigdzie dalej.
    fallback: bool,
    gpus: Vec<String>,
    gpu: usize,
    tab: Tab,
    monitor: Monitor,
    /// Odczyt czujników w osobnym wątku (z historią do wykresów).
    sampler: sampler::Sampler,
    sensors: sensors_view::SensorsView,
    offsets: Offsets,
    offsets_err: Option<String>,
    core_new_mhz: i32,
    mem_new_mhz: i32,
    curve: CurveEditor,
    curve_err: Option<String>,
    /// Automatyczne stosowanie profilu przy starcie i ostatnio użyty profil.
    settings: GpuSettings,
    status: String,
    /// Zapisane profile; `None` oznacza pusty slot.
    slots: Vec<Option<Profile>>,
    /// Po kliknięciu "Zapisz": czekamy na wybór numeru slotu.
    save_mode: bool,
    /// Ostatnio zapisany lub wczytany slot.
    active_slot: Option<usize>,
    /// Ustawienie HAGS w Windows; `None`, gdy nie ma go w rejestrze.
    hags: Option<bool>,
    /// HAGS zmieniono w tej sesji - zmiana czeka na restart komputera.
    hags_pending: bool,
    /// Sprzętowa kolejka flipów (odczyt przy starcie; zależy od HAGS po restarcie).
    flip_queue: crate::hags::FlipQueue,
    /// Tearing / VRR i sprzętowa kompozycja ekranu (odczyt przy starcie).
    display_caps: crate::display_caps::Caps,
    /// Łącze PCIe karty i chwila odczytu (odświeżane co 2 s - karta zwalnia łącze w spoczynku).
    pcie: (Option<std::time::Instant>, Option<(u32, u32, u32, u32)>),
    /// Wykrywanie Resizable BAR (działa w tle od startu programu).
    rebar: crate::rebar::Probe,
    /// Firmware GSP karty NVIDIA (stan i eksperymentalny przełącznik).
    gsp: crate::gsp::Panel,
    /// Pomiary sprawności przy limitach napięcia (karty Nvidia).
    undervolt: undervolt::Search,
    /// Szukanie offsetu pamięci (karty Nvidia).
    mem: mem_tab::MemTab,
    /// Wybrany krok limitu napięcia w pomiarach sprawności (mV).
    efficiency_step: f32,
    /// Limit zegara rdzenia: ustawiony w edycji i ostatnio zapisany do karty.
    clock_limit: Option<u32>,
    clock_limit_applied: Option<u32>,
    /// Limit offsetu rdzenia w rejestrze (RTX 50): stan, wartość w edycji, komunikat.
    rom: Option<rom_override::Status>,
    rom_new: i32,
    rom_msg: Option<(bool, String)>,
    rom_confirm: bool,
    rom_read: Option<std::time::Instant>,
    /// Blokady zegara i napięcia w sterowniku (wszystkie programy) i chwila odczytu.
    locks: Option<Result<Option<client_locks::Locks>, String>>,
    locks_read: Option<std::time::Instant>,
    /// Ostatnio zastosowane ustawienia inne niż fabryczne i wersja sterownika
    /// w tamtej chwili - do wykrycia resetu albo aktualizacji sterownika.
    last_applied: Option<Profile>,
    driver_at_apply: Option<u32>,
    watch_read: Option<std::time::Instant>,
    /// Sterownik wyczyścił ustawienia karty (reset, aktualizacja).
    wiped: Option<Wipe>,
}

/// Okno pamięci większe niż 256 MB oznacza włączony Resizable BAR.
const REBAR_OFF_MB: u64 = 256;

/// Ustawienia zakładki pamiętane między uruchomieniami (`gpu-settings.json`).
#[derive(Serialize, Deserialize, Default, Clone, Copy)]
struct GpuSettings {
    /// Stosuj ostatnio użyty profil przy każdym uruchomieniu programu.
    #[serde(default)]
    auto_apply: bool,
    /// Ostatnio zapisany lub wczytany profil (numer slotu od 0).
    #[serde(default)]
    last_slot: Option<usize>,
    /// „Przywróć fabryczne” zostawia offset pamięci (karty Nvidia).
    #[serde(default)]
    mem_lock: bool,
}

fn load_settings() -> GpuSettings {
    data_file("gpu-settings.json")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_settings(settings: &GpuSettings) {
    if let (Some(path), Ok(json)) = (
        data_file("gpu-settings.json"),
        serde_json::to_string_pretty(settings),
    ) {
        let _ = std::fs::write(path, json);
    }
}

/// Znacznik "profil zastosowany automatycznie, czekamy, czy komputer to
/// wytrzyma". Jest usuwany po minucie pracy albo przy zwykłym zamknięciu
/// programu. Jeśli przy starcie nadal istnieje, poprzednie uruchomienie
/// skończyło się zawieszeniem lub restartem zaraz po zastosowaniu profilu.
fn pending_marker() -> Option<PathBuf> {
    data_file("gpu-autoapply.pending")
}

/// Ile sekund program musi przepracować po automatycznym zastosowaniu
/// profilu, żeby uznać profil za stabilny.
const AUTO_APPLY_GRACE_SECS: u64 = 60;

fn data_file(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join(name))
}

/// Wczytuje sloty z `gpu-profiles.json`. Pojedynczy profil ze starszej
/// wersji programu (`gpu-profile.json`) trafia do slotu 1.
fn load_slots() -> Vec<Option<Profile>> {
    let mut slots: Vec<Option<Profile>> = data_file("gpu-profiles.json")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if slots.is_empty() {
        let old: Option<Profile> = data_file("gpu-profile.json")
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok());
        slots.push(old);
    }
    slots.resize_with(SLOTS, || None);
    slots
}

fn save_slots(slots: &[Option<Profile>]) -> Result<(), String> {
    let path = data_file("gpu-profiles.json").ok_or(crate::i18n::tr(
        "nie można ustalić ścieżki",
        "cannot determine the path",
    ))?;
    let json = serde_json::to_string_pretty(slots).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

fn fmt<T: std::fmt::Display>(v: Option<T>, unit: &str) -> String {
    match v {
        Some(v) => format!("{v:.0} {unit}"),
        None => crate::i18n::tr("brak danych", "no data").to_string(),
    }
}

impl GpuTab {
    /// Podzakładka Overclock z argumentu `--page` (info, clocks, curve, memory).
    pub fn open_page(&mut self, name: &str) {
        match name {
            "clocks" => self.tab = Tab::Clocks,
            "curve" => self.tab = Tab::Curve,
            "memory" => self.tab = Tab::Memory,
            "info" => self.tab = Tab::Info,
            _ => {}
        }
    }

    /// `demo_flag`: wymusza symulowaną kartę (parametr `--demo`).
    pub fn new(demo_flag: bool) -> Self {
        let (backend, demo, status): (Box<dyn Backend>, bool, String) = if demo_flag {
            (
                Box::new(Demo::new()),
                true,
                crate::i18n::tr(
                    "Tryb demo: dane są symulowane, nic nie trafia do karty.",
                    "Demo mode: data is simulated, nothing is sent to the card.",
                )
                .to_string(),
            )
        } else {
            // Próbujemy obu sterowników; w komputerze mogą być karty obu firm.
            let mut parts: Vec<Box<dyn Backend>> = Vec::new();
            let mut found = Vec::new();
            let mut errors = Vec::new();
            match nvapi::NvApi::load() {
                Ok(api) => {
                    parts.push(Box::new(api));
                    found.push("Nvidia (NVAPI)");
                }
                Err(e) => errors.push(e),
            }
            match amd::Amd::load() {
                Ok(api) => {
                    parts.push(Box::new(api));
                    found.push("AMD (ADLX)");
                }
                Err(e) => errors.push(e),
            }
            if parts.is_empty() {
                (
                    Box::new(Demo::new()),
                    true,
                    crate::trf!(
                        "Nie znaleziono karty Nvidia ani AMD ({}). Uruchomiono tryb demo.",
                        "No Nvidia or AMD card found ({}). Demo mode started.",
                        errors.join("; ")
                    ),
                )
            } else {
                (
                    Box::new(Multi::new(parts)),
                    false,
                    crate::trf!("Połączono: {}.", "Connected: {}.", found.join(", ")),
                )
            }
        };

        let gpus = backend.gpus();
        let mut tab = Self {
            backend,
            demo,
            fallback: demo && !demo_flag,
            gpus,
            gpu: 0,
            tab: Tab::Info,
            monitor: Monitor::default(),
            sampler: sampler::Sampler::start(demo),
            sensors: Default::default(),
            offsets: Offsets::default(),
            offsets_err: None,
            core_new_mhz: 0,
            mem_new_mhz: 0,
            curve: CurveEditor::default(),
            curve_err: None,
            settings: load_settings(),
            status,
            slots: load_slots(),
            save_mode: false,
            active_slot: None,
            hags: crate::hags::read(),
            hags_pending: false,
            flip_queue: crate::hags::flip_queue(),
            display_caps: crate::display_caps::read(),
            pcie: (None, None),
            rebar: crate::rebar::Probe::start(),
            gsp: crate::gsp::Panel::new(!demo),
            undervolt: Default::default(),
            mem: mem_tab::MemTab::new(demo),
            efficiency_step: undervolt::STEPS_MV[0],
            clock_limit: None,
            clock_limit_applied: None,
            rom: None,
            rom_new: rom_override::STOCK_MHZ,
            rom_msg: None,
            rom_confirm: false,
            rom_read: None,
            locks: None,
            locks_read: None,
            last_applied: None,
            driver_at_apply: None,
            watch_read: None,
            wiped: None,
        };
        tab.active_slot = tab.settings.last_slot.filter(|s| *s < SLOTS);
        tab.reload();
        tab.auto_apply_on_start();
        if !tab.demo && !tab.gpus.is_empty() {
            // Bez profilu przy starcie karta pracuje na ustawieniach fabrycznych.
            crate::profile_log::started_without_profile(crate::profile_log::Kind::Gpu);
        }
        tab
    }

    /// Zapamiętuje ostatnio użyty profil (także na kolejne uruchomienia).
    fn remember_slot(&mut self, slot: usize) {
        self.active_slot = Some(slot);
        if self.settings.last_slot != Some(slot) {
            self.settings.last_slot = Some(slot);
            save_settings(&self.settings);
        }
    }

    /// Włącza lub wyłącza stosowanie ostatniego profilu przy starcie programu.
    fn set_auto_apply(&mut self, enabled: bool) {
        if enabled {
            let slot = self
                .settings
                .last_slot
                .filter(|s| self.slots.get(*s).is_some_and(|p| p.is_some()));
            let Some(slot) = slot else {
                self.status =
                    crate::i18n::tr("Najpierw zapisz albo wczytaj jeden z profili 1-5 - to on będzie uruchamiany.", "First save or load one of profiles 1-5 - that is the one that will be applied.").to_string();
                return;
            };
            self.status = crate::trf!("Profil {} będzie stosowany przy każdym uruchomieniu programu. Aby działo się to przy starcie Windows, włącz „Uruchamiaj z Windows” w zakładce OPTIONS.", "Profile {} will be applied every time the program starts. To make that happen at Windows startup, turn on “Start with Windows” in the OPTIONS tab.",
                slot + 1
            );
        } else {
            self.status = crate::i18n::tr(
                "Wyłączono automatyczne stosowanie profilu.",
                "Automatic profile apply turned off.",
            )
            .to_string();
        }
        self.settings.auto_apply = enabled;
        save_settings(&self.settings);
    }

    /// Przy starcie programu stosuje ostatnio użyty profil, jeśli użytkownik
    /// to włączył. Zabezpieczenie: jeśli poprzednie automatyczne zastosowanie
    /// skończyło się zawieszeniem, opcja wyłącza się sama, żeby komputer nie
    /// zawieszał się przy każdym starcie.
    fn auto_apply_on_start(&mut self) {
        if self.demo || !self.settings.auto_apply {
            return;
        }
        let Some(marker) = pending_marker() else {
            return;
        };

        if marker.exists() {
            let _ = std::fs::remove_file(&marker);
            self.settings.auto_apply = false;
            save_settings(&self.settings);
            self.status = crate::i18n::tr("Automatyczne stosowanie profilu zostało wyłączone: po poprzednim zastosowaniu program nie przepracował minuty (zawieszenie albo restart). Karta działa na ustawieniach fabrycznych.", "Automatic profile apply has been turned off: after the previous apply the program did not stay up for a minute (freeze or restart). The card is running stock settings.")
                .to_string();
            return;
        }

        let Some(slot) = self.settings.last_slot.filter(|s| *s < SLOTS) else {
            return;
        };
        let Some(profile) = self.slots[slot].clone() else {
            self.status = crate::trf!(
                "Profil {} jest pusty - nie ma czego zastosować przy starcie.",
                "Profile {} is empty - nothing to apply at startup.",
                slot + 1
            );
            return;
        };
        if let Err(e) = self.use_profile(profile) {
            self.status = crate::trf!(
                "Profil {} nie został zastosowany przy starcie: {e}.",
                "Profile {} was not applied at startup: {e}.",
                slot + 1
            );
            return;
        }

        let _ = std::fs::write(&marker, b"");
        if !self.apply() {
            let _ = std::fs::remove_file(&marker);
            self.status = crate::trf!(
                "Profil {} przy starcie: {}",
                "Profile {} at startup: {}",
                slot + 1,
                self.status
            );
            return;
        }
        self.active_slot = Some(slot);
        self.status = crate::trf!(
            "Profil {} zastosowany automatycznie przy starcie. {}",
            "Profile {} applied automatically at startup. {}",
            slot + 1,
            self.status
        );

        // Po minucie stabilnej pracy uznajemy profil za bezpieczny.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(AUTO_APPLY_GRACE_SECS));
            let _ = std::fs::remove_file(marker);
        });
    }

    fn vendor(&self) -> Vendor {
        self.backend.vendor(self.gpu)
    }

    fn vendor_tag(&self) -> &'static str {
        match self.vendor() {
            Vendor::Nvidia => "nvidia",
            Vendor::Amd => "amd",
        }
    }

    /// Wczytuje z karty aktualne offsety i krzywą (porzuca niezapisaną edycję).
    fn reload(&mut self) {
        match self.backend.offsets(self.gpu) {
            Ok(o) => {
                self.core_new_mhz = o.core.map(|c| c.value_khz / 1000).unwrap_or(0);
                self.mem_new_mhz = o.mem.map(|c| c.value_khz / 1000).unwrap_or(0);
                if self.vendor() == Vendor::Nvidia {
                    curve_editor::set_delta_range(o.core);
                }
                self.offsets = o;
                self.offsets_err = None;
            }
            Err(e) => {
                self.offsets = Offsets::default();
                self.offsets_err = Some(e);
            }
        }
        match self.backend.curve(self.gpu) {
            Ok(points) => {
                self.curve.load(&points);
                self.curve_err = None;
            }
            Err(e) => {
                self.curve.load(&[]);
                self.curve_err = Some(e);
            }
        }
        // Karty AMD nie mają krzywej V/F ani offsetu pamięci - nie zostajemy na niedostępnej zakładce.
        if self.vendor() == Vendor::Amd && matches!(self.tab, Tab::Curve | Tab::Memory) {
            self.tab = Tab::Info;
        }
        self.sampler.set_gpu(self.gpu);
    }

    fn core_dirty(&self) -> bool {
        self.offsets
            .core
            .is_some_and(|c| c.value_khz / 1000 != self.core_new_mhz)
    }

    fn mem_dirty(&self) -> bool {
        self.offsets
            .mem
            .is_some_and(|c| c.value_khz / 1000 != self.mem_new_mhz)
    }

    fn dirty(&self) -> bool {
        self.core_dirty() || self.mem_dirty() || self.curve.dirty() || self.clock_limit != self.clock_limit_applied
    }

    /// Wysyła zmiany do karty. Zwraca false, jeśli karta odrzuciła zapis.
    /// Sufit zegara na czas zapisu krzywej: najwyższy zegar nowej krzywej
    /// (z nowym offsetem rdzenia) z zapasem, nie wyżej niż limit użytkownika.
    fn transition_ceiling(&self) -> Option<u32> {
        let current_core = self.offsets.core.map(|c| c.value_khz / 1000).unwrap_or(0);
        let top = self.curve.target_max_mhz()? + (self.core_new_mhz - current_core) as f32;
        if top <= 0.0 {
            return None;
        }
        let ceiling = top.ceil() as u32 + CEILING_MARGIN_MHZ;
        Some(self.clock_limit.map_or(ceiling, |l| l.min(ceiling)))
    }

    fn apply(&mut self) -> bool {
        let mut errors = Vec::new();
        // Zapis krzywej idzie punkt po punkcie, a sterownik wygładza ją po
        // drodze: przez chwilę karta może mieć krzywą wyższą niż docelowa (pod
        // obciążeniem kończy się to resetem sterownika). Na czas zapisu zegar
        // ma sufit równy najwyższemu zegarowi nowej krzywej.
        let guarded = !self.demo
            && self.vendor() == Vendor::Nvidia
            && (self.curve.dirty() || self.core_dirty())
            && self.transition_ceiling().is_some_and(|c| self.backend.set_clock_limit(self.gpu, Some(c)).is_ok());
        if guarded {
            // Limit z karty i tak trzeba będzie na końcu ustawić od nowa.
            self.clock_limit_applied = Some(0);
        }
        if self.core_dirty() {
            if let Err(e) =
                self.backend
                    .set_offset(self.gpu, Domain::Core, self.core_new_mhz * 1000)
            {
                errors.push(e);
            }
        }
        if self.mem_dirty() {
            if let Err(e) =
                self.backend
                    .set_offset(self.gpu, Domain::Memory, self.mem_new_mhz * 1000)
            {
                errors.push(e);
            }
        }
        if self.curve.dirty() {
            if let Err(e) = self.backend.set_curve(self.gpu, &self.curve.deltas()) {
                errors.push(e);
            }
        }
        if !guarded && self.clock_limit != self.clock_limit_applied {
            match self.backend.set_clock_limit(self.gpu, self.clock_limit) {
                Ok(()) => self.clock_limit_applied = self.clock_limit,
                Err(e) => errors.push(e),
            }
        }
        self.reload();

        // Krzywa wyrównana w prawo: sprawdzamy na odczycie z karty, czy żaden
        // punkt o wyższym napięciu nie ma wyższego zegara niż punkt graniczny
        // (sterownik zaokrągla zegary), i w razie potrzeby poprawiamy zapis.
        let mut lowered = 0;
        let mut still_above = false;
        if errors.is_empty() && self.curve.flat_from.is_some() {
            for round in 0..4 {
                let n = self.curve.enforce_flat(round);
                if n == 0 {
                    break;
                }
                if round == 3 {
                    // Trzy poprawki nie wystarczyły - nie zapisujemy czwartej.
                    self.curve.revert_keep_flat();
                    still_above = true;
                    break;
                }
                lowered = lowered.max(n);
                if let Err(e) = self.backend.set_curve(self.gpu, &self.curve.deltas()) {
                    errors.push(e);
                    break;
                }
                self.reload();
            }
        }
        // Krzywa sprawdzona odczytem: sufit na czas zapisu zastępuje limit
        // wybrany przez użytkownika (albo brak limitu).
        if guarded {
            match self.backend.set_clock_limit(self.gpu, self.clock_limit) {
                Ok(()) => self.clock_limit_applied = self.clock_limit,
                Err(e) => errors.push(e),
            }
        }

        let ok = errors.is_empty();
        self.status = if !errors.is_empty() {
            crate::trf!("Błąd zapisu: {}", "Write error: {}", errors.join("; "))
        } else if still_above {
            crate::i18n::tr("Zastosowano, ale sterownik nadal ustawia wyższy zegar w części punktów za limitem napięcia. Obniż zaznaczony punkt o 15 MHz i wyrównaj ponownie.", "Applied, but the driver still sets a higher clock at some points past the voltage limit. Lower the selected point by 15 MHz and flatten again.")
                .to_string()
        } else if let Some(mv) = self.curve.flat_voltage_mv() {
            if lowered > 0 {
                crate::trf!("Zastosowano. Limit napięcia {mv:.0} mV: obniżono {lowered} pkt, które sterownik zaokrąglił w górę.", "Applied. Voltage limit {mv:.0} mV: lowered {lowered} points that the driver had rounded up."
                )
            } else {
                crate::trf!(
                    "Zastosowano. Limit napięcia {mv:.0} mV: krzywa po zapisie jest płaska.",
                    "Applied. Voltage limit {mv:.0} mV: the curve is flat after writing."
                )
            }
        } else {
            crate::i18n::tr(
                "Zastosowano. Wartości poniżej są odczytane z karty po zapisie.",
                "Applied. The values below were read back from the card after writing.",
            )
            .to_string()
        };
        if ok && !self.demo {
            let label = self.profile_label();
            crate::profile_log::record(crate::profile_log::Kind::Gpu, &label);
            // Do wykrycia resetu albo aktualizacji sterownika w trakcie pracy.
            let stock = label == crate::profile_log::stock_name(crate::profile_log::Kind::Gpu);
            self.last_applied = (!stock && self.vendor() == Vendor::Nvidia).then(|| self.current_profile());
            self.driver_at_apply = crate::sys_checks::nvidia_driver();
            self.wiped = None;
        }
        ok
    }

    /// Opis ustawień karty po zapisie, do dziennika profili (awarie a profile).
    fn profile_label(&self) -> String {
        let stock_core = self.offsets.core.map(|c| c.default_khz / 1000).unwrap_or(0);
        let stock_mem = self.offsets.mem.map(|c| c.default_khz / 1000).unwrap_or(0);
        let curve_zero = self.curve.deltas().iter().all(|(_, d)| *d == 0);
        if self.core_new_mhz == stock_core && self.mem_new_mhz == stock_mem && curve_zero && self.clock_limit.is_none() {
            return crate::profile_log::stock_name(crate::profile_log::Kind::Gpu).to_owned();
        }
        let mut parts = Vec::new();
        if let (Some(mv), Some(mhz)) = (self.curve.flat_voltage_mv(), self.curve.flat_mhz()) {
            parts.push(format!("{mv:.0} mV / {mhz:.0} MHz"));
        } else if self.core_new_mhz != stock_core {
            parts.push(crate::trf!("rdzeń {:+} MHz", "core {:+} MHz", self.core_new_mhz - stock_core));
        } else if !curve_zero {
            parts.push(crate::i18n::tr("własna krzywa", "custom curve").to_owned());
        }
        if self.mem_new_mhz != stock_mem {
            parts.push(crate::trf!("pamięć {:+}", "memory {:+}", self.mem_new_mhz - stock_mem));
        }
        if let Some(l) = self.clock_limit {
            parts.push(crate::trf!("limit {l} MHz", "limit {l} MHz"));
        }
        let what = parts.join(", ");
        // Slot tylko wtedy, gdy ustawienia nadal są z niego (bez ręcznych zmian).
        let from_slot = |p: &Profile| p.core_offset_mhz == self.core_new_mhz && p.mem_offset_mhz == self.mem_new_mhz && p.flat_from == self.curve.flat_from && p.clock_limit_mhz == self.clock_limit;
        match self.active_slot.filter(|s| self.slots.get(*s).and_then(|p| p.as_ref()).is_some_and(from_slot)) {
            Some(s) => crate::trf!("Profil {} ({what})", "Profile {} ({what})", s + 1),
            None => crate::trf!("własne ({what})", "custom ({what})"),
        }
    }

    fn reset_defaults(&mut self) {
        // Nvidia: offset 0. AMD: fabryczna wartość maksymalnego zegara.
        self.core_new_mhz = self.offsets.core.map(|c| c.default_khz / 1000).unwrap_or(0);
        // Blokada: zostaje offset, na którym karta pracuje teraz.
        let locked = self.settings.mem_lock && self.vendor() == Vendor::Nvidia;
        self.mem_new_mhz = self.offsets.mem.map(|c| if locked { c.value_khz } else { c.default_khz } / 1000).unwrap_or(0);
        self.clock_limit = None;
        self.curve.zero_all();
        if self.apply() {
            self.status = if self.mem_new_mhz != 0 && locked {
                crate::trf!(
                    "Przywrócono ustawienia fabryczne. Offset pamięci został: {:+} MHz (blokada w zakładce Pamięć).",
                    "Stock settings restored. The memory offset was kept: {:+} MHz (lock on the Memory page).",
                    self.mem_new_mhz
                )
            } else {
                crate::i18n::tr("Przywrócono ustawienia fabryczne.", "Stock settings restored.").to_string()
            };
        }
    }

    /// Bieżące ustawienia z edycji (także jeszcze niezastosowane) jako profil.
    fn current_profile(&self) -> Profile {
        Profile {
            vendor: self.vendor_tag().to_string(),
            core_offset_mhz: self.core_new_mhz,
            mem_offset_mhz: self.mem_new_mhz,
            curve: self
                .curve
                .deltas()
                .into_iter()
                .map(|(i, khz)| (i, khz / 1000))
                .collect(),
            flat_from: self.curve.flat_from,
            clock_limit_mhz: self.clock_limit,
        }
    }

    /// Wstawia profil do edycji; do karty trafia dopiero po "Zastosuj".
    fn use_profile(&mut self, p: Profile) -> Result<(), String> {
        // Profil Nvidii zawiera offsety, a AMD wartości bezwzględne -
        // wczytanie cudzego profilu ustawiłoby bezsensowne zegary.
        let saved = if p.vendor.is_empty() {
            "nvidia"
        } else {
            p.vendor.as_str()
        };
        if saved != self.vendor_tag() {
            return Err(crate::i18n::tr(
                "został zapisany dla karty innego producenta",
                "was saved for a card from another vendor",
            )
            .to_string());
        }
        if let Some(c) = self.offsets.core {
            self.core_new_mhz = p.core_offset_mhz.clamp(c.min_khz / 1000, c.max_khz / 1000);
        }
        if let Some(c) = self.offsets.mem {
            self.mem_new_mhz = p.mem_offset_mhz.clamp(c.min_khz / 1000, c.max_khz / 1000);
        }
        for (index, mhz) in p.curve {
            self.curve
                .set_delta_by_index(index, mhz.saturating_mul(1000));
        }
        self.curve.flat_from = p.flat_from;
        self.clock_limit = p.clock_limit_mhz;
        Ok(())
    }

    /// Zapisuje bieżące ustawienia do slotu.
    fn save_profile(&mut self, slot: usize) {
        let profile = self.current_profile();
        let previous = self.slots[slot].replace(profile);
        match save_slots(&self.slots) {
            Ok(()) => {
                self.remember_slot(slot);
                self.status = crate::trf!("Zapisano profil {}.", "Profile {} saved.", slot + 1);
            }
            Err(e) => {
                self.slots[slot] = previous;
                self.status =
                    crate::trf!("Błąd zapisu profilu: {e}", "Error saving the profile: {e}");
            }
        }
    }

    /// Wczytuje slot do edycji.
    fn load_profile(&mut self, slot: usize) {
        let Some(p) = self.slots[slot].clone() else {
            self.status = crate::trf!("Profil {} jest pusty.", "Profile {} is empty.", slot + 1);
            return;
        };
        match self.use_profile(p) {
            Ok(()) => {
                self.remember_slot(slot);
                self.status = crate::trf!(
                    "Wczytano profil {}. Kliknij „Zastosuj”, aby wysłać go do karty.",
                    "Profile {} loaded. Click “Apply” to send it to the card.",
                    slot + 1
                );
            }
            Err(e) => self.status = crate::trf!("Profil {} {e}.", "Profile {} {e}.", slot + 1),
        }
    }

    /// Eksport bieżących ustawień do wybranego pliku - kopia, która przetrwa
    /// ponowną instalację programu lub systemu.
    fn export_profile(&mut self) {
        let Some(path) = crate::file_dialog::FileDialog::new()
            .set_title(crate::i18n::tr(
                "Eksportuj profil karty graficznej",
                "Export graphics card profile",
            ))
            .add_filter(
                crate::i18n::tr("Profil Tune Center", "Tune Center profile"),
                &["json"],
            )
            .set_file_name("tune-center-profil-gpu.json")
            .save_file()
        else {
            return; // anulowano
        };
        let file = ExportFile {
            format: EXPORT_FORMAT.to_string(),
            version: 1,
            gpu: self.gpus.get(self.gpu).cloned().unwrap_or_default(),
            profile: self.current_profile(),
        };
        let result = serde_json::to_string_pretty(&file)
            .map_err(|e| e.to_string())
            .and_then(|json| std::fs::write(&path, json).map_err(|e| e.to_string()));
        self.status = match result {
            Ok(()) => crate::trf!(
                "Wyeksportowano profil do {}",
                "Profile exported to {}",
                path.display()
            ),
            Err(e) => crate::trf!("Błąd eksportu profilu: {e}", "Profile export error: {e}"),
        };
    }

    /// Import profilu z pliku do edycji. Przyjmuje też pojedynczy profil
    /// zapisany przez starsze wersje programu (`gpu-profile.json`).
    fn import_profile(&mut self) {
        let Some(path) = crate::file_dialog::FileDialog::new()
            .set_title(crate::i18n::tr(
                "Importuj profil karty graficznej",
                "Import graphics card profile",
            ))
            .add_filter(
                crate::i18n::tr("Profil Tune Center", "Tune Center profile"),
                &["json"],
            )
            .pick_file()
        else {
            return; // anulowano
        };
        let profile = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| match serde_json::from_str::<ExportFile>(&text) {
                Ok(file) if file.format == EXPORT_FORMAT => Ok(file.profile),
                Ok(_) => Err(crate::i18n::tr(
                    "to nie jest plik profilu Tune Center",
                    "this is not a Tune Center profile file",
                )
                .to_string()),
                Err(_) => serde_json::from_str::<Profile>(&text).map_err(|_| {
                    crate::i18n::tr(
                        "to nie jest plik profilu Tune Center",
                        "this is not a Tune Center profile file",
                    )
                    .to_string()
                }),
            });
        self.status = match profile.and_then(|p| {
            self.use_profile(p)
                .map_err(|e| crate::trf!("profil {e}", "the profile {e}"))
        }) {
            Ok(()) => {
                self.active_slot = None;
                crate::i18n::tr("Zaimportowano profil. Kliknij „Zastosuj”, aby wysłać go do karty, albo „Zapisz” i numer, aby zachować go w programie.", "Profile imported. Click “Apply” to send it to the card, or “Save” and a number to keep it in the program.")
                    .to_string()
            }
            Err(e) => crate::trf!("Błąd importu profilu: {e}", "Profile import error: {e}"),
        };
    }

    /// Przyciski 1-5 i "Zapisz", jak w MSI Afterburner: po kliknięciu
    /// "Zapisz" numery pulsują i kliknięcie numeru zapisuje profil w tym
    /// slocie. Poza trybem zapisu kliknięcie numeru wczytuje profil.
    fn profile_bar(&mut self, ui: &mut egui::Ui) {
        ui.label(crate::i18n::tr("Profil:", "Profile:"));

        let pulse = if self.save_mode {
            // Pulsowanie wymaga ciągłego odświeżania (20 klatek/s wystarcza).
            ui.ctx().request_repaint_after(crate::ANIMATION_FRAME);
            let t = ui.input(|i| i.time);
            0.5 + 0.5 * (t * 6.0).sin() as f32
        } else {
            0.0
        };

        for slot in 0..SLOTS {
            let filled = self.slots[slot].is_some();
            let label = RichText::new(format!("{}", slot + 1)).strong();
            let mut button = egui::Button::new(label).min_size(egui::vec2(30.0, 25.0));
            if self.save_mode {
                button = button.fill(theme::accent().linear_multiply(0.35 + 0.5 * pulse));
            } else {
                button = button.selected(self.active_slot == Some(slot));
            }

            let hint = if self.save_mode {
                crate::trf!(
                    "Zapisz bieżące ustawienia jako profil {}",
                    "Save current settings as profile {}",
                    slot + 1
                )
            } else if filled {
                crate::trf!("Wczytaj profil {}", "Load profile {}", slot + 1)
            } else {
                crate::trf!("Profil {} jest pusty", "Profile {} is empty", slot + 1)
            };

            let response = ui
                .add_enabled(self.save_mode || filled, button)
                .on_hover_text(hint.clone())
                .on_disabled_hover_text(hint);
            if response.clicked() {
                if self.save_mode {
                    self.save_profile(slot);
                    self.save_mode = false;
                } else {
                    self.load_profile(slot);
                }
            }
        }

        let save = if self.save_mode {
            crate::i18n::tr("Anuluj", "Cancel")
        } else {
            crate::i18n::tr("Zapisz", "Save")
        };
        // Zapis, eksport i import przy prawej krawędzi wiersza (gdy jest miejsce).
        {
            let spacing = ui.spacing().item_spacing.x;
            let needed: f32 = [
                save,
                crate::i18n::tr("Eksportuj", "Export"),
                crate::i18n::tr("Importuj", "Import"),
            ]
            .iter()
            .map(|label| {
                theme::icon_button_width(theme::icon_button_text_width(ui, label)) + spacing
            })
            .sum();
            let free = ui.available_size_before_wrap().x - needed - 2.0 * spacing;
            if free > 0.0 {
                ui.add_space(free);
            }
        }
        if theme::icon_button(ui, Icon::Save, save, true, false)
            .on_hover_text(crate::i18n::tr(
                "Kliknij, a potem wybierz numer od 1 do 5",
                "Click, then choose a number from 1 to 5",
            ))
            .clicked()
        {
            self.save_mode = !self.save_mode;
            self.status = if self.save_mode {
                crate::i18n::tr(
                    "Wybierz numer od 1 do 5, pod którym zapisać profil.",
                    "Choose a number from 1 to 5 to save the profile under.",
                )
                .to_string()
            } else {
                crate::i18n::tr("Anulowano zapis profilu.", "Profile save cancelled.").to_string()
            };
        }

        if theme::icon_button(ui, Icon::Upload, crate::i18n::tr("Eksportuj", "Export"), true, false)
            .on_hover_text(crate::i18n::tr(
                "Zapisuje bieżące ustawienia do wybranego pliku",
                "Saves the current settings to a file you choose",
            ))
            .clicked()
        {
            self.export_profile();
        }
        if theme::icon_button(ui, Icon::Download, crate::i18n::tr("Importuj", "Import"), true, false)
            .on_hover_text(crate::i18n::tr(
                "Wczytuje ustawienia z pliku wyeksportowanego wcześniej",
                "Loads settings from a previously exported file",
            ))
            .clicked()
        {
            self.import_profile();
        }
    }

    /// Nazwa i temperatura wybranej karty odczytane wprost ze sterownika
    /// (NVAPI / ADLX); `None` w trybie demo albo gdy sterownik nie podał wartości.
    pub fn reading(&self) -> Option<(&str, f32)> {
        if self.demo {
            return None;
        }
        let name = self.gpus.get(self.gpu)?;
        Some((name.as_str(), self.monitor.temp_c? as f32))
    }

    /// Domyślny limit mocy karty (TDP) ze sterownika, np. dla plakietki
    /// obciążenia w zakładce POWER.
    /// Nazwa wybranej karty NVIDIA (do wyszukania sterownika); `None` dla AMD i demo.
    pub fn nvidia_name(&self) -> Option<String> {
        if self.demo || self.vendor() != Vendor::Nvidia {
            return None;
        }
        self.gpus.get(self.gpu).cloned()
    }

    pub fn power_limit_w(&self) -> Option<f32> {
        if self.demo {
            return None;
        }
        self.monitor.details.tdp_w.filter(|w| *w > 0.0)
    }

    /// Pobór mocy wybranej karty odczytany wprost ze sterownika.
    pub fn power(&self) -> Option<crate::power::GpuPower> {
        if self.demo {
            return None;
        }
        Some(crate::power::GpuPower {
            name: self.gpus.get(self.gpu)?.clone(),
            kind: match self.vendor() {
                Vendor::Nvidia => "GpuNvidia",
                Vendor::Amd => "GpuAmd",
            },
            watts: self.monitor.power_w?,
        })
    }

    /// Bieżące odczyty wybranej karty (zegary, temperatura, moc).
    pub fn monitor(&self) -> &backend::Monitor {
        &self.monitor
    }

    /// Czy jest prawdziwa karta Nvidia albo AMD (albo wymuszony `--demo`).
    pub fn present(&self) -> bool {
        !self.fallback
    }

    /// Najnowszy odczyt karty z wątku czujników.
    pub fn poll(&mut self) {
        if self.fallback {
            return;
        }
        if let Some(m) = self.sampler.latest() {
            self.monitor = m;
        }
        self.mem.poll();
        self.watch_driver();
    }

    /// Co `WATCH_SECS` s: czy sterownik nie wyczyścił zastosowanych ustawień
    /// (aktualizacja sterownika, jego restart albo reset po awarii). Karta
    /// działa wtedy po cichu na ustawieniach fabrycznych.
    fn watch_driver(&mut self) {
        let Some(expected) = self.last_applied.clone() else { return };
        if self.wiped.is_some() || self.demo || self.watch_read.is_some_and(|t| t.elapsed().as_secs() < WATCH_SECS) {
            return;
        }
        self.watch_read = Some(std::time::Instant::now());
        // Szukanie undervoltu samo zmienia krzywą, a test pamięci jej offset.
        if self.undervolt.shared().running || self.mem.running() {
            return;
        }
        let Ok(curve) = self.backend.curve(self.gpu) else { return };
        let Ok(offsets) = self.backend.offsets(self.gpu) else { return };
        let curve_zero = curve.iter().all(|p| p.delta_khz == 0);
        let core = offsets.core.map_or(0, |c| c.value_khz / 1000);
        let mem = offsets.mem.map_or(0, |c| c.value_khz / 1000);
        if !settings_wiped(&expected, curve_zero, core, mem) {
            return;
        }
        let now = crate::whea::now();
        let after_crash = !crate::chain_check::gpu_reset_times(now.saturating_sub(180)).is_empty();
        let driver = crate::sys_checks::nvidia_driver();
        let new_driver = match (self.driver_at_apply, driver) {
            (Some(a), Some(b)) if a != b => Some((a, b)),
            _ => None,
        };
        self.wiped = Some(Wipe { after_crash, new_driver });
        self.reload();
    }

    /// Pasek: sterownik wyczyścił ustawienia karty - z przyciskiem ponownego zastosowania.
    fn wiped_banner(&mut self, ui: &mut egui::Ui) {
        let Some(w) = self.wiped else { return };
        let version = |v: u32| format!("{}.{:02}", v / 100, v % 100);
        let cause = match (w.new_driver, w.after_crash) {
            (Some((a, b)), _) => crate::trf!("zainstalowano nowy sterownik ({} → {})", "a new driver was installed ({} → {})", version(a), version(b)),
            (None, true) => crate::i18n::tr("karta zresetowała się po awarii (TDR)", "the card reset after a crash (TDR)").to_owned(),
            (None, false) => crate::i18n::tr("sterownik karty został uruchomiony ponownie", "the graphics driver was restarted").to_owned(),
        };
        let advice = if w.after_crash {
            crate::i18n::tr(
                "Profil mógł być niestabilny - zanim go zastosujesz, sprawdź Awarie a profile (TUNE > System > Diagnostyka i naprawa) albo podnieś napięcie o krok.",
                "The profile may have been unstable - before applying it again, check Crashes and profiles (TUNE > System > Diagnostics and repair) or raise the voltage one step.",
            )
        } else {
            crate::i18n::tr("Karta działa teraz na ustawieniach fabrycznych.", "The card now runs at stock settings.")
        };
        let label = self.last_applied.is_some().then(|| self.active_slot.map_or(crate::i18n::tr("Zastosuj ponownie", "Apply again").to_owned(), |s| crate::trf!("Zastosuj ponownie profil {}", "Apply profile {} again", s + 1)));
        let mut reapply = false;
        let mut dismiss = false;
        theme::card(10, 10).show(ui, |ui| {
            ui.label(RichText::new(crate::trf!("⚠ Ustawienia karty zniknęły: {cause}.", "⚠ The card settings are gone: {cause}.")).strong().color(theme::warn()));
            ui.label(RichText::new(advice).size(12.5).color(theme::muted()));
            ui.horizontal(|ui| {
                if let Some(l) = &label {
                    reapply = ui.button(l).clicked();
                }
                dismiss = ui.button(crate::i18n::tr("Zostaw fabryczne", "Keep stock")).clicked();
            });
        });
        ui.add_space(6.0);
        if reapply {
            if let Some(p) = self.last_applied.clone() {
                if self.use_profile(p).is_ok() {
                    self.apply();
                }
            }
            self.wiped = None;
        } else if dismiss {
            self.wiped = None;
            self.last_applied = None;
        }
    }

    // ------------------------------ zakładki -------------------------------

    /// Włącza albo wyłącza HAGS w ustawieniach Windows.
    fn set_hags(&mut self, enabled: bool) {
        match crate::hags::set(enabled) {
            Ok(()) => {
                self.hags = crate::hags::read();
                self.hags_pending = true;
                self.status = if enabled {
                    crate::i18n::tr(
                        "HAGS włączone. Zmiana zadziała po restarcie komputera.",
                        "HAGS turned on. The change takes effect after the computer restarts.",
                    )
                } else {
                    crate::i18n::tr(
                        "HAGS wyłączone. Zmiana zadziała po restarcie komputera.",
                        "HAGS turned off. The change takes effect after the computer restarts.",
                    )
                }
                .to_string();
            }
            Err(e) => self.status = crate::trf!("HAGS: {e}.", "HAGS: {e}."),
        }
    }

    /// Ustawienia systemu dotyczące karty: HAGS i Resizable BAR.
    fn system_info(&mut self, ui: &mut egui::Ui) {
        ui.add_space(16.0);
        ui.heading("System");
        ui.add_space(4.0);
        let mut toggle = None;
        egui::Grid::new("system")
            .num_columns(2)
            .spacing([40.0, 8.0])
            .striped(true)
            .show(ui, |ui| {
                ui.label("HAGS").on_hover_text(crate::i18n::tr(
                    "Sprzętowo przyspieszane planowanie GPU (Hardware-accelerated GPU scheduling).",
                    "Hardware-accelerated GPU scheduling.",
                ));
                ui.horizontal(|ui| {
                    let (text, color) = match self.hags {
                        Some(true) => (crate::i18n::tr("włączone", "on"), theme::accent()),
                        Some(false) => (crate::i18n::tr("wyłączone", "off"), theme::text()),
                        None => (
                            crate::i18n::tr("nieustawione (wyłączone)", "not set (off)"),
                            theme::muted(),
                        ),
                    };
                    ui.label(RichText::new(text).color(color));
                    let enabled = self.hags == Some(true);
                    let button = if enabled {
                        crate::i18n::tr("Wyłącz", "Turn off")
                    } else {
                        crate::i18n::tr("Włącz", "Turn on")
                    };
                    if ui.small_button(button).clicked() {
                        toggle = Some(!enabled);
                    }
                    if self.hags_pending {
                        ui.label(
                            RichText::new(crate::i18n::tr(
                                "wymaga restartu komputera",
                                "restart required",
                            ))
                            .color(theme::warn()),
                        );
                    }
                });
                ui.end_row();

                // Sprzętowa kolejka flipów (WDDM 3.0): działa tylko przy włączonym HAGS.
                ui.label(crate::i18n::tr("Sprzętowa kolejka flipów", "Hardware flip queue")).on_hover_text(crate::i18n::tr(
                    "Windows 11 (WDDM 3.0): gotowa klatka gry trafia na ekran bez powrotu do procesora - mniej pominiętych klatek i mniej pracy procesora między klatkami. Windows włącza ją tylko przy włączonym HAGS, a sterownik karty musi ją obsługiwać. Efekt widać w pomiarze FPS: opóźnienie Present → ekran.",
                    "Windows 11 (WDDM 3.0): a finished game frame goes to the display without a round trip to the CPU - fewer missed frames and less CPU work between frames. Windows turns it on only with HAGS on, and the graphics driver must support it. The effect shows in the FPS measurement: Present → display latency.",
                ));
                {
                    use crate::hags::FlipQueue;
                    let (text, color) = match self.flip_queue {
                        FlipQueue::Active => (crate::i18n::tr("aktywna", "active").to_owned(), theme::accent()),
                        FlipQueue::Inactive { experimental } => {
                            let why = if self.hags == Some(true) {
                                crate::i18n::tr("nieaktywna (po włączeniu HAGS potrzebny restart)", "inactive (a restart is needed after turning HAGS on)")
                            } else {
                                crate::i18n::tr("nieaktywna - włącz HAGS", "inactive - turn HAGS on")
                            };
                            let text = if experimental {
                                crate::trf!("{why}; sterownik: eksperymentalna", "{why}; driver: experimental")
                            } else {
                                why.to_owned()
                            };
                            (text, theme::warn())
                        }
                        FlipQueue::Unsupported => (crate::i18n::tr("sterownik karty jej nie obsługuje", "the graphics driver does not support it").to_owned(), theme::muted()),
                        FlipQueue::Unknown => (
                            crate::i18n::tr("brak odczytu (wymaga Windows 11 i sterownika WDDM 3.0)", "no reading (needs Windows 11 and a WDDM 3.0 driver)").to_owned(),
                            theme::muted(),
                        ),
                    };
                    ui.label(RichText::new(text).color(color));
                }
                ui.end_row();

                // Łącze PCI Express karty (właściwości urządzenia z Menedżera konfiguracji).
                if self.pcie.0.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(2)) {
                    self.pcie = (Some(std::time::Instant::now()), crate::tune::devices::gpu_link());
                }
                if let Some(link) = self.pcie.1 {
                    ui.label(crate::i18n::tr("Łącze PCIe", "PCIe link")).on_hover_text(crate::i18n::tr(
                        "Prędkość (generacja PCIe) i szerokość (liczba linii) łącza karty graficznej, teraz i maksymalnie. Karta sama zwalnia łącze w spoczynku (np. Gen1), a pod obciążeniem wraca do pełnej prędkości - to normalne. „Maks.” to możliwość samej karty - jeśli płyta główna albo procesor obsługuje niższą generację (np. karta Gen5 w gnieździe Gen4), łącze pracuje w niższej i to też jest normalne. Węższe łącze niż maksymalne (np. x8 zamiast x16) w grze oznacza zwykle złe gniazdo płyty, kartę rozszerzeń w drugim gnieździe dzielącą linie albo ustawienie BIOS-u.",
                        "The speed (PCIe generation) and width (number of lanes) of the graphics card's link, now and at most. The card slows the link down by itself when idle (e.g. Gen1) and returns to full speed under load - that is normal. \"Max\" is what the card itself supports - if the motherboard or processor supports a lower generation (e.g. a Gen5 card in a Gen4 slot), the link runs at the lower one, which is also normal. A narrower link than the maximum (e.g. x8 instead of x16) in a game usually means the wrong motherboard slot, an expansion card in a second slot sharing lanes, or a BIOS setting.",
                    ));
                    let color = if crate::tune::devices::link_narrow(link) { theme::warn() } else { theme::text() };
                    ui.label(RichText::new(crate::tune::devices::link_text(link)).color(color));
                    ui.end_row();
                }

                // VRR (tearing) i sprzętowa kompozycja (DirectFlip ze skalowaniem).
                let caps = self.display_caps;
                if let Some(tearing) = caps.tearing {
                    ui.label("VRR / tearing").on_hover_text(crate::i18n::tr(
                        "Czy system pozwala grom w modelu flip wyświetlać klatki bez czekania na odświeżenie (DXGI_FEATURE_PRESENT_ALLOW_TEARING) - według dokumentacji Microsoftu to warunek działania G-SYNC/FreeSync (VRR). Brak oznacza zwykle stary sterownik albo ekran bez VRR.",
                        "Whether the system lets games using the flip model show frames without waiting for the refresh (DXGI_FEATURE_PRESENT_ALLOW_TEARING) - according to Microsoft's documentation it is required for G-SYNC/FreeSync (VRR). Missing usually means an old driver or a display without VRR.",
                    ));
                    let (text, color) = if tearing {
                        (crate::i18n::tr("obsługiwane", "supported"), theme::accent())
                    } else {
                        (crate::i18n::tr("nieobsługiwane", "not supported"), theme::warn())
                    };
                    ui.label(RichText::new(text).color(color));
                    ui.end_row();
                }
                if let Some(flags) = caps.composition {
                    ui.label(crate::i18n::tr("Sprzętowa kompozycja", "Hardware composition")).on_hover_text(crate::i18n::tr(
                        "Czy ekran albo karta sama skaluje obraz gry (DirectFlip ze skalowaniem, IDXGIOutput6::CheckHardwareCompositionSupport). Wtedy gra w rozdzielczości innej niż ekran nadal trafia na ekran bezpośrednio, bez kompozycji pulpitu i jej dodatkowej klatki opóźnienia.",
                        "Whether the display or the card scales the game's picture by itself (DirectFlip with scaling, IDXGIOutput6::CheckHardwareCompositionSupport). Then a game in a resolution other than the display's still goes to the screen directly, without desktop composition and its extra frame of latency.",
                    ));
                    ui.label(crate::display_caps::composition_text(flags));
                    ui.end_row();
                }

                ui.label("Resizable BAR");
                match self.rebar.state() {
                    crate::rebar::State::Checking => {
                        ui.label(
                            RichText::new(crate::i18n::tr("sprawdzanie...", "checking..."))
                                .color(theme::muted()),
                        );
                    }
                    crate::rebar::State::Known(mb) if mb > REBAR_OFF_MB => {
                        ui.label(
                            RichText::new(crate::trf!(
                                "włączony (okno pamięci {mb} MB)",
                                "on (memory window {mb} MB)"
                            ))
                            .color(theme::accent()),
                        );
                    }
                    crate::rebar::State::Known(mb) => {
                        ui.label(crate::trf!(
                            "wyłączony (okno pamięci {mb} MB)",
                            "off (memory window {mb} MB)"
                        ));
                    }
                    crate::rebar::State::Unknown => {
                        ui.label(
                            RichText::new(crate::i18n::tr("nieznane", "unknown"))
                                .color(theme::muted()),
                        );
                    }
                }
                ui.end_row();

                if self.gsp.available() {
                    ui.label(crate::i18n::tr("Firmware GSP (eksperymentalne)", "GSP firmware (experimental)"))
                        .on_hover_text(crate::gsp::HOVER.get());
                    ui.horizontal_wrapped(|ui| self.gsp.controls(ui));
                    ui.end_row();
                }
            });
        if let Some(enabled) = toggle {
            self.set_hags(enabled);
        }
        if let Some(text) = self.gsp.finish(ui) {
            self.status = text;
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(crate::i18n::tr(
                "HAGS to ustawienie Windows (Ekran > Grafika); pokazany stan to ustawienie, a zmiana działa po restarcie. Jeśli karta lub sterownik nie obsługuje HAGS, włączenie nic nie zmienia. Resizable BAR włącza się w BIOS-ie płyty głównej.",
                "HAGS is a Windows setting (Display > Graphics); the state shown is the setting, and a change takes effect after a restart. If the card or driver does not support HAGS, turning it on changes nothing. Resizable BAR is enabled in the motherboard BIOS.",
            ))
            .size(11.5)
            .color(theme::muted()),
        );
    }

    fn tab_info(&mut self, ui: &mut egui::Ui, snap: Option<&Snapshot>) {
        theme::title(ui, &self.gpus.get(self.gpu).cloned().unwrap_or_default());
        // Pod oknem gry nikt tego nie widzi: bez kosztownych odczytów (pomiar
        // łącza PCIe zajmuje sterownik na ok. 60 ms) i bez własnego odświeżania.
        let covered = crate::tray::covered_by_game();
        {
            let samples = self.sampler.samples.lock().unwrap();
            if !covered {
                self.sampler.want_detail();
            }
            self.sensors.ui(ui, &samples, snap);
        }
        if !covered {
            ui.ctx().request_repaint_after(Duration::from_millis(1000));
        }

        ui.add_space(16.0);
        ui.heading(crate::i18n::tr("Aktywne ustawienia", "Active settings"));
        ui.add_space(4.0);
        egui::Grid::new("active")
            .num_columns(2)
            .spacing([40.0, 8.0])
            .striped(true)
            .show(ui, |ui| {
                let amd = self.vendor() == Vendor::Amd;
                ui.label(if amd {
                    crate::i18n::tr("Maks. zegar rdzenia", "Max core clock")
                } else {
                    crate::i18n::tr("Offset rdzenia", "Core offset")
                });
                ui.label(fmt(self.offsets.core.map(|c| c.value_khz / 1000), "MHz"));
                ui.end_row();
                ui.label(if amd {
                    crate::i18n::tr("Maks. zegar pamięci", "Max memory clock")
                } else {
                    crate::i18n::tr("Offset pamięci", "Memory offset")
                });
                ui.label(fmt(self.offsets.mem.map(|c| c.value_khz / 1000), "MHz"));
                ui.end_row();
                ui.label(crate::i18n::tr("Punkty krzywej V/F", "V/F curve points"));
                ui.label(if amd {
                    crate::i18n::tr("niedostępna dla kart AMD", "not available for AMD cards")
                        .to_string()
                } else if self.curve.points.is_empty() {
                    crate::i18n::tr("niedostępna", "unavailable").to_string()
                } else {
                    let changed = self
                        .curve
                        .points
                        .iter()
                        .filter(|p| p.applied_khz != 0)
                        .count();
                    crate::trf!(
                        "{} (zmienionych: {changed})",
                        "{} (changed: {changed})",
                        self.curve.points.len()
                    )
                });
                ui.end_row();
            });

        self.system_info(ui);
    }

    fn tab_clocks(&mut self, ui: &mut egui::Ui) {
        let amd = self.vendor() == Vendor::Amd;
        ui.heading(if amd {
            crate::i18n::tr("Maksymalne zegary", "Maximum clocks")
        } else {
            crate::i18n::tr("Offsety zegarów", "Clock offsets")
        });
        ui.add_space(4.0);
        if let Some(e) = &self.offsets_err {
            ui.colored_label(theme::hot(), e);
            return;
        }
        ui.spacing_mut().slider_width = (ui.available_width() - 160.0).max(120.0);

        ui.label(if amd {
            crate::i18n::tr("Rdzeń (maksymalny zegar)", "Core (maximum clock)")
        } else {
            crate::i18n::tr(
                "Rdzeń (przesuwa całą krzywą V/F)",
                "Core (shifts the whole V/F curve)",
            )
        });
        match self.offsets.core {
            Some(c) => {
                ui.add(
                    egui::Slider::new(&mut self.core_new_mhz, c.min_khz / 1000..=c.max_khz / 1000)
                        .suffix(" MHz"),
                );
            }
            None => {
                ui.weak(crate::i18n::tr(
                    "Niedostępne dla tej karty.",
                    "Not available for this card.",
                ));
            }
        }
        ui.add_space(12.0);
        if amd {
            ui.label(crate::i18n::tr("Pamięć (maksymalny zegar)", "Memory (maximum clock)"));
        }
        match self.offsets.mem {
            // Karty Nvidia: suwak pamięci jest obok jej testu.
            Some(c) if !amd => {
                ui.horizontal(|ui| {
                    ui.label(crate::trf!("Offset pamięci: {:+} MHz.", "Memory offset: {:+} MHz.", c.value_khz / 1000));
                    if ui.link(crate::i18n::tr("Zmień w zakładce Pamięć", "Change it on the Memory page")).clicked() {
                        self.tab = Tab::Memory;
                    }
                });
            }
            Some(c) => {
                ui.add(
                    egui::Slider::new(&mut self.mem_new_mhz, c.min_khz / 1000..=c.max_khz / 1000)
                        .suffix(" MHz"),
                );
            }
            None => {
                ui.weak(crate::i18n::tr(
                    "Niedostępne dla tej karty.",
                    "Not available for this card.",
                ));
            }
        }
        ui.add_space(16.0);
        ui.weak(if amd {
            crate::i18n::tr("Zakresy suwaków podaje sterownik. Dla kart AMD ustawia się bezwzględną wartość maksymalnego zegara, a nie offset. Krzywa V/F nie jest dostępna.", "Slider ranges come from the driver. For AMD cards you set the absolute maximum clock, not an offset. The V/F curve is not available.")
        } else {
            crate::i18n::tr("Zakresy suwaków podaje sterownik. Ustawienia nie są zapisywane w karcie: znikają po restarcie systemu lub sterownika.", "Slider ranges come from the driver. Settings are not stored in the card: they are lost when the system or driver restarts.")
        });
        if !amd && !self.demo {
            self.locks_section(ui);
            self.core_limit_section(ui);
        }
    }

    /// Blokady zegara i napięcia założone w sterowniku przez dowolny program
    /// (Tune Center, plan Eco, Afterburner, nvidia-smi...). Odczyt co 3 s.
    fn locks_section(&mut self, ui: &mut egui::Ui) {
        if self.locks_read.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(3)) {
            self.locks_read = Some(std::time::Instant::now());
            self.locks = self.backend.client_locks(self.gpu);
        }
        let Some(locks) = &self.locks else { return };
        ui.add_space(20.0);
        ui.separator();
        ui.add_space(6.0);
        let hover = crate::i18n::tr(
            "Tabela blokad sterownika NVIDIA: sufit i podłoga zegara rdzenia oraz blokada napięcia punktu krzywej, założone przez dowolny program - Tune Center (limit zegara, plan Eco), MSI Afterburner, nvidia-smi i inne. Blokada, której nie zakładałeś, oznacza, że inny program steruje kartą i może zmieniać wyniki testów. Tylko odczyt.",
            "The NVIDIA driver's lock table: the core clock ceiling and floor and a V/F point voltage lock, held by any program - Tune Center (clock limit, Eco plan), MSI Afterburner, nvidia-smi and others. A lock you did not set means another program controls the card and may change test results. Read only.",
        );
        let (text, color) = match locks {
            Err(e) => (crate::trf!("nie udało się odczytać ({e})", "could not read ({e})"), theme::warn()),
            Ok(None) => (crate::i18n::tr("tabela w nieznanym układzie (inny sterownik) - pominięto", "table in an unknown layout (different driver) - skipped").to_owned(), theme::muted()),
            Ok(Some(l)) if !l.any() => (crate::i18n::tr("brak - zegar i napięcie są wolne", "none - clock and voltage are free").to_owned(), theme::ok()),
            Ok(Some(l)) => {
                let mut parts = Vec::new();
                if let Some(m) = l.max_mhz {
                    parts.push(crate::trf!("sufit zegara {m} MHz", "clock ceiling {m} MHz"));
                }
                if let Some(m) = l.min_mhz {
                    parts.push(crate::trf!("podłoga zegara {m} MHz", "clock floor {m} MHz"));
                }
                if let Some(v) = l.voltage_mv {
                    parts.push(crate::trf!("blokada napięcia {v} mV", "voltage lock {v} mV"));
                }
                (parts.join(", "), theme::warn())
            }
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(crate::i18n::tr("Blokady w sterowniku:", "Driver locks:")).strong()).on_hover_text(hover);
            ui.label(egui::RichText::new(text).color(color)).on_hover_text(hover);
        });
    }

    /// „Limit rdzenia”: maksymalny offset rdzenia zapisany w rejestrze
    /// sterownika jako łatka BIOS-u (tylko RTX 50 ze sprawdzonym BIOS-em).
    fn core_limit_section(&mut self, ui: &mut egui::Ui) {
        use rom_override::{Status, MAX_MHZ, STOCK_MHZ};
        ui.add_space(20.0);
        ui.separator();
        ui.add_space(6.0);
        ui.label(egui::RichText::new(crate::i18n::tr("Limit rdzenia (rejestr)", "Core limit (registry)")).strong());
        ui.weak(crate::i18n::tr(
            "Tylko karty serii RTX 50. Podnosi maksymalny offset rdzenia (zwykle +1000 MHz), także dla punktów krzywej V/F. Sterownik wczytuje go z rejestru przy starcie karty; BIOS w karcie się nie zmienia.",
            "RTX 50 series only. Raises the maximum core offset (normally +1000 MHz), also for V/F curve points. The driver reads it from the registry when the card starts; the card's BIOS is not changed.",
        ));
        ui.add_space(4.0);
        // Stan rejestru odczytywany co 3 s (zmiana z innego narzędzia też jest widoczna).
        if self.rom_read.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(3)) {
            let before = match &self.rom { Some(Status::Ready { saved, .. }) => Some(*saved), _ => None };
            let s = rom_override::status();
            if let Status::Ready { saved, .. } = &s {
                if before != Some(*saved) {
                    self.rom_new = *saved;
                }
            }
            self.rom = Some(s);
            self.rom_read = Some(std::time::Instant::now());
        }
        let Some(status) = self.rom.as_ref() else { return };
        match status.clone() {
            Status::Unsupported(why) => {
                ui.weak(why);
            }
            Status::Ready { bios, saved, other_patches, .. } => {
                let active = self.offsets.core.map(|c| c.max_khz / 1000);
                ui.label(crate::trf!(
                    "BIOS: {} · aktywny limit: +{} MHz · w rejestrze: +{} MHz",
                    "BIOS: {} · active limit: +{} MHz · in registry: +{} MHz",
                    bios.name,
                    active.map_or("?".to_string(), |a| a.to_string()),
                    saved
                ));
                if other_patches > 0 {
                    ui.weak(crate::trf!(
                        "W tej samej wartości są też inne zmiany BIOS-u ({}) - zostaną nietknięte.",
                        "The same value also holds other BIOS changes ({}) - they stay untouched.",
                        other_patches
                    ));
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().slider_width = 260.0;
                    ui.add(egui::Slider::new(&mut self.rom_new, STOCK_MHZ..=MAX_MHZ).step_by(25.0).prefix("+").suffix(" MHz"));
                    let changed = self.rom_new != saved;
                    if ui.add_enabled(changed, egui::Button::new(crate::i18n::tr("Zapisz w rejestrze", "Save to registry"))).clicked() {
                        self.rom_msg = Some(match rom_override::apply(self.rom_new) {
                            Ok(()) => (true, crate::i18n::tr(
                                "Zapisano. Zmiana zadziała po resecie sterownika karty albo ponownym uruchomieniu Windows.",
                                "Saved. The change takes effect after a graphics driver reset or a Windows restart.",
                            ).to_string()),
                            Err(e) => (false, e),
                        });
                        self.rom_read = None;
                    }
                    if ui.add_enabled(saved != STOCK_MHZ, egui::Button::new(crate::i18n::tr("Przywróć +1000", "Restore +1000"))).clicked() {
                        self.rom_new = STOCK_MHZ;
                        self.rom_msg = Some(match rom_override::apply(STOCK_MHZ) {
                            Ok(()) => (true, crate::i18n::tr(
                                "Przywrócono zwykły limit. Zmiana zadziała po resecie sterownika karty albo ponownym uruchomieniu Windows.",
                                "Normal limit restored. The change takes effect after a graphics driver reset or a Windows restart.",
                            ).to_string()),
                            Err(e) => (false, e),
                        });
                        self.rom_read = None;
                    }
                });
                if active.is_some_and(|a| a != saved) {
                    ui.colored_label(theme::warn(), crate::i18n::tr(
                        "Wartość w rejestrze różni się od aktywnej. Zadziała po resecie sterownika karty albo po ponownym uruchomieniu Windows.",
                        "The registry value differs from the active one. It takes effect after a graphics driver reset or a Windows restart.",
                    ));
                    ui.horizontal(|ui| {
                        let label = if self.rom_confirm {
                            crate::i18n::tr("Potwierdź reset sterownika", "Confirm driver reset")
                        } else {
                            crate::i18n::tr("Zresetuj sterownik karty", "Reset graphics driver")
                        };
                        if ui.button(label).clicked() {
                            if self.rom_confirm {
                                self.rom_confirm = false;
                                match rom_override::reset_driver_and_restart() {
                                    Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                                    Err(e) => self.rom_msg = Some((false, e)),
                                }
                            } else {
                                self.rom_confirm = true;
                            }
                        }
                        if self.rom_confirm && ui.button(crate::i18n::tr("Anuluj", "Cancel")).clicked() {
                            self.rom_confirm = false;
                        }
                    });
                    if self.rom_confirm {
                        ui.colored_label(theme::warn(), crate::i18n::tr(
                            "Ekran zgaśnie na kilka sekund, a gry i programy używające karty mogą się zamknąć. Tune Center zamknie się i uruchomi ponownie sam.",
                            "The screen goes blank for a few seconds and games or programs using the card may close. Tune Center closes and starts again by itself.",
                        ));
                    }
                }
                ui.weak(crate::i18n::tr(
                    "Wyższy limit nie oznacza wyższego zegara: powyżej ok. 2500 MHz karta sama podnosi napięcie. Przy problemie ze startem karty (błąd 43) usuń wartość romOverride00 z klucza karty w rejestrze albo przywróć +1000 i uruchom Windows ponownie.",
                    "A higher limit does not mean a higher clock: above about 2500 MHz the card raises its voltage by itself. If the card fails to start (code 43), remove the romOverride00 value from the card's registry key or restore +1000 and restart Windows.",
                ));
            }
        }
        if let Some((ok, msg)) = &self.rom_msg {
            ui.colored_label(if *ok { theme::ok() } else { theme::hot() }, msg);
        }
    }

    fn tab_memory(&mut self, ui: &mut egui::Ui) {
        let blocked = if self.gpu != 0 {
            Some(crate::i18n::tr("Test działa tylko na pierwszej karcie z listy.", "The test works only on the first card in the list."))
        } else if self.undervolt.shared().running {
            Some(crate::i18n::tr("Trwają pomiary krzywej V/F - poczekaj na ich koniec.", "V/F curve measurements are running - wait for them to end."))
        } else {
            None
        };
        let name = self.gpus.get(self.gpu).cloned().unwrap_or_default();
        let view = mem_tab::View {
            card: &name,
            offset: self.offsets.mem.map(|c| (c.value_khz / 1000, c.max_khz / 1000)),
            min_mhz: self.offsets.mem.map_or(0, |c| c.min_khz / 1000),
            clock_mhz: self.monitor.mem_mhz,
            temp_c: self.monitor.details.mem_temp_c,
            total_mb: self.monitor.details.mem_total_mb,
            blocked,
        };
        let locked = self.settings.mem_lock;
        let action = self.mem.ui(ui, &view, &mut self.mem_new_mhz, &mut self.settings.mem_lock);
        if self.settings.mem_lock != locked && !self.demo {
            save_settings(&self.settings);
        }
        match action {
            mem_tab::Action::None => {}
            mem_tab::Action::Set(mhz) => {
                // Inne niezastosowane zmiany nie mogą pójść do karty przy okazji.
                let others = self.core_dirty() || self.curve.dirty() || self.clock_limit != self.clock_limit_applied;
                self.mem_new_mhz = mhz;
                if others {
                    self.status = crate::i18n::tr(
                        "Offset pamięci wpisany. Są też inne niezastosowane zmiany - kliknij „Zastosuj”, aby wysłać wszystkie.",
                        "Memory offset entered. There are other unapplied changes too - click “Apply” to send them all.",
                    )
                    .to_string();
                } else {
                    self.apply();
                }
            }
            mem_tab::Action::Save => {
                self.save_mode = true;
                self.status = crate::i18n::tr(
                    "Wybierz numer od 1 do 5, pod którym zapisać profil.",
                    "Choose a number from 1 to 5 to save the profile under.",
                )
                .to_string();
            }
        }
    }

    fn tab_curve(&mut self, ui: &mut egui::Ui) {
        if let Some(e) = &self.curve_err {
            ui.heading(crate::i18n::tr("Krzywa V/F", "V/F curve"));
            ui.colored_label(theme::hot(), e);
            ui.weak(crate::i18n::tr(
                "Krzywa V/F jest dostępna od serii GTX 10 wzwyż.",
                "The V/F curve is available from the GTX 10 series onward.",
            ));
            return;
        }
        // Sprawność: po pomiarach (krzywa zmieniana w osobnym wątku) wczytujemy
        // krzywą z karty; wybrany limit idzie przez zwykłe „Zastosuj”.
        let mut searching = false;
        if !self.demo && self.vendor() == Vendor::Nvidia {
            if self.undervolt.shared().changed {
                self.undervolt.seen();
                self.reload();
                // Pomiary zdjęły limit zegara - przywracamy ten z edycji.
                self.clock_limit_applied = None;
                if self.clock_limit.is_some() {
                    self.apply();
                }
            }
            let name = self.gpus.get(self.gpu).cloned().unwrap_or_default();
            let (action, running) = undervolt::ui(&self.undervolt, ui, self.gpu, &name, &mut self.efficiency_step, self.clock_limit_applied);
            searching = running;
            match action {
                undervolt::Action::None => {}
                undervolt::Action::Apply(deltas, anchor) => {
                    // Jak w pomiarach: bez offsetu rdzenia i limitu zegara, krzywa
                    // płaska od wybranego napięcia.
                    self.core_new_mhz = 0;
                    self.clock_limit = None;
                    for (index, khz) in deltas {
                        self.curve.set_delta_by_index(index, khz);
                    }
                    self.curve.flat_from = Some(anchor);
                    self.apply();
                }
                undervolt::Action::Stock => {
                    self.core_new_mhz = 0;
                    self.curve.zero_all();
                    self.clock_limit = None;
                    self.apply();
                }
                undervolt::Action::ClearLimit => {
                    self.clock_limit = None;
                    self.apply();
                }
            }
            ui.add_space(6.0);
        }
        let live = match (self.monitor.voltage_mv, self.monitor.core_mhz) {
            (Some(mv), Some(mhz)) => Some((mv, mhz)),
            _ => None,
        };
        if let Some((mv, lowest, target)) = self.curve.unreachable_flat() {
            let (lo, _) = curve_editor::delta_range();
            ui.label(egui::RichText::new(crate::trf!(
                "⚠ Punkty od {mv:.0} mV w górę nie zejdą do {target:.0} MHz - najniżej do {lowest:.0} MHz, bo sterownik pozwala obniżyć punkt najwyżej o {} MHz. Krzywa nie będzie płaska i karta sięgnie po wyższe napięcie. Wyrównaj od wyższego punktu albo przy wyższym zegarze.",
                "⚠ Points from {mv:.0} mV up cannot go down to {target:.0} MHz - only to {lowest:.0} MHz, because the driver lets a point drop by at most {} MHz. The curve will not be flat and the card will reach for a higher voltage. Flatten from a higher point or at a higher clock.",
                -lo / 1000
            )).size(12.5).color(theme::warn()));
        }
        ui.add_enabled_ui(!searching, |ui| self.curve.ui(ui, live));
    }
}

impl Drop for GpuTab {
    /// Zwykłe zamknięcie programu to nie zawieszenie: usuwamy znacznik,
    /// żeby automatyczne stosowanie profilu nie wyłączyło się bez powodu.
    fn drop(&mut self) {
        // Program zamknięty w trakcie testu pamięci: wątek testu nie zdąży
        // przywrócić offsetu.
        if let Some(original) = self.mem.abort() {
            if self.backend.set_offset(0, Domain::Memory, original * 1000).is_ok() {
                mem_scan::forget();
            }
        }
        if let Some(marker) = pending_marker() {
            let _ = std::fs::remove_file(marker);
        }
    }
}

impl GpuTab {
    /// Wersja sterownika pokazywana obok limitu mocy: (nazwa, krótka
    /// wersja, pełna wersja); `None`, gdy nieznana.
    pub fn set_driver(&mut self, driver: Option<(String, String, String)>) {
        self.sensors.driver = driver;
    }

    /// Rysuje całą zakładkę wewnątrz przekazanego obszaru.
    pub fn ui(&mut self, ui: &mut egui::Ui, snap: Option<&Snapshot>) {
        self.poll();
        // W trakcie testu pamięci karta należy do niego.
        let testing = self.mem.running();
        if self.wiped.is_some() {
            egui::Panel::top("gpu_wiped").frame(egui::Frame::NONE).show(ui, |ui| self.wiped_banner(ui));
        }

        egui::Panel::top("gpu_header")
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let before = self.gpu;
                    let width = (ui.available_width() - 16.0).clamp(120.0, 280.0);
                    ui.add_enabled_ui(!testing, |ui| {
                        egui::ComboBox::from_id_salt("gpu")
                            .width(width)
                            .selected_text(self.gpus.get(self.gpu).cloned().unwrap_or_default())
                            .show_ui(ui, |ui| {
                                for (i, name) in self.gpus.iter().enumerate() {
                                    ui.selectable_value(&mut self.gpu, i, name);
                                }
                            });
                    });
                    if self.gpu != before {
                        self.reload();
                    }
                    ui.separator();
                    for (tab, icon, label) in [
                        (Tab::Info, Icon::About, crate::i18n::tr("Informacje", "Info")),
                        (Tab::Clocks, Icon::Clock, crate::i18n::tr("Zegary", "Clocks")),
                    ] {
                        if theme::sub_tab_icon(ui, Some(icon), label, self.tab == tab).clicked() {
                            self.tab = tab;
                        }
                    }
                    // Karty AMD nie udostępniają krzywej V/F - opcja jest wyszarzona.
                    let has_curve = self.vendor() != Vendor::Amd;
                    if has_curve {
                        if theme::sub_tab_icon(
                            ui,
                            Some(Icon::Curve),
                            crate::i18n::tr("Krzywa V/F", "V/F curve"),
                            self.tab == Tab::Curve,
                        )
                        .clicked()
                        {
                            self.tab = Tab::Curve;
                        }
                        if theme::sub_tab_icon(ui, Some(Icon::Memory), crate::i18n::tr("Pamięć", "Memory"), self.tab == Tab::Memory).clicked() {
                            self.tab = Tab::Memory;
                        }
                    } else {
                        ui.add_enabled(
                            false,
                            egui::Button::selectable(
                                false,
                                crate::i18n::tr("Krzywa V/F", "V/F curve"),
                            ),
                        )
                        .on_disabled_hover_text(crate::i18n::tr(
                            "Niedostępne dla kart AMD",
                            "Not available for AMD cards",
                        ));
                    }
                    if self.demo {
                        ui.separator();
                        crate::icons::show(ui, Icon::Flask, 16.0, theme::warn());
                        ui.label(
                            RichText::new(crate::i18n::tr("TRYB DEMO", "DEMO MODE"))
                                .color(theme::warn())
                                .strong(),
                        );
                    }
                });
                ui.add_space(4.0);
            });

        egui::Panel::bottom("gpu_footer")
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                if testing {
                    ui.disable();
                }
                ui.add_space(5.0);
                // Wszystkie przyciski w jednym wierszu.
                ui.horizontal_wrapped(|ui| {
                    let dirty = self.dirty();
                    if theme::icon_button(ui, Icon::Check, crate::i18n::tr("Zastosuj", "Apply"), dirty, true)
                        .clicked()
                    {
                        self.apply();
                    }
                    if theme::icon_button(
                        ui,
                        Icon::Refresh,
                        crate::i18n::tr("Przywróć fabryczne", "Restore stock"),
                        true,
                        false,
                    )
                    .clicked()
                    {
                        self.reset_defaults();
                    }
                    if theme::icon_button(
                        ui,
                        Icon::Sync,
                        crate::i18n::tr("Odczytaj z karty", "Read from card"),
                        true,
                        false,
                    )
                    .clicked()
                    {
                        self.reload();
                        self.status = crate::i18n::tr("Odczytano ustawienia z karty.", "Settings read from the card.").to_string();
                    }
                    ui.separator();
                    self.profile_bar(ui);
                });
                ui.add_space(2.0);
                // Drugi wiersz: stosowanie profilu przy starcie i komunikat.
                ui.horizontal_wrapped(|ui| {
                    if !self.demo {
                        let mut auto = self.settings.auto_apply;
                        let label = match self.settings.last_slot {
                            Some(slot) => crate::trf!("Uruchamiaj profil {} z Windows", "Apply profile {} with Windows", slot + 1),
                            None => crate::i18n::tr("Uruchamiaj profil z Windows", "Apply profile with Windows").to_string(),
                        };
                        if ui
                            .checkbox(&mut auto, label)
                            .on_hover_text(
                                crate::i18n::tr("Przy każdym uruchomieniu programu stosuje ostatnio zapisany lub wczytany profil. Jeśli po takim zastosowaniu komputer się zawiesi, opcja wyłączy się sama przy następnym starcie.", "Applies the last saved or loaded profile every time the program starts. If the computer freezes after such an apply, the option turns itself off at the next start."),
                            )
                            .changed()
                        {
                            self.set_auto_apply(auto);
                        }
                        ui.separator();
                    }
                    if self.dirty() {
                        ui.label(RichText::new(crate::i18n::tr("Niezastosowane zmiany.", "Unapplied changes.")).color(theme::warn()));
                    }
                    ui.weak(&self.status);
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| match self.tab {
                Tab::Info => {
                    egui::ScrollArea::vertical().show(ui, |ui| self.tab_info(ui, snap));
                }
                Tab::Clocks => {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        if testing {
                            ui.disable();
                        }
                        self.tab_clocks(ui)
                    });
                }
                Tab::Curve => {
                    if testing {
                        ui.disable();
                    }
                    self.tab_curve(ui)
                }
                Tab::Memory => {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.tab_memory(ui));
                }
            });
    }
}

#[cfg(test)]
mod monitor_timing {
    /// Koszt pełnego odczytu karty i samej temperatury:
    /// `cargo test gpu_monitor_timing --release -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn gpu_monitor_timing() {
        fn cpu() -> f64 {
            use windows::Win32::Foundation::FILETIME;
            use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
            let (mut a, mut b, mut k, mut u) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            unsafe {
                let _ = GetThreadTimes(GetCurrentThread(), &mut a, &mut b, &mut k, &mut u);
            }
            let t = |f: FILETIME| {
                ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e4
            };
            t(k) + t(u)
        }
        let mut b = super::load_drivers().expect("sterownik");
        let _ = b.monitor(0);
        for name in ["monitor", "temperature", "fan"] {
            let (t0, c0) = (std::time::Instant::now(), cpu());
            for _ in 0..10 {
                match name {
                    "monitor" => drop(b.monitor(0)),
                    "temperature" => drop(b.temperature(0)),
                    _ => drop(b.fan(0)),
                }
            }
            println!(
                "{name:<12} {:7.2} ms ściana  {:7.2} ms CPU (na wywołanie)",
                t0.elapsed().as_secs_f64() * 100.0,
                (cpu() - c0) / 10.0
            );
        }
    }
}

/// Diagnostyka zgodności: wczytanie bibliotek NVIDIA i AMD (tylko odczyt).
pub fn driver_diagnostics() -> Vec<(bool, String)> {
    let mut out = Vec::new();
    match nvapi::NvApi::load() {
        Ok(mut api) => {
            out.push((true, "NVAPI loaded".to_owned()));
            // Pierwszy odczyt ustala wersję struktur i maskę czujników.
            if !api.gpus().is_empty() {
                let _ = api.monitor(0);
                let _ = api.offsets(0);
            }
            out.extend(api.diagnostics().into_iter().map(|l| (true, l)));
        }
        Err(e) => out.push((false, format!("NVAPI: {e}"))),
    }
    match amd::Amd::load() {
        Ok(_) => out.push((true, "ADLX (AMD) loaded".to_owned())),
        Err(e) => out.push((false, format!("ADLX: {e}"))),
    }
    out
}

#[cfg(test)]
mod wipe_tests {
    use super::*;

    fn profile(core: i32, mem: i32, curve: &[(usize, i32)]) -> Profile {
        Profile { vendor: "nvidia".into(), core_offset_mhz: core, mem_offset_mhz: mem, curve: curve.to_vec(), ..Default::default() }
    }

    #[test]
    fn locked_memory_offset_survives_stock() {
        let mut g = super::GpuTab::new(true);
        for (lock, kept) in [(true, 1500), (false, 0)] {
            g.settings.mem_lock = lock;
            g.core_new_mhz = 100;
            g.mem_new_mhz = 1500;
            g.curve.set_delta_by_index(40, 30_000);
            assert!(g.apply());
            // Niezastosowana zmiana suwaka nie jest offsetem do zachowania.
            g.mem_new_mhz = 1800;
            g.reset_defaults();
            let now = g.backend.offsets(0).unwrap();
            assert_eq!(now.mem.unwrap().value_khz, kept * 1000, "blokada {lock}");
            assert_eq!(now.core.unwrap().value_khz, 0);
            assert!(g.curve.deltas().iter().all(|(_, d)| *d == 0) && !g.dirty());
        }
    }

    #[test]
    fn detects_settings_cleared_by_the_driver() {
        let uv = profile(0, 2800, &[(59, 1215), (60, 900)]);
        // Krzywa i pamięć wróciły do fabrycznych.
        assert!(settings_wiped(&uv, true, 0, 0));
        // Krzywa nadal jest - nic się nie stało.
        assert!(!settings_wiped(&uv, false, 0, 2800));
        // Zmieniona tylko pamięć (np. ktoś przestawił offset) - to nie reset.
        assert!(!settings_wiped(&uv, false, 0, 0));
        // Profil z samym offsetem rdzenia.
        assert!(settings_wiped(&profile(150, 0, &[]), true, 0, 0));
        assert!(!settings_wiped(&profile(150, 0, &[]), true, 150, 0));
        // Profil fabryczny nie ma czego stracić.
        assert!(!settings_wiped(&profile(0, 0, &[(1, 0)]), true, 0, 0));
    }
}
