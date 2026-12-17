//! OSD: informacje rysowane na ekranie gry - FPS, 1% low, zacięcia, odczyty
//! karty graficznej i procesora oraz DLSS, którego gra właśnie używa (wersja
//! z biblioteki wczytanej przez grę, także kopii podmienionej przez
//! sterownik, z generowaniem klatek i Ray Reconstruction). Nakładka to
//! zwykłe okno Windows zawsze na wierzchu, przepuszczające kliknięcia; do
//! gry nic nie jest wstrzykiwane. Włączanie skrótem klawiszowym działającym
//! w całym systemie.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::nvcp::upscalers::{self, indicator};
use crate::theme::{accent, muted, warn};

/// Skrót klawiszowy: modyfikatory i kod klawisza Windows (VK).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
    pub vk: u32,
}

/// Nazwa klawisza po kodzie VK; `None` - klawisz nieobsługiwany.
pub fn key_name(vk: u32) -> Option<String> {
    Some(match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk)?.to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x21 => "Page Up".into(),
        0x22 => "Page Down".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        _ => return None,
    })
}

/// Kod VK klawisza z okna programu; `None` - klawisz nie nadaje się na skrót.
pub fn vk_of(key: egui::Key) -> Option<u32> {
    use egui::Key::*;
    let letters = [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z];
    let digits = [Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9];
    let functions = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12];
    if let Some(i) = letters.iter().position(|k| *k == key) {
        return Some(0x41 + i as u32);
    }
    if let Some(i) = digits.iter().position(|k| *k == key) {
        return Some(0x30 + i as u32);
    }
    if let Some(i) = functions.iter().position(|k| *k == key) {
        return Some(0x70 + i as u32);
    }
    Some(match key {
        PageUp => 0x21,
        PageDown => 0x22,
        End => 0x23,
        Home => 0x24,
        Insert => 0x2D,
        Delete => 0x2E,
        _ => return None,
    })
}

impl Hotkey {
    /// Tekst skrótu, np. "Ctrl + Shift + F10".
    pub fn text(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (on, name) in [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift")] {
            if on {
                parts.push(name.to_owned());
            }
        }
        parts.push(key_name(self.vk).unwrap_or_else(|| format!("0x{:02X}", self.vk)));
        parts.join(" + ")
    }

    /// Litera lub cyfra bez Ctrl / Alt zabrałaby ten klawisz wszystkim
    /// programom (także przy pisaniu), więc taki skrót nie jest przyjmowany.
    pub fn usable(&self) -> bool {
        key_name(self.vk).is_some() && (self.ctrl || self.alt || !matches!(self.vk, 0x30..=0x39 | 0x41..=0x5A))
    }

    /// Modyfikatory dla RegisterHotKey (bez powtarzania przy przytrzymaniu).
    pub fn modifiers(&self) -> u32 {
        const MOD_ALT: u32 = 1;
        const MOD_CONTROL: u32 = 2;
        const MOD_SHIFT: u32 = 4;
        const MOD_NOREPEAT: u32 = 0x4000;
        MOD_NOREPEAT
            | if self.alt { MOD_ALT } else { 0 }
            | if self.ctrl { MOD_CONTROL } else { 0 }
            | if self.shift { MOD_SHIFT } else { 0 }
    }
}

/// Układ nakładki.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    /// Wiersze jeden pod drugim: nazwa po lewej, wartości po prawej.
    #[default]
    Column,
    /// Jeden wiersz w poprzek ekranu.
    Bar,
}

/// Róg ekranu, w którym stoi nakładka.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Corner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Co pokazuje nakładka.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Items {
    pub fps: bool,
    pub low: bool,
    pub hitches: bool,
    pub gpu_usage: bool,
    pub gpu_temp: bool,
    /// Hotspot karty (najcieplejszy punkt rdzenia); domyślnie wyłączony.
    pub gpu_hotspot: bool,
    pub gpu_mem: bool,
    pub cpu_temp: bool,
    pub dlss: bool,
    /// NVIDIA Reflex: czy gra wysyła jego znaczniki i czy pracuje Frame Warp.
    pub reflex: bool,
}

impl Default for Items {
    fn default() -> Self {
        Self { fps: true, low: true, hitches: true, gpu_usage: true, gpu_temp: true, gpu_hotspot: false, gpu_mem: true, cpu_temp: true, dlss: true, reflex: true }
    }
}

/// Ustawienia OSD w pliku ustawień programu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Nakładka pokazuje się, gdy działa gra.
    pub enabled: bool,
    pub layout: Layout,
    pub corner: Corner,
    /// Wysokość tekstu w pikselach.
    pub size: u8,
    pub items: Items,
    /// Skrót: pokaż / ukryj nakładkę. (Do 0.58 był też osobny skrót
    /// wskaźnika DLSS sterownika; nakładka sama pokazuje teraz używany DLSS,
    /// a zapisany skrót jest pomijany przy odczycie.)
    pub hotkey_show: Option<Hotkey>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            layout: Layout::default(),
            corner: Corner::default(),
            size: 18,
            items: Items::default(),
            hotkey_show: None,
        }
    }
}

/// Odczyty do pokazania; `None` - brak odczytu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub fps: Option<f32>,
    pub low: Option<f32>,
    pub hitches: Option<u32>,
    pub gpu_usage: Option<u32>,
    pub gpu_temp: Option<f32>,
    pub gpu_hotspot: Option<f32>,
    pub gpu_mem_mb: Option<u32>,
    pub cpu_temp: Option<f32>,
    /// DLSS używany przez grę: generacja i wersja pliku - Super Resolution,
    /// generowanie klatek, Ray Reconstruction, Neural Rendering (np. "4.5" /
    /// "310.5.0", "FG 4" / "310.4.0"); pusto - gra go nie używa.
    pub dlss: Vec<Dlss>,
    /// NVIDIA Reflex w grze i wersja jego biblioteki (np. "SL 2.14.1").
    pub reflex: Reflex,
    pub reflex_lib: Option<String>,
}

/// NVIDIA Reflex w grze, rozpoznany po znacznikach, które gra wysyła do
/// systemu (te same, z których liczone jest PC Latency).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reflex {
    /// Brak odczytu (pomiar nie działa albo dopiero ruszył).
    #[default]
    Unknown,
    /// Gra nie wysyła znaczników.
    Absent,
    /// Znaczniki Reflex bez Frame Warp.
    Present,
    /// Reflex 2: znaczniki Frame Warp w ostatnich sekundach.
    FrameWarp,
}

/// Wartości grupy REFLEX: wersja ("1", "2 Frame Warp", "brak", "--") i -
/// gdy gra go ma - wersja biblioteki.
pub fn reflex_values(state: Reflex, lib: Option<&str>) -> Vec<String> {
    let mut out = vec![match state {
        Reflex::Unknown => "--".to_owned(),
        Reflex::Absent => tr("brak", "none").to_owned(),
        Reflex::Present => "1".to_owned(),
        Reflex::FrameWarp => "2 Frame Warp".to_owned(),
    }];
    if matches!(state, Reflex::Present | Reflex::FrameWarp) {
        out.extend(lib.map(str::to_owned));
    }
    out
}

/// Stan Reflex z liczników znaczników. `markers` i `warp` - ile sekund temu
/// przyszedł ostatni znacznik (dowolny i Frame Warp), `watched` - od ilu
/// sekund trwa odczyt. Znaczniki liczą się przez 3 s; "brak" dopiero po 5 s
/// odczytu bez żadnego znacznika.
pub fn reflex_state(markers: Option<f32>, warp: Option<f32>, watched: Option<f32>) -> Reflex {
    const FRESH: f32 = 3.0;
    let Some(watched) = watched else { return Reflex::Unknown };
    if warp.is_some_and(|s| s <= FRESH) {
        Reflex::FrameWarp
    } else if markers.is_some_and(|s| s <= FRESH) {
        Reflex::Present
    } else if watched >= 5.0 {
        Reflex::Absent
    } else {
        Reflex::Unknown
    }
}

/// Biblioteka Reflex ze Streamline: 0 - `sl.reflex.dll`, 1 - `sl.pcl.dll`; po
/// nazwie pliku albo - dla nowszej kopii pobranej przez sterownik NVIDIA - po
/// folderze w `NVIDIA\NGX\models` (`sl_reflex_0`, `sl_pcl_0`).
fn reflex_lib_kind(path: &str) -> Option<u8> {
    let lower = path.to_ascii_lowercase().replace('/', "\\");
    match lower.rsplit('\\').next() {
        Some("sl.reflex.dll") => return Some(0),
        Some("sl.pcl.dll") => return Some(1),
        _ => {}
    }
    let rest = &lower[lower.find("\\ngx\\models\\")? + "\\ngx\\models\\".len()..];
    let folder = rest.split('\\').next()?;
    if folder.starts_with("sl_reflex") {
        Some(0)
    } else if folder.starts_with("sl_pcl") {
        Some(1)
    } else {
        None
    }
}

fn is_reflex_lib(path: &str) -> bool {
    reflex_lib_kind(path).is_some()
}

/// Wersja biblioteki Reflex wczytanej przez grę: Streamline (`sl.reflex.dll`,
/// w nowszych wydaniach znaczniki wysyła `sl.pcl.dll`) jako "SL 2.14.1";
/// przy kilku kopiach (plik gry i nowsza pobrana przez sterownik) - najnowsza;
/// `None` - gra nie używa Streamline albo plik nie podaje wersji.
pub fn reflex_lib(modules: &[String], version: &dyn Fn(&str) -> Option<[u16; 4]>) -> Option<String> {
    for wanted in [0u8, 1] {
        let found = modules.iter().filter(|m| reflex_lib_kind(m) == Some(wanted)).filter_map(|m| version(m)).max();
        if let Some(v) = found {
            return Some(format!("SL {}.{}.{}", v[0], v[1], v[2]));
        }
    }
    None
}

/// Odczyty czujników przekazywane z programu.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sensors {
    pub gpu_usage: Option<u32>,
    pub gpu_temp: Option<f32>,
    pub gpu_hotspot: Option<f32>,
    pub gpu_mem_mb: Option<u32>,
    pub cpu_temp: Option<f32>,
}

/// Jedna grupa na nakładce: nazwa i jej wartości.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub label: String,
    pub values: Vec<String>,
}

