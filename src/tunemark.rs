//! Tune Mark: test karty graficznej jako osobny program (Unreal Engine 5,
//! repozytorium `Atimaniac/tunemark`), pobierany na żądanie i uruchamiany z
//! zakładki BENCH.
//!
//! Pobieranie. Opis paczki leży pod stałym adresem `MANIFEST_URL` (plik
//! `tunemark.json` najnowszego wydania repozytorium testu). Paczka to
//! archiwum TAR podzielone na części (wydanie GitHuba nie mieści jednego pliku
//! ~8 GB). Opis podaje dla każdej części jej adres albo nazwę w tym samym
//! wydaniu, rozmiar i SHA-256, oraz SHA-256 całego archiwum. Nazwy pól są
//! czytane elastycznie (`parse_manifest`).
//!
//! Każda część jest sprawdzana zaraz po pobraniu (sumą SHA-256); część już
//! pobrana i poprawna nie jest pobierana ponownie, więc przerwane pobieranie
//! można wznowić. Części są potem podawane po kolei na wejście `tar.exe` z
//! Windows (bez sklejania w jeden plik) i usuwane jedna po drugiej, a suma
//! całości jest liczona w locie. Wymagane miejsce: części + rozpakowany test.
//! Adresy muszą prowadzić (HTTPS) do wydań repozytorium testu.
//!
//! Uruchomienie. Test dostaje argument `-TuneCenterResult=<ścieżka>` i przed
//! zakończeniem zapisuje tam wynik w JSON (pola opisane w README testu):
//! `score`, `fps_avg`, `fps_low_1`, `ray_tracing`, `ray_tracing_supported`,
//! `gpu`, `benchmark`. Wymagane jest tylko `score`. Temperaturę i moc karty
//! w trakcie testu zbiera Tune Center (odczyty co sekundę).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n::tr;

pub const MANIFEST_URL: &str = "https://github.com/Atimaniac/tunemark/releases/latest/download/tunemark.json";
/// Paczka może pochodzić tylko z wydań repozytorium testu.
const TRUSTED_PREFIX: &str = "https://github.com/atimaniac/tunemark/releases/download/";
/// Wydanie, z którego pochodzi opis (dla części podanych samą nazwą).
const LATEST_PREFIX: &str = "https://github.com/Atimaniac/tunemark/releases/latest/download/";
const RESULT_ARG: &str = "-TuneCenterResult=";
const POLL: Duration = Duration::from_millis(250);
/// Program testu, gdy opis go nie podaje.
const DEFAULT_EXE: &str = "TuneMark.exe";
/// Zapas wolnego miejsca ponad części i rozpakowany test.
const SPACE_MARGIN: u64 = 1 << 30;
const MAX_PARTS: usize = 64;

/// Jedna część paczki.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// Opis paczki z hostingu.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub version: String,
    pub parts: Vec<Part>,
    /// SHA-256 całego (sklejonego) archiwum, jeśli opis je podaje.
    pub sha256: Option<String>,
    /// Ścieżka programu wewnątrz archiwum.
    pub exe: String,
}

impl Manifest {
    pub fn size(&self) -> u64 {
        self.parts.iter().map(|p| p.size).sum()
    }
}

fn text(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| match v.get(*k)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

fn number(v: &Value, keys: &[&str]) -> Option<u64> {
    keys.iter().find_map(|k| v.get(*k)?.as_u64())
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Adres pliku w wydaniu repozytorium testu (HTTPS, bez parametrów i `..`).
fn trusted(url: &str) -> bool {
    let name = url.to_ascii_lowercase();
    let Some(rest) = name.strip_prefix(TRUSTED_PREFIX).or_else(|| name.strip_prefix(&LATEST_PREFIX.to_ascii_lowercase())) else {
        return false;
    };
    let plain = |s: &str| !s.is_empty() && s != ".." && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let parts: Vec<&str> = rest.split('/').collect();
    match parts[..] {
        [file] => plain(file),
        [tag, file] => plain(tag) && plain(file),
        _ => false,
    }
}

/// Czyta opis paczki i odrzuca wszystko, czego program nie powinien pobrać
/// ani uruchomić. Przyjmuje różne nazwy pól (`parts`/`files`/`chunks`,
/// `url`/`name`/`file`, `sha256`/`sha`), a także jeden plik bez części.
pub fn parse_manifest(json: &str) -> Result<Manifest, String> {
    let bad = |what: &str| crate::trf!("opis testu: {what}", "benchmark manifest: {what}");
    let v: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).map_err(|e| bad(&e.to_string()))?;
    let version = text(&v, &["version", "benchmark"]).ok_or_else(|| bad(tr("brak numeru wersji", "no version number")))?;
    if crate::update::parse_version(&version).is_none() {
        return Err(bad(tr("zły numer wersji", "bad version number")));
    }
    let archive = v.get("archive").filter(|a| a.is_object());
    let whole = archive.and_then(|a| text(a, &["sha256", "sha"]));
    let list = ["parts", "files", "chunks"].iter().find_map(|k| v.get(*k)?.as_array().cloned());
    let split = list.is_some();
    let entries: Vec<Value> = match list {
        Some(list) => list,
        // Jeden plik: adres i suma na górze opisu.
        None => vec![v.clone()],
    };
    if entries.is_empty() || entries.len() > MAX_PARTS {
        return Err(bad(tr("zła liczba części", "bad number of parts")));
    }
    let mut parts = Vec::new();
    for e in &entries {
        let url = match text(e, &["url", "download_url", "browser_download_url"]) {
            Some(url) => url,
            None => {
                let name = text(e, &["name", "file", "filename"]).ok_or_else(|| bad(tr("część bez adresu", "a part without an address")))?;
                format!("{LATEST_PREFIX}{name}")
            }
        };
        if !trusted(&url) {
            return Err(bad(tr("adres spoza wydań testu", "address outside the benchmark's releases")));
        }
        let sha256 = text(e, &["sha256", "sha"]).unwrap_or_default().to_ascii_lowercase();
        if !is_sha256(&sha256) {
            return Err(bad(tr("zła suma SHA-256 części", "bad SHA-256 checksum of a part")));
        }
        let size = number(e, &["size", "bytes"]).unwrap_or(0);
        parts.push(Part { url, size, sha256 });
    }
    // Przy częściach suma całości leży na górze opisu albo w `archive`.
    let sha256 = if split { whole.or_else(|| text(&v, &["sha256", "sha"])) } else { whole };
    let sha256 = sha256.map(|s| s.to_ascii_lowercase());
    if sha256.as_deref().is_some_and(|s| !is_sha256(s)) {
        return Err(bad(tr("zła suma SHA-256 archiwum", "bad SHA-256 checksum of the archive")));
    }
    let exe = text(&v, &["run", "exe", "executable"]).unwrap_or_else(|| DEFAULT_EXE.to_owned());
    // Ścieżka względna wewnątrz paczki: bez dysku, bez "..", bez pustych części.
    let inside = exe.split(['/', '\\']).all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(':'));
    if !inside || !exe.to_ascii_lowercase().ends_with(".exe") {
        return Err(bad(tr("zła ścieżka programu", "bad program path")));
    }
    Ok(Manifest { version, parts, sha256, exe })
}

