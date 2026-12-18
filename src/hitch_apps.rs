//! Programy znane z powodowania zacięć w grach - do testu FPS.
//!
//! Dwa rodzaje:
//! - **biblioteki w grze**: nakładki i przechwytywanie obrazu, które Steam,
//!   Discord, launchery, programy do nagrywania i sterowniki kart wczytują do
//!   procesu gry (często także wtedy, gdy nakładka jest wyłączona w ich
//!   ustawieniach) - siedzą na drodze każdej klatki. Program czyta listę
//!   bibliotek wczytanych przez grę (Toolhelp32), niczego w niej nie zmienia.
//! - **programy w tle**: RGB i peryferia, monitorowanie sprzętu, nagrywanie,
//!   launchery i ukryte aplikacje WWW. Programy RGB i monitorujące co chwilę
//!   czytają czujniki i sterują oświetleniem przez wolne magistrale (SMBus,
//!   kontroler płyty, sterownik karty) - pojedynczy odczyt potrafi zająć
//!   milisekundy i wstrzymać rdzeń, na którym działa gra. Średni FPS prawie
//!   się nie zmienia, rosną za to zacięcia i spada 1% low.
//!
//! Dodatkowo Steam w części uruchomień włącza dodatkowi Fossilize (warstwa
//! Vulkan zapisująca shadery) zapis użycia potoków w każdej klatce; poznać to
//! po zmiennej środowiskowej procesu gry.

use serde::{Deserialize, Serialize};

/// Rodzaj programu w tle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Group {
    /// Oświetlenie RGB i oprogramowanie peryferiów / płyty głównej.
    Rgb,
    /// Monitorowanie sprzętu (czujniki, OSD).
    Monitor,
    /// Nagrywanie, transmisja i nakładki.
    Capture,
    /// Launchery gier i ich przeglądarki.
    Launcher,
    /// Ukryte aplikacje WWW (WebView2, Widżety).
    Web,
    /// Kompilacja shaderów w tle (Steam).
    Shaders,
    /// Narzędzia producentów, "optymalizatory" pamięci, efekty dźwięku i
    /// zabezpieczenia działające w tle.
    Tools,
}

