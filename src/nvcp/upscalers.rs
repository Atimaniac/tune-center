//! Biblioteki skalowania obrazu (DLSS, FSR, XeSS) w zainstalowanych grach:
//! które pliki gra ma i w jakiej wersji, oraz podmiana pliku na inną wersję
//! z kopią oryginału. Do tego przełącznik wskaźnika DLSS rysowanego w grze.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};

use crate::i18n::tr;
use crate::theme::{accent, muted, warn};

/// Rodzaj biblioteki.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dlss,
    DlssFg,
    DlssRr,
    /// DLSS 5 Neural Rendering (`nvngx_dlssnr.dll`).
    DlssNr,
    Fsr,
    Xess,
    XessFg,
    /// Biblioteka pośrednia FSR 3.1+: jej numer to wersja interfejsu, nie FSR.
    FsrLoader,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Dlss, Kind::DlssFg, Kind::DlssRr, Kind::DlssNr, Kind::Fsr, Kind::Xess, Kind::XessFg];

    pub fn title(self) -> &'static str {
        match self {
            Kind::Dlss => "DLSS",
            Kind::DlssFg => "DLSS FG",
            Kind::DlssRr => "DLSS RR",
            Kind::DlssNr => "DLSS NR",
            Kind::Fsr => "FSR",
            Kind::Xess => "XeSS",
            Kind::XessFg => "XeSS FG",
            Kind::FsrLoader => "FSR",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Kind::Dlss => tr("DLSS Super Resolution (nvngx_dlss.dll)", "DLSS Super Resolution (nvngx_dlss.dll)"),
            Kind::DlssFg => tr("DLSS Frame Generation (nvngx_dlssg.dll)", "DLSS Frame Generation (nvngx_dlssg.dll)"),
            Kind::DlssRr => tr("DLSS Ray Reconstruction (nvngx_dlssd.dll)", "DLSS Ray Reconstruction (nvngx_dlssd.dll)"),
            Kind::DlssNr => tr("DLSS 5 Neural Rendering (nvngx_dlssnr.dll)", "DLSS 5 Neural Rendering (nvngx_dlssnr.dll)"),
            Kind::Fsr | Kind::FsrLoader => tr(
                "AMD FSR jako osobna biblioteka. Gry z FSR wbudowanym w plik gry nie mają tu wpisu.",
                "AMD FSR as a separate library. Games with FSR built into the game file have no entry here.",
            ),
            Kind::Xess => tr("Intel XeSS (libxess.dll)", "Intel XeSS (libxess.dll)"),
            Kind::XessFg => tr("Intel XeSS Frame Generation (libxess_fg.dll)", "Intel XeSS Frame Generation (libxess_fg.dll)"),
        }
    }
}

/// Rodzaj biblioteki po nazwie pliku; `None` - to nie biblioteka skalowania.
pub fn kind(file: &str) -> Option<Kind> {
    let n = file.to_ascii_lowercase();
    Some(match n.as_str() {
        "nvngx_dlss.dll" => Kind::Dlss,
        "nvngx_dlssg.dll" => Kind::DlssFg,
        "nvngx_dlssd.dll" => Kind::DlssRr,
        "nvngx_dlssnr.dll" => Kind::DlssNr,
        "libxess.dll" | "libxess_dx11.dll" => Kind::Xess,
        "libxess_fg.dll" => Kind::XessFg,
        "amd_fidelityfx_dx12.dll" | "amd_fidelityfx_vk.dll" => Kind::FsrLoader,
        "amd_fidelityfx_upscaler_dx12.dll" | "ffx_fsr2_api_x64.dll"
        | "ffx_fsr2_api_dx12_x64.dll" | "ffx_fsr2_api_vk_x64.dll" | "ffx_fsr3upscaler_x64.dll" | "ffx_fsr3_x64.dll" => Kind::Fsr,
        _ => return None,
    })
}

/// Jedna biblioteka znaleziona w folderze gry.
#[derive(Clone, Debug, PartialEq)]
pub struct Lib {
    pub kind: Kind,
    /// Wersja z zasobów pliku; `None`, gdy plik jej nie podaje.
    pub version: Option<[u16; 4]>,
    pub path: String,
    /// Plik włożony przez program (obok leży kopia oryginału).
    pub replaced: bool,
}

/// Gra i jej biblioteki.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub game: String,
    pub libs: Vec<Lib>,
    /// Anti-cheat wykryty w folderze gry.
    pub anticheat: Option<String>,
}

/// Wersja z zasobów pliku (także pliku `.bin` - kopii DLSS pobranej przez
/// sterownik NVIDIA); `None`, gdy plik jej nie podaje.
pub fn file_version(path: &Path) -> Option<[u16; 4]> {
    sys::version(path)
}

/// Wersja jako tekst: co najmniej trzy człony, czwarty tylko gdy niezerowy.
pub fn text(v: [u16; 4]) -> String {
    if v[3] == 0 {
        format!("{}.{}.{}", v[0], v[1], v[2])
    } else {
        format!("{}.{}.{}.{}", v[0], v[1], v[2], v[3])
    }
}

/// Generacja DLSS (numer, jakim nazywa ją NVIDIA: "4", "4.5", "5") z wersji
/// pliku biblioteki danego rodzaju; `None` - nie DLSS albo wersja nieznana
/// (np. nowsza niż ta tabela). Według wydań DLSS SDK (github.com/NVIDIA/DLSS):
/// - Super Resolution (`nvngx_dlss.dll`): 1.x - DLSS 1, 2.x - DLSS 2,
///   3.0-3.4 - DLSS 3, 3.5-3.x - DLSS 3.5, 310.0-310.4 - DLSS 4 (model
///   Transformer), od 310.5 - DLSS 4.5 (Transformer 2. generacji, presety L i M,
///   SDK 310.5.0 ze stycznia 2026).
/// - Frame Generation (`nvngx_dlssg.dll`): 1.x i 3.x - DLSS 3, 310.0-310.5 -
///   DLSS 4 (Multi Frame Generation do 4x), od 310.6 - DLSS 4.5 (tryby 5x i 6x,
///   dynamiczne generowanie klatek; SDK 310.6.0 z kwietnia 2026).
/// - Ray Reconstruction (`nvngx_dlssd.dll`): 3.x - DLSS 3.5 (pierwsza wersja
///   RR), 310.x - DLSS 4 (RR z modelem Transformer).
/// - Neural Rendering (`nvngx_dlssnr.dll`): 310.x - DLSS 5.
pub fn generation(kind: Kind, v: [u16; 4]) -> Option<&'static str> {
    let (major, minor) = (v[0], v[1]);
    Some(match kind {
        Kind::Dlss => match major {
            1 => "1",
            2 => "2",
            3 if minor < 5 => "3",
            3 => "3.5",
            310 if minor < 5 => "4",
            310 => "4.5",
            _ => return None,
        },
        Kind::DlssFg => match major {
            1 | 3 => "3",
            310 if minor < 6 => "4",
            310 => "4.5",
            _ => return None,
        },
        Kind::DlssRr => match major {
            3 => "3.5",
            310 => "4",
            _ => return None,
        },
        Kind::DlssNr => match major {
            310 => "5",
            _ => return None,
        },
        _ => return None,
    })
}

