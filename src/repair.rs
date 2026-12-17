//! Naprawa po programach do "optymalizacji": wykrywa ustawienia Windows
//! zmienione przez popularne paczki poprawek, które według dokumentacji
//! Microsoftu szkodzą, nic nie robią albo służą tylko do debugowania, i
//! przywraca im wartości domyślne. Poprzednie wartości trafiają do pliku
//! `repair-backup.json` obok programu.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};

use crate::i18n::tr;
use crate::theme::{accent, muted, warn};

/// Ustawienie odbiegające od domyślnego.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub key: &'static str,
    pub name: String,
    /// Wartość znaleziona w systemie.
    pub current: String,
    /// Co zrobi naprawa.
    pub default: String,
    pub why: &'static str,
    /// Naprawa działa po restarcie komputera.
    pub restart: bool,
    /// Klucz i wartość rejestru do usunięcia (gry spowolnione przez Windows).
    pub target: Option<(String, String)>,
}

/// Opcje rozruchu (BCD) opisane przez Microsoft jako służące do debugowania
/// albo wyłączające ochronę rozruchu.
pub const BCD_OPTIONS: [&str; 8] =
    ["useplatformclock", "useplatformtick", "disabledynamictick", "tscsyncpolicy", "usephysicaldestination", "uselegacyapicmode", "x2apicpolicy", "disableelamdrivers"];

/// Czy bajty `MitigationOptions` wyłączają zabezpieczenia: każde ustawienie to
/// 4 bity, a 2 znaczy „zawsze wyłączone”. Windows sam nie wyłącza kilku naraz.
pub fn mitigations_off(bytes: &[u8]) -> bool {
    bytes.iter().flat_map(|b| [b & 15, b >> 4]).filter(|n| *n == 2).count() >= 4
}

/// Liczba z bajtów wartości DWORD albo QWORD.
pub fn number(bytes: &[u8]) -> Option<u32> {
    match bytes.len() {
        4 => Some(u32::from_le_bytes(bytes.try_into().ok()?)),
        8 => Some(u64::from_le_bytes(bytes.try_into().ok()?).try_into().unwrap_or(u32::MAX)),
        _ => None,
    }
}

/// Czy opis bazy zgodności Windows to Fault Tolerant Heap.
pub fn is_fth(description: &str) -> bool {
    description.to_ascii_lowercase().replace([' ', '-', '_'], "").contains("faulttolerantheap")
}

/// Opcje z `BCD_OPTIONS` obecne w wyniku `bcdedit /enum {current}`, z
/// wartościami. Nazwy opcji nie są tłumaczone przez Windows.
pub fn bcd_values(output: &str) -> Vec<(&'static str, String)> {
    let mut found = Vec::new();
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else { continue };
        if let Some(option) = BCD_OPTIONS.iter().find(|o| o.eq_ignore_ascii_case(name)) {
            found.push((*option, parts.collect::<Vec<_>>().join(" ")));
        }
    }
    found
}

fn bcd_why(option: &str) -> &'static str {
    match option {
        "useplatformclock" => tr(
            "Wymusza zegar HPET jako licznik czasu systemu. Microsoft opisuje tę opcję jako służącą tylko do debugowania; wymuszony HPET spowalnia odczyt czasu.",
            "Forces the HPET clock as the system time counter. Microsoft describes this option as for debugging only; a forced HPET slows down reading the time.",
        ),
        "useplatformtick" => tr(
            "Wymusza zegar platformy jako źródło taktu systemu. Opcja tylko do debugowania według Microsoftu.",
            "Forces the platform clock as the system tick source. A debugging-only option according to Microsoft.",
        ),
        "disabledynamictick" => tr(
            "Wyłącza usypianie taktu zegara w bezczynności. Opcja tylko do debugowania według Microsoftu; nie ma pomiarów korzyści, a procesor rzadziej wchodzi w stany oszczędzania.",
            "Turns off stopping the clock tick when idle. A debugging-only option according to Microsoft; there are no measurements of a benefit, and the processor enters power saving states less often.",
        ),
        "usephysicaldestination" | "uselegacyapicmode" | "x2apicpolicy" => tr(
            "Zmienia sposób wysyłania przerwań do rdzeni. Microsoft opisuje tę opcję jako służącą tylko do debugowania; przestarzały tryb wydłuża obsługę przerwań.",
            "Changes how interrupts are sent to the cores. Microsoft describes this option as for debugging only; the legacy mode makes interrupt handling slower.",
        ),
        "disableelamdrivers" => tr(
            "Wyłącza sprawdzanie sterowników przy starcie systemu. Na szybkość gier nie ma wpływu, a pozwala złośliwym sterownikom uruchomić się przed antywirusem.",
            "Turns off driver checking at system start. It has no effect on game speed and lets malicious drivers start before the antivirus.",
        ),
        _ => tr(
            "Zmienia sposób synchronizacji licznika TSC między rdzeniami. Opcja tylko do debugowania według Microsoftu.",
            "Changes how the TSC counter is synchronised between cores. A debugging-only option according to Microsoft.",
        ),
    }
}

