//! Rozpoznanie gry: silnik, wersja, API grafiki, anty-cheat i pliki
//! shaderów, które da się skompilować z góry. Tylko odczyt plików gry.

use std::path::{Path, PathBuf};

/// Nazwa silnika Adanos (Gothic 3).
pub const ADANOS: &str = "Adanos Engine";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Unreal,
    Unity,
    Dagor,
    Source2,
    RedEngine3,
    /// Silnik obsługiwany przez czytnik z `readers` (nazwa do wyświetlenia).
    Known(&'static str),
    /// Silnik rozpoznany tylko z nazwy - bez czytnika shaderów.
    Named(&'static str),
    Unknown,
}

impl Engine {
    pub fn name(self) -> &'static str {
        match self {
            Engine::Unreal => "Unreal Engine",
            Engine::Unity => "Unity",
            Engine::Dagor => "Dagor Engine",
            Engine::Source2 => "Source 2",
            Engine::RedEngine3 => "REDengine 3",
            Engine::Known(name) => name,
            Engine::Named(name) => name,
            Engine::Unknown => crate::i18n::tr("nieznany", "unknown"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderKind {
    /// Zrzut shaderów Dagora dla DirectX 11.
    DagorDx11,
    /// Zrzut shaderów Dagora dla DirectX 12.
    DagorDx12,
    /// Zrzut shaderów Dagora dla Vulkana (SPIR-V).
    DagorVulkan,
    /// Pliki serializowane / paczki Unity (obiekty Shader w środku).
    UnityAssets,
    /// Archiwum shaderów Unreal (*.ushaderbytecode) albo kontenery IoStore/pak.
    UnrealArchive,
    /// Paczka VPK z shaderami Source 2 (`shaders_pc_dir.vpk`).
    Source2Vpk,
    /// Plik gry z jawnymi kontenerami DXBC (silnik nierozpoznany).
    LooseDxbc,
    /// Plik gry z kontenerami DirectX 12 z wbudowaną root signature.
    CarvedDx12,
    /// Pamięć shaderów REDengine 3 (DirectX 12).
    Red3Cache,
    /// Plik z shaderami odczytywany przez czytnik silnika (`readers`).
    ReaderFile,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShaderFile {
    pub path: PathBuf,
    pub kind: ShaderKind,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub engine: Engine,
    pub version: Option<String>,
    /// API grafiki, jeśli da się je ustalić (np. "DirectX 12").
    pub api: Option<String>,
    pub anti_cheat: Vec<&'static str>,
    pub shaders: Vec<ShaderFile>,
    /// Recorder SCSKiller (d3d12.dll + scskiller.cfg) w folderze gry.
    pub scskiller_recorder: bool,
    /// Unreal: paczki szyfrowane, a żaden zapisany klucz AES ich nie otwiera
    /// (shaderów nie da się odczytać).
    pub encrypted: bool,
    /// Unreal: gra szyfruje paczki AES (z kluczem albo bez).
    pub aes: bool,
    /// Unreal 5: gra ma pamięć potoków DirectX 12 (`*.upipelinecache`).
    pub ue_pso_cache: bool,
    /// Unreal DX12 bez pamięci potoków: biblioteki SM6 i znana wersja silnika
    /// (`ue_maps`).
    pub ue_maps: bool,
    /// Czytnik silnika (`readers::KINDS`), który rozpoznał grę.
    pub reader: Option<&'static str>,
    /// Plik .exe gry według czytnika.
    pub reader_exe: Option<String>,
}

impl Info {
    pub fn shader_bytes(&self) -> u64 {
        self.shaders.iter().map(|s| s.bytes).sum()
    }
}

/// Najmniej shaderów DirectX 12 z root signature w próbce, żeby uznać, że gra
/// tak trzyma shadery (pojedyncze shadery narzędzi i bibliotek się nie liczą).
const CARVED_MIN: usize = 32;

/// Pliki i katalogi do `depth` poziomów w głąb (bez wchodzenia głębiej).
fn walk(root: &Path, depth: usize, out: &mut Vec<(PathBuf, bool, u64)>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let path = entry.path();
        out.push((path.clone(), meta.is_dir(), meta.len()));
        if meta.is_dir() && depth > 0 {
            walk(&path, depth - 1, out);
        }
    }
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Sam silnik gry z folderu `dir` - po nazwach plików i nagłówkach, bez spisu
/// shaderów (pomiar FPS pyta o to w trakcie gry). Kolejność jak w [`inspect`].
pub fn quick(dir: &Path) -> Option<&'static str> {
    if super::red3::detect(dir) {
        return Some(Engine::RedEngine3.name());
    }
    if let Some((_, d)) = super::readers::detect(dir) {
        return Some(d.engine);
    }
    let mut entries = Vec::new();
    walk(dir, 3, &mut entries);
    let any = |test: &dyn Fn(&Path, &str) -> bool| entries.iter().any(|(p, is_dir, _)| !is_dir && test(p, &name_of(p)));
    if any(&|_, n| n.ends_with(".shdump.bin")) {
        return Some(Engine::Dagor.name());
    }
    if dir.join("game").join("bin").join("win64").is_dir() && any(&|_, n| n.starts_with("shaders") && n.ends_with("_dir.vpk")) {
        return Some(Engine::Source2.name());
    }
    // Unreal przed Unity: gra Unreal może mieć w podfolderze UnityPlayer.dll
    // (dodatek, program uruchamiający) - folder Engine i paczki rozstrzygają.
    if unreal_layout(dir, &entries) {
        return Some(Engine::Unreal.name());
    }
    if any(&|_, n| n == "unityplayer.dll") {
        return Some(Engine::Unity.name());
    }
    None
}

/// Paczka Unreal: `.ushaderbytecode` albo `.utoc`/`.pak` w folderze `Paks`.
fn is_unreal_pak(p: &Path, n: &str) -> bool {
    n.ends_with(".ushaderbytecode") || (n.ends_with(".utoc") || n.ends_with(".pak")) && p.parent().is_some_and(|parent| name_of(parent) == "paks")
}

/// Układ gry Unreal: folder `Engine` w folderze gry i paczki Unreal.
fn unreal_layout(dir: &Path, entries: &[(PathBuf, bool, u64)]) -> bool {
    dir.join("Engine").is_dir() && entries.iter().any(|(p, is_dir, _)| !is_dir && is_unreal_pak(p, &name_of(p)))
}

/// Silnik gry, której plik .exe to `exe`: folder gry z listy (`game_dir`)
/// albo - dla gry spoza listy - folder pliku i najwyżej trzy foldery nad nim
/// (Unreal trzyma plik w `<gra>\Binaries\Win64`). Foldery zbiorcze sklepów
/// i dysk nie są przeglądane.
pub fn quick_for_exe(exe: &Path, game_dir: Option<&Path>) -> Option<&'static str> {
    if let Some(found) = game_dir.and_then(quick) {
        return Some(found);
    }
    root_for_exe(exe).and_then(|dir| quick(&dir))
}

/// Folder gry pliku `exe`: folder pliku albo do trzech folderów nad nim, w
/// którym rozpoznany jest silnik (Unreal: `<gra>\Binaries\Win64\gra.exe`).
/// Foldery zbiorcze sklepów i dysk nie są brane pod uwagę.
pub fn root_for_exe(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .skip(1)
        .take(4)
        .take_while(|dir| {
            let shared = matches!(
                name_of(dir).as_str(),
                "" | "common" | "steamapps" | "games" | "program files" | "program files (x86)" | "windows" | "system32" | "users"
            );
            !shared && dir.parent().is_some()
        })
        .find(|dir| quick(dir).is_some())
        .map(Path::to_path_buf)
}

pub fn inspect(dir: &Path) -> Info {
    let mut entries = Vec::new();
    walk(dir, 3, &mut entries);

    let mut info = Info {
        engine: Engine::Unknown,
        version: None,
        api: None,
        anti_cheat: Vec::new(),
        shaders: Vec::new(),
        scskiller_recorder: dir.join("scskiller.cfg").is_file(),
        encrypted: false,
        aes: false,
        ue_pso_cache: false,
        ue_maps: false,
        reader: None,
        reader_exe: None,
    };

    // Anty-cheat: tylko po nazwach plików i katalogów.
    for (path, _, _) in &entries {
        let n = name_of(path);
        let ac = if n.contains("easyanticheat") {
            Some("EasyAntiCheat")
        } else if n == "battleye" || n.ends_with("_be.exe") {
            Some("BattlEye")
        } else if n.starts_with("vgk") || n.contains("vanguard") {
            Some("Vanguard")
        } else if n.contains("xigncode") {
            Some("XIGNCODE3")
        } else {
            None
        };
        if let Some(ac) = ac {
            if !info.anti_cheat.contains(&ac) {
                info.anti_cheat.push(ac);
            }
        }
    }

    // Adanos Engine (Gothic 3): natywny silnik DirectX 12. Shadery kompiluje
    // sam (DXC) i trzyma w swoich folderach `shader-cache` i
    // `%LOCALAPPDATA%\Adanos\ShaderCache`; potoki DX12 tworzy przy wczytywaniu
    // świata, a root signature buduje w kodzie programu (nie ma jej w shaderach).
    if dir.join("adanos.exe").is_file() {
        info.engine = Engine::Named(ADANOS);
        info.version = crate::nvcp::upscalers::file_version(&dir.join("adanos.exe")).map(|v| format!("{}.{}.{}", v[0], v[1], v[2]));
        info.api = Some("DirectX 12".into());
        let local = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("Adanos").join("ShaderCache"));
        for cache in std::iter::once(dir.join("shader-cache")).chain(local) {
            let Ok(rd) = std::fs::read_dir(&cache) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("cso")) {
                    let bytes = e.metadata().map(|m| m.len()).unwrap_or(0);
                    info.shaders.push(ShaderFile { path: p, kind: ShaderKind::ReaderFile, bytes });
                }
            }
        }
        return info;
    }

    // Path of Exile 1 i 2: własny silnik Grinding Gear Games (paczki Bundles2
    // albo Content.ggpk). Shaderów z plików nie da się skompilować (DirectX 12
    // bez root signature, pamięć potoków gry pusta), a gra ma własny anty-cheat
    // GGG - Tune Center tylko nazywa silnik i niczego w grze nie zmienia.
    if let Some(poe2) = path_of_exile(dir, &entries) {
        info.engine = Engine::Named(crate::i18n::tr("silnik GGG (Path of Exile)", "GGG engine (Path of Exile)"));
        info.anti_cheat.push(crate::i18n::tr("GGG (własny)", "GGG (own)"));
        info.api = poe_api(poe2).map(str::to_owned);
        return info;
    }

    // REDengine 3: content\content0\shaderdx12_0.cache.
    if super::red3::detect(dir) {
        info.engine = Engine::RedEngine3;
        info.api = Some("DirectX 12".into());
        for path in [super::red3::materials_path(dir), super::red3::static_path(dir)] {
            if let Ok(m) = std::fs::metadata(&path) {
                info.shaders.push(ShaderFile { path, kind: ShaderKind::Red3Cache, bytes: m.len() });
            }
        }
        return info;
    }

    // Silniki z czytnikiem (RAGE, ForzaTech, Santa Monica, Northlight,
    // Luminous, Frostbite).
    if let Some((kind, d)) = super::readers::detect(dir) {
        info.engine = Engine::Known(d.engine);
        info.version = d.version;
        info.api = Some(d.api.into());
        info.reader = Some(kind);
        info.reader_exe = d.exe;
        for (path, bytes) in d.files {
            info.shaders.push(ShaderFile { path, kind: ShaderKind::ReaderFile, bytes });
        }
        return info;
    }

    // Dagor: compiledShaders\*.shdump.bin.
    for (path, is_dir, len) in &entries {
        let n = name_of(path);
        if !is_dir && n.ends_with(".shdump.bin") {
            let kind = if n.contains("spirv") {
                ShaderKind::DagorVulkan
            } else if n.contains("dx12") {
                ShaderKind::DagorDx12
            } else {
                ShaderKind::DagorDx11
            };
            info.shaders.push(ShaderFile {
                path: path.clone(),
                kind,
                bytes: *len,
            });
        }
    }
    if !info.shaders.is_empty() {
        info.engine = Engine::Dagor;
        info.api = dagor_api(dir);
        return info;
    }

    // Source 2: game\bin\win64 i paczki shaders*_dir.vpk w game\<mod>.
    if dir.join("game").join("bin").join("win64").is_dir() {
        let vpks = super::source2::shader_vpks(dir);
        if !vpks.is_empty() {
            info.engine = Engine::Source2;
            for path in vpks {
                // Paczka _dir i jej archiwa _NNN.
                let stem = name_of(&path).trim_end_matches("_dir.vpk").to_owned();
                let bytes = std::fs::read_dir(path.parent().unwrap_or(dir))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| {
                        let n = e.file_name().to_string_lossy().to_lowercase();
                        n.starts_with(&stem) && n.ends_with(".vpk")
                    })
                    .filter_map(|e| e.metadata().ok())
                    .map(|m| m.len())
                    .sum();
                info.shaders.push(ShaderFile {
                    path,
                    kind: ShaderKind::Source2Vpk,
                    bytes,
                });
            }
            return info;
        }
    }

    // Unity: UnityPlayer.dll i folder *_Data. Nie w grze Unreal (folder Engine
    // i paczki), która ma UnityPlayer.dll tylko w podfolderze dodatku.
    let unity_player = entries
        .iter()
        .find(|(p, d, _)| !d && name_of(p) == "unityplayer.dll")
        .map(|(p, _, _)| p.parent().unwrap_or(dir).to_path_buf())
        .filter(|_| !unreal_layout(dir, &entries));
    if let Some(root) = unity_player {
        info.engine = Engine::Unity;
        if let Some(data) = std::fs::read_dir(&root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.is_dir() && name_of(p).ends_with("_data"))
        {
            info.version = unity_version(&data);
            info.api = unity_api(&data);
            let mut files = Vec::new();
            walk(&data, 6, &mut files);
            for (path, is_dir, len) in files {
                let n = name_of(&path);
                let serialized = n == "globalgamemanagers"
                    || n.ends_with(".assets")
                    || n.ends_with(".bundle")
                    || n == "data.unity3d"
                    || n.starts_with("level") && !n.contains('.')
                    || n == "unity_builtin_extra";
                if !is_dir && serialized {
                    info.shaders.push(ShaderFile {
                        path,
                        kind: ShaderKind::UnityAssets,
                        bytes: len,
                    });
                }
            }
        }
        return info;
    }

    // Unreal: folder Engine i paczki w <Gra>\Content\Paks.
    let paks: Vec<&(PathBuf, bool, u64)> = entries
        .iter()
        .filter(|(p, d, _)| {
            let n = name_of(p);
            !d && (n.ends_with(".utoc") || n.ends_with(".pak") || n.ends_with(".ushaderbytecode"))
                && p.parent().is_some_and(|parent| {
                    name_of(parent) == "paks" || n.ends_with(".ushaderbytecode")
                })
        })
        .collect();
    if !paks.is_empty() && dir.join("Engine").is_dir() {
        info.engine = Engine::Unreal;
        // Szyfrowanie: pierwszy kontener gry (global.utoc jest zwykle jawny)
        // i indeksy paczek .pak; z zapisanym kluczem AES gra jest czytelna.
        let toc = paks
            .iter()
            .map(|(p, _, _)| p)
            .find(|p| {
                let n = name_of(p);
                n.ends_with(".utoc") && n != "global.utoc"
            })
            .and_then(|p| super::unreal::Toc::open(p).ok());
        let locked_paks: Vec<bool> = paks
            .iter()
            .filter(|(p, _, _)| name_of(p).ends_with(".pak") && super::unreal::pak_index_encrypted(p))
            .map(|(p, _, _)| super::unreal::pak_key(p).is_none())
            .collect();
        info.aes = toc.as_ref().is_some_and(|t| t.uses_aes()) || !locked_paks.is_empty();
        info.encrypted = toc.as_ref().is_some_and(|t| t.encrypted()) || locked_paks.iter().any(|l| *l);
        // API: DefaultEngine.ini z największej paczki .pak (IoStore jeszcze nie).
        if !info.encrypted {
            info.ue_pso_cache = super::ue12::has_pso_cache(dir);
            info.api = super::unreal_pak::find_pak(dir)
                .and_then(|p| super::unreal_pak::default_api(&p))
                .map(str::to_owned);
            // DX12 bez pamięci potoków: z map shaderów - sprawdzenie zapamiętane
            // do zmiany paczek gry.
            if !info.ue_pso_cache {
                let files: Vec<(PathBuf, u64)> = paks.iter().map(|(p, _, len)| (p.clone(), *len)).collect();
                info.ue_maps = super::readers::cached_detect("unreal12", dir, &files, || super::ue_maps::available(dir));
            }
        }
        for (path, _, len) in paks {
            info.shaders.push(ShaderFile {
                path: path.clone(),
                kind: ShaderKind::UnrealArchive,
                bytes: *len,
            });
        }
        return info;
    }

    // Silnik nierozpoznany: pliki shaderów z jawnym kodem DXBC (czy w nich
    // jest, okaże się przy kompilacji - spakowanych nie rozpakowujemy).
    if !dir.join("Engine").is_dir() {
        for (path, bytes) in super::loose::shader_files(dir) {
            info.shaders.push(ShaderFile {
                path,
                kind: ShaderKind::LooseDxbc,
                bytes,
            });
        }
        // Kontenery DirectX 12 z wbudowaną root signature (szybka próba:
        // pliki shaderów w całości, pozostałe próbkami, do 64 MB).
        let census = super::container::census(dir, 64 << 20);
        if census.graphics + census.compute >= CARVED_MIN {
            if !info.shaders.iter().any(|s| s.kind == ShaderKind::LooseDxbc) {
                info.api = Some("DirectX 12".into());
            }
            for (path, bytes) in census.files {
                info.shaders.push(ShaderFile { path, kind: ShaderKind::CarvedDx12, bytes });
            }
        }
    }
    info
}

