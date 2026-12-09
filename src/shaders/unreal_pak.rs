//! Unreal Engine: klasyczne paczki `.pak` (wersje 10-11, indeks z
//! „path hash” i pełnym indeksem katalogów) oraz archiwum shaderów
//! `.ushaderbytecode` w wersji 2 (FSerializedShaderArchive).
//!
//! Układ (wg open-source CUE4Parse, kod własny):
//! - Stopka (v11, 221 B od końca): klucz GUID 16, indeks szyfrowany 1,
//!   magia 0x5A6F12E1, wersja u32, przesunięcie indeksu i64, rozmiar i64,
//!   skrót 20, 5 nazw metod kompresji po 32 B.
//! - Indeks: punkt montowania (FString), liczba wpisów i32, ziarno u64,
//!   [bool u32 + przesunięcie, rozmiar, skrót] dla indeksu skrótów ścieżek i
//!   dla pełnego indeksu katalogów, zakodowane wpisy (tablica bajtów), wpisy
//!   niezakodowane (FPakEntry).
//! - Pełny indeks katalogów: katalogi (nazwa, pliki: nazwa + położenie wpisu;
//!   ≥0 = przesunięcie w zakodowanych, <0 = -(i+1) w niezakodowanych).
//! - Zakodowany wpis: słowo bitowe (rozmiar bloku >> 11 w 6 b, liczba bloków
//!   16 b, szyfrowanie 1 b, metoda 6 b, trzy flagi „mieści się w 32 b”),
//!   potem przesunięcie, rozmiar nieskompr., [rozmiar skompr.], rozmiary bloków.
//! - Dane pliku zaczynają się za nagłówkiem FPakEntry (53 B + 4 + 16 × bloki).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const MAGIC: [u8; 4] = [0xE1, 0x12, 0x6F, 0x5A];

/// Plik w paczce.
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: String,
    offset: u64,
    pub size: u64,
    compressed: u64,
    method: u32,
    encrypted: bool,
    block_size: u32,
    /// Rozmiary skompresowanych bloków (puste = bez kompresji).
    blocks: Vec<u32>,
}

pub struct Pak {
    pub path: PathBuf,
    #[allow(dead_code)] // diagnostyka (test unreal_pak_scan)
    pub version: u32,
    /// Indeks zaszyfrowany i żaden zapisany klucz go nie otwiera (paczka nieczytelna).
    pub encrypted_index: bool,
    /// Nazwy metod; metoda 0 = brak, i → `methods[i-1]`.
    pub methods: Vec<String>,
    pub files: Vec<Entry>,
    /// Klucz AES gry, gdy indeks albo pliki są zaszyfrowane.
    key: Option<super::ue_aes::Key>,
}

struct Cur<'a> {
    b: &'a [u8],
    o: usize,
}

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.o + n > self.b.len() {
            return Err("indeks paczki: za krótki".into());
        }
        let s = &self.b[self.o..self.o + n];
        self.o += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    /// FString: długość i32 (z zerem; ujemna = UTF-16).
    fn string(&mut self) -> Result<String, String> {
        let n = self.i32()?;
        if n == 0 {
            return Ok(String::new());
        }
        if n > 0 {
            let s = self.take(n as usize)?;
            Ok(String::from_utf8_lossy(&s[..s.len() - 1]).into_owned())
        } else {
            let s = self.take((-n) as usize * 2)?;
            let w: Vec<u16> = s
                .chunks(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            Ok(String::from_utf16_lossy(&w[..w.len() - 1]))
        }
    }
}

