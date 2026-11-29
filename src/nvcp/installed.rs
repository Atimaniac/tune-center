//! Zainstalowane gry do podpowiedzi na liście programów: nazwa gry ze sklepu
//! i jej pliki .exe, po których sterownik rozpoznaje profil.

use std::path::Path;
use std::sync::{Arc, Mutex};

/// Gra znaleziona na dysku.
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub name: String,
    /// Pełne ścieżki plików .exe gry, od największego (najwyżej 12).
    pub exes: Vec<String>,
}

/// Podpowiedź na liście: gra i jej profil sterownika.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub game: String,
    /// Nazwa profilu sterownika; `None` - gra nie ma jeszcze profilu.
    pub profile: Option<String>,
    /// Plik, dla którego powstanie profil, gdy gra go nie ma.
    pub exe: String,
}

/// Pliki pomocnicze, które nie są grą: instalatory, zgłaszanie awarii,
/// anti-cheat. Ich nazwy powtarzają się w wielu grach, więc profil znaleziony
/// po takiej nazwie należałby do innego programu.
pub fn is_helper(exe: &str) -> bool {
    let n = exe.to_ascii_lowercase();
    [
        "crash", "unins", "setup", "install", "redist", "vc_redist", "vcredist", "dxsetup", "dotnet", "launcher", "updater",
        "easyanticheat", "battleye", "beservice", "cefprocess", "subprocess", "helper", "report", "touchup", "cleanup",
        "bootstrap", "attestation", "downloader", "browser", "service", "agent", "compiler", "7za", "config", "_info", "info.exe",
    ]
    .iter()
    .any(|k| n.contains(k))
}

