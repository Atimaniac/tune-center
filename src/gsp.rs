//! NVIDIA > Overclock > System: firmware GSP karty (eksperymentalne).
//!
//! GSP to procesor pomocniczy kart od serii RTX 20; z firmware GSP część
//! pracy sterownika (inicjalizacja i zarządzanie kartą) przechodzi z procesora
//! komputera na kartę. W sterowniku dla Linuksa i FreeBSD NVIDIA używa go
//! domyślnie; w Windows domyślnie nie i tego nie dokumentuje. Włącza go
//! wartość `EnableGpuFirmware` = 1 w kluczu sterownika karty (nazwa opcji z
//! publicznego kodu sterownika: `nv-reg.h`, open-gpu-kernel-modules, MIT).
//! Działa po restarcie komputera.
//!
//! Stan faktyczny podaje oficjalne NVML (`nvmlDeviceGetGspFirmwareMode`,
//! `nvmlDeviceGetGspFirmwareVersion`).
//!
//! Zabezpieczenie: sterownik z tą opcją może nie uruchomić karty albo nie dać
//! obrazu. Dlatego przy włączeniu powstaje zadanie Harmonogramu uruchamiane
//! przy starcie systemu (jako SYSTEM, bez okna). Jeśli w ciągu
//! `CONFIRM_SECS` od startu użytkownik nie potwierdzi w programie, że obraz
//! jest i chce zostawić ustawienie, zadanie przywraca poprzednią wartość -
//! wystarczy wtedy ponownie uruchomić komputer, bez trybu awaryjnego.

use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::tune::reg;

const VALUE: &str = "EnableGpuFirmware";
const STATE_FILE: &str = "gsp.json";
const GUARD_TASK: &str = "TuneCenterGspGuard";
/// Parametr procesu-strażnika (bez okna).
pub const GUARD_ARG: &str = "--gsp-guard";
/// Parametr odinstalowania: cofa zmianę zrobioną przez program (bez okna).
pub const UNINSTALL_ARG: &str = "--gsp-uninstall";
/// Czas od startu systemu na potwierdzenie ustawienia.
pub const CONFIRM_SECS: u64 = 600;
const GUARD_POLL_SECS: u64 = 5;
/// Różnica wyliczonych chwil startu systemu, od której to inny start
/// (wyliczenie z zegara i licznika czasu pracy ma kilka sekund rozrzutu).
const BOOT_TOLERANCE_SECS: u64 = 60;

#[derive(Serialize, Deserialize, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// Program nie zmieniał ustawienia.
    #[default]
    Off,
    /// Włączone, czeka na restart i potwierdzenie.
    Pending,
    /// Potwierdzone przez użytkownika po restarcie.
    Confirmed,
    /// Cofnięte przez strażnika (brak potwierdzenia) - do pokazania raz.
    Reverted,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
struct Saved {
    phase: Phase,
    /// Wartości sprzed zmiany: podklucz karty i wartość (`None` = brak wpisu).
    #[serde(default)]
    originals: Vec<(String, Option<u32>)>,
    /// Chwila startu systemu (sekundy Unix), w którym włączono ustawienie.
    #[serde(default)]
    boot: u64,
}

/// Stan podany przez sterownik (NVML).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Live {
    pub enabled: bool,
    /// Sterownik używa GSP na tej karcie domyślnie.
    pub default_on: bool,
    pub version: Option<String>,
}

/// Wszystko, czego potrzebuje wiersz w zakładce.
#[derive(Clone, Debug, Default)]
pub struct View {
    /// Wartość w rejestrze pierwszej karty NVIDIA.
    pub registry: Option<u32>,
    pub phase: Phase,
    /// Od włączenia komputer został uruchomiony ponownie.
    pub rebooted: bool,
    /// `None` - sterownik nie podaje stanu (brak NVML albo funkcji).
    pub live: Option<Live>,
}

/// Co wiersz ma zaproponować.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Offer {
    /// Przycisk włączenia.
    Enable,
    /// Zapisane, czeka na restart: można tylko cofnąć.
    AwaitReboot,
    /// Po restarcie: zostawić albo cofnąć (biegnie czas strażnika).
    Confirm,
    /// Potwierdzone: przycisk wyłączenia.
    Disable,
}

pub fn offer(phase: Phase, rebooted: bool) -> Offer {
    match (phase, rebooted) {
        (Phase::Pending, false) => Offer::AwaitReboot,
        (Phase::Pending, true) => Offer::Confirm,
        (Phase::Confirmed, _) => Offer::Disable,
        (Phase::Off | Phase::Reverted, _) => Offer::Enable,
    }
}

fn different_boot(saved: u64, now: u64) -> bool {
    saved.abs_diff(now) > BOOT_TOLERANCE_SECS
}

/// Chwila startu systemu w sekundach Unix (zegar minus czas pracy).
fn boot_time() -> u64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    now.saturating_sub(uptime_secs())
}