impl Group {
    pub fn label(self) -> &'static str {
        use crate::i18n::tr;
        match self {
            Self::Rgb => tr("RGB i peryferia", "RGB and peripherals"),
            Self::Monitor => tr("monitorowanie sprzętu", "hardware monitoring"),
            Self::Capture => tr("nagrywanie i nakładki", "recording and overlays"),
            Self::Launcher => tr("launcher", "launcher"),
            Self::Web => tr("ukryta aplikacja WWW", "hidden web app"),
            Self::Shaders => tr("kompilacja shaderów w tle", "background shader compilation"),
            Self::Tools => tr("narzędzia i zabezpieczenia w tle", "background tools and protection"),
        }
    }

    pub fn hint(self) -> &'static str {
        use crate::i18n::tr;
        match self {
            Self::Rgb => tr(
                "Programy RGB i peryferiów co chwilę czytają czujniki i sterują oświetleniem przez wolne magistrale (SMBus, kontroler płyty głównej, sterownik karty). Pojedynczy odczyt potrafi zająć milisekundy i wstrzymać rdzeń gry - średni FPS się nie zmienia, rosną zacięcia. Zamknij program na czas gry albo wyłącz jego autostart (oświetlenie zwykle zostaje ustawione); oświetlenie RAM i wentylatory obsłuży też Tune Center.",
                "RGB and peripheral apps keep reading sensors and driving lighting over slow buses (SMBus, the motherboard's controller, the graphics driver). A single read can take milliseconds and stall the game's core - average FPS stays the same, hitches go up. Close the app while playing or turn off its autostart (the lighting usually stays set); Tune Center can also handle RAM lighting and fans.",
            ),
            Self::Monitor => tr(
                "Programy monitorujące czytają czujniki procesora, płyty i karty kilka razy na sekundę; odczyt mocy karty i kontrolera płyty bywa wolny. Wyłącz w nich niepotrzebne czujniki albo wydłuż odstęp odczytu.",
                "Monitoring apps read processor, motherboard and graphics card sensors several times a second; reading graphics card power and the motherboard controller can be slow. Turn off sensors you don't need in them or read less often.",
            ),
            Self::Capture => tr(
                "Nagrywanie w tle, transmisja i nakładki przechwytują każdą klatkę albo wstrzykują się do gry. Wyłącz nagrywanie w tle (Instant Replay, ShadowPlay, ReLive) i nakładki, których nie używasz.",
                "Background recording, streaming and overlays capture every frame or inject into the game. Turn off background recording (Instant Replay, ShadowPlay, ReLive) and overlays you don't use.",
            ),
            Self::Launcher => tr(
                "Launcher pracujący w tle (pobieranie, aktualizacje, wbudowana przeglądarka z akceleracją karty). Zamknij launchery innych sklepów niż ten, z którego uruchomiono grę, i wstrzymaj pobieranie.",
                "A launcher working in the background (downloads, updates, a built-in browser using the graphics card). Close launchers of stores other than the one the game was started from and pause downloads.",
            ),
            Self::Web => tr(
                "Ukryte aplikacje WWW (Microsoft Edge WebView2 - Widżety, wyszukiwanie, Copilot, aplikacja Xbox) mają własny proces karty graficznej i pracują obok gry. Wyłącz Widżety i aplikacje, które je uruchamiają.",
                "Hidden web apps (Microsoft Edge WebView2 - Widgets, Search, Copilot, the Xbox app) have their own graphics card process and keep working next to the game. Turn off Widgets and the apps that start them.",
            ),
            Self::Tools => tr(
                "Narzędzia producentów (Dell SupportAssist), efekty dźwięku (Nahimic), anti-cheaty działające stale (Tencent ACE) i \"przyspieszacze\" pamięci (Microsoft PC Manager) pracują w tle co kilka minut; użytkownicy potwierdzili testami, że po ich wyłączeniu zacięcia znikają. Wyłącz ich usługi na czas gry albo odinstaluj, jeśli ich nie potrzebujesz.",
                "Vendor tools (Dell SupportAssist), audio effects (Nahimic), always-on anti-cheats (Tencent ACE) and memory \"boosters\" (Microsoft PC Manager) work in the background every few minutes; users confirmed with tests that the hitches stop once they are off. Turn their services off while playing or uninstall them if you don't need them.",
            ),
            Self::Shaders => tr(
                "Steam kompiluje w tle shadery pobrane dla gier (fossilize_replay). W trakcie gry zabiera rdzenie procesora - poczekaj, aż skończy, albo wyłącz w Steam „Zezwól na przetwarzanie shaderów Vulkan w tle” (Ustawienia > Pobieranie).",
                "Steam is compiling downloaded shaders for games in the background (fossilize_replay). While you play it takes processor cores - wait until it finishes or turn off \"Allow background processing of Vulkan shaders\" in Steam (Settings > Downloads).",
            ),
        }
    }
}

/// Program w tle z katalogu: nazwa produktu i rodzaj.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Known {
    pub product: &'static str,
    pub group: Group,
}