/// Numer wersji z liczby albo tekstu.
fn version_text<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::String(s)) => Some(s),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
}

/// Wynik zapisany przez test.
#[derive(Deserialize, Clone, Debug, PartialEq, Default)]
pub struct RunResult {
    pub score: f64,
    #[serde(default, alias = "avg_fps")]
    pub fps_avg: Option<f64>,
    #[serde(default, alias = "low1_fps")]
    pub fps_low_1: Option<f64>,
    /// Oświetlenie naprawdę używało sprzętowego ray tracingu.
    #[serde(default)]
    pub ray_tracing: Option<bool>,
    /// Komputer ma sprzętowy ray tracing.
    #[serde(default)]
    pub ray_tracing_supported: Option<bool>,
    #[serde(default)]
    pub gpu: Option<String>,
    /// Wersja testu, która dała wynik.
    #[serde(default, alias = "version", deserialize_with = "version_text")]
    pub benchmark: Option<String>,
}

pub fn parse_result(json: &str) -> Result<RunResult, String> {
    // Unreal zapisuje pliki tekstowe ze znacznikiem BOM.
    let r: RunResult = serde_json::from_str(json.trim_start_matches('\u{feff}'))
        .map_err(|e| crate::trf!("plik wyniku: {e}", "result file: {e}"))?;
    let ok = |v: f64| v.is_finite() && v > 0.0;
    if !ok(r.score) || r.fps_avg.is_some_and(|v| !ok(v)) || r.fps_low_1.is_some_and(|v| !ok(v)) {
        return Err(tr("plik wyniku ma nieprawidłowe liczby", "the result file has invalid numbers").into());
    }
    Ok(r)
}

/// Tryb oświetlenia wyniku - wyniki różnych trybów nie są porównywalne.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    RayTracing,
    /// Bez ray tracingu, choć karta go ma (wyłączony argumentem).
    Software,
    /// Karta albo sterownik nie ma sprzętowego ray tracingu.
    SoftwareNoHardware,
    Unknown,
}

impl Mode {
    pub fn of(ray_tracing: Option<bool>, supported: Option<bool>) -> Self {
        match (ray_tracing, supported) {
            (Some(true), _) => Mode::RayTracing,
            (Some(false), Some(false)) => Mode::SoftwareNoHardware,
            (Some(false), _) => Mode::Software,
            (None, _) => Mode::Unknown,
        }
    }

    /// Krótka nazwa do kafelka i tabeli.
    pub fn short(self) -> &'static str {
        match self {
            Mode::RayTracing => "RT",
            Mode::Software | Mode::SoftwareNoHardware => tr("bez RT", "no RT"),
            Mode::Unknown => "-",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Mode::RayTracing => tr("Oświetlenie ze sprzętowym ray tracingiem.", "Lighting with hardware ray tracing."),
            Mode::Software => tr("Oświetlenie programowe (ray tracing wyłączony).", "Software lighting (ray tracing turned off)."),
            Mode::SoftwareNoHardware => tr("Oświetlenie programowe - karta albo sterownik nie ma sprzętowego ray tracingu.", "Software lighting - the card or driver has no hardware ray tracing."),
            Mode::Unknown => tr("Wynik nie podaje trybu oświetlenia.", "The result does not report the lighting mode."),
        }
    }

    /// Wyniki z ray tracingiem i bez nie są porównywalne; oba warianty bez
    /// ray tracingu to to samo obciążenie.
    pub fn comparable(self, other: Mode) -> bool {
        let rt = |m: Mode| matches!(m, Mode::RayTracing);
        self != Mode::Unknown && other != Mode::Unknown && rt(self) == rt(other)
    }
}

