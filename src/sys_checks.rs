//! Stan komputera ważny dla zacięć, sprawdzany raz albo rzadko w trakcie
//! pomiaru FPS (nie przy każdym zacięciu):
//!
//! - monitory pośrednie (DisplayLink, wirtualne ekrany Parsec/Sunshine/
//!   spacedesk) - wymuszają składanie obrazu i kopie klatek,
//! - gra ograniczona przez Windows (tryb wydajności / EcoQoS),
//! - znane błędy sterowników karty, które powodują zacięcia,
//! - dysk talerzowy w komputerze, Wi-Fi 2,4 GHz razem z Bluetooth.

/// Znany błąd sterownika: producent, wersje (od, do włącznie, jako liczba
/// 100 * wersja główna + podwersja, np. 61047), warunek na nazwę karty, opis.
struct Issue {
    nvidia: bool,
    from: u32,
    to: u32,
    gpu: &'static str,
    pl: &'static str,
    en: &'static str,
}

/// Z notatek do wydań sterowników (lista „Open Issues” / poprawki w hotfixach).
const ISSUES: [Issue; 5] = [
    Issue { nvidia: true, from: 61047, to: 61047, gpu: "RTX 40", pl: "NVIDIA 610.47: zacinanie G-SYNC na kartach RTX 40 z częścią monitorów (poprawione w 610.52)", en: "NVIDIA 610.47: G-SYNC stutter on RTX 40 cards with some monitors (fixed in 610.52)" },
    Issue { nvidia: true, from: 0, to: 57639, gpu: "", pl: "NVIDIA przed 576.40: zacinanie na części telewizorów LG przy niskim odświeżaniu z G-SYNC", en: "NVIDIA before 576.40: stutter on some LG TVs at low refresh rates with G-SYNC" },
    Issue { nvidia: true, from: 57216, to: 57216, gpu: "", pl: "NVIDIA 572.16: włączona nakładka wydajności NVIDIA App powoduje zacięcia w grach", en: "NVIDIA 572.16: the NVIDIA App performance overlay causes stutter in games" },
    Issue { nvidia: true, from: 56070, to: 56070, gpu: "", pl: "NVIDIA 560.70: włączona nakładka wydajności NVIDIA App powoduje zacięcia w grach", en: "NVIDIA 560.70: the NVIDIA App performance overlay causes stutter in games" },
    Issue { nvidia: false, from: 2_506_002, to: 2_506_002, gpu: "", pl: "AMD 25.6.2: zacinanie przy Alt+Tab podczas transmisji do Discorda na kilku monitorach", en: "AMD 25.6.2: stutter on Alt+Tab while streaming to Discord with several monitors" },
];

/// Wersja sterownika NVIDIA z wersji pliku Windows (np. 32.0.16.2147 ->
/// 621.47 -> 62147): ostatnia cyfra trzeciej części i czwarta część.
pub fn nvidia_version(windows: &str) -> Option<u32> {
    let parts: Vec<&str> = windows.trim().split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let third = parts[2].chars().last()?.to_digit(10)?;
    let fourth: u32 = parts[3].parse().ok()?;
    (fourth < 10_000).then_some(third * 10_000 + fourth)
}

/// Wersja Adrenalin (np. "25.6.2") jako liczba 25 06 002.
pub fn amd_version(text: &str) -> Option<u32> {
    let mut it = text.trim().split('.').map(|p| p.parse::<u32>().ok());
    let (a, b, c) = (it.next()??, it.next()??, it.next().flatten().unwrap_or(0));
    Some(a * 100_000 + b * 1_000 + c)
}

/// Znane błędy pasujące do sterownika i karty.
pub fn matching(nvidia: Option<u32>, amd: Option<u32>, gpu_name: &str) -> Vec<String> {
    ISSUES
        .iter()
        .filter(|i| match (i.nvidia, nvidia, amd) {
            (true, Some(v), _) => (i.from..=i.to).contains(&v),
            (false, _, Some(v)) => (i.from..=i.to).contains(&v),
            _ => false,
        })
        .filter(|i| i.gpu.is_empty() || gpu_name.contains(i.gpu))
        .map(|i| crate::i18n::tr(i.pl, i.en).to_owned())
        .collect()
}

#[cfg(windows)]
mod sys {
    use crate::tune::reg::{self, HKLM};

    const DISPLAY_CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

    /// Sterowniki kart: (producent, wersja Windows, wersja Radeon, nazwa).
    fn adapters() -> Vec<(String, String, String, String)> {
        (0..16)
            .filter_map(|i| {
                let path = format!(r"{DISPLAY_CLASS}\{i:04}");
                let provider = reg::get_string(HKLM, &path, "ProviderName")?;
                let version = reg::get_string(HKLM, &path, "DriverVersion").unwrap_or_default();
                let radeon = reg::get_string(HKLM, &path, "RadeonSoftwareVersion").unwrap_or_default();
                let name = reg::get_string(HKLM, &path, "DriverDesc").unwrap_or_default();
                Some((provider, version, radeon, name))
            })
            .collect()
    }

