//! Telemetria NVIDIA: jeden przełącznik na stronie TUNE > System.
//!
//! Lista zmian pochodzi z programu NVTR by Exostenza and Brian (indep-arg),
//! Technical information by m_w_h (<https://github.com/NVTR-Dev/NVTR>, GPL-3.0).
//! To niezależna implementacja, nie wydanie NVTR. Robi to, co domyślny zestaw
//! NVTR (zadania 1-4, 6, 9 i 10):
//! - blokuje ładowanie wtyczek telemetrii usługi sterownika (`DisableLoad`),
//! - ustawia poziom logów usług NVIDIA na 0 (rejestr, `arguments.txt`,
//!   pliki .conf, .json i .nvi),
//! - podmienia adres serwera telemetrii w plikach NVIDIA App na 0.0.0.0.
//!
//! Celowo bez usuwania plików (serwer MCP w NVIDIA App) i bez zmian w plikach
//! .inf (psują podpis sterownika).

use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::tune::{reg, State};

pub const KEY: &str = "nv_telemetry";
const SERVICE: &str = r"SYSTEM\CurrentControlSet\Services\NVDisplay.ContainerLocalSystem";
const SERVICES: [&str; 2] = ["NVDisplay.ContainerLocalSystem", "NvContainerLocalSystem"];
/// Telemetria sesji gier, NvTopps i zdarzenia sterownika.
const PLUGINS: [&str; 3] = ["_NvGSTPlugin", "_NvTopps", "_DisplayDriverRAS"];
/// Miejsca, z których kontener czyta `DisableLoad` (kontener sesji - tylko ostatnie).
const PLUGIN_ROOTS: [&str; 3] = ["", r"\Parameters\LocalSystem", r"\Parameters\Session"];
const LOGS: [&str; 2] = ["NvcDispCorePlugin", "Watchdog"];
const HOST: &str = "prod.otel.kaizen.nvidia.com";
const MAX_FILE: u64 = 2 << 20;

/// Gdzie szukać; w testach klucz w HKCU i folder tymczasowy.
struct Env {
    root: reg::Hkey,
    service: String,
    dirs: Vec<PathBuf>,
    /// Zatrzymać usługi NVIDIA na czas zmian i uruchomić je ponownie.
    services: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Dword {
    path: String,
    name: String,
    before: Option<u32>,
    after: u32,
}

/// Tekst w pliku albo w rejestrze (parametry kontenera sesji).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Text {
    path: String,
    before: String,
    after: String,
}

/// Wartości sprzed zmian (`tune-backup.json`) albo zmiany do zrobienia.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
struct Changes {
    #[serde(default)]
    dwords: Vec<Dword>,
    #[serde(default)]
    session: Option<Text>,
    #[serde(default)]
    files: Vec<Text>,
}

impl Changes {
    fn is_empty(&self) -> bool {
        self.dwords.is_empty() && self.session.is_none() && self.files.is_empty()
    }

    /// Dopisuje zmiany po aktualizacji sterownika: wartości rejestru zostają
    /// najstarsze, pliki i parametry sesji są nowe (aktualizacja je podmieniła).
    fn merge(&mut self, new: &Changes) {
        for d in &new.dwords {
            if !self.dwords.iter().any(|o| o.path == d.path && o.name == d.name) {
                self.dwords.push(d.clone());
            }
        }
        if new.session.is_some() {
            self.session.clone_from(&new.session);
        }
        for f in &new.files {
            self.files.retain(|o| o.path != f.path);
            self.files.push(f.clone());
        }
    }
}

impl Env {
    fn real() -> Option<Env> {
        let image = reg::get_string(reg::HKLM, SERVICE, "ImagePath")?;
        let mut dirs: Vec<PathBuf> = driver_dir(&image).into_iter().collect();
        for (var, name) in [
            ("ProgramData", "NVIDIA Corporation"),
            ("ProgramData", "NVIDIA"),
            ("LOCALAPPDATA", "NVIDIA Corporation"),
            ("LOCALAPPDATA", "NVIDIA"),
            ("ProgramFiles(x86)", "NVIDIA Corporation"),
            ("ProgramFiles", "NVIDIA Corporation"),
        ] {
            if let Some(d) = std::env::var_os(var) {
                dirs.push(Path::new(&d).join(name));
            }
        }
        Some(Env { root: reg::HKLM, service: SERVICE.into(), dirs, services: true })
    }

