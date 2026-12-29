//! Profile wentylatorów dla gier: wątek co 2 s sprawdza uruchomione procesy
//! i zgłasza grę, której folder (albo plik .exe) ma przypisany profil.
//!
//! Gra jest rozpoznawana po ścieżce procesu: każdy proces uruchomiony z
//! folderu gry (wykrytego w Steam/Epic/GOG/Ubisoft/EA/Xbox) albo dokładnie
//! wskazany plik .exe (gry dodane ręcznie). Ścieżki procesów: Toolhelp32 +
//! `QueryFullProcessImageNameW` (bez uprawnień administratora działa dla
//! procesów użytkownika, czyli gier).

use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Reguła: ścieżka (folder gry albo plik .exe, małymi literami), nazwa gry, profil.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub path: String,
    pub name: String,
    pub profile: String,
}

/// Uruchomiona gra z przypisanym profilem.
#[derive(Clone, Debug, PartialEq)]
pub struct Active {
    pub name: String,
    pub profile: String,
}

/// Czy ścieżka procesu należy do reguły (folder: proces w środku; .exe: ten plik).
pub fn matches(rule_path: &str, process: &str) -> bool {
    // Bez kopiowania tekstów: co 2-3 s sprawdzane są setki procesów z każdym
    // folderem gry, a większość par różni się już na początku ścieżki.
    let mut p = lower(process);
    let exe = rule_path.len() >= 4 && rule_path.as_bytes()[rule_path.len() - 4..].eq_ignore_ascii_case(b".exe");
    if exe {
        return p.eq(lower(rule_path));
    }
    lower(rule_path.trim_end_matches(['\\', '/'])).all(|c| p.next() == Some(c)) && p.next() == Some('\\')
}

/// Znaki ścieżki małymi literami, z "\" zamiast "/".
fn lower(path: &str) -> impl Iterator<Item = char> + '_ {
    path.chars().map(|c| if c == '/' { '\\' } else { c }).flat_map(char::to_lowercase)
}

/// Pierwsza reguła pasująca do któregoś z procesów; przy kilku grach wygrywa
/// ta z najnowszym procesem (procesy są podane w kolejności tworzenia).
pub fn find(rules: &[Rule], processes: &[String]) -> Option<Active> {
    processes.iter().rev().find_map(|p| {
        rules.iter().find(|r| matches(&r.path, p)).map(|r| Active {
            name: r.name.clone(),
            profile: r.profile.clone(),
        })
    })
}

/// Skrócona lista procesów z Windows: numer i numer kolejny (nigdy nie
/// powtarza się do restartu systemu). W odróżnieniu od Toolhelp32 i
/// `K32EnumProcesses` system nie zbiera przy tym danych każdego wątku.
/// `None`, gdy ta wersja Windows jej nie ma (przed Windows 11 24H2).
#[cfg(windows)]
fn basic_list() -> Option<Vec<(u32, u64)>> {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQuerySystemInformation(class: u32, buffer: *mut u8, length: u32, returned: *mut u32) -> i32;
    }
    const BASIC_PROCESS_INFORMATION: u32 = 252;
    const INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
    static MISSING: AtomicBool = AtomicBool::new(false);
    static SIZE: AtomicUsize = AtomicUsize::new(64 << 10);
    if MISSING.load(Ordering::Relaxed) {
        return None;
    }
    for _ in 0..6 {
        let size = SIZE.load(Ordering::Relaxed);
        // Bufor z u64: wpisy zawierają pola 8-bajtowe.
        let mut buf = vec![0u64; size.div_ceil(8)];
        let mut need = 0u32;
        // SAFETY: bufor o podanym rozmiarze w bajtach.
        let status = unsafe { NtQuerySystemInformation(BASIC_PROCESS_INFORMATION, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut need) };
        if status == INFO_LENGTH_MISMATCH {
            SIZE.store((need as usize + (16 << 10)).clamp(size + 1, 16 << 20), Ordering::Relaxed);
            continue;
        }
        if status < 0 {
            break;
        }
        // SAFETY: widok tych samych bajtów.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), (need as usize).min(buf.len() * 8)) };
        let list = parse_basic(bytes);
        // Własny proces musi być na liście - inaczej układ danych jest inny.
        if list.iter().any(|p| p.0 == std::process::id()) {
            return Some(list);
        }
        break;
    }
    MISSING.store(true, Ordering::Relaxed);
    None
}

