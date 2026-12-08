//! Wersja przenośna (portable): program rozpakowany z archiwum
//! `TuneCenter-Portable.zip` do dowolnego folderu (np. na pendrive), bez
//! instalatora.
//!
//! Wersję przenośną rozpoznaje plik `portable.txt` obok `tunecenter.exe`
//! (dodaje go `build-portable.ps1`). Ustawienia i profile i tak są zapisywane
//! obok programu, więc w trybie przenośnym zmienia się tylko:
//! - aktualizacja: zamiast instalatora pobierane jest archiwum ZIP wersji
//!   przenośnej, a jego pliki podmieniają pliki w folderze programu
//!   (`apply_update`); ustawienia użytkownika zostają,
//! - benchmark graficzny Tune Mark trafia do folderu programu, a nie do
//!   `%LOCALAPPDATA%`,
//! - bez pliku `default-language.txt` (pisze go tylko instalator) język
//!   programu wynika z języka Windows.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Znacznik wersji przenośnej obok `tunecenter.exe`.
pub const MARKER: &str = "portable.txt";
/// Nazwa programu w archiwum.
const EXE: &str = "tunecenter.exe";
/// Końcówka plików odłożonych przy aktualizacji (usuwane przy starcie).
const OLD: &str = "old";

/// Folder programu.
pub fn dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

/// Czy program działa jako wersja przenośna.
pub fn is_portable() -> bool {
    static PORTABLE: OnceLock<bool> = OnceLock::new();
    *PORTABLE.get_or_init(|| dir().is_some_and(|d| d.join(MARKER).is_file()))
}

/// Pliki użytkownika, których aktualizacja nigdy nie nadpisuje
/// (ustawienia, profile, stany, raporty).
pub fn is_user_file(rel: &Path) -> bool {
    let name = rel
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let top_level = rel.components().count() == 1;
    name.ends_with(".json")
        || name.ends_with(".pending")
        || name.ends_with(".log")
        || name.ends_with(".pdb")
        || name == "default-language.txt"
        || (top_level && name.starts_with("tunecenter-diagnostics"))
        || rel
            .components()
            .next()
            .is_some_and(|c| c.as_os_str().eq_ignore_ascii_case("TuneMark"))
}

/// Usuwa pliki `*.old` zostawione przez poprzednią aktualizację (działający
/// wtedy `tunecenter.exe` można było tylko przemianować).
pub fn cleanup_old() {
    if let Some(dir) = dir() {
        remove_old(&dir, 0);
    }
}

fn remove_old(dir: &Path, depth: u32) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            // Tylko foldery z archiwum (modules, licenses) - bez gier i TuneMark.
            if depth == 0 && !path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("TuneMark")) {
                remove_old(&path, depth + 1);
            }
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(OLD)) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// `tar.exe` z Windows 10 (1803+) i 11 rozpakowuje archiwa ZIP.
fn tar() -> std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let system = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let mut cmd = std::process::Command::new(system.join("System32").join("tar.exe"));
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        cmd
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("bsdtar")
    }
}

/// Folder z `tunecenter.exe` w rozpakowanym archiwum: główny albo jedyny podfolder.
fn package_root(unpacked: &Path) -> Option<PathBuf> {
    if unpacked.join(EXE).is_file() {
        return Some(unpacked.to_path_buf());
    }
    let mut dirs = std::fs::read_dir(unpacked)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path());
    let only = dirs.next()?;
    (dirs.next().is_none() && only.join(EXE).is_file()).then_some(only)
}

/// Wszystkie pliki pod `root` jako ścieżki względne.
fn files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => stack.push(path),
                Ok(t) if t.is_file() => {
                    if let Ok(rel) = path.strip_prefix(root) {
                        out.push(rel.to_path_buf());
                    }
                }
                _ => {}
            }
        }
    }
    out.sort();
    out
}

fn with_old(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(OLD);
    path.with_file_name(name)
}

/// Kopiuje jeden plik nad istniejący. Plik w użyciu (działający program)
/// jest najpierw przemianowany na `*.old` - Windows na to pozwala.
fn replace(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    if std::fs::copy(src, dst).is_ok() {
        return Ok(());
    }
    let old = with_old(dst);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(dst, &old).map_err(|e| format!("{}: {e}", dst.display()))?;
    std::fs::copy(src, dst).map(|_| ()).map_err(|e| {
        // Przywraca poprzedni plik, żeby program dalej się uruchamiał.
        let _ = std::fs::rename(&old, dst);
        format!("{}: {e}", dst.display())
    })
}

