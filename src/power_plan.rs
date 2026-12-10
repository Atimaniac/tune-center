//! Plan zasilania dla gier: gdy działa gra, program włącza plan wybrany przez
//! użytkownika (np. Ultimate Performance - rdzenie bez parkowania i pełne
//! taktowanie), a po jej zamknięciu wraca na drugi wybrany plan.
//!
//! Wątek co 2 s sprawdza procesy: gra to proces uruchomiony z folderu gry
//! wykrytej w sklepach (jak w Fast Load i kompilacji shaderów). Plan jest
//! zmieniany tylko przy uruchomieniu i zamknięciu gry - ręczna zmiana planu
//! w Windows między grami nie jest cofana.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use crate::i18n::tr;
use crate::icons::Icon;
use crate::theme;

/// Plan zasilania Windows: identyfikator (GUID tekstem) i nazwa.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub id: String,
    pub name: String,
}

/// Krok przełączania planu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// Włączyć plan gry.
    Game,
    /// Wrócić na plan "po grze".
    Idle,
}

/// Co zrobić w tym obiegu. `switched` - plan gry włączył program; `tried` -
/// w tej sesji gry już próbowano go włączyć (jedna próba na uruchomienie gry,
/// więc ręczna zmiana planu w trakcie gry nie jest cofana).
/// Powrót na plan "po grze" następuje, gdy gra się zamknie albo funkcja
/// zostanie wyłączona w trakcie gry.
pub fn decide(enabled: bool, running: bool, switched: bool, tried: bool, has_game_plan: bool) -> Step {
    if switched && (!running || !enabled) {
        Step::Idle
    } else if enabled && running && !switched && !tried && has_game_plan {
        Step::Game
    } else {
        Step::Nothing
    }
}

#[cfg(windows)]
mod sys {
    use super::Plan;
    use crate::tune::power::{self, Guid};

    #[link(name = "powrprof")]
    extern "system" {
        fn PowerEnumerate(
            root: isize,
            scheme: *const Guid,
            sub: *const Guid,
            access: u32,
            index: u32,
            buffer: *mut u8,
            size: *mut u32,
        ) -> u32;
    }
    /// Wyliczanie planów (a nie ustawień w planie).
    const ACCESS_SCHEME: u32 = 16;

    pub fn plans() -> Vec<Plan> {
        let mut out = Vec::new();
        for index in 0..64 {
            let mut guid = Guid::default();
            let mut size = size_of::<Guid>() as u32;
            let code = unsafe {
                PowerEnumerate(0, std::ptr::null(), std::ptr::null(), ACCESS_SCHEME, index, &mut guid as *mut Guid as *mut u8, &mut size)
            };
            if code != 0 {
                break;
            }
            let name = power::name(&guid);
            out.push(Plan { id: guid.text(), name: if name.is_empty() { guid.text() } else { name } });
        }
        out
    }

    pub fn active() -> Option<String> {
        power::active().map(|g| g.text())
    }

    pub fn set_active(id: &str) -> Result<(), String> {
        power::set_active(&Guid::parse(id))
    }
}

#[cfg(not(windows))]
mod sys {
    use super::Plan;
    pub fn plans() -> Vec<Plan> {
        Vec::new()
    }
    pub fn active() -> Option<String> {
        None
    }
    pub fn set_active(_: &str) -> Result<(), String> {
        Err("Windows".into())
    }
}

pub use sys::{active, plans};

/// Ustawienia funkcji (z pliku ustawień programu).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    /// Plan na czas gry i plan po jej zamknięciu (GUID tekstem; "" - brak).
    pub game: String,
    pub idle: String,
    /// W trakcie gry nie pozwalać zasnąć rdzeniowi obsługującemu kartę graficzną.
    pub keep_awake: bool,
    /// W trakcie gry przypisywać jej procesy do rdzeni P.
    pub p_cores: bool,
    /// W trakcie gry czujniki są odczytywane rzadziej.
    pub slow_sensors: bool,
    /// W trakcie gry zdejmować z niej tryb wydajności Windows (EcoQoS).
    pub no_eco: bool,
    /// W trakcie gry wyłączać prefetchery L2 rdzeni E (Intel, MSR 0x1A4).
    pub e_prefetch: bool,
    /// W trakcie gry najniższy priorytet karty dla programów w tle.
    pub gpu_bg_idle: bool,
}

#[derive(Default)]
struct Shared {
    settings: Settings,
    /// Nazwa działającej gry.
    running: Option<String>,
    /// Czy to program włączył plan gry (do przywrócenia przy zamknięciu).
    switched: bool,
    error: Option<String>,
    /// Rdzeń podtrzymywany w trakcie gry i błąd jego wykrycia.
    awake_cpu: Option<u16>,
    awake_error: Option<String>,
    /// Procesy gry przypisane do rdzeni P: (udane, odrzucone).
    p_cores: Option<(usize, usize)>,
    /// Ile razy w tej grze zdjęto z jej procesu tryb wydajności.
    eco_cleared: u32,
    /// Prefetchery rdzeni E wyłączone przez program (Drop przywraca) i błąd.
    prefetch: Option<crate::cpu::eprefetch::Applied>,
    prefetch_error: Option<String>,
    /// Programy w tle z obniżonym priorytetem karty (Drop przywraca).
    #[cfg(windows)]
    gpu_bg: Option<gpu_bg::Demoted>,
    quit: bool,
}

pub struct PowerPlan {
    shared: Arc<Mutex<Shared>>,
    /// Lista planów do interfejsu, odświeżana co kilka sekund.
    plans: Vec<Plan>,
    active: Option<String>,
    read: Option<Instant>,
    dry: bool,
    /// Procesor z rdzeniami E Gracemont (odczyt raz).
    gracemont: Option<bool>,
    /// Wynik przycisku "Utwórz plan".
    install_message: Option<String>,
}