/// Pliki .exe z folderu gry (do 5 poziomów w głąb), bez pomocniczych,
/// od największego - właściwy plik gry jest zwykle największy.
pub fn exes(dir: &Path) -> Vec<String> {
    let mut found: Vec<(u64, String)> = Vec::new();
    let mut level = vec![dir.to_path_buf()];
    for _ in 0..5 {
        let mut next = Vec::new();
        for d in &level {
            let Ok(entries) = std::fs::read_dir(d) else { continue };
            for e in entries.flatten() {
                let Ok(kind) = e.file_type() else { continue };
                let name = e.file_name().to_string_lossy().into_owned();
                if kind.is_dir() {
                    if !kind.is_symlink() && !crate::fastload::skip_dir(&name) {
                        next.push(e.path());
                    }
                } else if name.to_ascii_lowercase().ends_with(".exe") && !is_helper(&name) {
                    found.push((e.metadata().map(|m| m.len()).unwrap_or(0), e.path().to_string_lossy().into_owned()));
                }
            }
        }
        level = next;
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut out: Vec<String> = Vec::new();
    for (_, path) in found {
        // Ten sam plik w kilku folderach (np. kopie dla różnych sklepów) raz.
        if !out.iter().any(|o| file_name(o).eq_ignore_ascii_case(file_name(&path))) {
            out.push(path);
        }
        if out.len() == 12 {
            break;
        }
    }
    out
}

/// Nazwa pliku z pełnej ścieżki.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Podpowiedzi dla gier: `profile_of` szuka profilu sterownika po pełnej
/// ścieżce pliku (sterownik rozróżnia nią gry o tej samej nazwie pliku).
/// Gry bez żadnego pliku .exe są pomijane.
pub fn suggest(games: &[Game], profile_of: &dyn Fn(&str) -> Option<String>) -> Vec<Suggestion> {
    games
        .iter()
        .filter_map(|g| {
            let first = g.exes.first()?;
            let hit = g.exes.iter().find_map(|exe| profile_of(exe).map(|p| (p, exe)));
            let (profile, exe) = match hit {
                Some((profile, exe)) => (Some(profile), exe),
                None => (None, first),
            };
            Some(Suggestion { game: g.name.clone(), profile, exe: file_name(exe).to_owned() })
        })
        .collect()
}

/// Lista gier wczytywana w tle (przeglądanie folderów trwa chwilę).
#[derive(Clone, Default)]
pub struct Loader {
    games: Arc<Mutex<Option<Vec<Game>>>>,
    started: Arc<Mutex<bool>>,
}

impl Loader {
    /// Gry, gdy są już wczytane; pierwsze wywołanie uruchamia wczytywanie.
    pub fn games(&self, repaint: impl Fn() + Send + 'static) -> Option<Vec<Game>> {
        if let Ok(mut started) = self.started.lock() {
            if !*started {
                *started = true;
                let slot = self.games.clone();
                crate::spawn("nvcp-games", move || {
                    let list: Vec<Game> = crate::shaders::games::find_all()
                        .into_iter()
                        .map(|g| Game { exes: exes(&g.dir), name: g.name })
                        .collect();
                    if let Ok(mut s) = slot.lock() {
                        *s = Some(list);
                    }
                    repaint();
                });
            }
        }
        self.games.lock().ok().and_then(|g| g.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_are_skipped() {
        assert!(is_helper("UnityCrashHandler64.exe"));
        assert!(is_helper("CrashReportClient.exe"));
        assert!(is_helper("unins000.exe"));
        assert!(is_helper("EasyAntiCheat_EOS_Setup.exe"));
        assert!(!is_helper("Palworld-Win64-Shipping.exe"));
        assert!(!is_helper("witcher3.exe"));
    }

    #[test]
    fn finds_game_exes() {
        let dir = std::env::temp_dir().join(format!("tc-nvcp-games-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Game").join("Binaries").join("Win64")).unwrap();
        std::fs::create_dir_all(dir.join("_CommonRedist")).unwrap();
        std::fs::write(dir.join("Game.exe"), vec![0u8; 100]).unwrap();
        std::fs::write(dir.join("Game").join("Binaries").join("Win64").join("Game-Win64-Shipping.exe"), vec![0u8; 5000]).unwrap();
        std::fs::write(dir.join("CrashReportClient.exe"), vec![0u8; 9000]).unwrap();
        std::fs::write(dir.join("_CommonRedist").join("tool.exe"), vec![0u8; 9000]).unwrap();
        std::fs::write(dir.join("readme.txt"), b"x").unwrap();
        // Największy plik gry pierwszy; pomocnicze i instalatory pominięte.
        let found = exes(&dir);
        assert_eq!(found.iter().map(|p| file_name(p)).collect::<Vec<_>>(), vec!["Game-Win64-Shipping.exe", "Game.exe"]);
        assert!(found[0].contains("Binaries"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Gry tego komputera i ich profile sterownika (tylko odczyt):
    /// `cargo test installed_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn installed_live() {
        let api = std::sync::Arc::new(crate::nvcp::api::Api::load().expect("NVAPI"));
        let drs = crate::nvcp::drs::Drs::open(api).expect("DRS");
        let games: Vec<Game> =
            crate::shaders::games::find_all().into_iter().map(|g| Game { exes: exes(&g.dir), name: g.name }).collect();
        for g in &games {
            eprintln!("{}: {:?}", g.name, g.exes);
        }
        for s in suggest(&games, &|exe| drs.profile_of_app(exe).ok().flatten()) {
            eprintln!("{:<32} -> {:?} via {}", s.game, s.profile, s.exe);
        }
    }

    #[test]
    fn suggestions() {
        let games = [
            Game { name: "Alpha".into(), exes: vec!["D:/g/alpha-shipping.exe".into(), "D:/g/alpha.exe".into()] },
            Game { name: "Beta".into(), exes: vec!["D:/g/beta.exe".into()] },
            Game { name: "Empty".into(), exes: vec![] },
        ];
        let lookup = |exe: &str| (exe == "D:/g/alpha.exe").then(|| "Alpha Game".to_owned());
        let s = suggest(&games, &lookup);
        assert_eq!(
            s,
            vec![
                // Profil znaleziony po drugim pliku gry.
                Suggestion { game: "Alpha".into(), profile: Some("Alpha Game".into()), exe: "alpha.exe".into() },
                // Bez profilu: do utworzenia posłuży największy plik.
                Suggestion { game: "Beta".into(), profile: None, exe: "beta.exe".into() },
            ]
        );
    }
}