/// Wpisy SYSTEM_BASICPROCESS_INFORMATION: przesunięcie następnego (u32 pod 0),
/// numer procesu (u64 pod 8), numer kolejny (u64 pod 24); nazwa pod 32.
fn parse_basic(mut data: &[u8]) -> Vec<(u32, u64)> {
    let mut out = Vec::new();
    while data.len() >= 48 {
        let u64_at = |i: usize| u64::from_le_bytes(data[i..i + 8].try_into().unwrap());
        out.push((u64_at(8) as u32, u64_at(24)));
        let next = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
        if next < 48 || next > data.len() {
            break;
        }
        data = &data[next..];
    }
    out
}

/// Pełne ścieżki uruchomionych procesów (w kolejności uruchomienia).
#[cfg(windows)]
pub fn process_list() -> Vec<(u32, String)> {
    // Ścieżki znanych procesów; `None` - proces chroniony. Nowe są pytane raz.
    type Paths = std::collections::HashMap<(u32, u64), Option<String>>;
    static PATHS: std::sync::Mutex<Option<Paths>> = std::sync::Mutex::new(None);
    let Some(list) = basic_list() else { return toolhelp_list() };
    let mut guard = PATHS.lock().unwrap_or_else(|e| e.into_inner());
    let mut old = guard.take().unwrap_or_default();
    let mut known = Paths::with_capacity(list.len());
    let mut out = Vec::with_capacity(list.len());
    for key in list.into_iter().filter(|p| p.0 > 4) {
        let path = old.remove(&key).unwrap_or_else(|| path_of(key.0));
        if let Some(p) = &path {
            out.push((key.0, p.clone()));
        }
        known.insert(key, path);
    }
    *guard = Some(known);
    out
}

/// `process_list` dla starszych wersji Windows: Toolhelp32.
#[cfg(windows)]
fn toolhelp_list() -> Vec<(u32, String)> {
    #[repr(C)]
    struct Entry {
        size: u32,
        usage: u32,
        pid: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        exe: [u16; 260],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        fn Process32FirstW(snap: isize, entry: *mut Entry) -> i32;
        fn Process32NextW(snap: isize, entry: *mut Entry) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn QueryFullProcessImageNameW(
            process: isize,
            flags: u32,
            name: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }
    const TH32CS_SNAPPROCESS: u32 = 0x2;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    // Ścieżki znanych procesów: (pid, nazwa pliku) -> pełna ścieżka albo
    // `None` (proces chroniony). Otwieranie każdego z ok. 300 procesów co 2 s
    // kosztowało więcej niż reszta wykrywania gry; nowe procesy są pytane raz.
    // Nazwa pliku w kluczu odróżnia ponownie użyty numer procesu.
    type Cache = std::collections::HashMap<(u32, Vec<u16>), Option<String>>;
    static CACHE: std::sync::Mutex<Option<Cache>> = std::sync::Mutex::new(None);
    let mut out = Vec::new();
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let old = guard.take().unwrap_or_default();
    let mut cache = Cache::with_capacity(old.len());
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == -1 || snap == 0 {
            *guard = Some(old);
            return out;
        }
        let mut e: Entry = std::mem::zeroed();
        e.size = std::mem::size_of::<Entry>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            if e.pid > 4 {
                let exe_len = e.exe.iter().position(|c| *c == 0).unwrap_or(e.exe.len());
                let key = (e.pid, e.exe[..exe_len].to_vec());
                let path = match old.get(&key) {
                    Some(p) => p.clone(),
                    None => {
                        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, e.pid);
                        let mut path = None;
                        if h != 0 {
                            let mut buf = [0u16; 1024];
                            let mut len = buf.len() as u32;
                            if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 {
                                path = Some(String::from_utf16_lossy(&buf[..len as usize]));
                            }
                            CloseHandle(h);
                        }
                        path
                    }
                };
                if let Some(p) = &path {
                    out.push((e.pid, p.clone()));
                }
                cache.insert(key, path);
            }
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    *guard = Some(cache);
    out
}

/// Pełne ścieżki uruchomionych procesów (w kolejności z Toolhelp32).
#[cfg(windows)]
pub fn process_paths() -> Vec<String> {
    process_list().into_iter().map(|(_, path)| path).collect()
}

/// Biblioteki grafiki 3D: gra wczytuje którąś z nich.
const GRAPHICS: [&str; 6] = ["d3d9.dll", "d3d10.dll", "d3d11.dll", "d3d12.dll", "vulkan-1.dll", "opengl32.dll"];