/// Grupy w kolejności jak w popularnych nakładkach: najpierw klatki, potem
/// karta graficzna, procesor i na końcu DLSS. Brak odczytu to "--"; DLSS
/// znika, gdy gra go nie używa.
pub fn groups(items: &Items, d: &Data) -> Vec<Group> {
    let dash = || "--".to_owned();
    let mut out = Vec::new();
    let mut add = |label: &str, values: Vec<String>| {
        if !values.is_empty() {
            out.push(Group { label: label.to_owned(), values });
        }
    };
    if items.fps {
        add("FPS", vec![d.fps.map(|v| format!("{v:.0}")).unwrap_or_else(dash)]);
    }
    if items.low {
        add("1% LOW", vec![d.low.map(|v| format!("{v:.0}")).unwrap_or_else(dash)]);
    }
    if items.hitches {
        add(tr("ZACIĘCIA", "HITCHES"), vec![d.hitches.map(|v| v.to_string()).unwrap_or_else(dash)]);
    }
    let mut gpu = Vec::new();
    if items.gpu_usage {
        gpu.push(d.gpu_usage.map(|v| format!("{v} %")).unwrap_or_else(dash));
    }
    if items.gpu_temp {
        gpu.push(d.gpu_temp.map(|v| format!("{v:.0} °C")).unwrap_or_else(dash));
    }
    if items.gpu_hotspot {
        gpu.push(d.gpu_hotspot.map(|v| format!("HS {v:.0} °C")).unwrap_or_else(dash));
    }
    if items.gpu_mem {
        gpu.push(d.gpu_mem_mb.map(|v| format!("{:.1} GB", v as f32 / 1024.0)).unwrap_or_else(dash));
    }
    add("GPU", gpu);
    if items.cpu_temp {
        add("CPU", vec![d.cpu_temp.map(|v| format!("{v:.0} °C")).unwrap_or_else(dash)]);
    }
    if items.dlss {
        add("DLSS", d.dlss.iter().map(|v| v.shown.clone()).collect());
    }
    if items.reflex {
        add("REFLEX", reflex_values(d.reflex, d.reflex_lib.as_deref()));
    }
    out
}

/// Fragment tekstu na nakładce z pozycją w jej oknie.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub x: i32,
    pub y: i32,
    pub text: String,
    pub label: bool,
}

/// Rozkłada grupy w oknie nakładki; zwraca teksty i rozmiar okna. `measure`
/// podaje szerokość tekstu w pikselach.
pub fn place(groups: &[Group], layout: Layout, size: i32, measure: &dyn Fn(&str) -> i32) -> (Vec<Placed>, (i32, i32)) {
    let pad = size / 2;
    let row = size * 5 / 4;
    let gap = size * 3 / 4;
    let mut out = Vec::new();
    match layout {
        Layout::Column => {
            let label_w = groups.iter().map(|g| measure(&g.label)).max().unwrap_or(0);
            let mut width = 0;
            for (i, g) in groups.iter().enumerate() {
                let y = pad + i as i32 * row;
                out.push(Placed { x: pad, y, text: g.label.clone(), label: true });
                let values = g.values.join("   ");
                let x = pad + label_w + gap;
                width = width.max(x + measure(&values));
                out.push(Placed { x, y, text: values, label: false });
            }
            (out, (width + pad, pad * 2 + groups.len() as i32 * row))
        }
        Layout::Bar => {
            let mut x = pad;
            for g in groups {
                out.push(Placed { x, y: pad / 2, text: g.label.clone(), label: true });
                x += measure(&g.label) + gap / 2;
                let values = g.values.join("  ");
                x += {
                    let w = measure(&values);
                    out.push(Placed { x, y: pad / 2, text: values, label: false });
                    w
                } + gap * 3 / 2;
            }
            (out, ((x - gap * 3 / 2 + pad).max(pad * 2), row + pad))
        }
    }
}

/// Lewy górny róg okna nakładki na ekranie `screen` (lewo, góra, prawo, dół).
pub fn origin(corner: Corner, screen: (i32, i32, i32, i32), size: (i32, i32)) -> (i32, i32) {
    const MARGIN: i32 = 16;
    let (l, t, r, b) = screen;
    let x = match corner {
        Corner::TopLeft | Corner::BottomLeft => l + MARGIN,
        Corner::TopRight | Corner::BottomRight => r - MARGIN - size.0,
    };
    let y = match corner {
        Corner::TopLeft | Corner::TopRight => t + MARGIN,
        Corner::BottomLeft | Corner::BottomRight => b - MARGIN - size.1,
    };
    (x, y)
}

/// To, co ma teraz pokazać okno nakładki.
#[derive(Clone, Debug, Default, PartialEq)]
struct Frame {
    visible: bool,
    layout: Layout,
    corner: Corner,
    size: i32,
    groups: Vec<Group>,
    /// Procesy gry: nakładka jest widoczna tylko wtedy, gdy aktywne okno
    /// należy do jednego z nich. Pusta lista - zawsze (podgląd).
    pids: Vec<u32>,
}

/// Stan skrótu w systemie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Skrót nie jest ustawiony.
    #[default]
    Off,
    Active,
    /// System odmówił - skrót zajął inny program.
    Taken,
}

/// Numer skrótu "pokaż / ukryj" w systemie.
const SHOW_ID: i32 = 1;

/// Działająca gra.
#[derive(Clone, Debug, Default, PartialEq)]
struct Game {
    /// Nazwa gry z listy zainstalowanych gier.
    name: String,
    pids: Vec<u32>,
    /// DLSS używany przez grę (wartości grupy DLSS na nakładce).
    dlss: Vec<Dlss>,
    /// Wersja biblioteki Reflex wczytanej przez grę.
    reflex_lib: Option<String>,
}

#[derive(Default)]
struct Shared {
    hotkey: Option<Hotkey>,
    status: Status,
    /// Skrót "pokaż / ukryj" naciśnięty od ostatniego odczytu.
    toggled: bool,
    frame: Frame,
    /// Wątek szukający gry pracuje tylko przy włączonej nakładce (albo
    /// podłączonym drugim ekranie).
    watch: bool,
    game: Option<Game>,
    /// Identyfikator wątku okna (do testów).
    thread: u32,
}

/// Rodzaj biblioteki DLSS wczytanej przez grę: po nazwie pliku
/// (`nvngx_dlss.dll`, `nvngx_dlssg.dll`, `nvngx_dlssd.dll`) albo - dla kopii
/// pobranej i podmienionej przez sterownik NVIDIA (plik `.bin`) - po folderze
/// w `NVIDIA\NGX\models` (`dlss`, `dlssg`, `dlssd`, także z końcówką
/// `_override`).
pub fn dlss_kind(path: &str) -> Option<upscalers::Kind> {
    use upscalers::Kind;
    let lower = path.to_ascii_lowercase().replace('/', "\\");
    let file = lower.rsplit('\\').next().unwrap_or(&lower);
    if let Some(kind) = upscalers::kind(file).filter(|k| matches!(k, Kind::Dlss | Kind::DlssFg | Kind::DlssRr | Kind::DlssNr)) {
        return Some(kind);
    }
    let rest = &lower[lower.find("\\ngx\\models\\")? + "\\ngx\\models\\".len()..];
    let folder = rest.split('\\').next()?;
    match folder.strip_suffix("_override").unwrap_or(folder) {
        "dlss" => Some(Kind::Dlss),
        "dlssg" => Some(Kind::DlssFg),
        "dlssd" => Some(Kind::DlssRr),
        "dlssnr" => Some(Kind::DlssNr),
        _ => None,
    }
}

/// Jedna wartość grupy DLSS: generacja do pokazania na nakładce ("4.5",
/// "FG 4", "NR 5"; przy wersji spoza tabeli generacji - wersja pliku) i
/// wersja pliku biblioteki ("310.5.0", bez przedrostka) jako szczegół.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dlss {
    pub shown: String,
    pub file: String,
}

impl Dlss {
    /// Wartość dla biblioteki rodzaju `kind` z przedrostkiem (`"FG "`) i
    /// wersją pliku (`None` - plik jej nie podaje).
    pub fn new(kind: upscalers::Kind, prefix: &str, version: Option<[u16; 4]>) -> Self {
        let Some(v) = version else {
            let file = tr("jest", "on").to_owned();
            return Self { shown: format!("{prefix}{file}"), file };
        };
        let file = upscalers::text(v);
        let shown = match upscalers::generation(kind, v) {
            Some(g) => format!("{prefix}{g}"),
            None => format!("{prefix}{file}"),
        };
        Self { shown, file }
    }
}

/// Wartości DLSS z wersjami plików, np. "4.5 (310.5.0) · FG 4 (310.4.0)"
/// - dla drugiego ekranu, który ma miejsce na szczegóły.
pub fn dlss_text(list: &[Dlss]) -> String {
    list.iter()
        .map(|v| if v.shown.ends_with(&v.file) { v.shown.clone() } else { format!("{} ({})", v.shown, v.file) })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Wartości grupy DLSS z bibliotek wczytanych przez grę: generacja DLSS
/// (Super Resolution), potem "FG" (generowanie klatek), "RR" (Ray
/// Reconstruction) i "NR" (DLSS 5 Neural Rendering); przy kilku plikach
/// jednego rodzaju - najnowszy. `version` czyta wersję pliku.
pub fn dlss_values(modules: &[String], version: &dyn Fn(&str) -> Option<[u16; 4]>) -> Vec<Dlss> {
    use upscalers::Kind;
    let mut out = Vec::new();
    for (kind, prefix) in [(Kind::Dlss, ""), (Kind::DlssFg, "FG "), (Kind::DlssRr, "RR "), (Kind::DlssNr, "NR ")] {
        let files: Vec<&String> = modules.iter().filter(|m| dlss_kind(m) == Some(kind)).collect();
        if files.is_empty() {
            continue;
        }
        out.push(Dlss::new(kind, prefix, files.iter().filter_map(|m| version(m)).max()));
    }
    out
}

/// Najnowsza wersja DLSS Super Resolution w folderze gry - gdy gra nie
/// pozwala odczytać listy wczytanych bibliotek (anty-cheat).
fn dlss_in_folder(dir: &std::path::Path) -> Vec<Dlss> {
    upscalers::scan(dir)
        .iter()
        .filter(|l| l.kind == upscalers::Kind::Dlss)
        .filter_map(|l| l.version)
        .max()
        .map(|v| Dlss::new(upscalers::Kind::Dlss, "", Some(v)))
        .into_iter()
        .collect()
}

/// DLSS używany przez procesy gry: z bibliotek wczytanych do nich (wersje
/// plików zapamiętane w `versions`), a gdy listy nie da się odczytać - z
/// folderu gry (`folder`, liczone raz).
fn dlss_now(
    pids: &[u32],
    dir: &std::path::Path,
    versions: &mut std::collections::HashMap<String, Option<[u16; 4]>>,
    folder: &mut Option<Vec<Dlss>>,
) -> (Vec<Dlss>, Option<String>) {
    let mut modules = Vec::new();
    let mut readable = false;
    for pid in pids {
        if let Some(list) = crate::hitch_apps::sys::modules(*pid) {
            readable = true;
            modules.extend(list.into_iter().filter(|m| dlss_kind(m).is_some() || is_reflex_lib(m)));
        }
    }
    if !readable {
        return (folder.get_or_insert_with(|| dlss_in_folder(dir)).clone(), None);
    }
    for m in &modules {
        if !versions.contains_key(m) {
            let v = upscalers::file_version(std::path::Path::new(m));
            versions.insert(m.clone(), v);
        }
    }
    let version = |m: &str| versions.get(m).copied().flatten();
    (dlss_values(&modules, &version), reflex_lib(&modules, &version))
}

/// Gra spoza bibliotek sklepów, rozpoznana po oknie na pierwszym planie.
#[derive(Clone, Debug)]
struct Other {
    pid: u32,
    exe: String,
    dir: std::path::PathBuf,
    name: String,
}

/// Nazwa gry spoza bibliotek: tytuł okna, a bez niego nazwa pliku.
fn other_name(title: &str, exe: &str) -> String {
    let title = title.trim();
    if !title.is_empty() {
        return title.chars().take(60).collect();
    }
    std::path::Path::new(exe).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| exe.to_owned())
}