/// Wersja Unity z nagłówka pliku globalgamemanagers (tekst w rodzaju
/// "2022.3.62f2" w pierwszych bajtach).
fn unity_version(data: &Path) -> Option<String> {
    let path = ["globalgamemanagers", "data.unity3d", "mainData"]
        .iter()
        .map(|n| data.join(n))
        .find(|p| p.is_file())?;
    let mut head = vec![0u8; 4096];
    let n = {
        use std::io::Read;
        std::fs::File::open(path).ok()?.read(&mut head).ok()?
    };
    find_unity_version(&head[..n])
}

/// Szuka w bajtach tekstu wersji Unity: cyfry.cyfry.cyfry + litera + cyfry.
pub fn find_unity_version(bytes: &[u8]) -> Option<String> {
    let text: String = bytes
        .iter()
        .map(|&b| if b.is_ascii_graphic() { b as char } else { ' ' })
        .collect();
    text.split(' ').find_map(|word| {
        let mut parts = word.splitn(3, '.');
        let (a, b, c) = (parts.next()?, parts.next()?, parts.next()?);
        let ok = a.len() == 4
            && a.chars().all(|ch| ch.is_ascii_digit())
            && !b.is_empty()
            && b.chars().all(|ch| ch.is_ascii_digit())
            && c.chars().next().is_some_and(|ch| ch.is_ascii_digit())
            && c.chars().any(|ch| matches!(ch, 'a' | 'b' | 'f' | 'p'));
        ok.then(|| word.to_owned())
    })
}