/// Zawartość komórki tabeli: wersje bibliotek danego rodzaju, od najnowszej,
/// bez powtórzeń. Pusty tekst, gdy gra nie ma takiej biblioteki.
pub fn cell(libs: &[Lib], kind: Kind) -> String {
    let mut versions: Vec<Option<[u16; 4]>> = libs.iter().filter(|l| l.kind == kind).map(|l| l.version).collect();
    if versions.is_empty() {
        // Sama biblioteka pośrednia: FSR jest w wersji 3.1 lub nowszej, ale
        // dokładnego numeru plik nie podaje.
        let loader = kind == Kind::Fsr && libs.iter().any(|l| l.kind == Kind::FsrLoader);
        return if loader { tr("3.1 lub nowszy", "3.1 or newer").to_owned() } else { String::new() };
    }
    versions.sort_by(|a, b| b.cmp(a));
    versions.dedup();
    versions
        .iter()
        .map(|v| match v {
            // Przy DLSS obok wersji pliku jego generacja, np. "310.5.0 (4.5)".
            Some(v) => match generation(kind, *v) {
                Some(g) => format!("{} ({g})", text(*v)),
                None => text(*v),
            },
            None => tr("jest", "present").to_owned(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Biblioteki skalowania w folderze gry (do 6 poziomów w głąb).
pub fn scan(dir: &Path) -> Vec<Lib> {
    let mut out = Vec::new();
    let mut level = vec![dir.to_path_buf()];
    for _ in 0..6 {
        let mut next = Vec::new();
        for d in &level {
            let Ok(entries) = std::fs::read_dir(d) else { continue };
            for e in entries.flatten() {
                let Ok(file_type) = e.file_type() else { continue };
                let name = e.file_name().to_string_lossy().into_owned();
                if file_type.is_dir() {
                    if !file_type.is_symlink() && !crate::fastload::skip_dir(&name) {
                        next.push(e.path());
                    }
                } else if let Some(kind) = kind(&name) {
                    let path = e.path();
                    out.push(Lib { kind, version: sys::version(&path), replaced: replaced(&path), path: path.to_string_lossy().into_owned() });
                }
            }
        }
        level = next;
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Wszystkie zainstalowane gry, które mają choć jedną bibliotekę.
pub fn scan_all() -> Vec<Row> {
    crate::shaders::games::find_all()
        .into_iter()
        .map(|g| Row { libs: scan(&g.dir), anticheat: anticheat(&g.dir), game: g.name })
        .filter(|r| !r.libs.is_empty())
        .collect()
}

/// Anti-cheat po nazwie pliku lub folderu; `None` - to nie jego ślad.
pub fn anticheat_name(name: &str) -> Option<&'static str> {
    let n = name.to_ascii_lowercase();
    if n.starts_with("easyanticheat") || n == "start_protected_game.exe" {
        Some("Easy Anti-Cheat")
    } else if n == "battleye" || n.starts_with("beservice") || n.starts_with("beclient") {
        Some("BattlEye")
    } else if n == "randgrid.sys" || n.starts_with("codsecureattestation") || n.starts_with("codbroker") {
        Some("Ricochet")
    } else if n.starts_with("vanguard") || n == "vgc.exe" {
        Some("Vanguard")
    } else if n.contains("anticheat") || n.contains("anti-cheat") {
        Some("anti-cheat")
    } else {
        None
    }
}

/// Anti-cheat gry: ślady w jej folderze (do 4 poziomów w głąb).
pub fn anticheat(dir: &Path) -> Option<String> {
    let mut level = vec![dir.to_path_buf()];
    for _ in 0..4 {
        let mut next = Vec::new();
        for d in &level {
            let Ok(entries) = std::fs::read_dir(d) else { continue };
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if let Some(found) = anticheat_name(&name) {
                    return Some(found.to_owned());
                }
                if e.file_type().map(|t| t.is_dir() && !t.is_symlink()).unwrap_or(false) {
                    next.push(e.path());
                }
            }
        }
        level = next;
    }
    None
}

/// Plik, którym można zastąpić bibliotekę gry.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub version: [u16; 4],
    pub path: String,
    /// Gra, z której pochodzi plik.
    pub game: String,
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Inne wersje tej samej biblioteki (ten sam plik) znalezione w grach na tym
/// komputerze, od najnowszej, każda wersja raz.
pub fn candidates(rows: &[Row], target: &Lib) -> Vec<Candidate> {
    let name = file_name(&target.path);
    let mut out: Vec<Candidate> = Vec::new();
    for row in rows {
        for lib in &row.libs {
            let Some(version) = lib.version else { continue };
            if !file_name(&lib.path).eq_ignore_ascii_case(name) || Some(version) == target.version {
                continue;
            }
            if !out.iter().any(|c| c.version == version) {
                out.push(Candidate { version, path: lib.path.clone(), game: row.game.clone() });
            }
        }
    }
    out.sort_by(|a, b| b.version.cmp(&a.version));
    out
}

/// Kopia oryginalnej biblioteki obok niej ("nvngx_dlss.dll.tcbak").
pub fn backup_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".tcbak");
    target.with_file_name(name)
}

/// Wydawca, którego podpis musi mieć plik danego rodzaju.
pub fn publisher(kind: Kind) -> &'static str {
    match kind {
        Kind::Dlss | Kind::DlssFg | Kind::DlssRr | Kind::DlssNr => "NVIDIA Corporation",
        Kind::Fsr | Kind::FsrLoader => "Advanced Micro Devices",
        Kind::Xess | Kind::XessFg => "Intel Corporation",
    }
}

/// Czy nazwa z podpisu to dokładnie oczekiwany wydawca (z dopuszczalną
/// końcówką formy prawnej, np. ", Inc."). Samo wystąpienie słowa w nazwie
/// nie wystarcza - przeszłaby każda firma o podobnej nazwie.
pub fn publisher_matches(name: &str, kind: Kind) -> bool {
    let (n, wanted) = (name.trim().to_ascii_lowercase(), publisher(kind).to_ascii_lowercase());
    match n.strip_prefix(&wanted) {
        Some(rest) => rest.is_empty() || rest.starts_with(',') || rest.starts_with(" inc"),
        None => false,
    }
}

/// Sprawdza plik zastępczy: ta sama nazwa co biblioteka gry i ważny podpis
/// właściwego wydawcy na pliku `signed` (`signer` zwraca nazwę z podpisu).
pub fn check(target: &Path, source: &Path, signed: &Path, signer: &dyn Fn(&Path) -> Result<String, String>) -> Result<(), String> {
    let (t, s) = (target.file_name().unwrap_or_default().to_string_lossy(), source.file_name().unwrap_or_default().to_string_lossy());
    if !t.eq_ignore_ascii_case(&s) {
        return Err(crate::trf!("plik musi nazywać się {t}, a nie {s}", "the file must be named {t}, not {s}"));
    }
    let Some(kind) = kind(&t) else {
        return Err(tr("to nie jest biblioteka skalowania", "this is not an upscaler library").to_owned());
    };
    let name = signer(signed)?;
    if !publisher_matches(&name, kind) {
        let wanted = publisher(kind);
        return Err(crate::trf!(
            "plik podpisał \"{name}\", a nie {wanted} - nie podmieniam",
            "the file is signed by \"{name}\", not {wanted} - not replacing"
        ));
    }
    Ok(())
}

/// Ścieżka obok biblioteki z dopisaną końcówką.
fn beside(target: &Path, suffix: &str) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    target.with_file_name(name)
}

