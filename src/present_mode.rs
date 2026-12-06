//! Tryb wyświetlania klatek gry w teście FPS.
//!
//! Windows pokazuje klatkę gry na jeden z kilku sposobów:
//! - **bezpośrednio** (flip niezależny, "independent flip"): klatka gry
//!   trafia na ekran bez udziału kompozycji pulpitu (DWM) - najmniejsze
//!   opóźnienie, działa G-SYNC/FreeSync; typowe dla gry na pełnym ekranie
//!   i w oknie bez ramek, gdy nic nie zasłania gry,
//! - **pełny ekran wyłączny** (flip klasyczny): gra sama przełącza obraz -
//!   też bez kompozycji,
//! - **przez kompozycję** (flip złożony): DWM składa klatkę gry z resztą
//!   pulpitu - dodatkowa klatka opóźnienia, często bez G-SYNC; zmuszają do
//!   tego m.in. okno z ramką, nakładki rysowane nad grą, powiadomienia,
//! - **kopia** (blit): starszy model - klatka gry jest kopiowana do
//!   bufora DWM; największe opóźnienie.
//!
//! Źródła (sesja ETW pomiaru FPS): Microsoft-Windows-DxgKrnl (flip
//! klasyczny, kopia, historia prezentacji) i Microsoft-Windows-Win32k
//! (stany ramek kompozycji: czy DWM wziął ramkę gry do składania, czy
//! oddał ją do wyświetlenia bezpośrednio). Pola zdarzeń są odczytywane po
//! nazwach z opisu zdarzenia w systemie (TDH), nie po stałych przesunięciach,
//! więc zmiana układu w nowym Windows ich nie myli.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Pole zdarzenia o stałym rozmiarze: nazwa, przesunięcie w danych, rozmiar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub fields: Vec<(String, usize, usize)>,
}

impl Layout {
    /// Wartość pola liczbowego (1, 2, 4 albo 8 bajtów) z danych zdarzenia.
    pub fn uint(&self, data: &[u8], name: &str) -> Option<u64> {
        let (_, at, size) = self.fields.iter().find(|(n, ..)| n == name)?;
        let bytes = data.get(*at..at + size)?;
        Some(match size {
            1 => bytes[0] as u64,
            2 => u16::from_le_bytes(bytes.try_into().ok()?) as u64,
            4 => u32::from_le_bytes(bytes.try_into().ok()?) as u64,
            8 => u64::from_le_bytes(bytes.try_into().ok()?),
            _ => return None,
        })
    }
}

/// Rozmiar pola danego typu wejściowego TDH (`TDH_INTYPE_*`); `None` -
/// typ o zmiennej długości (napis, binarne dane), po którym przesunięcia
/// kolejnych pól są nieznane.
pub fn in_type_size(in_type: u16, pointer: usize) -> Option<usize> {
    Some(match in_type {
        2 | 3 => 1,                // INT8, UINT8
        4 | 5 => 2,                // INT16, UINT16
        6 | 7 | 8 | 13 | 20 => 4,  // INT32, UINT32, FLOAT, BOOLEAN, HEXINT32
        9 | 10 | 11 | 17 | 21 => 8, // INT64, UINT64, DOUBLE, FILETIME, HEXINT64
        16 | 22 => pointer,        // POINTER, SIZET
        15 => 16,                  // GUID
        18 => 16,                  // SYSTEMTIME
        _ => return None,
    })
}

/// Opis pola z TDH: nazwa, typ wejściowy, liczba elementów (stała) i
/// długość (stała, dla typów binarnych); `variable` - liczba albo długość
/// zależy od innego pola, `structure` - pole złożone.
#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub name: String,
    pub in_type: u16,
    pub count: u16,
    pub length: u16,
    pub variable: bool,
    pub structure: bool,
}

