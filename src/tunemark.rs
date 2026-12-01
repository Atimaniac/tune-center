//! Tune Mark: test karty graficznej jako osobny program (Unreal Engine 5),
//! pobierany na żądanie i uruchamiany z zakładki BENCH.
//!
//! Pobieranie. Opis paczki leży pod stałym adresem `MANIFEST_URL` (plik
//! `tunemark.json` w wydaniu `tunemark` repozytorium programu):
//!
//! ```json
//! { "version": "1.0.0",
//!   "url": "https://github.com/Atimaniac/tune-center/releases/download/tunemark/TuneMark-1.0.0.zip",
//!   "sha256": "<64 znaki szesnastkowe>",
//!   "size": 1234567890,
//!   "exe": "TuneMark.exe" }
//! ```
//!
//! Paczka to archiwum TAR (`.tar`, `.tar.gz`, `.tgz`) albo ZIP; `exe` to
//! ścieżka programu wewnątrz archiwum. Rozpakowuje je `tar.exe` z Windows,
//! który sam rozpoznaje format (kompresje xz i zstd zna dopiero w Windows 11,
//! dlatego ich nie przyjmujemy).
//! Program przyjmuje tylko adresy HTTPS z wydań własnego repozytorium,
//! sprawdza SHA-256 pobranego pliku i dopiero wtedy rozpakowuje go do
//! `%LOCALAPPDATA%\TuneCenter\TuneMark\app`. Wydanie `tunemark` musi być
//! oznaczone jako wstępne (pre-release) - inaczej aktualizacja programu
//! wzięłaby je za najnowszą wersję Tune Center.
//!
//! Uruchomienie. Test dostaje argument `-TuneCenterResult=<ścieżka>` i przed
//! zakończeniem zapisuje pod tą ścieżką wynik w JSON:
//!
//! ```json
//! { "score": 12345, "avg_fps": 87.4, "low1_fps": 61.2, "version": "1.0.0" }
//! ```
//!
//! Wymagane jest tylko `score`. Temperaturę i moc karty w trakcie testu
//! zbiera Tune Center (odczyty co sekundę).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::i18n::tr;

pub const MANIFEST_URL: &str = "https://github.com/Atimaniac/tune-center/releases/download/tunemark/tunemark.json";
/// Paczka może pochodzić tylko z wydań repozytorium programu.
const TRUSTED_PREFIX: &str = "https://github.com/atimaniac/tune-center/releases/download/";
const RESULT_ARG: &str = "-TuneCenterResult=";
const POLL: Duration = Duration::from_millis(250);
/// Rozszerzenia paczek, które rozpakuje `tar.exe` z Windows 10 i 11.
const ARCHIVES: [&str; 4] = [".tar", ".tar.gz", ".tgz", ".zip"];

/// Opis paczki z hostingu.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Manifest {
    pub version: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
    pub exe: String,
}

/// Czyta opis paczki i odrzuca wszystko, czego program nie powinien pobrać
/// ani uruchomić.
pub fn parse_manifest(json: &str) -> Result<Manifest, String> {
    let bad = |what: &str| crate::trf!("opis testu: {what}", "benchmark manifest: {what}");
    let m: Manifest = serde_json::from_str(json).map_err(|e| bad(&e.to_string()))?;
    let url = m.url.to_ascii_lowercase();
    let name = url.strip_prefix(TRUSTED_PREFIX).unwrap_or("");
    let plain = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let trusted = match name.split_once('/') {
        Some((tag, file)) => plain(tag) && plain(file) && !file.contains("..") && ARCHIVES.iter().any(|ext| file.ends_with(ext)),
        None => false,
    };
    if !trusted {
        return Err(bad(tr("adres spoza wydań programu", "address outside the program's releases")));
    }
    if m.sha256.len() != 64 || !m.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(bad(tr("zła suma SHA-256", "bad SHA-256 checksum")));
    }
    // Ścieżka względna wewnątrz paczki: bez dysku, bez "..", bez pustych części.
    let inside = m.exe.split(['/', '\\']).all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(':'));
    if !inside || !m.exe.to_ascii_lowercase().ends_with(".exe") {
        return Err(bad(tr("zła ścieżka programu", "bad program path")));
    }
    if crate::update::parse_version(&m.version).is_none() {
        return Err(bad(tr("zły numer wersji", "bad version number")));
    }
    Ok(m)
}

/// Wynik zapisany przez test.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct RunResult {
    pub score: f64,
    #[serde(default)]
    pub avg_fps: Option<f64>,
    #[serde(default)]
    pub low1_fps: Option<f64>,
    #[serde(default)]
    pub version: Option<String>,
}