fn read_at(f: &mut File, pos: u64, len: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; len];
    f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
    f.read_exact(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

/// Zakodowany wpis (FPakEntry::EncodeTo).
fn decode(c: &mut Cur) -> Result<Entry, String> {
    let bits = c.u32()?;
    let mut block_size = (bits & 0x3F) << 11;
    let block_count = (bits >> 6) & 0xFFFF;
    let encrypted = bits & (1 << 22) != 0;
    let method = (bits >> 23) & 0x3F;
    if bits & 0x3F == 0x3F {
        block_size = c.u32()?;
    }
    let offset = if bits & (1 << 31) != 0 {
        c.u32()? as u64
    } else {
        c.u64()?
    };
    let size = if bits & (1 << 30) != 0 {
        c.u32()? as u64
    } else {
        c.u64()?
    };
    let compressed = if method != 0 {
        if bits & (1 << 29) != 0 {
            c.u32()? as u64
        } else {
            c.u64()?
        }
    } else {
        size
    };
    let mut blocks = Vec::new();
    if block_count > 0 {
        if block_count == 1 && !encrypted {
            blocks.push(compressed as u32);
        } else {
            for _ in 0..block_count {
                blocks.push(c.u32()?);
            }
        }
    }
    if method != 0 && block_size == 0 {
        block_size = size as u32;
    }
    Ok(Entry {
        path: String::new(),
        offset,
        size,
        compressed,
        method,
        encrypted,
        block_size,
        blocks,
    })
}

/// Niezakodowany FPakEntry (v8+): przesunięcie, rozmiar, rozmiar nieskompr.,
/// metoda u32, skrót 20, [bloki], flagi u8, rozmiar bloku u32.
fn serialized(c: &mut Cur) -> Result<Entry, String> {
    let offset = c.u64()?;
    let compressed = c.u64()?;
    let size = c.u64()?;
    let method = c.u32()?;
    c.take(20)?;
    let mut ranges = Vec::new();
    if method != 0 {
        let n = c.u32()?;
        for _ in 0..n {
            let (s, e) = (c.u64()?, c.u64()?);
            ranges.push((e - s) as u32);
        }
    }
    let flags = c.u8()?;
    let block_size = c.u32()?;
    Ok(Entry {
        path: String::new(),
        offset,
        size,
        compressed,
        method,
        encrypted: flags & 1 != 0,
        block_size,
        blocks: ranges,
    })
}

impl Pak {
    pub fn open(path: &Path) -> Result<Self, String> {
        let mut f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let len = f.metadata().map_err(|e| e.to_string())?.len();
        let tail = len.min(512);
        let foot = read_at(&mut f, len - tail, tail as usize)?;
        let m = foot
            .windows(4)
            .rposition(|w| w == MAGIC)
            .ok_or("brak stopki paczki .pak")?;
        let encrypted_index = m > 0 && foot[m - 1] == 1;
        let mut c = Cur { b: &foot, o: m + 4 };
        let version = c.u32()?;
        if !(10..=11).contains(&version) {
            return Err(format!(
                "paczka .pak w wersji {version} (obsługiwane 10-11)"
            ));
        }
        let index_offset = c.u64()?;
        let index_size = c.u64()?;
        c.take(20)?;
        let methods: Vec<String> = (0..5)
            .filter_map(|_| c.take(32).ok())
            .map(|s| {
                let end = s.iter().position(|&x| x == 0).unwrap_or(32);
                String::from_utf8_lossy(&s[..end]).into_owned()
            })
            .filter(|s| !s.is_empty())
            .collect();
        let mut pak = Self {
            path: path.to_path_buf(),
            version,
            encrypted_index,
            methods,
            files: Vec::new(),
            key: None,
        };
        // Zaszyfrowany indeks: odczyt z zapisanym kluczem gry, bez niego - nic.
        if encrypted_index {
            match super::unreal::pak_key(path) {
                Some(k) => {
                    pak.key = Some(k);
                    pak.encrypted_index = false;
                }
                None => return Ok(pak),
            }
        }
        let key = pak.key;
        let unlock = |mut v: Vec<u8>| -> Result<Vec<u8>, String> {
            if let Some(k) = &key {
                v.truncate(v.len() & !15);
                super::ue_aes::decrypt(k, &mut v)?;
            }
            Ok(v)
        };

        let index = unlock(read_at(&mut f, index_offset, index_size as usize)?)?;
        let mut c = Cur { b: &index, o: 0 };
        let mount = c.string()?;
        let _count = c.i32()?;
        c.u64()?; // ziarno skrótów ścieżek
        if c.u32()? != 0 {
            c.take(8 + 8 + 20)?;
        }
        if c.u32()? == 0 {
            return Err("paczka bez pełnego indeksu katalogów".into());
        }
        let (dir_offset, dir_size) = (c.u64()?, c.u64()?);
        c.take(20)?;
        let n = c.u32()? as usize;
        let encoded = c.take(n)?;
        let n = c.u32()? as usize;
        let mut plain = Vec::with_capacity(n);
        for _ in 0..n {
            plain.push(serialized(&mut c)?);
        }

        let dirs = unlock(read_at(&mut f, dir_offset, dir_size as usize)?)?;
        let mut c = Cur { b: &dirs, o: 0 };
        let dir_count = c.u32()?;
        for _ in 0..dir_count {
            let dir = c.string()?;
            let files = c.u32()?;
            for _ in 0..files {
                let name = c.string()?;
                let at = c.i32()?;
                let mut e = if at >= 0 {
                    let mut ec = Cur {
                        b: encoded,
                        o: at as usize,
                    };
                    decode(&mut ec)?
                } else {
                    match plain.get((-at - 1) as usize) {
                        Some(e) => e.clone(),
                        None => continue,
                    }
                };
                e.path = format!("{mount}{dir}{name}");
                pak.files.push(e);
            }
        }
        Ok(pak)
    }

    fn method_name(&self, m: u32) -> Option<&str> {
        (m != 0).then(|| {
            self.methods
                .get(m as usize - 1)
                .map(|s| s.as_str())
                .unwrap_or("?")
        })
    }

    /// Zaszyfrowany plik: dane (bez kompresji) albo każdy blok kompresji
    /// zajmują na dysku rozmiar wyrównany do 16 B i są szyfrowane osobno.
    fn read_encrypted(
        &self,
        f: &mut File,
        e: &Entry,
        key: &super::ue_aes::Key,
        oodle: Option<&super::unreal::Oodle>,
    ) -> Result<Vec<u8>, String> {
        use super::ue_aes::{align, decrypt};
        let header = 53 + if e.method != 0 { 4 + 16 * e.blocks.len() as u64 } else { 0 };
        let start = e.offset + header;
        let Some(method) = self.method_name(e.method) else {
            let mut raw = read_at(f, start, align(e.size as usize))?;
            decrypt(key, &mut raw)?;
            raw.truncate(e.size as usize);
            return Ok(raw);
        };
        let total: usize = e.blocks.iter().map(|&b| align(b as usize)).sum();
        let mut raw = read_at(f, start, total)?;
        let mut out = Vec::with_capacity(e.size as usize);
        let mut pos = 0usize;
        for &b in &e.blocks {
            let span = align(b as usize);
            let block = raw.get_mut(pos..pos + span).ok_or("blok poza danymi pliku")?;
            decrypt(key, block)?;
            let want = (e.size as usize - out.len()).min(e.block_size as usize);
            out.extend(super::unreal::decompress(method, &block[..b as usize], want, oodle)?);
            pos += span;
        }
        if out.len() != e.size as usize {
            return Err(format!("{}: rozpakowano {} z {} B", e.path, out.len(), e.size));
        }
        Ok(out)
    }

    /// Zawartość pliku (rozpakowana).
    pub fn read(&self, e: &Entry, oodle: Option<&super::unreal::Oodle>) -> Result<Vec<u8>, String> {
        let key = match (e.encrypted, &self.key) {
            (false, _) => None,
            (true, Some(k)) => Some(k),
            (true, None) => return Err(format!("{}: plik szyfrowany, brak klucza gry", e.path)),
        };
        let mut f = File::open(&self.path).map_err(|e| e.to_string())?;
        if let Some(k) = key {
            return self.read_encrypted(&mut f, e, k, oodle);
        }
        let header = 53
            + if e.method != 0 {
                4 + 16 * e.blocks.len() as u64
            } else {
                0
            };
        let start = e.offset + header;
        let Some(method) = self.method_name(e.method) else {
            return read_at(&mut f, start, e.size as usize);
        };
        let raw = read_at(&mut f, start, e.compressed as usize)?;
        let mut out = Vec::with_capacity(e.size as usize);
        let mut pos = 0usize;
        for &b in &e.blocks {
            let want = (e.size as usize - out.len()).min(e.block_size as usize);
            let src = raw
                .get(pos..pos + b as usize)
                .ok_or("blok poza danymi pliku")?;
            out.extend(super::unreal::decompress(method, src, want, oodle)?);
            pos += b as usize;
        }
        if out.len() != e.size as usize {
            return Err(format!(
                "{}: rozpakowano {} z {} B",
                e.path,
                out.len(),
                e.size
            ));
        }
        Ok(out)
    }
}

/// Wpis shadera w archiwum v2.
#[derive(Clone, Copy, Debug)]
pub struct Code {
    pub offset: u64,
    pub size: u32,
    pub uncompressed: u32,
    #[allow(dead_code)] // diagnostyka (test unreal_pak_scan)
    pub frequency: u8,
}

/// FSerializedShaderArchive (plik `.ushaderbytecode`, wersja 2).
pub struct Archive {
    pub shaders: Vec<Code>,
    /// Skrót (FSHAHash) każdego shadera, w kolejności `shaders`.
    pub hashes: Vec<[u8; 20]>,
    /// Początek bajtów shaderów w pliku.
    pub code_start: usize,
}

impl Archive {
    pub fn parse(b: &[u8]) -> Result<Self, String> {
        let mut c = Cur { b, o: 0 };
        let version = c.u32()?;
        if version != 2 {
            return Err(format!(
                "archiwum shaderów w wersji {version} (obsługiwana 2)"
            ));
        }
        let count = |c: &mut Cur, item: usize| -> Result<usize, String> {
            let n = c.u32()? as usize;
            if n.saturating_mul(item) > b.len() {
                return Err(format!("archiwum shaderów: nierealna liczba wpisów {n}"));
            }
            Ok(n)
        };
        let n = count(&mut c, 20)?;
        c.take(n * 20)?; // skróty map
        let n = count(&mut c, 20)?;
        let hashes = (0..n)
            .map(|_| c.take(20).map(|h| <[u8; 20]>::try_from(h).unwrap()))
            .collect::<Result<Vec<_>, String>>()?;
        let n = count(&mut c, 16)?;
        c.take(n * 16)?; // wpisy map
        let n = count(&mut c, 17)?;
        let mut shaders = Vec::with_capacity(n);
        for _ in 0..n {
            shaders.push(Code {
                offset: c.u64()?,
                size: c.u32()?,
                uncompressed: c.u32()?,
                frequency: c.u8()?,
            });
        }
        let n = count(&mut c, 16)?;
        c.take(n * 16)?; // wpisy wstępnego wczytania
        let n = count(&mut c, 4)?;
        c.take(n * 4)?; // indeksy
        Ok(Self {
            shaders,
            hashes,
            code_start: c.o,
        })
    }

    /// Bajty shadera `i` (rozpakowane z Oodle, gdy rozmiary się różnią).
    pub fn code(
        &self,
        b: &[u8],
        i: usize,
        oodle: Option<&super::unreal::Oodle>,
    ) -> Result<Vec<u8>, String> {
        let s = self.shaders[i];
        let start = self.code_start + s.offset as usize;
        let raw = b
            .get(start..start + s.size as usize)
            .ok_or("shader poza archiwum")?;
        if s.size == s.uncompressed {
            Ok(raw.to_vec())
        } else {
            super::unreal::decompress("oodle", raw, s.uncompressed as usize, oodle)
        }
    }
}

/// Paczka gry z archiwami shaderów (największy `.pak` w `Content\Paks`).
pub fn find_pak(game: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: u32, best: &mut Option<(u64, PathBuf)>) {
        let Ok(list) = std::fs::read_dir(dir) else {
            return;
        };
        for e in list.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth > 0 {
                    walk(&p, depth - 1, best);
                }
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pak")) {
                let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                if best.as_ref().is_none_or(|(l, _)| len > *l) {
                    *best = Some((len, p));
                }
            }
        }
    }
    let mut best = None;
    walk(game, 4, &mut best);
    best.map(|(_, p)| p)
}

