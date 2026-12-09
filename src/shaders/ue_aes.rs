// Copyright (C) 2026 The SCSKiller authors
// Copyright (C) 2026 Tune Center contributors
//
// The exe key search (`scan`, `operand`, `protector`) is a Rust translation,
// with changes (2026), of UnrealKeys.Scan from SCSKiller
// (https://github.com/BlueHeisenberg/SCSKiller, GPL-3.0-or-later,
// src/SCSKiller.Core/Unreal/UnrealKeys.cs).
//
// This program is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the Free
// Software Foundation, either version 3 of the License, or (at your option)
// any later version. See THIRD-PARTY.md.

//! Klucze AES zaszyfrowanych gier Unreal Engine.
//!
//! Unreal szyfruje indeks paczek `.pak`, wybrane pliki w nich i bloki
//! kontenerów IoStore (`.utoc`/`.ucas`) algorytmem AES-256 w trybie ECB
//! (bloki po 16 B), jednym kluczem gry. Klucz jest wkompilowany w plik .exe
//! gry: `scan` szuka go tam statycznie (jak AESDumpster i SCSKiller) - bez
//! uruchamiania gry - albo użytkownik wpisuje go sam. Klucze są zapisywane
//! tylko lokalnie (stan strony shaderów) i sprawdzane na plikach gry, zanim
//! zostaną przyjęte. Odszyfrowanie robi wbudowany w Windows dostawca AES (CNG).

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// Klucz AES-256.
pub type Key = [u8; 32];