/// Gra spoza bibliotek sklepów: zapamiętana (`other`), dopóki jej proces
/// działa, a bez niej - proces okna na pierwszym planie, jeśli wygląda na
/// grę (`game_watch::looks_like_game`). Procesy odrzucone są sprawdzane
/// ponownie po 20 s (`rejected`) - gra wczytuje grafikę chwilę po starcie.
fn other_game(processes: &[(u32, String)], other: &mut Option<Other>, rejected: &mut std::collections::HashMap<u32, Instant>) -> Option<Other> {
    if let Some(o) = other.as_ref() {
        if processes.iter().any(|(pid, exe)| *pid == o.pid && exe.eq_ignore_ascii_case(&o.exe)) {
            return other.clone();
        }
        *other = None;
    }
    rejected.retain(|_, at| at.elapsed() < Duration::from_secs(20));
    let (pid, title, covers) = crate::game_watch::foreground()?;
    if pid == std::process::id() || rejected.contains_key(&pid) {
        return None;
    }
    let exe = processes.iter().find(|(p, _)| *p == pid).map(|(_, exe)| exe.clone())?;
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
    let modules = crate::hitch_apps::sys::modules(pid).unwrap_or_default();
    if !crate::game_watch::looks_like_game(&exe, &modules, covers, &windows) {
        rejected.insert(pid, Instant::now());
        return None;
    }
    let dir = std::path::Path::new(&exe).parent().map(|p| p.to_path_buf()).unwrap_or_default();
    *other = Some(Other { pid, name: other_name(&title, &exe), exe, dir });
    other.clone()
}

/// Wątek szukający działającej gry: co 3 s porównuje procesy z folderami
/// zainstalowanych gier, a gdy żadna nie działa - sprawdza, czy okno na
/// pierwszym planie to gra spoza sklepów. Nic nie robi, gdy nakładka jest
/// wyłączona.
fn watch(shared: &Mutex<Shared>) {
    // Lista gier: foldery z końcowym "\" małymi literami; odnawiana co 10
    // minut, żeby świeżo zainstalowana gra też była rozpoznana.
    let mut games: Option<(Instant, Vec<(String, std::path::PathBuf, String)>)> = None;
    // Wykryta gra (klucz folderu), wersje jej bibliotek DLSS i - gdy gra
    // ukrywa listę bibliotek - wersja DLSS z jej folderu.
    let mut seen: Option<String> = None;
    let mut versions = std::collections::HashMap::new();
    let mut folder: Option<Vec<Dlss>> = None;
    // Gra spoza bibliotek sklepów i procesy sprawdzone niedawno bez skutku.
    let mut other: Option<Other> = None;
    let mut rejected: std::collections::HashMap<u32, Instant> = std::collections::HashMap::new();
    let mut was_on = false;
    loop {
        // Włączenie nakładki (np. skrótem) zauważane w pół sekundy.
        for _ in 0..6 {
            std::thread::sleep(Duration::from_millis(500));
            if shared.lock().map(|s| s.watch).unwrap_or(false) != was_on {
                break;
            }
        }
        was_on = shared.lock().map(|s| s.watch).unwrap_or(false);
        if !was_on {
            seen = None;
            continue;
        }
        // Pełne przeszukanie dysków tylko poza grą.
        if games.as_ref().is_none_or(|(at, _)| seen.is_none() && at.elapsed() > Duration::from_secs(600)) {
            let list = crate::shaders::games::find_all()
                .into_iter()
                .map(|g| (format!("{}\\", g.dir.to_string_lossy().to_lowercase().replace('/', "\\").trim_end_matches('\\')), g.dir, g.name))
                .collect();
            games = Some((Instant::now(), list));
        }
        let list = &games.as_ref().unwrap().1;
        let processes = crate::game_watch::process_list();
        let mut found: Option<(usize, Vec<u32>)> = None;
        for (pid, path) in &processes {
            let path = path.to_lowercase().replace('/', "\\");
            if let Some(i) = list.iter().position(|(dir, _, _)| path.starts_with(dir.as_str())) {
                match &mut found {
                    Some((game, pids)) if *game == i => pids.push(*pid),
                    Some(_) => {}
                    None => found = Some((i, vec![*pid])),
                }
            }
        }
        // Gra spoza bibliotek sklepów (z płyty, mod z własnym plikiem .exe):
        // rozpoznana po oknie na pierwszym planie i zapamiętana, dopóki działa.
        let outside = if found.is_some() {
            other = None;
            None
        } else {
            other_game(&processes, &mut other, &mut rejected)
        };
        let found: Option<(String, std::path::PathBuf, String, Vec<u32>)> = match (found, outside) {
            (Some((i, pids)), _) => {
                let (key, dir, name) = &list[i];
                Some((key.clone(), dir.clone(), name.clone(), pids))
            }
            (None, Some(o)) => Some((o.exe.to_lowercase(), o.dir.clone(), o.name.clone(), vec![o.pid])),
            (None, None) => None,
        };
        let game = found.map(|(key, dir, name, pids)| {
            let (key, dir, name) = (&key, &dir, &name);
            if seen.as_ref() != Some(key) {
                seen = Some(key.clone());
                versions.clear();
                folder = None;
            }
            // DLSS sprawdzany przy każdym obiegu: gra wczytuje go dopiero
            // po włączeniu w ustawieniach.
            let (dlss, reflex_lib) = dlss_now(&pids, dir, &mut versions, &mut folder);
            Game { name: name.clone(), pids, dlss, reflex_lib }
        });
        if game.is_none() {
            // Po zamknięciu gry wszystko jest czytane od nowa (biblioteka
            // DLSS mogła zostać podmieniona).
            seen = None;
        }
        if let Ok(mut s) = shared.lock() {
            s.game = game;
        }
    }
}

/// Panel OSD w zakładce Tune, wątek okna nakładki i skrótów.
pub struct Osd {
    shared: Arc<Mutex<Shared>>,
    /// Skrót, który właśnie jest wybierany (czekamy na naciśnięcie klawisza).
    capturing: bool,
    note: Option<String>,
    /// Własny lekki pomiar klatek (same klatki, bez historii), używany, gdy
    /// nie działa pomiar ze strony FPS.
    trace: Option<crate::fps::Trace>,
    /// Kiedy wolno ponowić nieudane uruchomienie pomiaru.
    trace_retry: Option<Instant>,
    /// Własny pomiar czyta też znaczniki NVIDIA Reflex.
    trace_reflex: bool,
    /// Reflex: liczniki znaczników z poprzedniego odczytu, chwile ostatniego
    /// znacznika (dowolnego i Frame Warp) i początek odczytu tej gry.
    reflex_counts: (u64, u64),
    reflex_at: (Option<Instant>, Option<Instant>),
    reflex_since: Option<(Vec<u32>, Instant)>,
    ticked: Option<Instant>,
    /// Kiedy ostatnio rysowano stronę OSD (porzucone wybieranie skrótu).
    ui_seen: Option<Instant>,
    /// Stan wskaźnika DLSS z rejestru, odczytywany najwyżej raz na sekundę.
    indicator: Option<(Instant, bool)>,
    /// Zmiana ustawień czekająca na zapis (do puszczenia suwaka).
    dirty: bool,
    /// Do kiedy nakładka pokazuje przykładowe dane (przycisk "Pokaż próbkę").
    preview: Option<Instant>,
    /// Tryb `--demo`: nic nie trafia do systemu.
    disabled: bool,
    /// Drugi ekran odbiera odczyty: gra i klatki są śledzone także przy
    /// wyłączonej nakładce.
    remote: bool,
    /// Ostatnie odczyty działającej gry (nazwa i dane), dla drugiego ekranu.
    live: Option<(String, Data)>,
}

/// Przykładowe odczyty do podglądu.
fn sample() -> Data {
    Data {
        fps: Some(143.0),
        low: Some(112.0),
        hitches: Some(3),
        gpu_usage: Some(97),
        gpu_temp: Some(64.0),
        gpu_hotspot: Some(71.0),
        gpu_mem_mb: Some(7372),
        cpu_temp: Some(71.0),
        dlss: vec![Dlss::new(upscalers::Kind::Dlss, "", Some([310, 5, 0, 0])), Dlss::new(upscalers::Kind::DlssFg, "FG ", Some([310, 6, 0, 0]))],
        reflex: Reflex::Present,
        reflex_lib: Some("SL 2.14.1".to_owned()),
    }
}

impl Osd {
    /// Uruchamia wątki OSD; `settings` pochodzą z pliku ustawień.
    pub fn start(settings: Option<Settings>, repaint: impl Fn() + Send + 'static) -> Self {
        let disabled = settings.is_none();
        let mut initial = Shared::default();
        if let Some(s) = settings {
            initial.hotkey = s.hotkey_show.filter(Hotkey::usable);
            initial.watch = s.enabled;
        }
        let shared = Arc::new(Mutex::new(initial));
        let window = shared.clone();
        crate::spawn("osd-window", move || sys::run(&window, &repaint));
        let watcher = shared.clone();
        crate::spawn("osd-games", move || watch(&watcher));
        Self { shared, capturing: false, note: None, trace: None, trace_retry: None, trace_reflex: false, reflex_counts: (0, 0), reflex_at: (None, None), reflex_since: None, ticked: None, ui_seen: None, indicator: None, dirty: false, preview: None, disabled, remote: false, live: None }
    }

    /// Drugi ekran odbiera (`true`) albo przestał odbierać odczyty.
    pub fn set_remote(&mut self, on: bool) {
        if on != self.remote {
            self.remote = on;
            // Zmiana widoczna od razu, bez czekania pół sekundy.
            self.ticked = None;
        }
    }

    /// Działająca gra: nazwa i ostatnie odczyty (FPS, 1% low, zacięcia, DLSS).
    pub fn live(&self) -> Option<(&str, &Data)> {
        self.live.as_ref().map(|(n, d)| (n.as_str(), d))
    }