/// Zapisany wynik (historia w ustawieniach).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Record {
    pub when: String,
    #[serde(default)]
    pub gpu: String,
    /// Wersja testu.
    #[serde(default)]
    pub version: String,
    pub score: f64,
    #[serde(default)]
    pub avg_fps: Option<f64>,
    #[serde(default)]
    pub low1_fps: Option<f64>,
    #[serde(default)]
    pub ray_tracing: Option<bool>,
    #[serde(default)]
    pub ray_tracing_supported: Option<bool>,
    #[serde(default)]
    pub temp_max: Option<f32>,
    #[serde(default)]
    pub watts_avg: Option<f32>,
    /// Błędy sprzętowe (WHEA) w trakcie testu - wynik niewiarygodny.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whea: Option<String>,
}

impl Record {
    pub fn mode(&self) -> Mode {
        Mode::of(self.ray_tracing, self.ray_tracing_supported)
    }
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
        part: usize,
        parts: usize,
        done: u64,
        total: u64,
    },
    Verifying,
    Unpacking {
        done: u64,
        total: u64,
    },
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
    /// Błędy sprzętowe (WHEA) zapisane przez Windows w trakcie testu.
    pub whea: Option<String>,
    /// Trwa przebieg rozgrzewkowy, którego wynik się nie liczy.
    pub warmup: bool,
}

impl State {
    pub fn installed(&self) -> bool {
        self.version.is_some()
    }

    /// Trwa pobieranie albo test.
    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Fetching | Phase::Downloading { .. } | Phase::Verifying | Phase::Unpacking { .. } | Phase::Running)
    }

    pub fn running(&self) -> bool {
        self.phase == Phase::Running
    }

    pub fn watts_avg(&self) -> Option<f32> {
        (self.watts_count > 0).then(|| self.watts_sum / self.watts_count as f32)
    }

    /// Postęp 0..1: pobieranie to 80 % paska, rozpakowanie reszta.
    pub fn progress(&self) -> f32 {
        let part = |done: u64, total: u64| if total > 0 { (done as f32 / total as f32).min(1.0) } else { 0.0 };
        match self.phase {
            Phase::Downloading { done, total, .. } => 0.8 * part(done, total),
            Phase::Verifying => 0.8,
            Phase::Unpacking { done, total } => 0.8 + 0.2 * part(done, total),
            Phase::Ready | Phase::Done => 1.0,
            _ => 0.0,
        }
    }
}

fn dir() -> Option<PathBuf> {
    // Wersja przenośna trzyma benchmark w swoim folderze.
    if crate::portable::is_portable() {
        return Some(crate::portable::dir()?.join("TuneMark"));
    }
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("TuneCenter").join("TuneMark"))
}

/// Plik ze znacznikiem systemu, na którym test ostatnio dobiegł do końca.
const WARM_FILE: &str = "warm.txt";

/// Shadery są skompilowane dla konkretnej wersji testu, sterownika i Windows.
fn warm_key(version: &str) -> String {
    format!("{version}|{}", crate::system_stamp::graphics())
}

fn is_warm(dir: &Path, key: &str) -> bool {
    std::fs::read_to_string(dir.join(WARM_FILE)).is_ok_and(|t| t.trim() == key)
}

fn mark_warm(dir: &Path, key: &str) {
    let _ = std::fs::write(dir.join(WARM_FILE), key);
}

/// Folder programu testu: plan zasilania traktuje go jak folder gry.
pub fn game_dir() -> Option<PathBuf> {
    Some(dir()?.join("app"))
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

/// Wolne miejsce na dysku folderu `dir` (bajty).
#[cfg(windows)]
fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    // SAFETY: ścieżka zakończona zerem, wynik do zmiennej na stosie.
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(windows::core::PCWSTR(wide.as_ptr()), Some(&mut free), None, None) }
        .ok()
        .map(|_| free)
}

#[cfg(not(windows))]
fn free_space(_dir: &Path) -> Option<u64> {
    None
}

/// Liczenie SHA-256 po kawałku (Windows CNG).
struct Sha256 {
    #[cfg(windows)]
    alg: windows::Win32::Security::Cryptography::BCRYPT_ALG_HANDLE,
    #[cfg(windows)]
    hash: windows::Win32::Security::Cryptography::BCRYPT_HASH_HANDLE,
}

#[cfg(windows)]
impl Sha256 {
    fn new() -> Result<Self, String> {
        use windows::Win32::Security::Cryptography::*;
        let mut s = Sha256 { alg: BCRYPT_ALG_HANDLE::default(), hash: BCRYPT_HASH_HANDLE::default() };
        // SAFETY: uchwyty zwalnia Drop, także po błędzie.
        unsafe {
            BCryptOpenAlgorithmProvider(&mut s.alg, BCRYPT_SHA256_ALGORITHM, None, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0)).ok().map_err(|e| format!("SHA-256: {e}"))?;
            BCryptCreateHash(s.alg, &mut s.hash, None, None, 0).ok().map_err(|e| format!("SHA-256: {e}"))?;
        }
        Ok(s)
    }

    fn update(&mut self, data: &[u8]) -> Result<(), String> {
        // SAFETY: uchwyt skrótu żywy, dane o podanej długości.
        unsafe { windows::Win32::Security::Cryptography::BCryptHashData(self.hash, data, 0) }.ok().map_err(|e| format!("SHA-256: {e}"))
    }

    fn finish(self) -> Result<String, String> {
        let mut out = [0u8; 32];
        // SAFETY: bufor ma długość skrótu SHA-256.
        unsafe { windows::Win32::Security::Cryptography::BCryptFinishHash(self.hash, &mut out, 0) }.ok().map_err(|e| format!("SHA-256: {e}"))?;
        Ok(out.iter().map(|b| format!("{b:02x}")).collect())
    }
}