/// Czy wartość Win32PrioritySeparation pochodzi z cudzej paczki poprawek:
/// inna niż domyślna Windows (2) i niż ustawiane przez ten program (0x28,
/// w starszych wersjach 0x26).
pub fn odd_priority(value: u32) -> bool {
    !matches!(value, 2 | 0x26 | 0x28)
}

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::game_overrides as go;
    use crate::tune::reg::{self, HKCU, HKLM};

    const MULTIMEDIA: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
    const PRIORITY: &str = r"SYSTEM\CurrentControlSet\Control\PriorityControl";
    const MEMORY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
    const TCPIP6: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters";
    const KERNEL: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel";
    const CI_CONFIG: &str = r"SYSTEM\CurrentControlSet\Control\CI\Config";
    const GRAPHICS: &str = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
    const SCHEDULER: &str = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers\Scheduler";
    const CONTROL: &str = r"SYSTEM\CurrentControlSet\Control";
    const MOUSE: &str = r"SYSTEM\CurrentControlSet\Services\mouclass\Parameters";
    const KEYBOARD: &str = r"SYSTEM\CurrentControlSet\Services\kbdclass\Parameters";
    const PREFETCH: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters";
    const MAINTENANCE: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\Maintenance";
    const IFEO: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
    const APP_COMPAT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags";
    /// Domyślny próg łączenia usług Windows w jeden proces (3,5 GB w KB).
    const SVCHOST_SPLIT: u32 = 0x38_0000;

    /// Procesy systemu, którym paczki poprawek zmieniają priorytet.
    const SYSTEM_EXES: [&str; 8] = ["csrss.exe", "dwm.exe", "lsass.exe", "svchost.exe", "audiodg.exe", "services.exe", "wininit.exe", "ntoskrnl.exe"];

    /// Poprawki z jednej wartości DWORD: klucz naprawy, ścieżka, wartość i
    /// domyślna (`None` - usunięcie).
    const DWORDS: &[(&str, &str, &str, Option<u32>)] = &[
        ("tdr_level", GRAPHICS, "TdrLevel", None),
        ("tdr_delay", GRAPHICS, "TdrDelay", None),
        ("gpu_preemption", SCHEDULER, "EnablePreemption", None),
        ("mouse_queue", MOUSE, "MouseDataQueueSize", Some(100)),
        ("keyboard_queue", KEYBOARD, "KeyboardDataQueueSize", Some(100)),
        ("svchost_split", CONTROL, "SvcHostSplitThresholdInKB", Some(SVCHOST_SPLIT)),
        ("system_cache", MEMORY, "LargeSystemCache", Some(0)),
        ("second_cache", MEMORY, "SecondLevelDataCache", Some(0)),
        ("dpc_watchdog", KERNEL, "DpcWatchdogPeriod", None),
        ("dpc_timeout", KERNEL, "DpcTimeout", None),
        ("sehop", KERNEL, "KernelSEHOPEnabled", None),
        ("sehop_user", KERNEL, "DisableExceptionChainValidation", None),
        ("prefetcher", PREFETCH, "EnablePrefetcher", Some(3)),
        ("maintenance", MAINTENANCE, "MaintenanceDisabled", None),
    ];

    /// Czy wartość `v` poprawki `key` jest szkodliwa i dlaczego.
    fn judge(key: &str, v: u32) -> Option<&'static str> {
        let (bad, why) = match key {
            "tdr_level" => (v != 3, tr(
                "Wyłącza albo zmienia reset karty graficznej po zawieszeniu. Bez niego zawieszona karta zatrzymuje cały komputer zamiast wrócić do pracy po chwili. Microsoft: tylko do testów sterowników.",
                "Turns off or changes the graphics card reset after a hang. Without it a hung card stops the whole computer instead of recovering after a moment. Microsoft: for driver testing only.",
            )),
            "tdr_delay" => (v > 10, tr(
                "Windows czeka na zawieszoną kartę dłużej niż 10 s (domyślnie 2 s). Nie usuwa przyczyny zawieszeń, tylko wydłuża zamrożenie obrazu.",
                "Windows waits for a hung card longer than 10 s (2 s by default). It does not remove the cause of hangs, it only makes the freeze longer.",
            )),
            "gpu_preemption" => (v == 0, tr(
                "Wyłącza przerywanie pracy karty przez pilniejsze zadania. Pulpit i inne okna czekają wtedy na całą pracę gry. Microsoft: tylko do testów sterowników.",
                "Turns off interrupting the card's work for more urgent tasks. The desktop and other windows then wait for all of the game's work. Microsoft: for driver testing only.",
            )),
            "mouse_queue" | "keyboard_queue" => (v != 100, tr(
                "Wielkość bufora na nieodebrane zdarzenia. Nie wpływa na opóźnienie, bo bufor jest opróżniany na bieżąco; za mały gubi ruchy myszy i klawisze, gdy system jest zajęty.",
                "The size of the buffer for events not yet collected. It does not affect latency, because the buffer is emptied all the time; one that is too small loses mouse movements and keys when the system is busy.",
            )),
            "svchost_split" => (v != SVCHOST_SPLIT, tr(
                "Łączy wiele usług Windows w jeden proces. Oszczędza trochę RAM, gier nie przyspiesza, a awaria jednej usługi kończy wszystkie w tym samym procesie.",
                "Merges many Windows services into one process. It saves a little RAM, does not speed up games, and a crash of one service ends all the others in the same process.",
            )),
            "system_cache" => (v != 0, tr(
                "Ustawienie serwera plików: pamięć podręczna plików może zabrać RAM programom, w tym grze.",
                "A file server setting: the file cache may take RAM away from programs, including the game.",
            )),
            "second_cache" => (v != 0, tr(
                "Dotyczy tylko bardzo starych procesorów z pamięcią podręczną mapowaną bezpośrednio. Na dzisiejszych nic nie zmienia - Windows sam odczytuje wielkość pamięci.",
                "Applies only to very old processors with a direct-mapped cache. On today's ones it changes nothing - Windows reads the cache size itself.",
            )),
            "dpc_watchdog" | "dpc_timeout" => (v == 0, tr(
                "Wyłącza strażnika zbyt długich procedur sterowników (DPC). Wadliwy sterownik zawiesi wtedy komputer bez żadnego śladu w dzienniku. Opóźnień to nie zmniejsza.",
                "Turns off the watchdog for driver routines (DPC) that run too long. A faulty driver then freezes the computer without a trace in the log. It does not lower latency.",
            )),
            "sehop" => (v == 0, tr(
                "Wyłącza ochronę jądra przed przejęciem przez błąd w sterowniku (SEHOP). Pomiarów zysku w grach nie ma.",
                "Turns off a kernel protection against takeover through a driver bug (SEHOP). There are no measurements of a gain in games.",
            )),
            "sehop_user" => (v == 1, tr(
                "Wyłącza ochronę programów przed przejęciem przez błąd (SEHOP). Pomiarów zysku w grach nie ma.",
                "Turns off a protection of programs against takeover through a bug (SEHOP). There are no measurements of a gain in games.",
            )),
            "prefetcher" => (v == 0, tr(
                "Wyłącza przygotowywanie plików przy starcie programów i systemu. Programy i Windows uruchamiają się wolniej, a w trakcie gry nic się nie zmienia.",
                "Turns off preparing files at program and system start. Programs and Windows start slower, and nothing changes while a game runs.",
            )),
            "maintenance" => (v == 1, tr(
                "Wyłącza automatyczną konserwację Windows, w tym optymalizację (TRIM) dysków SSD. Konserwacja i tak działa tylko, gdy komputer jest bezczynny, więc gier nie spowalnia.",
                "Turns off Windows automatic maintenance, including SSD optimisation (TRIM). Maintenance only runs when the computer is idle anyway, so it does not slow games down.",
            )),
            _ => return None,
        };
        bad.then_some(why)
    }

    /// Gry, którym Windows po awariach włączył wolniejszą pamięć (Fault
    /// Tolerant Heap): wpis programu w bazie zgodności z opisem FTH.
    fn slowed_games(out: &mut Vec<Finding>) {
        let custom = format!(r"{APP_COMPAT}\Custom");
        for exe in reg::subkeys(HKLM, &custom) {
            let path = format!(r"{custom}\{exe}");
            for value in reg::values(HKLM, &path) {
                let Some(id) = value.strip_suffix(".sdb") else { continue };
                let about = reg::get_string(HKLM, &format!(r"{APP_COMPAT}\InstalledSDB\{id}"), "DatabaseDescription").unwrap_or_default();
                if !is_fth(&about) {
                    continue;
                }
                out.push(Finding {
                    key: "fth_game",
                    name: crate::trf!("{exe}: spowolnienie po awariach (FTH)", "{exe}: slowed down after crashes (FTH)"),
                    current: value.clone(),
                    default: tr("usunie to spowolnienie; działa po ponownym uruchomieniu gry", "removes the slowdown; works after the game is restarted").to_owned(),
                    why: tr(
                        "Po kilku awariach w krótkim czasie Windows włącza programowi Fault Tolerant Heap: bezpieczniejszą, ale wolniejszą obsługę pamięci. Zostaje tak na stałe, także po naprawieniu gry, i obniża FPS bez żadnego komunikatu. Jeśli gra nadal się wysypuje, przyczyną jest co innego, np. podkręcenie. Żeby Windows nie włączał tego ponownie, wyłącz Fault Tolerant Heap na tej stronie.",
                        "After a few crashes in a short time Windows turns on the Fault Tolerant Heap for a program: safer but slower memory handling. It stays that way for good, even after the game is fixed, and lowers FPS without any message. If the game still crashes, the cause is something else, e.g. an overclock. To stop Windows from turning this on again, turn off the Fault Tolerant Heap on this page.",
                    ),
                    restart: false,
                    target: Some((path.clone(), value)),
                });
            }
        }
    }

    /// Gałąź rejestru z nazwy zapisanej w `Finding::target` flag zgodności.
    fn root(name: &str) -> reg::Hkey {
        if name == "HKLM" { HKLM } else { HKCU }
    }

    /// Ustawienia przypisane pojedynczym grom: wybór karty i optymalizacja gier
    /// w oknie (`UserGpuPreferences`) oraz flagi zgodności (`Layers`). Gra =
    /// istniejący plik .exe w bibliotece sklepu albo w folderze gry znanym
    /// programowi. `target` = (ścieżka .exe, para do usunięcia albo gałąź).
    fn game_overrides(out: &mut Vec<Finding>) {
        let known: Vec<String> = crate::shaders::games::find_all().iter().map(|g| g.dir.to_string_lossy().into_owned()).collect();
        let game = |exe: &str| go::is_game_path(exe, &known) && std::path::Path::new(exe).is_file();
        let hybrid = go::hybrid(&go::gpu_vendors());
        // Optymalizacja gier w oknie istnieje od Windows 11 (kompilacja 22000).
        let build: u32 = reg::get_string(HKLM, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber").and_then(|b| b.trim().parse().ok()).unwrap_or(0);
        for exe in reg::values(HKCU, go::GPU_PREFS) {
            if exe.eq_ignore_ascii_case(go::GLOBAL_SETTINGS) || !game(&exe) {
                continue;
            }
            let Some(data) = reg::get_string(HKCU, go::GPU_PREFS, &exe) else { continue };
            let file = go::file_name(&exe).to_owned();
            if hybrid && go::has_pref(&data, "GpuPreference", "1") {
                out.push(Finding {
                    key: "game_gpu_power_saving",
                    name: crate::trf!("{file}: gra na karcie oszczędzającej energię", "{file}: game on the power saving GPU"),
                    current: data.clone(),
                    default: tr("usunie GpuPreference=1 - kartę znów wybierze Windows i sterownik; działa po ponownym uruchomieniu gry", "removes GpuPreference=1 - Windows and the driver pick the GPU again; works after the game is restarted").to_owned(),
                    why: tr(
                        "Windows uruchamia tę grę na karcie oszczędzającej energię, czyli zwykle na układzie graficznym w procesorze, a nie na osobnej karcie. Ustawienie pochodzi z Ustawienia > System > Ekran > Grafika albo z programu do \"optymalizacji\".",
                        "Windows renders this game on the power saving GPU, which is usually the graphics built into the processor, not the separate graphics card. The setting comes from Settings > System > Display > Graphics or from an \"optimizer\" program.",
                    ),
                    restart: false,
                    target: Some((exe.clone(), "GpuPreference=1".to_owned())),
                });
            }
            if build >= 22000 && go::has_pref(&data, "SwapEffectUpgradeEnable", "0") {
                out.push(Finding {
                    key: "game_windowed_opt_off",
                    name: crate::trf!("{file}: wyłączona optymalizacja gier w oknie", "{file}: windowed games optimization off"),
                    current: data.clone(),
                    default: tr("usunie SwapEffectUpgradeEnable=0 - gra wróci do ustawienia ogólnego; działa po ponownym uruchomieniu gry", "removes SwapEffectUpgradeEnable=0 - the game goes back to the general setting; works after the game is restarted").to_owned(),
                    why: tr(
                        "Optymalizacja gier w oknie z Windows 11 jest wyłączona dla tej gry. Gra DirectX 10/11 w oknie albo w oknie bez ramki pokazuje wtedy klatki starszym sposobem, z większym opóźnieniem i bez VRR oraz Auto HDR w oknie.",
                        "Windows 11's windowed games optimization is off for this game. A DirectX 10/11 game in a window or a borderless window then shows frames the older way, with more latency and without VRR and Auto HDR in a window.",
                    ),
                    restart: false,
                    target: Some((exe.clone(), "SwapEffectUpgradeEnable=0".to_owned())),
                });
            }
        }
        for (hive, hive_name) in [(HKCU, "HKCU"), (HKLM, "HKLM")] {
            for exe in reg::values(hive, go::LAYERS) {
                if !game(&exe) {
                    continue;
                }
                let Some(data) = reg::get_string(hive, go::LAYERS, &exe) else { continue };
                let file = go::file_name(&exe).to_owned();
                let all = if hive == HKLM { tr(" (wszyscy użytkownicy)", " (all users)") } else { "" };
                if !go::layer_flags(&data, go::is_fso_off).is_empty() {
                    out.push(Finding {
                        key: "game_fso_off",
                        name: crate::trf!("{file}: wyłączone optymalizacje pełnego ekranu{all}", "{file}: fullscreen optimizations disabled{all}"),
                        current: data.clone(),
                        default: crate::trf!("usunie flagę {} (inne flagi zostaną); działa po ponownym uruchomieniu gry", "removes the {} flag (other flags stay); works after the game is restarted", go::FSO_OFF),
                        why: tr(
                            "Wyłącza optymalizacje pełnego ekranu dla tej gry - stara porada \"na mniejsze opóźnienie\". Gry DirectX 12 i z nowym sposobem pokazywania klatek (flip) nie mają już osobnego trybu pełnego ekranu, więc nic to nie daje; starsze gry DirectX 9-11 wracają do dawnego trybu wyłączności, w którym Alt+Tab trwa dłużej, a ekran przy nim mruga. Jeśli ustawiono to celowo dla takiej gry, można zostawić.",
                            "Turns off fullscreen optimizations for this game - an old \"lower latency\" tip. DirectX 12 games and games with the newer (flip) way of showing frames no longer have a separate fullscreen mode, so it gains nothing; older DirectX 9-11 games go back to the old exclusive mode, where Alt+Tab takes longer and the screen blinks. If it was set on purpose for such a game, it can stay.",
                        ),
                        restart: false,
                        target: Some((exe.clone(), hive_name.to_owned())),
                    });
                }
                let modes = go::layer_flags(&data, go::is_os_mode);
                if !modes.is_empty() {
                    let modes = modes.join(" ");
                    out.push(Finding {
                        key: "game_compat_mode",
                        name: crate::trf!("{file}: tryb zgodności {modes}{all}", "{file}: compatibility mode {modes}{all}"),
                        current: data.clone(),
                        default: crate::trf!("usunie tryb {modes} (inne flagi zostaną); działa po ponownym uruchomieniu gry", "removes the {modes} mode (other flags stay); works after the game is restarted"),
                        why: tr(
                            "Windows podaje tej grze starszą wersję systemu i włącza dla niej poprawki zgodności dla starych programów. Nowsza gra może przez to nie użyć DirectX 12 albo funkcji Windows 10/11. Bardzo stare gry czasem naprawdę tego potrzebują - jeśli gra bez tego nie działa, ustaw tryb z powrotem.",
                            "Windows reports an older system version to this game and turns on compatibility fixes meant for old programs. A newer game may then not use DirectX 12 or Windows 10/11 features. Very old games sometimes really need it - if the game does not work without it, set the mode back.",
                        ),
                        restart: false,
                        target: Some((exe.clone(), hive_name.to_owned())),
                    });
                }
            }
        }
    }

    /// Podgrupa procesora i ustawienie „wyłącz bezczynność procesora” (IDLEDISABLE).
    const SUB_PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
    const IDLE_DISABLE: &str = "5d76a2ca-e8c0-402f-a133-2158492d58ad";

    /// Uruchamia program systemowy bez okna konsoli i zwraca jego wynik.
    fn run(program: &str, args: &[&str]) -> Result<String, String> {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new(program)
            .args(args)
            .creation_flags(0x0800_0000)
            .output()
            .map_err(|e| format!("{program}: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if out.status.success() {
            Ok(text)
        } else {
            Err(format!("{program}: {}", text.trim().lines().last().unwrap_or("błąd")))
        }
    }

    fn dword(key: &'static str, name: &str, path: &str, value: &str, bad: impl Fn(u32) -> bool, default: Option<u32>, why: &'static str, restart: bool) -> Option<Finding> {
        let v = reg::get_dword(HKLM, path, value)?;
        bad(v).then(|| Finding {
            key,
            name: name.to_owned(),
            current: format!("{value} = {v} (0x{v:X})"),
            default: match default {
                Some(d) => crate::trf!("ustawi {value} = {d}", "sets {value} = {d}"),
                None => crate::trf!("usunie wpis {value}", "removes the {value} entry"),
            },
            why,
            restart,
            target: None,
        })
    }

    pub fn scan() -> Vec<Finding> {
        let mut out = Vec::new();
        if let Ok(text) = run("bcdedit", &["/enum", "{current}"]) {
            for (option, value) in bcd_values(&text) {
                out.push(Finding {
                    key: option,
                    name: crate::trf!("Opcja rozruchu {option}", "Boot option {option}"),
                    current: format!("{option} = {value}"),
                    default: crate::trf!("usunie opcję {option} z konfiguracji rozruchu", "removes the {option} option from the boot configuration"),
                    why: bcd_why(option),
                    restart: true,
                    target: None,
                });
            }
        }
        out.extend(dword(
            "throttling",
            "NetworkThrottlingIndex",
            MULTIMEDIA,
            "NetworkThrottlingIndex",
            |v| v != 10,
            Some(10),
            tr(
                "Paczki poprawek ustawiają tu 0xFFFFFFFF \"dla niższego pingu\". Jedyny opublikowany pomiar pokazuje dłuższe procedury sterownika sieci niż przy domyślnej wartości 10.",
                "Tweak packs set 0xFFFFFFFF here \"for lower ping\". The only published measurement shows longer network driver routines than with the default value of 10.",
            ),
            true,
        ));
        out.extend(dword(
            "responsiveness",
            "SystemResponsiveness",
            MULTIMEDIA,
            "SystemResponsiveness",
            |v| v != 20,
            Some(20),
            tr(
                "Udział procesora zostawiany zadaniom w tle przez harmonogram multimediów. Wartości poniżej 10 Windows zamienia na 20, powyżej 50 psują rejestrację dźwięku, a 100 wyłącza harmonogram. Pomiarów korzyści w grach nie ma.",
                "The processor share the multimedia scheduler leaves to background tasks. Windows turns values below 10 into 20, values above 50 break audio registration and 100 turns the scheduler off. There are no measurements of a benefit in games.",
            ),
            true,
        ));
        out.extend(dword(
            "priority",
            "Win32PrioritySeparation",
            PRIORITY,
            "Win32PrioritySeparation",
            odd_priority,
            Some(2),
            tr(
                "Podział czasu procesora między program na pierwszym planie a resztę. Windows czyta tylko 6 najmłodszych bitów, więc duże \"magiczne\" wartości z paczek poprawek to inne zapisy zwykłych ustawień.",
                "How processor time is split between the foreground program and the rest. Windows reads only the lowest 6 bits, so the large \"magic\" values from tweak packs are other spellings of ordinary settings.",
            ),
            false,
        ));
        for value in ["FeatureSettingsOverride", "FeatureSettingsOverrideMask"] {
            out.extend(dword(
                if value.ends_with("Mask") { "mitigations_mask" } else { "mitigations" },
                value,
                MEMORY,
                value,
                |_| true,
                None,
                tr(
                    "Wyłącza zabezpieczenia procesora przed atakami Spectre i Meltdown. Na nowych procesorach różnica wydajności jest w granicach błędu pomiaru, a część systemów anti-cheat wymaga tych zabezpieczeń.",
                    "Turns off the processor protections against Spectre and Meltdown attacks. On new processors the performance difference is within measurement error, and some anti-cheat systems require these protections.",
                ),
                true,
            ));
        }
        out.extend(dword(
            "ipv6",
            "IPv6 (DisabledComponents)",
            TCPIP6,
            "DisabledComponents",
            |v| v == 0xFF,
            None,
            tr(
                "Wartość 0xFF wyłącza IPv6. Microsoft tego nie zaleca, bo część składników Windows może przestać działać; na opóźnienia w grach nie ma to wpływu.",
                "The value 0xFF turns IPv6 off. Microsoft advises against it because some Windows components may stop working; it has no effect on latency in games.",
            ),
            true,
        ));
        out.extend(dword(
            "blocklist",
            tr("Lista zablokowanych sterowników Windows", "Windows vulnerable driver blocklist"),
            CI_CONFIG,
            "VulnerableDriverBlocklistEnable",
            |v| v == 0,
            Some(1),
            tr(
                "Windows blokuje sterowniki ze znanymi lukami, przez które inny program może przejąć jądro systemu. Poradniki wyłączają tę listę, żeby działały narzędzia zapisujące wprost do sprzętu (np. zmiana moderacji przerwań USB). Dla opóźnień w grach nie ma to znaczenia, a obniża bezpieczeństwo. Po włączeniu starsze narzędzia używające takich sterowników (np. WinRing0) mogą przestać działać.",
                "Windows blocks drivers with known holes through which another program can take over the system kernel. Guides turn this list off so that tools writing straight to hardware work (e.g. changing USB interrupt moderation). It does not matter for latency in games and it lowers security. After turning it on, older tools that use such drivers (e.g. WinRing0) may stop working.",
            ),
            true,
        ));
        out.extend(dword(
            "paging_executive",
            "DisablePagingExecutive",
            MEMORY,
            "DisablePagingExecutive",
            |v| v == 1,
            Some(0),
            tr(
                "Zabrania przenoszenia kodu jądra do pliku stronicowania. Ustawienie z czasów Windows Server 2003; przy dzisiejszej ilości pamięci nic nie zmienia i nie ma pomiarów korzyści.",
                "Forbids moving kernel code to the page file. A setting from the Windows Server 2003 era; with today's amounts of memory it changes nothing and there are no measurements of a benefit.",
            ),
            true,
        ));
        out.extend(dword(
            "global_timer",
            "GlobalTimerResolutionRequests",
            KERNEL,
            "GlobalTimerResolutionRequests",
            |v| v == 1,
            None,
            tr(
                "Przywraca stare zachowanie, w którym jeden program podnosi dokładność zegara wszystkim. Poprawia tylko dokładność usypiania wątków; pomiarów lepszych czasów klatek nie ma, a autorzy narzędzia i badacze zegara Windows odradzają to poza testami. Gry same proszą o dokładny zegar.",
                "Restores the old behaviour in which one program raises the timer resolution for everyone. It only improves thread sleep precision; there are no measurements of better frame times, and the tool's authors and Windows timer researchers advise against it outside testing. Games ask for a precise timer themselves.",
            ),
            true,
        ));
        out.extend(dword(
            "thread_dpc",
            "ThreadDpcEnable",
            KERNEL,
            "ThreadDpcEnable",
            |v| v == 0,
            None,
            tr(
                "Wyłącza wątkowe procedury DPC. Microsoft opisuje to jako opcję do debugowania: wątkowe DPC istnieją po to, żeby zmniejszać opóźnienia, a sterowniki sieci i USB i tak ich nie używają.",
                "Turns off threaded DPCs. Microsoft describes this as a debugging option: threaded DPCs exist to reduce latency, and network and USB drivers do not use them anyway.",
            ),
            true,
        ));
        for (key, path, value, default) in DWORDS {
            // Odchudzone obrazy Windows zapisują część z nich jako QWORD.
            let Some(v) = reg::get_bytes(HKLM, path, value).and_then(|b| number(&b)) else { continue };
            let Some(why) = judge(key, v) else { continue };
            out.push(Finding {
                key,
                name: (*value).to_owned(),
                current: format!("{value} = {v} (0x{v:X})"),
                default: match default {
                    Some(d) => crate::trf!("ustawi {value} = {d}", "sets {value} = {d}"),
                    None => crate::trf!("usunie wpis {value}", "removes the {value} entry"),
                },
                why,
                restart: true,
                target: None,
            });
        }
        if let Some(bytes) = reg::get_bytes(HKLM, KERNEL, "MitigationOptions").filter(|b| mitigations_off(b)) {
            let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
            out.push(Finding {
                key: "mitigation_options",
                name: tr("Wyłączone zabezpieczenia Windows (MitigationOptions)", "Windows protections turned off (MitigationOptions)").to_owned(),
                current: hex,
                default: tr("usunie wpis - Windows wróci do swoich ustawień", "removes the entry - Windows goes back to its own settings").to_owned(),
                why: tr(
                    "Wyłącza wszystkim programom ochronę przed przejęciem przez błędy (m.in. DEP, ASLR, CFG). Pomiarów zysku w grach nie ma, a część systemów anti-cheat wymaga tych zabezpieczeń.",
                    "Turns off for all programs the protections against takeover through bugs (DEP, ASLR, CFG and others). There are no measurements of a gain in games, and some anti-cheat systems require these protections.",
                ),
                restart: true,
                target: None,
            });
        }
        for exe in SYSTEM_EXES {
            let path = format!(r"{IFEO}\{exe}\PerfOptions");
            for value in ["CpuPriorityClass", "IoPriority"] {
                let Some(v) = reg::get_dword(HKLM, &path, value) else { continue };
                out.push(Finding {
                    key: "system_priority",
                    name: crate::trf!("{exe}: zmieniony priorytet", "{exe}: changed priority"),
                    current: format!("{value} = {v}"),
                    default: crate::trf!("usunie wpis {value}", "removes the {value} entry"),
                    why: tr(
                        "Na stałe zmienia priorytet procesu systemu. Windows sam dobiera go do pracy, jaką ten proces wykonuje: podniesiony zabiera czas grze, obniżony opóźnia logowanie, dźwięk albo wejście. Pomiarów korzyści nie ma.",
                        "Permanently changes the priority of a system process. Windows itself picks one to match the work the process does: raised, it takes time from the game; lowered, it delays sign-in, sound or input. There are no measurements of a benefit.",
                    ),
                    restart: true,
                    target: Some((path.clone(), value.to_owned())),
                });
            }
        }
        slowed_games(&mut out);
        game_overrides(&mut out);
        // Wyłączona bezczynność procesora zostawiona na stałe w planie zasilania.
        {
            use crate::tune::power::{self, Guid};
            if power::read_ac(&Guid::parse(SUB_PROCESSOR), &Guid::parse(IDLE_DISABLE)) == Some(1) {
                out.push(Finding {
                    key: "idle_disable",
                    name: tr("Wyłączona bezczynność procesora (IDLEDISABLE)", "Processor idle disabled (IDLEDISABLE)").to_owned(),
                    current: tr("włączone w aktywnym planie zasilania", "on in the active power plan").to_owned(),
                    default: tr("przywróci stany bezczynności w aktywnym planie", "restores idle states in the active plan").to_owned(),
                    why: tr(
                        "Każdy rdzeń kręci pustą pętlę zamiast zasypiać: procesor stale pobiera pełną moc, grzeje się i traci taktowanie turbo. Jedyny kontrolowany test w grach nie pokazał różnicy w czasach klatek.",
                        "Every core spins an empty loop instead of sleeping: the processor draws full power all the time, runs hot and loses turbo clock speed. The only controlled test in games showed no difference in frame times.",
                    ),
                    restart: false,
                    target: None,
                });
            }
        }
        // Automatyczne strojenie okna TCP: nazwy poziomów nie są tłumaczone.
        if let Ok(level) = crate::tune::powershell("(Get-NetTCPSetting -SettingName Internet -ErrorAction Stop).AutoTuningLevelLocal") {
            let level = level.trim().to_owned();
            if !level.is_empty() && !level.eq_ignore_ascii_case("normal") {
                out.push(Finding {
                    key: "autotuning",
                    name: tr("Automatyczne strojenie okna TCP", "TCP window auto-tuning").to_owned(),
                    current: crate::trf!("poziom: {level}", "level: {level}"),
                    default: tr("ustawi poziom normal", "sets the level to normal").to_owned(),
                    why: tr(
                        "Wyłączone strojenie ogranicza okno odbioru do 64 KB. Według Microsoftu łącze 1 Gb/s przy opóźnieniu 10 ms zwalnia wtedy do około 51 Mb/s; pingu to nie obniża.",
                        "With tuning off the receive window is limited to 64 KB. According to Microsoft a 1 Gb/s link with 10 ms latency then slows to about 51 Mb/s; it does not lower ping.",
                    ),
                    restart: false,
                    target: None,
                });
            }
        }
        out
    }

    /// Zapisuje poprzednią wartość do pliku obok programu.
    fn record(f: &Finding) {
        let Some(path) = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("repair-backup.json"))) else { return };
        let mut all: Vec<serde_json::Value> =
            std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        // `target` - gdzie była wartość (np. ścieżka gry), żeby dało się ją odtworzyć.
        all.push(serde_json::json!({ "key": f.key, "name": f.name, "was": f.current, "target": f.target, "unix": unix }));
        if let Ok(text) = serde_json::to_string_pretty(&all) {
            let _ = std::fs::write(path, text);
        }
    }

    pub fn fix(f: &Finding) -> Result<(), String> {
        record(f);
        match f.key {
            "throttling" => reg::set_dword(HKLM, MULTIMEDIA, "NetworkThrottlingIndex", Some(10)),
            "responsiveness" => {
                reg::set_dword(HKLM, MULTIMEDIA, "SystemResponsiveness", Some(20))?;
                // Kopia sprzed zmiany zrobionej starszą wersją programu nie
                // może już przywrócić cudzej wartości.
                crate::tune::forget("responsiveness");
                Ok(())
            }
            "priority" => reg::set_dword(HKLM, PRIORITY, "Win32PrioritySeparation", Some(2)),
            "mitigations" => reg::set_dword(HKLM, MEMORY, "FeatureSettingsOverride", None),
            "mitigations_mask" => reg::set_dword(HKLM, MEMORY, "FeatureSettingsOverrideMask", None),
            "ipv6" => reg::set_dword(HKLM, TCPIP6, "DisabledComponents", None),
            "blocklist" => reg::set_dword(HKLM, CI_CONFIG, "VulnerableDriverBlocklistEnable", Some(1)),
            "paging_executive" => reg::set_dword(HKLM, MEMORY, "DisablePagingExecutive", Some(0)),
            "global_timer" => reg::set_dword(HKLM, KERNEL, "GlobalTimerResolutionRequests", None),
            "thread_dpc" => reg::set_dword(HKLM, KERNEL, "ThreadDpcEnable", None),
            "idle_disable" => {
                use crate::tune::power::{self, Guid};
                power::write_ac(&Guid::parse(SUB_PROCESSOR), &Guid::parse(IDLE_DISABLE), 0)
            }
            "autotuning" => run("netsh", &["interface", "tcp", "set", "global", "autotuninglevel=normal"]).map(|_| ()),
            "mitigation_options" => reg::set_dword(HKLM, KERNEL, "MitigationOptions", None),
            "fth_game" | "system_priority" => match &f.target {
                Some((path, value)) => reg::set_dword(HKLM, path, value, None),
                None => Err(format!("{}?", f.key)),
            },
            // Usuwa tylko jedną parę z tekstu gry, czytanego od nowa (inna
            // pozycja tej samej gry mogła go już zmienić).
            "game_gpu_power_saving" | "game_windowed_opt_off" => {
                let Some((exe, pair)) = &f.target else { return Err(format!("{}?", f.key)) };
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                let Some(data) = reg::get_string(HKCU, go::GPU_PREFS, exe) else { return Ok(()) };
                match go::remove_pref(&data, k, v) {
                    None => Ok(()),
                    Some(rest) => reg::set_string(HKCU, go::GPU_PREFS, exe, Some(rest.as_str()).filter(|r| !r.is_empty())),
                }
            }
            // Usuwa tylko flagi tej pozycji; zostaje sam "~" - wartość znika.
            "game_fso_off" | "game_compat_mode" => {
                let Some((exe, hive)) = &f.target else { return Err(format!("{}?", f.key)) };
                let hive = root(hive);
                let Some(data) = reg::get_string(hive, go::LAYERS, exe) else { return Ok(()) };
                let rest = if f.key == "game_fso_off" { go::remove_layers(&data, go::is_fso_off) } else { go::remove_layers(&data, go::is_os_mode) };
                match rest {
                    None => Ok(()),
                    Some(rest) => reg::set_string(hive, go::LAYERS, exe, Some(rest.as_str()).filter(|r| !r.is_empty())),
                }
            }
            key if DWORDS.iter().any(|d| d.0 == key) => match DWORDS.iter().find(|d| d.0 == key) {
                Some((_, path, value, default)) => reg::set_dword(HKLM, path, value, *default),
                None => Err(format!("{key}?")),
            },
            option if BCD_OPTIONS.contains(&option) => run("bcdedit", &["/deletevalue", "{current}", option]).map(|_| ()),
            other => Err(format!("{other}?")),
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use super::Finding;
    pub fn scan() -> Vec<Finding> {
        Vec::new()
    }
    pub fn fix(_: &Finding) -> Result<(), String> {
        Err("Windows only".to_owned())
    }
}

pub use sys::{fix, scan};

#[derive(Default)]
struct State {
    busy: bool,
    findings: Option<Vec<Finding>>,
    errors: Vec<String>,
    fixed: usize,
}

/// Sekcja na stronie System zakładki Tune.
#[derive(Default)]
pub struct Panel {
    state: Arc<Mutex<State>>,
}

impl Panel {
    /// Przegląd (i naprawa wybranych pozycji) w tle - bcdedit i PowerShell
    /// trwają kilka sekund.
    fn run(&self, ctx: &egui::Context, to_fix: Vec<Finding>) {
        let state = self.state.clone();
        if let Ok(mut s) = state.lock() {
            s.busy = true;
            s.errors.clear();
        }
        let ctx = ctx.clone();
        crate::spawn("repair", move || {
            let mut errors = Vec::new();
            let mut fixed = 0;
            for f in &to_fix {
                match fix(f) {
                    Ok(()) => fixed += 1,
                    Err(e) => errors.push(format!("{}: {e}", f.name)),
                }
            }
            let findings = scan();
            if let Ok(mut s) = state.lock() {
                s.busy = false;
                s.findings = Some(findings);
                s.errors = errors;
                s.fixed = fixed;
            }
            ctx.request_repaint();
        });
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, elevated: bool) {
        ui.add_space(10.0);
        ui.label(RichText::new(tr("Naprawa po programach do \"optymalizacji\"", "Repair after \"optimizer\" programs")).strong().color(accent()));
        ui.label(
            RichText::new(tr(
                "Sprawdza ustawienia Windows, które zmieniają popularne paczki poprawek, a które według dokumentacji Microsoftu szkodzą, nic nie robią albo służą tylko do debugowania: opcje rozruchu zegara, NetworkThrottlingIndex, SystemResponsiveness, Win32PrioritySeparation, wyłączone zabezpieczenia procesora, wyłączona lista zablokowanych sterowników, globalny zegar, wyłączona bezczynność procesora, wyłączone IPv6 i strojenie TCP, wyłączony reset karty graficznej, zmienione kolejki myszy i klawiatury, priorytety procesów systemu, wyłączona konserwacja dysków. Znajduje też gry, które Windows po awariach na stałe spowolnił (Fault Tolerant Heap), oraz ustawienia przypisane pojedynczym grom: karta oszczędzająca energię, wyłączona optymalizacja gier w oknie, wyłączone optymalizacje pełnego ekranu i tryby zgodności ze starszym Windows. Niczego nie zmienia, dopóki nie klikniesz przywrócenia; poprzednie wartości zapisuje w pliku repair-backup.json obok programu.",
                "Checks the Windows settings that popular tweak packs change and that, according to Microsoft's documentation, do harm, do nothing or are meant for debugging only: clock boot options, NetworkThrottlingIndex, SystemResponsiveness, Win32PrioritySeparation, disabled processor protections, the disabled vulnerable driver blocklist, the global timer, disabled processor idle, disabled IPv6 and TCP tuning, a disabled graphics card reset, changed mouse and keyboard queues, system process priorities, disabled drive maintenance. It also finds games that Windows permanently slowed down after crashes (Fault Tolerant Heap), and settings attached to single games: the power saving GPU, the windowed games optimization turned off, fullscreen optimizations disabled and compatibility modes for older Windows. Nothing is changed until you click restore; the previous values are saved to repair-backup.json next to the program.",
            ))
            .small()
            .color(muted()),
        );
        let (busy, findings, errors, fixed) = match self.state.lock() {
            Ok(s) => (s.busy, s.findings.clone(), s.errors.clone(), s.fixed),
            Err(_) => return,
        };
        let mut to_fix: Option<Vec<Finding>> = None;
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, egui::Button::new(tr("Sprawdź", "Check"))).clicked() {
                to_fix = Some(Vec::new());
            }
            if busy {
                ui.spinner();
                ui.label(tr("Sprawdzam...", "Checking..."));
            }
            if let Some(list) = findings.as_ref().filter(|l| l.len() > 1 && !busy) {
                if ui.add_enabled(elevated, egui::Button::new(tr("Przywróć wszystkie domyślne", "Restore all defaults"))).clicked() {
                    to_fix = Some(list.clone());
                }
            }
        });
        if !elevated {
            ui.label(RichText::new(tr("Przywracanie wymaga uruchomienia programu jako administrator.", "Restoring needs the program to run as administrator.")).color(warn()));
        }
        if fixed > 0 && !busy {
            ui.label(RichText::new(crate::trf!("Przywrócono: {fixed}.", "Restored: {fixed}.")).color(accent()));
        }
        for e in &errors {
            ui.label(RichText::new(e).color(warn()));
        }
        match &findings {
            Some(list) if list.is_empty() => {
                ui.label(tr("Nic do naprawy - sprawdzane ustawienia mają wartości domyślne.", "Nothing to repair - the checked settings have their default values."));
            }
            Some(list) => {
                egui::Grid::new("repair_grid").num_columns(3).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
                    for f in list {
                        ui.label(RichText::new(&f.name).strong()).on_hover_text(f.why);
                        ui.label(&f.current).on_hover_text(f.why);
                        ui.horizontal(|ui| {
                            let button = ui.add_enabled(elevated && !busy, egui::Button::new(tr("Przywróć domyślne", "Restore default"))).on_hover_text(&f.default);
                            if button.clicked() {
                                to_fix = Some(vec![f.clone()]);
                            }
                            if f.restart {
                                ui.label(RichText::new(tr("po restarcie", "after a restart")).small().color(muted()));
                            }
                        });
                        ui.end_row();
                    }
                });
            }
            None => {}
        }
        if let Some(list) = to_fix {
            self.run(ui.ctx(), list);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bcd_parsing() {
        let text = "Windows Boot Loader\r\n-------------------\r\nidentifier              {current}\r\ndevice                  partition=C:\r\npath                    \\WINDOWS\\system32\\winload.efi\r\ndescription             Windows 11\r\nnx                      OptIn\r\nuseplatformclock        Yes\r\ndisabledynamictick      Yes\r\nbootmenupolicy          Standard\r\nhypervisorlaunchtype    Auto\r\ntscsyncpolicy           Enhanced\r\n";
        assert_eq!(
            bcd_values(text),
            vec![("useplatformclock", "Yes".to_owned()), ("disabledynamictick", "Yes".to_owned()), ("tscsyncpolicy", "Enhanced".to_owned())]
        );
        // Czysta konfiguracja i przetłumaczone wartości.
        assert!(bcd_values("identifier {current}\nnx OptIn\n").is_empty());
        assert_eq!(bcd_values("UsePlatformTick   Tak\n"), vec![("useplatformtick", "Tak".to_owned())]);
        // Nazwa opcji musi być pierwszym słowem wiersza.
        assert!(bcd_values("description  useplatformclock test\n").is_empty());
    }

    #[test]
    fn protections_and_slowed_games() {
        // Zapis z paczki poprawek i zwykły: DEP i ASLR włączone (1).
        assert!(mitigations_off(&[0x00, 0x22, 0x22, 0x02, 0x22, 0x02]));
        assert!(!mitigations_off(&[0x11, 0x01, 0x20, 0x00]));
        assert!(!mitigations_off(&[]));
        assert_eq!((number(&[3, 0, 0, 0]), number(&[0xD0, 0x1E, 0x0D, 4, 0, 0, 0, 0]), number(&[0xFF; 8]), number(&[1])), (Some(3), Some(0x40D1ED0), Some(u32::MAX), None));
        assert!(is_fth("Fault Tolerant Heap shim") && is_fth("FaultTolerantHeap"));
        assert!(!is_fth("Microsoft Windows Application Compatibility Fix Database"));
    }

    /// Przegląd tego komputera, bez zmian:
    /// `cargo test repair_scan_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn repair_scan_live() {
        for f in scan() {
            println!("{}: {} | {} -> {}", f.key, f.name, f.current, f.default);
        }
    }

    #[test]
    fn priority_values() {
        assert!(!odd_priority(2));
        assert!(!odd_priority(0x26));
        assert!(!odd_priority(0x28));
        assert!(odd_priority(0x2A));
        assert!(odd_priority(0xFFFF_3F91));
    }

    /// Przegląd tego komputera (tylko odczyt):
    /// `cargo test repair_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn repair_live() {
        for f in scan() {
            eprintln!("{} | {} | {} | restart {}", f.name, f.current, f.default, f.restart);
        }
    }
}
