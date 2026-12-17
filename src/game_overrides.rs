//! Ustawienia Windows przypisane pojedynczym grom, które po cichu zmieniają
//! sposób wyświetlania obrazu albo kartę graficzną, na której gra działa:
//! wybór karty z Ustawienia > System > Ekran > Grafika (`UserGpuPreferences`)
//! i flagi zgodności z okna Właściwości pliku .exe (`AppCompatFlags\Layers`).
//! Tu są tylko czyste funkcje: odczyt i naprawa siedzą w `repair.rs`.

/// Wybór karty i optymalizacja gier w oknie (HKCU): nazwa wartości to
/// ścieżka pliku .exe, dane to tekst "GpuPreference=1;SwapEffectUpgradeEnable=0;".
pub const GPU_PREFS: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";

/// Flagi zgodności (HKCU i HKLM): nazwa wartości to ścieżka pliku .exe, dane
/// to flagi rozdzielone spacjami, np. "~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE".
pub const LAYERS: &str = r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";

/// Wartość z ustawieniami ogólnymi w `GPU_PREFS`, nie przypisana grze.
pub const GLOBAL_SETTINGS: &str = "DirectXUserGlobalSettings";

/// Flaga „Wyłącz optymalizacje pełnego ekranu”.
pub const FSO_OFF: &str = "DISABLEDXMAXIMIZEDWINDOWEDMODE";

/// Tryby zgodności ze starszymi wersjami Windows z okna Właściwości.
pub const OS_MODES: [&str; 14] = [
    "WIN95", "WIN98", "NT4SP5", "WIN2000", "WINXP", "WINXPSP2", "WINXPSP3", "WINSRV03SP1", "WINSRV08SP1", "VISTARTM", "VISTASP1", "VISTASP2", "WIN7RTM", "WIN8RTM",
];

/// Pary `klucz=wartość` z tekstu `UserGpuPreferences` (bez pustych części).
pub fn parse_prefs(s: &str) -> Vec<(String, String)> {
    s.split(';')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (k.trim().to_owned(), v.trim().to_owned()),
            None => (p.to_owned(), String::new()),
        })
        .collect()
}

/// Tekst w zapisie Windows: każda para zakończona średnikiem.
pub fn join_prefs(pairs: &[(String, String)]) -> String {
    pairs.iter().map(|(k, v)| format!("{k}={v};")).collect()
}

/// Czy tekst ma parę `key=value` (nazwa bez rozróżniania wielkości liter).
pub fn has_pref(s: &str, key: &str, value: &str) -> bool {
    parse_prefs(s).iter().any(|(k, v)| k.eq_ignore_ascii_case(key) && v == value)
}

/// Tekst bez pary `key=value`, pozostałe pary bez zmian; `None`, gdy pary
/// nie było. Pusty wynik znaczy, że wartość można usunąć.
pub fn remove_pref(s: &str, key: &str, value: &str) -> Option<String> {
    let pairs = parse_prefs(s);
    let kept: Vec<_> = pairs.iter().filter(|(k, v)| !(k.eq_ignore_ascii_case(key) && v == value)).cloned().collect();
    (kept.len() != pairs.len()).then(|| join_prefs(&kept))
}

/// Czy flaga to tryb zgodności ze starszym Windows.
pub fn is_os_mode(token: &str) -> bool {
    OS_MODES.iter().any(|m| m.eq_ignore_ascii_case(token))
}

/// Czy flaga wyłącza optymalizacje pełnego ekranu.
pub fn is_fso_off(token: &str) -> bool {
    token.eq_ignore_ascii_case(FSO_OFF)
}

/// Flagi z tekstu `Layers` spełniające `pred`.
pub fn layer_flags(s: &str, pred: impl Fn(&str) -> bool) -> Vec<String> {
    s.split_whitespace().filter(|t| pred(t)).map(str::to_owned).collect()
}

/// Tekst `Layers` bez flag spełniających `pred`, pozostałe (np. HIGHDPIAWARE,
/// RUNASADMIN) bez zmian; `None`, gdy nic nie usunięto. Pusty wynik (zostały
/// tylko znaczniki "~" albo nic) znaczy, że wartość można usunąć.
pub fn remove_layers(s: &str, pred: impl Fn(&str) -> bool) -> Option<String> {
    let tokens: Vec<&str> = s.split_whitespace().collect();
    let kept: Vec<&str> = tokens.iter().copied().filter(|t| !pred(t)).collect();
    if kept.len() == tokens.len() {
        return None;
    }
    // "~" (i podobne znaczniki bez liter) to nie flagi, tylko znaczniki zapisu.
    if kept.iter().all(|t| !t.chars().any(|c| c.is_ascii_alphanumeric())) {
        return Some(String::new());
    }
    Some(kept.join(" "))
}