#[cfg(windows)]
impl Drop for Sha256 {
    fn drop(&mut self) {
        use windows::Win32::Security::Cryptography::*;
        // SAFETY: uchwyty utworzone w `new` (albo puste).
        unsafe {
            if !self.hash.is_invalid() {
                let _ = BCryptDestroyHash(self.hash);
            }
            if !self.alg.is_invalid() {
                let _ = BCryptCloseAlgorithmProvider(self.alg, 0);
            }
        }
    }
}

#[cfg(not(windows))]
impl Sha256 {
    fn new() -> Result<Self, String> {
        Err("SHA-256: tylko Windows".into())
    }
    fn update(&mut self, _data: &[u8]) -> Result<(), String> {
        Ok(())
    }
    fn finish(self) -> Result<String, String> {
        Err("SHA-256: tylko Windows".into())
    }
}

/// SHA-256 pliku jako małe litery szesnastkowe.
fn sha256_file(path: &Path, stop: &AtomicBool) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new()?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if stop.load(Relaxed) {
            return Err(tr("przerwano", "cancelled").into());
        }
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return hash.finish();
        }
        hash.update(&buf[..n])?;
    }
}

/// Uruchomienie testu i pobieranie w tle.
pub struct TuneMark {
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    /// Wersja z opisu najnowszego wydania (sprawdzana raz na uruchomienie programu).
    latest: Arc<Mutex<Option<String>>>,
    checked: Arc<AtomicBool>,
}

impl TuneMark {
    pub fn new() -> Self {
        let version = installed().map(|(i, _)| i.version);
        let phase = if version.is_some() { Phase::Ready } else { Phase::Missing };
        Self { state: Arc::new(Mutex::new(State { phase, version, ..Default::default() })), stop: Arc::default(), latest: Arc::default(), checked: Arc::default() }
    }