/// Procesy w tle: nazwa pliku (małymi literami), produkt, rodzaj.
const BACKGROUND: &[(&str, &str, Group)] = &[
    // RGB, peryferia, oprogramowanie płyt głównych.
    ("icue.exe", "Corsair iCUE", Group::Rgb),
    ("corsair.service.exe", "Corsair iCUE", Group::Rgb),
    ("icuedevicepluginhost.exe", "Corsair iCUE", Group::Rgb),
    ("armourycrate.exe", "ASUS Armoury Crate", Group::Rgb),
    ("armourycrate.service.exe", "ASUS Armoury Crate", Group::Rgb),
    ("lightingservice.exe", "ASUS Aura", Group::Rgb),
    ("lghub.exe", "Logitech G HUB", Group::Rgb),
    ("lghub_agent.exe", "Logitech G HUB", Group::Rgb),
    ("lghub_system_tray.exe", "Logitech G HUB", Group::Rgb),
    ("razer synapse 3.exe", "Razer Synapse", Group::Rgb),
    ("razer synapse service.exe", "Razer Synapse", Group::Rgb),
    ("razercentralservice.exe", "Razer Synapse", Group::Rgb),
    ("razercortex.exe", "Razer Cortex", Group::Rgb),
    ("steelseriesgg.exe", "SteelSeries GG", Group::Rgb),
    ("steelseriesggez.exe", "SteelSeries GG", Group::Rgb),
    ("steelseriesengine.exe", "SteelSeries GG", Group::Rgb),
    ("steelseriesprism.exe", "SteelSeries GG", Group::Rgb),
    ("nzxt cam.exe", "NZXT CAM", Group::Rgb),
    ("signalrgb.exe", "SignalRGB", Group::Rgb),
    ("signalrgblauncher.exe", "SignalRGB", Group::Rgb),
    ("openrgb.exe", "OpenRGB", Group::Rgb),
    ("msi.centralserver.exe", "MSI Center", Group::Rgb),
    ("msi center.exe", "MSI Center", Group::Rgb),
    ("ledkeeper2.exe", "MSI Mystic Light", Group::Rgb),
    ("mysticlight.exe", "MSI Mystic Light", Group::Rgb),
    ("gcc.exe", "GIGABYTE Control Center", Group::Rgb),
    ("rgbfusion.exe", "GIGABYTE RGB Fusion", Group::Rgb),
    ("asrpolychromergb.exe", "ASRock Polychrome", Group::Rgb),
    ("wallpaper32.exe", "Wallpaper Engine", Group::Rgb),
    ("wallpaper64.exe", "Wallpaper Engine", Group::Rgb),
    // Monitorowanie sprzętu.
    ("hwinfo64.exe", "HWiNFO", Group::Monitor),
    ("hwinfo32.exe", "HWiNFO", Group::Monitor),
    ("aida64.exe", "AIDA64", Group::Monitor),
    ("msiafterburner.exe", "MSI Afterburner", Group::Monitor),
    ("rtss.exe", "RivaTuner (RTSS)", Group::Monitor),
    ("rtsshooksloader64.exe", "RivaTuner (RTSS)", Group::Monitor),
    ("amd ryzen master.exe", "AMD Ryzen Master", Group::Monitor),
    ("librehardwaremonitor.exe", "LibreHardwareMonitor", Group::Monitor),
    ("openhardwaremonitor.exe", "OpenHardwareMonitor", Group::Monitor),
    ("fancontrol.exe", "FanControl", Group::Monitor),
    // Nagrywanie, transmisja, nakładki.
    ("nvidia overlay.exe", "NVIDIA Overlay", Group::Capture),
    ("nvsphelper64.exe", "NVIDIA ShadowPlay", Group::Capture),
    ("radeonsoftware.exe", "AMD Software", Group::Capture),
    ("amdrsserv.exe", "AMD Software", Group::Capture),
    ("amdrssrcext.exe", "AMD ReLive", Group::Capture),
    ("obs64.exe", "OBS Studio", Group::Capture),
    // Xbox Game Bar: nagrywanie w tle (Microsoft: może obniżać wydajność gry).
    ("bcastdvr.exe", "Xbox Game Bar - nagrywanie w tle", Group::Capture),
    ("nvcontainer.exe", "NVIDIA Container", Group::Capture),
    // Potwierdzone testami A/B na forach: Dell SupportAssist, Nahimic, Tencent ACE,
    // Microsoft PC Manager ("przyspieszanie" pamięci = zabieranie jej programom).
    ("supportassistagent.exe", "Dell SupportAssist", Group::Tools),
    ("dell.techhub.exe", "Dell SupportAssist", Group::Tools),
    ("nahimicsvc64.exe", "Nahimic", Group::Tools),
    ("nahimicsvc32.exe", "Nahimic", Group::Tools),
    ("sguard64.exe", "Tencent ACE (anti-cheat)", Group::Tools),
    ("sguardsvc64.exe", "Tencent ACE (anti-cheat)", Group::Tools),
    ("mspcmanager.exe", "Microsoft PC Manager", Group::Tools),
    ("mspcmanagerservice.exe", "Microsoft PC Manager", Group::Tools),
    ("obs32.exe", "OBS Studio", Group::Capture),
    ("streamlabs obs.exe", "Streamlabs", Group::Capture),
    ("tiktok live studio.exe", "TikTok LIVE Studio", Group::Capture),
    ("mediasdk_server.exe", "TikTok LIVE Studio", Group::Capture),
    ("medal.exe", "Medal", Group::Capture),
    ("overwolf.exe", "Overwolf", Group::Capture),
    ("overwolfbrowser.exe", "Overwolf", Group::Capture),
    ("gameoverlayui.exe", "Steam Overlay", Group::Capture),
    ("discord.exe", "Discord", Group::Capture),
    ("discordcanary.exe", "Discord", Group::Capture),
    ("discordptb.exe", "Discord", Group::Capture),
    // Launchery i ich przeglądarki.
    ("steamwebhelper.exe", "Steam", Group::Launcher),
    ("epicgameslauncher.exe", "Epic Games Launcher", Group::Launcher),
    ("epicwebhelper.exe", "Epic Games Launcher", Group::Launcher),
    ("eadesktop.exe", "EA app", Group::Launcher),
    ("eabackgroundservice.exe", "EA app", Group::Launcher),
    ("origin.exe", "Origin", Group::Launcher),
    ("upc.exe", "Ubisoft Connect", Group::Launcher),
    ("uplaywebcore.exe", "Ubisoft Connect", Group::Launcher),
    ("galaxyclient.exe", "GOG Galaxy", Group::Launcher),
    ("battle.net.exe", "Battle.net", Group::Launcher),
    ("riotclientservices.exe", "Riot Client", Group::Launcher),
    ("xboxpcapp.exe", "Xbox", Group::Launcher),
    ("xboxpcappft.exe", "Xbox", Group::Launcher),
    // Ukryte aplikacje WWW.
    ("msedgewebview2.exe", "Microsoft Edge WebView2", Group::Web),
    ("widgetboard.exe", "Windows Widgets", Group::Web),
    ("microsoftstartfeedprovider.exe", "Windows Widgets", Group::Web),
    // Kompilacja shaderów Steam.
    ("fossilize_replay64.exe", "Steam fossilize_replay", Group::Shaders),
    ("fossilize_replay.exe", "Steam fossilize_replay", Group::Shaders),
    ("fossilize-replay64.exe", "Steam fossilize_replay", Group::Shaders),
    ("fossilize-replay.exe", "Steam fossilize_replay", Group::Shaders),
];