/// Znacznik podmiany: rozmiar pliku, który program włożył do gry.
fn marker_path(target: &Path) -> PathBuf {
    beside(target, ".tcbak.len")
}

/// Czy biblioteka gry to plik włożony przez program i jest do niej kopia
/// oryginału. Po aktualizacji gry plik ma inny rozmiar niż zapisany w
/// znaczniku - wtedy kopia jest nieaktualna.
pub fn replaced(target: &Path) -> bool {
    let size = std::fs::read_to_string(marker_path(target)).ok().and_then(|t| t.trim().parse::<u64>().ok());
    backup_path(target).exists() && size.is_some() && size == std::fs::metadata(target).ok().map(|m| m.len())
}

/// Usuwa kopię i znacznik (nieaktualne albo po przywróceniu).
fn forget(target: &Path) {
    let _ = std::fs::remove_file(backup_path(target));
    let _ = std::fs::remove_file(marker_path(target));
}

/// Podmienia bibliotekę gry plikiem `source`. Oryginał zostaje w kopii obok
/// (tylko przy pierwszej podmianie, więc kopia to zawsze plik od gry).
pub fn swap(target: &Path, source: &Path, signer: &dyn Fn(&Path) -> Result<String, String>) -> Result<(), String> {
    let io = |what: &str, e: std::io::Error| format!("{what}: {e}");
    // Najpierw pełna kopia pod inną nazwą, sprawdzenie podpisu właśnie tej
    // kopii, potem zamiana jednym krokiem: przerwane kopiowanie nie zostawi
    // gry z uciętym plikiem, a plik nie zmieni się między sprawdzeniem a
    // użyciem.
    let fresh = beside(target, ".tcnew");
    let prepared = std::fs::copy(source, &fresh)
        .map_err(|e| io(tr("kopiowanie nowej wersji", "copying the new version"), e))
        .and_then(|_| check(target, source, &fresh, signer));
    if let Err(e) = prepared {
        let _ = std::fs::remove_file(&fresh);
        return Err(e);
    }
    // Kopia po wcześniejszej podmianie zostaje; nieaktualna (gra została
    // zaktualizowana) albo niepełna jest zastępowana bieżącym plikiem gry.
    let had_backup = replaced(target);
    if !had_backup {
        forget(target);
        let part = beside(target, ".tcbak.tmp");
        let saved = std::fs::copy(target, &part).and_then(|_| std::fs::rename(&part, backup_path(target)));
        if let Err(e) = saved {
            let _ = std::fs::remove_file(&part);
            let _ = std::fs::remove_file(&fresh);
            return Err(io(tr("kopia oryginału", "backing up the original"), e));
        }
    }
    let size = std::fs::metadata(&fresh).map(|m| m.len()).unwrap_or(0);
    if let Err(e) = std::fs::rename(&fresh, target) {
        let _ = std::fs::remove_file(&fresh);
        if !had_backup {
            // Plik gry nietknięty - świeża kopia nie może udawać podmiany.
            forget(target);
        }
        return Err(io(tr("podmiana (gra musi być zamknięta)", "replacing (the game must be closed)"), e));
    }
    let _ = std::fs::write(marker_path(target), size.to_string());
    Ok(())
}

/// Przywraca oryginalną bibliotekę z kopii.
pub fn restore(target: &Path) -> Result<(), String> {
    if !backup_path(target).exists() {
        return Err(tr("nie ma kopii oryginału", "there is no backup of the original").to_owned());
    }
    if !replaced(target) {
        // Gra podmieniła plik sama (aktualizacja): stara kopia cofnęłaby ją
        // do wersji sprzed aktualizacji.
        forget(target);
        return Err(tr(
            "gra została zaktualizowana od czasu podmiany - plik jest już od gry, stara kopia usunięta",
            "the game was updated since the replacement - the file is already the game's own, old backup removed",
        )
        .to_owned());
    }
    std::fs::rename(backup_path(target), target)
        .map_err(|e| format!("{}: {e}", tr("przywracanie (gra musi być zamknięta)", "restoring (the game must be closed)")))?;
    let _ = std::fs::remove_file(marker_path(target));
    Ok(())
}

/// Nazwa wydawcy z ważnego podpisu cyfrowego pliku.
pub fn signer(path: &Path) -> Result<String, String> {
    sys::signer(path)
}

/// Wskaźnik DLSS: napis w rogu ekranu gry z wersją i ustawieniem wstępnym
/// działającego DLSS. Wartość `ShowDlssIndicator` w rejestrze sterownika.
pub mod indicator {
    /// Wartość włączająca wskaźnik dla zwykłych (nie testowych) bibliotek.
    pub const ON: u32 = 0x400;

    /// Czy wartość z rejestru oznacza włączony wskaźnik.
    pub fn enabled(value: Option<u32>) -> bool {
        value.unwrap_or(0) != 0
    }