/// Przesunięcia pól o stałym rozmiarze, po kolei; kończy się na pierwszym
/// polu o zmiennym rozmiarze.
pub fn layout(props: &[Property], pointer: usize) -> Layout {
    let mut fields = Vec::new();
    let mut at = 0usize;
    for p in props {
        if p.variable || p.structure {
            break;
        }
        let one = match in_type_size(p.in_type, pointer) {
            Some(size) => size,
            // BINARY o stałej długości.
            None if p.in_type == 14 && p.length > 0 => p.length as usize,
            None => break,
        };
        let size = one * (p.count.max(1) as usize);
        fields.push((p.name.clone(), at, one));
        at += size;
    }
    Layout { fields }
}

/// Stany ramki kompozycji (Win32k, zdarzenie TokenStateChanged): DWM wziął
/// ramkę do wyświetlenia, ramka zeszła z ekranu, ramka odrzucona bez
/// wyświetlenia.
pub const STATE_IN_FRAME: u64 = 3;
pub const STATE_RETIRED: u64 = 5;
pub const STATE_DISCARDED: u64 = 6;

/// Sposób, w jaki klatka gry trafiła na ekran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Flip niezależny - bez kompozycji pulpitu.
    Independent,
    /// Pełny ekran wyłączny (flip klasyczny).
    Legacy,
    /// Przez kompozycję pulpitu (DWM).
    Composed,
    /// Kopia do bufora DWM (model blit).
    Copy,
}

/// Liczba klatek gry w każdym trybie i klatki odrzucone bez wyświetlenia.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modes {
    pub independent: u32,
    pub legacy: u32,
    pub composed: u32,
    pub copy: u32,
    pub dropped: u32,
}

impl Modes {
    pub fn total(&self) -> u32 {
        self.independent + self.legacy + self.composed + self.copy
    }

    pub fn count(&self, mode: Mode) -> u32 {
        match mode {
            Mode::Independent => self.independent,
            Mode::Legacy => self.legacy,
            Mode::Composed => self.composed,
            Mode::Copy => self.copy,
        }
    }

    /// Tryby z udziałem w klatkach (%), od największego; pomija tryby,
    /// których nie było.
    pub fn shares(&self) -> Vec<(Mode, f32)> {
        let total = self.total();
        if total == 0 {
            return Vec::new();
        }
        let mut out: Vec<(Mode, f32)> = [Mode::Independent, Mode::Legacy, Mode::Composed, Mode::Copy]
            .into_iter()
            .filter(|m| self.count(*m) > 0)
            .map(|m| (m, self.count(m) as f32 * 100.0 / total as f32))
            .collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out
    }

    /// Udział klatek, które przeszły przez kompozycję albo kopię (%).
    pub fn composed_pct(&self) -> f32 {
        let total = self.total();
        if total == 0 {
            0.0
        } else {
            (self.composed + self.copy) as f32 * 100.0 / total as f32
        }
    }
}

/// Klucz ramki kompozycji: powierzchnia, numer prezentacji, powiązanie.
type Token = (u64, u32, u64);

/// Zliczanie trybów wyświetlania klatek każdego procesu ze zdarzeń ETW.
#[derive(Default)]
pub struct Tracker {
    /// Ramki kompozycji: proces gry i czy jej tryb był już policzony.
    tokens: HashMap<Token, (u32, bool)>,
    modes: HashMap<u32, Modes>,
}

/// Najwięcej pamiętanych ramek (zgubione zakończenia nie mogą rosnąć bez końca).
const TOKENS_MAX: usize = 50_000;

impl Tracker {
    /// Proces `pid` oddał ramkę do kompozycji (Win32k TokenCompositionSurfaceObject).
    pub fn surface(&mut self, pid: u32, luid: u64, count: u64, bind: u64) {
        if self.tokens.len() >= TOKENS_MAX {
            self.tokens.clear();
        }
        self.tokens.insert((luid, count as u32, bind), (pid, false));
    }