/// Program w tle o tej nazwie pliku (wielkość liter bez znaczenia).
pub fn background(exe: &str) -> Option<Known> {
    let name = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_ascii_lowercase();
    BACKGROUND.iter().find(|(file, ..)| *file == name).map(|(_, product, group)| Known { product, group: *group })
}

/// Rodzaj programu w tle po nazwie produktu z katalogu.
pub fn group_of(product: &str) -> Option<Group> {
    BACKGROUND.iter().find(|(_, p, _)| *p == product).map(|(.., group)| *group)
}

/// Biblioteki wczytywane do gier: nazwa pliku (małymi literami), produkt.
const HOOKS: &[(&str, &str)] = &[
    ("gameoverlayrenderer.dll", "Steam Overlay"),
    ("gameoverlayrenderer64.dll", "Steam Overlay"),
    ("steamoverlayvulkanlayer.dll", "Steam Overlay"),
    ("steamoverlayvulkanlayer64.dll", "Steam Overlay"),
    ("steamfossilizevulkanlayer.dll", "Steam Fossilize"),
    ("steamfossilizevulkanlayer64.dll", "Steam Fossilize"),
    ("discordhook.dll", "Discord"),
    ("discordhook32.dll", "Discord"),
    ("discordhook64.dll", "Discord"),
    ("discordoverlay.dll", "Discord"),
    ("igo32.dll", "EA app / Origin"),
    ("igo64.dll", "EA app / Origin"),
    ("eosovh-win32-shipping.dll", "Epic Online Services"),
    ("eosovh-win64-shipping.dll", "Epic Online Services"),
    ("galaxyoverlay.dll", "GOG Galaxy"),
    ("overlayinjector.dll", "GOG Galaxy"),
    ("owclient.dll", "Overwolf"),
    ("owexplorer.dll", "Overwolf"),
    ("owutils.dll", "Overwolf"),
    ("ow-graphics-hook.dll", "Overwolf"),
    ("ow-graphics-hook32.dll", "Overwolf"),
    ("ow-graphics-hook64.dll", "Overwolf"),
    ("ow-graphics-vulkan.dll", "Overwolf"),
    ("ow-vulkan-overlay32.dll", "Overwolf"),
    ("ow-vulkan-overlay64.dll", "Overwolf"),
    ("ow-obs-vulkan32.dll", "Overwolf"),
    ("ow-obs-vulkan64.dll", "Overwolf"),
    ("graphics-hook32.dll", "OBS Studio"),
    ("graphics-hook64.dll", "OBS Studio"),
    ("obs-vulkan32.dll", "OBS Studio"),
    ("obs-vulkan64.dll", "OBS Studio"),
    ("rtsshooks.dll", "RivaTuner (RTSS)"),
    ("rtsshooks64.dll", "RivaTuner (RTSS)"),
    ("rtssvklayer32.dll", "RivaTuner (RTSS)"),
    ("rtssvklayer64.dll", "RivaTuner (RTSS)"),
    ("nvspcap.dll", "NVIDIA Capture"),
    ("nvspcap64.dll", "NVIDIA Capture"),
    ("amddvr64.dll", "AMD ReLive"),
    ("amdihk32.dll", "AMD Software"),
    ("amdihk64.dll", "AMD Software"),
    ("k_fps.dll", "k_fps"),
    ("k_fps64.dll", "k_fps"),
    ("dualsensewirelesscontroller.dll", "DualSense"),
    ("ps5controller.dll", "DualSense"),
];

