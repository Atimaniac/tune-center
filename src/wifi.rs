//! Wi-Fi na czas gry: bez szukania innych sieci.
//!
//! Połączona karta Wi-Fi co jakiś czas sama szuka sieci w okolicy. Zmienia
//! wtedy na chwilę kanał i pakiety gry czekają. Windows ma na to dwie
//! udokumentowane opcje interfejsu (WlanSetInterface): tryb strumieniowania
//! multimediów i skanowanie w tle. Program włącza pierwszą, wyłącza drugą i
//! po grze przywraca poprzednie wartości. Sterownik karty może tego nie
//! obsługiwać - dlatego każdy zapis jest sprawdzany odczytem.

use std::ffi::c_void;

type Handle = isize;
type Guid = [u8; 16];

const BACKGROUND_SCAN: i32 = 2;
const MEDIA_STREAMING: i32 = 3;
/// Stan interfejsu: połączony.
const CONNECTED: u32 = 1;

struct Api {
    open: unsafe extern "system" fn(u32, *const c_void, *mut u32, *mut Handle) -> u32,
    close: unsafe extern "system" fn(Handle, *const c_void) -> u32,
    list: unsafe extern "system" fn(Handle, *const c_void, *mut *mut u8) -> u32,
    get: unsafe extern "system" fn(Handle, *const Guid, i32, *const c_void, *mut u32, *mut *mut c_void, *mut u32) -> u32,
    set: unsafe extern "system" fn(Handle, *const Guid, i32, u32, *const c_void, *const c_void) -> u32,
    free: unsafe extern "system" fn(*mut c_void),
}

/// Funkcje z wlanapi.dll - biblioteki może nie być (Windows Server).
fn api() -> Option<&'static Api> {
    static API: std::sync::OnceLock<Option<Api>> = std::sync::OnceLock::new();
    API.get_or_init(|| {
        use windows::core::{s, w};
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
        // SAFETY: biblioteka systemowa; typy funkcji zgodne z wlanapi.h.
        unsafe {
            let lib = LoadLibraryExW(w!("wlanapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            Some(Api {
                open: std::mem::transmute(GetProcAddress(lib, s!("WlanOpenHandle"))?),
                close: std::mem::transmute(GetProcAddress(lib, s!("WlanCloseHandle"))?),
                list: std::mem::transmute(GetProcAddress(lib, s!("WlanEnumInterfaces"))?),
                get: std::mem::transmute(GetProcAddress(lib, s!("WlanQueryInterface"))?),
                set: std::mem::transmute(GetProcAddress(lib, s!("WlanSetInterface"))?),
                free: std::mem::transmute(GetProcAddress(lib, s!("WlanFreeMemory"))?),
            })
        }
    })
    .as_ref()
}

/// Połączone interfejsy z listy WLAN_INTERFACE_INFO_LIST: liczba (u32), indeks
/// (u32), a potem po 532 bajty: GUID, opis (256 znaków UTF-16), stan (u32).
fn connected(list: &[u8]) -> Vec<Guid> {
    let count = list.get(..4).and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes) as usize;
    (0..count)
        .filter_map(|i| {
            let one = list.get(8 + i * 532..8 + (i + 1) * 532)?;
            let state = u32::from_le_bytes(one[528..532].try_into().ok()?);
            (state == CONNECTED).then(|| one[..16].try_into().ok()).flatten()
        })
        .collect()
}