/// API z ostatniego Player.log gry (LocalLow\<firma>\<produkt>\Player.log,
/// nazwy z *_Data\app.info).
fn unity_api(data: &Path) -> Option<String> {
    let info = std::fs::read_to_string(data.join("app.info")).ok()?;
    let mut lines = info.lines();
    let (company, product) = (lines.next()?.trim(), lines.next()?.trim());
    let log = dirs_local_low()?
        .join(company)
        .join(product)
        .join("Player.log");
    let text = std::fs::read_to_string(log).ok()?;
    api_from_log(&text)
}

pub fn api_from_log(text: &str) -> Option<String> {
    for line in text.lines() {
        let l = line.to_lowercase();
        if l.contains("direct3d 12") || l.contains("d3d12") && l.contains("version") {
            return Some("DirectX 12".into());
        }
        if l.contains("direct3d 11") {
            return Some("DirectX 11".into());
        }
        if l.contains("vulkan") && l.contains("version") {
            return Some("Vulkan".into());
        }
    }
    None
}

fn dirs_local_low() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("USERPROFILE")?)
            .join("AppData")
            .join("LocalLow"),
    )
}

/// Dagor: video { driver:t="dx12" } w config.blk albo <gra>.config.blk.
/// Bez wpisu silnik wybiera sam; `cache\dx12.cache` Dagor zapisuje po
/// sesji DirectX 12, więc jego obecność wskazuje to API.
fn dagor_api(dir: &Path) -> Option<String> {
    let config = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            let n = name_of(p);
            n == "config.blk" || n.ends_with(".config.blk")
        });
    if let Some(api) = config
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| dagor_driver(&t))
    {
        return Some(api);
    }
    dir.join("cache")
        .join("dx12.cache")
        .is_file()
        .then(|| "DirectX 12".into())
}