/// Biblioteki nakładki GOG Galaxy mają wiele wariantów nazwy (32/64 bity,
/// wersja z dziennikiem) - wystarczy początek nazwy.
const HOOK_PREFIXES: &[(&str, &str)] = &[
    ("overlay_mediator_", "GOG Galaxy"),
    ("swhx_injection_helper_", "GOG Galaxy"),
    ("proxyvulkan_", "GOG Galaxy"),
];

/// Nakładka Ubisoft Connect nazywa się ogólnie (`overlay64.dll`), więc
/// liczy się tylko z folderu Ubisoft.
const UBISOFT_HOOKS: &[&str] = &["overlay.dll", "overlay32.dll", "overlay64.dll"];

/// Nakładka albo przechwytywanie obrazu wczytane do gry: produkt, gdy
/// biblioteka (`path` - pełna ścieżka albo sama nazwa pliku) jest w katalogu.
pub fn hook(path: &str) -> Option<&'static str> {
    let lower = path.to_ascii_lowercase();
    let file = lower.rsplit(['\\', '/']).next().unwrap_or(&lower);
    if let Some((_, product)) = HOOKS.iter().find(|(name, _)| *name == file) {
        return Some(product);
    }
    if let Some((_, product)) = HOOK_PREFIXES.iter().find(|(prefix, _)| file.starts_with(prefix) && file.ends_with(".dll")) {
        return Some(product);
    }
    (UBISOFT_HOOKS.contains(&file) && lower.contains("ubisoft")).then_some("Ubisoft Connect")
}

/// Biblioteka wczytana do gry: produkt i nazwa pliku.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Hook {
    pub product: String,
    pub file: String,
}

/// Nakładki z listy bibliotek gry (pełne ścieżki), bez powtórzeń i posortowane.
pub fn hooks_in(modules: &[String]) -> Vec<Hook> {
    let mut out: Vec<Hook> = modules
        .iter()
        .filter_map(|path| {
            let product = hook(path)?;
            let file = path.rsplit(['\\', '/']).next().unwrap_or(path).to_owned();
            Some(Hook { product: product.to_owned(), file })
        })
        .collect();
    let mut seen = std::collections::HashSet::new();
    out.retain(|h| seen.insert(h.file.to_ascii_lowercase()));
    out.sort();
    out
}