    pub fn state(&self) -> State {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Sprawdza w tle wersję najnowszego wydania testu - raz na uruchomienie programu.
    pub fn check_latest(&self, wake: impl Fn() + Send + Sync + 'static) {
        if self.checked.swap(true, Relaxed) {
            return;
        }
        let latest = self.latest.clone();
        std::thread::spawn(move || {
            if let Ok(m) = fetch_manifest() {
                if let Ok(mut l) = latest.lock() {
                    *l = Some(m.version);
                }
                wake();
            }
        });
    }

    /// Nowsza wersja testu do pobrania (gdy zainstalowana jest starsza).
    pub fn update_available(&self) -> Option<String> {
        let installed = self.state.lock().ok()?.version.clone()?;
        let latest = self.latest.lock().ok()?.clone()?;
        newer(&installed, &latest).then_some(latest)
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
                        // Poprzednia wersja testu mogła zostać usunięta przy
                        // rozpakowaniu - stan wynika z dysku.
                        s.version = installed().map(|(i, _)| i.version);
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
            *s = State { phase: Phase::Running, version: Some(info.version.clone()), ..Default::default() };
        }
        std::thread::spawn(move || {
            let since = crate::whea::now();
            let key = warm_key(&info.version);
            let cold = dir().filter(|d| !is_warm(d, &key));
            let mut result = Ok(None);
            let mut go = true;
            if let Some(d) = &cold {
                if let Ok(mut s) = state.lock() {
                    s.warmup = true;
                }
                result = launch(&exe, &stop, &wake);
                // Zamknięty albo nieudany przebieg kończy cały test.
                go = matches!(result, Ok(Some(_)));
                if go {
                    mark_warm(d, &key);
                }
                // Odczyty karty liczą się dopiero od właściwego przebiegu.
                if let Ok(mut s) = state.lock() {
                    (s.warmup, s.temp_max, s.watts_sum, s.watts_count) = (false, None, 0.0, 0);
                }
            }
            if go {
                result = launch(&exe, &stop, &wake);
            }
            let whea = crate::whea::since(since);
            if let Ok(mut s) = state.lock() {
                s.whea = (!whea.is_empty()).then(|| crate::whea::describe(&whea));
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

fn gb(bytes: u64) -> f64 {
    bytes as f64 / (1u64 << 30) as f64
}

fn install(state: &Arc<Mutex<State>>, stop: &AtomicBool, wake: &(impl Fn() + Send + Sync)) -> Result<String, String> {
    let cancelled = || tr("przerwano", "cancelled").to_owned();
    let io = |e: std::io::Error| e.to_string();
    let manifest = fetch_manifest()?;
    let dir = dir().ok_or_else(|| tr("brak folderu danych programu", "no program data folder").to_owned())?;
    std::fs::create_dir_all(&dir).map_err(io)?;
    let parts_dir = dir.join("download");
    std::fs::create_dir_all(&parts_dir).map_err(io)?;
    let total = manifest.size();
    let part_path = |i: usize| parts_dir.join(format!("part.{:03}", i + 1));

    // Miejsce: brakujące części + rozpakowany test (mniej więcej tyle co
    // archiwum) + zapas. Części już pobrane się nie liczą.
    let have: u64 = (0..manifest.parts.len()).filter_map(|i| std::fs::metadata(part_path(i)).ok()).map(|m| m.len()).sum();
    let needed = (total.saturating_sub(have)) + total + SPACE_MARGIN;
    if let Some(free) = free_space(&dir) {
        if total > 0 && free < needed {
            return Err(crate::trf!(
                "za mało miejsca na dysku: potrzeba około {:.1} GB, wolne {:.1} GB",
                "not enough disk space: about {:.1} GB needed, {:.1} GB free",
                gb(needed),
                gb(free)
            ));
        }
    }

    // Pobieranie: każda część sprawdzana od razu; poprawna z poprzedniej próby zostaje.
    let parts = manifest.parts.len();
    let mut before = 0u64;
    for (i, part) in manifest.parts.iter().enumerate() {
        let path = part_path(i);
        let len = std::fs::metadata(&path).map(|m| m.len()).ok();
        let reuse = len.is_some_and(|l| part.size == 0 || l == part.size) && {
            TuneMark::set(state, Phase::Verifying);
            wake();
            sha256_file(&path, stop).is_ok_and(|s| s == part.sha256)
        };
        if !reuse {
            let _ = std::fs::remove_file(&path);
            TuneMark::set(state, Phase::Downloading { part: i + 1, parts, done: before, total });
            wake();
            let mut cmd = crate::update::curl();
            let mut child = https(&mut cmd)
                .arg("-o")
                .arg(&path)
                .arg(&part.url)
                .spawn()
                .map_err(|e| crate::trf!("nie udało się uruchomić curl ({e})", "could not run curl ({e})"))?;
            let downloaded = wait(&mut child, stop, || {
                let done = before + std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                TuneMark::set(state, Phase::Downloading { part: i + 1, parts, done, total });
                wake();
            });
            match downloaded {
                // Przerwana część nie zostaje - przy wznowieniu pobierze się od nowa.
                None => {
                    let _ = std::fs::remove_file(&path);
                    return Err(cancelled());
                }
                Some(false) => {
                    let _ = std::fs::remove_file(&path);
                    return Err(crate::trf!("pobieranie części {} z {parts} nie powiodło się", "downloading part {} of {parts} failed", i + 1));
                }
                Some(true) => {}
            }
            TuneMark::set(state, Phase::Verifying);
            wake();
            let sum = sha256_file(&path, stop)?;
            if sum != part.sha256 {
                let _ = std::fs::remove_file(&path);
                return Err(crate::trf!(
                    "część {} z {parts} ma inną sumę SHA-256 niż w opisie - odrzucono",
                    "part {} of {parts} has a different SHA-256 than the manifest - rejected",
                    i + 1
                ));
            }
        }
        before += std::fs::metadata(&path).map(|m| m.len()).unwrap_or(part.size);
    }

    // Rozpakowanie: części po kolei na wejście tar.exe (Windows 10 i 11),
    // bez sklejania w jeden plik; każda usuwana zaraz po przekazaniu.
    let app = dir.join("app");
    let _ = std::fs::remove_file(dir.join("installed.json"));
    let _ = std::fs::remove_dir_all(&app);
    std::fs::create_dir_all(&app).map_err(io)?;
    let unpack_failed = |text: String| {
        let _ = std::fs::remove_dir_all(&app);
        Err(text)
    };
    let mut child = match hidden("tar.exe").arg("-xf").arg("-").arg("-C").arg(&app).stdin(std::process::Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => return unpack_failed(crate::trf!("nie udało się uruchomić tar ({e})", "could not run tar ({e})")),
    };
    let mut input = child.stdin.take().expect("stdin");
    let mut whole = Sha256::new();
    let mut fed = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    let mut error = None;
    'parts: for i in 0..parts {
        let path = part_path(i);
        let mut file = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) => {
                error = Some(e.to_string());
                break;
            }
        };
        loop {
            if stop.load(Relaxed) {
                error = Some(cancelled());
                break 'parts;
            }
            let n = match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => {
                    error = Some(e.to_string());
                    break 'parts;
                }
            };
            if let Ok(h) = whole.as_mut() {
                let _ = h.update(&buf[..n]);
            }
            if let Err(e) = input.write_all(&buf[..n]) {
                error = Some(crate::trf!("rozpakowanie nie powiodło się ({e})", "unpacking failed ({e})"));
                break 'parts;
            }
            fed += n as u64;
            TuneMark::set(state, Phase::Unpacking { done: fed, total });
            wake();
        }
        drop(file);
        let _ = std::fs::remove_file(&path);
    }
    drop(input);
    if error.is_some() {
        let _ = child.kill();
    }
    let status = child.wait();
    if let Some(e) = error {
        // Przerwane rozpakowanie: części usunięte dotąd trzeba pobrać ponownie.
        return unpack_failed(e);
    }
    if !status.is_ok_and(|s| s.success()) {
        return unpack_failed(tr("rozpakowanie nie powiodło się", "unpacking failed").into());
    }
    let _ = std::fs::remove_dir(&parts_dir);
    if let (Some(expected), Ok(h)) = (&manifest.sha256, whole) {
        if h.finish().ok().as_deref() != Some(expected.as_str()) {
            return unpack_failed(tr("rozpakowane archiwum ma inną sumę SHA-256 niż w opisie - usunięto", "the unpacked archive has a different SHA-256 than the manifest - removed").into());
        }
    }
    if !app.join(&manifest.exe).is_file() {
        return unpack_failed(crate::trf!("w paczce nie ma pliku {}", "the package has no {} file", manifest.exe));
    }
    let info = Installed { version: manifest.version.clone(), exe: manifest.exe };
    std::fs::write(dir.join("installed.json"), serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?).map_err(io)?;
    Ok(manifest.version)
}

/// Argumenty pełnego ekranu w natywnej rozdzielczości głównego ekranu.
/// Unreal zapamiętuje tryb okna z ostatniego uruchomienia (np. małe okno
/// 640×360 z testów ustawień), więc zwykły przebieg podaje go jawnie.
fn fullscreen_args() -> Vec<String> {
    native_resolution()
        .map(|(w, h)| vec![format!("-ResX={w}"), format!("-ResY={h}"), "-fullscreen".to_owned()])
        .unwrap_or_else(|| vec!["-fullscreen".to_owned()])
}

/// Zwykły przebieg (bez własnego trybu okna w `args`) dostaje pełny ekran.
fn with_display_mode(args: &[String]) -> Vec<String> {
    let own = args.iter().any(|a| {
        let a = a.to_ascii_lowercase();
        a.starts_with("-resx") || a.starts_with("-resy") || a == "-windowed" || a == "-fullscreen"
    });
    let mut out = if own { Vec::new() } else { fullscreen_args() };
    out.extend(args.iter().cloned());
    out
}

#[cfg(windows)]
fn native_resolution() -> Option<(u32, u32)> {
    use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS};
    let mut mode = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    // SAFETY: odczyt bieżącego trybu głównego ekranu do własnej struktury.
    let ok = unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool();
    (ok && mode.dmPelsWidth >= 640 && mode.dmPelsHeight >= 360).then_some((mode.dmPelsWidth, mode.dmPelsHeight))
}