    fn session_key(&self) -> String {
        format!(r"{}\Parameters\LocalSystem\Watchdog\Session", self.service)
    }

    fn plugin_keys(&self) -> impl Iterator<Item = String> + '_ {
        PLUGIN_ROOTS.iter().flat_map(move |r| PLUGINS.iter().map(move |p| format!(r"{}{r}\{p}", self.service)))
    }

    /// Czego brakuje do stanu „telemetria wyłączona”.
    fn pending(&self) -> Changes {
        let mut out = Changes::default();
        let mut check = |path: String, name: &str, after: u32| {
            let before = reg::get_dword(self.root, &path, name);
            if before != Some(after) {
                out.dwords.push(Dword { path, name: name.into(), before, after });
            }
        };
        for key in self.plugin_keys() {
            check(key, "DisableLoad", 1);
        }
        for name in LOGS {
            let path = format!(r"{}\Parameters\LocalSystem\{name}", self.service);
            if reg::exists(self.root, &path) {
                check(path, "LogLevel", 0);
            }
        }
        if let Some(before) = reg::get_string(self.root, &self.session_key(), "Parameters") {
            let after = zero_argument(&before);
            if after != before {
                out.session = Some(Text { path: self.session_key(), before, after });
            }
        }
        for path in self.files() {
            let Ok(before) = std::fs::read_to_string(&path) else { continue };
            let after = edit(&path, &before);
            if after != before {
                out.files.push(Text { path: path.to_string_lossy().into_owned(), before, after });
            }
        }
        out
    }

    /// Pliki ustawień NVIDIA; dowiązania są pomijane, żeby zapis nie wyszedł
    /// poza foldery NVIDIA.
    fn files(&self) -> Vec<PathBuf> {
        const REPARSE_POINT: u32 = 0x400;
        let mut out = Vec::new();
        let mut dirs = self.dirs.clone();
        dirs.retain(|d| std::fs::symlink_metadata(d).is_ok_and(|m| m.is_dir() && m.file_attributes() & REPARSE_POINT == 0));
        while let Some(dir) = dirs.pop() {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let Ok(m) = e.metadata() else { continue };
                if m.file_attributes() & REPARSE_POINT != 0 {
                    continue;
                }
                if m.is_dir() {
                    dirs.push(e.path());
                } else if m.len() <= MAX_FILE && kind(&e.path()).is_some() {
                    out.push(e.path());
                }
            }
        }
        out.sort();
        out
    }

    fn state(&self) -> State {
        let todo = self.pending();
        let blocked = PLUGINS.iter().filter(|p| !todo.dwords.iter().any(|d| d.path.ends_with(*p))).count();
        let logs = todo.dwords.iter().any(|d| d.name == "LogLevel") || todo.session.is_some() || todo.files.iter().any(|f| f.before.replace(HOST, "0.0.0.0") != f.after);
        let host = todo.files.iter().any(|f| f.before.contains(HOST));
        let total = PLUGINS.len();
        let logs = if logs { tr("włączone", "on") } else { tr("wyłączone", "off") };
        let mut text = crate::trf!(
            "zablokowane wtyczki telemetrii: {blocked} z {total}, logi usług NVIDIA: {logs}",
            "telemetry plugins blocked: {blocked} of {total}, NVIDIA service logs: {logs}"
        );
        if host {
            text += tr(", NVIDIA App wysyła dane do serwera telemetrii", ", NVIDIA App sends data to the telemetry server");
        }
        if todo.is_empty() {
            State::Optimized(text)
        } else {
            State::Default(text)
        }
    }

    /// `save` zapisuje kopię przed pierwszą zmianą; bez kopii nic nie zmieniamy.
    fn turn_off(&self, saved: Option<Changes>, save: impl Fn(&Changes) -> Result<(), String>) -> Result<(), String> {
        let todo = self.pending();
        if todo.is_empty() {
            return Ok(());
        }
        let mut backup = saved.unwrap_or_default();
        backup.merge(&todo);
        save(&backup)?;
        self.with_services_stopped(|errors| {
            for d in &todo.dwords {
                errors.extend(self.set_dword(&d.path, &d.name, Some(d.after)).err());
            }
            if let Some(s) = &todo.session {
                errors.extend(reg::replace_string(self.root, &s.path, "Parameters", &s.after).err());
            }
            for f in &todo.files {
                errors.extend(write(Path::new(&f.path), &f.after).err());
            }
        })
    }

    /// Cofa tylko to, co nadal ma wartość ustawioną przez program. Wtyczki
    /// zablokowane innym programem też są odblokowywane.
    fn turn_on(&self, saved: Option<Changes>) -> Result<(), String> {
        let saved = saved.unwrap_or_default();
        self.with_services_stopped(|errors| {
            for d in &saved.dwords {
                if reg::get_dword(self.root, &d.path, &d.name) == Some(d.after) {
                    errors.extend(self.set_dword(&d.path, &d.name, d.before).err());
                }
            }
            for key in self.plugin_keys() {
                let known = saved.dwords.iter().any(|d| d.path == key);
                if !known && reg::get_dword(self.root, &key, "DisableLoad") == Some(1) {
                    errors.extend(self.set_dword(&key, "DisableLoad", None).err());
                }
                reg::delete_empty(self.root, &key);
            }
            reg::delete_empty(self.root, &format!(r"{}\Parameters\Session", self.service));
            if let Some(s) = &saved.session {
                if reg::get_string(self.root, &s.path, "Parameters").as_ref() == Some(&s.after) {
                    errors.extend(reg::replace_string(self.root, &s.path, "Parameters", &s.before).err());
                }
            }
            for f in &saved.files {
                let path = Path::new(&f.path);
                if std::fs::read_to_string(path).is_ok_and(|t| t == f.after) {
                    errors.extend(write(path, &f.before).err());
                }
            }
        })
    }

    fn set_dword(&self, path: &str, name: &str, value: Option<u32>) -> Result<(), String> {
        reg::set_dword(self.root, path, name, value)?;
        if reg::get_dword(self.root, path, name) != value {
            return Err(crate::trf!("{name}: zapis nie został potwierdzony odczytem", "{name}: the write was not confirmed by reading back"));
        }
        Ok(())
    }

    /// Usługi trzymają pliki i czytają ustawienia tylko przy starcie.
    /// Uruchamiane są te, które działały, także po błędzie w `change`.
    fn with_services_stopped(&self, change: impl FnOnce(&mut Vec<String>)) -> Result<(), String> {
        use crate::tune::service;
        struct Restart(Vec<&'static str>);
        impl Drop for Restart {
            fn drop(&mut self) {
                for name in self.0.drain(..) {
                    let _ = service::start(name);
                }
            }
        }
        let mut errors = Vec::new();
        let mut stopped = Restart(Vec::new());
        if self.services {
            for name in SERVICES {
                if service::state(name).is_ok_and(|(_, running)| running) {
                    // Przed zatrzymaniem: usługa, która nie zdążyła się zatrzymać, też ma wrócić.
                    stopped.0.push(name);
                    errors.extend(service::stop(name).err());
                }
            }
        }
        change(&mut errors);
        for name in std::mem::take(&mut stopped.0) {
            errors.extend(service::start(name).err());
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}

/// Pozycja na liście; `None` bez usługi sterownika NVIDIA.
pub fn state() -> Option<State> {
    Env::real().map(|e| e.state())
}

/// `on` = telemetria wyłączona.
pub fn set(on: bool) -> Result<(), String> {
    let env = Env::real().ok_or_else(|| tr("nie znaleziono sterownika NVIDIA", "NVIDIA driver not found").to_owned())?;
    let saved: Option<Changes> = match crate::tune::original(KEY) {
        Some(v) => Some(serde_json::from_value(v).map_err(|e| e.to_string())?),
        None => None,
    };
    if on {
        env.turn_off(saved, |b| {
            let value = serde_json::to_value(b).map_err(|e| e.to_string())?;
            crate::tune::replace_original(KEY, value.clone());
            if crate::tune::original(KEY) == Some(value) {
                Ok(())
            } else {
                Err(tr("nie udało się zapisać kopii ustawień - nic nie zmieniono", "could not save the backup - nothing was changed").into())
            }
        })?;
        if matches!(env.state(), State::Optimized(_)) {
            Ok(())
        } else {
            Err(tr("część ustawień telemetrii wróciła - zamknij NVIDIA App i spróbuj ponownie", "some telemetry settings came back - close NVIDIA App and try again").into())
        }
    } else {
        env.turn_on(saved)?;
        crate::tune::forget(KEY);
        Ok(())
    }
}

/// Folder pakietu działającego sterownika w DriverStore.
fn driver_dir(image: &str) -> Option<PathBuf> {
    let end = image.to_ascii_lowercase().find(".exe")? + 4;
    let image = image[..end].trim_start_matches('"');
    let windows = std::env::var("SystemRoot").ok()?;
    let exe = match image.get(..12) {
        Some(p) if p.eq_ignore_ascii_case("%SystemRoot%") => format!("{windows}{}", &image[12..]),
        _ => image.to_owned(),
    };
    let dir = Path::new(&exe).parent()?.parent()?;
    let store = format!(r"{windows}\System32\DriverStore\FileRepository\").to_ascii_lowercase();
    dir.to_string_lossy().to_ascii_lowercase().starts_with(&store).then(|| dir.to_owned())
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// .conf i .json: `"LogLevel": 3`.
    Json,
    /// .nvi: `"LogLevel" value="3"`.
    Nvi,
    /// `-l` i poziom w osobnych wierszach.
    Arguments,
}

fn kind(path: &Path) -> Option<Kind> {
    let ext = path.extension().map(|e| e.to_ascii_lowercase()).unwrap_or_default();
    if ext == "conf" || ext == "json" {
        Some(Kind::Json)
    } else if ext == "nvi" {
        Some(Kind::Nvi)
    } else if is_named(path, "arguments.txt") && path.to_string_lossy().contains("Display.NvContainer") {
        Some(Kind::Arguments)
    } else {
        None
    }
}

fn is_named(path: &Path, name: &str) -> bool {
    path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name))
}

/// Treść pliku po wyłączeniu logów i telemetrii (bez zmian, gdy nic nie trzeba).
fn edit(path: &Path, text: &str) -> String {
    match kind(path) {
        Some(Kind::Arguments) => zero_argument(text),
        Some(Kind::Nvi) => zero_levels(text, Kind::Nvi),
        Some(Kind::Json) => {
            let mut out = zero_levels(&add_levels(text), Kind::Json);
            if is_named(path, "product-config.json") {
                out = replace_value(&out, "\"level\"", "\"debug\"", "\"error\"");
            }
            let web = path.to_string_lossy().to_ascii_lowercase().ends_with(r"\www\assets\config\config.json");
            if web || is_named(path, "NvTelemetry.json") {
                out = out.replace(HOST, "0.0.0.0");
            }
            // Plik, który był poprawnym JSON-em, musi nim zostać.
            let valid = |t: &str| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).is_ok();
            if valid(text) && !valid(&out) {
                return text.to_owned();
            }
            out
        }
        None => text.to_owned(),
    }
}