/// Biblioteki, których zwykłe programy okienkowe (przeglądarki, Electron,
/// Office) prawie nie wczytują - wystarczą bez okna na cały monitor.
const GAME_ONLY: [&str; 3] = ["d3d9.dll", "d3d12.dll", "vulkan-1.dll"];

/// Programy, które rysują przez Direct3D albo Vulkan, ale grami nie są
/// (przeglądarki, komunikatory, odtwarzacze, nagrywanie obrazu, launchery).
const NOT_GAMES: &[&str] = &[
    "chrome.exe", "msedge.exe", "firefox.exe", "opera.exe", "opera_gx.exe", "brave.exe", "vivaldi.exe", "iexplore.exe",
    "msedgewebview2.exe", "discord.exe", "slack.exe", "teams.exe", "ms-teams.exe", "zoom.exe", "telegram.exe", "whatsapp.exe",
    "spotify.exe", "vlc.exe", "mpc-hc64.exe", "mpc-be64.exe", "mpv.exe", "potplayermini64.exe", "obs64.exe", "code.exe",
    "steam.exe", "steamwebhelper.exe", "epicgameslauncher.exe", "galaxyclient.exe", "battle.net.exe", "eadesktop.exe",
    "tiktok live studio.exe", "mediasdk_server.exe", "nvidia app.exe", "nvcontainer.exe", "photoshop.exe", "blender.exe",
];

/// Czy proces z pierwszego planu wygląda na grę spoza bibliotek sklepów
/// (gra z płyty, mod z własnym plikiem .exe - np. Adanos Engine dla
/// Gothic 3): plik spoza folderu Windows, nie z listy zwykłych programów,
/// z wczytaną biblioteką grafiki 3D; dla Direct3D 10/11 i OpenGL, których
/// używa też wiele zwykłych programów, okno musi zakrywać cały monitor albo
/// proces musi mieć bibliotekę typową dla gier (`is_game_library`).
/// `modules` - ścieżki bibliotek procesu, `windows` - folder Windows.
pub fn looks_like_game(exe: &str, modules: &[String], covers_monitor: bool, windows: &str) -> bool {
    let exe = exe.to_lowercase().replace('/', "\\");
    let windows = format!("{}\\", windows.to_lowercase().replace('/', "\\").trim_end_matches('\\'));
    let file = exe.rsplit('\\').next().unwrap_or(&exe);
    if exe.starts_with(&windows) || NOT_GAMES.contains(&file) || crate::fps::is_system(file) || exe.contains("\\windowsapps\\microsoft.") {
        return false;
    }
    let loaded = |list: &[&str]| {
        modules.iter().any(|m| {
            let m = m.to_lowercase().replace('/', "\\");
            list.contains(&m.rsplit('\\').next().unwrap_or(&m))
        })
    };
    let hint = modules.iter().any(|m| {
        let m = m.to_lowercase().replace('/', "\\");
        is_game_library(m.rsplit('\\').next().unwrap_or(&m))
    });
    loaded(&GAME_ONLY) || ((covers_monitor || hint) && loaded(&GRAPHICS))
}

/// Biblioteka, którą wczytują gry, a zwykłe programy prawie nigdy: obsługa
/// pada (XInput, DirectInput) i skalowanie obrazu (DLSS/NGX, FSR, XeSS).
/// `file` - nazwa pliku małymi literami.
fn is_game_library(file: &str) -> bool {
    matches!(file, "xinput1_3.dll" | "xinput1_4.dll" | "xinput9_1_0.dll" | "dinput8.dll" | "nvngx.dll" | "_nvngx.dll")
        || file.starts_with("nvngx_dlss")
        || file.starts_with("libxess")
        || file.starts_with("amd_fidelityfx")
        || file.starts_with("ffx_fsr")
}

/// Okno na pierwszym planie: proces, tytuł i czy zakrywa cały monitor
/// bez paska tytułu (pełny ekran albo okno bez ramki).
#[cfg(windows)]
pub fn foreground() -> Option<(u32, String, bool)> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, GWL_STYLE, WS_CAPTION,
    };
    // SAFETY: zwykłe zapytania o okno; bufory należą do tej funkcji.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
        let title = String::from_utf16_lossy(&buf[..len.min(buf.len())]).trim().to_owned();
        let mut rect = RECT::default();
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        // Okno z paskiem tytułu (np. zmaksymalizowany program) nie jest
        // pełnym ekranem - gry na całym monitorze go nie mają.
        let caption = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        let covers = !caption
            && GetWindowRect(hwnd, &mut rect).is_ok()
            && GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
            && rect.left <= info.rcMonitor.left
            && rect.top <= info.rcMonitor.top
            && rect.right >= info.rcMonitor.right
            && rect.bottom >= info.rcMonitor.bottom;
        Some((pid, title, covers))
    }
}