/// Domyślne API gry z `<Projekt>/Config/DefaultEngine.ini` w paczce
/// (`DefaultGraphicsRHI=DefaultGraphicsRHI_DX11/DX12`).
pub fn default_api(pak: &Path) -> Option<&'static str> {
    let pak = Pak::open(pak).ok()?;
    let e = pak.files.iter().find(|e| {
        let l = e.path.to_lowercase();
        l.ends_with("/config/defaultengine.ini") && !l.contains("/engine/config/")
    })?;
    let text = String::from_utf8_lossy(&pak.read(e, None).ok()?).into_owned();
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("DefaultGraphicsRHI="))?;
    if line.ends_with("DX12") {
        Some("DirectX 12")
    } else if line.ends_with("DX11") {
        Some("DirectX 11")
    } else {
        None
    }
}

/// Archiwa shaderów SM5 (DXBC, DirectX 11) z paczki: wpisy i bajty.
pub fn sm5_archives(pak: &Path) -> Result<Vec<(Archive, Vec<u8>)>, String> {
    let pak = Pak::open(pak)?;
    if pak.encrypted_index {
        return Err("indeks paczki jest szyfrowany".into());
    }
    let mut out = Vec::new();
    for e in pak.files.iter().filter(|e| {
        let l = e.path.to_lowercase();
        l.ends_with(".ushaderbytecode") && l.contains("pcd3d_sm5")
    }) {
        let bytes = pak.read(e, None)?;
        let arch = Archive::parse(&bytes).map_err(|err| format!("{}: {err}", e.path))?;
        out.push((arch, bytes));
    }
    if out.is_empty() {
        return Err("w paczce nie ma archiwów shaderów DirectX 11 (PCD3D_SM5)".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paczka v11 z zaszyfrowanym indeksem i plikiem: bez klucza nieczytelna,
    /// z kluczem - lista plików i zawartość.
    #[cfg(windows)]
    #[test]
    fn encrypted_pak_with_key() {
        use super::super::ue_aes::{encrypt, set_keys};
        let key: super::super::ue_aes::Key = core::array::from_fn(|i| (i as u8).wrapping_mul(73).wrapping_add(5));
        let fstring = |s: &str| {
            let mut v = ((s.len() + 1) as i32).to_le_bytes().to_vec();
            v.extend_from_slice(s.as_bytes());
            v.push(0);
            v
        };
        let pad = |v: &mut Vec<u8>| v.resize((v.len() + 15) & !15, 0);
        let text = b"DefaultGraphicsRHI=DefaultGraphicsRHI_DX12\r\n".to_vec();
        // Dane pliku: nagłówek FPakEntry (53 B, pomijany) i zaszyfrowane bajty.
        let mut file = vec![0u8; 53];
        let mut data = text.clone();
        pad(&mut data);
        encrypt(&key, &mut data);
        file.extend_from_slice(&data);
        // Pełny indeks katalogów: "Game/" z plikiem "a.ini" (wpis niezakodowany 0).
        let mut dirs = 1u32.to_le_bytes().to_vec();
        dirs.extend(fstring("Game/Config/"));
        dirs.extend(1u32.to_le_bytes());
        dirs.extend(fstring("DefaultEngine.ini"));
        dirs.extend((-1i32).to_le_bytes());
        pad(&mut dirs);
        encrypt(&key, &mut dirs);
        let dir_offset = file.len() as u64;
        file.extend_from_slice(&dirs);
        // Indeks: punkt montowania, liczba, ziarno, bez indeksu skrótów,
        // pełny indeks katalogów, 0 wpisów zakodowanych, 1 wpis niezakodowany.
        let mut index = fstring("../../../");
        index.extend(1i32.to_le_bytes());
        index.extend(0u64.to_le_bytes());
        index.extend(0u32.to_le_bytes());
        index.extend(1u32.to_le_bytes());
        index.extend(dir_offset.to_le_bytes());
        index.extend((dirs.len() as u64).to_le_bytes());
        index.extend([0u8; 20]);
        index.extend(0u32.to_le_bytes());
        index.extend(1u32.to_le_bytes());
        index.extend(0u64.to_le_bytes()); // przesunięcie wpisu
        index.extend((text.len() as u64).to_le_bytes());
        index.extend((text.len() as u64).to_le_bytes());
        index.extend(0u32.to_le_bytes()); // bez kompresji
        index.extend([0u8; 20]);
        index.push(1); // zaszyfrowany
        index.extend(0u32.to_le_bytes());
        pad(&mut index);
        encrypt(&key, &mut index);
        let index_offset = file.len() as u64;
        file.extend_from_slice(&index);
        // Stopka v11: GUID klucza, indeks zaszyfrowany, magia, wersja, indeks, skrót, metody.
        file.extend([0u8; 16]);
        file.push(1);
        file.extend(MAGIC);
        file.extend(11u32.to_le_bytes());
        file.extend(index_offset.to_le_bytes());
        file.extend((index.len() as u64).to_le_bytes());
        file.extend([0u8; 20 + 5 * 32]);
        let path = std::env::temp_dir().join(format!("tc-aes-pak-{}.pak", std::process::id()));
        std::fs::write(&path, &file).unwrap();

        set_keys(vec![[0x11; 32]]);
        let locked = Pak::open(&path).unwrap();
        assert!(locked.encrypted_index && locked.files.is_empty());
        set_keys(vec![[0x11; 32], key]);
        let pak = Pak::open(&path).unwrap();
        assert!(!pak.encrypted_index);
        assert_eq!(pak.files.len(), 1);
        assert_eq!(pak.files[0].path, "../../../Game/Config/DefaultEngine.ini");
        assert_eq!(pak.read(&pak.files[0], None).unwrap(), text);
        assert_eq!(default_api(&path), Some("DirectX 12"));
        super::super::ue_aes::reload();
        let _ = std::fs::remove_file(&path);
    }

    /// Budowa spakowanego shadera SM6 (nagłówek UE, DXBC/DXIL, dane dodatkowe):
    /// `TC_UNREAL_PAK=<plik .pak> cargo test unreal_sm6_layout -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn unreal_sm6_layout() {
        let p = PathBuf::from(std::env::var("TC_UNREAL_PAK").unwrap());
        let pak = Pak::open(&p).unwrap();
        let e = pak
            .files
            .iter()
            .find(|e| {
                let l = e.path.to_lowercase();
                l.ends_with(".ushaderbytecode") && l.contains("sm6") && !l.contains("global")
            })
            .unwrap();
        let bytes = pak.read(e, None).unwrap();
        let arch = Archive::parse(&bytes).unwrap();
        println!("{}: shaderów {}, skrótów {}", e.path, arch.shaders.len(), arch.hashes.len());
        for i in [0, 1, arch.shaders.len() / 2] {
            let code = arch.code(&bytes, i, None).unwrap();
            let dxbc = code.windows(4).position(|w| w == b"DXBC");
            let size = dxbc.map(|d| u32::from_le_bytes(code[d + 24..d + 28].try_into().unwrap()) as usize);
            println!(
                "#{i} freq {} len {} DXBC@{dxbc:?} size {size:?}\n  head {:02x?}\n  tail {:02x?}",
                arch.shaders[i].frequency,
                code.len(),
                &code[..48.min(code.len())],
                &code[code.len().saturating_sub(64)..]
            );
            if let (Some(d), Some(s)) = (dxbc, size) {
                let chunks = u32::from_le_bytes(code[d + 28..d + 32].try_into().unwrap()) as usize;
                let names: Vec<String> = (0..chunks)
                    .map(|k| {
                        let off = u32::from_le_bytes(code[d + 32 + 4 * k..d + 36 + 4 * k].try_into().unwrap()) as usize;
                        String::from_utf8_lossy(&code[d + off..d + off + 4]).into_owned()
                    })
                    .collect();
                println!("  chunks {names:?}, za kontenerem {} B", code.len() - d - s);
                // Dane dodatkowe: [klucz u8][rozmiar u32][dane]..., na końcu u32 długość całości.
                let total = u32::from_le_bytes(code[code.len() - 4..].try_into().unwrap()) as usize;
                let mut at = code.len() - total;
                while at + 5 <= code.len() - 4 {
                    let key = code[at];
                    let n = u32::from_le_bytes(code[at + 1..at + 5].try_into().unwrap()) as usize;
                    println!("  opt '{}' ({n} B): {:02x?}", key as char, &code[at + 5..(at + 5 + n).min(code.len())][..n.min(24)]);
                    at += 5 + n;
                }
            }
        }
    }

    /// Pliki shaderów i pamięci potoków w paczce (tylko lista):
    /// `TC_UNREAL_PAK=<plik .pak> cargo test unreal_pak_list -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn unreal_pak_list() {
        let p = PathBuf::from(std::env::var("TC_UNREAL_PAK").unwrap());
        let pak = Pak::open(&p).unwrap();
        for e in pak.files.iter().filter(|e| {
            let l = e.path.to_lowercase();
            l.contains("pipelinecache") || l.contains("shaderbytecode") || l.ends_with(".spc")
                || l.contains("shadercache")
        }) {
            println!("{}", e.path);
        }
    }

    /// `TC_UNREAL_PAK=<plik .pak> cargo test unreal_pak_scan -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn unreal_pak_scan() {
        let p = PathBuf::from(std::env::var("TC_UNREAL_PAK").unwrap());
        let t = std::time::Instant::now();
        let pak = Pak::open(&p).unwrap();
        println!(
            "v{} indeks szyfrowany {} metody {:?} pliki {} ({:?})",
            pak.version,
            pak.encrypted_index,
            pak.methods,
            pak.files.len(),
            t.elapsed()
        );
        for e in pak.files.iter().filter(|e| {
            let l = e.path.to_lowercase();
            l.ends_with(".ushaderbytecode") || l.contains("pipelinecache")
        }) {
            println!(
                "  {} {} B (skompr. {} B, metoda {}, bloki {})",
                e.path,
                e.size,
                e.compressed,
                e.method,
                e.blocks.len()
            );
            if !e.path.to_lowercase().ends_with(".ushaderbytecode") {
                continue;
            }
            let t = std::time::Instant::now();
            let data = match pak.read(e, None) {
                Ok(d) => d,
                Err(err) => {
                    println!("    {err}");
                    continue;
                }
            };
            let arch = match Archive::parse(&data) {
                Ok(a) => a,
                Err(err) => {
                    println!("    {err}");
                    continue;
                }
            };
            let mut freq = [0usize; 16];
            for s in &arch.shaders {
                freq[(s.frequency & 15) as usize] += 1;
            }
            let packed = arch
                .shaders
                .iter()
                .filter(|s| s.size != s.uncompressed)
                .count();
            println!(
                "    shadery {} (skompr. {packed}) częstotliwości {:?} odczyt {:?}",
                arch.shaders.len(),
                &freq[..8],
                t.elapsed()
            );
            let mut dxbc = 0;
            let mut dxil = 0;
            let mut bad = 0;
            for i in 0..arch.shaders.len().min(200) {
                match arch.code(&data, i, None) {
                    Ok(code) => match super::super::unreal::container(&code) {
                        Some(cont) if cont.windows(4).any(|w| w == b"DXIL") => dxil += 1,
                        Some(_) => dxbc += 1,
                        None => {
                            if bad == 0 {
                                println!("    bez DXBC: {:02x?}", &code[..32.min(code.len())]);
                            }
                            bad += 1
                        }
                    },
                    Err(err) => {
                        if bad == 0 {
                            println!("    {err}");
                        }
                        bad += 1
                    }
                }
            }
            println!("    pierwsze 200: DXBC {dxbc}, DXIL {dxil}, błędy {bad}");
        }
    }
}