/// `-l 3` -> `-l 0` (w wierszu poleceń albo z poziomem w następnym wierszu).
fn zero_argument(text: &str) -> String {
    let mut out = text.as_bytes().to_vec();
    let space = |i: usize| text.as_bytes().get(i).is_none_or(u8::is_ascii_whitespace);
    for (i, _) in text.match_indices("-l") {
        let digit = skip_spaces(text, i + 2);
        if (i == 0 || space(i - 1)) && digit > i + 2 && is_level(text, digit) && space(digit + 1) {
            out[digit] = b'0';
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

fn zero_levels(text: &str, kind: Kind) -> String {
    let mut out = text.as_bytes().to_vec();
    for (i, key) in text.to_ascii_lowercase().match_indices("\"loglevel\"") {
        let mut at = skip_spaces(text, i + key.len());
        let parts: &[&str] = if kind == Kind::Nvi { &["value", "=", "\""] } else { &[":"] };
        let mut found = true;
        for part in parts {
            found &= text[at..].starts_with(part);
            if !found {
                break;
            }
            at = skip_spaces(text, at + part.len());
        }
        let end = text.as_bytes().get(at + 1).is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'.' && *c != b'_');
        if found && is_level(text, at) && end {
            out[at] = b'0';
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// Dopisuje `"logLevel": 0` po `"logSizeLimit"` w obiektach bez poziomu logów.
fn add_levels(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.len();
        out.push_str(line);
        let body = line.trim_end_matches(['\r', '\n']);
        let newline = &line[body.len()..];
        let trimmed = body.trim_start();
        let value = trimmed.strip_prefix("\"logSizeLimit\"").and_then(|r| r.trim_start().strip_prefix(':')).map(str::trim);
        if let Some(value) = value.filter(|_| !newline.is_empty()) {
            let number = value.trim_end_matches(',').trim_end();
            let object = (text[..start].rfind('{'), text[end..].find('}'));
            if let (true, (Some(a), Some(b))) = (!number.is_empty() && number.bytes().all(|c| c.is_ascii_digit()), object) {
                if !text[a..end + b].to_ascii_lowercase().contains("\"loglevel\"") {
                    let indent = &body[..body.len() - trimmed.len()];
                    let comma = if value.ends_with(',') { "," } else { "" };
                    if comma.is_empty() {
                        out.truncate(out.len() - line.len() + body.trim_end().len());
                        out.push(',');
                        out.push_str(newline);
                    }
                    out.push_str(&format!("{indent}\"logLevel\": 0{comma}{newline}"));
                }
            }
        }
        start = end;
    }
    out
}

/// Zamienia wartość `from` klucza `key` na `to`.
fn replace_value(text: &str, key: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (i, _) in text.match_indices(key) {
        let colon = skip_spaces(text, i + key.len());
        if text[colon..].starts_with(':') {
            let at = skip_spaces(text, colon + 1);
            if text[at..].starts_with(from) {
                out.push_str(&text[done..at]);
                out.push_str(to);
                done = at + from.len();
            }
        }
    }
    out.push_str(&text[done..]);
    out
}

fn skip_spaces(text: &str, from: usize) -> usize {
    from + text.as_bytes()[from..].iter().take_while(|c| c.is_ascii_whitespace()).count()
}

fn is_level(text: &str, at: usize) -> bool {
    text.as_bytes().get(at).is_some_and(|c| (b'1'..=b'6').contains(c))
}

/// Zapis w miejscu. Pliki sterownika w DriverStore należą do TrustedInstaller:
/// administrator zapisuje je z uprawnieniem przywracania kopii, bez zmiany
/// właściciela i listy dostępu.
fn write(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    let before = std::fs::read(path).map_err(fail)?;
    let mut file = {
        let _privilege = Privilege::enable("SeRestorePrivilege");
        std::fs::OpenOptions::new().write(true).custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(path).map_err(fail)?
    };
    let mut put = |data: &[u8]| -> std::io::Result<()> {
        use std::io::Seek;
        file.rewind()?;
        file.write_all(data)?;
        file.set_len(data.len() as u64)?;
        file.sync_all()
    };
    if let Err(e) = put(text.as_bytes()) {
        let _ = put(&before);
        return Err(fail(e));
    }
    drop(file);
    if std::fs::read(path).map_err(fail)? != text.as_bytes() {
        return Err(crate::trf!("{}: zapis nie został potwierdzony odczytem", "{}: the write was not confirmed by reading back", path.display()));
    }
    Ok(())
}

/// Uprawnienie procesu włączone na czas życia wartości (tylko administrator).
struct Privilege(windows::Win32::Foundation::HANDLE, windows::Win32::Security::TOKEN_PRIVILEGES);

impl Privilege {
    fn enable(name: &str) -> Option<Privilege> {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Security::*;
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut token = HANDLE::default();
        // SAFETY: token bieżącego procesu, zamykany w Drop; struktury mają poprawne rozmiary.
        unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token).ok()?;
            let mut guard = Privilege(token, TOKEN_PRIVILEGES { PrivilegeCount: 0, ..Default::default() });
            let mut luid = Default::default();
            LookupPrivilegeValueW(None, &windows::core::HSTRING::from(name), &mut luid).ok()?;
            let new = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
            let mut size = 0;
            AdjustTokenPrivileges(token, false, Some(&new), size_of::<TOKEN_PRIVILEGES>() as u32, Some(&mut guard.1), Some(&mut size)).ok()?;
            Some(guard)
        }
    }
}

impl Drop for Privilege {
    fn drop(&mut self) {
        use windows::Win32::Security::AdjustTokenPrivileges;
        // SAFETY: token z OpenProcessToken; przywracamy poprzedni stan uprawnienia.
        unsafe {
            if self.1.PrivilegeCount > 0 {
                let _ = AdjustTokenPrivileges(self.0, false, Some(&self.1), 0, None, None);
            }
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits() {
        let json = |t: &str| edit(Path::new("a.json"), t);
        assert_eq!(json("{\"logLevel\" : 3, \"LogLevel\":6}"), "{\"logLevel\" : 0, \"LogLevel\":0}");
        for same in ["{\"LogLevel\": 0}", "{\"LogLevel\": 30}", "{\"LogLevel\": 3.5}", "{\"level\": \"debug\"}", "{\"x\": \"prod.otel.kaizen.nvidia.com\"}", "\"logLevel\""] {
            assert_eq!(json(same), same);
        }
        assert_eq!(edit(Path::new("messagebus.conf"), "\"LogLevel\": 4,\r\n"), "\"LogLevel\": 0,\r\n");
        assert_eq!(edit(Path::new("a.nvi"), "<string name=\"LogLevel\" value=\"3\"/>"), "<string name=\"LogLevel\" value=\"0\"/>");
        assert_eq!(edit(Path::new("a.nvi"), "\"LogLevel\" value=\"12\""), "\"LogLevel\" value=\"12\"");
        // Brakujący poziom logów, z przecinkiem i na końcu obiektu.
        assert_eq!(json("{\r\n  \"logSizeLimit\": 10,\r\n  \"a\": 1\r\n}"), "{\r\n  \"logSizeLimit\": 10,\r\n  \"logLevel\": 0,\r\n  \"a\": 1\r\n}");
        assert_eq!(json("{\n  \"a\": 1,\n  \"logSizeLimit\": 10\n}"), "{\n  \"a\": 1,\n  \"logSizeLimit\": 10,\n  \"logLevel\": 0\n}");
        assert_eq!(json("{\n\"logSizeLimit\": 10,\n\"logLevel\": 2\n}"), "{\n\"logSizeLimit\": 10,\n\"logLevel\": 0\n}");
        assert_eq!(edit(Path::new("product-config.json"), "{\"level\": \"debug\"}"), "{\"level\": \"error\"}");
        assert_eq!(edit(Path::new("NvTelemetry.json"), "{\"u\": \"https://prod.otel.kaizen.nvidia.com/v1\"}"), "{\"u\": \"https://0.0.0.0/v1\"}");
        assert!(edit(Path::new(r"C:\x\www\assets\config\config.json"), &format!("{{\"collectorUrl\": \"{HOST}\"}}")).contains("0.0.0.0"));
        // Prawdziwe argumenty kontenera sterownika.
        let args = Path::new(r"C:\d\Display.NvContainer\arguments.txt");
        assert_eq!(edit(args, "-f\r\na-l 3.log\r\n-l\r\n3\r\n-d\r\n"), "-f\r\na-l 3.log\r\n-l\r\n0\r\n-d\r\n");
        assert_eq!(edit(Path::new("arguments.txt"), "-l\r\n3\r\n"), "-l\r\n3\r\n");
        assert_eq!(zero_argument(r"-d C:\plugins\Session -r -l 3 -p 30000 /ert"), r"-d C:\plugins\Session -r -l 0 -p 30000 /ert");
    }

    #[test]
    fn active_driver_folder() {
        let dir = driver_dir(r"%SystemRoot%\System32\DriverStore\FileRepository\nvmdig.inf_amd64_0e\Display.NvContainer\NVDisplay.Container.exe -arg <ExeDir>\arguments.txt").unwrap();
        assert!(dir.ends_with(r"DriverStore\FileRepository\nvmdig.inf_amd64_0e"));
        assert_eq!(driver_dir(r"C:\Users\x\a\b\NVDisplay.Container.exe"), None);
    }

    struct Fake(Env, PathBuf);
    impl Fake {
        fn new(name: &str) -> Fake {
            let id = format!("tc-nvtel-{name}-{}", std::process::id());
            let dir = std::env::temp_dir().join(&id);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("Display.NvContainer")).unwrap();
            std::fs::write(dir.join(r"Display.NvContainer\arguments.txt"), "-l\r\n3\r\n-r\r\n").unwrap();
            std::fs::write(dir.join("NvTelemetry.json"), format!("{{\"logLevel\": 2, \"url\": \"https://{HOST}\"}}")).unwrap();
            let e = Env { root: reg::HKCU, service: format!(r"Software\{id}\svc"), dirs: vec![dir.clone()], services: false };
            let ls = format!(r"{}\Parameters\LocalSystem", e.service);
            reg::set_dword(e.root, &format!(r"{ls}\NvcDispCorePlugin"), "LogLevel", Some(3)).unwrap();
            reg::set_dword(e.root, &format!(r"{ls}\Watchdog"), "LogLevel", Some(0)).unwrap();
            reg::set_string(e.root, &e.session_key(), "Parameters", Some("-r -l 3 -p 30000")).unwrap();
            Fake(e, dir)
        }
        fn snapshot(&self) -> (Vec<Option<u32>>, Option<String>, Vec<String>) {
            let e = &self.0;
            let mut d: Vec<_> = e.plugin_keys().map(|k| reg::get_dword(e.root, &k, "DisableLoad")).collect();
            d.push(reg::get_dword(e.root, &format!(r"{}\Parameters\LocalSystem\NvcDispCorePlugin", e.service), "LogLevel"));
            (d, reg::get_string(e.root, &e.session_key(), "Parameters"), e.files().iter().map(|f| std::fs::read_to_string(f).unwrap()).collect())
        }
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.1);
            let key = self.0.service.trim_end_matches(r"\svc").to_owned();
            let _ = std::process::Command::new("reg").args(["delete", &format!(r"HKCU\{key}"), "/f"]).output();
        }
    }

    #[test]
    fn off_and_back() {
        let f = Fake::new("round");
        let e = &f.0;
        let before = f.snapshot();
        assert!(matches!(e.state(), State::Default(t) if t.contains("0")));
        // Bez kopii nic się nie zmienia.
        assert!(e.turn_off(None, |_| Err("x".into())).is_err());
        assert_eq!(f.snapshot(), before);
        let saved = std::cell::RefCell::new(None);
        let save = |b: &Changes| {
            // Kopia przechodzi przez JSON, jak w tune-backup.json.
            *saved.borrow_mut() = Some(serde_json::from_str::<Changes>(&serde_json::to_string(b).unwrap()).unwrap());
            Ok(())
        };
        e.turn_off(None, save).unwrap();
        assert!(matches!(e.state(), State::Optimized(_)));
        let off = f.snapshot();
        assert_eq!(off.1.as_deref(), Some("-r -l 0 -p 30000"));
        assert!(off.2.iter().all(|t| !t.contains(HOST) && !t.contains('3')));
        // Aktualizacja sterownika przywraca logi i podmienia plik; blokady wtyczek zostają.
        std::fs::write(f.1.join(r"Display.NvContainer\arguments.txt"), "-l\r\n5\r\n-new\r\n").unwrap();
        reg::set_dword(e.root, &format!(r"{}\Parameters\LocalSystem\NvcDispCorePlugin", e.service), "LogLevel", Some(3)).unwrap();
        assert!(matches!(e.state(), State::Default(t) if t.contains("3 z 3") || t.contains("3 of 3")));
        let first = saved.borrow().clone();
        e.turn_off(first, save).unwrap();
        // Cofnięcie: wartości sprzed zmian i nowy plik sterownika.
        e.turn_on(saved.borrow().clone()).unwrap();
        let after = f.snapshot();
        assert_eq!((after.0, after.1), (before.0, before.1));
        assert!(after.2.contains(&"-l\r\n5\r\n-new\r\n".to_string()) && after.2.iter().any(|t| t.contains(HOST)));
        // Puste klucze utworzone przez program znikają.
        assert!(!reg::exists(e.root, &format!(r"{}\Parameters\Session", e.service)));
    }

    #[test]
    fn plugins_blocked_by_another_program() {
        let f = Fake::new("other");
        let e = &f.0;
        for k in e.plugin_keys() {
            reg::set_dword(e.root, &k, "DisableLoad", Some(1)).unwrap();
        }
        e.turn_on(None).unwrap();
        assert!(f.snapshot().0[..9].iter().all(Option::is_none));
    }

    #[test]
    fn restore_leaves_values_changed_since() {
        let f = Fake::new("since");
        let e = &f.0;
        let saved = std::cell::RefCell::new(None);
        e.turn_off(None, |b| { *saved.borrow_mut() = Some(b.clone()); Ok(()) }).unwrap();
        std::fs::write(f.1.join("NvTelemetry.json"), "{\"mine\": 1}").unwrap();
        e.turn_on(saved.into_inner()).unwrap();
        assert_eq!(std::fs::read_to_string(f.1.join("NvTelemetry.json")).unwrap(), "{\"mine\": 1}");
    }

    /// Włączenie, cofnięcie i ponowne włączenie na tym komputerze (ZMIENIA
    /// SYSTEM, wymaga administratora; telemetria zostaje wyłączona):
    /// `TC_TUNE_BACKUP=<plik> cargo test nv_telemetry_roundtrip -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn nv_telemetry_roundtrip() {
        std::env::var("TC_TUNE_BACKUP").expect("TC_TUNE_BACKUP");
        eprintln!("przed: {:?}", state());
        let mut results = Vec::new();
        for on in [true, false, true] {
            let start = std::time::Instant::now();
            let r = set(on);
            let running = SERVICES.map(|s| crate::tune::service::state(s).map(|x| x.1).ok());
            eprintln!("{on}: {r:?} {:?}\n  {:?}\n  usługi {running:?}", start.elapsed(), state());
            results.push(r.is_ok() && matches!(state(), Some(State::Optimized(_))) == on);
        }
        assert_eq!(results, [true; 3]);
    }

    /// Stan na tym komputerze i lista zmian, bez zapisu:
    /// `cargo test nv_telemetry_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn nv_telemetry_live() {
        let start = std::time::Instant::now();
        let Some(e) = Env::real() else { return eprintln!("brak sterownika NVIDIA") };
        eprintln!("{:?}\nczas {:?}, pliki {}", e.state(), start.elapsed(), e.files().len());
        let todo = e.pending();
        for d in &todo.dwords {
            eprintln!("{} {} {:?} -> {}", d.path, d.name, d.before, d.after);
        }
        for t in todo.session.iter().chain(&todo.files) {
            eprintln!("{}\n  {:?}\n  {:?}", t.path, t.before, t.after);
        }
    }
}
