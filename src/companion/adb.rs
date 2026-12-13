//! Połączenie z tabletem po USB: `adb reverse tcp:PORT tcp:PORT` sprawia, że
//! `localhost:PORT` na tablecie prowadzi kablem do serwera na tym komputerze.
//! Wątek co 3 s sprawdza podłączone urządzenia i zakłada przekierowanie tym,
//! które go nie mają (po ponownym podłączeniu kabla `adb` je zapomina).
//! Potrzebny jest `adb.exe` (Android SDK Platform Tools) i włączone
//! debugowanie USB na tablecie.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Stan połączenia USB do pokazania w programie.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Off,
    /// Szukanie `adb` i urządzeń.
    Starting,
    /// Nie znaleziono `adb.exe`.
    NoAdb,
    /// `adb` działa, ale żadne urządzenie nie jest podłączone.
    NoDevice,
    /// Tablet podłączony, ale trzeba na nim zezwolić na debugowanie USB.
    Unauthorized,
    /// Przekierowanie działa na tych urządzeniach (numery seryjne).
    Connected(Vec<String>),
    Error(String),
}

/// Urządzenie z listy `adb devices`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    /// "device" (gotowe), "unauthorized", "offline"...
    pub state: String,
}

/// Lista urządzeń z wyniku `adb devices`.
pub fn parse_devices(out: &str) -> Vec<Device> {
    out.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("List of devices") && !l.starts_with('*'))
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            let serial = parts.next()?.to_owned();
            let state = parts.next()?.to_owned();
            Some(Device { serial, state })
        })
        .collect()
}

/// Czy wynik `adb reverse --list` zawiera przekierowanie portu `port`.
pub fn has_reverse(out: &str, port: u16) -> bool {
    let rule = format!("tcp:{port} tcp:{port}");
    out.lines().any(|l| l.trim_end().ends_with(&rule))
}

/// Miejsca, w których szukamy `adb.exe`: obok programu, w Android SDK
/// użytkownika, a na końcu w PATH.
fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        out.push(dir.join("adb").join("adb.exe"));
        out.push(dir.join("platform-tools").join("adb.exe"));
        out.push(dir.join("adb.exe"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        out.push(PathBuf::from(local).join("Android").join("Sdk").join("platform-tools").join("adb.exe"));
    }
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(sdk) = std::env::var_os(var) {
            out.push(PathBuf::from(sdk).join("platform-tools").join("adb.exe"));
        }
    }
    out.push(PathBuf::from("adb"));
    out
}

fn run(adb: &Path, args: &[&str]) -> std::io::Result<Output> {
    let mut cmd = Command::new(adb);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.output()
}

fn find_adb() -> Option<PathBuf> {
    candidates().into_iter().find(|p| (!p.is_absolute() || p.is_file()) && run(p, &["version"]).is_ok_and(|o| o.status.success()))
}

#[derive(Default)]
struct Shared {
    /// Port do przekierowania; `None` - wyłączone.
    want: Option<u16>,
    state: State,
}

/// Wątek pilnujący przekierowania na podłączonych tabletach.
pub struct Usb {
    shared: Arc<Mutex<Shared>>,
}

impl Usb {
    pub fn start() -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let worker = shared.clone();
        crate::spawn("companion-adb", move || work(&worker));
        Self { shared }
    }

    /// Włącza przekierowanie portu `port` albo je wyłącza (`None`).
    pub fn set(&self, port: Option<u16>) {
        if let Ok(mut s) = self.shared.lock() {
            if s.want != port {
                s.want = port;
                s.state = if port.is_some() { State::Starting } else { State::Off };
            }
        }
    }

    pub fn state(&self) -> State {
        self.shared.lock().map(|s| s.state.clone()).unwrap_or_default()
    }
}

