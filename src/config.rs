//! Ustawienia: profile z konfiguracją każdego wentylatora, zapis do pliku JSON.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Dolna granica wysterowania w trybie ręcznym i na krzywej.
/// Chroni przed przypadkowym zatrzymaniem wentylatora CPU.
pub const MIN_PCT: f32 = 20.0;
pub const DEFAULT_PROFILE: &str = "Domyślny";

const FILE: &str = "tunecenter-config.json";
/// Nazwy pliku ustawień z czasów, gdy program nazywał się PCTune i FanCtl.
const OLD_FILES: &[&str] = &["pctune-config.json", "fanctl-config.json"];

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Auto,
    Manual,
    Curve,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FanConfig {
    pub mode: Mode,
    pub manual: f32,
    /// Identyfikator czujnika temperatury dla trybu krzywej.
    pub source: Option<String>,
    /// Punkty krzywej: [temperatura °C, procent].
    pub points: Vec<[f32; 2]>,
}

impl Default for FanConfig {
    fn default() -> Self {
        Self {
            mode: Mode::Auto,
            manual: 50.0,
            source: None,
            points: vec![[30.0, 25.0], [50.0, 40.0], [70.0, 70.0], [85.0, 100.0]],
        }
    }
}

pub type Fans = HashMap<String, FanConfig>;