/// Czy Steam włączył grze zapis użycia potoków w każdej klatce (warstwa
/// Fossilize wywoływana przy każdym `vkCmdBindPipeline`). `env` - zmienne
/// środowiskowe procesu gry w postaci `NAZWA=wartość`.
pub fn fossilize_per_frame(env: &[String]) -> bool {
    env.iter().any(|v| {
        v.split_once('=').is_some_and(|(name, value)| {
            name.eq_ignore_ascii_case("STEAM_FOSSILIZE_PIPELINE_USE_DUMP_PATH") && !value.trim().is_empty()
        })
    })
}

/// Czy `path` leży w folderze `dir` (wielkość liter i ukośniki bez znaczenia).
fn inside(path: &str, dir: &str) -> bool {
    let norm = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
    let (path, dir) = (norm(path), norm(dir));
    !dir.is_empty() && path.len() > dir.len() && path.starts_with(&dir) && path.as_bytes()[dir.len()] == b'\\'
}

/// Obce biblioteki gry do sprawdzenia podpisu: spoza folderu gry
/// (`game_dir`) i folderu Windows (`windows_dir`), z pominięciem nakładek
/// z katalogu (te są pokazywane osobno). Bez powtórzeń, w kolejności z listy.
pub fn foreign(modules: &[String], game_dir: &str, windows_dir: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for path in modules {
        let lower = path.to_ascii_lowercase();
        if !lower.ends_with(".dll") || hook(path).is_some() || inside(path, game_dir) || inside(path, windows_dir) {
            continue;
        }
        if !out.iter().any(|p| p.eq_ignore_ascii_case(path)) {
            out.push(path.clone());
        }
    }
    out
}

/// Odczyt bibliotek i środowiska działającego procesu (tylko odczyt).
#[cfg(windows)]
pub mod sys {
    use std::ffi::c_void;

    const TH32CS_SNAPMODULE: u32 = 0x8;
    const TH32CS_SNAPMODULE32: u32 = 0x10;
    const ERROR_BAD_LENGTH: u32 = 24;
    const PROCESS_QUERY_INFORMATION: u32 = 0x400;
    const PROCESS_VM_READ: u32 = 0x10;
    const MAX_PATH: usize = 260;

    #[repr(C)]
    struct ModuleEntry {
        size: u32,
        module_id: u32,
        pid: u32,
        glbl_count: u32,
        proc_count: u32,
        base: *mut u8,
        base_size: u32,
        handle: *mut c_void,
        name: [u16; 256],
        path: [u16; MAX_PATH],
    }

    #[repr(C)]
    #[derive(Default)]
    struct BasicInformation {
        exit_status: isize,
        peb: usize,
        affinity: usize,
        priority: isize,
        pid: usize,
        parent: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        fn Module32FirstW(snap: isize, entry: *mut ModuleEntry) -> i32;
        fn Module32NextW(snap: isize, entry: *mut ModuleEntry) -> i32;
        fn CloseHandle(handle: isize) -> i32;
        fn GetLastError() -> u32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn ReadProcessMemory(process: isize, address: *const c_void, buffer: *mut c_void, size: usize, read: *mut usize) -> i32;
        fn IsWow64Process(process: isize, wow64: *mut i32) -> i32;
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(process: isize, class: u32, info: *mut c_void, len: u32, returned: *mut u32) -> i32;
    }

    fn text(chars: &[u16]) -> String {
        let end = chars.iter().position(|c| *c == 0).unwrap_or(chars.len());
        String::from_utf16_lossy(&chars[..end])
    }