/// Klucze z tekstu: jeden na wiersz, 64 cyfry szesnastkowe ("0x" opcjonalne),
/// opcjonalnie poprzedzone GUID kontenera (jak wypisuje je Unreal) - GUID jest
/// pomijany, bo klucz i tak jest sprawdzany na każdym kontenerze.
pub fn parse_keys(text: &str) -> Vec<Key> {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        // Ostatni ciąg cyfr szesnastkowych wiersza ("0x" rozdziela się na "0"
        // i klucz); przed nim może stać GUID.
        let Some(key_digits) = line.split(|c: char| !c.is_ascii_hexdigit()).rfind(|s| !s.is_empty()).map(str::as_bytes) else {
            continue;
        };
        if key_digits.len() != 64 {
            continue;
        }
        let mut k = [0u8; 32];
        let ok = (0..32).all(|i| {
            std::str::from_utf8(&key_digits[i * 2..i * 2 + 2])
                .ok()
                .and_then(|s| u8::from_str_radix(s, 16).ok())
                .map(|b| k[i] = b)
                .is_some()
        });
        if ok && !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// Klucz jako tekst "0x..." (wielkie litery).
pub fn hex(key: &Key) -> String {
    let mut s = String::from("0x");
    for b in key {
        s.push_str(&format!("{b:02X}"));
    }
    s
}

/// Odszyfrowuje `data` (długość - wielokrotność 16 B) w miejscu.
#[cfg(windows)]
pub fn decrypt(key: &Key, data: &mut [u8]) -> Result<(), String> {
    use std::sync::OnceLock;
    use windows::Win32::Security::Cryptography::*;
    if data.is_empty() {
        return Ok(());
    }
    if data.len() % 16 != 0 {
        return Err("dane AES nie są wielokrotnością 16 B".into());
    }
    // Dostawca AES (tryb ECB) jest wspólny dla wątków - tak pozwala CNG.
    static ALG: OnceLock<Option<usize>> = OnceLock::new();
    let alg = ALG.get_or_init(|| {
        // SAFETY: otwarcie dostawcy i ustawienie trybu; uchwyt żyje do końca programu.
        unsafe {
            let mut h = BCRYPT_ALG_HANDLE::default();
            if BCryptOpenAlgorithmProvider(&mut h, BCRYPT_AES_ALGORITHM, None, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0)).is_err() {
                return None;
            }
            let mode: Vec<u8> = "ChainingModeECB\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
            if BCryptSetProperty(h.into(), BCRYPT_CHAINING_MODE, &mode, 0).is_err() {
                return None;
            }
            Some(h.0 as usize)
        }
    });
    let alg = BCRYPT_ALG_HANDLE(alg.ok_or("brak dostawcy AES w Windows")? as *mut core::ffi::c_void);
    // SAFETY: klucz tworzony i niszczony w tej funkcji; bufory należą do niej.
    unsafe {
        let mut k = BCRYPT_KEY_HANDLE::default();
        BCryptGenerateSymmetricKey(alg, &mut k, None, key, 0).ok().map_err(|e| e.message())?;
        let input = data.to_vec();
        let mut written = 0u32;
        let r = BCryptDecrypt(k, Some(&input), None, None, Some(data), &mut written, BCRYPT_FLAGS(0));
        let _ = BCryptDestroyKey(k);
        r.ok().map_err(|e| e.message())?;
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn decrypt(_key: &Key, _data: &mut [u8]) -> Result<(), String> {
    Err("AES: Windows".into())
}

/// Odszyfrowana kopia `data` (dopełnionej do 16 B zerami).
pub fn decrypted(key: &Key, data: &[u8]) -> Result<Vec<u8>, String> {
    let mut v = data.to_vec();
    v.resize(align(v.len()), 0);
    decrypt(key, &mut v)?;
    Ok(v)
}

/// Długość wyrównana do bloku AES.
pub fn align(n: usize) -> usize {
    (n + 15) & !15
}

/// Znane klucze (wszystkich gier) - wczytane ze stanu strony shaderów.
static KEYS: RwLock<Option<Vec<Key>>> = RwLock::new(None);

/// Klucze zapisane dla gier; czytane raz, do `reload`.
pub fn keys() -> Vec<Key> {
    if let Some(k) = KEYS.read().ok().and_then(|k| k.clone()) {
        return k;
    }
    let all: Vec<Key> = super::state::load().aes.values().flat_map(|t| parse_keys(t)).collect();
    if let Ok(mut k) = KEYS.write() {
        *k = Some(all.clone());
    }
    all
}

/// Szyfrowanie (tylko testy: budowa zaszyfrowanych paczek).
#[cfg(all(test, windows))]
pub fn encrypt(key: &Key, data: &mut [u8]) {
    use windows::Win32::Security::Cryptography::*;
    // SAFETY: jak w `decrypt`; dostawca i klucz zamykane tutaj.
    unsafe {
        let mut h = BCRYPT_ALG_HANDLE::default();
        BCryptOpenAlgorithmProvider(&mut h, BCRYPT_AES_ALGORITHM, None, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0)).ok().unwrap();
        let mode: Vec<u8> = "ChainingModeECB\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        BCryptSetProperty(h.into(), BCRYPT_CHAINING_MODE, &mode, 0).ok().unwrap();
        let mut k = BCRYPT_KEY_HANDLE::default();
        BCryptGenerateSymmetricKey(h, &mut k, None, key, 0).ok().unwrap();
        let input = data.to_vec();
        let mut written = 0u32;
        BCryptEncrypt(k, Some(&input), None, None, Some(data), &mut written, BCRYPT_FLAGS(0)).ok().unwrap();
        let _ = BCryptDestroyKey(k);
        let _ = BCryptCloseAlgorithmProvider(h, 0);
    }
}

/// Ustawia znane klucze (tylko testy).
#[cfg(test)]
pub fn set_keys(keys: Vec<Key>) {
    if let Ok(mut k) = KEYS.write() {
        *k = Some(keys);
    }
}

/// Po zmianie zapisanych kluczy.
pub fn reload() {
    if let Ok(mut k) = KEYS.write() {
        *k = None;
    }
}

// ------------------------------------------------- sprawdzenie klucza na grze

/// Co w grze sprawdza klucz: początek zaszyfrowanego indeksu `.pak`
/// (16 B: długość i początek punktu montowania "../../../") albo pierwszy
/// skompresowany blok zaszyfrowanego kontenera IoStore.
pub enum Probe {
    PakIndex(Vec<u8>),
    TocBlock { raw: Vec<u8>, len: usize, method: String, size: usize },
}

impl Probe {
    /// Czy `key` otwiera ten plik.
    pub fn opens(&self, key: &Key) -> bool {
        match self {
            Probe::PakIndex(head) => decrypted(key, head).is_ok_and(|d| index_head_ok(&d)),
            Probe::TocBlock { raw, len, method, size } => decrypted(key, raw)
                .ok()
                .and_then(|d| super::unreal::decompress(method, &d[..(*len).min(d.len())], *size, None).ok())
                .is_some_and(|out| out.len() == *size),
        }
    }
}

/// Odszyfrowany początek indeksu `.pak`: FString punktu montowania.
pub fn index_head_ok(d: &[u8]) -> bool {
    if d.len() < 8 {
        return false;
    }
    let n = i32::from_le_bytes(d[..4].try_into().unwrap());
    match n {
        // ASCII: "../../../" albo "/".
        1..=1024 => d[4] == b'.' || d[4] == b'/',
        // UTF-16.
        -1024..=-1 => (d[4] == b'.' || d[4] == b'/') && d[5] == 0,
        _ => false,
    }
}

/// Próbki do sprawdzenia klucza w folderze gry (najwyżej kilka plików).
pub fn probes(game: &Path) -> Vec<Probe> {
    let mut out = Vec::new();
    for pak in paks(game) {
        if let Some(head) = super::unreal::pak_index_head(&pak) {
            out.push(Probe::PakIndex(head));
        }
        if out.len() >= 2 {
            return out;
        }
    }
    for toc in super::unreal::tocs(game) {
        if let Some(p) = super::unreal::Toc::probe(&toc) {
            out.push(p);
            break;
        }
    }
    out
}

/// Pliki `.pak` gry w folderach Paks.
fn paks(game: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth > 0 {
                    walk(&p, depth - 1, out);
                }
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pak"))
                && p.parent().and_then(|d| d.file_name()).is_some_and(|n| n.eq_ignore_ascii_case("paks"))
            {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(game, 5, &mut out);
    out.sort();
    out
}

/// Czy `key` otwiera zaszyfrowane pliki gry.
pub fn opens_game(game: &Path, key: &Key) -> bool {
    probes(game).iter().any(|p| p.opens(key))
}

/// Plik .exe gry Unreal z kodem (i kluczem): największy .exe w
/// `<projekt>\Binaries\Win64` (zwykle `*-Win64-Shipping.exe`).
pub fn game_exe(game: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: u32, best: &mut Option<(u64, PathBuf)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth > 0 {
                    walk(&p, depth - 1, best);
                }
                continue;
            }
            let in_win64 = p.parent().and_then(|d| d.file_name()).is_some_and(|n| n.eq_ignore_ascii_case("win64"));
            if in_win64 && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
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

// ------------------------------------------------- szukanie klucza w .exe

/// Sekcja pliku PE.
#[derive(Clone, Debug)]
struct Section {
    name: String,
    va: u64,
    raw_size: u64,
    raw_at: u64,
    exec: bool,
}

/// Sekcje pliku PE (nagłówki czytane z początku pliku).
fn sections(f: &mut File) -> Option<Vec<Section>> {
    let mut head = vec![0u8; 4096];
    f.seek(SeekFrom::Start(0)).ok()?;
    let n = f.read(&mut head).ok()?;
    head.truncate(n);
    let u16_at = |o: usize| head.get(o..o + 2).map(|b| u16::from_le_bytes(b.try_into().unwrap()));
    let u32_at = |o: usize| head.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    if head.get(..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(0x3C)? as usize;
    if head.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let count = u16_at(pe + 6)? as usize;
    let opt = u16_at(pe + 20)? as usize;
    let table = pe + 24 + opt;
    let mut out = Vec::new();
    for i in 0..count {
        let s = table + i * 40;
        let raw = head.get(s..s + 40)?;
        let end = raw[..8].iter().position(|&c| c == 0).unwrap_or(8);
        out.push(Section {
            name: String::from_utf8_lossy(&raw[..end]).into_owned(),
            va: u32_at(s + 12)? as u64,
            raw_size: u32_at(s + 16)? as u64,
            raw_at: u32_at(s + 20)? as u64,
            exec: u32_at(s + 36)? & 0x2000_0000 != 0,
        });
    }
    Some(out)
}

/// Co ukrywa kod pliku przed statycznym szukaniem: SteamStub, Themida,
/// VMProtect, Enigma albo większość kodu poza `.text` (układ Denuvo).
fn protector(sections: &[Section]) -> Option<&'static str> {
    let has = |p: &str| sections.iter().any(|s| s.name.to_lowercase().starts_with(p));
    if has(".bind") {
        return Some("SteamStub");
    }
    if has(".themida") || has(".winlice") {
        return Some("Themida");
    }
    if has(".vmp") {
        return Some("VMProtect");
    }
    if has(".enigma") {
        return Some("Enigma");
    }
    let code: u64 = sections.iter().filter(|s| s.exec).map(|s| s.raw_size).sum();
    let text: u64 = sections.iter().filter(|s| s.name == ".text").map(|s| s.raw_size).sum();
    (text < code / 2).then_some("outside .text")
}

/// Operand pamięci bez rejestru indeksu na pozycji `p` (bajt ModRM):
/// (długość, rejestr bazowy z REX.B, przesunięcie); `None` - rejestr,
/// adres względem RIP albo z indeksem.
fn operand(b: &[u8], p: usize, rex_b: u8) -> Option<(usize, u8, i32)> {
    let modrm = *b.get(p)?;
    let (md, mut rm) = (modrm >> 6, modrm & 7);
    let mut q = p + 1;
    if md == 3 {
        return None;
    }
    if rm == 4 {
        let sib = *b.get(q)?;
        q += 1;
        if (sib >> 3) & 7 != 4 {
            return None;
        }
        rm = sib & 7;
        if md == 0 && rm == 5 {
            return None;
        }
    } else if md == 0 && rm == 5 {
        return None;
    }
    let base = rm | (rex_b << 3);
    let disp = match md {
        1 => {
            let d = *b.get(q)? as i8 as i32;
            q += 1;
            d
        }
        2 => {
            let d = i32::from_le_bytes(b.get(q..q + 4)?.try_into().ok()?);
            q += 4;
            d
        }
        _ => 0,
    };
    Some((q - p, base, disp))
}

/// Wartość zapisu: bajty z instrukcji albo położenie w pliku (dane z .rdata).
#[derive(Clone)]
enum Val {
    Bytes(Vec<u8>),
    At(u64),
}

/// Wynik szukania klucza.
pub struct Found {
    pub key: Option<Key>,
    /// Jak znaleziono albo dlaczego nie (po angielsku i polsku przez `tr`).
    pub how: String,
}

const MAX_CANDIDATES: usize = 1 << 16;
const STEP: usize = 4 << 20;

/// Statyczne szukanie klucza w pliku .exe (jak AESDumpster): funkcja
/// rejestrująca klucz w Unreal (UE_REGISTER_ENCRYPTION_KEY) zapisuje 32 B
/// jako 8 × mov dword [reg+d], imm32, 4 × mov r64, imm64 + zapis, 2 ×
/// 16 B z .rdata albo (AVX) 32 B z .rdata. Każdy kandydat z sekcji kodu
/// trafia do `opens`; wygrywa pierwszy, który otwiera pliki gry. Plik jest
/// tylko czytany, po 4 MB.
pub fn scan(exe: &Path, opens: &dyn Fn(&Key) -> bool) -> Found {
    use crate::i18n::tr;
    let not = |pl: &'static str, en: &'static str| Found { key: None, how: tr(pl, en).to_owned() };
    let Ok(mut f) = File::open(exe) else {
        return not("nie można otworzyć pliku .exe", "the .exe file cannot be opened");
    };
    let Some(secs) = sections(&mut f) else {
        return not("to nie jest plik programu Windows (PE)", "not a Windows program file (PE)");
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut rf = File::open(exe).ok();
    let mut at_file = |off: u64, size: usize| -> Vec<u8> {
        let mut b = vec![0u8; size];
        if let Some(f) = rf.as_mut() {
            if f.seek(SeekFrom::Start(off)).is_ok() {
                let _ = f.read(&mut b);
            }
        }
        b
    };
    let file_of = |rva: i64| -> u64 {
        secs.iter()
            .find(|s| s.raw_size > 0 && rva >= s.va as i64 && rva < (s.va + s.raw_size) as i64)
            .map(|s| s.raw_at + (rva - s.va as i64) as u64)
            .unwrap_or(0)
    };
    let mut tried: HashSet<Key> = HashSet::new();
    let mut found: Option<Key> = None;
    let mut pattern = "";
    let mut unread = len as i64;
    let mut buf = vec![0u8; STEP + 64];

    for s in secs.iter().filter(|s| s.exec) {
        let mut stores: Vec<(u64, usize, u8, i32, Val)> = Vec::new();
        let mut regs: [(u64, Option<[u8; 8]>); 16] = [(0, None); 16];
        let mut xmms: [(u64, u64, usize); 16] = [(0, 0, 0); 16];
        let end = s.raw_at + s.raw_size;
        let mut at = s.raw_at;
        'chunks: while at < end && found.is_none() && tried.len() < MAX_CANDIDATES && unread >= 0 {
            let span = (STEP as u64).min(end - at) as usize;
            if f.seek(SeekFrom::Start(at)).is_err() {
                break;
            }
            let mut got = 0;
            while got < span + 64 {
                match f.read(&mut buf[got..span + 64]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => got += n,
                }
            }
            if got == 0 {
                break;
            }
            unread -= span as i64;
            let last = (STEP as u64).min(end - 1 - at) as usize;
            let mut i = 1usize;
            while i <= last && i + 16 < got {
                if found.is_some() || tried.len() >= MAX_CANDIDATES {
                    break 'chunks;
                }
                let pos = at + i as u64;
                let b0 = buf[i];
                // Zapis: dopisuje do listy i składa 32 B z sąsiednich zapisów
                // tej samej bazy.
                let mut store = |pos: u64, size: usize, base: u8, disp: i32, val: Val, how: &'static str| {
                    stores.retain(|x| pos - x.0 <= 160);
                    stores.push((pos, size, base, disp, val));
                    let mut mine: HashMap<i32, Val> = HashMap::new();
                    for x in stores.iter().filter(|x| x.1 == size && x.2 == base) {
                        mine.insert(x.3, x.4.clone());
                    }
                    let n = 32 / size as i32;
                    let starts: Vec<i32> = mine.keys().copied().filter(|d| *d <= disp && disp < d + 32).collect();
                    for d0 in starts {
                        if !(0..n).all(|k| mine.contains_key(&(d0 + k * size as i32))) {
                            continue;
                        }
                        let mut k = Vec::with_capacity(32);
                        for j in 0..n {
                            match &mine[&(d0 + j * size as i32)] {
                                Val::Bytes(b) => k.extend_from_slice(b),
                                Val::At(off) => k.extend(at_file(*off, size)),
                            }
                        }
                        let Ok(key) = <[u8; 32]>::try_from(k.as_slice()) else { continue };
                        // Prawdziwy klucz to losowe bajty.
                        let distinct = key.iter().collect::<HashSet<_>>().len();
                        if distinct < 16 || !tried.insert(key) {
                            continue;
                        }
                        if opens(&key) {
                            found = Some(key);
                            pattern = how;
                            return;
                        }
                    }
                };
                if b0 == 0xC7 {
                    // mov dword [baza+d], imm32 (opcjonalny REX.B, bez REX.W/X).
                    let rex = if buf[i - 1] & 0xF0 == 0x40 { buf[i - 1] } else { 0 };
                    let prefixes: &[u8] = if rex == 0 { &[0] } else { &[rex, 0] };
                    for &r in prefixes {
                        if r & 0x0A == 0 && (buf[i + 1] >> 3) & 7 == 0 {
                            if let Some((ml, base, disp)) = operand(&buf, i + 1, r & 1) {
                                let v = buf[i + 1 + ml..i + 5 + ml].to_vec();
                                store(pos, 4, base, disp, Val::Bytes(v), "8 x mov dword, imm32");
                            }
                        }
                    }
                } else if (b0 == 0x48 || b0 == 0x49) && (0xB8..=0xBF).contains(&buf[i + 1]) {
                    // mov r64, imm64
                    let r = ((buf[i + 1] - 0xB8) | ((b0 & 1) << 3)) as usize;
                    regs[r] = (pos, Some(buf[i + 2..i + 10].try_into().unwrap()));
                } else if matches!(b0, 0x48 | 0x49 | 0x4C | 0x4D) && buf[i + 1] == 0x89 {
                    // mov qword [baza+d], r64
                    let src = (((buf[i + 2] >> 3) & 7) | ((b0 & 4) << 1)) as usize;
                    if let (Some(v), true) = (regs[src].1, pos - regs[src].0 < 48) {
                        if let Some((_, base, disp)) = operand(&buf, i + 2, b0 & 1) {
                            store(pos, 8, base, disp, Val::Bytes(v.to_vec()), "4 x mov qword, imm64");
                        }
                    }
                } else if b0 == 0x0F
                    || (matches!(b0, 0x66 | 0xF3) && (buf[i + 1] == 0x0F || (buf[i + 1] & 0xF0 == 0x40 && buf[i + 2] == 0x0F)))
                    || (b0 & 0xF0 == 0x40 && buf[i + 1] == 0x0F)
                {
                    let mut j = i + usize::from(matches!(b0, 0x66 | 0xF3));
                    let rex = if buf[j] & 0xF0 == 0x40 {
                        j += 1;
                        buf[j - 1]
                    } else {
                        0
                    };
                    if buf[j] == 0x0F {
                        let (op, modrm) = (buf[j + 1], buf[j + 2]);
                        let x = (((modrm >> 3) & 7) | ((rex & 4) << 1)) as usize;
                        if matches!(op, 0x10 | 0x28 | 0x6F) && modrm & 0xC7 == 0x05 {
                            // movups/movaps/movdqu/movdqa xmm, [rip+rel32]
                            let rel = i32::from_le_bytes(buf[j + 3..j + 7].try_into().unwrap()) as i64;
                            let rva = s.va as i64 + (pos - s.raw_at) as i64 + (j + 7 - i) as i64 + rel;
                            xmms[x] = (pos, file_of(rva), 16);
                        } else if matches!(op, 0x11 | 0x29 | 0x7F)
                            && modrm & 0xC0 != 0xC0
                            && xmms[x].1 > 0
                            && xmms[x].2 == 16
                            && pos - xmms[x].0 < 64
                        {
                            if let Some((_, base, disp)) = operand(&buf, j + 2, rex & 1) {
                                store(pos, 16, base, disp, Val::At(xmms[x].1), "2 x 16 bytes from .rdata");
                            }
                        }
                    }
                } else if b0 == 0xC5 || b0 == 0xC4 {
                    // VEX: vmovups/vmovaps/vmovdqu/vmovdqa, xmm albo ymm.
                    let three = b0 == 0xC4;
                    let p2 = buf[i + if three { 2 } else { 1 }];
                    if !((three && buf[i + 1] & 0x1F != 1) || (p2 >> 3) & 0xF != 0xF) {
                        let j = i + if three { 3 } else { 2 };
                        let (op, modrm) = (buf[j], buf[j + 1]);
                        let x = (((modrm >> 3) & 7) | ((!buf[i + 1] >> 4) & 8)) as usize;
                        let size = if p2 & 4 != 0 { 32 } else { 16 };
                        if matches!(op, 0x10 | 0x28 | 0x6F) && modrm & 0xC7 == 0x05 {
                            let rel = i32::from_le_bytes(buf[j + 2..j + 6].try_into().unwrap()) as i64;
                            let rva = s.va as i64 + (pos - s.raw_at) as i64 + (j + 6 - i) as i64 + rel;
                            xmms[x] = (pos, file_of(rva), size);
                        } else if matches!(op, 0x11 | 0x29 | 0x7F)
                            && modrm & 0xC0 != 0xC0
                            && xmms[x].1 > 0
                            && xmms[x].2 == size
                            && pos - xmms[x].0 < 64
                        {
                            let rex_b = if three { (!buf[i + 1] >> 5) & 1 } else { 0 };
                            if let Some((_, base, disp)) = operand(&buf, j + 1, rex_b) {
                                let how = if size == 16 { "2 x 16 bytes from .rdata" } else { "32 bytes from .rdata" };
                                store(pos, size, base, disp, Val::At(xmms[x].1), how);
                            }
                        }
                    }
                }
                i += 1;
            }
            at += STEP as u64;
        }
        if found.is_some() {
            break;
        }
    }
    if let Some(key) = found {
        return Found {
            key: Some(key),
            how: crate::trf!("znaleziony w pliku .exe ({pattern})", "found in the .exe ({pattern})"),
        };
    }
    let how = if tried.len() >= MAX_CANDIDATES || unread < 0 {
        crate::trf!(
            "nie znaleziono: szukanie przerwane na limicie ({} kandydatów)",
            "not found: the search stopped at its limit ({} candidates)",
            tried.len()
        )
    } else {
        match protector(&secs) {
            None => crate::trf!(
                "nie znaleziono w kodzie pliku .exe ({} kandydatów)",
                "not found in the .exe's code ({} candidates)",
                tried.len()
            ),
            Some("outside .text") => crate::trf!(
                "nie znaleziono: plik .exe wygląda na chroniony (np. Denuvo) - klucza nie widać bez uruchomienia gry",
                "not found: the .exe looks protected (e.g. Denuvo) - the key cannot be seen without running the game"
            ),
            Some(by) => crate::trf!(
                "nie znaleziono: plik .exe chroni {by} - klucza nie widać bez uruchomienia gry",
                "not found: the .exe is protected by {by} - the key cannot be seen without running the game"
            ),
        }
    };
    Found { key: None, how }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_from_text() {
        let k = "0x" .to_owned() + &"AB".repeat(32);
        assert_eq!(parse_keys(&k), vec![[0xAB; 32]]);
        // Bez "0x", małe litery, z GUID kontenera przed kluczem, puste wiersze.
        let text = format!(
            "\n{}\n{{A1B2C3D4-0000-1111-2222-333344445555}}: 0x{}\n00000000000000000000000000000000:{}\nzły wiersz\n",
            "cd".repeat(32),
            "EF".repeat(32),
            "01".repeat(32)
        );
        assert_eq!(parse_keys(&text), vec![[0xCD; 32], [0xEF; 32], [0x01; 32]]);
        assert!(parse_keys("0x1234").is_empty());
        assert_eq!(hex(&[0xAB; 32]), k);
    }

    /// Wektor FIPS-197 (C.3, AES-256).
    #[cfg(windows)]
    #[test]
    fn aes256_known_answer() {
        let key: Key = core::array::from_fn(|i| i as u8);
        let mut block = [0x8e, 0xa2, 0xb7, 0xca, 0x51, 0x67, 0x45, 0xbf, 0xea, 0xfc, 0x49, 0x90, 0x4b, 0x49, 0x60, 0x89];
        decrypt(&key, &mut block).unwrap();
        assert_eq!(block, [0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]);
        // ECB: dwa bloki niezależnie.
        let mut two = [block, block].concat();
        assert!(decrypt(&key, &mut two[..15]).is_err());
    }

    #[test]
    fn index_head() {
        let mut h = vec![10, 0, 0, 0];
        h.extend_from_slice(b"../../../\0xxx");
        assert!(index_head_ok(&h));
        assert!(!index_head_ok(&[0x55; 16]));
    }

    #[test]
    fn memory_operands() {
        // [rax+0x10] (mod 01, rm 000), [rsp+8] przez SIB, [rip+rel32] - nie.
        assert_eq!(operand(&[0x40, 0x10], 0, 0), Some((2, 0, 0x10)));
        assert_eq!(operand(&[0x44, 0x24, 0x08], 0, 0), Some((3, 4, 8)));
        assert_eq!(operand(&[0x05, 0, 0, 0, 0], 0, 0), None);
        assert_eq!(operand(&[0xC0], 0, 0), None);
        // REX.B: r9.
        assert_eq!(operand(&[0x81, 0x20, 0, 0, 0], 0, 1), Some((5, 9, 0x20)));
    }

    /// Gry Unreal z zaszyfrowanymi paczkami na tym komputerze: szukanie klucza
    /// w pliku .exe i odczyt gry z kluczem (tylko odczyt):
    /// `cargo test ue_aes_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn ue_aes_live() {
        for g in super::super::games::find_all() {
            let info = super::super::engine::inspect(&g.dir);
            if !info.aes {
                continue;
            }
            let exe = game_exe(&g.dir);
            eprintln!("== {} ({}) exe {:?}", g.name, g.dir.display(), exe);
            let Some(exe) = exe else { continue };
            let t = std::time::Instant::now();
            let found = scan(&exe, &|k| opens_game(&g.dir, k));
            eprintln!("   {} in {:.1} s", found.how, t.elapsed().as_secs_f32());
            if let Some(k) = found.key {
                if let Ok(mut keys) = KEYS.write() {
                    *keys = Some(vec![k]);
                }
                let after = super::super::engine::inspect(&g.dir);
                eprintln!("   with key: encrypted {}, api {:?}, plan {:?}", after.encrypted, after.api, super::super::plan(&after));
                reload();
            }
        }
    }

    /// Kod jak w Unreal: 8 × mov dword [rcx+d], imm32 w małym pliku PE.
    #[test]
    fn finds_key_stored_as_dwords() {
        let key: Key = core::array::from_fn(|i| (i as u8).wrapping_mul(37).wrapping_add(11));
        let mut code = vec![0x90u8; 32];
        for k in 0..8 {
            // C7 41 dd imm32 = mov dword [rcx+dd], imm32
            code.extend_from_slice(&[0xC7, 0x41, (k * 4) as u8]);
            code.extend_from_slice(&key[k * 4..k * 4 + 4]);
        }
        code.extend_from_slice(&[0xC3; 128]);
        // Nagłówek PE: jedna sekcja .text z kodem.
        let mut pe = vec![0u8; 0x200];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3C] = 0x40;
        pe[0x40..0x44].copy_from_slice(b"PE\0\0");
        pe[0x46] = 1; // liczba sekcji
        pe[0x54] = 0; // rozmiar nagłówka opcjonalnego = 0
        let s = 0x40 + 24;
        pe[s..s + 5].copy_from_slice(b".text");
        pe[s + 12..s + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[s + 16..s + 20].copy_from_slice(&(code.len() as u32).to_le_bytes());
        pe[s + 20..s + 24].copy_from_slice(&0x200u32.to_le_bytes());
        pe[s + 36..s + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes());
        pe.extend_from_slice(&code);
        let path = std::env::temp_dir().join(format!("tc-aes-scan-{}.exe", std::process::id()));
        std::fs::write(&path, &pe).unwrap();
        let found = scan(&path, &|k| *k == key);
        let _ = std::fs::remove_file(&path);
        assert_eq!(found.key, Some(key), "{}", found.how);
    }
}