/// Profil wentylatorów przypisany grze.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GameProfile {
    /// Folder gry (z launchera) albo plik .exe (gra dodana ręcznie).
    pub path: String,
    pub name: String,
    pub profile: String,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Profile {
    #[serde(default)]
    pub fans: Fans,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Config {
    /// Jasny motyw (białe tło, czarny tekst).
    #[serde(default)]
    pub light_theme: bool,
    /// Motyw wyglądu (Tune, Neon Green, Neon City, Crimson).
    #[serde(default)]
    pub theme_style: crate::theme::Style,
    /// Język interfejsu: "pl" albo "en". `None`: użytkownik jeszcze nie
    /// wybierał - obowiązuje język wybrany w instalatorze, a bez niego polski.
    #[serde(default)]
    pub language: Option<String>,
    /// Minimalizowanie do zasobnika systemowego zamiast do paska zadań.
    #[serde(default = "yes")]
    pub tray: bool,
    /// Fast Load: gry (identyfikatory sklepu) wczytywane do pamięci RAM po
    /// starcie programu.
    #[serde(default)]
    pub fast_load_auto: Vec<String>,
    /// Fast Load: po wczytaniu trzymać dane gry w pamięci programu.
    #[serde(default)]
    pub fast_load_pin: bool,
    /// Plan zasilania dla gier: włączone, plan na czas gry i plan po grze
    /// (GUID planu tekstem).
    #[serde(default)]
    pub power_plan_enabled: bool,
    #[serde(default)]
    pub power_plan_game: String,
    #[serde(default)]
    pub power_plan_idle: String,
    /// Plan karty graficznej dla gier: włączone, plan na czas gry, plan po grze
    /// (`None` - domyślny) i czy wracać na niego po zamknięciu gry.
    #[serde(default)]
    pub gpu_plan_enabled: bool,
    #[serde(default)]
    pub gpu_plan_game: Option<u32>,
    #[serde(default)]
    pub gpu_plan_idle: Option<u32>,
    #[serde(default = "yes")]
    pub gpu_plan_restore: bool,
    /// W trakcie gry nie pozwalać zasnąć rdzeniowi obsługującemu kartę graficzną.
    #[serde(default)]
    pub gpu_core_awake: bool,
    /// W trakcie gry przypisywać ją do rdzeni P (procesory hybrydowe).
    #[serde(default)]
    pub game_p_cores: bool,
    /// W trakcie gry zdejmować z niej tryb wydajności Windows (EcoQoS).
    #[serde(default = "yes")]
    pub game_no_eco: bool,
    /// W trakcie gry wyłączać prefetchery L2 rdzeni E (Intel, MSR 0x1A4).
    #[serde(default)]
    pub game_e_prefetch: bool,
    /// W trakcie gry najniższy priorytet karty dla programów w tle.
    #[serde(default)]
    pub game_gpu_bg_idle: bool,
    /// W trakcie gry niski priorytet dysku i pamięci dla programów w tle.
    #[serde(default)]
    pub game_bg_io: bool,
    /// W trakcie gry Wi-Fi nie szuka innych sieci.
    #[serde(default)]
    pub game_wifi_quiet: bool,
    /// Wygląd bez efektów graficznych (lżejsze rysowanie okna).
    #[serde(default)]
    pub plain_look: bool,
    /// Animacja wirników na zakładce wentylatorów.
    #[serde(default = "yes")]
    pub fan_animation: bool,
    /// W trakcie gry czujniki są odczytywane co 3 s zamiast co sekundę.
    #[serde(default = "yes")]
    pub sensors_slow_in_game: bool,
    /// OSD: nakładka w grze i skróty klawiszowe.
    #[serde(default)]
    pub osd: crate::osd::Settings,
    /// Drugi ekran: odczyty dla tabletu lub telefonu (USB / przeglądarka).
    #[serde(default)]
    pub companion: crate::companion::Settings,
    /// Panel na biurku: ekran ESP32 z dotykiem (USB).
    #[serde(default)]
    pub panel: crate::panel::Settings,
    /// Pip-Boy 3000 Mk V jako ekran z odczytami (USB).
    #[serde(default)]
    pub pipboy: crate::pipboy::Settings,
    /// Kopie przypisań przerwań sprzed przeniesienia dźwięku na inny rdzeń.
    #[serde(default)]
    pub irq_backup: Vec<crate::irq::Backup>,
    /// Sprawdzanie przy starcie, czy jest nowsza wersja programu.
    #[serde(default = "yes")]
    pub check_updates: bool,
    /// Sprawdzanie nowego sterownika NVIDIA (przy starcie i co 6 h).
    #[serde(default = "yes")]
    pub nv_driver_check: bool,
    /// Oświetlenie RGB (zakładka RGB).
    #[serde(default)]
    pub rgb: crate::rgb::Config,
    // Do 0.27: podświetlenie w OPTIONS - tylko odczyt, przenoszone do `rgb`.
    /// Wyłączone podświetlenie LED (pamięć RAM).
    #[serde(default, skip_serializing)]
    pub leds_off: bool,
    /// Tryby LED sprzed wyłączenia: (adres SMBus, tryb bezpośredni, tryb).
    #[serde(default, skip_serializing)]
    pub leds_saved: Vec<(u8, u8, u8)>,
    /// Taśma LED Skydimo (USB): sterowanie włączone, kolor i jasność (0-100 %).
    #[serde(default, skip_serializing)]
    pub skydimo_on: bool,
    #[serde(default = "white", skip_serializing)]
    pub skydimo_color: [u8; 3],
    #[serde(default = "full", skip_serializing)]
    pub skydimo_brightness: u8,
    /// Historia wyników zakładki BENCH (najnowszy pierwszy).
    #[serde(default)]
    pub bench_history: Vec<crate::bench::Record>,
    /// Historia testów karty graficznej Tune Mark (BENCH). Wyniki dawnego
    /// testu (`gpu_bench_history`) mają inną skalę i nie są wczytywane.
    #[serde(default)]
    pub tunemark_history: Vec<crate::tunemark::Record>,
    /// Zmiany zastosowane przez Auto Tune (do cofania i porównania pomiarów).
    #[serde(default)]
    pub auto_tune: crate::auto_tune::Saved,
    /// Cena energii za kWh do kosztu sesji w zakładce POWER (0 = nie pokazuj).
    #[serde(default = "default_price")]
    pub energy_price: f32,
    /// Kod waluty ceny energii (np. "PLN"; starsze wersje: "zł").
    #[serde(default = "default_currency")]
    pub energy_currency: String,
    /// Trwały licznik energii (dziś, tydzień, łącznie) w zakładce POWER.
    #[serde(default = "default_true")]
    pub energy_counter: bool,
    /// Kafelki podsumowania (dziś, tydzień, łącznie) w zakładce POWER.
    #[serde(default = "default_true")]
    pub energy_summary: bool,
    /// Kafelki podsumowania liczą zużycie z licznika gniazdka Tuya (całe stanowisko).
    #[serde(default = "default_true")]
    pub tuya_kwh: bool,
    #[serde(default)]
    pub active: String,
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
    /// Profil wentylatorów poza grami (wraca po zamknięciu gry).
    #[serde(default)]
    pub global_profile: String,
    /// Profile przypisane grom (folder gry albo plik .exe).
    #[serde(default)]
    pub game_profiles: Vec<GameProfile>,
}

fn white() -> [u8; 3] {
    [255, 255, 255]
}

fn full() -> u8 {
    100
}

fn default_price() -> f32 {
    0.90
}

fn default_currency() -> String {
    "PLN".to_owned()
}

fn yes() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        let mut cfg = Self {
            light_theme: false,
            theme_style: crate::theme::Style::Tune,
            language: None,
            tray: true,
            fast_load_auto: Vec::new(),
            fast_load_pin: false,
            power_plan_enabled: false,
            power_plan_game: String::new(),
            power_plan_idle: String::new(),
            gpu_plan_enabled: false,
            gpu_plan_game: None,
            gpu_plan_idle: None,
            gpu_plan_restore: true,
            gpu_core_awake: false,
            game_p_cores: false,
            game_no_eco: true,
            game_e_prefetch: false,
            game_gpu_bg_idle: false,
            game_bg_io: false,
            game_wifi_quiet: false,
            plain_look: false,
            fan_animation: true,
            sensors_slow_in_game: true,
            osd: Default::default(),
            companion: Default::default(),
            panel: Default::default(),
            pipboy: Default::default(),
            irq_backup: Vec::new(),
            check_updates: true,
            nv_driver_check: true,
            rgb: crate::rgb::Config::default(),
            leds_off: false,
            leds_saved: Vec::new(),
            skydimo_on: false,
            skydimo_color: white(),
            skydimo_brightness: full(),
            bench_history: Vec::new(),
            tunemark_history: Vec::new(),
            auto_tune: Default::default(),
            energy_price: default_price(),
            energy_currency: default_currency(),
            energy_counter: true,
            energy_summary: true,
            tuya_kwh: true,
            active: String::new(),
            profiles: BTreeMap::new(),
            global_profile: String::new(),
            game_profiles: Vec::new(),
        };
        cfg.repair();
        cfg.migrate_rgb();
        cfg
    }
}