/// Foldery bibliotek gier ze sklepów (małe litery, ukośniki odwrotne).
const GAME_FOLDERS: [&str; 10] = [
    r"\steamapps\common\",
    r"\epic games\",
    r"\gog games\",
    r"\gog galaxy\games\",
    r"\xboxgames\",
    r"\ea games\",
    r"\origin games\",
    r"\ubisoft game launcher\games\",
    r"\battle.net\",
    r"\riot games\",
];

/// Launchery i programy pomocnicze z tych samych folderów, które grami nie są.
const NOT_GAMES: [&str; 14] = [
    "steam.exe", "steamwebhelper.exe", "epicgameslauncher.exe", "epicwebhelper.exe", "galaxyclient.exe", "eadesktop.exe", "origin.exe", "upc.exe", "ubisoftconnect.exe",
    "battle.net.exe", "battle.net launcher.exe", "riotclientservices.exe", "riotclientux.exe", "riotclientuxrender.exe",
];

/// Ścieżka do porównań: małe litery, ukośniki odwrotne, bez końcowego "\\".
fn path_key(p: &str) -> String {
    p.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Czy plik .exe wygląda na grę: leży w bibliotece sklepu albo w jednym z
/// folderów gier znalezionych przez program (`known_dirs`), i nie jest
/// launcherem, instalatorem ani programem zgłaszania awarii (nazwa gry może
/// zawierać "crash", np. Crash Bandicoot, więc tylko pełne nazwy pomocników).
pub fn is_game_path(exe: &str, known_dirs: &[String]) -> bool {
    let exe = path_key(exe);
    let file = exe.rsplit('\\').next().unwrap_or(&exe);
    if !file.ends_with(".exe") || NOT_GAMES.contains(&file) || file.starts_with("unins") || ["crashhandler", "crashreport", "crashpad", "redist"].iter().any(|w| file.contains(w)) {
        return false;
    }
    GAME_FOLDERS.iter().any(|f| exe.contains(f))
        || known_dirs.iter().map(|d| path_key(d)).any(|d| !d.is_empty() && exe.starts_with(&format!("{d}\\")))
}

/// Czy komputer ma co najmniej dwie karty graficzne (np. układ w procesorze
/// i osobną kartę): tylko wtedy „oszczędzanie energii” zmienia kartę gry.
/// `vendors` - identyfikatory producentów sprzętowych kart DXGI.
pub fn hybrid(vendors: &[u32]) -> bool {
    vendors.iter().filter(|v| matches!(v, 0x10DE | 0x1002 | 0x1022 | 0x8086)).count() >= 2
}

/// Producenci sprzętowych kart graficznych widocznych przez DXGI (bez
/// programowej karty Microsoftu).
#[cfg(windows)]
pub fn gpu_vendors() -> Vec<u32> {
    use windows::Win32::Graphics::Dxgi::*;
    let mut out = Vec::new();
    // SAFETY: wyliczenie kart DXGI, same odczyty opisów.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        let mut i = 0;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            i += 1;
            let Ok(desc) = adapter.GetDesc1() else { continue };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
                out.push(desc.VendorId);
            }
        }
    }
    out
}