#[cfg(not(windows))]
pub fn foreground() -> Option<(u32, String, bool)> {
    None
}

#[cfg(not(windows))]
pub fn process_list() -> Vec<(u32, String)> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn process_paths() -> Vec<String> {
    Vec::new()
}

/// Numery działających procesów - dużo tańsze niż `process_list`.
#[cfg(windows)]
pub fn pids() -> Vec<u32> {
    if let Some(list) = basic_list() {
        return list.into_iter().map(|p| p.0).collect();
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn K32EnumProcesses(ids: *mut u32, bytes: u32, needed: *mut u32) -> i32;
    }
    let mut ids = vec![0u32; 4096];
    let mut needed = 0u32;
    // SAFETY: bufor o podanym rozmiarze w bajtach.
    let ok = unsafe { K32EnumProcesses(ids.as_mut_ptr(), (ids.len() * 4) as u32, &mut needed) } != 0;
    ids.truncate(if ok { needed as usize / 4 } else { 0 });
    ids
}

#[cfg(not(windows))]
pub fn pids() -> Vec<u32> {
    Vec::new()
}

/// Pełna ścieżka procesu; `None` - proces chroniony albo już zamknięty.
#[cfg(windows)]
pub fn path_of(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: uchwyt zamykany przed powrotem, bufor o podanym rozmiarze.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
    }
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

#[cfg(not(windows))]
pub fn path_of(_: u32) -> Option<String> {
    None
}

/// Wątek obserwujący procesy.
pub struct Watcher {
    rules: Arc<Mutex<Vec<Rule>>>,
    active: Arc<Mutex<Option<Active>>>,
}

impl Watcher {
    pub fn start(rules: Vec<Rule>, wake: impl Fn() + Send + 'static) -> Self {
        let rules = Arc::new(Mutex::new(rules));
        let active = Arc::new(Mutex::new(None));
        let (r, a) = (rules.clone(), active.clone());
        crate::spawn("game-watch", move || loop {
            let current = {
                let rules = r.lock().map(|r| r.clone()).unwrap_or_default();
                if rules.is_empty() {
                    None
                } else {
                    find(&rules, &process_paths())
                }
            };
            let changed = {
                let mut a = a.lock().unwrap();
                let changed = *a != current;
                *a = current;
                changed
            };
            if changed {
                wake();
            }
            std::thread::sleep(Duration::from_secs(2));
        });
        Self { rules, active }
    }

    pub fn set_rules(&self, rules: Vec<Rule>) {
        if let Ok(mut r) = self.rules.lock() {
            *r = rules;
        }
    }