    /// Pełne ścieżki bibliotek wczytanych przez proces. `None`: lista jest
    /// niedostępna - zwykle gra chroniona przez anty-cheat albo proces już
    /// się zakończył.
    pub fn modules(pid: u32) -> Option<Vec<String>> {
        unsafe {
            // Gdy proces właśnie wczytuje biblioteki, Windows prosi o ponowienie.
            let mut snap = -1isize;
            for _ in 0..5 {
                snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid);
                if snap != -1 || GetLastError() != ERROR_BAD_LENGTH {
                    break;
                }
            }
            if snap == -1 || snap == 0 {
                return None;
            }
            let mut out = Vec::new();
            let mut entry: ModuleEntry = std::mem::zeroed();
            entry.size = size_of::<ModuleEntry>() as u32;
            let mut ok = Module32FirstW(snap, &mut entry) != 0;
            while ok && out.len() < 4096 {
                out.push(text(&entry.path));
                ok = Module32NextW(snap, &mut entry) != 0;
            }
            CloseHandle(snap);
            (!out.is_empty()).then_some(out)
        }
    }

    fn read<T: Copy>(process: isize, address: usize) -> Option<T> {
        let mut value = std::mem::MaybeUninit::<T>::uninit();
        let mut got = 0usize;
        let ok = unsafe { ReadProcessMemory(process, address as *const c_void, value.as_mut_ptr().cast(), size_of::<T>(), &mut got) };
        (ok != 0 && got == size_of::<T>()).then(|| unsafe { value.assume_init() })
    }

    /// Zmienne środowiskowe 64-bitowego procesu (`NAZWA=wartość`). `None`,
    /// gdy procesu nie da się odczytać (anty-cheat, proces 32-bitowy).
    pub fn environment(pid: u32) -> Option<Vec<String>> {
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid);
            if process == 0 {
                return None;
            }
            let result = (|| {
                let mut wow64 = 0i32;
                if IsWow64Process(process, &mut wow64) == 0 || wow64 != 0 {
                    return None;
                }
                let mut info = BasicInformation::default();
                let status = NtQueryInformationProcess(process, 0, (&mut info as *mut BasicInformation).cast(), size_of::<BasicInformation>() as u32, std::ptr::null_mut());
                if status < 0 || info.peb == 0 {
                    return None;
                }
                // PEB: ProcessParameters pod 0x20; w nich Environment (0x80)
                // i EnvironmentSize (0x3F0, Windows 10 i nowsze).
                let params: usize = read(process, info.peb + 0x20)?;
                let env: usize = read(process, params + 0x80)?;
                let size: usize = read(process, params + 0x3F0)?;
                let size = size.min(1 << 20) & !1;
                if env == 0 || size == 0 {
                    return None;
                }
                let mut bytes = vec![0u8; size];
                let mut got = 0usize;
                if ReadProcessMemory(process, env as *const c_void, bytes.as_mut_ptr().cast(), size, &mut got) == 0 {
                    return None;
                }
                let units: Vec<u16> = bytes[..got & !1].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                Some(
                    units
                        .split(|c| *c == 0)
                        .take_while(|v| !v.is_empty())
                        .map(String::from_utf16_lossy)
                        .collect(),
                )
            })();
            CloseHandle(process);
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_programs() {
        assert_eq!(background("iCUE.exe"), Some(Known { product: "Corsair iCUE", group: Group::Rgb }));
        assert_eq!(background(r"C:\Program Files\HWiNFO64\HWiNFO64.EXE").map(|k| k.group), Some(Group::Monitor));
        assert_eq!(background("msedgewebview2.exe").map(|k| k.group), Some(Group::Web));
        assert_eq!(background("fossilize_replay64.exe").map(|k| k.group), Some(Group::Shaders));
        assert_eq!(background("game.exe"), None);
        assert_eq!(background("tunecenter.exe"), None);
        // Każdy wpis katalogu: małe litery, jeden raz.
        let mut names: Vec<&str> = BACKGROUND.iter().map(|(n, ..)| *n).collect();
        assert!(names.iter().all(|n| *n == n.to_ascii_lowercase() && n.ends_with(".exe")));
        names.sort();
        names.dedup();
        assert_eq!(names.len(), BACKGROUND.len());
    }

    #[test]
    fn game_hooks() {
        assert_eq!(hook(r"C:\Program Files (x86)\Steam\GameOverlayRenderer64.dll"), Some("Steam Overlay"));
        assert_eq!(hook("DiscordHook64.dll"), Some("Discord"));
        assert_eq!(hook(r"C:\ProgramData\GOG.com\Galaxy\redists\overlay\overlay_mediator_x64_Release.dll"), Some("GOG Galaxy"));
        assert_eq!(hook(r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\overlay64.dll"), Some("Ubisoft Connect"));
        // Ogólna nazwa poza folderem Ubisoft to nie jego nakładka.
        assert_eq!(hook(r"D:\Games\Some\overlay64.dll"), None);
        assert_eq!(hook(r"C:\Windows\System32\nvspcap64.dll"), Some("NVIDIA Capture"));
        assert_eq!(hook(r"C:\Windows\System32\d3d12.dll"), None);
        assert!(HOOKS.iter().all(|(n, _)| *n == n.to_ascii_lowercase()));

        let found = hooks_in(&[
            r"C:\Games\x\game.exe".into(),
            r"C:\Program Files (x86)\Steam\GameOverlayRenderer64.dll".into(),
            r"C:\Windows\System32\nvspcap64.dll".into(),
            r"C:\Program Files (x86)\Steam\gameoverlayrenderer64.DLL".into(),
        ]);
        assert_eq!(
            found,
            vec![
                Hook { product: "NVIDIA Capture".into(), file: "nvspcap64.dll".into() },
                Hook { product: "Steam Overlay".into(), file: "GameOverlayRenderer64.dll".into() },
            ]
        );
    }

    #[test]
    fn foreign_libraries() {
        let modules: Vec<String> = [
            r"D:\Games\Game\Binaries\Win64\Game-Win64-Shipping.exe",
            r"D:\Games\Game\Binaries\Win64\dxgi.dll",
            r"D:\Games\Game\Engine\Binaries\ThirdParty\x.dll",
            r"C:\WINDOWS\System32\ntdll.dll",
            r"C:\Windows\System32\DriverStore\FileRepository\nv\nvwgf2umx.dll",
            r"C:\Program Files (x86)\Steam\GameOverlayRenderer64.dll",
            r"C:\Program Files\Some Tool\hook64.dll",
            r"C:\Program Files\Some Tool\HOOK64.dll",
            r"C:\Windows2\other.dll",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            foreign(&modules, r"D:\Games\Game\", r"C:\Windows"),
            vec![r"C:\Program Files\Some Tool\hook64.dll".to_string(), r"C:\Windows2\other.dll".to_string()]
        );
        // Bez znanego folderu gry wszystko spoza Windows jest obce.
        assert_eq!(foreign(&modules, "", r"C:\Windows").len(), 4);
        assert!(inside(r"c:/windows/system32/x.dll", r"C:\Windows"));
        assert!(!inside(r"C:\Windows", r"C:\Windows"));
    }

    #[test]
    fn fossilize_mode() {
        let env = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(fossilize_per_frame(&env(&["PATH=C:\\x", "STEAM_FOSSILIZE_PIPELINE_USE_DUMP_PATH=C:\\steam\\dump"])));
        assert!(!fossilize_per_frame(&env(&["STEAM_FOSSILIZE_PIPELINE_USE_DUMP_PATH="])));
        assert!(!fossilize_per_frame(&env(&["STEAM_FOSSILIZE_DUMP_PATH=C:\\x", "Path=y"])));
        assert!(!fossilize_per_frame(&[]));
    }

    /// Biblioteki i środowisko tego procesu testowego:
    /// `cargo test hitch_apps_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn hitch_apps_live() {
        let pid = std::process::id();
        let modules = sys::modules(pid).expect("own modules");
        assert!(modules.iter().any(|m| m.to_ascii_lowercase().ends_with("ntdll.dll")));
        let env = sys::environment(pid).expect("own environment");
        assert!(env.iter().any(|v| v.to_ascii_uppercase().starts_with("PATH=")));
        eprintln!("{} modules, {} variables", modules.len(), env.len());
    }
}