/// Tekst bloku najwyższego poziomu `name{...}` bez bloków zagnieżdżonych.
fn top_block(blk: &str, name: &str) -> Option<String> {
    let mut depth = 0usize;
    let mut start = None;
    let mut out = String::new();
    for (i, ch) in blk.char_indices() {
        match ch {
            '{' => {
                if depth == 0 && start.is_none() {
                    let head = blk[..i].trim_end();
                    let word = head
                        .rsplit(|c: char| c.is_whitespace() || c == '}')
                        .next()
                        .unwrap_or("");
                    if word == name {
                        start = Some(i);
                    }
                }
                depth += 1;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && start.is_some() {
                    return Some(out);
                }
            }
            _ if depth == 1 && start.is_some() => out.push(ch),
            _ => {}
        }
    }
    start.map(|_| out)
}

pub fn dagor_driver(blk: &str) -> Option<String> {
    let block = top_block(blk, "video")?;
    let at = block.find("driver:t=\"")? + "driver:t=\"".len();
    let value = &block[at..];
    let value = &value[..value.find('"')?];
    Some(match value {
        "dx12" => "DirectX 12".into(),
        "dx11" => "DirectX 11".into(),
        "vulkan" => "Vulkan".into(),
        "auto" => crate::i18n::tr("automatycznie", "auto").into(),
        other => other.into(),
    })
}

