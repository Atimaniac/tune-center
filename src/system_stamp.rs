//! Znacznik wersji systemu: kompilacja Windows i wersje sterowników karty
//! graficznej oraz sieciowej (sam odczyt rejestru).
//!
//! Aktualizacja Windows albo sterownika potrafi po cichu przywrócić ustawienia
//! domyślne (Auto Tune) i unieważnia skompilowane shadery (Tune Mark). Zmiana
//! znacznika mówi, że trzeba to sprawdzić od nowa.

#[cfg(windows)]
mod sys {
    use crate::tune::reg;

    const VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    const CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class";
    const DISPLAY: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";
    const NET: &str = "{4d36e972-e325-11ce-bfc1-08002be10318}";

    fn windows() -> String {
        let build = reg::get_string(reg::HKLM, VERSION, "CurrentBuildNumber").unwrap_or_default();
        // Data instalacji zmienia się przy aktualizacji do nowej wersji systemu.
        let installed = reg::get_dword(reg::HKLM, VERSION, "InstallDate").unwrap_or(0);
        format!("{build}/{installed}")
    }

    fn drivers(class: &str) -> Vec<String> {
        let root = format!(r"{CLASS}\{class}");
        reg::subkeys(reg::HKLM, &root)
            .into_iter()
            .filter(|k| k.len() == 4 && k.bytes().all(|b| b.is_ascii_digit()))
            .filter_map(|k| {
                let path = format!(r"{root}\{k}");
                let name = reg::get_string(reg::HKLM, &path, "MatchingDeviceId")?;
                // Tylko prawdziwe urządzenia - karty wirtualne (VPN) pojawiają się i znikają.
                name.to_ascii_lowercase().starts_with(r"pci\").then_some(())?;
                Some(format!("{name}={}", reg::get_string(reg::HKLM, &path, "DriverVersion").unwrap_or_default()))
            })
            .collect()
    }

    pub fn full() -> String {
        let ubr = reg::get_dword(reg::HKLM, VERSION, "UBR").unwrap_or(0);
        super::join(&format!("{}.{ubr}", windows()), [drivers(DISPLAY), drivers(NET)].concat())
    }

    pub fn graphics() -> String {
        super::join(&windows(), drivers(DISPLAY))
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn full() -> String {
        String::new()
    }
    pub fn graphics() -> String {
        String::new()
    }
}

/// Windows (z numerem poprawki), sterowniki karty graficznej i sieciowej.
pub use sys::full;
/// Windows (bez numeru poprawki) i sterowniki karty graficznej.
pub use sys::graphics;

/// Kolejność kluczy w rejestrze nie ma znaczenia, a wpisy po tej samej karcie
/// w innym gnieździe się powtarzają.
#[cfg_attr(not(windows), allow(dead_code))]
fn join(windows: &str, mut drivers: Vec<String>) -> String {
    drivers.sort();
    drivers.dedup();
    std::iter::once(windows.to_owned()).chain(drivers).collect::<Vec<_>>().join("|")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_ignores_order_and_repeats() {
        let v = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(join("1", v(&["b=2", "a=1", "b=2"])), join("1", v(&["a=1", "b=2"])));
        assert_ne!(join("1", v(&["a=1"])), join("1", v(&["a=2"])));
        assert_ne!(join("1", v(&["a=1"])), join("2", v(&["a=1"])));
    }

    #[cfg(windows)]
    #[test]
    fn stamp_is_stable() {
        assert_eq!((full(), graphics()), (full(), graphics()));
        assert!(!graphics().starts_with('/'), "no Windows build: {}", graphics());
    }
}