    /// Zmiana stanu ramki (Win32k TokenStateChanged): przy pobraniu przez
    /// DWM liczy tryb (flip niezależny albo kompozycja), przy odrzuceniu -
    /// klatkę odrzuconą.
    /// Zwraca proces, gdy jego klatka właśnie trafiła na ekran (pierwszy
    /// stan „InFrame” tokenu).
    pub fn state(&mut self, luid: u64, count: u32, bind: u64, state: u64, independent: bool) -> Option<u32> {
        let key = (luid, count, bind);
        let (pid, counted) = self.tokens.get(&key).copied()?;
        let modes = self.modes.entry(pid).or_default();
        match state {
            STATE_IN_FRAME if !counted => {
                if independent {
                    modes.independent += 1;
                } else {
                    modes.composed += 1;
                }
                self.tokens.insert(key, (pid, true));
                return Some(pid);
            }
            STATE_DISCARDED => {
                if !counted {
                    modes.dropped += 1;
                }
                self.tokens.remove(&key);
            }
            STATE_RETIRED => {
                self.tokens.remove(&key);
            }
            _ => {}
        }
        None
    }

    /// Flip klasyczny procesu `pid` (DxgKrnl Flip) - pełny ekran wyłączny.
    pub fn legacy_flip(&mut self, pid: u32) {
        self.modes.entry(pid).or_default().legacy += 1;
    }

    /// Kopia klatki procesu `pid` do bufora DWM (DxgKrnl Blit).
    pub fn blit(&mut self, pid: u32) {
        self.modes.entry(pid).or_default().copy += 1;
    }

    /// Wszystkie procesy z zebranymi trybami (do testu na żywo).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn all(&self) -> Vec<(u32, Modes)> {
        let mut out: Vec<(u32, Modes)> = self.modes.iter().map(|(p, m)| (*p, *m)).collect();
        out.sort_by_key(|(_, m)| std::cmp::Reverse(m.total()));
        out
    }

    /// Tryby wyświetlania klatek procesu `pid`, gdy jakieś zebrano.
    pub fn modes(&self, pid: u32) -> Option<Modes> {
        self.modes.get(&pid).copied().filter(|m| m.total() > 0 || m.dropped > 0)
    }
}


#[cfg(windows)]
pub mod sys {
    use super::{layout, Property};
    use windows::core::GUID;
    use windows::Win32::System::Diagnostics::Etw::{
        TdhEnumerateManifestProviderEvents, TdhGetEventInformation, TdhGetManifestEventInformation, EVENT_DESCRIPTOR,
        EVENT_PROPERTY_INFO, EVENT_RECORD, PROVIDER_EVENT_INFO, TRACE_EVENT_INFO,
    };

    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    const PROPERTY_STRUCT: i32 = 0x1;
    const PROPERTY_PARAM_LENGTH: i32 = 0x2;
    const PROPERTY_PARAM_COUNT: i32 = 0x4;

    /// Bufor wyrównany do 8 bajtów.
    fn buffer(bytes: u32) -> Vec<u64> {
        vec![0u64; (bytes as usize).div_ceil(8).max(1)]
    }