#[cfg(not(windows))]
fn native_resolution() -> Option<(u32, u32)> {
    None
}

fn launch(exe: &Path, stop: &AtomicBool, wake: &(impl Fn() + Send + Sync)) -> Result<Option<RunResult>, String> {
    let result = dir().ok_or_else(|| tr("brak folderu danych programu", "no program data folder").to_owned())?.join("result.json");
    let _ = std::fs::remove_file(&result);
    let mut arg = std::ffi::OsString::from(RESULT_ARG);
    arg.push(&result);
    let mut child = std::process::Command::new(exe)
        .arg(arg)
        .args(fullscreen_args())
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

/// Jak skończył się przebieg testu uruchomiony przez `run_blocking`.
#[derive(Clone, Debug, PartialEq)]
pub enum Ran {
    Result(RunResult),
    /// Okno testu zamknięte przed końcem (kod wyjścia 0, brak wyniku).
    Closed,
    /// Test zakończył się błędem bez wyniku (awaria, utrata urządzenia).
    Crashed,
    /// Test nie skończył się w wyznaczonym czasie (zawieszenie).
    TimedOut,
    /// Przerwany flagą `stop`.
    Stopped,
}

/// Test jest zainstalowany na tym komputerze.
pub fn is_installed() -> bool {
    installed().is_some()
}

/// Czy wersja `latest` jest nowsza od `installed`.
pub fn newer(installed: &str, latest: &str) -> bool {
    match (crate::update::parse_version(installed), crate::update::parse_version(latest)) {
        (Some(a), Some(b)) => b > a,
        _ => false,
    }
}

/// Wersja zainstalowanego testu.
pub fn installed_version() -> Option<String> {
    installed().map(|(info, _)| info.version)
}

/// Uruchamia zainstalowany test i czeka na koniec w wywołującym wątku.
/// `tick` jest wołane co 250 ms (odczyty karty w trakcie testu).
pub fn run_blocking(stop: &AtomicBool, timeout: Duration, tick: impl FnMut()) -> Result<Ran, String> {
    run_blocking_with(stop, timeout, &[], tick)
}

/// Jak `run_blocking`, z dodatkowymi argumentami dla testu (np. ustawienia
/// silnika `-ResX=640 -ResY=360 -windowed`).
pub fn run_blocking_with(stop: &AtomicBool, timeout: Duration, args: &[String], mut tick: impl FnMut()) -> Result<Ran, String> {
    let (_, exe) = installed().ok_or_else(|| tr("test Tune Mark nie jest zainstalowany", "the Tune Mark benchmark is not installed").to_owned())?;
    let result = dir().ok_or_else(|| tr("brak folderu danych programu", "no program data folder").to_owned())?.join("result.json");
    let _ = std::fs::remove_file(&result);
    let mut arg = std::ffi::OsString::from(RESULT_ARG);
    arg.push(&result);
    let mut command = std::process::Command::new(&exe);
    command.arg(arg).current_dir(exe.parent().unwrap_or(Path::new(".")));
    // Argumenty silnika (np. -ResX=640) w postaci
    // dosłownej - Unreal czyta cudzysłowy wewnątrz argumentu.
    let args = with_display_mode(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        for a in &args {
            command.raw_arg(a);
        }
    }
    #[cfg(not(windows))]
    command.args(&args);
    let mut child = command
        .spawn()
        .map_err(|e| crate::trf!("nie udało się uruchomić testu ({e})", "could not start the benchmark ({e})"))?;
    let started = std::time::Instant::now();
    let mut timed_out = false;
    let limit = AtomicBool::new(false);
    let ended = wait(&mut child, &limit, || {
        tick();
        if stop.load(Relaxed) {
            limit.store(true, Relaxed);
        } else if started.elapsed() > timeout {
            timed_out = true;
            limit.store(true, Relaxed);
        }
    });
    let parsed = std::fs::read_to_string(&result).ok().and_then(|t| parse_result(&t).ok());
    if let (Some(r), Some(d), Some(v)) = (&parsed, dir(), installed_version()) {
        if r.score > 0.0 {
            mark_warm(&d, &warm_key(&v));
        }
    }
    Ok(match (ended, parsed) {
        (None, _) if timed_out => Ran::TimedOut,
        (None, _) => Ran::Stopped,
        (Some(_), Some(r)) => Ran::Result(r),
        (Some(true), None) => Ran::Closed,
        (Some(false), None) => Ran::Crashed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
    const REL: &str = "https://github.com/Atimaniac/tunemark/releases/download/v1.1/";

    #[test]
    fn reads_split_package_with_part_names() {
        let json = format!(
            r#"{{"version":"1.1","exe":"TuneMark.exe","archive":{{"name":"TuneMark-1.1.tar","size":300,"sha256":"{B}"}},
               "parts":[{{"name":"TuneMark-1.1.tar.001","size":100,"sha256":"{A}"}},{{"name":"TuneMark-1.1.tar.002","size":200,"sha256":"{A}"}}]}}"#
        );
        let m = parse_manifest(&json).unwrap();
        assert_eq!(m.parts.len(), 2);
        assert_eq!(m.parts[1].url, format!("{LATEST_PREFIX}TuneMark-1.1.tar.002"));
        assert_eq!((m.size(), m.sha256.as_deref(), m.exe.as_str()), (300, Some(B), "TuneMark.exe"));
    }

    /// Opis wydania Tune Mark 1.1 tak, jak został opublikowany.
    #[test]
    fn newer_version_offers_an_update() {
        assert!(newer("1.1", "1.3") && newer("1.2", "1.2.1") && newer("1.9", "1.10"));
        assert!(!newer("1.3", "1.3") && !newer("1.3", "1.2") && !newer("x", "1.3") && !newer("1.3", ""));
    }

    #[test]
    fn reads_the_published_1_1_manifest() {
        let json = r#"{
    "name":  "TuneMark",
    "version":  "1.1",
    "archive":  "TuneMark-1.1.tar",
    "size":  8265655808,
    "sha256":  "63c59221d1deb90b591cb4d0b783c5829cee3d9a3d1373a5cc646881ff6ddf2c",
    "run":  "TuneMark.exe",
    "parts":  [
                  { "name": "TuneMark-1.1.tar.001", "size": 2086666240, "sha256": "abaf44e23525b63220112308049c64cf6f7d9b1d13c37608393563052946f3f9" },
                  { "name": "TuneMark-1.1.tar.002", "size": 2086666240, "sha256": "e5ce57c6db2aa19cb68e41a02297934b641b236079b5db813d0ed00365a9d164" },
                  { "name": "TuneMark-1.1.tar.003", "size": 2086666240, "sha256": "5f1d7a7eed41877c3cb9b99d88c9e925b69e5e1ac5ebb997256cbef5c3f296ce" },
                  { "name": "TuneMark-1.1.tar.004", "size": 2005657088, "sha256": "dbc2c329a4a795d40f5562d21339ee4a71e81b55060cf88dfcee4408313d0ff5" }
              ]
}"#;
        let m = parse_manifest(json).unwrap();
        assert_eq!((m.version.as_str(), m.exe.as_str(), m.parts.len()), ("1.1", "TuneMark.exe", 4));
        assert_eq!(m.size(), 8_265_655_808);
        assert_eq!(m.sha256.as_deref(), Some("63c59221d1deb90b591cb4d0b783c5829cee3d9a3d1373a5cc646881ff6ddf2c"));
        assert_eq!(m.parts[3].url, "https://github.com/Atimaniac/tunemark/releases/latest/download/TuneMark-1.1.tar.004");
    }

    #[test]
    fn reads_parts_with_full_urls_and_other_field_names() {
        let json = format!(
            r#"{{"benchmark":"1.1","sha256":"{B}","files":[{{"url":"{REL}TuneMark-1.1.tar.001","bytes":10,"sha":"{}"}}]}}"#,
            A.to_uppercase()
        );
        let m = parse_manifest(&json).unwrap();
        assert_eq!((m.version.as_str(), m.parts[0].size, m.parts[0].sha256.as_str()), ("1.1", 10, A));
        assert_eq!((m.sha256.as_deref(), m.exe.as_str()), (Some(B), DEFAULT_EXE));
        // Numer wersji jako liczba.
        assert_eq!(parse_manifest(&json.replace(r#""1.1""#, "1.1")).unwrap().version, "1.1");
    }

    #[test]
    fn reads_a_single_file_package() {
        let json = format!(r#"{{"version":"1.0.0","url":"{REL}TuneMark.tar","sha256":"{A}","size":5,"exe":"TuneMark/TuneMark.exe"}}"#);
        let m = parse_manifest(&json).unwrap();
        assert_eq!((m.parts.len(), m.parts[0].sha256.as_str(), m.sha256.as_deref()), (1, A, None));
    }

    #[test]
    fn rejects_foreign_addresses() {
        for url in [
            "http://github.com/Atimaniac/tunemark/releases/download/v1.1/a.tar.001",
            "https://github.com/Atimaniac/tune-center/releases/download/v1.1/a.tar.001",
            "https://github.com/Other/tunemark/releases/download/v1.1/a.tar.001",
            "https://github.com.evil.com/Atimaniac/tunemark/releases/download/v1.1/a.tar.001",
            "https://github.com/Atimaniac/tunemark/releases/download/../x/a.tar.001",
            "https://github.com/Atimaniac/tunemark/releases/download/v1.1/a.tar.001?x=1",
            "https://github.com/Atimaniac/tunemark/releases/download/v1.1/b/a.tar.001",
        ] {
            let json = format!(r#"{{"version":"1.1","parts":[{{"url":"{url}","sha256":"{A}"}}]}}"#);
            assert!(parse_manifest(&json).is_err(), "{url}");
        }
        let json = format!(r#"{{"version":"1.1","parts":[{{"name":"../a.tar","sha256":"{A}"}}]}}"#);
        assert!(parse_manifest(&json).is_err());
    }

    #[test]
    fn rejects_bad_checksums_versions_and_program_paths() {
        let part = |sha: &str| format!(r#"[{{"name":"a.tar.001","sha256":"{sha}"}}]"#);
        assert!(parse_manifest(&format!(r#"{{"version":"1.1","parts":{}}}"#, part("abc"))).is_err());
        assert!(parse_manifest(&format!(r#"{{"version":"1.1","sha256":"xyz","parts":{}}}"#, part(A))).is_err());
        assert!(parse_manifest(&format!(r#"{{"version":"nowa","parts":{}}}"#, part(A))).is_err());
        assert!(parse_manifest(&format!(r#"{{"parts":{}}}"#, part(A))).is_err());
        assert!(parse_manifest(r#"{"version":"1.1","parts":[]}"#).is_err());
        for exe in ["..\\cmd.exe", "C:\\Windows\\cmd.exe", "/bin/sh", "run.bat"] {
            let json = format!(r#"{{"version":"1.1","exe":{},"parts":{}}}"#, serde_json::to_string(exe).unwrap(), part(A));
            assert!(parse_manifest(&json).is_err(), "{exe}");
        }
    }

    #[test]
    fn reads_results_of_version_1_1_and_older_names() {
        let r = parse_result(
            "\u{feff}{\"score\": 3650, \"fps_avg\": 40.1, \"fps_low_1\": 31.5, \"ray_tracing\": false, \"ray_tracing_supported\": false, \"gpu\": \"RTX 5070\", \"benchmark\": \"1.1\"}",
        )
        .unwrap();
        assert_eq!((r.score, r.fps_avg, r.fps_low_1), (3650.0, Some(40.1), Some(31.5)));
        assert_eq!((r.ray_tracing, r.ray_tracing_supported, r.benchmark.as_deref()), (Some(false), Some(false), Some("1.1")));
        let old = parse_result(r#"{"score": 500, "avg_fps": 60, "version": 1.0}"#).unwrap();
        assert_eq!((old.fps_avg, old.benchmark.as_deref(), old.ray_tracing), (Some(60.0), Some("1.0"), None));
        assert!(parse_result(r#"{"score": 0}"#).is_err());
        assert!(parse_result(r#"{"fps_avg": 60}"#).is_err());
        assert!(parse_result(r#"{"score": 100, "fps_avg": -1}"#).is_err());
    }

    #[test]
    fn modes_separate_ray_tracing_from_software_lighting() {
        assert_eq!(Mode::of(Some(true), Some(true)), Mode::RayTracing);
        assert_eq!(Mode::of(Some(false), Some(true)), Mode::Software);
        assert_eq!(Mode::of(Some(false), Some(false)), Mode::SoftwareNoHardware);
        assert_eq!(Mode::of(None, Some(true)), Mode::Unknown);
        assert!(Mode::Software.comparable(Mode::SoftwareNoHardware));
        assert!(!Mode::RayTracing.comparable(Mode::Software));
        assert!(!Mode::Unknown.comparable(Mode::Unknown));
    }

    #[test]
    fn warm_up_only_after_a_change() {
        let dir = std::env::temp_dir().join(format!("tc-tunemark-warm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_warm(&dir, "1.3|a"));
        mark_warm(&dir, "1.3|a");
        assert!(is_warm(&dir, "1.3|a"));
        assert!(!is_warm(&dir, "1.3|b") && !is_warm(&dir, "1.4|a"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_ne!(warm_key("1.3"), warm_key("1.4"));
    }

    #[test]
    fn progress_covers_download_and_unpacking() {
        let mut s = State { phase: Phase::Downloading { part: 1, parts: 4, done: 50, total: 100 }, ..Default::default() };
        assert_eq!(s.progress(), 0.4);
        assert!(s.busy() && !s.installed());
        s.phase = Phase::Unpacking { done: 50, total: 100 };
        assert!((s.progress() - 0.9).abs() < 1e-6);
        s.phase = Phase::Downloading { part: 1, parts: 1, done: 5, total: 0 };
        assert_eq!(s.progress(), 0.0);
        s.watts_sum = 300.0;
        s.watts_count = 2;
        assert_eq!(s.watts_avg(), Some(150.0));
    }
}

#[cfg(test)]
mod display_mode_tests {
    use super::*;

    #[test]
    fn plain_run_gets_fullscreen() {
        let out = with_display_mode(&["-TCBenchReflex=1".to_owned()]);
        assert!(out.iter().any(|a| a == "-fullscreen"));
        assert_eq!(out.last().map(String::as_str), Some("-TCBenchReflex=1"));
    }

    #[test]
    fn small_window_is_kept() {
        let small = ["-ResX=640".to_owned(), "-ResY=360".to_owned(), "-windowed".to_owned()];
        assert_eq!(with_display_mode(&small), small.to_vec());
    }
}