/// Rozmiar w czytelnej postaci.
pub fn human(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB", b / 1024.0 / 1024.0 / 1024.0)
    } else if b >= 1024.0 * 1024.0 {
        format!("{:.0} MB", b / 1024.0 / 1024.0)
    } else {
        format!("{:.0} KB", b / 1024.0)
    }
}

/// Path of Exile: paczki gry (`Bundles2` albo `Content.ggpk`) i plik
/// `PathOfExile*.exe`; `Some(true)` - Path of Exile 2 (po nazwie folderu).
fn path_of_exile(dir: &Path, entries: &[(PathBuf, bool, u64)]) -> Option<bool> {
    let packs = dir.join("Bundles2").is_dir() || dir.join("Content.ggpk").is_file();
    let exe = entries.iter().any(|(p, is_dir, _)| {
        let n = name_of(p);
        !is_dir && n.starts_with("pathofexile") && n.ends_with(".exe") && p.parent() == Some(dir)
    });
    (packs && exe).then(|| name_of(dir).contains("exile 2"))
}

/// API z ustawień gry: `Documents\My Games\Path of Exile [2]\<plik>_Config.ini`,
/// wiersz `renderer_type=DirectX11|DirectX12|Vulkan`.
fn poe_api(poe2: bool) -> Option<&'static str> {
    let (folder, file) = if poe2 { ("Path of Exile 2", "poe2_production_Config.ini") } else { ("Path of Exile", "production_Config.ini") };
    let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
    let text = [home.join("Documents"), home.join("OneDrive").join("Documents")]
        .iter()
        .find_map(|d| std::fs::read_to_string(d.join("My Games").join(folder).join(file)).ok())?;
    poe_renderer(&text)
}