pub fn parse_result(json: &str) -> Result<RunResult, String> {
    // Unreal zapisuje pliki tekstowe ze znacznikiem BOM.
    let r: RunResult = serde_json::from_str(json.trim_start_matches('\u{feff}'))
        .map_err(|e| crate::trf!("plik wyniku: {e}", "result file: {e}"))?;
    let ok = |v: f64| v.is_finite() && v > 0.0;
    if !ok(r.score) || r.avg_fps.is_some_and(|v| !ok(v)) || r.low1_fps.is_some_and(|v| !ok(v)) {
        return Err(tr("plik wyniku ma nieprawidłowe liczby", "the result file has invalid numbers").into());
    }
    Ok(r)
}

/// Zapisany wynik (historia w ustawieniach).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Record {
    pub when: String,
    #[serde(default)]
    pub gpu: String,
    #[serde(default)]
    pub version: String,
    pub score: f64,
    #[serde(default)]
    pub avg_fps: Option<f64>,
    #[serde(default)]
    pub low1_fps: Option<f64>,
    #[serde(default)]
    pub temp_max: Option<f32>,
    #[serde(default)]
    pub watts_avg: Option<f32>,
}

/// Zainstalowana paczka (`installed.json` w folderze testu).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Installed {
    version: String,
    exe: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    /// Testu nie ma na tym komputerze.
    #[default]
    Missing,
    /// Pobieranie opisu paczki.
    Fetching,
    Downloading {
        done: u64,
        total: u64,
    },
    Verifying,
    Unpacking,
    /// Zainstalowany, gotowy do uruchomienia.
    Ready,
    Running,
    /// Test zakończony wynikiem (`State::result`).
    Done,
    Failed(String),
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub phase: Phase,
    /// Wersja zainstalowanego testu.
    pub version: Option<String>,
    pub result: Option<RunResult>,
    /// Odczyty karty w trakcie testu.
    pub temp_max: Option<f32>,
    watts_sum: f32,
    watts_count: u32,
}

impl State {
    pub fn installed(&self) -> bool {
        self.version.is_some()
    }

    /// Trwa pobieranie albo test.
    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Fetching | Phase::Downloading { .. } | Phase::Verifying | Phase::Unpacking | Phase::Running)
    }

    pub fn running(&self) -> bool {
        self.phase == Phase::Running
    }

    pub fn watts_avg(&self) -> Option<f32> {
        (self.watts_count > 0).then(|| self.watts_sum / self.watts_count as f32)
    }

    /// Postęp pobierania 0..1.
    pub fn progress(&self) -> f32 {
        match self.phase {
            Phase::Downloading { done, total } if total > 0 => (done as f32 / total as f32).min(1.0),
            Phase::Verifying | Phase::Unpacking | Phase::Ready | Phase::Done => 1.0,
            _ => 0.0,
        }
    }
}

fn dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("TuneCenter").join("TuneMark"))
}

fn installed() -> Option<(Installed, PathBuf)> {
    let dir = dir()?;
    let text = std::fs::read_to_string(dir.join("installed.json")).ok()?;
    let info: Installed = serde_json::from_str(&text).ok()?;
    let exe = dir.join("app").join(&info.exe);
    exe.is_file().then_some((info, exe))
}