#[cfg(windows)]
fn uptime_secs() -> u64 {
    // SAFETY: funkcja bez argumentów.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() / 1000 }
}

#[cfg(not(windows))]
fn uptime_secs() -> u64 {
    0
}

fn state_path() -> Option<std::path::PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(STATE_FILE))
}

fn load() -> Saved {
    state_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn store(s: &Saved) -> Result<(), String> {
    let path = state_path().ok_or("brak ścieżki programu / no program path")?;
    let json = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| {
        crate::trf!(
            "Nie udało się zapisać stanu ({e}) - uruchom program jako administrator.",
            "Could not save the state ({e}) - run the program as administrator."
        )
    })
}

#[cfg(windows)]
fn schtasks(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("schtasks")
        .args(args)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn schtasks(_args: &[&str]) -> bool {
    false
}

fn create_guard() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let command = format!("\"{}\" {GUARD_ARG}", exe.display());
    schtasks(&["/Create", "/TN", GUARD_TASK, "/TR", &command, "/SC", "ONSTART", "/RU", "SYSTEM", "/RL", "HIGHEST", "/F"])
}

fn delete_guard() {
    schtasks(&["/Delete", "/TN", GUARD_TASK, "/F"]);
}

/// Podklucze kart NVIDIA w kluczu klasy kart graficznych.
fn keys() -> Vec<String> {
    crate::oled_fix::adapters().into_iter().map(|a| a.key).collect()
}

fn path(key: &str) -> String {
    format!(r"{}\{key}", crate::oled_fix::CLASS)
}

fn denied(e: String) -> String {
    if e.ends_with("błąd 5") || e.ends_with("error 5") {
        tr(
            "Brak uprawnień - uruchom program jako administrator (przycisk w pasku stanu).",
            "Access denied - run the program as administrator (button in the status bar).",
        )
        .to_owned()
    } else {
        e
    }
}