    /// Wersja zainstalowanego sterownika NVIDIA (np. 62147 dla 621.47).
    pub fn nvidia_driver() -> Option<u32> {
        adapters()
            .into_iter()
            .find(|(provider, ..)| provider.to_ascii_lowercase().contains("nvidia"))
            .and_then(|(_, version, ..)| super::nvidia_version(&version))
    }

    /// Znane błędy zainstalowanych sterowników kart.
    pub fn driver_issues() -> Vec<String> {
        let mut out = Vec::new();
        for (provider, version, radeon, name) in adapters() {
            let p = provider.to_ascii_lowercase();
            let nvidia = p.contains("nvidia").then(|| super::nvidia_version(&version)).flatten();
            let amd = (p.contains("amd") || p.contains("advanced micro")).then(|| super::amd_version(&radeon)).flatten();
            for i in super::matching(nvidia, amd, &name) {
                if !out.contains(&i) {
                    out.push(i);
                }
            }
        }
        out
    }

    /// Aktywne monitory pośrednie (DisplayLink, ekrany wirtualne):
    /// QueryDisplayConfig, outputTechnology 16 (INDIRECT_WIRED) albo 17
    /// (INDIRECT_VIRTUAL).
    pub fn indirect_displays() -> usize {
        use windows::Win32::Devices::Display::*;
        use windows::Win32::Foundation::ERROR_SUCCESS;
        // SAFETY: bufory o rozmiarach zwróconych przez GetDisplayConfigBufferSizes.
        unsafe {
            let (mut np, mut nm) = (0u32, 0u32);
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != ERROR_SUCCESS {
                return 0;
            }
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
            if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None) != ERROR_SUCCESS {
                return 0;
            }
            paths.truncate(np as usize);
            paths.iter().filter(|p| matches!(p.targetInfo.outputTechnology.0, 16 | 17)).count()
        }
    }

    /// Windows ogranicza szybkość procesu (EcoQoS / tryb wydajności):
    /// PROCESS_POWER_THROTTLING_STATE z bitem EXECUTION_SPEED w obu maskach.
    pub fn ecoqos(pid: u32) -> bool {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::*;
        // SAFETY: uchwyt zamykany niżej; struktura o rozmiarze podanym w wywołaniu.
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
            let mut state = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ..Default::default() };
            let ok = GetProcessInformation(h, ProcessPowerThrottling, &mut state as *mut _ as *mut _, size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32).is_ok();
            let _ = CloseHandle(h);
            ok && state.ControlMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0 && state.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0
        }
    }

    /// Dysk talerzowy w komputerze i ryzyko Wi-Fi 2,4 GHz razem z Bluetooth
    /// (jedno zapytanie PowerShell; wywoływane raz w tle pomiaru).
    pub fn hdd_and_coex() -> (bool, bool) {
        let script = "$h = @(Get-PhysicalDisk -ErrorAction SilentlyContinue | Where-Object MediaType -eq 'HDD').Count; \
            $b = @(Get-PnpDevice -PresentOnly -Status OK -ErrorAction SilentlyContinue | Where-Object { $_.InstanceId -match '^BTH(ENUM|LE)\\\\' -and $_.Class -in 'AudioEndpoint','MEDIA','HIDClass','Mouse','Keyboard' }).Count; \
            \"$h $b\"";
        let out = crate::tune::powershell(script).unwrap_or_default();
        let mut it = out.split_whitespace().map(|v| v.parse::<u32>().unwrap_or(0));
        let (hdd, bt) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
        let g24 = crate::hwtest::net::link().ok().and_then(|l| l.radio).is_some_and(|r| r.band == Some(crate::hwtest::net::Band::G24));
        (hdd > 0, g24 && bt > 0)
    }
}

#[cfg(windows)]
pub use sys::{driver_issues, ecoqos, hdd_and_coex, indirect_displays, nvidia_driver};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn driver_versions_and_issues() {
        assert_eq!(nvidia_version("32.0.16.2147"), Some(62147));
        assert_eq!(nvidia_version("32.0.16.1047"), Some(61047));
        assert_eq!(nvidia_version("bad"), None);
        assert_eq!(amd_version("25.6.2"), Some(2_506_002));
        assert!(matching(Some(62147), None, "NVIDIA GeForce RTX 5070").is_empty());
        assert_eq!(matching(Some(61047), None, "NVIDIA GeForce RTX 4070").len(), 1);
        assert!(matching(Some(61047), None, "NVIDIA GeForce RTX 5070").is_empty());
        assert_eq!(matching(Some(57000), None, "x").len(), 1);
        assert_eq!(matching(None, Some(2_506_002), "AMD Radeon").len(), 1);
    }
}

/// Odczyty na tym komputerze: `cargo test sys_checks_live -- --ignored --nocapture`.
#[cfg(all(test, windows))]
mod live {
    #[test]
    #[ignore]
    fn sys_checks_live() {
        eprintln!("driver issues {:?}", super::driver_issues());
        eprintln!("indirect displays {}", super::indirect_displays());
        eprintln!("ecoqos (self) {}", super::ecoqos(std::process::id()));
        eprintln!("hdd, coex {:?}", super::hdd_and_coex());
    }
}