fn hidden(program: &str) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn https(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd.args(["-sS", "-L", "--fail", "--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "15", "-H", "User-Agent: TuneCenter"])
}

fn fetch_manifest() -> Result<Manifest, String> {
    let mut cmd = crate::update::curl();
    let out = https(&mut cmd)
        .args(["--max-time", "20", MANIFEST_URL])
        .output()
        .map_err(|e| crate::trf!("nie udało się uruchomić curl ({e})", "could not run curl ({e})"))?;
    if !out.status.success() {
        return Err(tr("test nie jest jeszcze dostępny do pobrania albo brak połączenia", "the benchmark is not available for download yet, or there is no connection").into());
    }
    parse_manifest(&String::from_utf8_lossy(&out.stdout))
}

/// SHA-256 pliku jako małe litery szesnastkowe.
#[cfg(windows)]
fn sha256(path: &Path) -> Result<String, String> {
    use std::io::Read;
    use windows::Win32::Security::Cryptography::{
        BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData,
        BCryptOpenAlgorithmProvider, BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
        BCRYPT_SHA256_ALGORITHM,
    };
    let fail = |what: &str| format!("SHA-256: {what}");
    let mut file = std::fs::File::open(path).map_err(|e| fail(&e.to_string()))?;
    // SAFETY: uchwyty algorytmu i skrótu żyją do końca funkcji i są zwalniane
    // na każdej ścieżce; bufory mają podane długości.
    unsafe {
        let mut alg = BCRYPT_ALG_HANDLE::default();
        BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_SHA256_ALGORITHM, None, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0))
            .ok()
            .map_err(|e| fail(&e.to_string()))?;
        let mut hash = BCRYPT_HASH_HANDLE::default();
        let result = (|| {
            BCryptCreateHash(alg, &mut hash, None, None, 0).ok().map_err(|e| fail(&e.to_string()))?;
            let mut buf = vec![0u8; 1 << 20];
            loop {
                let n = file.read(&mut buf).map_err(|e| fail(&e.to_string()))?;
                if n == 0 {
                    break;
                }
                BCryptHashData(hash, &buf[..n], 0).ok().map_err(|e| fail(&e.to_string()))?;
            }
            let mut out = [0u8; 32];
            BCryptFinishHash(hash, &mut out, 0).ok().map_err(|e| fail(&e.to_string()))?;
            Ok(out.iter().map(|b| format!("{b:02x}")).collect::<String>())
        })();
        if !hash.is_invalid() {
            let _ = BCryptDestroyHash(hash);
        }
        let _ = BCryptCloseAlgorithmProvider(alg, 0);
        result
    }
}

#[cfg(not(windows))]
fn sha256(_path: &Path) -> Result<String, String> {
    Err("SHA-256: tylko Windows".into())
}

/// Uruchomienie testu i pobieranie w tle.
pub struct TuneMark {
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
}

impl TuneMark {
    pub fn new() -> Self {
        let version = installed().map(|(i, _)| i.version);
        let phase = if version.is_some() { Phase::Ready } else { Phase::Missing };
        Self { state: Arc::new(Mutex::new(State { phase, version, ..Default::default() })), stop: Arc::default() }
    }