/// Nazwa pliku z pełnej ścieżki.
pub fn file_name(exe: &str) -> &str {
    exe.rsplit(['\\', '/']).next().unwrap_or(exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_parse_and_edit() {
        let s = "GpuPreference=1;SwapEffectUpgradeEnable=0;";
        assert_eq!(parse_prefs(s), vec![("GpuPreference".to_owned(), "1".to_owned()), ("SwapEffectUpgradeEnable".to_owned(), "0".to_owned())]);
        assert_eq!(join_prefs(&parse_prefs(s)), s);
        assert!(has_pref(s, "GpuPreference", "1") && has_pref(s, "swapeffectupgradeenable", "0"));
        assert!(!has_pref("GpuPreference=2;", "GpuPreference", "1"));
        // Usuwa tylko wskazaną parę, reszta zostaje w kolejności.
        assert_eq!(remove_pref(s, "GpuPreference", "1").as_deref(), Some("SwapEffectUpgradeEnable=0;"));
        assert_eq!(remove_pref("AutoHDREnable=1;GpuPreference=1;VRROptimizeEnable=0;", "GpuPreference", "1").as_deref(), Some("AutoHDREnable=1;VRROptimizeEnable=0;"));
        assert_eq!(remove_pref("GpuPreference=1;", "GpuPreference", "1").as_deref(), Some(""));
        assert_eq!(remove_pref("GpuPreference=2;", "GpuPreference", "1"), None);
        // Bez końcowego średnika i ze spacjami.
        assert_eq!(remove_pref(" GpuPreference = 1 ; SwapEffectUpgradeEnable=0", "GpuPreference", "1").as_deref(), Some("SwapEffectUpgradeEnable=0;"));
        assert!(parse_prefs("").is_empty());
    }

    #[test]
    fn layers_tokens() {
        let s = "~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE WIN7RTM";
        assert_eq!(layer_flags(s, is_os_mode), vec!["WIN7RTM".to_owned()]);
        assert_eq!(layer_flags(s, is_fso_off), vec![FSO_OFF.to_owned()]);
        assert_eq!(remove_layers(s, is_fso_off).as_deref(), Some("~ HIGHDPIAWARE WIN7RTM"));
        assert_eq!(remove_layers(s, is_os_mode).as_deref(), Some("~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE"));
        // Zostaje sam znacznik "~": wartość do usunięcia.
        assert_eq!(remove_layers("~ DISABLEDXMAXIMIZEDWINDOWEDMODE", is_fso_off).as_deref(), Some(""));
        assert_eq!(remove_layers("WINXPSP3", is_os_mode).as_deref(), Some(""));
        // RUNASADMIN i inne flagi zostają; brak zmian to None.
        assert_eq!(remove_layers("~ RUNASADMIN VISTASP2", is_os_mode).as_deref(), Some("~ RUNASADMIN"));
        assert_eq!(remove_layers("~ RUNASADMIN HIGHDPIAWARE", is_os_mode), None);
        assert!(is_os_mode("win8rtm") && !is_os_mode("WIN10") && !is_os_mode("HIGHDPIAWARE"));
    }

    #[test]
    fn game_paths() {
        let none: Vec<String> = Vec::new();
        assert!(is_game_path(r"D:\Steam\steamapps\common\Cyberpunk 2077\bin\x64\Cyberpunk2077.exe", &none));
        assert!(is_game_path(r"C:\Program Files\Epic Games\Fortnite\FortniteGame\Binaries\Win64\FortniteClient-Win64-Shipping.exe", &none));
        assert!(is_game_path(r"E:\XboxGames\Forza Horizon 5\Content\ForzaHorizon5.exe", &none));
        assert!(is_game_path(r"C:\Riot Games\VALORANT\live\VALORANT.exe", &none));
        // Launchery, instalatory i programy awarii z folderów sklepów.
        assert!(!is_game_path(r"C:\Program Files (x86)\Steam\steam.exe", &none));
        assert!(!is_game_path(r"C:\Riot Games\Riot Client\RiotClientServices.exe", &none));
        assert!(!is_game_path(r"D:\Steam\steamapps\common\Game\UnityCrashHandler64.exe", &none));
        assert!(!is_game_path(r"D:\Steam\steamapps\common\Steamworks Shared\_CommonRedist\vcredist\vc_redist.x64.exe", &none));
        assert!(!is_game_path(r"C:\Program Files\Mozilla Firefox\firefox.exe", &none));
        // Gra znana programowi poza bibliotekami sklepów.
        let known = vec![r"C:\Program Files (x86)\Overwatch\".to_owned()];
        assert!(is_game_path(r"c:/program files (x86)/overwatch/_retail_/Overwatch.exe", &known));
        assert!(!is_game_path(r"C:\Program Files (x86)\Overwatch2\x.exe", &known));
        assert_eq!(file_name(r"D:\Games\a b\Game.exe"), "Game.exe");
    }

    #[test]
    fn hybrid_gpus() {
        assert!(hybrid(&[0x8086, 0x10DE]));
        assert!(hybrid(&[0x1002, 0x1002]));
        assert!(!hybrid(&[0x10DE]));
        // Nieznani producenci (karty wirtualne) się nie liczą.
        assert!(!hybrid(&[0x10DE, 0x1414]));
    }
}
