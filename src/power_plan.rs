//! Plan zasilania dla gier: gdy działa gra, program włącza plan wybrany przez
//! użytkownika (np. Ultimate Performance - rdzenie bez parkowania i pełne
//! taktowanie), a po jej zamknięciu wraca na drugi wybrany plan.
//!
//! Wątek co 2 s sprawdza procesy: gra to proces uruchomiony z folderu gry
//! wykrytej w sklepach (jak w Fast Load i kompilacji shaderów), z folderu
//! Tune Mark albo trwający test procesora z zakładki BENCH. Plan jest
//! zmieniany tylko przy uruchomieniu i zamknięciu gry - ręczna zmiana planu
//! w Windows między grami nie jest cofana.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod ui;
#[cfg(windows)]
pub use ui::game_time_ui;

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

/// Nazwa aktywnego planu zasilania (do zapisu przy wynikach pomiarów).
pub fn active_name() -> Option<String> {
    let id = active()?;
    plans().into_iter().find(|p| p.id.eq_ignore_ascii_case(&id)).map(|p| p.name).or(Some(id))
}

/// Plan, który program włączy na czas gry i testów (`None` - funkcja wyłączona).
static GAME_PLAN: Mutex<Option<String>> = Mutex::new(None);

/// Czeka, aż zacznie działać plan na czas gry - przełącznik sprawdza stan co
/// 2 s, więc bez tego początek testu mierzyłby jeszcze poprzedni plan.
pub fn wait_for_game_plan(limit: Duration, stop: &std::sync::atomic::AtomicBool) {
    let Some(plan) = GAME_PLAN.lock().ok().and_then(|p| p.clone()) else { return };
    let start = Instant::now();
    while start.elapsed() < limit && !stop.load(std::sync::atomic::Ordering::Relaxed) {
        if active().is_none_or(|a| a.eq_ignore_ascii_case(&plan)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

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
    /// W trakcie gry programy w tle z niskim priorytetem dysku i pamięci.
    pub bg_io: bool,
    /// W trakcie gry Wi-Fi nie szuka innych sieci.
    pub wifi_quiet: bool,
    /// Plan karty graficznej: przełączać, plan na czas gry i po niej (`None` -
    /// domyślny, patrz `gpu_plan`) i czy wracać po zamknięciu gry.
    pub gpu_plan: bool,
    pub gpu_game: Option<u32>,
    pub gpu_idle: Option<u32>,
    pub gpu_restore: bool,
}

/// Znacznik w kopii ustawień: plan karty na czas gry jest włączony.
const GPU_MARK: &str = "gpu_plan_active";

/// Znacznik w kopii ustawień: plan zasilania na czas gry jest włączony.
const CPU_MARK: &str = "cpu_plan_active";

/// Przerwa po nieudanym powrocie na plan po grze, zanim spróbujemy ponownie.
const RETRY: Duration = Duration::from_secs(30);

fn gpu_idle(maker: crate::gpu_plan::Maker, s: &Settings) -> u32 {
    crate::gpu_plan::idle_plan(maker, s.gpu_idle, None, crate::gpu_plan::game_plan(maker, s.gpu_game))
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
    /// Programy w tle z niskim priorytetem dysku i pamięci (Drop przywraca).
    #[cfg(windows)]
    restrained: Option<crate::background::Restrained>,
    /// Wi-Fi bez skanowania (Drop przywraca); `Some(None)` - brak połączenia Wi-Fi.
    #[cfg(windows)]
    wifi: Option<Option<Result<crate::wifi::Quiet, String>>>,
    /// Plan karty na czas gry włączył program; obecny plan i błąd zmiany.
    gpu_switched: bool,
    gpu_active: Option<Result<Option<u32>, String>>,
    gpu_error: Option<String>,
    /// Kiedy ostatnio rysowano stronę (tylko wtedy czytany jest obecny plan).
    gpu_looked: Option<Instant>,
    /// Plan Eco karty: stan i błąd.
    gpu_eco: (crate::gpu::eco::Stage, Option<String>),
    /// Użytkownik wybrał inny plan po grze, gdy żadna gra nie działa: włączyć
    /// go od razu (procesor, karta).
    apply_idle: (bool, bool),
    quit: bool,
}

pub struct PowerPlan {
    shared: Arc<Mutex<Shared>>,
    worker: Option<std::thread::JoinHandle<()>>,
    /// Lista planów do interfejsu, odświeżana co kilka sekund.
    plans: Vec<Plan>,
    active: Option<String>,
    read: Option<Instant>,
    dry: bool,
    /// Procesor z rdzeniami E Gracemont (odczyt raz).
    gracemont: Option<bool>,
    /// Wynik przycisku "Utwórz plan".
    install_message: Option<String>,
    /// Grafiki nagłówków kart i wysokość ich treści z poprzedniej klatki.
    art: Option<[eframe::egui::TextureHandle; 2]>,
    content: f32,
}

/// Nazwa gry, której proces działa: foldery gier (małymi literami) i nazwy.
fn running_game(games: &[(String, String)]) -> Option<(String, Vec<u32>)> {
    running_in(games, &crate::game_watch::process_list())
}

/// Nazwa pierwszej działającej gry i procesy ze wszystkich folderów gier: gdy
/// działają dwie, żadna nie może zostać potraktowana jak program w tle.
fn running_in(games: &[(String, String)], procs: &[(u32, String)]) -> Option<(String, Vec<u32>)> {
    let of = |path: &str| games.iter().position(|(dir, _)| crate::game_watch::matches(dir, path));
    let found: Vec<(u32, usize)> = procs.iter().filter_map(|(pid, p)| Some((*pid, of(p)?))).collect();
    let first = found.iter().map(|f| f.1).min()?;
    Some((games[first].1.clone(), found.into_iter().map(|f| f.0).collect()))
}

/// Przerwa między obiegami: 2 s, a przy włączonym planie karty co 0,2 s szuka
/// nowego procesu z folderu gry i kończy przerwę od razu (`true`) - sterownik
/// czyta plan karty, gdy gra uruchamia grafikę.
/// Zamykanie programu budzi wątek wcześniej (`unpark`).
fn pause(games: &[(String, String)], seen: &mut std::collections::HashSet<u32>, fast: bool, quit: &dyn Fn() -> bool) -> bool {
    if !fast {
        seen.clear();
        std::thread::park_timeout(Duration::from_secs(2));
        return false;
    }
    for _ in 0..10 {
        std::thread::park_timeout(Duration::from_millis(200));
        if quit() {
            return false;
        }
        let now: std::collections::HashSet<u32> = crate::game_watch::pids().into_iter().collect();
        // Pierwszy obieg tylko zapamiętuje procesy: działającą już grę znajdzie
        // zwykłe sprawdzenie.
        let found = !seen.is_empty()
            && now.difference(seen).any(|pid| {
                crate::game_watch::path_of(*pid).is_some_and(|p| games.iter().any(|(dir, _)| crate::game_watch::matches(dir, &p)))
            });
        *seen = now;
        if found {
            return true;
        }
    }
    false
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
        "obs64.exe", "obs32.exe", "streamlabs obs.exe", "tiktok live studio.exe", "mediasdk_server.exe", "nvidia overlay.exe", "nvcontainer.exe", "nvidia app.exe",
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

    /// Działające programy w tle: ta sama sesja, poza grą `game` i Tune Center.
    pub fn background(game: &[u32]) -> Vec<u32> {
        // SAFETY: bez argumentów.
        let me = unsafe { GetCurrentProcessId() };
        let mine = session(me);
        crate::game_watch::process_list()
            .into_iter()
            .filter(|(pid, path)| *pid > 4 && *pid != me && !game.contains(pid) && eligible(path) && session(*pid) == mine)
            .map(|(pid, _)| pid)
            .collect()
    }

    /// Procesy o nazwie pliku `name` z tej sesji.
    pub fn named(name: &str) -> Vec<u32> {
        // SAFETY: bez argumentów.
        let mine = session(unsafe { GetCurrentProcessId() });
        let is = |path: &str| path.rsplit(['\\', '/']).next().is_some_and(|n| n.eq_ignore_ascii_case(name));
        crate::game_watch::process_list().into_iter().filter(|(pid, path)| is(path) && session(*pid) == mine).map(|(pid, _)| pid).collect()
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
            let pids = background(game);
            self.saved.retain(|pid, _| pids.contains(pid));
            for pid in pids {
                if self.saved.contains_key(&pid) {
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
        let shared = Arc::new(Mutex::new(Shared { settings, gpu_switched: !dry && crate::tune::original(GPU_MARK).is_some(), switched: !dry && crate::tune::original(CPU_MARK).is_some(), ..Default::default() }));
        let s = shared.clone();
        let worker = crate::spawn("power-plan", move || {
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
            let mut gpu: Option<Result<crate::gpu_plan::Control, String>> = None;
            let mut gpu_tried = false;
            // Plan Eco karty; blokada zegarów mogła zostać po awarii programu.
            let mut eco = crate::gpu::eco::Control::new();
            let eco_allowed = !dry;
            if !dry {
                crate::gpu::eco::recover();
                #[cfg(windows)]
                crate::background::recover();
            }
            let mut started = false;
            // Nieudane powroty na plan po grze (karta, procesor).
            let mut gpu_retry: Option<Instant> = None;
            let mut cpu_retry: Option<Instant> = None;
            let mut seen = std::collections::HashSet::new();
            loop {
                let (settings, quit) = match s.lock() {
                    Ok(g) => (g.settings.clone(), g.quit),
                    Err(_) => break,
                };
                if let Ok(mut p) = GAME_PLAN.lock() {
                    *p = (settings.enabled && !dry && !settings.game.is_empty() && !quit).then(|| settings.game.clone());
                }
                if quit {
                    crate::bridge::SLOW.store(false, std::sync::atomic::Ordering::Relaxed);
                    // Gra działająca dalej bez programu ma znów wszystkie rdzenie.
                    #[cfg(windows)]
                    for (pid, ok) in pinned.drain() {
                        if ok {
                            cores::set(pid, &[]);
                        }
                    }
                    break;
                }
                let found = if settings.gpu_plan || settings.enabled || settings.keep_awake || settings.p_cores || settings.slow_sensors || settings.no_eco || settings.e_prefetch || settings.gpu_bg_idle || settings.bg_io || settings.wifi_quiet {
                    // Lista gier odświeżana co 5 minut (nowo zainstalowane gry), tylko
                    // poza grą - przeszukuje foldery na wszystkich dyskach.
                    let playing = s.lock().is_ok_and(|g| g.running.is_some());
                    if listed.is_none_or(|t| !started && !playing && t.elapsed() >= Duration::from_secs(300)) {
                        listed = Some(Instant::now());
                        games = crate::shaders::games::find_all()
                            .into_iter()
                            .map(|g| (g.dir.to_string_lossy().to_lowercase(), g.name))
                            .collect();
                        // Test karty z zakładki BENCH (Tune Mark) też jest grą.
                        if let Some(dir) = crate::tunemark::game_dir() {
                            games.push((dir.to_string_lossy().to_lowercase(), "Tune Mark".to_owned()));
                        }
                        #[cfg(test)]
                        if let Ok(dir) = std::env::var("TC_GAME_DIR") {
                            games.push((dir.to_lowercase(), "test".to_owned()));
                        }
                    }
                    // Test procesora z zakładki BENCH działa w tym programie:
                    // plany jak w grze, ale bez procesów do przypinania.
                    running_game(&games).or_else(|| crate::bench::running().then(|| ("BENCH".to_owned(), Vec::new())))
                } else {
                    None
                };
                let game_pids: Vec<u32> = found.as_ref().map(|f| f.1.clone()).unwrap_or_default();
                let now = found.map(|f| f.0);
                // Eco karty: poza grą; zdjęte, zanim gra zacznie rysować.
                let eco_changed = {
                    let maker = eco_allowed.then(crate::gpu_plan::maker).flatten();
                    let chosen = maker.is_some_and(|m| gpu_idle(m, &settings) == crate::gpu_plan::ECO);
                    let stage = match eco.step(settings.gpu_plan && settings.gpu_restore && chosen && now.is_none()) {
                        Ok(stage) => (stage, None),
                        Err(e) => (crate::gpu::eco::Stage::Off, Some(e)),
                    };
                    match s.lock() {
                        Ok(mut g) if g.gpu_eco != stage => {
                            g.gpu_eco = stage;
                            true
                        }
                        _ => false,
                    }
                };
                // Plan karty: najpierw, bo sterownik czyta go przy starcie gry.
                if now.is_none() {
                    gpu_tried = false;
                }
                let looked = s.lock().ok().and_then(|g| g.gpu_looked).is_some_and(|t| t.elapsed() < Duration::from_secs(4));
                let gpu_switched = s.lock().map(|g| g.gpu_switched).unwrap_or(false);
                if (settings.gpu_plan || gpu_switched || looked) && gpu.is_none() {
                    gpu = Some(crate::gpu_plan::Control::open());
                }
                let mut gpu_changed = eco_changed;
                if let Some(control) = &gpu {
                    let chosen = now.is_none() && s.lock().map(|mut g| std::mem::take(&mut g.apply_idle.1)).unwrap_or(false);
                    let step = match decide(settings.gpu_plan, now.is_some(), gpu_switched, gpu_tried, true) {
                        Step::Nothing if chosen && settings.gpu_plan => Step::Idle,
                        Step::Idle if gpu_retry.is_some_and(|t| t.elapsed() < RETRY) => Step::Nothing,
                        step => step,
                    };
                    let result = match (step, control) {
                        (Step::Nothing, _) => None,
                        (_, Err(e)) => Some(Err(e.clone())),
                        (Step::Game, Ok(c)) => {
                            gpu_tried = true;
                            // Znacznik w pliku: po awarii programu albo zaniku
                            // zasilania w trakcie gry plan wróci przy starcie.
                            crate::tune::remember(GPU_MARK, true.into());
                            Some(c.set(crate::gpu_plan::game_plan(c.maker(), settings.gpu_game)))
                        }
                        (Step::Idle, Ok(c)) => settings.gpu_restore.then(|| c.set(gpu_idle(c.maker(), &settings))),
                    };
                    let failed = result.as_ref().is_some_and(|r| r.is_err());
                    // Nieudany powrót zostawia znacznik i jest ponawiany.
                    let back = step == Step::Idle && failed;
                    if step != Step::Nothing {
                        gpu_retry = back.then(Instant::now);
                    }
                    if step != Step::Nothing && (step == Step::Idle) != failed {
                        crate::tune::forget(GPU_MARK);
                    }
                    let active = match control {
                        Ok(c) if looked || step != Step::Nothing => Some(c.active()),
                        Err(e) => Some(Err(e.clone())),
                        _ => None,
                    };
                    if let Ok(mut g) = s.lock() {
                        match step {
                            Step::Game => g.gpu_switched = !failed,
                            Step::Idle => g.gpu_switched = back,
                            Step::Nothing => {}
                        }
                        if let Some(r) = result {
                            g.gpu_error = r.err();
                            gpu_changed = true;
                        }
                        if let Some(a) = active {
                            gpu_changed |= g.gpu_active.as_ref() != Some(&a);
                            g.gpu_active = Some(a);
                        }
                    }
                }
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
                // Dysk programów w tle oraz Wi-Fi: tak samo, na czas gry.
                #[cfg(windows)]
                let gpu_bg_changed = gpu_bg_changed
                    | match s.lock() {
                        Ok(mut g) => {
                            let before = (g.restrained.as_ref().map(|r| r.count()), g.wifi.is_some());
                            if now.is_some() && settings.bg_io {
                                if g.restrained.is_none() || tick % 5 == 0 {
                                    g.restrained.get_or_insert_with(crate::background::Restrained::new).update(&game_pids);
                                }
                            } else {
                                g.restrained = None;
                            }
                            if now.is_some() && settings.wifi_quiet {
                                g.wifi.get_or_insert_with(crate::wifi::Quiet::start);
                            } else {
                                g.wifi = None;
                            }
                            before != (g.restrained.as_ref().map(|r| r.count()), g.wifi.is_some())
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
                let chosen = now.is_none() && s.lock().map(|mut g| std::mem::take(&mut g.apply_idle.0)).unwrap_or(false);
                let step = match decide(settings.enabled, now.is_some(), switched, plan_tried, !settings.game.is_empty()) {
                    Step::Nothing if chosen && settings.enabled => Step::Idle,
                    Step::Idle if cpu_retry.is_some_and(|t| t.elapsed() < RETRY) => Step::Nothing,
                    step => step,
                };
                let result = match step {
                    Step::Game => {
                        plan_tried = true;
                        // Jak przy karcie: po awarii plan wróci przy starcie.
                        crate::tune::remember(CPU_MARK, true.into());
                        Some(sys::set_active(&settings.game))
                    }
                    // Bez wybranego planu "po grze" zostaje bieżący.
                    Step::Idle if !settings.idle.is_empty() => Some(sys::set_active(&settings.idle)),
                    _ => None,
                };
                let plan_failed = result.as_ref().is_some_and(|r| r.is_err());
                let plan_back = step == Step::Idle && plan_failed;
                if step != Step::Nothing {
                    cpu_retry = plan_back.then(Instant::now);
                    if (step == Step::Idle) != plan_failed {
                        crate::tune::forget(CPU_MARK);
                    }
                }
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
                        || gpu_changed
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
                        Step::Idle => g.switched = plan_back,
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
                let idle = s.lock().map(|g| g.running.is_none()).unwrap_or(false);
                started = pause(&games, &mut seen, settings.gpu_plan && idle, &|| s.lock().map(|g| g.quit).unwrap_or(true));
            }
        });
        Self { shared, worker: Some(worker), plans: Vec::new(), active: None, read: None, dry, gracemont: None, install_message: None, art: None, content: 0.0 }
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

    /// Ile programów w tle ma teraz niski priorytet dysku i pamięci.
    #[cfg(windows)]
    pub fn restrained(&self) -> Option<usize> {
        self.shared.lock().ok().and_then(|s| s.restrained.as_ref().map(|r| r.count()))
    }

    /// Wi-Fi w trakcie gry: `None` - czeka na grę, `Some(None)` - brak
    /// połączenia Wi-Fi, inaczej czy sterownik przyjął zmianę.
    #[cfg(windows)]
    pub fn wifi(&self) -> Option<Option<Result<(), String>>> {
        self.shared.lock().ok().and_then(|s| s.wifi.as_ref().map(|w| w.as_ref().map(|r| r.as_ref().map(|_| ()).map_err(Clone::clone))))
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
            settings.bg_io = false;
            settings.wifi_quiet = false;
            settings.gpu_plan = false;
        }
        if let Ok(mut s) = self.shared.lock() {
            if settings.idle != s.settings.idle {
                s.apply_idle.0 = true;
            }
            if settings.gpu_idle != s.settings.gpu_idle && s.settings.gpu_plan {
                s.apply_idle.1 = true;
            }
            s.settings = settings;
        }
    }

}

impl Drop for PowerPlan {
    fn drop(&mut self) {
        // Najpierw kończy wątek planów - inaczej mógłby włączyć coś z powrotem
        // już po przywróceniu. Zwykle trwa to milisekundy.
        if let Ok(mut s) = self.shared.lock() {
            s.quit = true;
        }
        if let Some(worker) = self.worker.take() {
            let start = Instant::now();
            while !worker.is_finished() && start.elapsed() < Duration::from_secs(4) {
                worker.thread().unpark();
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        // Program zamykany w trakcie gry: wracamy na plan "po grze".
        if let Ok(mut s) = self.shared.lock() {
            // Prefetchery rdzeni E wracają do wartości sprzed gry.
            s.prefetch = None;
            #[cfg(windows)]
            {
                s.gpu_bg = None;
                s.restrained = None;
                s.wifi = None;
            }
            crate::gpu::eco::release();
            // Nieudany powrót zostawia znacznik: dokończy go następny start.
            if s.switched && (s.settings.idle.is_empty() || sys::set_active(&s.settings.idle).is_ok()) {
                crate::tune::forget(CPU_MARK);
            }
            if s.gpu_switched && (!s.settings.gpu_restore || crate::gpu_plan::Control::open().is_ok_and(|c| c.set(gpu_idle(c.maker(), &s.settings)).is_ok())) {
                crate::tune::forget(GPU_MARK);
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

    /// Ile procesora zużywają bez gry wątki, które czekają na jej start (plan
    /// zasilania, nakładka) i blokada opóźnienia dźwięku - niczego nie zmienia:
    /// `cargo test --release idle_threads_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn idle_threads_live() {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let cpu = || {
            let (mut a, mut b, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            // SAFETY: czasy własnego procesu do zmiennych lokalnych.
            unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u) }.unwrap();
            let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
            t(k) + t(u)
        };
        let run = |name: &str| {
            // Pierwsze sekundy to szukanie gier na dyskach.
            std::thread::sleep(Duration::from_secs(8));
            let (c, t) = (cpu(), Instant::now());
            std::thread::sleep(Duration::from_secs(16));
            println!("{name}: {:.2} % rdzenia", (cpu() - c) / t.elapsed().as_secs_f64() * 100.0);
        };
        {
            let settings = Settings { gpu_plan: true, no_eco: true, ..Default::default() };
            let _plan = PowerPlan::start(settings, true, || {});
            run("plan zasilania i karty");
        }
        crate::audio_latency::hold_for_test(&|| run("blokada opóźnienia dźwięku"));
        // Wątek nakładki nie ma zatrzymania - na końcu.
        let _osd = crate::osd::Osd::start(Some(crate::osd::Settings { enabled: true, ..Default::default() }), || {});
        run("nakładka OSD");
    }

    #[test]
    fn processes_of_every_running_game() {
        let games = [(r"d:\gry\a".to_owned(), "A".to_owned()), (r"d:\gry\b".to_owned(), "B".to_owned())];
        let procs = [(1, r"C:\Windows\x.exe".to_owned()), (2, r"D:\Gry\B\b.exe".to_owned()), (3, r"D:\Gry\A\a.exe".to_owned())];
        assert_eq!(running_in(&games, &procs), Some(("A".to_owned(), vec![2, 3])));
        assert_eq!(running_in(&games, &procs[..2]), Some(("B".to_owned(), vec![2])));
        assert_eq!(running_in(&games, &procs[..1]), None);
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

    /// Cały łańcuch na żywo: plan karty włączany po starcie gry z folderu
    /// `TC_GAME_DIR` i przywracany po jej zamknięciu (grę uruchamia i zamyka
    /// wywołujący): `cargo test gpu_plan_game_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn gpu_plan_game_live() {
        let control = crate::gpu_plan::Control::open().unwrap();
        let before = control.active().unwrap().unwrap();
        assert_ne!(before, 1);
        let settings = Settings { gpu_plan: true, gpu_game: Some(1), gpu_idle: Some(before), gpu_restore: true, ..Default::default() };
        let plan = PowerPlan::start(settings, false, || {});
        let (start, mut last) = (Instant::now(), before);
        while start.elapsed() < Duration::from_secs(90) {
            let now = control.active().unwrap().unwrap();
            if now != last {
                let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
                println!("PLAN {last} -> {now} w {ms}");
                last = now;
                if now == before {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        drop(plan);
        assert_eq!(control.active().unwrap(), Some(before));
    }

    /// Plan Eco karty na żywo przez `TC_SECS` sekund: wypisuje zmiany stanu.
    /// Grę uruchamia wywołujący - z `TC_GAME_DIR` jest znana od startu, bez
    /// niego Eco ma się wstrzymać po obciążeniu:
    /// `cargo test gpu_eco_game_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn gpu_eco_game_live() {
        let settings = Settings { gpu_plan: true, gpu_game: Some(1), gpu_idle: Some(crate::gpu_plan::ECO), gpu_restore: true, ..Default::default() };
        let before = crate::gpu_plan::Control::open().unwrap().active().unwrap().unwrap();
        let plan = PowerPlan::start(settings, false, || {});
        let (start, mut last) = (Instant::now(), (crate::gpu::eco::Stage::Off, None));
        let secs = std::env::var("TC_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(40);
        while start.elapsed() < Duration::from_secs(secs) {
            let now = plan.shared.lock().unwrap().gpu_eco.clone();
            if now != last {
                println!("ECO {:.1} s: {now:?}", start.elapsed().as_secs_f32());
                last = now;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        drop(plan);
        crate::gpu_plan::Control::open().unwrap().set(before).unwrap();
    }
}