    pub fn state(&self) -> State {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Przerywa pobieranie albo zamyka test.
    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    /// Co sekundę z `App::logic`: temperatura i moc karty w trakcie testu.
    pub fn observe(&self, temp: Option<f32>, watts: Option<f32>) {
        let Ok(mut s) = self.state.lock() else { return };
        if !s.running() {
            return;
        }
        if let Some(t) = temp {
            s.temp_max = Some(s.temp_max.map_or(t, |m| m.max(t)));
        }
        if let Some(w) = watts {
            s.watts_sum += w;
            s.watts_count += 1;
        }
    }

    fn set(state: &Arc<Mutex<State>>, phase: Phase) {
        if let Ok(mut s) = state.lock() {
            s.phase = phase;
        }
    }

    /// Pobiera, sprawdza i rozpakowuje test.
    pub fn download(&self, wake: impl Fn() + Send + Sync + 'static) {
        if self.state().busy() {
            return;
        }
        self.stop.store(false, Relaxed);
        let (state, stop) = (self.state.clone(), self.stop.clone());
        Self::set(&state, Phase::Fetching);
        std::thread::spawn(move || {
            let result = install(&state, &stop, &wake);
            if let Ok(mut s) = state.lock() {
                match result {
                    Ok(version) => {
                        s.version = Some(version);
                        s.phase = Phase::Ready;
                    }
                    Err(e) => {
                        s.phase = if stop.load(Relaxed) {
                            if s.installed() { Phase::Ready } else { Phase::Missing }
                        } else {
                            Phase::Failed(e)
                        };
                    }
                }
            }
            wake();
        });
    }

    /// Uruchamia zainstalowany test i czeka na jego wynik.
    pub fn run(&self, wake: impl Fn() + Send + Sync + 'static) {
        if self.state().busy() {
            return;
        }
        let Some((info, exe)) = installed() else {
            if let Ok(mut s) = self.state.lock() {
                s.version = None;
                s.phase = Phase::Missing;
            }
            return;
        };
        self.stop.store(false, Relaxed);
        let (state, stop) = (self.state.clone(), self.stop.clone());
        if let Ok(mut s) = state.lock() {
            *s = State { phase: Phase::Running, version: Some(info.version), ..Default::default() };
        }
        std::thread::spawn(move || {
            let result = launch(&exe, &stop, &wake);
            if let Ok(mut s) = state.lock() {
                match result {
                    Ok(Some(r)) => {
                        s.result = Some(r);
                        s.phase = Phase::Done;
                    }
                    // Zamknięty przez użytkownika.
                    Ok(None) => s.phase = Phase::Ready,
                    Err(e) => s.phase = Phase::Failed(e),
                }
            }
            wake();
        });
    }
}

impl Drop for TuneMark {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Czeka na proces, budząc interfejs; `true`, gdy zakończył się kodem 0.
/// Przerwanie (`stop`) zabija proces i zwraca `None`.
fn wait(child: &mut std::process::Child, stop: &AtomicBool, mut tick: impl FnMut()) -> Option<bool> {
    loop {
        if stop.load(Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.success()),
            Ok(None) => {}
            Err(_) => return Some(false),
        }
        tick();
        std::thread::sleep(POLL);
    }
}

fn install(state: &Arc<Mutex<State>>, stop: &AtomicBool, wake: &(impl Fn() + Send + Sync)) -> Result<String, String> {
    let cancelled = || tr("przerwano", "cancelled").to_owned();
    let io = |e: std::io::Error| e.to_string();
    let manifest = fetch_manifest()?;
    let dir = dir().ok_or_else(|| tr("brak folderu danych programu", "no program data folder").to_owned())?;
    std::fs::create_dir_all(&dir).map_err(io)?;
    // Nazwa bez znaczenia: tar rozpoznaje format po zawartości.
    let zip = dir.join("download.pkg");
    let _ = std::fs::remove_file(&zip);

    TuneMark::set(state, Phase::Downloading { done: 0, total: manifest.size });
    wake();
    let mut cmd = crate::update::curl();
    let mut child = https(&mut cmd)
        .arg("-o")
        .arg(&zip)
        .arg(&manifest.url)
        .spawn()
        .map_err(|e| crate::trf!("nie udało się uruchomić curl ({e})", "could not run curl ({e})"))?;
    let downloaded = wait(&mut child, stop, || {
        let done = std::fs::metadata(&zip).map(|m| m.len()).unwrap_or(0);
        TuneMark::set(state, Phase::Downloading { done, total: manifest.size });
        wake();
    });
    let fail = |text: String| {
        let _ = std::fs::remove_file(&zip);
        Err(text)
    };
    match downloaded {
        None => return fail(cancelled()),
        Some(false) => return fail(tr("pobieranie nie powiodło się", "the download failed").into()),
        Some(true) => {}
    }

    TuneMark::set(state, Phase::Verifying);
    wake();
    match sha256(&zip) {
        Ok(sum) if sum.eq_ignore_ascii_case(&manifest.sha256) => {}
        Ok(_) => return fail(tr("pobrany plik ma inną sumę SHA-256 niż w opisie - odrzucono", "the downloaded file's SHA-256 differs from the manifest - rejected").into()),
        Err(e) => return fail(e),
    }

    TuneMark::set(state, Phase::Unpacking);
    wake();
    let app = dir.join("app");
    let _ = std::fs::remove_file(dir.join("installed.json"));
    let _ = std::fs::remove_dir_all(&app);
    std::fs::create_dir_all(&app).map_err(io)?;
    // tar.exe (bsdtar) jest częścią Windows 10 i 11; rozpakowuje TAR i ZIP.
    let mut child = hidden("tar.exe")
        .arg("-xf")
        .arg(&zip)
        .arg("-C")
        .arg(&app)
        .spawn()
        .map_err(|e| crate::trf!("nie udało się uruchomić tar ({e})", "could not run tar ({e})"))?;
    let unpacked = wait(&mut child, stop, || wake());
    let _ = std::fs::remove_file(&zip);
    match unpacked {
        None => {
            let _ = std::fs::remove_dir_all(&app);
            return Err(cancelled());
        }
        Some(false) => return Err(tr("rozpakowanie nie powiodło się", "unpacking failed").into()),
        Some(true) => {}
    }
    if !app.join(&manifest.exe).is_file() {
        return Err(crate::trf!("w paczce nie ma pliku {}", "the package has no {} file", manifest.exe));
    }
    let info = Installed { version: manifest.version.clone(), exe: manifest.exe };
    std::fs::write(dir.join("installed.json"), serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?).map_err(io)?;
    Ok(manifest.version)
}

fn launch(exe: &Path, stop: &AtomicBool, wake: &(impl Fn() + Send + Sync)) -> Result<Option<RunResult>, String> {
    let result = dir().ok_or_else(|| tr("brak folderu danych programu", "no program data folder").to_owned())?.join("result.json");
    let _ = std::fs::remove_file(&result);
    let mut arg = std::ffi::OsString::from(RESULT_ARG);
    arg.push(&result);
    let mut child = std::process::Command::new(exe)
        .arg(arg)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .spawn()
        .map_err(|e| crate::trf!("nie udało się uruchomić testu ({e})", "could not start the benchmark ({e})"))?;
    if wait(&mut child, stop, || wake()).is_none() {
        return Ok(None);
    }
    match std::fs::read_to_string(&result) {
        Ok(text) => parse_result(&text).map(Some),
        // Okno testu zamknięte przed końcem: brak wyniku to nie błąd.
        Err(_) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn manifest(url: &str, sha: &str, exe: &str) -> String {
        format!(r#"{{"version":"1.2.0","url":"{url}","sha256":"{sha}","size":10,"exe":"{exe}"}}"#)
    }

    #[test]
    fn accepts_a_package_from_our_releases() {
        let m = parse_manifest(&manifest("https://github.com/Atimaniac/tune-center/releases/download/tunemark/TuneMark-1.2.0.zip", SUM, "TuneMark.exe")).unwrap();
        assert_eq!((m.version.as_str(), m.size, m.exe.as_str()), ("1.2.0", 10, "TuneMark.exe"));
        for file in ["TuneMark-1.2.0.tar", "TuneMark-1.2.0.tar.gz", "TuneMark-1.2.0.tgz"] {
            let url = format!("https://github.com/Atimaniac/tune-center/releases/download/tunemark/{file}");
            assert!(parse_manifest(&manifest(&url, SUM, "TuneMark.exe")).is_ok(), "{file}");
        }
        // Program w podfolderze paczki.
        assert!(parse_manifest(&manifest("https://github.com/Atimaniac/tune-center/releases/download/tunemark/a.zip", SUM, "TuneMark/Binaries/Win64/TuneMark.exe")).is_ok());
    }

    #[test]
    fn rejects_foreign_addresses_and_wrong_files() {
        for url in [
            "http://github.com/Atimaniac/tune-center/releases/download/tunemark/a.zip",
            "https://github.com/Other/tune-center/releases/download/tunemark/a.zip",
            "https://github.com.evil.com/Atimaniac/tune-center/releases/download/tunemark/a.zip",
            "https://github.com/Atimaniac/tune-center/releases/download/tunemark/a.exe",
            "https://github.com/Atimaniac/tune-center/releases/download/tunemark/a.tar.zst",
            "https://github.com/Atimaniac/tune-center/releases/download/tunemark/a.tar.xz",
            "https://github.com/Atimaniac/tune-center/releases/download/../x/a.zip",
            "https://github.com/Atimaniac/tune-center/releases/download/tunemark/a.zip?x=1",
            "https://github.com/Atimaniac/tune-center/releases/download/tunemark/b/a.zip",
        ] {
            assert!(parse_manifest(&manifest(url, SUM, "TuneMark.exe")).is_err(), "{url}");
        }
    }

    #[test]
    fn rejects_bad_checksum_and_program_path() {
        let url = "https://github.com/Atimaniac/tune-center/releases/download/tunemark/a.zip";
        assert!(parse_manifest(&manifest(url, "abc", "TuneMark.exe")).is_err());
        assert!(parse_manifest(&manifest(url, &SUM.replace('0', "g"), "TuneMark.exe")).is_err());
        for exe in ["", "..\\\\cmd.exe", "C:\\\\Windows\\\\cmd.exe", "/bin/sh", "run.bat"] {
            assert!(parse_manifest(&manifest(url, SUM, exe)).is_err(), "{exe}");
        }
    }

    #[test]
    fn reads_results_with_and_without_optional_fields() {
        let r = parse_result("\u{feff}{\"score\": 12345, \"avg_fps\": 87.4, \"low1_fps\": 61.2, \"version\": \"1.0.0\"}").unwrap();
        assert_eq!((r.score, r.avg_fps, r.low1_fps), (12345.0, Some(87.4), Some(61.2)));
        assert_eq!(parse_result(r#"{"score": 500}"#).unwrap().avg_fps, None);
        assert!(parse_result(r#"{"score": 0}"#).is_err());
        assert!(parse_result(r#"{"avg_fps": 60}"#).is_err());
        assert!(parse_result(r#"{"score": 100, "avg_fps": -1}"#).is_err());
    }

    #[test]
    fn download_progress_and_average_power() {
        let mut s = State { phase: Phase::Downloading { done: 25, total: 100 }, ..Default::default() };
        assert_eq!(s.progress(), 0.25);
        assert!(s.busy() && !s.installed());
        s.phase = Phase::Downloading { done: 5, total: 0 };
        assert_eq!(s.progress(), 0.0);
        s.watts_sum = 300.0;
        s.watts_count = 2;
        assert_eq!(s.watts_avg(), Some(150.0));
    }
}