impl Config {
    fn dir() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        Some(exe.parent()?.to_path_buf())
    }

    fn path() -> Option<PathBuf> {
        Some(Self::dir()?.join(FILE))
    }

    /// Plik ustawień; gdy go nie ma, sięga po plik z wcześniejszej nazwy programu.
    fn existing_path() -> Option<PathBuf> {
        let dir = Self::dir()?;
        std::iter::once(FILE)
            .chain(OLD_FILES.iter().copied())
            .map(|name| dir.join(name))
            .find(|p| p.exists())
    }

    pub fn load() -> Self {
        let mut cfg: Config = Self::existing_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| {
                // Pierwsze uruchomienie: domyślny profil powstaje dopiero w
                // `repair` niżej, gdy język jest już znany (inaczej zawsze
                // dostawał polską nazwę).
                let mut fresh = Config::default();
                fresh.profiles.clear();
                fresh.active.clear();
                fresh.global_profile.clear();
                fresh
            });

        // Język trzeba ustalić przed naprawą ustawień: nazwa domyślnego
        // profilu zależy od języka.
        let english = match cfg.language.as_deref() {
            Some(code) => code == "en",
            None => Self::installer_language_is_english(),
        };
        crate::i18n::set_english(english);

        cfg.repair();
        // Po starcie obowiązuje profil globalny; profile gier włączy obserwator procesów.
        cfg.active = cfg.global_profile.clone();
        cfg
    }

    /// Ustawienia podświetlenia z OPTIONS (do 0.27) → zakładka RGB.
    fn migrate_rgb(&mut self) {
        if self.rgb.migrated {
            return;
        }
        self.rgb.migrated = true;
        if self.leds_off {
            self.rgb.devices.insert(
                "ram-ene".into(),
                crate::rgb::Setting {
                    mode: crate::rgb::Mode::Off,
                    ..Default::default()
                },
            );
            self.rgb.ram_saved = self.leds_saved.clone();
        }
        if self.skydimo_on {
            self.rgb.devices.insert(
                "skydimo".into(),
                crate::rgb::Setting {
                    mode: crate::rgb::Mode::Color,
                    color: self.skydimo_color,
                    brightness: self.skydimo_brightness,
                    ..Default::default()
                },
            );
        }
    }

    /// Instalator zapisuje wybrany język w pliku `default-language.txt`.
    /// Wersja przenośna (bez instalatora) bierze język Windows.
    fn installer_language_is_english() -> bool {
        match Self::dir().and_then(|dir| std::fs::read_to_string(dir.join("default-language.txt")).ok()) {
            Some(text) => text.trim().eq_ignore_ascii_case("en"),
            None => crate::portable::is_portable() && crate::portable::system_language_is_english(),
        }
    }

    pub fn save(&self) {
        if let (Some(path), Ok(json)) = (Self::path(), serde_json::to_string_pretty(self)) {
            let _ = std::fs::write(path, json);
        }
    }

    /// Gwarantuje, że istnieje co najmniej jeden profil i że aktywny wskazuje na istniejący.
    fn repair(&mut self) {
        if self.profiles.is_empty() {
            let name = crate::i18n::tr(DEFAULT_PROFILE, "Default");
            self.profiles.insert(name.to_owned(), Profile::default());
        }
        if !self.profiles.contains_key(&self.active) {
            self.active = self.profiles.keys().next().cloned().unwrap_or_default();
        }
        // Profil globalny: przy pierwszym uruchomieniu (i po usunięciu profilu) =
        // bieżący; aktywny po starcie to zawsze globalny (gry przełączą go same).
        if !self.profiles.contains_key(&self.global_profile) {
            self.global_profile = self.active.clone();
        }
        // Karty graficzne obsługuje sterownik karty (moduł `gpu_fans`), nie
        // LibreHardwareMonitor: jego identyfikatory kart przechodzą na własne.
        for profile in self.profiles.values_mut() {
            let fans = std::mem::take(&mut profile.fans);
            profile.fans = fans
                .into_iter()
                .map(|(id, mut cfg)| {
                    cfg.source = cfg.source.map(|s| gpu_id_from_lhm(&s).unwrap_or(s));
                    (gpu_id_from_lhm(&id).unwrap_or(id), cfg)
                })
                .collect();
        }
    }

    pub fn fans(&self) -> &Fans {
        &self.profiles[&self.active].fans
    }

    pub fn fans_mut(&mut self) -> &mut Fans {
        &mut self.profiles.entry(self.active.clone()).or_default().fans
    }

    /// Zapisuje bieżące ustawienia jako nowy profil i przełącza na niego.
    pub fn save_as(&mut self, name: &str) {
        let copy = self.profiles[&self.active].clone();
        self.profiles.insert(name.to_owned(), copy);
        self.active = name.to_owned();
    }

    pub fn delete_active(&mut self) {
        if self.profiles.len() > 1 {
            let removed = self.active.clone();
            self.profiles.remove(&removed);
            // Gry z usuniętym profilem wracają do profilu globalnego (gry
            // dodane ręcznie zostają na liście, wykryte - znikają z reguł).
            for g in &mut self.game_profiles {
                if g.profile == removed {
                    g.profile.clear();
                }
            }
            self.game_profiles
                .retain(|g| !g.profile.is_empty() || g.path.to_lowercase().ends_with(".exe"));
            self.repair();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::rgb::Mode;

    /// Podświetlenie z OPTIONS (0.27) przechodzi do zakładki RGB raz.
    #[test]
    fn rgb_migration() {
        let json = r#"{"leds_off": true, "leds_saved": [[119, 0, 5]],
            "skydimo_on": true, "skydimo_color": [1, 2, 3], "skydimo_brightness": 40}"#;
        let mut c: super::Config = serde_json::from_str(json).unwrap();
        c.migrate_rgb();
        assert_eq!(c.rgb.devices["ram-ene"].mode, Mode::Off);
        assert_eq!(c.rgb.ram_saved, vec![(119, 0, 5)]);
        let s = c.rgb.devices["skydimo"];
        assert_eq!(
            (s.mode, s.color, s.brightness),
            (Mode::Color, [1, 2, 3], 40)
        );
        // Zapis bez starych pól; drugi odczyt niczego nie zmienia.
        let saved = serde_json::to_string(&c).unwrap();
        assert!(!saved.contains("skydimo_on"));
        let mut again: super::Config = serde_json::from_str(&saved).unwrap();
        again.rgb.devices.clear();
        again.migrate_rgb();
        assert!(again.rgb.devices.is_empty());
    }
}