/// Rozpakowuje archiwum wersji przenośnej i podmienia pliki programu w `target`.
/// Pliki użytkownika (`is_user_file`) zostają bez zmian.
pub fn apply_update_to(zip: &Path, target: &Path) -> Result<(), String> {
    let unpacked = std::env::temp_dir().join(format!("TuneCenter-portable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&unpacked);
    std::fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
    let result = (|| {
        let status = tar()
            .arg("-xf")
            .arg(zip)
            .arg("-C")
            .arg(&unpacked)
            .status()
            .map_err(|e| crate::trf!("nie udało się uruchomić tar ({e})", "could not run tar ({e})"))?;
        if !status.success() {
            return Err(crate::i18n::tr(
                "nie udało się rozpakować archiwum",
                "could not unpack the archive",
            )
            .to_owned());
        }
        let root = package_root(&unpacked).ok_or_else(|| {
            crate::i18n::tr(
                "w archiwum nie ma tunecenter.exe",
                "the archive does not contain tunecenter.exe",
            )
            .to_owned()
        })?;
        crate::update::check_executable(&root.join(EXE))?;
        // Program na końcu: przy błędzie wcześniej zostaje stara, działająca wersja.
        let mut list: Vec<PathBuf> = files(&root)
            .into_iter()
            .filter(|rel| !is_user_file(rel))
            .collect();
        list.sort_by_key(|rel| rel.as_os_str().eq_ignore_ascii_case(EXE));
        for rel in &list {
            replace(&root.join(rel), &target.join(rel))?;
        }
        // Archiwum zawsze ma znacznik, ale gdyby go nie miało - folder zostaje przenośny.
        let marker = target.join(MARKER);
        if !marker.exists() {
            let _ = std::fs::write(marker, "Tune Center portable\r\n");
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&unpacked);
    result
}

/// Aktualizacja wersji przenośnej z pobranego archiwum i ponowne uruchomienie.
/// Nowa kopia (`--restart`) czeka, aż obecna się zamknie.
pub fn apply_update(zip: &Path) -> Result<(), String> {
    let dir = dir().ok_or_else(|| "?".to_owned())?;
    apply_update_to(zip, &dir)?;
    std::process::Command::new(dir.join(EXE))
        .arg("--restart")
        .current_dir(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            crate::trf!(
                "nie udało się uruchomić nowej wersji ({e})",
                "could not start the new version ({e})"
            )
        })
}

/// Język Windows: czy angielski (każdy inny niż polski).
pub fn system_language_is_english() -> bool {
    #[cfg(windows)]
    {
        // SAFETY: funkcja bez argumentów, zwraca identyfikator języka.
        let lang = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
        const LANG_POLISH: u16 = 0x15;
        lang & 0x3ff != LANG_POLISH
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_user_files() {
        for user in [
            "tunecenter-config.json",
            "gpu-profiles.json",
            "gpu-autoapply.pending",
            "default-language.txt",
            "tunecenter-crash.log",
            "tunecenter-diagnostics-2026.txt",
            "TuneMark/app/x.exe",
        ] {
            assert!(is_user_file(Path::new(user)), "{user}");
        }
        for program in [
            "tunecenter.exe",
            "portable.txt",
            "LICENSE",
            "modules/IntelMSR.bin",
            "modules/version.txt",
            "licenses/RUST-CRATES.txt",
        ] {
            assert!(!is_user_file(Path::new(program)), "{program}");
        }
    }

    #[test]
    fn names_old_files() {
        assert_eq!(with_old(Path::new("a/tunecenter.exe")), Path::new("a/tunecenter.exe.old"));
    }

    #[test]
    fn replaces_files_and_keeps_settings() {
        let base = std::env::temp_dir().join(format!("tc-portable-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (src, dst) = (base.join("src"), base.join("dst"));
        std::fs::create_dir_all(src.join("modules")).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(src.join("tunecenter.exe"), "new").unwrap();
        std::fs::write(src.join("modules").join("a.bin"), "mod").unwrap();
        std::fs::write(src.join("tunecenter-config.json"), "{}").unwrap();
        std::fs::write(dst.join("tunecenter.exe"), "old").unwrap();
        std::fs::write(dst.join("tunecenter-config.json"), "{\"mine\":1}").unwrap();

        for rel in files(&src).into_iter().filter(|r| !is_user_file(r)) {
            replace(&src.join(&rel), &dst.join(&rel)).unwrap();
        }
        assert_eq!(std::fs::read_to_string(dst.join("tunecenter.exe")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(dst.join("modules").join("a.bin")).unwrap(), "mod");
        assert_eq!(
            std::fs::read_to_string(dst.join("tunecenter-config.json")).unwrap(),
            "{\"mine\":1}"
        );
        assert_eq!(package_root(&src), Some(src.clone()));
        assert_eq!(package_root(&base.join("dst").join("modules")), None);
        let _ = std::fs::remove_dir_all(&base);
    }
}