struct Client(Handle, &'static Api);

impl Client {
    fn open() -> Option<Self> {
        let api = api()?;
        let (mut version, mut handle) = (0, 0);
        // SAFETY: wersja 2 (Windows Vista i nowsze), wskaźniki na zmienne lokalne.
        (unsafe { (api.open)(2, std::ptr::null(), &mut version, &mut handle) } == 0).then_some(Self(handle, api))
    }

    fn connected(&self) -> Vec<Guid> {
        let mut data = std::ptr::null_mut();
        // SAFETY: listę przydziela Windows; długość wynika z pierwszego pola, pamięć zwalniana niżej.
        unsafe {
            if (self.1.list)(self.0, std::ptr::null(), &mut data) != 0 || data.is_null() {
                return Vec::new();
            }
            let count = std::ptr::read_unaligned(data.cast::<u32>()).min(16) as usize;
            let found = connected(std::slice::from_raw_parts(data, 8 + count * 532));
            (self.1.free)(data.cast());
            found
        }
    }

    fn get(&self, card: &Guid, what: i32) -> Option<bool> {
        let (mut size, mut data) = (0u32, std::ptr::null_mut());
        // SAFETY: jak wyżej; wartość to BOOL (4 bajty).
        unsafe {
            if (self.1.get)(self.0, card, what, std::ptr::null(), &mut size, &mut data, std::ptr::null_mut()) != 0 || data.is_null() {
                return None;
            }
            let v = (size >= 4).then(|| std::ptr::read_unaligned(data.cast::<i32>()) != 0);
            (self.1.free)(data);
            v
        }
    }

    /// Ustawia i sprawdza odczytem.
    fn set(&self, card: &Guid, what: i32, on: bool) -> bool {
        let v = on as i32;
        // SAFETY: wskaźnik na BOOL z podanym rozmiarem.
        unsafe { (self.1.set)(self.0, card, what, 4, (&v as *const i32).cast(), std::ptr::null()) == 0 && self.get(card, what) == Some(on) }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // SAFETY: uchwyt z WlanOpenHandle.
        unsafe { (self.1.close)(self.0, std::ptr::null()) };
    }
}

/// Wi-Fi bez skanowania; poprzednie wartości wracają w Drop. Uchwyt zostaje
/// otwarty przez całą grę, bo Windows może cofnąć ustawienia po jego zamknięciu.
pub struct Quiet {
    client: Client,
    /// Karta, opcja i wartość do przywrócenia.
    changed: Vec<(Guid, i32, bool)>,
}

impl Quiet {
    /// `None`, gdy żadna karta Wi-Fi nie jest połączona. Błąd: sterownik nie
    /// przyjął żadnej z opcji.
    pub fn start() -> Option<Result<Self, String>> {
        let client = Client::open()?;
        let cards = client.connected();
        if cards.is_empty() {
            return None;
        }
        let (mut changed, mut already) = (Vec::new(), false);
        for card in cards {
            for (what, want) in [(MEDIA_STREAMING, true), (BACKGROUND_SCAN, false)] {
                match client.get(&card, what) {
                    Some(v) if v == want => already = true,
                    Some(v) if client.set(&card, what, want) => changed.push((card, what, v)),
                    _ => {}
                }
            }
        }
        if changed.is_empty() && !already {
            return Some(Err(crate::i18n::tr("sterownik Wi-Fi nie pozwala wyłączyć skanowania", "the Wi-Fi driver does not allow turning scanning off").to_owned()));
        }
        Some(Ok(Self { client, changed }))
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        for (card, what, v) in self.changed.drain(..) {
            self.client.set(&card, what, v);
        }
    }
}

#[cfg(test)]
fn in_use() -> bool {
    Client::open().is_some_and(|c| !c.connected().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_list() {
        let card = |id: u8, state: u32| {
            let mut c = vec![0u8; 532];
            c[0] = id;
            c[528..].copy_from_slice(&state.to_le_bytes());
            c
        };
        let list = [vec![2, 0, 0, 0, 0, 0, 0, 0], card(7, 4), card(9, 1)].concat();
        let found = connected(&list);
        assert_eq!((found.len(), found[0][0]), (1, 9));
        // Ucięta lista i brak kart.
        assert!(connected(&list[..600]).is_empty());
        assert!(connected(&[0; 8]).is_empty() && connected(&[]).is_empty());
    }

    /// Włączenie i powrót na karcie tego komputera:
    /// `cargo test wifi_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn wifi_live() {
        let state = || {
            let c = Client::open()?;
            Some(c.connected().iter().map(|g| (c.get(g, MEDIA_STREAMING), c.get(g, BACKGROUND_SCAN))).collect::<Vec<_>>())
        };
        let before = state();
        println!("Wi-Fi w użyciu: {}, stan {before:?}", in_use());
        match Quiet::start() {
            None => println!("brak połączenia Wi-Fi"),
            Some(Err(e)) => println!("{e}"),
            Some(Ok(q)) => {
                println!("w grze: {:?}, zmian {}", state(), q.changed.len());
                drop(q);
                assert_eq!(state(), before);
            }
        }
    }
}