/// Przywraca wartości sprzed zmiany (brak zapisanej = usunięcie wpisu).
fn restore(originals: &[(String, Option<u32>)]) -> Result<(), String> {
    let mut first_error = None;
    for key in keys() {
        let value = originals.iter().find(|(k, _)| *k == key).and_then(|(_, v)| *v);
        if reg::get_dword(reg::HKLM, &path(&key), VALUE) == value {
            continue;
        }
        if let Err(e) = reg::set_dword(reg::HKLM, &path(&key), VALUE, value) {
            first_error.get_or_insert(denied(e));
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Stan podany przez sterownik pierwszej karty NVIDIA.
fn live() -> Option<Live> {
    crate::gpu::nvml::Nvml::load()?.gsp()
}

pub fn view() -> Option<View> {
    let keys = keys();
    let first = keys.first()?;
    let saved = load();
    Some(View {
        registry: reg::get_dword(reg::HKLM, &path(first), VALUE),
        phase: saved.phase,
        rebooted: different_boot(saved.boot, boot_time()),
        live: live(),
    })
}

/// Zapisuje `EnableGpuFirmware` = 1 i ustawia strażnika. Bez strażnika
/// niczego nie zostawia.
pub fn enable() -> Result<String, String> {
    let keys = keys();
    if keys.is_empty() {
        return Err(tr("Nie znaleziono karty NVIDIA w rejestrze.", "No NVIDIA card found in the registry.").into());
    }
    let originals: Vec<(String, Option<u32>)> =
        keys.iter().map(|k| (k.clone(), reg::get_dword(reg::HKLM, &path(k), VALUE))).collect();
    let saved = Saved { phase: Phase::Pending, originals: originals.clone(), boot: boot_time() };
    store(&saved)?;
    let undo = |why: String| {
        let _ = restore(&originals);
        delete_guard();
        let _ = store(&Saved::default());
        Err(why)
    };
    if !create_guard() {
        return undo(
            tr(
                "Nie udało się utworzyć zadania zabezpieczającego (wymagane uprawnienia administratora) - niczego nie zmieniono.",
                "Could not create the safeguard task (administrator rights required) - nothing was changed.",
            )
            .into(),
        );
    }
    for key in &keys {
        if let Err(e) = reg::set_dword(reg::HKLM, &path(key), VALUE, Some(1)) {
            return undo(denied(e));
        }
        if reg::get_dword(reg::HKLM, &path(key), VALUE) != Some(1) {
            return undo(tr("Odczyt po zapisie się nie zgadza - niczego nie zmieniono.", "Read-back after the write does not match - nothing was changed.").into());
        }
    }
    Ok(crate::trf!(
        "GSP zapisane. Uruchom ponownie komputer, a potem w ciągu {} minut od startu systemu potwierdź tutaj, że obraz jest - inaczej ustawienie zostanie cofnięte.",
        "GSP written. Restart the computer, then within {} minutes of system start confirm here that the picture is fine - otherwise the setting is reverted.",
        CONFIRM_SECS / 60
    ))
}

/// Użytkownik zostawia ustawienie: strażnik już go nie cofnie.
pub fn confirm() -> Result<String, String> {
    let mut saved = load();
    saved.phase = Phase::Confirmed;
    store(&saved)?;
    delete_guard();
    Ok(tr("GSP zostaje włączone.", "GSP stays on.").into())
}

/// Przywraca wartość sprzed zmiany i usuwa strażnika.
pub fn disable() -> Result<String, String> {
    let saved = load();
    restore(&saved.originals)?;
    delete_guard();
    store(&Saved::default())?;
    Ok(tr(
        "Przywrócono poprzednie ustawienie GSP. Zmiana zadziała po restarcie komputera.",
        "The previous GSP setting was restored. The change takes effect after the computer restarts.",
    )
    .into())
}

/// Komunikat przy starcie programu: prośba o potwierdzenie albo informacja,
/// że strażnik cofnął ustawienie.
pub fn startup_notice() -> Option<String> {
    let mut saved = load();
    match saved.phase {
        Phase::Pending if different_boot(saved.boot, boot_time()) => Some(crate::trf!(
            "GSP: potwierdź ustawienie w NVIDIA > Overclock > System w ciągu {} minut od startu systemu, inaczej zostanie cofnięte.",
            "GSP: confirm the setting in NVIDIA > Overclock > System within {} minutes of system start, otherwise it is reverted.",
            CONFIRM_SECS / 60
        )),
        Phase::Reverted => {
            saved.phase = Phase::Off;
            saved.originals.clear();
            let _ = store(&saved);
            Some(
                tr(
                    "GSP: ustawienie nie zostało potwierdzone po restarcie i zostało cofnięte. Uruchom ponownie komputer, żeby sterownik wrócił do poprzedniego trybu.",
                    "GSP: the setting was not confirmed after the restart and was reverted. Restart the computer so the driver returns to the previous mode.",
                )
                .into(),
            )
        }
        _ => None,
    }
}

/// Proces-strażnik (start systemu, konto SYSTEM): czeka na potwierdzenie do
/// `CONFIRM_SECS` od startu systemu, potem przywraca poprzednią wartość.
pub fn run_guard() -> i32 {
    loop {
        let saved = load();
        if saved.phase != Phase::Pending {
            delete_guard();
            return 0;
        }
        // Zadanie uruchomione jeszcze w tym samym starcie, w którym włączono
        // ustawienie (np. ręcznie) - nie ma czego pilnować.
        if !different_boot(saved.boot, boot_time()) {
            return 0;
        }
        if uptime_secs() >= CONFIRM_SECS {
            let _ = restore(&saved.originals);
            let _ = store(&Saved { phase: Phase::Reverted, ..saved });
            delete_guard();
            return 0;
        }
        std::thread::sleep(std::time::Duration::from_secs(GUARD_POLL_SECS));
    }
}

/// Odinstalowanie programu: ustawienie włączone przez program wraca do
/// wartości sprzed zmiany (wpis zrobiony poza programem zostaje).
pub fn run_uninstall() -> i32 {
    if load().phase != Phase::Off {
        let _ = disable();
    }
    delete_guard();
    0
}

/// Opis stanu podanego przez sterownik.
pub fn live_text(live: Option<&Live>) -> String {
    match live {
        None => tr("nieznane (sterownik nie podaje)", "unknown (not reported by the driver)").into(),
        Some(Live { enabled: true, version: Some(v), .. }) => crate::trf!("aktywne (firmware {v})", "active (firmware {v})"),
        Some(Live { enabled: true, .. }) => tr("aktywne", "active").into(),
        Some(Live { default_on: true, .. }) => tr("nieaktywne (sterownik używa go domyślnie)", "inactive (the driver uses it by default)").into(),
        Some(_) => tr("nieaktywne", "inactive").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_follow_phase_and_reboot() {
        assert_eq!(offer(Phase::Off, false), Offer::Enable);
        assert_eq!(offer(Phase::Reverted, true), Offer::Enable);
        assert_eq!(offer(Phase::Pending, false), Offer::AwaitReboot);
        assert_eq!(offer(Phase::Pending, true), Offer::Confirm);
        assert_eq!(offer(Phase::Confirmed, true), Offer::Disable);
    }

    #[test]
    fn boot_times_within_tolerance_are_the_same_boot() {
        assert!(!different_boot(1_000_000, 1_000_000 + BOOT_TOLERANCE_SECS));
        assert!(!different_boot(1_000_050, 1_000_000));
        assert!(different_boot(1_000_000, 1_000_000 + BOOT_TOLERANCE_SECS + 1));
    }

    #[test]
    fn state_round_trips_and_old_files_load() {
        let s = Saved { phase: Phase::Pending, originals: vec![("0000".into(), None), ("0001".into(), Some(0))], boot: 42 };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Saved>(&json).unwrap(), s);
        assert_eq!(serde_json::from_str::<Saved>(r#"{"phase":"Confirmed"}"#).unwrap().phase, Phase::Confirmed);
    }
}