/// Nazwa gry, której proces działa: foldery gier (małymi literami) i nazwy.
fn running_game(games: &[(String, String)]) -> Option<(String, Vec<u32>)> {
    let procs = crate::game_watch::process_list();
    let (dir, name) = games.iter().find(|(dir, _)| procs.iter().any(|(_, p)| crate::game_watch::matches(dir, p)))?;
    // Wszystkie procesy z folderu tej gry (launcher, właściwa gra).
    let pids = procs.iter().filter(|(_, p)| crate::game_watch::matches(dir, p)).map(|(pid, _)| *pid).collect();
    Some((name.clone(), pids))
}

/// Przypisanie procesów gry do rdzeni P (zestawy procesorów Windows).
/// Tryb wydajności Windows 11 (Efficiency Mode, EcoQoS) na procesie: system
/// obniża mu priorytet i taktowanie. Gra nie powinna go mieć.
#[cfg(windows)]
pub mod eco {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Default)]
    struct Throttling {
        version: u32,
        control: u32,
        state: u32,
    }

    const PROCESS_SET_INFORMATION: u32 = 0x0200;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    /// Klasa informacji ProcessPowerThrottling.
    const POWER_THROTTLING: i32 = 4;
    const EXECUTION_SPEED: u32 = 1;
    const IDLE_PRIORITY: u32 = 0x40;
    const NORMAL_PRIORITY: u32 = 0x20;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn CloseHandle(handle: isize) -> i32;
        fn GetProcessInformation(process: isize, class: i32, info: *mut c_void, size: u32) -> i32;
        fn SetProcessInformation(process: isize, class: i32, info: *const c_void, size: u32) -> i32;
        fn GetPriorityClass(process: isize) -> u32;
        fn SetPriorityClass(process: isize, class: u32) -> i32;
    }

    fn open(pid: u32, write: bool) -> Option<isize> {
        let access = PROCESS_QUERY_LIMITED_INFORMATION | if write { PROCESS_SET_INFORMATION } else { 0 };
        // SAFETY: zwykłe otwarcie procesu; uchwyt zamyka wywołujący.
        let h = unsafe { OpenProcess(access, 0, pid) };
        (h != 0).then_some(h)
    }

    fn write(h: isize, on: bool) -> bool {
        let t = Throttling { version: 1, control: EXECUTION_SPEED, state: if on { EXECUTION_SPEED } else { 0 } };
        // SAFETY: struktura o podanym rozmiarze żyje przez całe wywołanie.
        unsafe { SetProcessInformation(h, POWER_THROTTLING, (&t as *const Throttling).cast(), size_of::<Throttling>() as u32) != 0 }
    }

    /// Czy proces ma włączony tryb wydajności; `None` - nie da się odczytać
    /// (proces chroniony albo starszy Windows).
    pub fn throttled(pid: u32) -> Option<bool> {
        let h = open(pid, false)?;
        let mut t = Throttling { version: 1, ..Default::default() };
        // SAFETY: jak wyżej.
        let ok = unsafe { GetProcessInformation(h, POWER_THROTTLING, (&mut t as *mut Throttling).cast(), size_of::<Throttling>() as u32) != 0 };
        unsafe { CloseHandle(h) };
        ok.then_some(t.control & EXECUTION_SPEED != 0 && t.state & EXECUTION_SPEED != 0)
    }

    /// Zdejmuje tryb wydajności z procesu i przywraca zwykły priorytet, gdy
    /// tryb obniżył go do najniższego. `true` - zdjęty.
    pub fn clear(pid: u32) -> bool {
        let Some(h) = open(pid, true) else { return false };
        let ok = write(h, false);
        // SAFETY: uchwyt jest ważny do CloseHandle.
        unsafe {
            if ok && GetPriorityClass(h) == IDLE_PRIORITY {
                SetPriorityClass(h, NORMAL_PRIORITY);
            }
            CloseHandle(h);
        }
        ok
    }

    /// Włącza tryb wydajności tak jak Menedżer zadań (do testu).
    #[cfg(test)]
    pub fn apply(pid: u32) -> bool {
        let Some(h) = open(pid, true) else { return false };
        let ok = write(h, true);
        // SAFETY: jak wyżej.
        unsafe {
            SetPriorityClass(h, IDLE_PRIORITY);
            CloseHandle(h);
        }
        ok
    }

    /// Klasa priorytetu procesu (do testu).
    #[cfg(test)]
    pub fn priority(pid: u32) -> u32 {
        let Some(h) = open(pid, false) else { return 0 };
        // SAFETY: jak wyżej.
        unsafe {
            let p = GetPriorityClass(h);
            CloseHandle(h);
            p
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Tryb wydajności na własnym procesie pomocniczym: włączony jak z
        /// Menedżera zadań, wykryty i zdjęty.
        /// `cargo test eco_live -- --ignored --nocapture`.
        #[test]
        #[ignore]
        fn eco_live() {
            let mut child = std::process::Command::new("ping").args(["-n", "20", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
            let pid = child.id();
            assert_eq!(throttled(pid), Some(false));
            assert!(apply(pid));
            assert_eq!(throttled(pid), Some(true));
            assert_eq!(priority(pid), IDLE_PRIORITY);
            assert!(clear(pid));
            assert_eq!(throttled(pid), Some(false));
            assert_eq!(priority(pid), NORMAL_PRIORITY);
            let _ = child.kill();
            // Proces, którego nie ma.
            assert_eq!(throttled(0xFFFF_FFF0), None);
            assert!(!clear(0xFFFF_FFF0));
        }
    }
}

/// Najniższy priorytet karty graficznej dla programów w tle na czas gry
/// (harmonogram karty Windows, D3DKMTSetProcessSchedulingPriorityClass).
/// Gra dostaje kartę przed nimi, gdy coś w tle mocno ją obciąża (wideo,
/// animowana tapeta, przeglądarka). Działa przy włączonym sprzętowym
/// planowaniu karty (HAGS). Priorytety wracają po zamknięciu gry (Drop).
#[cfg(windows)]
pub mod gpu_bg {
    use std::collections::HashMap;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn CloseHandle(handle: isize) -> i32;
        fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
        fn GetCurrentProcessId() -> u32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn D3DKMTSetProcessSchedulingPriorityClass(process: isize, class: i32) -> i32;
        fn D3DKMTGetProcessSchedulingPriorityClass(process: isize, class: *mut i32) -> i32;
    }

    const ACCESS: u32 = 0x0200 | 0x0400 | 0x1000;
    /// D3DKMT_SCHEDULINGPRIORITYCLASS: 0 = IDLE, 2 = NORMAL.
    const IDLE: i32 = 0;
    const NORMAL: i32 = 2;

    /// Procesy, których nie ruszamy: system, powłoka, nagrywanie i nakładki
    /// (z niższym priorytetem gubiłyby klatki nagrania).
    const KEEP: &[&str] = &[
        "csrss.exe", "dwm.exe", "winlogon.exe", "fontdrvhost.exe", "audiodg.exe", "ctfmon.exe", "sihost.exe", "explorer.exe",
        "svchost.exe", "smss.exe", "lsass.exe", "services.exe", "wininit.exe", "conhost.exe", "textinputhost.exe",
        "startmenuexperiencehost.exe", "shellexperiencehost.exe", "searchhost.exe", "taskmgr.exe", "applicationframehost.exe",
        "obs64.exe", "obs32.exe", "streamlabs obs.exe", "nvidia overlay.exe", "nvcontainer.exe", "nvidia app.exe",
        "nvsphelper64.exe", "gamebar.exe", "gamebarftserver.exe", "xboxgamebarwidgets.exe", "broadcastdvrserver.exe",
        "medal.exe", "rtss.exe", "msiafterburner.exe", "amdrsserv.exe", "radeonsoftware.exe", "steam.exe", "steamwebhelper.exe",
    ];

    fn session(pid: u32) -> Option<u32> {
        let mut s = 0;
        // SAFETY: wskaźnik na zmienną lokalną.
        (unsafe { ProcessIdToSessionId(pid, &mut s) } != 0).then_some(s)
    }

    fn open(pid: u32) -> Option<isize> {
        // SAFETY: zwykłe otwarcie; zamyka wywołujący.
        let h = unsafe { OpenProcess(ACCESS, 0, pid) };
        (h != 0).then_some(h)
    }

    /// Czy proces z tej ścieżki to program w tle do obniżenia.
    pub fn eligible(path: &str) -> bool {
        let name = path.rsplit(['\\', '/']).next().unwrap_or(path).to_ascii_lowercase();
        !name.is_empty() && !KEEP.contains(&name.as_str()) && !path.to_ascii_lowercase().contains(r"\windows\system32\")
    }

    /// Procesy z obniżonym priorytetem karty i ich poprzednia klasa.
    #[derive(Default)]
    pub struct Demoted {
        saved: HashMap<u32, i32>,
    }

    impl Demoted {
        /// Obniża priorytet nowym programom w tle (ta sama sesja, poza grą
        /// i Tune Center); już obniżone pomija. Zwraca liczbę obniżonych.
        pub fn update(&mut self, game: &[u32]) -> usize {
            // SAFETY: bez argumentów.
            let me = unsafe { GetCurrentProcessId() };
            let mine = session(me);
            let procs = crate::game_watch::process_list();
            let alive: std::collections::HashSet<u32> = procs.iter().map(|p| p.0).collect();
            self.saved.retain(|pid, _| alive.contains(pid));
            for (pid, path) in procs {
                if pid <= 4 || pid == me || game.contains(&pid) || self.saved.contains_key(&pid) || !eligible(&path) || session(pid) != mine {
                    continue;
                }
                let Some(h) = open(pid) else { continue };
                let mut class = NORMAL;
                // SAFETY: uchwyt ważny do CloseHandle.
                unsafe {
                    if D3DKMTGetProcessSchedulingPriorityClass(h, &mut class) >= 0 && class > IDLE && D3DKMTSetProcessSchedulingPriorityClass(h, IDLE) >= 0 {
                        self.saved.insert(pid, class);
                    }
                    CloseHandle(h);
                }
            }
            self.saved.len()
        }

        pub fn count(&self) -> usize {
            self.saved.len()
        }
    }

    impl Drop for Demoted {
        fn drop(&mut self) {
            for (pid, class) in self.saved.drain() {
                if let Some(h) = open(pid) {
                    // SAFETY: jak wyżej.
                    unsafe {
                        D3DKMTSetProcessSchedulingPriorityClass(h, class);
                        CloseHandle(h);
                    }
                }
            }
        }
    }

    /// Sprzętowe planowanie karty (HAGS) włączone; `None` - brak odczytu.
    pub fn hags() -> Option<bool> {
        use windows::core::w;
        use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
        let mut v = 0u32;
        let mut size = 4u32;
        // SAFETY: bufor na DWORD z podanym rozmiarem.
        let r = unsafe {
            RegGetValueW(HKEY_LOCAL_MACHINE, w!(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers"), w!("HwSchMode"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut size))
        };
        r.is_ok().then_some(v == 2)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn eligible_names() {
            assert!(eligible(r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe"));
            assert!(!eligible(r"C:\Program Files\obs-studio\bin\64bit\obs64.exe"));
            assert!(!eligible(r"C:\Windows\System32\RuntimeBroker.exe"));
            assert!(!eligible(r"C:\Windows\explorer.exe"));
        }

        /// Proces pomocniczy dla `gpu_bg_live`.
        #[test]
        #[ignore]
        fn sleeper() {
            if std::env::var("TC_SLEEPER").is_ok() {
                std::thread::sleep(std::time::Duration::from_secs(20));
            }
        }

        /// Obniżenie i powrót na procesie pomocniczym:
        /// `cargo test gpu_bg_live -- --ignored --nocapture`.
        #[test]
        #[ignore]
        fn gpu_bg_live() {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["power_plan::gpu_bg::tests::sleeper", "--exact", "--ignored"])
                .env("TC_SLEEPER", "1")
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            std::thread::sleep(std::time::Duration::from_secs(1));
            let pid = child.id();
            let class = |pid| {
                let h = open(pid).unwrap();
                let mut c = -1;
                unsafe {
                    D3DKMTGetProcessSchedulingPriorityClass(h, &mut c);
                    CloseHandle(h);
                }
                c
            };
            assert_eq!(class(pid), NORMAL);
            let mut d = Demoted::default();
            let n = d.update(&[]);
            eprintln!("obniżone: {n}, hags {:?}", hags());
            assert_eq!(class(pid), IDLE);
            drop(d);
            assert_eq!(class(pid), NORMAL);
            let _ = child.kill();
        }
    }
}

#[cfg(windows)]
mod cores {
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn SetProcessDefaultCpuSets(process: isize, ids: *const u32, count: u32) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }
    const PROCESS_SET_LIMITED_INFORMATION: u32 = 0x2000;

    /// Ustawia domyślne zestawy procesorów procesu; pusta lista zdejmuje
    /// ograniczenie. `false`, gdy system odmówił dostępu do procesu (np. gra
    /// chroniona przez anticheat).
    pub fn set(pid: u32, ids: &[u32]) -> bool {
        unsafe {
            let h = OpenProcess(PROCESS_SET_LIMITED_INFORMATION, 0, pid);
            if h == 0 {
                return false;
            }
            let ptr = if ids.is_empty() { std::ptr::null() } else { ids.as_ptr() };
            let ok = SetProcessDefaultCpuSets(h, ptr, ids.len() as u32) != 0;
            CloseHandle(h);
            ok
        }
    }
}

impl PowerPlan {
    /// `dry` - tryb demonstracyjny: plan i rdzeń nie są ruszane także po zmianie ustawień.
    pub fn start(settings: Settings, dry: bool, repaint: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new(Mutex::new(Shared { settings, ..Default::default() }));
        let s = shared.clone();
        crate::spawn("power-plan", move || {
            let mut games: Vec<(String, String)> = Vec::new();
            let mut listed: Option<Instant> = None;
            // Podtrzymywanie rdzenia karty: działający wątek i czy w tej sesji
            // gry już szukano rdzenia (jedna próba na uruchomienie gry).
            #[cfg(windows)]
            let mut awake: Option<crate::dpc::KeepAwake> = None;
            let mut tried = false;
            // W tej sesji gry już próbowano włączyć plan gry.
            let mut plan_tried = false;
            // Procesy gry przypisane do rdzeni P i czy się to udało.
            #[cfg(windows)]
            let mut pinned: std::collections::HashMap<u32, bool> = std::collections::HashMap::new();
            // Ile razy w bieżącej grze zdjęto tryb wydajności.
            let mut eco_cleared = 0u32;
            // Prefetchery rdzeni E: w tej sesji gry już próbowano; licznik obiegów.
            let mut prefetch_tried = false;
            let mut tick = 0u32;
            loop {
                let (settings, quit) = match s.lock() {
                    Ok(g) => (g.settings.clone(), g.quit),
                    Err(_) => break,
                };
                if quit {
                    crate::bridge::SLOW.store(false, std::sync::atomic::Ordering::Relaxed);
                    break;
                }
                let found = if settings.enabled || settings.keep_awake || settings.p_cores || settings.slow_sensors || settings.no_eco || settings.e_prefetch || settings.gpu_bg_idle {
                    // Lista gier odświeżana co 5 minut (nowo zainstalowane gry).
                    if listed.is_none_or(|t| t.elapsed() >= Duration::from_secs(300)) {
                        listed = Some(Instant::now());
                        games = crate::shaders::games::find_all()
                            .into_iter()
                            .map(|g| (g.dir.to_string_lossy().to_lowercase(), g.name))
                            .collect();
                    }
                    running_game(&games)
                } else {
                    None
                };
                let game_pids: Vec<u32> = found.as_ref().map(|f| f.1.clone()).unwrap_or_default();
                let now = found.map(|f| f.0);
                // Czujniki: rzadsze odczyty, dopóki działa gra.
                crate::bridge::SLOW.store(settings.slow_sensors && now.is_some(), std::sync::atomic::Ordering::Relaxed);
                crate::bridge::GAME.store(now.is_some(), std::sync::atomic::Ordering::Relaxed);
                // Tryb wydajności: Windows 11 potrafi nałożyć go na proces gry
                // (albo zrobi to użytkownik w Menedżerze zadań) - zdejmujemy.
                #[cfg(windows)]
                if settings.no_eco {
                    for pid in &game_pids {
                        if eco::throttled(*pid) == Some(true) && eco::clear(*pid) {
                            eco_cleared += 1;
                        }
                    }
                }
                if now.is_none() {
                    eco_cleared = 0;
                }
                // Rdzenie P: każdy nowy proces gry dostaje zestawy procesorów
                // rdzeni P; po wyłączeniu opcji ograniczenie jest zdejmowane.
                #[cfg(windows)]
                let p_cores_state = {
                    let ids: &[u32] = crate::irq::game_cores().map(|g| g.0).unwrap_or(&[]);
                    if settings.p_cores && !ids.is_empty() {
                        for pid in &game_pids {
                            if !pinned.contains_key(pid) {
                                pinned.insert(*pid, cores::set(*pid, ids));
                            }
                        }
                    } else {
                        for (pid, ok) in pinned.drain() {
                            if ok {
                                cores::set(pid, &[]);
                            }
                        }
                    }
                    pinned.retain(|pid, _| game_pids.contains(pid));
                    let ok = pinned.values().filter(|v| **v).count();
                    (!pinned.is_empty()).then_some((ok, pinned.len() - ok))
                };
                #[cfg(not(windows))]
                let p_cores_state: Option<(usize, usize)> = {
                    let _ = &game_pids;
                    None
                };
                // Prefetchery rdzeni E: wyłączone, dopóki działa gra; co ok. 10 s
                // sprawdzane, bo uśpienie systemu przywraca wartości fabryczne.
                tick = tick.wrapping_add(1);
                let prefetch_changed = match s.lock() {
                    Ok(mut g) => {
                        let before = (g.prefetch.as_ref().map(|a| a.cores()), g.prefetch_error.clone());
                        if settings.e_prefetch && now.is_some() {
                            if g.prefetch.is_none() && !prefetch_tried {
                                prefetch_tried = true;
                                match crate::cpu::eprefetch::Applied::apply() {
                                    Ok(a) => {
                                        g.prefetch = Some(a);
                                        g.prefetch_error = None;
                                    }
                                    Err(e) => g.prefetch_error = Some(e),
                                }
                            } else if let Some(a) = g.prefetch.as_mut().filter(|_| tick % 5 == 0) {
                                a.ensure();
                            }
                        } else {
                            // Drop przywraca zapamiętane wartości.
                            g.prefetch = None;
                            prefetch_tried = false;
                            g.prefetch_error = None;
                        }
                        before != (g.prefetch.as_ref().map(|a| a.cores()), g.prefetch_error.clone())
                    }
                    Err(_) => false,
                };
                // Priorytet karty programów w tle: obniżany w trakcie gry (nowe
                // procesy co ok. 10 s), przywracany po jej zamknięciu.
                #[cfg(windows)]
                let gpu_bg_changed = match s.lock() {
                    Ok(mut g) => {
                        let before = g.gpu_bg.as_ref().map(gpu_bg::Demoted::count);
                        if settings.gpu_bg_idle && now.is_some() {
                            if g.gpu_bg.is_none() || tick % 5 == 0 {
                                g.gpu_bg.get_or_insert_with(Default::default).update(&game_pids);
                            }
                        } else {
                            g.gpu_bg = None;
                        }
                        before != g.gpu_bg.as_ref().map(gpu_bg::Demoted::count)
                    }
                    Err(_) => false,
                };
                #[cfg(not(windows))]
                let gpu_bg_changed = false;
                // Plan zasilania: przy uruchomieniu gry i po jej zamknięciu (albo
                // po wyłączeniu funkcji w trakcie gry).
                if now.is_none() {
                    plan_tried = false;
                }
                let switched = s.lock().map(|g| g.switched).unwrap_or(false);
                let step = decide(settings.enabled, now.is_some(), switched, plan_tried, !settings.game.is_empty());
                let result = match step {
                    Step::Game => {
                        plan_tried = true;
                        Some(sys::set_active(&settings.game))
                    }
                    // Bez wybranego planu "po grze" zostaje bieżący.
                    Step::Idle if !settings.idle.is_empty() => Some(sys::set_active(&settings.idle)),
                    _ => None,
                };
                // Rdzeń karty: nie zasypia, dopóki działa gra.
                let mut awake_error = None;
                #[cfg(windows)]
                let awake_cpu = {
                    if settings.keep_awake && now.is_some() {
                        if awake.is_none() && !tried {
                            tried = true;
                            match crate::dpc::detect_gpu_cpu() {
                                Ok(cpu) => awake = Some(crate::dpc::KeepAwake::start(cpu)),
                                Err(e) => awake_error = Some(e),
                            }
                        }
                    } else {
                        awake = None;
                        tried = false;
                    }
                    // Rdzeń pokazujemy dopiero, gdy pętla faktycznie na nim działa.
                    awake.as_ref().filter(|a| a.active()).map(|a| a.cpu)
                };
                #[cfg(not(windows))]
                let awake_cpu: Option<u16> = {
                    let _ = &mut tried;
                    None
                };
                if let Ok(mut g) = s.lock() {
                    let changed = prefetch_changed
                        || gpu_bg_changed
                        || g.running != now
                        || g.awake_cpu != awake_cpu
                        || awake_error.is_some()
                        || g.p_cores != p_cores_state
                        || g.eco_cleared != eco_cleared;
                    g.p_cores = p_cores_state;
                    g.eco_cleared = eco_cleared;
                    if let Some(r) = &result {
                        g.error = r.as_ref().err().cloned();
                    }
                    match step {
                        Step::Game => g.switched = result.as_ref().is_some_and(|r| r.is_ok()),
                        Step::Idle => g.switched = false,
                        Step::Nothing => {}
                    }
                    if awake_error.is_some() || awake_cpu.is_some() || now.is_none() {
                        g.awake_error = awake_error;
                    }
                    g.awake_cpu = awake_cpu;
                    g.running = now;
                    drop(g);
                    if changed {
                        repaint();
                    }
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        Self { shared, plans: Vec::new(), active: None, read: None, dry, gracemont: None, install_message: None }
    }

    /// Działająca gra, podtrzymywany rdzeń i błąd jego wykrycia.
    pub fn awake(&self) -> (Option<String>, Option<u16>, Option<String>) {
        self.shared.lock().map(|s| (s.running.clone(), s.awake_cpu, s.awake_error.clone())).unwrap_or_default()
    }

    /// Procesy działającej gry przypisane do rdzeni P: (udane, odrzucone
    /// przez system); `None`, gdy nic nie jest przypisane.
    pub fn p_cores(&self) -> Option<(usize, usize)> {
        self.shared.lock().ok().and_then(|s| s.p_cores)
    }

    /// Prefetchery rdzeni E: liczba rdzeni ze zmianą (gdy działa) i błąd.
    pub fn prefetch(&self) -> (Option<usize>, Option<String>) {
        self.shared.lock().map(|s| (s.prefetch.as_ref().map(|a| a.cores()), s.prefetch_error.clone())).unwrap_or_default()
    }

    /// Ile programów w tle ma teraz obniżony priorytet karty (w trakcie gry).
    pub fn gpu_bg(&self) -> Option<usize> {
        #[cfg(windows)]
        return self.shared.lock().ok().and_then(|s| s.gpu_bg.as_ref().map(gpu_bg::Demoted::count));
        #[cfg(not(windows))]
        None
    }

    /// Ile razy w bieżącej grze zdjęto z niej tryb wydajności.
    pub fn eco_cleared(&self) -> u32 {
        self.shared.lock().map(|s| s.eco_cleared).unwrap_or(0)
    }

    pub fn set(&self, mut settings: Settings) {
        // Tryb demonstracyjny: nic nie trafia do systemu.
        if self.dry {
            settings.enabled = false;
            settings.keep_awake = false;
            settings.p_cores = false;
            settings.no_eco = false;
            settings.e_prefetch = false;
            settings.gpu_bg_idle = false;
        }
        if let Ok(mut s) = self.shared.lock() {
            s.settings = settings;
        }
    }

    /// Strona w zakładce TUNE. Zwraca `true`, gdy ustawienia się zmieniły.
    pub fn ui(&mut self, ui: &mut egui::Ui, settings: &mut Settings) -> bool {
        if self.read.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
            self.read = Some(Instant::now());
            self.plans = plans();
            self.active = active();
        }
        let before = settings.clone();
        let (running, error) = self.shared.lock().map(|s| (s.running.clone(), s.error.clone())).unwrap_or_default();
        let name_of = |id: &str| self.plans.iter().find(|p| p.id == id).map(|p| p.name.clone());

        theme::heading(ui, Icon::Power, "Power plan");
        theme::info(
            ui,
            tr(
                "Gdy uruchomisz grę, program włącza wybrany plan zasilania Windows, a po jej zamknięciu wraca na drugi wybrany plan. Na czas gry najlepszy jest plan z wyłączonym parkowaniem rdzeni i pełnym taktowaniem, np. Najwyższa wydajność (Ultimate Performance) - można go utworzyć na stronie System - albo plan instalowany z programem: Intel Power Plan lub AMD Power Plan (ten zostawia parkowanie rdzeni, którego potrzebuje sterownik chipsetu AMD). Gra to każdy program uruchomiony z folderu gry wykrytej w Steam, Epic, GOG, Ubisoft, EA, Xbox, Battle.net i Riot Games. Zmianę planu ręcznie w Windows między grami program zostawia w spokoju.",
                "When you start a game, the program turns on the chosen Windows power plan, and when the game closes it returns to the second chosen plan. For gaming the best plan has core parking off and full clock speed, e.g. Ultimate Performance - you can create it on the System page - or the plan installed with the program: Intel Power Plan or AMD Power Plan (the latter keeps core parking, which the AMD chipset driver needs). A game is any program started from the folder of a game detected in Steam, Epic, GOG, Ubisoft, EA, Xbox, Battle.net and Riot Games. A plan you change by hand in Windows between games is left alone.",
            ),
        );
        ui.add_space(6.0);
        ui.checkbox(&mut settings.enabled, tr("Przełączaj plan zasilania dla gier", "Switch the power plan for games"));
        // Rdzenie dla gry: rdzenie P (procesor hybrydowy) albo pierwszy blok
        // rdzeni z własną pamięcią L3 (np. Ryzen z dwoma CCD).
        let game_cores = crate::irq::game_cores().map(|g| g.1);
        let hybrid = game_cores.is_some();
        let block = game_cores == Some(crate::irq::GameCores::CacheBlock);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled(
                hybrid,
                egui::Checkbox::new(
                    &mut settings.p_cores,
                    if block {
                        tr("W trakcie gry przypisz grę do jednego bloku rdzeni (CCD)", "While a game runs, assign it to one core block (CCD)")
                    } else {
                        tr("W trakcie gry przypisz grę do rdzeni P", "While a game runs, assign it to the P cores")
                    },
                ),
            )
            .on_hover_text(if block {
                tr(
                    "Procesor ma kilka bloków rdzeni, każdy z własną pamięcią podręczną L3. Wątek gry przenoszony między blokami traci dane z pamięci podręcznej. Procesy uruchomionej gry dostają tylko pierwszy blok (w modelach X3D to blok z 3D V-Cache); drugi zostaje dla reszty systemu. W grach używających więcej rdzeni niż ma jeden blok może to zaszkodzić, więc sprawdź na stronie FPS przed i po. Sterownik chipsetu AMD robi podobną rzecz parkowaniem drugiego bloku - nie potrzebujesz obu naraz. Używa zestawów procesorów Windows (CPU Sets); po zamknięciu gry albo wyłączeniu opcji nic nie zostaje. Ta opcja nie była sprawdzona na sprzęcie AMD.",
                    "The processor has several core blocks, each with its own L3 cache. A game thread moved between blocks loses its cached data. The running game's processes get only the first block (on X3D models the one with 3D V-Cache); the second stays for the rest of the system. In games that use more cores than one block has this can hurt, so check on the FPS page before and after. The AMD chipset driver does a similar thing by parking the second block - you do not need both. Uses Windows CPU Sets; nothing stays after the game closes or the option is turned off. This option has not been tested on AMD hardware.",
                )
            } else {
                tr(
                "Procesy uruchomionej gry dostają do dyspozycji tylko rdzenie wydajne (P); rdzenie E zostają dla reszty systemu. Pomaga w grach, których wątki Windows przenosi na rdzenie E - w innych nic nie zmienia albo szkodzi, więc sprawdź na stronie FPS przed i po. Zmierzone na i7-13850HX w teście Tune Mark (Unreal Engine 5, tryb ograniczony przez procesor): po przypisaniu do rdzeni P średni FPS spadł o 4-5 %, 1 % low o 4-8 %, a wahania czasu klatki wzrosły prawie dwukrotnie - silnik używał rdzeni E do pracy pomocniczej. Używa zestawów procesorów Windows (CPU Sets); po zamknięciu gry albo wyłączeniu opcji nic nie zostaje. Gra chroniona przez anticheat może odrzucić zmianę - wtedy program to pokaże.",
                "The running game's processes get only the performance (P) cores; the E cores stay for the rest of the system. Helps in games whose threads Windows moves to E cores - in others it changes nothing or hurts, so check on the FPS page before and after. Measured on an i7-13850HX in the Tune Mark benchmark (Unreal Engine 5, CPU-bound mode): after assigning it to the P cores average FPS fell by 4-5 %, 1 % low by 4-8 % and frame-time jitter almost doubled - the engine was using the E cores for helper work. Uses Windows CPU Sets; nothing stays after the game closes or the option is turned off. A game protected by anti-cheat may reject the change - the program shows it then.",
                )
            })
            .on_disabled_hover_text(tr("Ten procesor nie ma rdzeni E ani kilku bloków rdzeni.", "This processor has neither E cores nor several core blocks."));
            if settings.p_cores {
                match self.p_cores() {
                    Some((ok, 0)) => {
                        ui.label(RichText::new(crate::trf!("przypisane procesy: {ok}", "assigned processes: {ok}")).size(12.5).color(theme::ok()));
                    }
                    Some((ok, refused)) => {
                        ui.label(
                            RichText::new(crate::trf!(
                                "przypisane: {ok}, odrzucone przez system: {refused}",
                                "assigned: {ok}, refused by the system: {refused}"
                            ))
                            .size(12.5)
                            .color(theme::warn()),
                        );
                    }
                    None => {}
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut settings.no_eco, tr("W trakcie gry zdejmuj z niej tryb wydajności Windows", "While a game runs, remove Windows efficiency mode from it")).on_hover_text(tr(
                "Tryb wydajności (Efficiency Mode, zielony listek w Menedżerze zadań) obniża procesowi priorytet do najniższego, kieruje go na rdzenie energooszczędne i najniższe taktowanie. Windows 11 lub użytkownik może nałożyć go także na proces gry. Program sprawdza procesy uruchomionej gry i zdejmuje z nich ten tryb, przywracając zwykły priorytet. Używa udokumentowanej funkcji Windows; nie zmienia niczego na stałe. Gra chroniona przez anticheat może nie pozwolić na odczyt - wtedy nic się nie dzieje.",
                "Efficiency mode (the green leaf in Task Manager) drops a process to the lowest priority and steers it to efficient cores and the lowest clock speed. Windows 11 or the user can put a game's process into it too. The program checks the running game's processes and removes this mode, restoring normal priority. It uses a documented Windows function and changes nothing permanently. A game protected by anti-cheat may not allow reading its state - then nothing happens.",
            ));
            let n = self.eco_cleared();
            if settings.no_eco && n > 0 {
                ui.label(RichText::new(crate::trf!("zdjęto w tej grze: {n}", "removed in this game: {n}")).size(12.5).color(theme::ok()));
            }
        });
        // Prefetchery rdzeni E: tylko Intel z rdzeniami E Gracemont.
        let gracemont = *self.gracemont.get_or_insert_with(crate::cpu::eprefetch::supported);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled(
                gracemont,
                egui::Checkbox::new(&mut settings.e_prefetch, tr("W trakcie gry wyłącz prefetchery L2 rdzeni E", "While a game runs, turn off the E cores' L2 prefetchers")),
            )
            .on_hover_text(tr(
                "Rdzenie E same wczytują dane \"na zapas\" do wspólnej pamięci L3 i RAM (MLC Streamer i L2 AMP). Wątki gry na rdzeniach P konkurują wtedy z nimi o pamięć podręczną i łącze do pamięci. Program wyłącza te dwa prefetchery na rdzeniach E (rejestr MSR 0x1A4, opisany przez Intela), dopóki działa gra, i przywraca poprzednie wartości po jej zamknięciu. Na i7-13850HX w Tune Mark: 1% low +4 %, średnie FPS +2 %, czas klatki równiejszy o 13 %, opóźnienie -11 %. Programy obciążające rdzenie E (kompilacja, kodowanie wideo) uruchomione w trakcie gry mogą działać wolniej. Wymaga sterownika PawnIO; restart przywraca wartości fabryczne.",
                "E cores fetch data \"ahead\" into the shared L3 cache and RAM on their own (MLC Streamer and L2 AMP). Game threads on the P cores then compete with them for cache and the memory link. The program turns these two prefetchers off on the E cores (MSR 0x1A4, documented by Intel) while a game runs and restores the previous values after it closes. On an i7-13850HX in Tune Mark: 1% low +4 %, average FPS +2 %, frame time 13 % steadier, latency -11 %. Programs loading the E cores (compiling, video encoding) started during the game may run slower. Needs the PawnIO driver; a restart restores the factory values.",
            ))
            .on_disabled_hover_text(tr(
                "Dotyczy procesorów Intel z rdzeniami E Gracemont (Core 12. i 13./14. generacji).",
                "Applies to Intel processors with Gracemont E cores (12th and 13th/14th gen Core).",
            ));
            if settings.e_prefetch {
                match self.prefetch() {
                    (Some(n), _) => {
                        ui.label(RichText::new(crate::trf!("wyłączone na rdzeniach E: {n}", "off on E cores: {n}")).size(12.5).color(theme::ok()));
                    }
                    (None, Some(e)) => {
                        ui.label(RichText::new(e).size(12.5).color(theme::warn()));
                    }
                    (None, None) => {}
                }
            }
        });
        ui.add_space(6.0);
        // Plan na czas gry dla procesora tego komputera ("Intel Power Plan" albo
        // "AMD Power Plan"): instalowany razem z programem; gdy go brak -
        // przycisk. Bez wybranego planu gry program podpowiada ten plan.
        let own = crate::tune_plan::for_this_cpu();
        let tune_plan = self.plans.iter().any(|p| p.id.eq_ignore_ascii_case(own.guid));
        if tune_plan && settings.game.is_empty() {
            settings.game = own.guid.to_owned();
        }
        if !tune_plan {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(crate::trf!("Brak planu \"{}\" na czas gry.", "The \"{}\" plan for gaming is missing.", own.name)).color(theme::muted()));
                if ui.button(tr("Utwórz plan", "Create the plan")).clicked() {
                    self.install_message = Some(match crate::tune_plan::install() {
                        Ok(_) => tr("Plan utworzony.", "Plan created.").to_owned(),
                        Err(e) => e,
                    });
                    self.read = None;
                }
            });
        }
        if let Some(m) = &self.install_message {
            ui.label(RichText::new(m).size(12.5).color(theme::muted()));
        }
        ui.add_space(6.0);

        let plans = self.plans.clone();
        let combo = |ui: &mut egui::Ui, id: &str, label: &str, value: &mut String| {
            ui.label(label);
            let shown = name_of(value).unwrap_or_else(|| tr("(nie wybrano)", "(not chosen)").to_owned());
            egui::ComboBox::from_id_salt(id).width(320.0).selected_text(shown).show_ui(ui, |ui| {
                for p in &plans {
                    ui.selectable_value(value, p.id.clone(), &p.name);
                }
            });
            ui.end_row();
        };
        egui::Grid::new("power_plan_grid").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
            combo(ui, "power_plan_game", tr("Plan podczas gry", "Plan while a game runs"), &mut settings.game);
            combo(ui, "power_plan_idle", tr("Plan po zamknięciu gry", "Plan after the game closes"), &mut settings.idle);
            ui.label(tr("Aktywny teraz", "Active now"));
            let active = self.active.as_deref().and_then(name_of).unwrap_or_else(|| "?".to_owned());
            ui.label(RichText::new(active).strong().color(theme::accent()));
            ui.end_row();
            ui.label(tr("Gra", "Game"));
            match &running {
                Some(name) => ui.label(RichText::new(name).color(theme::ok())),
                None if settings.enabled || settings.p_cores || settings.keep_awake || settings.e_prefetch => {
                    ui.label(RichText::new(tr("żadna nie jest uruchomiona", "none is running")).color(theme::muted()))
                }
                None => ui.label(RichText::new(tr("funkcja wyłączona", "feature off")).color(theme::muted())),
            };
            ui.end_row();
        });
        if settings.enabled && (settings.game.is_empty() || settings.idle.is_empty()) {
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr("Wybierz oba plany - bez nich program niczego nie przełącza.", "Choose both plans - without them the program switches nothing."))
                    .color(theme::warn()),
            );
        }
        if let Some(e) = error {
            ui.label(RichText::new(e).color(theme::warn()));
        }

        let changed = *settings != before;
        if changed {
            self.set(settings.clone());
        }
        changed
    }
}