    /// Wołane z pętli programu (także przy oknie w zasobniku): odświeża
    /// nakładkę najwyżej dwa razy na sekundę. `true` - ustawienia zmienione
    /// skrótem i trzeba je zapisać.
    pub fn tick(&mut self, s: &mut Settings, meter: &crate::fps::Meter, sensors: Sensors, elevated: bool) -> bool {
        if self.disabled {
            return false;
        }
        let toggled = self.shared.lock().map(|mut sh| std::mem::take(&mut sh.toggled)).unwrap_or(false);
        if toggled {
            s.enabled = !s.enabled;
        }
        if !toggled && self.ticked.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return false;
        }
        self.ticked = Some(Instant::now());
        let previewing = self.preview.is_some_and(|until| Instant::now() < until);
        if !previewing {
            self.preview = None;
        }
        // Grę śledzi nakładka albo drugi ekran.
        let watching = s.enabled || self.remote;
        let game = self.shared.lock().ok().and_then(|sh| sh.game.clone()).filter(|_| watching);
        let wants_frames = (s.enabled && (s.items.fps || s.items.low || s.items.hitches)) || self.remote;
        // Porzucone wybieranie skrótu (strona OSD zamknięta): skróty wracają.
        if self.capturing && self.ui_seen.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.capturing = false;
        }
        // Klatki: z pomiaru strony FPS, gdy działa; inaczej własny lekki
        // pomiar samych klatek, tylko na czas gry.
        // Znaczniki Reflex czyta nakładka z włączoną pozycją Reflex albo drugi ekran.
        let wants_reflex = (s.enabled && s.items.reflex) || self.remote;
        let own = game.is_some() && (wants_frames || wants_reflex) && elevated && !meter.running();
        // Zmiana wyboru Reflex: pomiar rusza od nowa z właściwym zestawem źródeł.
        if !own || (self.trace.is_some() && self.trace_reflex != wants_reflex) {
            self.trace = None;
        }
        if own && self.trace.is_none() && self.trace_retry.is_none_or(|at| Instant::now() >= at) {
            match crate::fps::Trace::start_light(wants_reflex) {
                Ok(t) => {
                    self.trace = Some(t);
                    self.trace_reflex = wants_reflex;
                }
                // Nieudany start ponawiany co pół minuty, nie co odświeżenie.
                Err(_) => self.trace_retry = Some(Instant::now() + Duration::from_secs(30)),
            }
        }
        let data = match &game {
            Some(g) => {
                let brief = match &self.trace {
                    Some(t) => t.collector.lock().ok().and_then(|c| crate::fps::brief_of(&c, &g.pids)),
                    None => meter.brief(&g.pids),
                }
                .filter(|_| wants_frames);
                let counts = match &self.trace {
                    Some(t) => t.collector.lock().ok().map(|c| crate::fps::reflex_of(&c, &g.pids)),
                    None => meter.reflex(&g.pids),
                }
                .filter(|_| wants_reflex);
                let reflex = self.reflex_now(&g.pids, counts);
                Some(Data {
                    fps: brief.map(|b| b.fps),
                    low: brief.map(|b| b.low1).filter(|v| *v > 0.0),
                    hitches: brief.map(|b| b.hitches),
                    gpu_usage: sensors.gpu_usage,
                    gpu_temp: sensors.gpu_temp,
                    gpu_hotspot: sensors.gpu_hotspot,
                    gpu_mem_mb: sensors.gpu_mem_mb,
                    cpu_temp: sensors.cpu_temp,
                    dlss: g.dlss.clone(),
                    reflex,
                    reflex_lib: g.reflex_lib.clone(),
                })
            }
            None => None,
        };
        self.live = game.as_ref().zip(data.as_ref()).map(|(g, d)| (g.name.clone(), d.clone()));
        // Nakładka: odczyty gry przy włączonym OSD, inaczej ewentualna próbka.
        let shown = data.filter(|_| s.enabled).or_else(|| previewing.then(sample));
        let frame = match shown {
            Some(d) => Frame {
                visible: true,
                layout: s.layout,
                corner: s.corner,
                size: s.size.clamp(10, 48) as i32,
                groups: groups(&s.items, &d),
                pids: game.as_ref().map(|g| g.pids.clone()).unwrap_or_default(),
            },
            None => Frame::default(),
        };
        if let Ok(mut sh) = self.shared.lock() {
            sh.frame = frame;
            sh.watch = watching;
            if !watching {
                sh.game = None;
            }
            if !self.capturing {
                sh.hotkey = s.hotkey_show;
            }
        }
        toggled
    }

    /// Stan Reflex gry `pids` z liczników znaczników trwającego pomiaru
    /// (`None` - pomiar ich nie czyta).
    fn reflex_now(&mut self, pids: &[u32], counts: Option<(u64, u64)>) -> Reflex {
        let Some((markers, warp)) = counts else {
            self.reflex_since = None;
            return Reflex::Unknown;
        };
        let now = Instant::now();
        // Inna gra albo pomiar uruchomiony od nowa (liczniki spadły): odczyt od zera.
        if self.reflex_since.as_ref().is_none_or(|(p, _)| p.as_slice() != pids) || markers < self.reflex_counts.0 {
            self.reflex_since = Some((pids.to_vec(), now));
            self.reflex_counts = (0, 0);
            self.reflex_at = (None, None);
        }
        if markers > self.reflex_counts.0 {
            self.reflex_at.0 = Some(now);
        }
        if warp > self.reflex_counts.1 {
            self.reflex_at.1 = Some(now);
        }
        self.reflex_counts = (markers, warp);
        let ago = |t: Option<Instant>| t.map(|t| now.duration_since(t).as_secs_f32());
        reflex_state(ago(self.reflex_at.0), ago(self.reflex_at.1), ago(self.reflex_since.as_ref().map(|(_, t)| *t)))
    }

    /// Wiersz skrótu; `true`, gdy skrót się zmienił.
    fn hotkey_row(&mut self, ui: &mut egui::Ui, label: &str, hotkey: &mut Option<Hotkey>) -> bool {
        let mut changed = false;
        let status = self.shared.lock().map(|s| s.status).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(label);
            if self.capturing {
                ui.label(RichText::new(tr("naciśnij klawisze... (Esc anuluje)", "press the keys... (Esc cancels)")).color(accent()));
                let pressed = ui.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } => Some((*key, *modifiers)),
                        _ => None,
                    })
                });
                if let Some((key, m)) = pressed {
                    if key == egui::Key::Escape {
                        self.capturing = false;
                    } else if let Some(vk) = vk_of(key) {
                        let new = Hotkey { ctrl: m.ctrl, alt: m.alt, shift: m.shift, vk };
                        if new.usable() {
                            *hotkey = Some(new);
                            self.capturing = false;
                            self.note = None;
                            changed = true;
                        } else {
                            self.note = Some(
                                tr(
                                    "Litera lub cyfra wymaga Ctrl albo Alt. Bez modyfikatora użyj F1-F12, Insert, Delete, Home, End, Page Up lub Page Down.",
                                    "A letter or digit needs Ctrl or Alt. Without a modifier use F1-F12, Insert, Delete, Home, End, Page Up or Page Down.",
                                )
                                .to_owned(),
                            );
                        }
                    }
                }
            } else {
                match hotkey {
                    Some(h) => ui.label(RichText::new(h.text()).strong()),
                    None => ui.label(RichText::new(tr("brak", "none")).color(muted())),
                };
                if ui.button(tr("Ustaw...", "Set...")).clicked() {
                    self.capturing = true;
                    self.note = None;
                    // Skróty zwolnione na czas wybierania, żeby dało się
                    // wybrać ten sam ponownie.
                    if let Ok(mut s) = self.shared.lock() {
                        s.hotkey = None;
                    }
                }
                if hotkey.is_some() && ui.button(tr("Usuń", "Remove")).clicked() {
                    *hotkey = None;
                    changed = true;
                }
                if hotkey.is_some() && status == Status::Taken {
                    ui.label(RichText::new(tr("zajęty przez inny program", "taken by another program")).color(warn()));
                }
            }
        });
        changed
    }

    /// Rysuje stronę; `true`, gdy ustawienia się zmieniły i trzeba je zapisać.
    pub fn ui(&mut self, ui: &mut egui::Ui, s: &mut Settings, nvidia: bool, elevated: bool) -> bool {
        let before = *s;
        self.ui_seen = Some(Instant::now());
        ui.label(RichText::new(tr("OSD - informacje na ekranie gry", "OSD - information on the game screen")).strong().color(accent()));
        ui.label(
            RichText::new(tr(
                "Nakładka pokazuje się sama, gdy działa gra z listy zainstalowanych gier, i znika po jej zamknięciu. To zwykłe okno zawsze na wierzchu, przepuszczające kliknięcia - do gry nic nie jest wstrzykiwane, więc anti-cheat jej nie widzi. Działa w grach w oknie i w pełnym ekranie bez ramki; w wyłącznym pełnym ekranie (starsze gry) nie będzie widoczna. FPS, 1% low i zacięcia pochodzą z tego samego pomiaru co strona FPS i wymagają uprawnień administratora.",
                "The overlay appears by itself when a game from the installed games list runs, and disappears when it closes. It is an ordinary always-on-top window that lets clicks through - nothing is injected into the game, so anti-cheat does not see it. It works in windowed and borderless fullscreen games; in exclusive fullscreen (older games) it will not be visible. FPS, 1% low and hitches come from the same measurement as the FPS page and need administrator rights.",
            ))
            .small()
            .color(muted()),
        );
        ui.add_space(6.0);
        ui.checkbox(&mut s.enabled, tr("Pokazuj OSD w grze", "Show the OSD in games"));
        if s.enabled && !elevated {
            ui.label(RichText::new(tr("Bez uprawnień administratora nakładka pokaże tylko odczyty czujników.", "Without administrator rights the overlay shows sensor readings only.")).color(warn()));
        }
        let changed = self.hotkey_row(ui, tr("Skrót pokaż / ukryj:", "Show / hide shortcut:"), &mut s.hotkey_show);

        ui.add_space(8.0);
        ui.label(RichText::new(tr("Układ", "Layout")).strong().color(accent()));
        ui.horizontal(|ui| {
            ui.radio_value(&mut s.layout, Layout::Column, tr("Kolumna", "Column")).on_hover_text(tr(
                "Wiersze jeden pod drugim w rogu ekranu - czytelne przy wielu odczytach.",
                "Rows one under another in a screen corner - easy to read with many readings.",
            ));
            ui.radio_value(&mut s.layout, Layout::Bar, tr("Pasek", "Bar")).on_hover_text(tr(
                "Jeden wiersz przy krawędzi ekranu - zasłania najmniej obrazu.",
                "One row along the screen edge - covers the least of the picture.",
            ));
            ui.separator();
            ui.label(tr("Miejsce:", "Position:"));
            let name = |c: Corner| match c {
                Corner::TopLeft => tr("lewy górny róg", "top left"),
                Corner::TopRight => tr("prawy górny róg", "top right"),
                Corner::BottomLeft => tr("lewy dolny róg", "bottom left"),
                Corner::BottomRight => tr("prawy dolny róg", "bottom right"),
            };
            egui::ComboBox::from_id_salt("osd_corner").selected_text(name(s.corner)).show_ui(ui, |ui| {
                for c in [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight] {
                    ui.selectable_value(&mut s.corner, c, name(c));
                }
            });
            ui.separator();
            ui.label(tr("Wielkość tekstu:", "Text size:"));
            ui.add(egui::Slider::new(&mut s.size, 12..=36).suffix(" px"));
        });

        ui.add_space(8.0);
        ui.label(RichText::new(tr("Co pokazywać", "What to show")).strong().color(accent()));
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut s.items.fps, "FPS");
            ui.checkbox(&mut s.items.low, "1% low").on_hover_text(tr(
                "Średni FPS z najwolniejszego 1 % klatek, liczony z ostatnich kilku minut gry.",
                "The average FPS of the slowest 1 % of frames, from the last few minutes of play.",
            ));
            ui.checkbox(&mut s.items.hitches, tr("Liczba zacięć", "Hitch count")).on_hover_text(tr(
                "Zacięcia od uruchomienia gry, liczone tym samym progiem co na stronie FPS.",
                "Hitches since the game started, counted with the same threshold as on the FPS page.",
            ));
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut s.items.gpu_usage, tr("Użycie rdzenia GPU", "GPU core usage"));
            ui.checkbox(&mut s.items.gpu_mem, tr("Pamięć GPU", "GPU memory"));
            ui.checkbox(&mut s.items.gpu_temp, tr("Temperatura GPU", "GPU temperature"));
            ui.checkbox(&mut s.items.gpu_hotspot, tr("Hotspot GPU", "GPU hotspot")).on_hover_text(tr(
                "Najcieplejszy punkt rdzenia karty (HS). Na kartach RTX 50 czytany z rejestrów karty przez sterownik PawnIO, bo sterownik NVIDIA go nie podaje.",
                "The hottest point of the graphics core (HS). On RTX 50 cards it is read from the card's registers through the PawnIO driver, because the NVIDIA driver does not report it.",
            ));
            ui.checkbox(&mut s.items.cpu_temp, tr("Temperatura CPU", "CPU temperature"));
            ui.checkbox(&mut s.items.dlss, "DLSS").on_hover_text(tr(
                "Pokazuje się sam, gdy gra używa DLSS - bez żadnego skrótu: generacja DLSS (np. 4, 4.5) według wersji biblioteki, którą gra faktycznie wczytała (także nowszej, podmienionej przez sterownik NVIDIA), a obok FG (generowanie klatek), RR (Ray Reconstruction) i NR (DLSS 5 Neural Rendering), gdy są włączone. Dokładne wersje plików są na drugim ekranie i w tabeli bibliotek skalowania. Gra wczytuje DLSS po włączeniu go w swoich ustawieniach. Gry z anti-cheatem ukrywają listę bibliotek - wtedy to wersja z pliku w folderze gry.",
                "Appears by itself when the game uses DLSS - no shortcut needed: the DLSS generation (e.g. 4, 4.5) from the version of the library the game actually loaded (also a newer one swapped in by the NVIDIA driver), plus FG (frame generation), RR (Ray Reconstruction) and NR (DLSS 5 Neural Rendering) when they are on. The exact file versions are on the second screen and in the upscaler library table. A game loads DLSS once it is turned on in its settings. Games with anti-cheat hide their library list - then it is the version of the file in the game folder.",
            ));
            ui.checkbox(&mut s.items.reflex, "Reflex").on_hover_text(tr(
                "NVIDIA Reflex w grze, rozpoznany po znacznikach, które gra wysyła do systemu: „1” - zwykły Reflex, „2 Frame Warp” - Reflex 2 z przesuwaniem klatki tuż przed wyświetleniem (pokazywany tylko wtedy, gdy Frame Warp faktycznie pracuje), „brak” - gra ich nie wysyła. Obok wersja biblioteki Streamline, jeśli gra jej używa. Gra wysyła znaczniki także wtedy, gdy Reflex jest wyłączony w jej ustawieniach, więc „1” znaczy „gra ma Reflex” - włącz go w opcjach gry. Do gry nic nie jest wstrzykiwane. Wymaga uprawnień administratora.",
                "NVIDIA Reflex in the game, recognised by the markers the game sends to the system: \"1\" - regular Reflex, \"2 Frame Warp\" - Reflex 2 moving the frame right before display (shown only while Frame Warp is actually working), \"none\" - the game sends none. Next to it the Streamline library version, if the game uses it. A game sends the markers also when Reflex is turned off in its settings, so \"1\" means \"the game has Reflex\" - turn it on in the game options. Nothing is injected into the game. Needs administrator rights.",
            ));
        });

        // Podgląd z przykładowymi danymi, w wybranym układzie.
        ui.add_space(6.0);
        let preview = groups(&s.items, &sample());
        egui::Frame::NONE.fill(egui::Color32::from_black_alpha(215)).inner_margin(8.0).show(ui, |ui| {
            let draw = |ui: &mut egui::Ui, g: &Group, sep: &str| {
                ui.label(RichText::new(&g.label).strong().color(egui::Color32::from_rgb(120, 220, 120)));
                ui.label(RichText::new(g.values.join(sep)).strong().color(egui::Color32::WHITE));
            };
            match s.layout {
                Layout::Column => {
                    egui::Grid::new("osd_preview").num_columns(2).spacing([14.0, 2.0]).show(ui, |ui| {
                        for g in &preview {
                            draw(ui, g, "   ");
                            ui.end_row();
                        }
                    });
                }
                Layout::Bar => {
                    ui.horizontal(|ui| {
                        for g in &preview {
                            draw(ui, g, "  ");
                            ui.add_space(8.0);
                        }
                    });
                }
            }
        });
        if ui
            .button(tr("Pokaż próbkę na ekranie (5 s)", "Show a sample on screen (5 s)"))
            .on_hover_text(tr("Nakładka z przykładowymi danymi w wybranym miejscu, bez uruchamiania gry.", "The overlay with sample data in the chosen place, without starting a game."))
            .clicked()
        {
            self.preview = Some(Instant::now() + Duration::from_secs(5));
            self.ticked = None;
        }

        ui.add_space(10.0);
        ui.label(RichText::new(tr("Wskaźnik DLSS sterownika", "Driver DLSS indicator")).strong().color(accent()));
        if !nvidia {
            ui.label(RichText::new(tr("Wskaźnik rysuje sterownik NVIDIA - potrzebna jest karta NVIDIA.", "The indicator is drawn by the NVIDIA driver - an NVIDIA card is needed.")).color(muted()));
        } else {
            ui.label(
                RichText::new(tr(
                    "Wersję DLSS używaną przez grę pokazuje już samo OSD. Wskaźnik sterownika dodaje ustawienie wstępne i rozdzielczość renderowania - rysuje go sterownik w rogu ekranu gry. Gra może odczytywać to ustawienie tylko przy uruchomieniu - wtedy zmiana jest widoczna po ponownym uruchomieniu gry. Zmiana wymaga uprawnień administratora.",
                    "The OSD itself already shows the DLSS version the game uses. The driver's indicator adds the preset and the render resolution - the driver draws it in the corner of the game screen. A game may read this setting only at start - then a change shows after the game is restarted. Changing it needs administrator rights.",
                ))
                .small()
                .color(muted()),
            );
            // Rejestr czytany najwyżej raz na sekundę, nie w każdej klatce.
            let fresh = self.indicator.filter(|(at, _)| at.elapsed() < Duration::from_secs(1));
            let mut on = fresh.map(|(_, on)| on).unwrap_or_else(|| indicator::enabled(indicator::read()));
            if fresh.is_none() {
                self.indicator = Some((Instant::now(), on));
            }
            // W trybie demo nic nie trafia do systemu.
            if ui.add_enabled(!self.disabled, egui::Checkbox::new(&mut on, tr("Wskaźnik DLSS włączony", "DLSS indicator on"))).changed() {
                self.note = indicator::set(on).err();
                self.indicator = None;
            }
        }
        if let Some(n) = &self.note {
            ui.label(RichText::new(n).color(warn()));
        }
        // Zapis po puszczeniu suwaka, nie w każdej klatce przeciągania.
        self.dirty |= changed || *s != before;
        if self.dirty && !ui.input(|i| i.pointer.any_down()) {
            self.dirty = false;
            return true;
        }
        false
    }
}