/// Wartość `renderer_type` z ustawień Path of Exile.
pub fn poe_renderer(config: &str) -> Option<&'static str> {
    let line = config.lines().map(str::trim).find(|l| l.to_ascii_lowercase().starts_with("renderer_type="))?;
    match line.split('=').nth(1)?.trim().to_ascii_lowercase().as_str() {
        "directx11" => Some("DirectX 11"),
        "directx12" => Some("DirectX 12"),
        "vulkan" => Some("Vulkan"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_of_exile_engine() {
        assert_eq!(poe_renderer("[DISPLAY]\r\nrenderer_type=DirectX12\r\n"), Some("DirectX 12"));
        assert_eq!(poe_renderer("renderer_type=Vulkan"), Some("Vulkan"));
        assert_eq!(poe_renderer("renderer_type=DirectX11"), Some("DirectX 11"));
        assert_eq!(poe_renderer("vsync=true"), None);
        // Folder gry: paczki Bundles2 i PathOfExile*.exe - silnik GGG z anty-cheatem.
        let dir = std::env::temp_dir().join(format!("tc-poe-{}", std::process::id())).join("Path of Exile 2");
        std::fs::create_dir_all(dir.join("Bundles2")).unwrap();
        std::fs::write(dir.join("PathOfExile_x64Steam.exe"), b"x").unwrap();
        let info = inspect(&dir);
        assert!(matches!(info.engine, Engine::Named(_)));
        assert_eq!(info.anti_cheat.len(), 1);
        assert_eq!(super::super::plan(&info).1, false);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn quick_engine_from_folder() {
        let root = std::env::temp_dir().join(format!("tc-engine-quick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let file = |path: &str| {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        };
        // Unity: UnityPlayer.dll obok pliku gry.
        file("unity/Game.exe");
        file("unity/UnityPlayer.dll");
        // Unreal: folder Engine i paczki w <Gra>\Content\Paks, plik gry w Binaries\Win64.
        file("unreal/Engine/Binaries/Win64/x.dll");
        file("unreal/Game/Content/Paks/pakchunk0.pak");
        file("unreal/Game/Binaries/Win64/Game-Win64-Shipping.exe");
        // Unreal z dodatkiem Unity w podfolderze (zgłoszenie #18).
        file("ue5unity/Engine/Binaries/Win64/x.dll");
        file("ue5unity/Game/Content/Paks/pakchunk0.utoc");
        file("ue5unity/Game/Binaries/Win64/Game-Win64-Shipping.exe");
        file("ue5unity/Game/Plugins/Tool/UnityPlayer.dll");
        file("ue5unity/Game/Plugins/Tool/Tool_Data/globalgamemanagers");
        // Zwykły program.
        file("plain/app/tool.exe");
        assert_eq!(quick(&root.join("unity")), Some("Unity"));
        assert_eq!(quick(&root.join("unreal")), Some("Unreal Engine"));
        assert_eq!(quick(&root.join("plain")), None);
        assert_eq!(quick(&root.join("ue5unity")), Some("Unreal Engine"));
        assert!(inspect(&root.join("ue5unity")).engine == Engine::Unreal);
        // Gra spoza listy: szukanie w górę od pliku .exe.
        assert_eq!(quick_for_exe(&root.join("unreal/Game/Binaries/Win64/Game-Win64-Shipping.exe"), None), Some("Unreal Engine"));
        assert_eq!(quick_for_exe(&root.join("unity/Game.exe"), None), Some("Unity"));
        // Folder gry z listy wygrywa.
        assert_eq!(quick_for_exe(&root.join("plain/app/tool.exe"), Some(&root.join("unity"))), Some("Unity"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn finds_unity_version_in_header_bytes() {
        let mut bytes = vec![0u8; 64];
        bytes.extend_from_slice(b"2022.3.62f2\0\x05\0\0");
        assert_eq!(find_unity_version(&bytes).as_deref(), Some("2022.3.62f2"));
        assert_eq!(find_unity_version(b"version 1.2.3 nothing"), None);
    }

    #[test]
    fn reads_api_from_player_log() {
        let log = "Initialize engine version: 2022.3\nDirect3D:\n    Version:  Direct3D 12.0 [level 12.1]\n";
        assert_eq!(api_from_log(log).as_deref(), Some("DirectX 12"));
        let log11 = "Direct3D:\n    Version:  Direct3D 11.0 [level 11.1]\n";
        assert_eq!(api_from_log(log11).as_deref(), Some("DirectX 11"));
    }

    #[test]
    fn reads_dagor_driver_from_config() {
        let blk =
            "graphics{\n  x:i=1\n}\nvideo{\n  mode:t=\"fullscreen\"\n  driver:t=\"dx12\"\n}\n";
        assert_eq!(dagor_driver(blk).as_deref(), Some("DirectX 12"));
        assert_eq!(dagor_driver("graphics{}"), None);
        // Wpis po bloku zagnieżdżonym i blok bez wpisu.
        let nested =
            "video{\n  dynamicResolution{\n    enabled:b=no\n  }\n  driver:t=\"vulkan\"\n}\n";
        assert_eq!(dagor_driver(nested).as_deref(), Some("Vulkan"));
        let none =
            "video{\n  fpsLimit:i=120\n  dynamicResolution{\n    driver:t=\"dx11\"\n  }\n}\n";
        assert_eq!(dagor_driver(none), None);
    }

    #[test]
    fn human_sizes() {
        assert_eq!(human(86_885_515), "83 MB");
        assert_eq!(human(36 * 1024 * 1024 * 1024), "36.0 GB");
    }
}