    fn text(buf: &[u64], offset: u32) -> String {
        if offset == 0 {
            return String::new();
        }
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, buf.len() * 8) };
        let units: Vec<u16> = bytes
            .get(offset as usize..)
            .unwrap_or(&[])
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        String::from_utf16_lossy(&units)
    }

    /// Pola najwyższego poziomu z opisu zdarzenia TDH.
    fn properties(buf: &[u64]) -> Vec<Property> {
        let info = unsafe { &*(buf.as_ptr() as *const TRACE_EVENT_INFO) };
        let count = info.TopLevelPropertyCount as usize;
        let array = info.EventPropertyInfoArray.as_ptr();
        (0..count)
            .map(|i| {
                let p: &EVENT_PROPERTY_INFO = unsafe { &*array.add(i) };
                let flags = p.Flags.0;
                let structure = flags & PROPERTY_STRUCT != 0;
                let in_type = if structure { 0 } else { unsafe { p.Anonymous1.nonStructType.InType } };
                Property {
                    name: text(buf, p.NameOffset),
                    in_type,
                    count: unsafe { p.Anonymous2.count },
                    length: unsafe { p.Anonymous3.length },
                    variable: flags & (PROPERTY_PARAM_LENGTH | PROPERTY_PARAM_COUNT) != 0,
                    structure,
                }
            })
            .collect()
    }

    /// Pola zdarzenia z jego rekordu (opis z manifestu dostawcy).
    pub fn record_properties(record: &EVENT_RECORD) -> Option<Vec<Property>> {
        let mut size = 0u32;
        let status = unsafe { TdhGetEventInformation(record, None, None, &mut size) };
        if status != ERROR_INSUFFICIENT_BUFFER || size == 0 {
            return None;
        }
        let mut buf = buffer(size);
        let status = unsafe { TdhGetEventInformation(record, None, Some(buf.as_mut_ptr() as *mut TRACE_EVENT_INFO), &mut size) };
        (status == 0).then(|| properties(&buf))
    }

    /// Pola zdarzenia `id` dostawcy z jego manifestu (najnowsza wersja
    /// zdarzenia), bez żadnej sesji śledzenia - do testu `present_schema_live`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn manifest_properties(provider: &GUID, id: u16) -> Option<(u8, Vec<Property>)> {
        let mut size = 0u32;
        let _ = unsafe { TdhEnumerateManifestProviderEvents(provider, None, &mut size) };
        if size == 0 {
            return None;
        }
        let mut buf = buffer(size);
        if unsafe { TdhEnumerateManifestProviderEvents(provider, Some(buf.as_mut_ptr() as *mut PROVIDER_EVENT_INFO), &mut size) } != 0 {
            return None;
        }
        let info = unsafe { &*(buf.as_ptr() as *const PROVIDER_EVENT_INFO) };
        let list = unsafe { std::slice::from_raw_parts(info.EventDescriptorsArray.as_ptr(), info.NumberOfEvents as usize) };
        let descriptor: EVENT_DESCRIPTOR = *list.iter().filter(|d| d.Id == id).max_by_key(|d| d.Version)?;
        let mut size = 0u32;
        let _ = unsafe { TdhGetManifestEventInformation(provider, &descriptor, None, &mut size) };
        if size == 0 {
            return None;
        }
        let mut event = buffer(size);
        let status = unsafe { TdhGetManifestEventInformation(provider, &descriptor, Some(event.as_mut_ptr() as *mut TRACE_EVENT_INFO), &mut size) };
        (status == 0).then(|| (descriptor.Version, properties(&event)))
    }

    /// Układ pól z rekordu zdarzenia.
    pub fn record_layout(record: &EVENT_RECORD) -> Option<super::Layout> {
        // EVENT_HEADER_FLAG_32_BIT_HEADER = 0x20.
        let pointer = if record.EventHeader.Flags & 0x20 != 0 { 4 } else { 8 };
        record_properties(record).map(|p| layout(&p, pointer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prop(name: &str, in_type: u16) -> Property {
        Property { name: name.into(), in_type, count: 1, length: 0, variable: false, structure: false }
    }

    #[test]
    fn tracking() {
        let mut t = Tracker::default();
        // Gra 10: trzy ramki - dwie bezpośrednio, jedna przez kompozycję.
        for n in 1..=3u64 {
            t.surface(10, 7, n, 1);
        }
        t.state(7, 1, 1, STATE_IN_FRAME, true);
        t.state(7, 1, 1, STATE_IN_FRAME, true); // powtórzony stan nie liczy się drugi raz
        t.state(7, 1, 1, STATE_RETIRED, true);
        t.state(7, 2, 1, STATE_IN_FRAME, true);
        t.state(7, 3, 1, STATE_IN_FRAME, false);
        // Ramka odrzucona bez wyświetlenia i ramka nieznanego procesu.
        t.surface(10, 7, 4, 1);
        t.state(7, 4, 1, STATE_DISCARDED, false);
        t.state(9, 1, 1, STATE_IN_FRAME, true);
        // Inny proces: pełny ekran wyłączny i kopia.
        t.legacy_flip(20);
        t.legacy_flip(20);
        t.blit(20);
        let m = t.modes(10).unwrap();
        assert_eq!(m, Modes { independent: 2, composed: 1, dropped: 1, ..Default::default() });
        assert_eq!(m.total(), 3);
        let shares = m.shares();
        assert_eq!(shares[0].0, Mode::Independent);
        assert!((shares[0].1 - 66.67).abs() < 0.01);
        assert!((m.composed_pct() - 33.33).abs() < 0.01);
        let other = t.modes(20).unwrap();
        assert_eq!((other.legacy, other.copy), (2, 1));
        assert_eq!(t.modes(30), None);
        // Numer prezentacji z drugiego zdarzenia ma 32 bity.
        t.surface(11, 8, (1u64 << 32) + 5, 2);
        t.state(8, 5, 2, STATE_IN_FRAME, false);
        assert_eq!(t.modes(11).unwrap().composed, 1);
    }

    #[test]
    fn layouts() {
        let props = [prop("pDmaBuffer", 16), prop("VidPnSourceId", 8), prop("Token", 10), prop("Flag", 3), prop("Name", 1), prop("After", 8)];
        let l = layout(&props, 8);
        assert_eq!(
            l.fields,
            vec![("pDmaBuffer".into(), 0, 8), ("VidPnSourceId".into(), 8, 4), ("Token".into(), 12, 8), ("Flag".into(), 20, 1)]
        );
        let data: Vec<u8> = (0u8..24).collect();
        assert_eq!(l.uint(&data, "VidPnSourceId"), Some(u32::from_le_bytes([8, 9, 10, 11]) as u64));
        assert_eq!(l.uint(&data, "Flag"), Some(20));
        assert_eq!(l.uint(&data, "Name"), None);
        assert_eq!(l.uint(&data[..10], "Token"), None);
        // Wskaźniki 32-bitowe i tablica o stałej liczbie elementów.
        let mut arr = prop("Ids", 7);
        arr.count = 3;
        let l = layout(&[prop("p", 16), arr, prop("x", 5)], 4);
        assert_eq!(l.fields, vec![("p".into(), 0, 4), ("Ids".into(), 4, 4), ("x".into(), 16, 2)]);
        // Pole o zmiennej liczbie elementów kończy układ.
        let mut var = prop("Planes", 7);
        var.variable = true;
        assert_eq!(layout(&[prop("a", 7), var, prop("b", 7)], 8).fields.len(), 1);
    }

    /// Pola zdarzeń z manifestów tego Windows (bez sesji śledzenia):
    /// `cargo test present_schema_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn present_schema_live() {
        use windows::core::GUID;
        let dxgkrnl = GUID::from_u128(0x802EC45A_1E99_4B83_9920_87C98277BA9D);
        let win32k = GUID::from_u128(0x8C416C79_D49B_4F01_A467_E56D3AA8234C);
        for (name, guid, ids) in [
            ("DxgKrnl", dxgkrnl, &[17u16, 116, 166, 168, 171, 172, 184, 215, 252, 259, 273][..]),
            ("Win32k", win32k, &[201u16, 301][..]),
        ] {
            for id in ids {
                match sys::manifest_properties(&guid, *id) {
                    Some((version, props)) => {
                        let fields: Vec<String> = props
                            .iter()
                            .map(|p| format!("{}:{}{}{}", p.name, p.in_type, if p.count > 1 { format!("[{}]", p.count) } else { String::new() }, if p.variable { "*" } else { "" }))
                            .collect();
                        eprintln!("{name} {id} v{version}: {}", fields.join(", "));
                    }
                    None => eprintln!("{name} {id}: none"),
                }
            }
        }
    }
}