    pub fn read() -> Option<u32> {
        super::sys::indicator_read()
    }

    pub fn set(on: bool) -> Result<(), String> {
        super::sys::indicator_write(if on { ON } else { 0 })
    }
}

/// Panel na stronie DLSS: wskaźnik i tabela wersji.
#[derive(Default)]
pub struct Panel {
    rows: Arc<Mutex<Option<Arc<Vec<Row>>>>>,
    /// Wersje zastępcze dla bibliotek wybranej gry, liczone raz na wynik
    /// przeglądania (klucz: adres listy gier i nazwa gry).
    offers: Option<(usize, String, Vec<Vec<Candidate>>)>,
    scanning: bool,
    indicator: Option<Option<u32>>,
    error: Option<String>,
    /// Gra wybrana do podmiany bibliotek.
    open: Option<String>,
    /// Wybrana wersja zastępcza (klucz: ścieżka biblioteki gry).
    pick: std::collections::HashMap<String, [u16; 4]>,
    /// Gry z anti-cheatem, dla których użytkownik przyjął ryzyko.
    risk: std::collections::HashSet<String>,
    message: Option<(String, bool)>,
}

impl Panel {
    fn start(&mut self, ctx: &egui::Context) {
        self.scanning = true;
        if let Ok(mut r) = self.rows.lock() {
            *r = None;
        }
        let slot = self.rows.clone();
        let ctx = ctx.clone();
        crate::spawn("upscaler-scan", move || {
            let rows = scan_all();
            if let Ok(mut s) = slot.lock() {
                *s = Some(Arc::new(rows));
            }
            ctx.request_repaint();
        });
    }