fn work(shared: &Mutex<Shared>) {
    let mut adb: Option<PathBuf> = None;
    // Port przekierowany ostatnio - do usunięcia po wyłączeniu lub zmianie.
    let mut applied: Option<u16> = None;
    let mut first = true;
    loop {
        if !first {
            // Każdy obieg uruchamia adb.exe dwa razy: przy działającym połączeniu
            // w trakcie gry wystarczy co pół minuty.
            let connected = shared.lock().is_ok_and(|s| matches!(s.state, State::Connected(_)));
            let rounds = if connected && crate::bridge::GAME.load(std::sync::atomic::Ordering::Relaxed) { 10 } else { 1 };
            for _ in 0..rounds {
                std::thread::sleep(Duration::from_secs(3));
                if shared.lock().map(|s| s.want).unwrap_or(None) != applied {
                    break;
                }
            }
        }
        first = false;
        let want = shared.lock().map(|s| s.want).unwrap_or(None);
        if let (Some(path), Some(old)) = (&adb, applied) {
            if want != Some(old) {
                let _ = run(path, &["reverse", "--remove", &format!("tcp:{old}")]);
                applied = None;
            }
        }
        let Some(port) = want else { continue };
        if adb.is_none() {
            adb = find_adb();
        }
        let state = match &adb {
            None => State::NoAdb,
            Some(path) => match connect(path, port) {
                Ok(state) => {
                    applied = Some(port);
                    state
                }
                Err(e) => {
                    // `adb` mógł zostać usunięty albo przeniesiony.
                    adb = None;
                    State::Error(e)
                }
            },
        };
        if let Ok(mut s) = shared.lock() {
            // Ustawienia mogły się zmienić w trakcie - stan tylko dla aktualnego portu.
            if s.want == Some(port) {
                s.state = state;
            }
        }
    }
}

/// Jeden obieg: urządzenia i ich przekierowania.
fn connect(adb: &Path, port: u16) -> Result<State, String> {
    let out = run(adb, &["devices"]).map_err(|e| e.to_string())?;
    let devices = parse_devices(&String::from_utf8_lossy(&out.stdout));
    let ready: Vec<&Device> = devices.iter().filter(|d| d.state == "device").collect();
    if ready.is_empty() {
        return Ok(if devices.iter().any(|d| d.state == "unauthorized") { State::Unauthorized } else { State::NoDevice });
    }
    let rule = format!("tcp:{port}");
    let mut connected = Vec::new();
    let mut error = None;
    for d in ready {
        let list = run(adb, &["-s", &d.serial, "reverse", "--list"]).map_err(|e| e.to_string())?;
        if has_reverse(&String::from_utf8_lossy(&list.stdout), port) {
            connected.push(d.serial.clone());
            continue;
        }
        let out = run(adb, &["-s", &d.serial, "reverse", &rule, &rule]).map_err(|e| e.to_string())?;
        if out.status.success() {
            connected.push(d.serial.clone());
        } else {
            let text = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            error = Some(if text.is_empty() { format!("adb reverse: {}", out.status) } else { text });
        }
    }
    Ok(match (connected.is_empty(), error) {
        (true, Some(e)) => State::Error(e),
        _ => State::Connected(connected),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices() {
        let out = "* daemon not running; starting now at tcp:5037\n* daemon started successfully\nList of devices attached\nR52N80ABCDE\tdevice\n0123456789\tunauthorized\n\n";
        assert_eq!(
            parse_devices(out),
            vec![
                Device { serial: "R52N80ABCDE".into(), state: "device".into() },
                Device { serial: "0123456789".into(), state: "unauthorized".into() },
            ]
        );
        assert!(parse_devices("List of devices attached\r\n\r\n").is_empty());
    }

    #[test]
    fn reverse_list() {
        assert!(has_reverse("R52N80ABCDE tcp:47800 tcp:47800\n", 47800));
        assert!(has_reverse("UsbFfs tcp:47800 tcp:47800\r\n", 47800));
        assert!(!has_reverse("R52N80ABCDE tcp:47801 tcp:47801\n", 47800));
        assert!(!has_reverse("", 47800));
    }
}