#[cfg(windows)]
mod sys {
    use super::{Frame, Hotkey, Placed, Shared, Status};
    #[cfg(test)]
    use super::{Corner, Items, Layout};
    use std::sync::Mutex;

    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt: [i32; 2],
    }

    #[repr(C)]
    struct WndClass {
        size: u32,
        style: u32,
        proc_: unsafe extern "system" fn(isize, u32, usize, isize) -> isize,
        cls_extra: i32,
        wnd_extra: i32,
        instance: isize,
        icon: isize,
        cursor: isize,
        background: isize,
        menu: *const u16,
        class: *const u16,
        icon_small: isize,
    }

    #[repr(C)]
    #[derive(Default)]
    struct MonitorInfo {
        size: u32,
        monitor: [i32; 4],
        work: [i32; 4],
        flags: u32,
    }

    pub const WM_HOTKEY: u32 = 0x0312;
    const QS_ALLINPUT: u32 = 0x04FF;
    const PM_REMOVE: u32 = 1;
    const WS_POPUP: u32 = 0x8000_0000;
    // Warstwowe, przepuszcza kliknięcia, na wierzchu, bez przycisku na pasku
    // zadań, nigdy nie przejmuje aktywności.
    const EX_STYLE: u32 = 0x0008_0000 | 0x20 | 0x8 | 0x80 | 0x0800_0000;
    const LWA_ALPHA: u32 = 2;
    const HWND_TOPMOST: isize = -1;
    const SWP_NOACTIVATE: u32 = 0x10;
    const SWP_SHOWWINDOW: u32 = 0x40;
    const SW_HIDE: i32 = 0;
    const SRCCOPY: u32 = 0x00CC_0020;
    const LABEL: u32 = 0x0078_DC78;
    const VALUE: u32 = 0x00FF_FFFF;

    #[link(name = "user32")]
    extern "system" {
        fn RegisterHotKey(hwnd: isize, id: i32, modifiers: u32, vk: u32) -> i32;
        fn UnregisterHotKey(hwnd: isize, id: i32) -> i32;
        fn MsgWaitForMultipleObjects(count: u32, handles: *const isize, wait_all: i32, ms: u32, mask: u32) -> u32;
        fn PeekMessageW(msg: *mut Msg, hwnd: isize, min: u32, max: u32, remove: u32) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        #[allow(dead_code)]
        pub fn PostThreadMessageW(thread: u32, message: u32, wparam: usize, lparam: isize) -> i32;
        fn DefWindowProcW(hwnd: isize, message: u32, wparam: usize, lparam: isize) -> isize;
        fn RegisterClassExW(class: *const WndClass) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: isize,
            menu: isize,
            instance: isize,
            param: *const core::ffi::c_void,
        ) -> isize;
        fn SetLayeredWindowAttributes(hwnd: isize, key: u32, alpha: u8, flags: u32) -> i32;
        fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
        fn ShowWindow(hwnd: isize, show: i32) -> i32;
        fn GetDC(hwnd: isize) -> isize;
        fn ReleaseDC(hwnd: isize, dc: isize) -> i32;
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
        fn MonitorFromWindow(hwnd: isize, flags: u32) -> isize;
        fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(dc: isize) -> isize;
        fn CreateCompatibleBitmap(dc: isize, w: i32, h: i32) -> isize;
        fn SelectObject(dc: isize, object: isize) -> isize;
        fn DeleteObject(object: isize) -> i32;
        fn DeleteDC(dc: isize) -> i32;
        fn CreateFontW(
            height: i32,
            width: i32,
            escapement: i32,
            orientation: i32,
            weight: i32,
            italic: u32,
            underline: u32,
            strike: u32,
            charset: u32,
            out_precision: u32,
            clip_precision: u32,
            quality: u32,
            pitch: u32,
            face: *const u16,
        ) -> isize;
        fn SetTextColor(dc: isize, color: u32) -> u32;
        fn SetBkMode(dc: isize, mode: i32) -> i32;
        fn TextOutW(dc: isize, x: i32, y: i32, text: *const u16, len: i32) -> i32;
        fn GetTextExtentPoint32W(dc: isize, text: *const u16, len: i32, size: *mut [i32; 2]) -> i32;
        fn BitBlt(dc: isize, x: i32, y: i32, w: i32, h: i32, src: isize, sx: i32, sy: i32, op: u32) -> i32;
        fn PatBlt(dc: isize, x: i32, y: i32, w: i32, h: i32, op: u32) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
        fn GetModuleHandleW(name: *const u16) -> isize;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Czcionka nakładki o wysokości `size` pikseli (półgruba Segoe UI).
    unsafe fn font(size: i32) -> isize {
        CreateFontW(-size, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr())
    }

    /// Okno nakładki: tworzy je, ustawia w rogu ekranu i rysuje tekst.
    struct Window {
        hwnd: isize,
    }

    impl Window {
        unsafe fn create() -> Option<Self> {
            let class = wide("TuneCenterOsd");
            let instance = GetModuleHandleW(std::ptr::null());
            let wc = WndClass {
                size: size_of::<WndClass>() as u32,
                style: 0,
                proc_: DefWindowProcW,
                cls_extra: 0,
                wnd_extra: 0,
                instance,
                icon: 0,
                cursor: 0,
                background: 0,
                menu: std::ptr::null(),
                class: class.as_ptr(),
                icon_small: 0,
            };
            RegisterClassExW(&wc);
            let hwnd = CreateWindowExW(EX_STYLE, class.as_ptr(), class.as_ptr(), WS_POPUP, 0, 0, 10, 10, 0, 0, instance, std::ptr::null());
            if hwnd == 0 {
                return None;
            }
            SetLayeredWindowAttributes(hwnd, 0, 215, LWA_ALPHA);
            Some(Self { hwnd })
        }

        /// Ekran, na którym jest aktywne okno (gra).
        unsafe fn screen() -> (i32, i32, i32, i32) {
            let mut info = MonitorInfo { size: size_of::<MonitorInfo>() as u32, ..Default::default() };
            // 1 = najbliższy ekran głównemu, gdy okna nie ma.
            let monitor = MonitorFromWindow(GetForegroundWindow(), 1);
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return (0, 0, 1920, 1080);
            }
            (info.monitor[0], info.monitor[1], info.monitor[2], info.monitor[3])
        }

        unsafe fn show(&self, frame: &Frame) {
            let screen_dc = GetDC(0);
            let font = font(frame.size);
            let old_font = SelectObject(screen_dc, font);
            let measure = |text: &str| {
                let w: Vec<u16> = text.encode_utf16().collect();
                let mut size = [0i32; 2];
                GetTextExtentPoint32W(screen_dc, w.as_ptr(), w.len() as i32, &mut size);
                size[0]
            };
            let (texts, (w, h)): (Vec<Placed>, _) = super::place(&frame.groups, frame.layout, frame.size, &measure);
            SelectObject(screen_dc, old_font);
            ReleaseDC(0, screen_dc);

            let (x, y) = super::origin(frame.corner, Self::screen(), (w, h));
            SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);

            // Rysowanie w pamięci i jedno przeniesienie na okno - bez migotania.
            let dc = GetDC(self.hwnd);
            let mem = CreateCompatibleDC(dc);
            let bitmap = CreateCompatibleBitmap(dc, w, h);
            let old_bitmap = SelectObject(mem, bitmap);
            let old_font = SelectObject(mem, font);
            PatBlt(mem, 0, 0, w, h, 0x42); // BLACKNESS
            SetBkMode(mem, 1);
            for t in &texts {
                let text: Vec<u16> = t.text.encode_utf16().collect();
                SetTextColor(mem, if t.label { LABEL } else { VALUE });
                TextOutW(mem, t.x, t.y, text.as_ptr(), text.len() as i32);
            }
            BitBlt(dc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old_font);
            SelectObject(mem, old_bitmap);
            DeleteObject(bitmap);
            DeleteObject(font);
            DeleteDC(mem);
            ReleaseDC(self.hwnd, dc);
        }

        unsafe fn hide(&self) {
            ShowWindow(self.hwnd, SW_HIDE);
        }

        /// Odnawia pozycję "zawsze na wierzchu" bez rysowania.
        unsafe fn raise(&self) {
            // NOSIZE | NOMOVE | NOACTIVATE
            SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, 0x1 | 0x2 | SWP_NOACTIVATE);
        }
    }

    /// Okno identyczne z nakładką, pokazane na `secs` sekund z przykładowymi
    /// odczytami (do pomiaru wpływu OSD na wyświetlanie gry).
    #[cfg(test)]
    pub fn show_for(secs: u64) {
        // SAFETY: okno tworzy i używa tylko ten wątek.
        unsafe {
            let Some(window) = Window::create() else { return };
            let frame = Frame { visible: true, layout: Layout::default(), corner: Corner::default(), size: 18, groups: super::groups(&Items::default(), &super::sample()), pids: Vec::new() };
            let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
            window.show(&frame);
            while std::time::Instant::now() < end {
                let mut msg: Msg = std::mem::zeroed();
                while PeekMessageW(&mut msg, 0, 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
                window.raise();
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            window.hide();
        }
    }

    /// Czy aktywne okno należy do jednego z procesów gry (pusta lista - tak).
    unsafe fn game_in_front(pids: &[u32]) -> bool {
        if pids.is_empty() {
            return true;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        pids.contains(&pid)
    }

    /// Pętla wątku OSD: skróty klawiszowe i okno nakładki. Zmianę skrótu lub
    /// treści zauważa najpóźniej po ćwierć sekundy.
    pub fn run(shared: &Mutex<Shared>, repaint: &dyn Fn()) {
        let mut current: Option<Hotkey> = None;
        let mut registered = false;
        // SAFETY: funkcja bez argumentów; okno należy do tego wątku.
        let window = unsafe {
            if let Ok(mut s) = shared.lock() {
                s.thread = GetCurrentThreadId();
            }
            Window::create()
        };
        let mut visible = false;
        let mut drawn = Frame::default();
        loop {
            let (want, frame) = shared.lock().map(|s| (s.hotkey, s.frame.clone())).unwrap_or_default();
            if want != current {
                // SAFETY: skrót należy do tego wątku (hwnd = 0).
                unsafe {
                    if registered {
                        UnregisterHotKey(0, super::SHOW_ID);
                    }
                    registered = want.map(|h| RegisterHotKey(0, super::SHOW_ID, h.modifiers(), h.vk) != 0).unwrap_or(false);
                }
                current = want;
                if let Ok(mut s) = shared.lock() {
                    s.status = match (want, registered) {
                        (None, _) => Status::Off,
                        (Some(_), true) => Status::Active,
                        (Some(_), false) => Status::Taken,
                    };
                }
                repaint();
            }
            if let Some(w) = &window {
                // SAFETY: okno żyje do końca wątku.
                unsafe {
                    // Nakładka tylko nad grą: po przejściu do innego okna znika.
                    let wanted = frame.visible && game_in_front(&frame.pids);
                    if wanted && (!visible || frame != drawn) {
                        // Rysowanie tylko po zmianie treści.
                        w.show(&frame);
                        drawn = frame.clone();
                    } else if wanted {
                        w.raise();
                    } else if visible {
                        w.hide();
                    }
                    visible = wanted;
                }
            }
            if frame.visible {
                // Program w zasobniku budzi się po świeże odczyty.
                repaint();
            }
            // Przy nakładce dwa obiegi na sekundę (tak często zmieniają się
            // odczyty), bez niej jeden.
            let wait = if frame.visible { 500 } else { 1000 };
            // SAFETY: struktura komunikatu żyje przez całe wywołanie.
            unsafe {
                MsgWaitForMultipleObjects(0, std::ptr::null(), 0, wait, QS_ALLINPUT);
                let mut msg: Msg = std::mem::zeroed();
                while PeekMessageW(&mut msg, 0, 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_HOTKEY && msg.hwnd == 0 {
                        if msg.wparam == super::SHOW_ID as usize {
                            if let Ok(mut s) = shared.lock() {
                                s.toggled = true;
                            }
                        }
                        repaint();
                    } else {
                        DispatchMessageW(&msg);
                    }
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use super::Shared;
    use std::sync::Mutex;
    pub fn run(_: &Mutex<Shared>, _: &dyn Fn()) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_text() {
        assert_eq!(Hotkey { ctrl: true, alt: false, shift: true, vk: 0x79 }.text(), "Ctrl + Shift + F10");
        assert_eq!(Hotkey { ctrl: false, alt: true, shift: false, vk: 0x44 }.text(), "Alt + D");
        assert_eq!(Hotkey { vk: 0x2D, ..Default::default() }.text(), "Insert");
    }

    #[test]
    fn hotkey_usable() {
        // Sama litera lub cyfra zabrałaby klawisz przy pisaniu.
        assert!(!Hotkey { vk: 0x44, ..Default::default() }.usable());
        assert!(!Hotkey { shift: true, vk: 0x31, ..Default::default() }.usable());
        assert!(Hotkey { ctrl: true, vk: 0x44, ..Default::default() }.usable());
        assert!(Hotkey { vk: 0x79, ..Default::default() }.usable());
        assert!(Hotkey { vk: 0x2D, ..Default::default() }.usable());
        // Nieznany klawisz.
        assert!(!Hotkey { ctrl: true, vk: 0x01, ..Default::default() }.usable());
    }

    #[test]
    fn hotkey_modifiers() {
        assert_eq!(Hotkey { ctrl: true, alt: true, shift: false, vk: 0x79 }.modifiers(), 0x4000 | 1 | 2);
        assert_eq!(Hotkey { vk: 0x79, ..Default::default() }.modifiers(), 0x4000);
    }

    #[test]
    fn keys_from_window() {
        assert_eq!(vk_of(egui::Key::A), Some(0x41));
        assert_eq!(vk_of(egui::Key::Num7), Some(0x37));
        assert_eq!(vk_of(egui::Key::F10), Some(0x79));
        assert_eq!(vk_of(egui::Key::Insert), Some(0x2D));
        assert_eq!(vk_of(egui::Key::Space), None);
        // Każdy przyjmowany klawisz ma nazwę.
        for key in [egui::Key::Z, egui::Key::Num0, egui::Key::F12, egui::Key::PageDown, egui::Key::Home] {
            assert!(key_name(vk_of(key).unwrap()).is_some());
        }
    }

    #[test]
    fn settings_file() {
        // Stary plik bez sekcji OSD i plik z częścią pól.
        assert_eq!(serde_json::from_str::<Settings>("{}").unwrap(), Settings::default());
        let s: Settings = serde_json::from_str(r#"{"enabled":true,"layout":"Bar","items":{"dlss":false},"hotkey_show":{"vk":121}}"#).unwrap();
        assert!(s.enabled && s.layout == Layout::Bar && !s.items.dlss && s.items.fps && s.size == 18);
        assert_eq!(s.hotkey_show, Some(Hotkey { vk: 0x79, ..Default::default() }));
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), s);
        // Skrót wskaźnika DLSS z 0.58 i wcześniejszych jest pomijany.
        let old: Settings =
            serde_json::from_str(r#"{"enabled":true,"hotkey_show":{"vk":113},"hotkey_dlss":{"vk":113}}"#).unwrap();
        assert_eq!(old.hotkey_show, Some(Hotkey { vk: 113, ..Default::default() }));
        assert!(!serde_json::to_string(&old).unwrap().contains("hotkey_dlss"));
    }

    #[test]
    fn dlss_in_use() {
        use upscalers::Kind;
        assert_eq!(dlss_kind(r"D:\Games\X\nvngx_dlss.dll"), Some(Kind::Dlss));
        assert_eq!(dlss_kind(r"D:\Games\X\NVNGX_DLSSG.DLL"), Some(Kind::DlssFg));
        assert_eq!(dlss_kind(r"D:\Games\X\nvngx_dlssd.dll"), Some(Kind::DlssRr));
        // Kopie pobrane przez sterownik (podmiana DLSS w aplikacji NVIDIA).
        let driver = r"C:\ProgramData\NVIDIA\NGX\models\dlss\versions\20316673\files\160_E658700.bin";
        assert_eq!(dlss_kind(driver), Some(Kind::Dlss));
        assert_eq!(dlss_kind(r"C:\ProgramData\NVIDIA\NGX\models\dlssg\versions\1\files\a.bin"), Some(Kind::DlssFg));
        assert_eq!(dlss_kind(r"C:\ProgramData\NVIDIA\NGX\models\dlss_override\versions\1\files\a.bin"), Some(Kind::Dlss));
        assert_eq!(dlss_kind(r"C:\ProgramData\NVIDIA\NGX\models\sl_deepdvc_0\versions\1\files\a.bin"), None);
        assert_eq!(dlss_kind(r"C:\Windows\System32\nvngx.dll"), None);
        assert_eq!(dlss_kind(r"D:\Games\X\libxess.dll"), None);

        let modules: Vec<String> = [
            r"D:\Games\X\game.exe",
            r"D:\Games\X\nvngx_dlss.dll",
            driver,
            r"D:\Games\X\nvngx_dlssg.dll",
            r"D:\Games\X\nvngx_dlssd.dll",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        // Dwie biblioteki DLSS (gry i sterownika): pokazywana nowsza; RR bez wersji.
        let version = |m: &str| -> Option<[u16; 4]> {
            if m.ends_with("nvngx_dlss.dll") {
                Some([3, 7, 10, 0])
            } else if m.ends_with(".bin") {
                Some([310, 4, 0, 0])
            } else if m.ends_with("nvngx_dlssg.dll") {
                Some([310, 2, 1, 0])
            } else {
                None
            }
        };
        let values = dlss_values(&modules, &version);
        // Na nakładce generacja ("DLSS 4", "FG 4"), wersja pliku jako szczegół.
        let shown: Vec<&str> = values.iter().map(|v| v.shown.as_str()).collect();
        let files: Vec<&str> = values.iter().map(|v| v.file.as_str()).collect();
        assert_eq!(shown[..2], ["4", "FG 4"]);
        assert_eq!(files[..2], ["310.4.0", "310.2.1"]);
        // Bez wersji w pliku: "RR jest" / "RR on" (zależnie od języka).
        assert!(values.len() == 3 && values[2].shown.starts_with("RR "));
        // DLSS 4.5 i DLSS 5 Neural Rendering; wersja spoza tabeli - numer pliku.
        let newer = [r"D:\Adanos\nvngx_dlss.dll".to_owned(), r"D:\Adanos\nvngx_dlssnr.dll".to_owned()];
        let v = dlss_values(&newer, &|m: &str| Some(if m.ends_with("nr.dll") { [310, 9, 16, 0] } else { [310, 5, 0, 0] }));
        assert_eq!(v, [Dlss { shown: "4.5".into(), file: "310.5.0".into() }, Dlss { shown: "NR 5".into(), file: "310.9.16".into() }]);
        assert_eq!(Dlss::new(Kind::Dlss, "", Some([320, 1, 0, 0])).shown, "320.1.0");
        assert_eq!(dlss_kind(r"C:\ProgramData\NVIDIA\NGX\models\dlssnr\versions\1\files\a.bin"), Some(Kind::DlssNr));
        // Gra bez wczytanego DLSS - pusto, więc nakładka nie ma wiersza DLSS.
        assert!(dlss_values(&modules[..1], &version).is_empty());
    }

    /// DLSS używany przez działające gry z listy zainstalowanych (tylko
    /// odczyt listy bibliotek): `cargo test osd_dlss_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn osd_dlss_live() {
        let games = crate::shaders::games::find_all();
        for (pid, path) in crate::game_watch::process_list() {
            let lower = path.to_lowercase();
            let Some(g) = games.iter().find(|g| lower.starts_with(&g.dir.to_string_lossy().to_lowercase())) else { continue };
            let mut versions = std::collections::HashMap::new();
            let mut folder = None;
            let values = dlss_now(&[pid], &g.dir, &mut versions, &mut folder);
            eprintln!("{pid} {path}: modules readable: {}, DLSS {values:?}", folder.is_none());
        }
        // Gra spoza sklepów w oknie na pierwszym planie.
        let processes = crate::game_watch::process_list();
        if let Some(o) = other_game(&processes, &mut None, &mut std::collections::HashMap::new()) {
            let (mut versions, mut folder) = (std::collections::HashMap::new(), None);
            let values = dlss_now(&[o.pid], &o.dir, &mut versions, &mut folder);
            eprintln!("outside stores: {o:?}, DLSS {values:?} = {}", dlss_text(&values.0));
        }
    }

    fn data() -> Data {
        Data {
            fps: Some(143.4),
            low: Some(111.6),
            hitches: Some(3),
            gpu_usage: Some(97),
            gpu_temp: Some(64.2),
            gpu_hotspot: Some(71.4),
            gpu_mem_mb: Some(7372),
            cpu_temp: Some(71.0),
            dlss: vec![Dlss::new(upscalers::Kind::Dlss, "", Some([310, 4, 0, 0])), Dlss::new(upscalers::Kind::DlssFg, "FG ", Some([310, 4, 0, 0]))],
            reflex: Reflex::FrameWarp,
            reflex_lib: Some("SL 2.14.1".to_owned()),
        }
    }

    /// Drugi ekran przy wyłączonej nakładce: czy odczyt Reflex gry dociera do `live`
    /// (administrator; gra musi już działać na pierwszym planie albo być na liście gier).
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn osd_remote_reflex_live() {
        let mut s = Settings::default();
        assert!(!s.enabled);
        let mut osd = Osd::start(Some(s), || {});
        osd.set_remote(true);
        let meter = crate::fps::Meter::default();
        for i in 0..50 {
            std::thread::sleep(Duration::from_millis(600));
            osd.tick(&mut s, &meter, Sensors::default(), true);
            if i % 7 == 6 {
                match osd.live() {
                    Some((name, d)) => eprintln!("live: {name} | FPS {:?} | Reflex {:?}", d.fps, reflex_values(d.reflex, d.reflex_lib.as_deref())),
                    None => eprintln!("live: brak gry"),
                }
            }
        }
    }

    /// Reflex działającej gry: `TC_REFLEX_EXE=nazwa cargo test osd_reflex_live -- --ignored --nocapture`
    /// (administrator; gra musi już działać).
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn osd_reflex_live() {
        let want = std::env::var("TC_REFLEX_EXE").unwrap_or_default().to_lowercase();
        let pids: Vec<u32> = crate::game_watch::process_list().into_iter().filter(|(_, p)| !want.is_empty() && p.to_lowercase().contains(&want)).map(|(pid, _)| pid).collect();
        eprintln!("procesy: {pids:?}");
        let mut versions = std::collections::HashMap::new();
        let mut folder = None;
        let (dlss, lib) = dlss_now(&pids, std::path::Path::new("."), &mut versions, &mut folder);
        eprintln!("DLSS {dlss:?}, biblioteka Reflex {lib:?}");
        let trace = crate::fps::Trace::start_light(true).expect("trace");
        let mut osd = Osd::start(None, || {});
        let cpu_ms = || {
            use windows::Win32::Foundation::FILETIME;
            use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
            let (mut a, mut b, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            // SAFETY: wskaźniki na zmienne lokalne.
            unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u) }.ok();
            let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 10_000.0;
            t(k) + t(u)
        };
        let cpu_start = cpu_ms();
        for i in 0..12 {
            std::thread::sleep(Duration::from_secs(1));
            let counts = trace.collector.lock().ok().map(|c| crate::fps::reflex_of(&c, &pids));
            let state = osd.reflex_now(&pids, counts);
            eprintln!("{i}: znaczniki {counts:?} -> {state:?} {:?}", reflex_values(state, lib.as_deref()));
        }
        eprintln!("procesor przez 12 s: {:.0} ms", cpu_ms() - cpu_start);
    }

    #[test]
    fn reflex_from_markers() {
        // Pomiar nie czyta znaczników albo dopiero ruszył: brak odczytu.
        assert_eq!(reflex_state(None, None, None), Reflex::Unknown);
        assert_eq!(reflex_state(None, None, Some(2.0)), Reflex::Unknown);
        // 5 s odczytu bez znacznika: gra nie ma Reflex.
        assert_eq!(reflex_state(None, None, Some(6.0)), Reflex::Absent);
        // Świeże znaczniki: Reflex; świeże znaczniki Frame Warp: Reflex 2.
        assert_eq!(reflex_state(Some(0.4), None, Some(1.0)), Reflex::Present);
        assert_eq!(reflex_state(Some(0.1), Some(0.2), Some(30.0)), Reflex::FrameWarp);
        // Frame Warp wyłączony w grze: po 3 s wraca zwykły Reflex.
        assert_eq!(reflex_state(Some(0.1), Some(8.0), Some(30.0)), Reflex::Present);
        // Znaczniki ustały (menu, gra zamknęła Reflex): brak.
        assert_eq!(reflex_state(Some(9.0), Some(20.0), Some(60.0)), Reflex::Absent);
    }

    #[test]
    fn reflex_text_and_library() {
        assert_eq!(reflex_values(Reflex::Unknown, Some("SL 2.14.1")), vec!["--"]);
        assert_eq!(reflex_values(Reflex::Present, None), vec!["1"]);
        assert_eq!(reflex_values(Reflex::FrameWarp, Some("SL 2.14.1")), vec!["2 Frame Warp", "SL 2.14.1"]);
        assert_eq!(reflex_values(Reflex::Absent, Some("SL 2.14.1")).len(), 1);
        let modules = vec![r"D:\Gra\Engine\sl.interposer.dll".to_owned(), r"D:\Gra\Engine\SL.Reflex.dll".to_owned(), r"D:\Gra\Engine\sl.pcl.dll".to_owned()];
        let version = |m: &str| if m.to_lowercase().ends_with("sl.reflex.dll") { Some([2, 7, 30, 0]) } else { Some([2, 14, 1, 0]) };
        assert_eq!(reflex_lib(&modules, &version), Some("SL 2.7.30".to_owned()));
        assert_eq!(reflex_lib(&modules[2..], &version), Some("SL 2.14.1".to_owned()));
        assert_eq!(reflex_lib(&modules[..1], &version), None);
        assert!(is_reflex_lib("C:/x/sl.pcl.dll") && !is_reflex_lib("C:/x/nvngx_dlss.dll"));
        // Kopia pobrana przez sterownik: rozpoznana po folderze, nowsza wygrywa z plikiem gry.
        let ota = r"C:\ProgramData\NVIDIA\NGX\models\sl_reflex_0\versions\134672\files\1B0_E658703.dll".to_owned();
        assert_eq!(reflex_lib_kind(&ota), Some(0));
        assert_eq!(reflex_lib_kind(r"C:\ProgramData\NVIDIA\NGX\models\sl_pcl_0\versions\1\files\a.dll"), Some(1));
        assert_eq!(reflex_lib_kind(r"C:\ProgramData\NVIDIA\NGX\models\sl_dlss_g_0\versions\1\files\a.dll"), None);
        let both = vec![modules[1].clone(), ota.clone()];
        let v = |m: &str| if m == ota { Some([2, 14, 16, 0]) } else { Some([2, 7, 3, 0]) };
        assert_eq!(reflex_lib(&both, &v), Some("SL 2.14.16".to_owned()));
    }

    #[test]
    fn group_order_and_text() {
        let g = groups(&Items::default(), &data());
        let flat: Vec<(String, String)> = g.iter().map(|g| (g.label.clone(), g.values.join("|"))).collect();
        assert_eq!(flat[0], ("FPS".into(), "143".into()));
        assert_eq!(flat[1], ("1% LOW".into(), "112".into()));
        assert_eq!(flat[2].1, "3");
        assert_eq!(flat[3], ("GPU".into(), "97 %|64 °C|7.2 GB".into()));
        assert_eq!(flat[4], ("CPU".into(), "71 °C".into()));
        assert_eq!(flat[5], ("DLSS".into(), "4|FG 4".into()));
        assert_eq!(flat[6], ("REFLEX".into(), "2 Frame Warp|SL 2.14.1".into()));
    }

    #[test]
    fn hotspot_only_when_chosen() {
        let on = Items { gpu_hotspot: true, ..Items::default() };
        let gpu = |items: &Items, d: &Data| groups(items, d).into_iter().find(|g| g.label == "GPU").map(|g| g.values.join("|"));
        assert_eq!(gpu(&on, &data()), Some("97 %|64 °C|HS 71 °C|7.2 GB".into()));
        assert_eq!(gpu(&on, &Data { gpu_hotspot: None, ..data() }), Some("97 %|64 °C|--|7.2 GB".into()));
    }

    #[test]
    fn groups_follow_choices_and_missing_data() {
        // Wyłączone pozycje znikają; grupa GPU bez pozycji też.
        let items = Items { low: false, hitches: false, gpu_usage: false, gpu_temp: false, gpu_mem: false, ..Items::default() };
        let labels: Vec<String> = groups(&items, &data()).into_iter().map(|g| g.label).collect();
        assert_eq!(labels, vec!["FPS", "CPU", "DLSS", "REFLEX"]);
        // Brak odczytu to "--"; gra bez DLSS nie ma wiersza DLSS.
        let g = groups(&Items::default(), &Data::default());
        assert!(g.iter().all(|g| g.label != "DLSS"));
        // Reflex bez odczytu to "--"; wyłączony w ustawieniach znika.
        assert_eq!(g.last().map(|g| (g.label.as_str(), g.values.clone())), Some(("REFLEX", vec!["--".to_owned()])));
        assert!(groups(&Items { reflex: false, ..Items::default() }, &data()).iter().all(|g| g.label != "REFLEX"));
        assert_eq!(g[0].values, vec!["--"]);
        assert_eq!(g[3].values, vec!["--", "--", "--"]);
    }

    #[test]
    fn placement() {
        let g = groups(&Items::default(), &data());
        // Każdy znak ma 10 pikseli szerokości.
        let measure = |t: &str| t.chars().count() as i32 * 10;
        let (texts, (w, h)) = place(&g, Layout::Column, 20, &measure);
        // Siedem wierszy, nazwy w jednej kolumnie, wartości w drugiej.
        assert_eq!(texts.len(), 14);
        assert_eq!(h, 20 + 7 * 25);
        let labels: Vec<&Placed> = texts.iter().filter(|t| t.label).collect();
        let values: Vec<&Placed> = texts.iter().filter(|t| !t.label).collect();
        assert!(labels.iter().all(|t| t.x == 10));
        assert!(values.iter().all(|t| t.x == values[0].x) && values[0].x > 10 + 60);
        assert!(texts.iter().all(|t| t.x + measure(&t.text) <= w - 10 && t.y + 20 <= h));
        assert!(labels.windows(2).all(|p| p[1].y - p[0].y == 25));

        // Pasek: jeden wiersz, teksty po kolei bez nakładania.
        let (bar, (bw, bh)) = place(&g, Layout::Bar, 20, &measure);
        assert!(bar.iter().all(|t| t.y == bar[0].y) && bh < 2 * 25);
        assert!(bar.windows(2).all(|p| p[1].x >= p[0].x + measure(&p[0].text)));
        let last = bar.last().unwrap();
        assert_eq!(bw, last.x + measure(&last.text) + 10);
        // Pusta nakładka nie ma ujemnych wymiarów.
        let (_, (ew, eh)) = place(&[], Layout::Bar, 20, &measure);
        assert!(ew > 0 && eh > 0);
    }

    #[test]
    fn corners() {
        let screen = (0, 0, 2560, 1440);
        assert_eq!(origin(Corner::TopLeft, screen, (300, 100)), (16, 16));
        assert_eq!(origin(Corner::TopRight, screen, (300, 100)), (2560 - 16 - 300, 16));
        assert_eq!(origin(Corner::BottomLeft, screen, (300, 100)), (16, 1440 - 16 - 100));
        assert_eq!(origin(Corner::BottomRight, screen, (300, 100)), (2244, 1324));
        // Drugi ekran po lewej stronie głównego.
        assert_eq!(origin(Corner::TopLeft, (-1920, 0, 0, 1080), (300, 100)), (-1904, 16));
    }

    /// Nakładka z przykładowymi danymi przez około sekundę: okno stoi w
    /// wybranym rogu ekranu i ma narysowany tekst w obu kolorach. Okno nie
    /// przejmuje aktywności i nie dostaje żadnych klawiszy ani kliknięć:
    /// `cargo test osd_window_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn osd_window_live() {
        #[link(name = "user32")]
        extern "system" {
            fn FindWindowW(class: *const u16, title: *const u16) -> isize;
            fn GetWindowRect(hwnd: isize, rect: *mut [i32; 4]) -> i32;
            fn IsWindowVisible(hwnd: isize) -> i32;
            fn GetDC(hwnd: isize) -> isize;
            fn ReleaseDC(hwnd: isize, dc: isize) -> i32;
            fn GetForegroundWindow() -> isize;
            fn GetSystemMetrics(index: i32) -> i32;
        }
        #[link(name = "gdi32")]
        extern "system" {
            fn GetPixel(dc: isize, x: i32, y: i32) -> u32;
        }
        let class: Vec<u16> = "TuneCenterOsd".encode_utf16().chain(std::iter::once(0)).collect();
        let osd = Osd::start(Some(Settings::default()), || {});
        for (layout, corner) in [(Layout::Column, Corner::TopRight), (Layout::Bar, Corner::BottomLeft)] {
            let active = unsafe { GetForegroundWindow() };
            osd.shared.lock().unwrap().frame = Frame { visible: true, layout, corner, size: 18, groups: groups(&Items::default(), &sample()), pids: Vec::new() };
            std::thread::sleep(Duration::from_millis(700));
            let (rect, visible, white, green, black) = unsafe {
                let hwnd = FindWindowW(class.as_ptr(), std::ptr::null());
                assert!(hwnd != 0, "no overlay window");
                let mut rect = [0i32; 4];
                GetWindowRect(hwnd, &mut rect);
                let dc = GetDC(hwnd);
                let (mut white, mut green, mut black) = (0, 0, 0);
                let (w, h) = ((rect[2] - rect[0]) as u32, (rect[3] - rect[1]) as u32);
                let mut picture = image::RgbImage::new(w, h);
                for y in 0..rect[3] - rect[1] {
                    for x in 0..rect[2] - rect[0] {
                        let p = GetPixel(dc, x, y);
                        picture.put_pixel(x as u32, y as u32, image::Rgb([p as u8, (p >> 8) as u8, (p >> 16) as u8]));
                        match p {
                            0x00FF_FFFF => white += 1,
                            0x0078_DC78 => green += 1,
                            0 => black += 1,
                            _ => {}
                        }
                    }
                }
                ReleaseDC(hwnd, dc);
                // Obraz nakładki do obejrzenia, gdy podano folder w OSD_PNG.
                if let Ok(dir) = std::env::var("OSD_PNG") {
                    picture.save(std::path::Path::new(&dir).join(format!("osd-{layout:?}.png"))).unwrap();
                }
                (rect, IsWindowVisible(hwnd) != 0, white, green, black)
            };
            let (sw, sh) = unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) };
            eprintln!("{layout:?} {corner:?}: rect {rect:?} on {sw}x{sh}, visible {visible}, pixels white {white} green {green} black {black}");
            assert!(visible && white > 50 && green > 50 && black > white);
            // Aktywne okno się nie zmieniło.
            assert_eq!(unsafe { GetForegroundWindow() }, active);
        }
        osd.shared.lock().unwrap().frame = Frame::default();
        std::thread::sleep(Duration::from_millis(500));
        assert!(unsafe { IsWindowVisible(FindWindowW(class.as_ptr(), std::ptr::null())) } == 0, "not hidden");
    }

    /// Rejestracja skrótu w systemie i reakcja wątku na jego komunikat, bez
    /// wysyłania klawiszy i bez pokazywania okna:
    /// `cargo test osd_hotkey_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn osd_hotkey_live() {
        let wait = |osd: &Osd, done: &dyn Fn(&Shared) -> bool| {
            for _ in 0..40 {
                if done(&osd.shared.lock().unwrap()) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            false
        };
        let show = Hotkey { ctrl: true, alt: true, shift: true, vk: 0x86 };
        let settings = Settings { hotkey_show: Some(show), ..Default::default() };
        let first = Osd::start(Some(settings), || {});
        assert!(wait(&first, &|s| s.status == Status::Active), "not registered");
        // Ten sam skrót drugi raz: system odmawia.
        let second = Osd::start(Some(settings), || {});
        assert!(wait(&second, &|s| s.status == Status::Taken), "second registration");

        let thread = first.shared.lock().unwrap().thread;
        assert!(unsafe { sys::PostThreadMessageW(thread, sys::WM_HOTKEY, SHOW_ID as usize, 0) } != 0);
        assert!(wait(&first, &|s| s.toggled), "show shortcut");
    }
}

/// Okno identyczne z nakładką na `secs` sekund (test wpływu OSD na grę).
#[cfg(all(test, windows))]
pub fn show_for_test(secs: u64) {
    sys::show_for(secs)
}