    pub fn active(&self) -> Option<Active> {
        self.active.lock().ok().and_then(|a| a.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{find, looks_like_game, matches, Rule};

    #[test]
    fn basic_entries() {
        let entry = |next: u32, pid: u64, seq: u64| {
            let mut e = vec![0u8; 64];
            e[..4].copy_from_slice(&next.to_le_bytes());
            e[8..16].copy_from_slice(&pid.to_le_bytes());
            e[24..32].copy_from_slice(&seq.to_le_bytes());
            e
        };
        let data = [entry(64, 4, 1), entry(64, 1234, 77), entry(0, 8, 90)].concat();
        assert_eq!(super::parse_basic(&data), vec![(4, 1), (1234, 77), (8, 90)]);
        // Ucięte dane i błędne przesunięcie kończą odczyt.
        assert_eq!(super::parse_basic(&data[..100]), vec![(4, 1)]);
        assert_eq!(super::parse_basic(&entry(7, 5, 5)), vec![(5, 5)]);
        assert!(super::parse_basic(&[0; 20]).is_empty());
    }

    /// Nowa i dotychczasowa lista procesów dają to samo; czas obu:
    /// `cargo test process_lists_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn process_lists_live() {
        let time = |name: &str, f: &dyn Fn() -> usize| {
            f();
            let t = std::time::Instant::now();
            let n = (0..50).map(|_| f()).last().unwrap();
            eprintln!("{name}: {n} procesów, {:.3} ms", t.elapsed().as_secs_f64() * 1000.0 / 50.0);
        };
        assert!(super::basic_list().is_some(), "brak skróconej listy w tej wersji Windows");
        time("Toolhelp32", &|| super::toolhelp_list().len());
        time("skrócona", &|| super::process_list().len());
        time("same numery", &|| super::pids().len());
        // Procesy mogą powstać między odczytami - wystarczy jedna zgodna próba.
        let same = (0..20).any(|_| {
            let (mut a, mut b) = (super::toolhelp_list(), super::process_list());
            a.sort();
            b.sort();
            a == b
        });
        assert!(same, "listy się różnią");
    }

    #[test]
    fn games_outside_store_libraries() {
        let win = r"C:\Windows";
        let dx12 = vec![r"C:\Windows\System32\d3d12.dll".to_owned(), r"C:\Windows\System32\dxgi.dll".to_owned()];
        let dx11 = vec![r"C:\Windows\System32\D3D11.dll".to_owned()];
        // Adanos Engine (Gothic 3): własny plik .exe w dowolnym folderze, Direct3D 12.
        assert!(looks_like_game(r"D:\Mody\Adanos\adanos.exe", &dx12, false, win));
        assert!(looks_like_game(r"D:\Mody\Adanos\adanos.exe", &dx12, true, win));
        // Direct3D 11 - tylko w oknie na cały monitor (używa go też wiele programów).
        assert!(!looks_like_game(r"D:\Gry\Stara\game.exe", &dx11, false, win));
        assert!(looks_like_game(r"D:\Gry\Stara\game.exe", &dx11, true, win));
        // Direct3D 11 w oknie z ramką: wystarczy pad albo biblioteka DLSS/FSR/XeSS.
        let dx11_dlss = vec![dx11[0].clone(), r"D:\Mody\Adanos\nvngx_dlss.dll".to_owned()];
        let dx11_pad = vec![dx11[0].clone(), r"C:\Windows\System32\XINPUT1_4.dll".to_owned()];
        assert!(looks_like_game(r"D:\Mody\Adanos\adanos.exe", &dx11_dlss, false, win));
        assert!(looks_like_game(r"D:\Gry\Stara\game.exe", &dx11_pad, false, win));
        assert!(!looks_like_game(r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe", &dx11_pad, false, win));
        // Bez grafiki 3D, programy Windows, przeglądarki i sam Tune Center - nie.
        assert!(!looks_like_game(r"D:\Gry\x.exe", &[], true, win));
        assert!(!looks_like_game(r"C:\Windows\System32\mspaint.exe", &dx12, true, win));
        assert!(!looks_like_game(r"C:\Program Files\Google\Chrome\Application\chrome.exe", &dx12, true, win));
        assert!(!looks_like_game(r"C:\Program Files\Tune Center\tunecenter.exe", &dx12, true, win));
    }

    /// Działające procesy, które OSD uznałoby za grę spoza sklepów (w oknie i
    /// na całym monitorze) - do sprawdzenia, czy zwykłe programy się nie łapią:
    /// `cargo test outside_games_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn outside_games_live() {
        let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
        eprintln!("foreground: {:?}", super::foreground());
        for (pid, exe) in super::process_list() {
            let Some(modules) = crate::hitch_apps::sys::modules(pid) else { continue };
            let (windowed, full) = (looks_like_game(&exe, &modules, false, &windows), looks_like_game(&exe, &modules, true, &windows));
            if windowed || full {
                eprintln!("{pid} {exe}: windowed {windowed}, full screen {full}");
            }
        }
    }

    #[test]
    fn folder_and_exe_rules() {
        assert!(matches(
            r"C:\Games\Last Epoch",
            r"C:\Games\Last Epoch\Last Epoch.exe"
        ));
        assert!(matches(
            r"c:\games\last epoch\",
            r"C:\Games\Last Epoch\sub\x.exe"
        ));
        assert!(!matches(
            r"C:\Games\Last Epoch",
            r"C:\Games\Last Epoch 2\x.exe"
        ));
        assert!(matches(r"D:\x\game.exe", r"d:\X\Game.exe"));
        assert!(!matches(r"D:\x\game.exe", r"D:\x\other.exe"));
        let rules = vec![
            Rule {
                path: r"C:\A".into(),
                name: "A".into(),
                profile: "Gaming".into(),
            },
            Rule {
                path: r"C:\B".into(),
                name: "B".into(),
                profile: "Cichy".into(),
            },
        ];
        let procs = vec![
            r"C:\A\a.exe".to_owned(),
            r"C:\Windows\x.exe".to_owned(),
            r"C:\B\b.exe".to_owned(),
        ];
        // Najnowszy proces (ostatni) wygrywa.
        assert_eq!(find(&rules, &procs).unwrap().name, "B");
        assert!(find(&rules, &procs[1..2]).is_none());
    }
}