/// Identyfikator karty graficznej z LibreHardwareMonitor na własny
/// (`gpu_fans`): `/gpu-nvidia/0/temperature/N` → `driver-gpu-0/temp`,
/// `/gpu-amd/0/control/N` → `driver-gpu-0`. Inne identyfikatory - `None`.
pub fn gpu_id_from_lhm(id: &str) -> Option<String> {
    let rest = ["/gpu-nvidia/", "/gpu-amd/", "/gpu-intel/"].iter().find_map(|p| id.strip_prefix(p))?;
    let mut parts = rest.split('/');
    let index: usize = parts.next()?.parse().ok()?;
    match parts.next()? {
        "temperature" => Some(format!("driver-gpu-{index}/temp")),
        "control" => Some(format!("driver-gpu-{index}")),
        _ => None,
    }
}

#[cfg(test)]
mod gpu_id_tests {
    use super::gpu_id_from_lhm;

    #[test]
    fn maps_lhm_gpu_ids() {
        assert_eq!(gpu_id_from_lhm("/gpu-nvidia/0/temperature/0").as_deref(), Some("driver-gpu-0/temp"));
        assert_eq!(gpu_id_from_lhm("/gpu-amd/1/control/0").as_deref(), Some("driver-gpu-1"));
        assert_eq!(gpu_id_from_lhm("/lpc/nct6796dr/0/temperature/0"), None);
        assert_eq!(gpu_id_from_lhm("driver-gpu-0/temp"), None);
    }
}

fn default_true() -> bool {
    true
}