    /// `nvidia` - pokazać przełącznik wskaźnika DLSS (działa tylko ze
    /// sterownikiem NVIDIA).
    pub fn ui(&mut self, ui: &mut egui::Ui, nvidia: bool) {
        if nvidia {
            ui.add_space(8.0);
            ui.label(RichText::new(tr("Wskaźnik DLSS", "DLSS indicator")).strong().color(accent()));
            let value = *self.indicator.get_or_insert_with(indicator::read);
            let mut on = indicator::enabled(value);
            let changed = ui
                .checkbox(&mut on, tr("Pokazuj w grze wersję i ustawienie wstępne DLSS", "Show the DLSS version and preset in games"))
                .on_hover_text(tr(
                    "Sterownik rysuje w rogu ekranu gry napis z wersją DLSS, ustawieniem wstępnym i rozdzielczością renderowania. Tak sprawdzisz, czy nadpisania z tej strony faktycznie działają. Dotyczy wszystkich gier, od następnego uruchomienia gry.",
                    "The driver draws a line in the corner of the game screen with the DLSS version, preset and render resolution. This is how to check that the overrides on this page really work. Applies to every game, from the next time the game starts.",
                ))
                .changed();
            if changed {
                self.error = indicator::set(on).err();
                self.indicator = Some(indicator::read());
            }
            if let Some(e) = &self.error {
                ui.label(RichText::new(e).color(warn()));
            }
        }

        ui.add_space(8.0);
        let title = tr("Wersje DLSS, FSR i XeSS w zainstalowanych grach", "DLSS, FSR and XeSS versions in installed games");
        egui::CollapsingHeader::new(RichText::new(title).strong().color(accent())).id_salt("upscaler_versions").show(ui, |ui| {
            let rows = self.rows.lock().ok().and_then(|r| r.clone());
            if rows.is_some() {
                self.scanning = false;
            } else if !self.scanning {
                self.start(ui.ctx());
            }
            ui.label(
                RichText::new(tr(
                    "Biblioteki dostarczone z grą. Nadpisanie DLSS w sterowniku (powyżej) może w grze uruchomić nowszą wersję niż ta z pliku.",
                    "Libraries shipped with the game. A driver DLSS override (above) can make the game run a newer version than the one in the file.",
                ))
                .small()
                .color(muted()),
            );
            let Some(rows) = rows else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr("Przeglądam foldery gier...", "Scanning game folders..."));
                });
                return;
            };
            if ui.button(tr("Odśwież", "Refresh")).clicked() {
                self.start(ui.ctx());
            }
            if rows.is_empty() {
                ui.label(tr("Żadna znaleziona gra nie ma tych bibliotek.", "No detected game has these libraries."));
                return;
            }
            // Kolumny tylko dla rodzajów, które gdziekolwiek występują.
            let kinds: Vec<Kind> = Kind::ALL.into_iter().filter(|k| rows.iter().any(|r| !cell(&r.libs, *k).is_empty())).collect();
            egui::Grid::new("upscaler_grid").num_columns(kinds.len() + 1).spacing([18.0, 6.0]).striped(true).show(ui, |ui| {
                ui.label(RichText::new(tr("Gra", "Game")).color(muted()));
                for k in &kinds {
                    ui.label(RichText::new(k.title()).color(muted())).on_hover_text(k.hint());
                }
                ui.end_row();
                for row in rows.iter() {
                    ui.label(&row.game);
                    for k in &kinds {
                        let text = cell(&row.libs, *k);
                        if text.is_empty() {
                            ui.label(RichText::new("-").color(muted()));
                        } else {
                            let paths: Vec<&str> = row.libs.iter().filter(|l| l.kind == *k || (*k == Kind::Fsr && l.kind == Kind::FsrLoader)).map(|l| l.path.as_str()).collect();
                            ui.label(text).on_hover_text(paths.join("\n"));
                        }
                    }
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(tr("Podmiana bibliotek w grze:", "Replace libraries in game:"));
                let current = self.open.clone().unwrap_or_else(|| tr("wybierz grę", "choose a game").to_owned());
                egui::ComboBox::from_id_salt("upscaler_game").selected_text(current).show_ui(ui, |ui| {
                    for row in rows.iter() {
                        if ui.selectable_label(self.open.as_deref() == Some(row.game.as_str()), &row.game).clicked() {
                            self.open = Some(row.game.clone());
                            self.message = None;
                        }
                    }
                });
            });
            if let Some((text, error)) = &self.message {
                ui.label(RichText::new(text).color(if *error { warn() } else { accent() }));
            }
            let Some(row) = rows.iter().find(|r| Some(r.game.as_str()) == self.open.as_deref()) else { return };
            ui.label(
                RichText::new(tr(
                    "Plik gry zastępuje ta sama biblioteka w innej wersji: z innej gry na tym komputerze albo z pliku, który wskażesz. Przyjmowany jest tylko plik z ważnym podpisem NVIDIA, AMD lub Intel. Oryginał zostaje obok jako kopia (.tcbak) i można go przywrócić. Gra musi być zamknięta. Aktualizacja lub weryfikacja plików w sklepie przywraca wersję od gry.",
                    "The game's file is replaced by the same library in another version: from another game on this PC or from a file you choose. Only a file with a valid NVIDIA, AMD or Intel signature is accepted. The original stays next to it as a backup (.tcbak) and can be restored. The game must be closed. A store update or file verification brings back the game's own version.",
                ))
                .small()
                .color(muted()),
            );
            let mut allowed = true;
            if let Some(ac) = &row.anticheat {
                ui.label(
                    RichText::new(crate::trf!(
                        "Ta gra ma anti-cheat ({ac}). Zmieniony plik może zablokować uruchomienie gry albo w grze sieciowej skończyć się blokadą konta.",
                        "This game has anti-cheat ({ac}). A changed file can stop the game from starting or, in an online game, get the account banned."
                    ))
                    .color(warn()),
                );
                let mut accepted = self.risk.contains(&row.game);
                if ui.checkbox(&mut accepted, tr("Rozumiem ryzyko, pozwól na podmianę w tej grze", "I understand the risk, allow replacing in this game")).changed() {
                    if accepted {
                        self.risk.insert(row.game.clone());
                    } else {
                        self.risk.remove(&row.game);
                    }
                }
                allowed = accepted;
            }
            let mut act: Option<(String, Option<String>)> = None;
            // Wersje zastępcze liczone raz na wynik przeglądania i wybraną grę.
            let key = (Arc::as_ptr(&rows) as usize, row.game.clone());
            if self.offers.as_ref().is_none_or(|(at, game, _)| (*at, game) != (key.0, &key.1)) {
                let lists = row.libs.iter().map(|l| candidates(&rows, l)).collect();
                self.offers = Some((key.0, key.1, lists));
            }
            let offers = self.offers.as_ref().map(|o| o.2.clone()).unwrap_or_default();
            egui::Grid::new("upscaler_swap").num_columns(4).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
                for (lib, list) in row.libs.iter().zip(&offers).filter(|(l, _)| l.kind != Kind::FsrLoader) {
                    let backed = lib.replaced;
                    ui.label(lib.kind.title()).on_hover_text(&lib.path);
                    let version = lib.version.map(text).unwrap_or_else(|| tr("bez wersji", "no version").to_owned());
                    if backed {
                        ui.label(RichText::new(format!("{version} ({})", tr("podmieniona", "replaced"))).color(accent()));
                    } else {
                        ui.label(version);
                    }
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(allowed, |ui| {
                            if !list.is_empty() {
                                // Wybór pamiętany jako wersja: po ponownym
                                // przejrzeniu lista może mieć inną kolejność.
                                let chosen = self.pick.get(&lib.path).and_then(|v| list.iter().position(|c| c.version == *v)).unwrap_or(0);
                                let label = |c: &Candidate| format!("{} ({})", text(c.version), c.game);
                                egui::ComboBox::from_id_salt(("upscaler_pick", &lib.path)).selected_text(label(&list[chosen])).show_ui(ui, |ui| {
                                    for (i, c) in list.iter().enumerate() {
                                        if ui.selectable_label(i == chosen, label(c)).clicked() {
                                            self.pick.insert(lib.path.clone(), c.version);
                                        }
                                    }
                                });
                                if ui.button(tr("Podmień", "Replace")).clicked() {
                                    act = Some((lib.path.clone(), Some(list[chosen].path.clone())));
                                }
                            }
                            if ui.button(tr("Z pliku...", "From file...")).clicked() {
                                if let Some(file) = crate::file_dialog::FileDialog::new().add_filter("dll", &["dll"]).pick_file() {
                                    act = Some((lib.path.clone(), Some(file.to_string_lossy().into_owned())));
                                }
                            }
                        });
                    });
                    if backed {
                        if ui.button(tr("Przywróć oryginał", "Restore original")).clicked() {
                            act = Some((lib.path.clone(), None));
                        }
                    } else {
                        ui.label("");
                    }
                    ui.end_row();
                }
            });
            if let Some((target, source)) = act {
                let target = Path::new(&target);
                let result = match &source {
                    Some(source) => swap(target, Path::new(source), &signer)
                        .map(|_| tr("Podmieniono. Zmiana działa od następnego uruchomienia gry.", "Replaced. Takes effect the next time the game starts.")),
                    None => restore(target).map(|_| tr("Przywrócono oryginalny plik gry.", "The game's original file is back.")),
                };
                self.message = Some(match result {
                    Ok(text) => (text.to_owned(), false),
                    Err(e) => (e, true),
                });
                self.start(ui.ctx());
            }
        });
    }
}

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    use std::path::Path;

    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};

    /// Cztery człony wersji pliku z jego zasobów.
    pub fn version(path: &Path) -> Option<[u16; 4]> {
        let name = HSTRING::from(path.to_string_lossy().as_ref());
        // SAFETY: bufor ma rozmiar podany przez system; wskaźnik z
        // VerQueryValueW wskazuje w głąb tego bufora i jest czytany, póki żyje.
        unsafe {
            let size = GetFileVersionInfoSizeW(PCWSTR(name.as_ptr()), None);
            if size == 0 {
                return None;
            }
            let mut data = vec![0u8; size as usize];
            GetFileVersionInfoW(PCWSTR(name.as_ptr()), None, size, data.as_mut_ptr() as *mut c_void).ok()?;
            let mut info: *mut c_void = std::ptr::null_mut();
            let mut len = 0u32;
            if !VerQueryValueW(data.as_ptr() as *const c_void, w!("\\"), &mut info, &mut len).as_bool()
                || info.is_null()
                || (len as usize) < size_of::<VS_FIXEDFILEINFO>()
            {
                return None;
            }
            let f = &*(info as *const VS_FIXEDFILEINFO);
            let v = [
                (f.dwFileVersionMS >> 16) as u16,
                (f.dwFileVersionMS & 0xFFFF) as u16,
                (f.dwFileVersionLS >> 16) as u16,
                (f.dwFileVersionLS & 0xFFFF) as u16,
            ];
            (v != [0; 4]).then_some(v)
        }
    }

    /// Nazwa wydawcy z podpisu pliku; błąd, gdy podpisu nie ma albo system
    /// mu nie ufa.
    pub fn signer(path: &Path) -> Result<String, String> {
        use windows::Win32::Foundation::{HANDLE, HWND};
        use windows::Win32::Security::Cryptography::{CertGetNameStringW, CERT_NAME_SIMPLE_DISPLAY_TYPE};
        use windows::Win32::Security::WinTrust::{
            WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
            WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_FILE,
            WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
        };
        let name = HSTRING::from(path.to_string_lossy().as_ref());
        let mut file = WINTRUST_FILE_INFO {
            cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: PCWSTR(name.as_ptr()),
            hFile: HANDLE::default(),
            pgKnownSubject: std::ptr::null_mut(),
        };
        let mut data = WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_NONE,
            // Bez pobierania czegokolwiek z sieci: sprawdzenie nie zawiesi
            // okna, gdy komputer jest offline.
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
            dwStateAction: WTD_STATEACTION_VERIFY,
            ..Default::default()
        };
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        // SAFETY: struktury żyją do drugiego wywołania, które zwalnia stan
        // weryfikacji; wskaźniki z funkcji pomocniczych są czytane przed nim.
        unsafe {
            let status = WinVerifyTrust(HWND(-1isize as *mut c_void), &mut action, &mut data as *mut _ as *mut c_void);
            let mut found = None;
            if status == 0 {
                let prov = WTHelperProvDataFromStateData(data.hWVTStateData);
                if !prov.is_null() {
                    let sgnr = WTHelperGetProvSignerFromChain(prov, 0, false, 0);
                    if !sgnr.is_null() {
                        let cert = WTHelperGetProvCertFromChain(sgnr, 0);
                        if !cert.is_null() && !(*cert).pCert.is_null() {
                            let mut buf = [0u16; 256];
                            let len = CertGetNameStringW((*cert).pCert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf));
                            if len > 1 {
                                found = Some(String::from_utf16_lossy(&buf[..len as usize - 1]));
                            }
                        }
                    }
                }
            }
            data.dwStateAction = WTD_STATEACTION_CLOSE;
            let _ = WinVerifyTrust(HWND(-1isize as *mut c_void), &mut action, &mut data as *mut _ as *mut c_void);
            match found {
                Some(name) => Ok(name),
                None if status == 0 => Err(crate::i18n::tr("nie udało się odczytać wydawcy z podpisu", "could not read the publisher from the signature").to_owned()),
                None => Err(crate::trf!(
                    "plik nie ma ważnego podpisu cyfrowego (kod 0x{status:08X})",
                    "the file has no valid digital signature (code 0x{status:08X})"
                )),
            }
        }
    }

    const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as i32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    const REG_DWORD: u32 = 4;
    const SUBKEY: &str = r"SOFTWARE\NVIDIA Corporation\Global\NGXCore";
    const VALUE: &str = "ShowDlssIndicator";

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(key: isize, subkey: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, size: *mut u32) -> i32;
        fn RegSetKeyValueW(key: isize, subkey: *const u16, value: *const u16, kind: u32, data: *const c_void, size: u32) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn indicator_read() -> Option<u32> {
        let (subkey, value) = (wide(SUBKEY), wide(VALUE));
        let mut data = 0u32;
        let mut size = 4u32;
        // SAFETY: wskaźniki wskazują na żywe bufory o podanych rozmiarach.
        let status = unsafe {
            RegGetValueW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), value.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&mut data as *mut u32).cast(), &mut size)
        };
        (status == 0).then_some(data)
    }

    pub fn indicator_write(data: u32) -> Result<(), String> {
        let (subkey, value) = (wide(SUBKEY), wide(VALUE));
        // SAFETY: jak wyżej; zapisujemy 4 bajty wartości DWORD.
        let status = unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), value.as_ptr(), REG_DWORD, (&data as *const u32).cast(), 4) };
        if status == 0 {
            Ok(())
        } else {
            Err(crate::trf!(
                "zapis do rejestru nie powiódł się (kod {status}); program musi działać jako administrator",
                "writing to the registry failed (code {status}); the program must run as administrator"
            ))
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use std::path::Path;
    pub fn version(_: &Path) -> Option<[u16; 4]> {
        None
    }
    pub fn signer(_: &Path) -> Result<String, String> {
        Err("Windows only".to_owned())
    }
    pub fn indicator_read() -> Option<u32> {
        None
    }
    pub fn indicator_write(_: u32) -> Result<(), String> {
        Err("Windows only".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_file_name() {
        assert_eq!(kind("nvngx_dlss.dll"), Some(Kind::Dlss));
        assert_eq!(kind("NVNGX_DLSSG.DLL"), Some(Kind::DlssFg));
        assert_eq!(kind("nvngx_dlssd.dll"), Some(Kind::DlssRr));
        assert_eq!(kind("libxess.dll"), Some(Kind::Xess));
        assert_eq!(kind("libxess_fg.dll"), Some(Kind::XessFg));
        assert_eq!(kind("amd_fidelityfx_dx12.dll"), Some(Kind::FsrLoader));
        assert_eq!(kind("amd_fidelityfx_upscaler_dx12.dll"), Some(Kind::Fsr));
        assert_eq!(kind("ffx_fsr2_api_x64.dll"), Some(Kind::Fsr));
        assert_eq!(kind("nvngx_dlssnr.dll"), Some(Kind::DlssNr));
        assert_eq!(kind("nvngx.dll"), None);
        assert_eq!(kind("d3d12.dll"), None);
    }

    #[test]
    fn dlss_generations() {
        let g = |kind, v: [u16; 4]| generation(kind, v);
        // Super Resolution.
        assert_eq!(g(Kind::Dlss, [1, 0, 13, 0]), Some("1"));
        assert_eq!(g(Kind::Dlss, [2, 5, 1, 0]), Some("2"));
        assert_eq!(g(Kind::Dlss, [3, 1, 30, 0]), Some("3"));
        assert_eq!(g(Kind::Dlss, [3, 5, 10, 0]), Some("3.5"));
        assert_eq!(g(Kind::Dlss, [3, 8, 10, 0]), Some("3.5"));
        assert_eq!(g(Kind::Dlss, [310, 1, 0, 0]), Some("4"));
        assert_eq!(g(Kind::Dlss, [310, 4, 0, 0]), Some("4"));
        assert_eq!(g(Kind::Dlss, [310, 5, 0, 0]), Some("4.5"));
        assert_eq!(g(Kind::Dlss, [310, 9, 16, 0]), Some("4.5"));
        // Frame Generation: 5x i 6x od 310.6.
        assert_eq!(g(Kind::DlssFg, [1, 0, 7, 0]), Some("3"));
        assert_eq!(g(Kind::DlssFg, [3, 8, 10, 0]), Some("3"));
        assert_eq!(g(Kind::DlssFg, [310, 2, 1, 0]), Some("4"));
        assert_eq!(g(Kind::DlssFg, [310, 5, 3, 0]), Some("4"));
        assert_eq!(g(Kind::DlssFg, [310, 6, 0, 0]), Some("4.5"));
        // Ray Reconstruction i Neural Rendering.
        assert_eq!(g(Kind::DlssRr, [3, 7, 20, 0]), Some("3.5"));
        assert_eq!(g(Kind::DlssRr, [310, 9, 1, 0]), Some("4"));
        assert_eq!(g(Kind::DlssNr, [310, 9, 16, 0]), Some("5"));
        // Wersje spoza tabeli i inne biblioteki - bez generacji.
        assert_eq!(g(Kind::Dlss, [320, 1, 0, 0]), None);
        assert_eq!(g(Kind::DlssRr, [2, 0, 0, 0]), None);
        assert_eq!(g(Kind::Xess, [2, 0, 0, 0]), None);
    }

    #[test]
    fn version_text() {
        assert_eq!(text([310, 2, 1, 0]), "310.2.1");
        assert_eq!(text([3, 7, 10, 0]), "3.7.10");
        assert_eq!(text([1, 0, 1, 41314]), "1.0.1.41314");
    }

    #[test]
    fn cells() {
        let lib = |kind, version| Lib { kind, version, path: String::new(), replaced: false };
        let libs = [
            lib(Kind::Dlss, Some([3, 5, 0, 0])),
            lib(Kind::Dlss, Some([310, 1, 0, 0])),
            lib(Kind::Dlss, Some([3, 5, 0, 0])),
            lib(Kind::Xess, Some([1, 3, 1, 0])),
        ];
        // Od najnowszej, powtórzona wersja raz.
        assert_eq!(cell(&libs, Kind::Dlss), "310.1.0 (4), 3.5.0 (3.5)");
        assert_eq!(cell(&libs, Kind::Xess), "1.3.1");
        assert_eq!(cell(&libs, Kind::Fsr), "");
        // Biblioteka pośrednia nie podaje wersji FSR; przy pliku skalowania
        // liczy się tylko on.
        let loader = [lib(Kind::FsrLoader, Some([1, 0, 2, 38022]))];
        assert_eq!(cell(&loader, Kind::Fsr), tr("3.1 lub nowszy", "3.1 or newer"));
        let both = [lib(Kind::FsrLoader, Some([1, 0, 2, 38022])), lib(Kind::Fsr, Some([4, 1, 0, 0]))];
        assert_eq!(cell(&both, Kind::Fsr), "4.1.0");
    }

    #[test]
    fn scans_a_folder() {
        let dir = std::env::temp_dir().join(format!("tc-upscalers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bin = dir.join("Engine").join("Plugins").join("DLSS").join("Binaries");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("nvngx_dlss.dll"), b"x").unwrap();
        std::fs::write(dir.join("libxess.dll"), b"x").unwrap();
        std::fs::write(dir.join("other.dll"), b"x").unwrap();
        let found = scan(&dir);
        // Pliki bez zasobów wersji też są na liście.
        assert_eq!(found.iter().map(|l| (l.kind, l.version)).collect::<Vec<_>>(), vec![(Kind::Dlss, None), (Kind::Xess, None)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn indicator_values() {
        assert!(!indicator::enabled(None));
        assert!(!indicator::enabled(Some(0)));
        assert!(indicator::enabled(Some(indicator::ON)));
        assert!(indicator::enabled(Some(1)));
    }

    #[test]
    fn anticheat_names() {
        assert_eq!(anticheat_name("EasyAntiCheat"), Some("Easy Anti-Cheat"));
        assert_eq!(anticheat_name("start_protected_game.exe"), Some("Easy Anti-Cheat"));
        assert_eq!(anticheat_name("BEService_x64.exe"), Some("BattlEye"));
        assert_eq!(anticheat_name("Randgrid.sys"), Some("Ricochet"));
        assert_eq!(anticheat_name("CODSecureAttestationWizard.exe"), Some("Ricochet"));
        assert_eq!(anticheat_name("witcher3.exe"), None);
        assert_eq!(anticheat_name("bin"), None);
    }

    #[test]
    fn candidate_list() {
        let lib = |path: &str, v: [u16; 4]| Lib { kind: Kind::Dlss, version: Some(v), path: path.into(), replaced: false };
        let rows = [
            Row { game: "A".into(), anticheat: None, libs: vec![lib("D:/a/nvngx_dlss.dll", [3, 5, 0, 0])] },
            Row {
                game: "B".into(),
                anticheat: None,
                libs: vec![lib("D:/b/NVNGX_DLSS.dll", [310, 2, 0, 0]), lib("D:/b/nvngx_dlssg.dll", [310, 9, 0, 0])],
            },
            Row { game: "C".into(), anticheat: None, libs: vec![lib("D:/c/nvngx_dlss.dll", [310, 2, 0, 0]), lib("D:/c/x/nvngx_dlss.dll", [2, 4, 0, 0])] },
        ];
        // Ten sam plik, inne wersje, od najnowszej, każda raz; inny plik pominięty.
        let found = candidates(&rows, &rows[0].libs[0]);
        assert_eq!(found.iter().map(|c| (c.version[0], c.game.as_str())).collect::<Vec<_>>(), vec![(310, "B"), (2, "C")]);
    }

    #[test]
    fn publishers() {
        assert!(publisher_matches("NVIDIA Corporation", Kind::Dlss));
        assert!(publisher_matches("Nvidia Corporation", Kind::DlssFg));
        assert!(publisher_matches("Advanced Micro Devices", Kind::Fsr));
        assert!(publisher_matches("Advanced Micro Devices, Inc.", Kind::Fsr));
        assert!(publisher_matches("Intel Corporation", Kind::Xess));
        // Podobna nazwa innej firmy i zły wydawca dla rodzaju pliku.
        assert!(!publisher_matches("Intelligent Systems Ltd", Kind::Xess));
        assert!(!publisher_matches("NVIDIA Corporation Fan Club", Kind::Dlss));
        assert!(!publisher_matches("Not NVIDIA Corporation", Kind::Dlss));
        assert!(!publisher_matches("Intel Corporation", Kind::Dlss));
        assert!(!publisher_matches("", Kind::Fsr));
    }

    #[test]
    fn stale_and_failed_backups() {
        let dir = std::env::temp_dir().join(format!("tc-upscaler-stale-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("game")).unwrap();
        std::fs::create_dir_all(dir.join("new")).unwrap();
        let target = dir.join("game").join("nvngx_dlss.dll");
        let source = dir.join("new").join("nvngx_dlss.dll");
        std::fs::write(&target, b"original").unwrap();
        std::fs::write(&source, b"new one").unwrap();
        let nvidia = |_: &Path| Ok("NVIDIA Corporation".to_owned());

        // Ucięta kopia po przerwanej wcześniejszej próbie (bez znacznika) nie
        // jest brana za oryginał: powstaje nowa, pełna.
        std::fs::write(backup_path(&target), b"ori").unwrap();
        assert!(!replaced(&target));
        swap(&target, &source, &nvidia).unwrap();
        assert_eq!(std::fs::read(backup_path(&target)).unwrap(), b"original");
        assert!(replaced(&target));

        // Aktualizacja gry podmienia plik: kopia jest nieaktualna, przywrócenie
        // nie cofa gry do starej wersji i sprząta po sobie.
        std::fs::write(&target, b"updated by the store").unwrap();
        assert!(!replaced(&target));
        assert!(restore(&target).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"updated by the store");
        assert_eq!(std::fs::read_dir(dir.join("game")).unwrap().count(), 1);

        // Kolejna podmiana zachowuje jako oryginał plik po aktualizacji.
        swap(&target, &source, &nvidia).unwrap();
        assert_eq!(std::fs::read(backup_path(&target)).unwrap(), b"updated by the store");
        restore(&target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"updated by the store");
        assert_eq!(std::fs::read_dir(dir.join("game")).unwrap().count(), 1);

        // Odrzucony plik nie zostawia kopii ani plików tymczasowych.
        let other = |_: &Path| Ok("Someone Else".to_owned());
        assert!(swap(&target, &source, &other).is_err());
        assert_eq!(std::fs::read_dir(dir.join("game")).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn swap_and_restore() {
        let dir = std::env::temp_dir().join(format!("tc-upscaler-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("game")).unwrap();
        std::fs::create_dir_all(dir.join("new")).unwrap();
        std::fs::create_dir_all(dir.join("newer")).unwrap();
        let target = dir.join("game").join("nvngx_dlss.dll");
        std::fs::write(&target, b"original").unwrap();
        std::fs::write(dir.join("new").join("nvngx_dlss.dll"), b"new").unwrap();
        std::fs::write(dir.join("newer").join("NVNGX_DLSS.dll"), b"newer").unwrap();
        std::fs::write(dir.join("new").join("libxess.dll"), b"xess").unwrap();
        let nvidia = |_: &Path| Ok("NVIDIA Corporation".to_owned());
        let other = |_: &Path| Ok("Someone Else".to_owned());
        let unsigned = |_: &Path| Err("no signature".to_owned());

        // Zła nazwa, zły wydawca, brak podpisu: plik gry nietknięty, bez kopii.
        assert!(swap(&target, &dir.join("new").join("libxess.dll"), &nvidia).is_err());
        assert!(swap(&target, &dir.join("new").join("nvngx_dlss.dll"), &other).is_err());
        assert!(swap(&target, &dir.join("new").join("nvngx_dlss.dll"), &unsigned).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
        assert!(!backup_path(&target).exists());

        swap(&target, &dir.join("new").join("nvngx_dlss.dll"), &nvidia).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert_eq!(std::fs::read(backup_path(&target)).unwrap(), b"original");
        // Druga podmiana nie nadpisuje kopii oryginału.
        swap(&target, &dir.join("newer").join("NVNGX_DLSS.dll"), &nvidia).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"newer");
        assert_eq!(std::fs::read(backup_path(&target)).unwrap(), b"original");
        // Biblioteka, kopia oryginału i znacznik - bez plików tymczasowych.
        assert_eq!(std::fs::read_dir(dir.join("game")).unwrap().count(), 3);
        assert!(replaced(&target));

        restore(&target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
        assert!(!backup_path(&target).exists());
        assert!(restore(&target).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Podmiana na kopii prawdziwych bibliotek z tego komputera, z prawdziwym
    /// sprawdzeniem podpisu; pliki gier nie są zmieniane:
    /// `cargo test upscaler_swap_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn upscaler_swap_live() {
        let rows = scan_all();
        let mut dlss: Vec<&Lib> =
            rows.iter().flat_map(|r| &r.libs).filter(|l| file_name(&l.path).eq_ignore_ascii_case("nvngx_dlss.dll")).collect();
        dlss.sort_by_key(|l| l.version);
        let signed: Vec<&&Lib> = dlss.iter().filter(|l| signer(Path::new(&l.path)).is_ok()).collect();
        let (old, new) = (signed.first().expect("signed DLSS"), signed.last().unwrap());
        assert_ne!(old.version, new.version, "two versions needed");
        let dir = std::env::temp_dir().join(format!("tc-upscaler-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("nvngx_dlss.dll");
        std::fs::copy(&old.path, &target).unwrap();
        eprintln!("{:?} -> {:?}", old.version.map(text), new.version.map(text));
        if let Some(bad) = dlss.iter().find(|l| signer(Path::new(&l.path)).is_err()) {
            let refused = swap(&target, Path::new(&bad.path), &signer);
            eprintln!("unsigned refused: {refused:?}");
            assert!(refused.is_err());
        }
        swap(&target, Path::new(&new.path), &signer).unwrap();
        assert_eq!(scan(&dir)[0].version, new.version);
        assert!(backup_path(&target).exists());
        restore(&target).unwrap();
        assert_eq!(scan(&dir)[0].version, old.version);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Podpisy bibliotek w grach tego komputera (tylko odczyt):
    /// `cargo test upscaler_signers_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn upscaler_signers_live() {
        for row in scan_all() {
            eprintln!("{} (anti-cheat: {:?})", row.game, row.anticheat);
            for l in &row.libs {
                eprintln!("  {:<40} {:?}", file_name(&l.path), signer(Path::new(&l.path)));
            }
        }
    }

    /// Biblioteki w grach tego komputera i stan wskaźnika (tylko odczyt):
    /// `cargo test upscalers_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn upscalers_live() {
        eprintln!("indicator: {:?}", indicator::read());
        for row in scan_all() {
            eprintln!("{}", row.game);
            for l in &row.libs {
                eprintln!("  {:?} {:?} {}", l.kind, l.version.map(text), l.path);
            }
        }
    }
}