impl Drop for PowerPlan {
    fn drop(&mut self) {
        // Program zamykany w trakcie gry: wracamy na plan "po grze".
        if let Ok(mut s) = self.shared.lock() {
            s.quit = true;
            // Prefetchery rdzeni E wracają do wartości sprzed gry.
            s.prefetch = None;
            #[cfg(windows)]
            {
                s.gpu_bg = None;
            }
            if s.switched && !s.settings.idle.is_empty() {
                let _ = sys::set_active(&s.settings.idle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_steps() {
        // Gra ruszyła: plan gry, raz na sesję gry.
        assert_eq!(decide(true, true, false, false, true), Step::Game);
        assert_eq!(decide(true, true, false, true, true), Step::Nothing);
        // Plan gry działa: nic do zrobienia (ręczna zmiana planu zostaje).
        assert_eq!(decide(true, true, true, true, true), Step::Nothing);
        // Gra się zamknęła albo funkcję wyłączono w trakcie gry: powrót.
        assert_eq!(decide(true, false, true, true, true), Step::Idle);
        assert_eq!(decide(false, true, true, true, true), Step::Idle);
        // Bez gry, wyłączone albo bez wybranego planu gry: nic.
        assert_eq!(decide(true, false, false, false, true), Step::Nothing);
        assert_eq!(decide(false, true, false, false, true), Step::Nothing);
        assert_eq!(decide(true, true, false, false, false), Step::Nothing);
    }

    /// Przełączenie planu i powrót (zmienia aktywny plan na ułamek sekundy).
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn power_plan_switch_live() {
        let before = active().expect("active plan");
        let other = plans().into_iter().find(|p| p.id != before).expect("second plan");
        sys::set_active(&other.id).unwrap();
        let during = active();
        sys::set_active(&before).unwrap();
        assert_eq!(during.as_deref(), Some(other.id.as_str()));
        assert_eq!(active().as_deref(), Some(before.as_str()));
    }

    /// Plany tego komputera: `cargo test power_plans_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn power_plans_live() {
        let list = plans();
        let active = active();
        for p in &list {
            eprintln!("{} {} {}", if Some(&p.id) == active.as_ref() { "*" } else { " " }, p.id, p.name);
        }
        assert!(!list.is_empty());
        assert!(list.iter().any(|p| Some(&p.id) == active.as_ref()));
    }
}
