//! Zakładka TUNE: ustawienia Windows wpływające na opóźnienia i DPC.
//!
//! Każda pozycja: odczyt stanu z systemu, przełączenie na wartość zalecaną
//! albo powrót do oryginału, sprawdzenie odczytem po zapisie. Przed pierwszą
//! zmianą danej pozycji oryginalna wartość trafia do `tune-backup.json` obok
//! programu; "Przywróć ustawienia Windows" cofa wszystko z tej kopii.
//!
//! Grupa A (udokumentowane przez Microsoft / producentów): Memory Integrity,
//! Virtual Machine Platform, karta sieciowa (Interrupt Moderation, Energy
//! Efficient Ethernet), plan zasilania (USB Selective Suspend, PCIe Link State
//! Power Management, Ultimate Performance), tryb gry. Grupa B (do sprawdzenia
//! na własnym sprzęcie): tryb MSI przerwań urządzeń, globalna rozdzielczość
//! timera, Win32PrioritySeparation. Wycofane: SystemResponsiveness (brak
//! pomiarów korzyści; zmianę zrobioną starszą wersją cofa "Przywróć").
//! Celowo pominięte: `bcdedit useplatformclock/disabledynamictick` (sprzeczne
//! wyniki, problemy z myszą) i `NetworkThrottlingIndex` (więcej przerwań).

use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

// ------------------------------------------------------------------ rejestr

#[cfg(windows)]
pub(crate) mod reg {
    pub type Hkey = isize;
    pub const HKLM: Hkey = 0x8000_0002u32 as i32 as isize;
    pub const HKCU: Hkey = 0x8000_0001u32 as i32 as isize;
    const KEY_READ: u32 = 0x20019;
    const KEY_ALL: u32 = 0xF003F;
    const KEY_WOW64_64KEY: u32 = 0x0100;
    const REG_DWORD: u32 = 4;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(key: Hkey, sub: *const u16, opts: u32, sam: u32, out: *mut Hkey) -> i32;
        fn RegCreateKeyExW(
            key: Hkey,
            sub: *const u16,
            reserved: u32,
            class: *const u16,
            opts: u32,
            sam: u32,
            sec: *const u8,
            out: *mut Hkey,
            disp: *mut u32,
        ) -> i32;
        fn RegQueryValueExW(
            key: Hkey,
            name: *const u16,
            reserved: *mut u32,
            kind: *mut u32,
            data: *mut u8,
            len: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            key: Hkey,
            name: *const u16,
            reserved: u32,
            kind: u32,
            data: *const u8,
            len: u32,
        ) -> i32;
        fn RegDeleteValueW(key: Hkey, name: *const u16) -> i32;
        fn RegCloseKey(key: Hkey) -> i32;
        fn RegEnumKeyExW(
            key: Hkey,
            index: u32,
            name: *mut u16,
            name_len: *mut u32,
            reserved: *mut u32,
            class: *mut u16,
            class_len: *mut u32,
            time: *mut core::ffi::c_void,
        ) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct Key(Hkey);
    impl Drop for Key {
        fn drop(&mut self) {
            unsafe { RegCloseKey(self.0) };
        }
    }

    fn open(root: Hkey, path: &str, write: bool) -> Option<Key> {
        let mut out = 0;
        let sam = if write { KEY_ALL } else { KEY_READ } | KEY_WOW64_64KEY;
        let p = wide(path);
        (unsafe { RegOpenKeyExW(root, p.as_ptr(), 0, sam, &mut out) } == 0).then_some(Key(out))
    }

    /// Wartość DWORD; `None`, gdy brak klucza albo wartości.
    pub fn get_dword(root: Hkey, path: &str, name: &str) -> Option<u32> {
        let key = open(root, path, false)?;
        let n = wide(name);
        let mut kind = 0u32;
        let mut data = 0u32;
        let mut len = 4u32;
        let r = unsafe {
            RegQueryValueExW(
                key.0,
                n.as_ptr(),
                std::ptr::null_mut(),
                &mut kind,
                &mut data as *mut u32 as *mut u8,
                &mut len,
            )
        };
        (r == 0 && kind == REG_DWORD).then_some(data)
    }

    /// Zapisuje DWORD (`Some`) albo usuwa wartość (`None`); tworzy brakujący klucz.
    pub fn set_dword(root: Hkey, path: &str, name: &str, value: Option<u32>) -> Result<(), String> {
        let p = wide(path);
        let n = wide(name);
        let mut key = 0;
        let mut disp = 0;
        let r = unsafe {
            RegCreateKeyExW(
                root,
                p.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_ALL | KEY_WOW64_64KEY,
                std::ptr::null(),
                &mut key,
                &mut disp,
            )
        };
        if r != 0 {
            return Err(crate::trf!(
                "rejestr {path}: błąd {r}",
                "registry {path}: error {r}"
            ));
        }
        let key = Key(key);
        let r = match value {
            Some(v) => unsafe {
                RegSetValueExW(
                    key.0,
                    n.as_ptr(),
                    0,
                    REG_DWORD,
                    &v as *const u32 as *const u8,
                    4,
                )
            },
            None => match unsafe { RegDeleteValueW(key.0, n.as_ptr()) } {
                2 => 0, // już brak wartości
                r => r,
            },
        };
        if r != 0 {
            return Err(crate::trf!(
                "rejestr {path}\\{name}: błąd {r}",
                "registry {path}\\{name}: error {r}"
            ));
        }
        Ok(())
    }

    /// Zapisuje tekst REG_SZ (`Some`) albo usuwa wartość (`None`); tworzy brakujący klucz.
    pub fn set_string(
        root: Hkey,
        path: &str,
        name: &str,
        value: Option<&str>,
    ) -> Result<(), String> {
        let Some(text) = value else {
            return set_dword(root, path, name, None);
        };
        let p = wide(path);
        let n = wide(name);
        let mut key = 0;
        let mut disp = 0;
        let r = unsafe {
            RegCreateKeyExW(
                root,
                p.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_ALL | KEY_WOW64_64KEY,
                std::ptr::null(),
                &mut key,
                &mut disp,
            )
        };
        if r != 0 {
            return Err(crate::trf!(
                "rejestr {path}: błąd {r}",
                "registry {path}: error {r}"
            ));
        }
        let key = Key(key);
        let data = wide(text);
        // REG_SZ = 1; długość w bajtach razem z kończącym zerem.
        let r = unsafe {
            RegSetValueExW(
                key.0,
                n.as_ptr(),
                0,
                1,
                data.as_ptr() as *const u8,
                (data.len() * 2) as u32,
            )
        };
        if r != 0 {
            return Err(crate::trf!(
                "rejestr {path}\\{name}: błąd {r}",
                "registry {path}\\{name}: error {r}"
            ));
        }
        Ok(())
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegEnumValueW(key: isize, index: u32, name: *mut u16, len: *mut u32, reserved: *mut u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> i32;
    }

    /// Nazwy wartości klucza.
    pub fn values(root: Hkey, path: &str) -> Vec<String> {
        let Some(key) = open(root, path, false) else { return Vec::new() };
        let mut out = Vec::new();
        for i in 0.. {
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            // SAFETY: bufor nazwy z podanym rozmiarem, bez danych wartości.
            let r = unsafe { RegEnumValueW(key.0, i, buf.as_mut_ptr(), &mut len, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
            if r != 0 {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        out
    }

    /// Surowe bajty wartości dowolnego typu (do 4 KB).
    pub fn get_bytes(root: Hkey, path: &str, name: &str) -> Option<Vec<u8>> {
        let key = open(root, path, false)?;
        let n = wide(name);
        let (mut kind, mut data, mut len) = (0u32, vec![0u8; 4096], 4096u32);
        // SAFETY: bufor z podanym rozmiarem.
        let r = unsafe { RegQueryValueExW(key.0, n.as_ptr(), std::ptr::null_mut(), &mut kind, data.as_mut_ptr(), &mut len) };
        data.truncate(len as usize);
        (r == 0).then_some(data)
    }

    /// Zapisuje REG_BINARY (`Some`) albo usuwa wartość (`None`) w istniejącym kluczu.
    pub fn set_binary(root: Hkey, path: &str, name: &str, value: Option<&[u8]>) -> Result<(), String> {
        let Some(key) = open(root, path, true) else {
            return Err(crate::trf!("rejestr {path}: brak dostępu", "registry {path}: no access"));
        };
        let n = wide(name);
        let r = match value {
            // SAFETY: wskaźnik i długość z tego samego wycinka; REG_BINARY = 3.
            Some(v) => unsafe { RegSetValueExW(key.0, n.as_ptr(), 0, 3, v.as_ptr(), v.len() as u32) },
            None => match unsafe { RegDeleteValueW(key.0, n.as_ptr()) } {
                2 => 0,
                r => r,
            },
        };
        if r != 0 {
            return Err(crate::trf!("rejestr {path}\\{name}: błąd {r}", "registry {path}\\{name}: error {r}"));
        }
        Ok(())
    }

    /// Podmienia istniejącą wartość tekstową bez zmiany jej typu (REG_SZ albo
    /// REG_EXPAND_SZ) i sprawdza zapis odczytem.
    pub fn replace_string(root: Hkey, path: &str, name: &str, text: &str) -> Result<(), String> {
        let Some(key) = open(root, path, true) else {
            return Err(crate::trf!("rejestr {path}: brak dostępu", "registry {path}: no access"));
        };
        let n = wide(name);
        let mut kind = 0u32;
        let data = wide(text);
        // SAFETY: pytanie o sam typ, potem zapis bufora o podanej długości w bajtach.
        let r = unsafe {
            match RegQueryValueExW(key.0, n.as_ptr(), std::ptr::null_mut(), &mut kind, std::ptr::null_mut(), std::ptr::null_mut()) {
                0 if kind == 1 || kind == 2 => RegSetValueExW(key.0, n.as_ptr(), 0, kind, data.as_ptr() as *const u8, (data.len() * 2) as u32),
                0 => 13, // ERROR_INVALID_DATA: to nie jest tekst
                r => r,
            }
        };
        if r != 0 {
            return Err(crate::trf!("rejestr {path}\\{name}: błąd {r}", "registry {path}\\{name}: error {r}"));
        }
        if get_string(root, path, name).as_deref() != Some(text) {
            return Err(crate::trf!("{name}: zapis nie został potwierdzony odczytem", "{name}: the write was not confirmed by reading back"));
        }
        Ok(())
    }

    /// Usuwa klucz bez wartości i podkluczy; inny zostaje bez zmian.
    pub fn delete_empty(root: Hkey, path: &str) {
        #[link(name = "advapi32")]
        extern "system" {
            fn RegDeleteKeyExW(key: Hkey, sub: *const u16, sam: u32, reserved: u32) -> i32;
        }
        if exists(root, path) && values(root, path).is_empty() && subkeys(root, path).is_empty() {
            let p = wide(path);
            // SAFETY: ścieżka zakończona zerem; klucza z podkluczami system nie usunie.
            unsafe { RegDeleteKeyExW(root, p.as_ptr(), KEY_WOW64_64KEY, 0) };
        }
    }

    pub fn exists(root: Hkey, path: &str) -> bool {
        open(root, path, false).is_some()
    }

    pub fn subkeys(root: Hkey, path: &str) -> Vec<String> {
        let Some(key) = open(root, path, false) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for i in 0.. {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let r = unsafe {
                RegEnumKeyExW(
                    key.0,
                    i,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if r != 0 {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        out
    }

    pub fn get_string(root: Hkey, path: &str, name: &str) -> Option<String> {
        let key = open(root, path, false)?;
        let n = wide(name);
        let mut kind = 0u32;
        let mut buf = vec![0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        let r = unsafe {
            RegQueryValueExW(
                key.0,
                n.as_ptr(),
                std::ptr::null_mut(),
                &mut kind,
                buf.as_mut_ptr() as *mut u8,
                &mut len,
            )
        };
        // 1 REG_SZ, 2 REG_EXPAND_SZ, 7 REG_MULTI_SZ (części rozdzielone zerami).
        if r != 0 || !(kind == 1 || kind == 2 || kind == 7) {
            return None;
        }
        let s = String::from_utf16_lossy(&buf[..(len as usize / 2)]);
        Some(s.trim_end_matches('\0').to_owned())
    }
}

// ------------------------------------------------------- plan zasilania

#[cfg(windows)]
pub mod power {
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    pub struct Guid {
        d1: u32,
        d2: u16,
        d3: u16,
        d4: [u8; 8],
    }

    impl Guid {
        pub fn parse(s: &str) -> Guid {
            let h: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
            let b = |i: usize, n: usize| u64::from_str_radix(&h[i..i + n], 16).unwrap_or(0);
            let mut d4 = [0u8; 8];
            for (k, v) in d4.iter_mut().enumerate() {
                *v = b(16 + k * 2, 2) as u8;
            }
            Guid {
                d1: b(0, 8) as u32,
                d2: b(8, 4) as u16,
                d3: b(12, 4) as u16,
                d4,
            }
        }

        pub fn text(&self) -> String {
            format!(
                "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{}",
                self.d1,
                self.d2,
                self.d3,
                self.d4[0],
                self.d4[1],
                self.d4[2..]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            )
        }
    }

    #[link(name = "powrprof")]
    extern "system" {
        fn PowerGetActiveScheme(root: isize, active: *mut *mut Guid) -> u32;
        fn PowerSetActiveScheme(root: isize, scheme: *const Guid) -> u32;
        fn PowerReadACValueIndex(
            root: isize,
            scheme: *const Guid,
            sub: *const Guid,
            setting: *const Guid,
            value: *mut u32,
        ) -> u32;
        fn PowerWriteACValueIndex(
            root: isize,
            scheme: *const Guid,
            sub: *const Guid,
            setting: *const Guid,
            value: u32,
        ) -> u32;
        fn PowerDuplicateScheme(root: isize, source: *const Guid, dest: *mut *mut Guid) -> u32;
        fn PowerReadFriendlyName(
            root: isize,
            scheme: *const Guid,
            sub: *const Guid,
            setting: *const Guid,
            buf: *mut u8,
            len: *mut u32,
        ) -> u32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    }

    pub fn active() -> Option<Guid> {
        let mut p: *mut Guid = std::ptr::null_mut();
        if unsafe { PowerGetActiveScheme(0, &mut p) } != 0 || p.is_null() {
            return None;
        }
        let g = unsafe { *p };
        unsafe { LocalFree(p as *mut _) };
        Some(g)
    }

    pub fn set_active(g: &Guid) -> Result<(), String> {
        match unsafe { PowerSetActiveScheme(0, g) } {
            0 => Ok(()),
            e => Err(format!("PowerSetActiveScheme: {e}")),
        }
    }

    pub fn read_ac(sub: &Guid, setting: &Guid) -> Option<u32> {
        let scheme = active()?;
        let mut v = 0u32;
        (unsafe { PowerReadACValueIndex(0, &scheme, sub, setting, &mut v) } == 0).then_some(v)
    }

    /// Odczyt wartości (zasilanie sieciowe) z planu `scheme`.
    pub fn read_ac_in(scheme: &Guid, sub: &Guid, setting: &Guid) -> Option<u32> {
        let mut v = 0u32;
        (unsafe { PowerReadACValueIndex(0, scheme, sub, setting, &mut v) } == 0).then_some(v)
    }

    /// Zapis wartości w planie `scheme`; aktywny plan jest aktywowany ponownie,
    /// żeby zmiana zadziałała od razu.
    pub fn write_ac_in(scheme: &Guid, sub: &Guid, setting: &Guid, value: u32) -> Result<(), String> {
        match unsafe { PowerWriteACValueIndex(0, scheme, sub, setting, value) } {
            0 if active().as_ref() == Some(scheme) => set_active(scheme),
            0 => Ok(()),
            e => Err(format!("PowerWriteACValueIndex: {e}")),
        }
    }

    /// Zapisuje wartość w aktywnym planie i aktywuje go ponownie (żeby zadziałała).
    pub fn write_ac(sub: &Guid, setting: &Guid, value: u32) -> Result<(), String> {
        let scheme = active().ok_or("PowerGetActiveScheme")?;
        match unsafe { PowerWriteACValueIndex(0, &scheme, sub, setting, value) } {
            0 => set_active(&scheme),
            e => Err(format!("PowerWriteACValueIndex: {e}")),
        }
    }

    pub fn duplicate(source: &Guid) -> Result<Guid, String> {
        let mut p: *mut Guid = std::ptr::null_mut();
        match unsafe { PowerDuplicateScheme(0, source, &mut p) } {
            0 if !p.is_null() => {
                let g = unsafe { *p };
                unsafe { LocalFree(p as *mut _) };
                Ok(g)
            }
            e => Err(format!("PowerDuplicateScheme: {e}")),
        }
    }

    /// Nazwa planu (do rozpoznania istniejącego planu "Ultimate Performance").
    pub fn name(scheme: &Guid) -> String {
        let mut len = 0u32;
        unsafe {
            PowerReadFriendlyName(
                0,
                scheme,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                &mut len,
            )
        };
        if len == 0 {
            return String::new();
        }
        let mut buf = vec![0u8; len as usize];
        if unsafe {
            PowerReadFriendlyName(
                0,
                scheme,
                std::ptr::null(),
                std::ptr::null(),
                buf.as_mut_ptr(),
                &mut len,
            )
        } != 0
        {
            return String::new();
        }
        let w: Vec<u16> = buf
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&w)
            .trim_end_matches('\0')
            .to_owned()
    }
}

// ------------------------------------------------------------- pozycje

/// Grupa pozycji.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Group {
    /// Udokumentowane przez Microsoft albo producentów.
    Proven,
    /// Do sprawdzenia na własnym sprzęcie.
    Test,
}

/// Stan pozycji odczytany z systemu.
#[derive(Clone, PartialEq, Debug)]
pub enum State {
    /// Zalecana wartość jest ustawiona (z opisem bieżącej).
    Optimized(String),
    /// Wartość domyślna / inna niż zalecana (z opisem bieżącej).
    Default(String),
    /// Pozycja nie dotyczy tego komputera (z powodem).
    Unsupported(String),
    /// Nie udało się odczytać.
    Unknown(String),
}

/// Jedna pozycja w zakładce.
#[derive(Clone, Debug)]
pub struct Item {
    pub key: String,
    pub name: String,
    pub desc: &'static str,
    pub group: Group,
    pub restart: bool,
    pub state: State,
    /// Ostrzeżenie (np. procesory X3D przy planie Ultimate Performance).
    pub warning: Option<String>,
}

/// Kopia oryginalnych wartości (klucz pozycji → wartość).
#[derive(Serialize, Deserialize, Default)]
struct Backup {
    #[serde(default)]
    values: BTreeMap<String, serde_json::Value>,
}

fn backup_path() -> Option<std::path::PathBuf> {
    // TC_TUNE_BACKUP: inny plik kopii (np. zmiany zrobione testem dla
    // zainstalowanego programu).
    if let Ok(p) = std::env::var("TC_TUNE_BACKUP") {
        return Some(p.into());
    }
    Some(
        std::env::current_exe()
            .ok()?
            .parent()?
            .join("tune-backup.json"),
    )
}

fn load_backup() -> Backup {
    backup_path().map(|p| read_backup(&p)).unwrap_or_default()
}

fn read_backup(path: &std::path::Path) -> Backup {
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Kopię zmieniają wątek planów zasilania i interfejs: odczyt, zmiana i zapis
/// muszą iść razem, inaczej jeden wątek skasowałby wpis drugiego.
static BACKUP_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Zmienia kopię; `change` zwraca `false`, gdy nie ma czego zapisywać.
fn change_backup(change: impl FnOnce(&mut Backup) -> bool) {
    if let Some(p) = backup_path() {
        change_backup_at(&p, change);
    }
}

fn change_backup_at(path: &std::path::Path, change: impl FnOnce(&mut Backup) -> bool) {
    let _lock = BACKUP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Plik, którego nie da się przeczytać, zostaje obok - to jedyny zapis
    // oryginalnych ustawień Windows.
    if std::fs::read_to_string(path).is_ok_and(|s| serde_json::from_str::<Backup>(&s).is_err()) {
        let _ = std::fs::copy(path, path.with_extension("json.bad"));
    }
    let mut b = read_backup(path);
    if !change(&mut b) {
        return;
    }
    // Najpierw plik obok, potem podmiana: przerwany zapis nie niszczy kopii.
    if let Ok(s) = serde_json::to_string_pretty(&b) {
        let new = path.with_extension("json.new");
        if std::fs::write(&new, &s).is_err() || std::fs::rename(&new, path).is_err() {
            let _ = std::fs::write(path, s);
            let _ = std::fs::remove_file(&new);
        }
    }
}

/// Wpisy, które nie są pozycjami strony System: znaczniki działających planów
/// i wentylatora karty oraz identyfikator utworzonego planu zasilania.
fn internal(key: &str) -> bool {
    key == "ultimate_created" || key.ends_with("_active")
}

/// Zapamiętuje oryginał tylko przy pierwszej zmianie pozycji.
pub(crate) fn remember(key: &str, value: serde_json::Value) {
    change_backup(|b| {
        let new = !b.values.contains_key(key);
        b.values.entry(key.to_owned()).or_insert(value);
        new
    });
}

/// Zapisuje kopię pozycji, która sama łączy ją z poprzednią.
#[cfg(windows)]
pub(crate) fn replace_original(key: &str, value: serde_json::Value) {
    change_backup(|b| b.values.insert(key.to_owned(), value.clone()) != Some(value));
}

pub(crate) fn forget(key: &str) {
    change_backup(|b| b.values.remove(key).is_some());
}

pub(crate) fn original(key: &str) -> Option<serde_json::Value> {
    load_backup().values.get(key).cloned()
}

// ---- pozycje oparte na wartości DWORD w rejestrze

#[cfg(windows)]
struct RegTweak {
    key: &'static str,
    root: reg::Hkey,
    path: &'static str,
    value: &'static str,
    optimized: u32,
    /// Wartość, gdy w rejestrze jej brak (zachowanie Windows).
    absent: Option<u32>,
}

#[cfg(windows)]
const REG_TWEAKS: &[RegTweak] = &[
    RegTweak {
        key: "hvci",
        root: reg::HKLM,
        path: r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity",
        value: "Enabled",
        optimized: 0,
        absent: Some(0),
    },
    RegTweak {
        key: "game_mode",
        root: reg::HKCU,
        path: r"Software\Microsoft\GameBar",
        value: "AutoGameModeEnabled",
        optimized: 1,
        absent: Some(1),
    },
    // Game Bar: nagrywanie gier (dwie wartości - druga w `game_dvr_capture`).
    RegTweak {
        key: "game_dvr",
        root: reg::HKCU,
        path: r"System\GameConfigStore",
        value: "GameDVR_Enabled",
        optimized: 0,
        absent: Some(1),
    },
    RegTweak {
        key: "game_dvr_capture",
        root: reg::HKCU,
        path: r"SOFTWARE\Microsoft\Windows\CurrentVersion\GameDVR",
        value: "AppCaptureEnabled",
        optimized: 0,
        absent: Some(1),
    },
    // Odstęp danych z myszy dla okien w tle (ms): domyślnie 8, najmniej 3.
    RegTweak {
        key: "mouse_background",
        root: reg::HKCU,
        path: r"Control Panel\Mouse",
        value: "RawMouseThrottleDuration",
        optimized: 3,
        absent: Some(8),
    },
    RegTweak {
        key: "fth",
        root: reg::HKLM,
        path: r"SOFTWARE\Microsoft\FTH",
        value: "Enabled",
        optimized: 0,
        absent: Some(1),
    },
    RegTweak {
        key: "fast_startup",
        root: reg::HKLM,
        path: r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
        value: "HiberbootEnabled",
        optimized: 0,
        absent: Some(1),
    },
    // Dynamic Lighting (Windows 11): sterowanie podświetleniem przez system.
    RegTweak {
        key: "dynamic_lighting",
        root: reg::HKCU,
        path: r"Software\Microsoft\Lighting",
        value: "AmbientLightingEnabled",
        optimized: 0,
        absent: Some(1),
    },
    RegTweak {
        key: "priority",
        root: reg::HKLM,
        path: r"SYSTEM\CurrentControlSet\Control\PriorityControl",
        value: "Win32PrioritySeparation",
        optimized: 0x28,
        absent: Some(2),
    },
    RegTweak {
        key: "responsiveness",
        root: reg::HKLM,
        path: r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
        value: "SystemResponsiveness",
        optimized: 10,
        absent: Some(20),
    },
    RegTweak {
        // Wyłączenie Multi-Plane Overlay (wartość z poprawki NVIDIA mpo_disable).
        key: "mpo",
        root: reg::HKLM,
        path: r"SOFTWARE\Microsoft\Windows\Dwm",
        value: "OverlayTestMode",
        optimized: 5,
        absent: None,
    },
];

/// Opis bieżącej wartości pozycji z rejestru, np. "Win32PrioritySeparation = 0x28
/// (38)" albo "brak wpisu - Windows używa 20".
#[cfg(windows)]
fn reg_value_text(t: &RegTweak, raw: Option<u32>) -> String {
    let num = |v: u32| {
        if t.key == "priority" {
            format!("0x{v:X} ({v})")
        } else {
            v.to_string()
        }
    };
    // Znaczenie wartości tam, gdzie to włącz / wyłącz.
    let meaning = |v: u32| match (t.key, v) {
        ("hvci", 0) => crate::i18n::tr(" - wyłączona", " - off"),
        ("hvci", _) => crate::i18n::tr(" - włączona", " - on"),
        ("game_mode", 0) => crate::i18n::tr(" - wyłączony", " - off"),
        ("game_mode", _) => crate::i18n::tr(" - włączony", " - on"),
        ("game_dvr" | "game_dvr_capture" | "fth" | "fast_startup" | "dynamic_lighting", 0) => {
            crate::i18n::tr(" - wyłączone", " - off")
        }
        ("game_dvr" | "game_dvr_capture" | "fth" | "fast_startup" | "dynamic_lighting", _) => {
            crate::i18n::tr(" - włączone", " - on")
        }
        ("mouse_background", _) => crate::i18n::tr(" ms", " ms"),
        ("mpo", 5) => crate::i18n::tr(" - MPO wyłączone", " - MPO off"),
        _ => "",
    };
    match (raw, t.absent) {
        (Some(v), _) => format!("{} = {}{}", t.value, num(v), meaning(v)),
        (None, Some(d)) => crate::trf!(
            "brak wpisu {} - Windows używa {}{}",
            "no {} entry - Windows uses {}{}",
            t.value,
            num(d),
            meaning(d)
        ),
        (None, None) if t.key == "mpo" => crate::i18n::tr(
            "brak wpisu OverlayTestMode - MPO włączone (domyślnie)",
            "no OverlayTestMode entry - MPO on (default)",
        )
        .to_owned(),
        (None, None) => crate::trf!("brak wpisu {}", "no {} entry", t.value),
    }
}

#[cfg(windows)]
fn reg_state(t: &RegTweak, path: &str) -> State {
    let raw = reg::get_dword(t.root, path, t.value);
    let text = reg_value_text(t, raw);
    match raw.or(t.absent) {
        Some(v) if v == t.optimized => State::Optimized(text),
        _ => State::Default(text),
    }
}

/// Wartość ustawienia planu zasilania po ludzku.
fn power_text(key: &str, v: u32) -> String {
    if key == "cpu_incpol" {
        let name = match v {
            0 => crate::i18n::tr("stopniowo do stanu idealnego", "step by step to the ideal state"),
            1 => crate::i18n::tr("o jeden stan", "one state at a time"),
            2 => crate::i18n::tr("od razu najwyższy stan", "highest state at once"),
            _ => crate::i18n::tr("idealny, szybciej", "ideal, faster"),
        };
        return crate::trf!("{name} (indeks {v})", "{name} (index {v})");
    }
    if key == "cpu_headroom" {
        return crate::trf!("budzenie rdzenia od {v}% zajęcia", "core wakes at {v}% load");
    }
    if key == "cpu_min100" {
        return crate::trf!("minimalny stan procesora {v}%", "minimum processor state {v}%");
    }
    if key == "cpu_perfcheck" {
        return crate::trf!("co {v} ms", "every {v} ms");
    }
    if key.starts_with("nvme_latency") {
        return if v == 0 {
            crate::i18n::tr("0 ms - bez stanów oszczędzania z opóźnionym powrotem", "0 ms - no power saving states with a delayed return").to_owned()
        } else {
            crate::trf!("do {v} ms na powrót ze stanu oszczędzania", "up to {v} ms to return from a power saving state")
        };
    }
    if key.starts_with("cpu_parking") {
        return if v >= 100 {
            crate::i18n::tr(
                "100% rdzeni zawsze aktywnych - bez parkowania",
                "100% of cores always active - no parking",
            )
            .to_owned()
        } else {
            crate::trf!(
                "co najmniej {v}% rdzeni aktywnych - reszta może być parkowana",
                "at least {v}% of cores active - the rest may be parked"
            )
        };
    }
    let meaning = match (key, v) {
        (_, 0) => crate::i18n::tr("wyłączone", "off"),
        ("pcie_aspm", 1) => crate::i18n::tr("umiarkowane oszczędzanie", "moderate power savings"),
        ("pcie_aspm", 2) => crate::i18n::tr("maksymalne oszczędzanie", "maximum power savings"),
        _ => crate::i18n::tr("włączone", "on"),
    };
    crate::trf!("{meaning} (indeks {v})", "{meaning} (index {v})")
}

/// Wartość słowa kluczowego karty sieciowej po ludzku (0 / 1).
fn on_off(v: &str) -> String {
    match v {
        "0" => crate::trf!("{v} - wyłączone", "{v} - off"),
        "1" => crate::trf!("{v} - włączone", "{v} - on"),
        _ => v.to_owned(),
    }
}

#[cfg(windows)]
fn reg_set(
    key: &str,
    root: reg::Hkey,
    path: &str,
    value: &str,
    optimized: u32,
    on: bool,
) -> Result<(), String> {
    if on {
        let current = reg::get_dword(root, path, value);
        remember(key, serde_json::json!(current));
        reg::set_dword(root, path, value, Some(optimized))?;
        // Sprawdzenie odczytem.
        if reg::get_dword(root, path, value) != Some(optimized) {
            return Err(crate::trf!(
                "{value}: zapis nie został potwierdzony odczytem",
                "{value}: the write was not confirmed by reading back"
            ));
        }
    } else {
        let orig: Option<u32> = original(key)
            .and_then(|v| serde_json::from_value(v).ok())
            .flatten();
        // Bez kopii (zmienione poza programem) - usuwamy wartość, Windows wraca do domyślnej.
        reg::set_dword(root, path, value, orig)?;
        if reg::get_dword(root, path, value) != orig {
            return Err(crate::trf!(
                "{value}: przywrócenie nie zostało potwierdzone odczytem",
                "{value}: the restore was not confirmed by reading back"
            ));
        }
        forget(key);
    }
    Ok(())
}

// ---- usługi Windows przez menedżera usług (nie przez rejestr: menedżer
// trzyma konfigurację w pamięci i potrafi nadpisać wpis zmieniony w rejestrze)

#[cfg(windows)]
pub(crate) mod service {
    use std::ffi::c_void;

    type Handle = *mut c_void;
    const SC_MANAGER_CONNECT: u32 = 0x0001;
    const SERVICE_QUERY_CONFIG: u32 = 0x0001;
    const SERVICE_CHANGE_CONFIG: u32 = 0x0002;
    const SERVICE_QUERY_STATUS: u32 = 0x0004;
    const SERVICE_START: u32 = 0x0010;
    const SERVICE_STOP: u32 = 0x0020;
    const SERVICE_NO_CHANGE: u32 = 0xFFFF_FFFF;
    const SERVICE_CONTROL_STOP: u32 = 1;
    pub const AUTO: u32 = 2;
    pub const DISABLED: u32 = 4;
    const RUNNING: u32 = 4;
    const STOPPED: u32 = 1;

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenSCManagerW(machine: *const u16, db: *const u16, access: u32) -> Handle;
        fn OpenServiceW(scm: Handle, name: *const u16, access: u32) -> Handle;
        fn CloseServiceHandle(h: Handle) -> i32;
        fn QueryServiceConfigW(h: Handle, cfg: *mut u8, size: u32, needed: *mut u32) -> i32;
        fn QueryServiceStatus(h: Handle, status: *mut [u32; 7]) -> i32;
        fn ChangeServiceConfigW(
            h: Handle,
            kind: u32,
            start: u32,
            error: u32,
            path: *const u16,
            group: *const u16,
            tag: *mut u32,
            deps: *const u16,
            user: *const u16,
            password: *const u16,
            display: *const u16,
        ) -> i32;
        fn ControlService(h: Handle, control: u32, status: *mut [u32; 7]) -> i32;
        fn StartServiceW(h: Handle, argc: u32, argv: *const *const u16) -> i32;
    }

    struct H(Handle);
    impl Drop for H {
        fn drop(&mut self) {
            // SAFETY: uchwyt z OpenSCManagerW / OpenServiceW, zamykany raz.
            unsafe { CloseServiceHandle(self.0) };
        }
    }

    fn last_error(what: &str) -> String {
        format!("{what}: {}", std::io::Error::last_os_error())
    }

    fn open(name: &str, access: u32) -> Result<(H, H), String> {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: zwykłe wywołania API; uchwyty zamyka `H`.
        let scm = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
        if scm.is_null() {
            return Err(last_error("OpenSCManager"));
        }
        let scm = H(scm);
        let svc = unsafe { OpenServiceW(scm.0, wide.as_ptr(), access) };
        if svc.is_null() {
            return Err(last_error(name));
        }
        Ok((scm, H(svc)))
    }

    /// Typ uruchamiania (2 = automatycznie, 3 = ręcznie, 4 = wyłączona) i czy działa.
    pub fn state(name: &str) -> Result<(u32, bool), String> {
        let (_scm, svc) = open(name, SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS)?;
        let mut buf = vec![0u8; 8192];
        let mut needed = 0u32;
        // SAFETY: bufor ma podany rozmiar; QUERY_SERVICE_CONFIGW zaczyna się od
        // dwServiceType i dwStartType (u32).
        if unsafe { QueryServiceConfigW(svc.0, buf.as_mut_ptr(), buf.len() as u32, &mut needed) }
            == 0
        {
            return Err(last_error(name));
        }
        let start = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        let mut status = [0u32; 7];
        // SAFETY: SERVICE_STATUS = 7 × u32; drugie pole to stan.
        let running =
            unsafe { QueryServiceStatus(svc.0, &mut status) } != 0 && status[1] == RUNNING;
        Ok((start, running))
    }

    /// Czeka do 20 s na stan `wanted`.
    fn wait(svc: &H, name: &str, wanted: u32) -> Result<(), String> {
        for _ in 0..200 {
            let mut status = [0u32; 7];
            // SAFETY: SERVICE_STATUS = 7 × u32.
            if unsafe { QueryServiceStatus(svc.0, &mut status) } == 0 {
                return Err(last_error(name));
            }
            if status[1] == wanted {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Err(if wanted == RUNNING {
            crate::trf!("usługa {name} nie uruchomiła się - uruchom ponownie komputer", "service {name} did not start - restart the computer")
        } else {
            crate::trf!("usługa {name} nie zatrzymała się", "service {name} did not stop")
        })
    }

    /// Zatrzymuje usługę i czeka na koniec; typ uruchamiania zostaje.
    pub fn stop(name: &str) -> Result<(), String> {
        let (_scm, svc) = open(name, SERVICE_QUERY_STATUS | SERVICE_STOP)?;
        let mut status = [0u32; 7];
        // SAFETY: jak w `state`.
        if unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut status) } == 0 {
            let e = last_error(name);
            // Zatrzymana w międzyczasie albo właśnie się zatrzymuje.
            return wait(&svc, name, STOPPED).map_err(|_| e);
        }
        wait(&svc, name, STOPPED)
    }

    /// Uruchamia usługę (także taką, która dopiero się zatrzymuje) i czeka.
    pub fn start(name: &str) -> Result<(), String> {
        let (_scm, svc) = open(name, SERVICE_QUERY_STATUS | SERVICE_START)?;
        let mut status = [0u32; 7];
        // SAFETY: jak w `state`.
        unsafe { QueryServiceStatus(svc.0, &mut status) };
        if status[1] == RUNNING {
            return Ok(());
        }
        const STOP_PENDING: u32 = 3;
        if status[1] == STOP_PENDING {
            wait(&svc, name, STOPPED)?;
        }
        // Błąd uruchomienia pokaże brak stanu „działa”.
        unsafe { StartServiceW(svc.0, 0, std::ptr::null()) };
        wait(&svc, name, RUNNING)
    }

    /// Ustawia typ uruchamiania; przy wyłączeniu zatrzymuje usługę, przy
    /// automatycznym - uruchamia ją.
    pub fn set(name: &str, start: u32) -> Result<(), String> {
        let (_scm, svc) = open(
            name,
            SERVICE_CHANGE_CONFIG | SERVICE_QUERY_STATUS | SERVICE_START | SERVICE_STOP,
        )?;
        let null = std::ptr::null();
        // SAFETY: zmieniamy tylko typ uruchamiania (reszta SERVICE_NO_CHANGE / null).
        let ok = unsafe {
            ChangeServiceConfigW(
                svc.0,
                SERVICE_NO_CHANGE,
                start,
                SERVICE_NO_CHANGE,
                null,
                null,
                std::ptr::null_mut(),
                null,
                null,
                null,
                null,
            )
        };
        if ok == 0 {
            return Err(last_error(name));
        }
        let mut status = [0u32; 7];
        // SAFETY: jak wyżej.
        unsafe { QueryServiceStatus(svc.0, &mut status) };
        if start == DISABLED && status[1] != STOPPED {
            // Zatrzymanie od razu (błąd nie jest krytyczny - typ już zmieniony).
            unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut status) };
        } else if start == AUTO && status[1] == STOPPED {
            unsafe { StartServiceW(svc.0, 0, std::ptr::null()) };
        }
        Ok(())
    }
}

#[cfg(windows)]
fn service_text(start: u32, running: bool) -> String {
    let kind = match start {
        2 => crate::i18n::tr("uruchamiana automatycznie", "starts automatically"),
        3 => crate::i18n::tr("uruchamiana ręcznie", "manual start"),
        4 => crate::i18n::tr("wyłączona", "disabled"),
        _ => "?",
    };
    let now = if running {
        crate::i18n::tr("działa", "running")
    } else {
        crate::i18n::tr("zatrzymana", "stopped")
    };
    crate::trf!(
        "usługa {kind}, teraz {now} (typ {start})",
        "service {kind}, now {now} (type {start})"
    )
}

/// SysMain: włączone = usługa wyłączona. Bez kopii powrót do automatycznej.
#[cfg(windows)]
fn sysmain_set(on: bool) -> Result<(), String> {
    const NAME: &str = "SysMain";
    let key = "sysmain";
    let (current, _) = service::state(NAME)?;
    let target = if on {
        remember(key, serde_json::json!(current));
        service::DISABLED
    } else {
        original(key)
            .and_then(|v| serde_json::from_value::<Option<u32>>(v).ok().flatten())
            .filter(|t| (2..=4).contains(t))
            .unwrap_or(service::AUTO)
    };
    service::set(NAME, target)?;
    if service::state(NAME)?.0 != target {
        return Err(crate::i18n::tr(
            "Zmiana usługi SysMain nie została potwierdzona odczytem.",
            "The SysMain change was not confirmed by reading back.",
        )
        .into());
    }
    if !on {
        forget(key);
    }
    Ok(())
}

// ---- pozycje spoza pojedynczych wartości DWORD

/// Numer kompilacji Windows (np. 26100); 0, gdy nie da się odczytać.
#[cfg(windows)]
fn windows_build() -> u32 {
    reg::get_string(
        reg::HKLM,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuild",
    )
    .and_then(|s| s.trim().parse().ok())
    .unwrap_or(0)
}

/// Ustawienia DirectX dla wszystkich gier: tekst "Klucz=wartość;Klucz2=wartość;".
mod dx_settings {
    pub const PATH: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
    pub const VALUE: &str = "DirectXUserGlobalSettings";
    /// Optymalizacje dla gier w oknie (nowoczesny model prezentacji).
    pub const KEY: &str = "SwapEffectUpgradeEnable";

    pub fn get<'a>(text: &'a str, key: &str) -> Option<&'a str> {
        text.split(';')
            .filter_map(|p| p.split_once('='))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(key))
            .map(|(_, v)| v.trim())
    }

    /// Tekst z ustawionym (`Some`) albo usuniętym (`None`) kluczem; inne bez zmian.
    pub fn with(text: &str, key: &str, value: Option<&str>) -> String {
        let mut out = String::new();
        let mut done = false;
        for part in text.split(';').filter(|p| !p.trim().is_empty()) {
            let k = part.split_once('=').map_or(part, |(k, _)| k).trim();
            if k.eq_ignore_ascii_case(key) {
                if let (Some(v), false) = (value, done) {
                    out.push_str(&format!("{key}={v};"));
                    done = true;
                }
            } else {
                out.push_str(part.trim());
                out.push(';');
            }
        }
        if let (Some(v), false) = (value, done) {
            out.push_str(&format!("{key}={v};"));
        }
        out
    }
}

#[cfg(windows)]
fn windowed_state() -> State {
    let text = reg::get_string(reg::HKCU, dx_settings::PATH, dx_settings::VALUE);
    let on = text
        .as_deref()
        .and_then(|t| dx_settings::get(t, dx_settings::KEY))
        == Some("1");
    let desc = if on {
        crate::i18n::tr("włączone", "on")
    } else {
        crate::i18n::tr("wyłączone", "off")
    };
    let raw = text.map_or_else(
        || crate::i18n::tr("brak ustawień DirectX", "no DirectX settings").to_owned(),
        |t| format!("{} = \"{t}\"", dx_settings::VALUE),
    );
    let text = format!("{desc} ({raw})");
    if on {
        State::Optimized(text)
    } else {
        State::Default(text)
    }
}

#[cfg(windows)]
fn windowed_set(on: bool) -> Result<(), String> {
    let key = "windowed_games";
    let current = reg::get_string(reg::HKCU, dx_settings::PATH, dx_settings::VALUE);
    let target = if on {
        remember(key, serde_json::json!(current));
        Some(dx_settings::with(
            current.as_deref().unwrap_or(""),
            dx_settings::KEY,
            Some("1"),
        ))
    } else {
        match original(key) {
            // Dokładnie poprzedni tekst (albo brak wartości).
            Some(v) => serde_json::from_value::<Option<String>>(v).ok().flatten(),
            // Bez kopii: usuwamy tylko nasz klucz.
            None => Some(dx_settings::with(
                current.as_deref().unwrap_or(""),
                dx_settings::KEY,
                None,
            ))
            .filter(|t| !t.is_empty()),
        }
    };
    reg::set_string(
        reg::HKCU,
        dx_settings::PATH,
        dx_settings::VALUE,
        target.as_deref(),
    )?;
    if reg::get_string(reg::HKCU, dx_settings::PATH, dx_settings::VALUE) != target {
        return Err(crate::i18n::tr(
            "Zapis ustawień DirectX nie został potwierdzony odczytem.",
            "The DirectX settings write was not confirmed by reading back.",
        )
        .into());
    }
    if !on {
        forget(key);
    }
    Ok(())
}

/// Przyspieszanie wskaźnika myszy („Popraw precyzję wskaźnika”): progi 1 i 2
/// oraz poziom przyspieszenia; 0 = ruch liniowy.
#[cfg(windows)]
mod mouse {
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(
            action: u32,
            param: u32,
            pv: *mut core::ffi::c_void,
            ini: u32,
        ) -> i32;
    }
    const SPI_GETMOUSE: u32 = 0x0003;
    const SPI_SETMOUSE: u32 = 0x0004;
    const SPIF_UPDATEINIFILE: u32 = 0x01;
    const SPIF_SENDCHANGE: u32 = 0x02;
    /// Wartości domyślne Windows.
    pub const DEFAULT: [i32; 3] = [6, 10, 1];

    pub fn get() -> Option<[i32; 3]> {
        let mut v = [0i32; 3];
        // SAFETY: SPI_GETMOUSE zapisuje dokładnie trzy liczby int.
        let ok = unsafe { SystemParametersInfoW(SPI_GETMOUSE, 0, v.as_mut_ptr().cast(), 0) };
        (ok != 0).then_some(v)
    }

    /// Ustawia od razu i zapisuje w profilu użytkownika.
    pub fn set(mut v: [i32; 3]) -> Result<(), String> {
        // SAFETY: SPI_SETMOUSE czyta trzy liczby int.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_SETMOUSE,
                0,
                v.as_mut_ptr().cast(),
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }
}

#[cfg(windows)]
fn mouse_state() -> State {
    match mouse::get() {
        Some(v) if v[2] == 0 => State::Optimized(crate::trf!(
            "przyspieszanie wyłączone (progi {} / {}, poziom {})",
            "acceleration off (thresholds {} / {}, level {})",
            v[0],
            v[1],
            v[2]
        )),
        Some(v) => State::Default(crate::trf!(
            "przyspieszanie włączone (progi {} / {}, poziom {})",
            "acceleration on (thresholds {} / {}, level {})",
            v[0],
            v[1],
            v[2]
        )),
        None => State::Unknown(crate::i18n::tr("brak odczytu", "cannot read").into()),
    }
}

#[cfg(windows)]
fn mouse_set(on: bool) -> Result<(), String> {
    let key = "mouse_accel";
    let current = mouse::get().ok_or("SPI_GETMOUSE")?;
    let target = if on {
        remember(key, serde_json::json!(current));
        [0, 0, 0]
    } else {
        original(key)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or(mouse::DEFAULT)
    };
    mouse::set(target)?;
    if mouse::get() != Some(target) {
        return Err(crate::i18n::tr(
            "Ustawienie myszy nie zostało potwierdzone odczytem.",
            "The mouse setting was not confirmed by reading back.",
        )
        .into());
    }
    if !on {
        forget(key);
    }
    Ok(())
}

/// Kompresja pamięci i obecność dysków HDD - jedno wywołanie PowerShell.
#[cfg(windows)]
fn memory_and_disks() -> Result<(bool, usize), String> {
    let out = powershell(
        "$m=(Get-MMAgent).MemoryCompression; $h=@(Get-PhysicalDisk | Where-Object MediaType -eq 'HDD').Count; \"$m;$h\"",
    )?;
    let (m, h) = out
        .trim()
        .split_once(';')
        .ok_or_else(|| out.trim().to_owned())?;
    Ok((m.eq_ignore_ascii_case("true"), h.parse().unwrap_or(0)))
}

#[cfg(windows)]
fn memory_compression_set(on: bool) -> Result<(), String> {
    // `on` = zalecane, czyli kompresja WYŁĄCZONA.
    let key = "memory_compression";
    let (current, _) = memory_and_disks()?;
    let target = if on {
        remember(key, serde_json::json!(current));
        false
    } else {
        original(key)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or(true)
    };
    let cmd = if target {
        "Enable-MMAgent -MemoryCompression"
    } else {
        "Disable-MMAgent -MemoryCompression"
    };
    powershell(cmd)?;
    if memory_and_disks()?.0 != target {
        return Err(crate::i18n::tr(
            "Zmiana kompresji pamięci nie została potwierdzona odczytem.",
            "The memory compression change was not confirmed by reading back.",
        )
        .into());
    }
    if !on {
        forget(key);
    }
    Ok(())
}

// ---- tryb MSI przerwań

#[cfg(windows)]
pub(crate) mod devices {
    use super::reg;

    #[link(name = "cfgmgr32")]
    extern "system" {
        fn CM_Locate_DevNodeW(dev: *mut u32, id: *const u16, flags: u32) -> u32;
    }

    /// Faktyczny tryb przerwań urządzenia PCI.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Irq {
        /// Przerwanie liniowe (może być współdzielone z innymi urządzeniami).
        Line(u32),
        Msi(usize),
        MsiX(usize),
    }

    /// Bity `DEVPKEY_PciDevice_InterruptSupport`: liniowe, MSI, MSI-X.
    pub const SUPPORT_MSI: u32 = 0x2;
    pub const SUPPORT_MSIX: u32 = 0x4;

    /// Tryb z przydzielonych przerwań: numery przerwań komunikatów (MSI) są
    /// w Windows ujemne jako liczby 32-bitowe ze znakiem, liniowe - nieujemne.
    /// Przy kilku komunikatach i obsłudze MSI-X Windows używa MSI-X.
    pub fn irq_mode(support: u32, allocated: &[u64]) -> Option<Irq> {
        let messages = allocated.iter().filter(|a| (**a as u32 as i32) < 0).count();
        if messages > 0 {
            return Some(if support & SUPPORT_MSIX != 0 { Irq::MsiX(messages) } else { Irq::Msi(messages) });
        }
        allocated.first().map(|a| Irq::Line(*a as u32))
    }

    /// Opis trybu przerwań i możliwości urządzenia, np. „teraz: MSI-X, 8
    /// komunikatów (urządzenie: MSI-X, do 32)”.
    pub fn irq_text(mode: Option<Irq>, support: u32, max: Option<u32>) -> String {
        let now = match mode {
            Some(Irq::Line(n)) => crate::trf!("przerwanie liniowe (IRQ {n})", "line-based interrupt (IRQ {n})"),
            Some(Irq::Msi(n)) => crate::trf!("MSI, komunikaty: {n}", "MSI, messages: {n}"),
            Some(Irq::MsiX(n)) => crate::trf!("MSI-X, komunikaty: {n}", "MSI-X, messages: {n}"),
            None => crate::i18n::tr("brak przydzielonych przerwań", "no interrupts assigned").to_owned(),
        };
        let can = if support & SUPPORT_MSIX != 0 {
            "MSI-X"
        } else if support & SUPPORT_MSI != 0 {
            "MSI"
        } else {
            crate::i18n::tr("tylko liniowe", "line-based only")
        };
        let max = max.filter(|m| *m > 0 && support & (SUPPORT_MSI | SUPPORT_MSIX) != 0).map(|m| crate::trf!(", do {m}", ", up to {m}")).unwrap_or_default();
        crate::trf!("teraz: {now} (urządzenie: {can}{max})", "now: {now} (device: {can}{max})")
    }

    /// Obsługa przerwań, maksymalna liczba komunikatów i przydzielone
    /// przerwania urządzenia `id` (tylko odczyt: Menedżer konfiguracji).
    pub fn interrupts(id: &str) -> Option<(u32, Option<u32>, Vec<u64>)> {
        use windows::Win32::Devices::DeviceAndDriverInstallation::*;
        use windows::Win32::Devices::Properties::DEVPROPTYPE;
        use windows::Win32::Foundation::DEVPROPKEY;
        const PCI: windows::core::GUID = windows::core::GUID::from_u128(0x3ab22e31_8264_4b4e_9af5_a8d2d8e33e62);
        let w: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
        let mut dev = 0u32;
        // SAFETY: zapytania Menedżera konfiguracji o własne bufory; uchwyty
        // konfiguracji i zasobów zwalniane w pętli.
        unsafe {
            if CM_Locate_DevNodeW(&mut dev, windows::core::PCWSTR(w.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                return None;
            }
            let prop = |pid: u32| -> Option<u32> {
                let key = DEVPROPKEY { fmtid: PCI, pid };
                let mut ty = DEVPROPTYPE::default();
                let mut v = 0u32;
                let mut size = 4u32;
                (CM_Get_DevNode_PropertyW(dev, &key, &mut ty, Some((&mut v as *mut u32).cast()), &mut size, 0) == CR_SUCCESS).then_some(v)
            };
            let support = prop(14).unwrap_or(0);
            let max = prop(15);
            let mut irqs = Vec::new();
            let mut conf = 0usize;
            if CM_Get_First_Log_Conf(Some(&mut conf), dev, ALLOC_LOG_CONF) == CR_SUCCESS {
                let mut res = conf;
                let mut first = true;
                loop {
                    let mut next = 0usize;
                    if CM_Get_Next_Res_Des(&mut next, res, ResType_IRQ, None, 0) != CR_SUCCESS {
                        break;
                    }
                    if !first {
                        let _ = CM_Free_Res_Des_Handle(res);
                    }
                    first = false;
                    res = next;
                    let mut size = 0u32;
                    if CM_Get_Res_Des_Data_Size(&mut size, res, 0) == CR_SUCCESS && size as usize >= std::mem::size_of::<IRQ_DES_64>() {
                        let mut buf = vec![0u8; size as usize];
                        if CM_Get_Res_Des_Data(res, buf.as_mut_ptr().cast(), size, 0) == CR_SUCCESS {
                            let des = std::ptr::read_unaligned(buf.as_ptr() as *const IRQ_DES_64);
                            irqs.push(des.IRQD_Alloc_Num as u64);
                        }
                    }
                }
                if !first {
                    let _ = CM_Free_Res_Des_Handle(res);
                }
                let _ = CM_Free_Log_Conf_Handle(conf);
            }
            Some((support, max, irqs))
        }
    }

    /// Łącze PCI Express: (prędkość teraz, szerokość teraz, prędkość maks.,
    /// szerokość maks.). Prędkość w kodowaniu PCIe: 1 - Gen1 (2,5 GT/s),
    /// 2 - Gen2 (5), 3 - Gen3 (8), 4 - Gen4 (16), 5 - Gen5 (32), 6 - Gen6
    /// (64); szerokość to liczba linii (x1-x32).
    pub fn pcie_link(id: &str) -> Option<(u32, u32, u32, u32)> {
        use windows::Win32::Devices::DeviceAndDriverInstallation::*;
        use windows::Win32::Devices::Properties::DEVPROPTYPE;
        use windows::Win32::Foundation::DEVPROPKEY;
        const PCI: windows::core::GUID = windows::core::GUID::from_u128(0x3ab22e31_8264_4b4e_9af5_a8d2d8e33e62);
        let w: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
        let mut dev = 0u32;
        // SAFETY: odczyt właściwości urządzenia do własnych zmiennych.
        unsafe {
            if CM_Locate_DevNodeW(&mut dev, windows::core::PCWSTR(w.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                return None;
            }
            let prop = |pid: u32| -> Option<u32> {
                let key = DEVPROPKEY { fmtid: PCI, pid };
                let mut ty = DEVPROPTYPE::default();
                let mut v = 0u32;
                let mut size = 4u32;
                (CM_Get_DevNode_PropertyW(dev, &key, &mut ty, Some((&mut v as *mut u32).cast()), &mut size, 0) == CR_SUCCESS).then_some(v)
            };
            Some((prop(9)?, prop(10)?, prop(11)?, prop(12)?))
        }
    }

    /// Łącze PCIe karty graficznej (najszersze łącze wśród kart): ID i odczyt.
    pub fn gpu_link() -> Option<(u32, u32, u32, u32)> {
        list()
            .into_iter()
            .filter(|d| d.class == "Display")
            .filter_map(|d| pcie_link(&d.id))
            .filter(|l| l.3 > 0)
            .max_by_key(|l| (l.3, l.2))
    }

    /// Opis łącza: „Gen4 x16 (maks. Gen4 x16)”.
    pub fn link_text(l: (u32, u32, u32, u32)) -> String {
        let (speed, width, max_speed, max_width) = l;
        crate::trf!(
            "teraz Gen{speed} x{width} (maks. Gen{max_speed} x{max_width})",
            "now Gen{speed} x{width} (max Gen{max_speed} x{max_width})"
        )
    }

    /// Czy łącze jest węższe niż możliwe (np. karta x16 na x8) - tego karta
    /// nie zmienia w spoczynku, w przeciwieństwie do prędkości.
    pub fn link_narrow(l: (u32, u32, u32, u32)) -> bool {
        l.1 > 0 && l.1 < l.3
    }

    /// Urządzenie PCI z możliwą obsługą MSI.
    pub struct Device {
        pub id: String,
        pub name: String,
        pub class: String,
    }

    pub fn msi_path(id: &str) -> String {
        format!(
            r"SYSTEM\CurrentControlSet\Enum\{id}\Device Parameters\Interrupt Management\MessageSignaledInterruptProperties"
        )
    }

    fn present(id: &str) -> bool {
        let w: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
        let mut dev = 0u32;
        unsafe { CM_Locate_DevNodeW(&mut dev, w.as_ptr(), 0) == 0 }
    }

    /// Obecne urządzenia PCI: karty graficzne, sieciowe, kontrolery audio i USB.
    pub fn list() -> Vec<Device> {
        let mut out = Vec::new();
        let base = r"SYSTEM\CurrentControlSet\Enum\PCI";
        for dev in reg::subkeys(reg::HKLM, base) {
            for inst in reg::subkeys(reg::HKLM, &format!(r"{base}\{dev}")) {
                let id = format!(r"PCI\{dev}\{inst}");
                let path = format!(r"SYSTEM\CurrentControlSet\Enum\{id}");
                // Windows 11 nie zapisuje już nazwy klasy, tylko jej GUID.
                let guid = reg::get_string(reg::HKLM, &path, "ClassGUID")
                    .unwrap_or_default()
                    .to_lowercase();
                let class = match guid.as_str() {
                    "{4d36e968-e325-11ce-bfc1-08002be10318}" => "Display",
                    "{4d36e972-e325-11ce-bfc1-08002be10318}" => "Net",
                    "{4d36e96c-e325-11ce-bfc1-08002be10318}" => "Media",
                    "{36fc9e60-c465-11cf-8056-444553540000}" => "USB",
                    // Kontrolery pamięci masowej - dyski NVMe (sterownik StorNVMe).
                    "{4d36e97b-e325-11ce-bfc1-08002be10318}" => "Storage",
                    _ => "",
                }
                .to_owned();
                let name = reg::get_string(reg::HKLM, &path, "FriendlyName")
                    .or_else(|| reg::get_string(reg::HKLM, &path, "DeviceDesc"))
                    .map(|n| n.rsplit(';').next().unwrap_or(&n).to_owned())
                    .unwrap_or_default();
                let audio = name.to_lowercase().contains("audio");
                let wanted = !class.is_empty() || audio;
                // Producent z identyfikatora - odróżnia np. dwa kontrolery audio.
                let vendor = match dev.get(4..8) {
                    Some("10DE") => "NVIDIA ",
                    Some("8086") => "Intel ",
                    Some("1002") => "AMD ",
                    Some("1022") => "AMD ",
                    Some("10EC") => "Realtek ",
                    _ => "",
                };
                // Opis kontrolera USB bywa szablonem z parametrami ("(Intel(R),3.20,...)").
                let name = if name.starts_with('(') || name.contains('%') {
                    match class.as_str() {
                        "USB" => format!("{vendor}USB (xHCI)"),
                        _ => format!("{vendor}{dev}"),
                    }
                } else {
                    name
                };
                let name = if name.starts_with(vendor.trim()) {
                    name
                } else {
                    format!("{vendor}{name}")
                };
                if !wanted || !present(&id) {
                    continue;
                }
                // Tylko urządzenia, których sterownik w ogóle zarządza przerwaniami MSI.
                if !reg::exists(
                    reg::HKLM,
                    &format!(r"{path}\Device Parameters\Interrupt Management"),
                ) {
                    continue;
                }
                out.push(Device { id, name, class });
            }
        }
        out.sort_by(|a, b| a.class.cmp(&b.class).then(a.name.cmp(&b.name)));
        out
    }
}

// ---- karta sieciowa (PowerShell NetAdapter)

#[cfg(windows)]
pub(crate) fn powershell(script: &str) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr)
            .trim()
            .chars()
            .take(300)
            .collect());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[derive(Deserialize, Serialize, Clone, Debug)]
struct NicValue {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Value")]
    value: String,
}

/// Wartości słowa kluczowego (np. `*InterruptModeration`) na fizycznych kartach.
#[cfg(windows)]
fn nic_values(keyword: &str) -> Result<Vec<NicValue>, String> {
    let script = format!(
        "$r = @(Get-NetAdapter -Physical | Get-NetAdapterAdvancedProperty -RegistryKeyword '{keyword}' -ErrorAction SilentlyContinue | ForEach-Object {{ [pscustomobject]@{{ Name = $_.Name; Value = ($_.RegistryValue -join '') }} }}); ConvertTo-Json -InputObject $r -Compress"
    );
    let out = powershell(&script)?;
    let out = out.trim();
    if out.is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(out).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn nic_set(name: &str, keyword: &str, value: &str) -> Result<(), String> {
    let name = name.replace('\'', "''");
    powershell(&format!(
        "Set-NetAdapterAdvancedProperty -Name '{name}' -RegistryKeyword '{keyword}' -RegistryValue '{value}' -ErrorAction Stop"
    ))
    .map(|_| ())
}

#[cfg(windows)]
const NIC_TWEAKS: &[(&str, &str, &str)] = &[
    // (klucz pozycji, słowo kluczowe, wartość zalecana)
    ("nic_moderation", "*InterruptModeration", "0"),
    ("nic_eee", "*EEE", "0"),
];

// ---- karta sieciowa: oszczędzanie energii (ustawienia producenta + NDIS)

/// Słowa kluczowe oszczędzania energii w sterownikach kart sieciowych; karta
/// ma zwykle tylko część z nich. "0" wyłącza każde z nich.
#[cfg(windows)]
const NIC_POWER_KEYWORDS: &[(&str, &str)] = &[
    ("EnableGreenEthernet", "Green Ethernet"),
    ("GigaLite", "Gigabit Lite"),
    ("AdvancedEEE", "Advanced EEE"),
    ("PowerSavingMode", "Power Saving Mode"),
    ("AutoDisableGigabit", "Auto Disable Gigabit"),
    ("ULPMode", "Ultra Low Power Mode"),
    ("*SelectiveSuspend", "Selective Suspend"),
];

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
struct NicKeyword {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Keyword")]
    keyword: String,
    #[serde(rename = "Value")]
    value: String,
}

/// Zarządzanie energią karty w Windows (Get-NetAdapterPowerManagement):
/// „pozwól komputerowi wyłączać urządzenie” i selektywne wstrzymywanie NDIS.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
struct NicPm {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Allow")]
    allow: String,
    #[serde(rename = "Suspend")]
    suspend: String,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
struct NicPower {
    #[serde(default)]
    adv: Vec<NicKeyword>,
    #[serde(default)]
    pm: Vec<NicPm>,
}

impl NicPower {
    /// Dopisuje do kopii opcje, których w niej nie ma (nowy sterownik karty);
    /// zapisane wcześniej oryginały zostają. `true`, gdy coś dopisano.
    fn add_missing(&mut self, current: &NicPower) -> bool {
        let before = self.adv.len() + self.pm.len();
        for k in &current.adv {
            if !self.adv.iter().any(|x| x.name == k.name && x.keyword == k.keyword) {
                self.adv.push(k.clone());
            }
        }
        for p in &current.pm {
            if !self.pm.iter().any(|x| x.name == p.name) {
                self.pm.push(p.clone());
            }
        }
        self.adv.len() + self.pm.len() > before
    }

    /// Wszystko, co karta ma, jest wyłączone ("Unsupported"/"Inactive" się nie liczy).
    fn off(&self) -> bool {
        self.adv.iter().all(|k| k.value == "0")
            && self
                .pm
                .iter()
                .all(|p| p.allow != "Enabled" && p.suspend != "Enabled")
    }

    /// Selective Suspend z Get-NetAdapterPowerManagement da się zmienić tylko
    /// wtedy, gdy sterownik ma słowo kluczowe *SelectiveSuspend (wtedy i tak
    /// obsługuje je `adv`). Bez niego, np. Realtek 2.5GbE na PCIe, Windows
    /// zgłasza "Enabled", przyjmuje Set-NetAdapterPowerManagement bez błędu,
    /// a stan się nie zmienia - nawet po wpisie w rejestrze i restarcie karty.
    fn settable(mut self) -> Self {
        for p in &mut self.pm {
            let keyword = self
                .adv
                .iter()
                .any(|k| k.name == p.name && k.keyword == "*SelectiveSuspend");
            if !keyword {
                p.suspend = "Unsupported".into();
            }
        }
        self
    }

    fn empty(&self) -> bool {
        self.adv.is_empty()
            && self
                .pm
                .iter()
                .all(|p| p.allow == "Unsupported" && p.suspend == "Unsupported")
    }

    /// Opis bieżących ustawień, np. "Ethernet: Selective Suspend włączone, ...".
    fn text(&self) -> String {
        let state = |on: bool| {
            if on {
                crate::i18n::tr("włączone", "on")
            } else {
                crate::i18n::tr("wyłączone", "off")
            }
        };
        let mut parts = Vec::new();
        for p in &self.pm {
            let mut list = Vec::new();
            if p.allow != "Unsupported" {
                list.push(crate::trf!(
                    "wyłączanie przez system {}",
                    "turn off by the system {}",
                    state(p.allow == "Enabled")
                ));
            }
            if p.suspend != "Unsupported" && p.suspend != "Inactive" {
                list.push(format!(
                    "Selective Suspend {}",
                    state(p.suspend == "Enabled")
                ));
            }
            for k in self.adv.iter().filter(|k| k.name == p.name) {
                let label = NIC_POWER_KEYWORDS
                    .iter()
                    .find(|(kw, _)| *kw == k.keyword)
                    .map_or(k.keyword.as_str(), |(_, l)| l);
                list.push(format!("{label} {}", state(k.value != "0")));
            }
            if !list.is_empty() {
                parts.push(format!("{}: {}", p.name, list.join(", ")));
            }
        }
        parts.join("; ")
    }
}

#[cfg(windows)]
fn nic_power() -> Result<NicPower, String> {
    let keywords = NIC_POWER_KEYWORDS
        .iter()
        .map(|(k, _)| format!("'{k}'"))
        .collect::<Vec<_>>()
        .join(",");
    let script = format!(
        "$k = @({keywords}); $a = @(Get-NetAdapter -Physical); \
         $adv = @($a | ForEach-Object {{ $n = $_.Name; Get-NetAdapterAdvancedProperty -Name $n -AllProperties -ErrorAction SilentlyContinue | Where-Object {{ $k -contains $_.RegistryKeyword }} | ForEach-Object {{ [pscustomobject]@{{ Name = $n; Keyword = $_.RegistryKeyword; Value = ($_.RegistryValue -join '') }} }} }}); \
         $pm = @($a | Get-NetAdapterPowerManagement -ErrorAction SilentlyContinue | ForEach-Object {{ [pscustomobject]@{{ Name = $_.Name; Allow = [string]$_.AllowComputerToTurnOffDevice; Suspend = [string]$_.SelectiveSuspend }} }}); \
         ConvertTo-Json -InputObject @{{ adv = $adv; pm = $pm }} -Compress -Depth 4"
    );
    let out = powershell(&script)?;
    serde_json::from_str::<NicPower>(out.trim())
        .map(NicPower::settable)
        .map_err(|e| e.to_string())
}

/// Zapisuje stan `target` (słowa kluczowe i zarządzanie energią) na kartach.
#[cfg(windows)]
fn nic_power_write(target: &NicPower) -> Result<(), String> {
    let q = |s: &str| s.replace('\'', "''");
    let mut script = String::new();
    for k in &target.adv {
        script.push_str(&format!(
            "Set-NetAdapterAdvancedProperty -Name '{}' -AllProperties -RegistryKeyword '{}' -RegistryValue '{}' -ErrorAction Stop; ",
            q(&k.name),
            q(&k.keyword),
            q(&k.value)
        ));
    }
    for p in &target.pm {
        // „Pozwól komputerowi wyłączać to urządzenie”: Set-NetAdapterPowerManagement
        // nie ma takiego parametru - to samo pole zmienia okno Menedżera urządzeń
        // przez klasę WMI MSPower_DeviceEnable.
        if matches!(p.allow.as_str(), "Enabled" | "Disabled") {
            script.push_str(&format!(
                "$id = (Get-NetAdapter -Name '{}' -ErrorAction Stop).PnPDeviceID; \
                 $w = @(Get-CimInstance -Namespace root\\wmi -ClassName MSPower_DeviceEnable -ErrorAction Stop | Where-Object {{ $_.InstanceName -like ($id + '_*') }}); \
                 if ($w.Count -eq 0) {{ throw 'MSPower_DeviceEnable' }}; \
                 $w | Set-CimInstance -Property @{{ Enable = ${} }} -ErrorAction Stop; ",
                q(&p.name),
                if p.allow == "Enabled" { "true" } else { "false" }
            ));
        }
        let mut args = String::new();
        if matches!(p.suspend.as_str(), "Enabled" | "Disabled") {
            args.push_str(&format!(" -SelectiveSuspend {}", p.suspend));
        }
        if !args.is_empty() {
            script.push_str(&format!(
                "Set-NetAdapterPowerManagement -Name '{}'{args} -ErrorAction Stop; ",
                q(&p.name)
            ));
        }
    }
    if script.is_empty() {
        return Ok(());
    }
    powershell(&script).map(|_| ())
}

// ---- funkcja Windows: Virtual Machine Platform (DISM)

#[cfg(windows)]
fn dism(args: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("dism.exe")
        .args(["/English", "/Online"])
        .args(args)
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    // 3010 = wymagany restart (sukces).
    match out.status.code() {
        Some(0) | Some(3010) => Ok(text),
        c => Err(format!(
            "DISM {c:?}: {}",
            text.lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
        )),
    }
}

#[cfg(windows)]
fn vmp_enabled() -> Result<Option<bool>, String> {
    let out = dism(&["/Get-FeatureInfo", "/FeatureName:VirtualMachinePlatform"])?;
    let state = out
        .lines()
        .find(|l| l.trim_start().starts_with("State :"))
        .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_lowercase());
    Ok(state.map(|s| s.starts_with("enable")))
}

// ---- sterownik NVIDIA (profil globalny DRS, publiczne NVAPI)

/// Pozycja sterownika: klucz, pary (ustawienie, wartość zalecana); pierwsza
/// para decyduje o stanie. `0` w wartości FPS = wyliczana z odświeżania.
#[cfg(windows)]
const NV_TWEAKS: &[(&str, &[(u32, u32)])] = &[
    // V-Sync: włączona (VSYNCMODE = FORCEON, bez adaptacyjnej - TEAR_DISABLE).
    (
        "nv_vsync",
        &[(0x00A8_79CF, 0x4781_4940), (0x005A_375C, 0x9686_1077)],
    ),
    // Limit klatek (FRL_FPS) poniżej odświeżania monitora.
    ("nv_fps_cap", &[(0x1083_5002, 0)]),
    // Low Latency Mode "On" = maks. 1 klatka przygotowana (PRERENDERLIMIT).
    ("nv_low_latency", &[(0x007B_A09E, 1)]),
    // Tryb zarządzania energią: maksymalna wydajność (PREFERRED_PSTATE).
    ("nv_power", &[(0x1057_EB71, 1)]),
];

/// Odświeżanie głównego monitora (Hz).
#[cfg(windows)]
fn refresh_hz() -> Option<u32> {
    #[link(name = "user32")]
    extern "system" {
        fn EnumDisplaySettingsW(device: *const u16, mode: u32, devmode: *mut u8) -> i32;
    }
    // DEVMODEW: 220 B, dmSize na 68, dmDisplayFrequency na 184.
    let mut dm = [0u8; 220];
    dm[68..70].copy_from_slice(&220u16.to_le_bytes());
    let ok = unsafe { EnumDisplaySettingsW(std::ptr::null(), 0xFFFF_FFFF, dm.as_mut_ptr()) };
    let hz = u32::from_le_bytes(dm[184..188].try_into().ok()?);
    (ok != 0 && hz > 1).then_some(hz)
}

/// Limit FPS dla G-SYNC: ok. 3,5% poniżej odświeżania (co najmniej 3 FPS),
/// żeby liczba klatek nie dobijała do odświeżania (wtedy G-SYNC przestaje działać).
pub fn fps_cap(hz: u32) -> u32 {
    (hz * 965 / 1000).min(hz.saturating_sub(3))
}

#[cfg(windows)]
fn nv_pairs(key: &str) -> Option<Vec<(u32, u32)>> {
    let (_, pairs) = NV_TWEAKS.iter().find(|(k, _)| *k == key)?;
    Some(
        pairs
            .iter()
            .map(|&(id, v)| {
                if key == "nv_fps_cap" {
                    (id, refresh_hz().map(fps_cap).unwrap_or(0))
                } else {
                    (id, v)
                }
            })
            .collect(),
    )
}

#[cfg(windows)]
fn nv_drs() -> Result<crate::nvcp::drs::Drs, String> {
    let api = crate::nvcp::api::Api::load()?;
    crate::nvcp::drs::Drs::open(Arc::new(api))
}

/// Opis wartości ustawienia sterownika.
fn nv_text(key: &str, v: Option<u32>) -> String {
    let Some(v) = v else {
        return text("domyślne sterownika", "driver default");
    };
    match (key, v) {
        ("nv_vsync", 0x4781_4940) => text("włączona", "on"),
        ("nv_vsync", 0x0841_6747) => text("wyłączona", "off"),
        ("nv_vsync", 0x6092_5292) => text("ustawienie aplikacji", "application setting"),
        ("nv_vsync", _) => text("adaptacyjna / szybka", "adaptive / fast"),
        ("nv_fps_cap", 0) => text("wyłączony", "off"),
        ("nv_fps_cap", v) => format!("{v} FPS"),
        ("nv_low_latency", 0) => text("ustawienie aplikacji (Off)", "application setting (Off)"),
        ("nv_low_latency", 1) => text("On - 1 klatka", "On - 1 frame"),
        ("nv_low_latency", v) => crate::trf!("{v} klatki", "{v} frames"),
        ("nv_power", 0) => text("normalny (adaptacyjny)", "normal (adaptive)"),
        ("nv_power", 1) => text("maksymalna wydajność", "prefer maximum performance"),
        ("nv_power", 3) => text("stała wydajność", "prefer consistent performance"),
        ("nv_power", 5) => text("optymalne zużycie energii", "optimal power"),
        (_, v) => format!("0x{v:X}"),
    }
}

#[cfg(windows)]
fn nvidia_items() -> Vec<Item> {
    let drs = match nv_drs() {
        Ok(d) => d,
        Err(_) => return Vec::new(), // bez karty / sterownika NVIDIA pozycji nie pokazujemy
    };
    let hz = refresh_hz();
    let mut out = Vec::new();
    for (key, _) in NV_TWEAKS {
        let pairs = nv_pairs(key).unwrap_or_default();
        let Some(&(id, want)) = pairs.first() else {
            continue;
        };
        let current = drs
            .read_any(&crate::nvcp::drs::Target::Global, id)
            .ok()
            .flatten()
            .and_then(|r| r.value)
            // Brak wpisu w profilu globalnym = wartość domyślna sterownika.
            .or_else(|| drs.defaults(id).map(|(d, _)| d));
        let shown = nv_text(key, current);
        let state = if *key == "nv_fps_cap" && want == 0 {
            State::Unsupported(text(
                "nie udało się odczytać odświeżania monitora",
                "could not read the monitor refresh rate",
            ))
        } else if current == Some(want) {
            State::Optimized(shown)
        } else {
            State::Default(shown)
        };
        let (name, desc, group) = match *key {
            "nv_vsync" => (
                text("NVIDIA: V-Sync włączona (z G-SYNC)", "NVIDIA: V-Sync on (with G-SYNC)"),
                crate::i18n::tr(
                    "Z G-SYNC / FreeSync: V-Sync w sterowniku włączona, w grze wyłączona - bez rwania obrazu przy skokach FPS (zalecenie Blur Busters / NVIDIA). Profil globalny.",
                    "With G-SYNC / FreeSync: V-Sync on in the driver and off in the game - no tearing on FPS spikes (Blur Busters / NVIDIA recommendation). Global profile.",
                ),
                Group::Proven,
            ),
            "nv_fps_cap" => (
                crate::trf!(
                    "NVIDIA: limit klatek {} FPS (odświeżanie {} Hz)",
                    "NVIDIA: frame cap {} FPS ({} Hz refresh)",
                    want,
                    hz.unwrap_or(0)
                ),
                crate::i18n::tr(
                    "Limit nieco poniżej odświeżania trzyma FPS w zakresie G-SYNC - bez kolejki klatek V-Sync i jej opóźnienia. Gry z Reflex ustawiają podobny limit same.",
                    "A cap slightly below the refresh rate keeps FPS inside the G-SYNC range - no V-Sync frame queue and its latency. Games with Reflex set a similar cap themselves.",
                ),
                Group::Proven,
            ),
            "nv_low_latency" => (
                text("NVIDIA: Low Latency Mode On", "NVIDIA: Low Latency Mode On"),
                crate::i18n::tr(
                    "Procesor przygotowuje najwyżej 1 klatkę naprzód - mniejsze opóźnienie wejścia w grach bez Reflex (w grach z Reflex włącz Reflex).",
                    "The CPU prepares at most 1 frame ahead - lower input latency in games without Reflex (in games with Reflex, turn Reflex on).",
                ),
                Group::Proven,
            ),
            _ => (
                text("NVIDIA: tryb energii - maksymalna wydajność", "NVIDIA: power mode - prefer maximum performance"),
                crate::i18n::tr(
                    "Karta trzyma wysokie zegary - bez krótkich spadków przy zmianie stanu P. Kosztem jest wyższy pobór na pulpicie (profil globalny).",
                    "The card keeps high clocks - no short dips on P-state changes. The cost is higher power draw on the desktop (global profile).",
                ),
                Group::Test,
            ),
        };
        out.push(Item {
            key: (*key).into(),
            name,
            desc,
            group,
            restart: false,
            state,
            warning: (*key == "nv_power").then(|| {
                text(
                    "Wyższy pobór mocy karty w spoczynku.",
                    "Higher idle power draw of the card.",
                )
            }),
        });
    }
    out
}

#[cfg(windows)]
fn nv_set(key: &str, on: bool) -> Result<(), String> {
    use crate::nvcp::drs::Target;
    let pairs = nv_pairs(key).ok_or("?")?;
    let mut drs = nv_drs()?;
    if on {
        if pairs.iter().any(|&(_, v)| v == 0) && key == "nv_fps_cap" {
            return Err(text(
                "nie udało się odczytać odświeżania monitora",
                "could not read the monitor refresh rate",
            ));
        }
        let current: Vec<(u32, Option<u32>)> = pairs
            .iter()
            .map(|&(id, _)| {
                (
                    id,
                    drs.read_any(&Target::Global, id)
                        .ok()
                        .flatten()
                        .and_then(|r| r.value),
                )
            })
            .collect();
        remember(key, serde_json::to_value(&current).unwrap_or_default());
        // set_many zapisuje kopię bazy DRS przed pierwszą zmianą i sprawdza odczytem.
        drs.set_many(&Target::Global, &pairs)
    } else {
        let orig: Vec<(u32, Option<u32>)> = original(key)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_else(|| pairs.iter().map(|&(id, _)| (id, None)).collect());
        for (id, value) in orig {
            match value {
                Some(v) => drs.set_many(&Target::Global, &[(id, v)])?,
                None => drs.restore(&Target::Global, &[id])?,
            }
        }
        forget(key);
        Ok(())
    }
}

// ---- plan zasilania

#[cfg(windows)]
const POWER_TWEAKS: &[(&str, &str, &str, u32, u32)] = &[
    // (klucz, podgrupa, ustawienie, wartość zalecana, domyślna Windows gdy brak kopii)
    (
        "usb_suspend",
        "2a737441-1930-4402-8d77-b2bebba308a3",
        "48e6b7a6-50f5-4782-a5d4-53bb8f07e226",
        0,
        1,
    ),
    (
        "pcie_aspm",
        "501a4d13-42af-4429-9fd1-a8139f2c5c96",
        "ee12f906-d277-404b-b6da-e5fa1a576df5",
        0,
        1,
    ),
    // Parkowanie rdzeni: minimalny % rdzeni bez parkowania (100 = bez parkowania).
    // CPMINCORES - rdzenie wydajne (P), CPMINCORES1 - drugi typ (rdzenie E).
    (
        "cpu_parking_p",
        "54533251-82be-4824-96c1-47b60b740d00",
        "0cc5b647-c1df-4637-891a-dec35c318583",
        100,
        10,
    ),
    (
        "cpu_parking_e",
        "54533251-82be-4824-96c1-47b60b740d00",
        "0cc5b647-c1df-4637-891a-dec35c318584",
        100,
        0,
    ),
    // PERFCHECK: co ile ms Windows ocenia obciążenie i zmienia taktowanie
    // oraz rozdział wątków między rdzenie (domyślnie 30 ms w planie Zrównoważony).
    (
        "cpu_perfcheck",
        "54533251-82be-4824-96c1-47b60b740d00",
        "4d2b0152-7d5c-498b-88e2-34345392a2c5",
        1,
        30,
    ),
    // Dysk NVMe: najdłuższy dopuszczalny czas powrotu ze stanu oszczędzania
    // energii (ms). 0 = dysk nie wchodzi w stany, z których wraca z opóźnieniem.
    (
        "nvme_latency",
        "0012ee47-9041-4b5d-9b77-535fba8b1442",
        "fc95af4d-40e7-4b6d-835a-56d131dbc80e",
        0,
        15,
    ),
    (
        "nvme_latency2",
        "0012ee47-9041-4b5d-9b77-535fba8b1442",
        "dbc9e238-6de9-49e3-92cd-8c2b4946b472",
        0,
        100,
    ),
    // PERFINCPOL (dokumentacja Microsoftu dla OEM): jak Windows podnosi
    // taktowanie - 0 stopniowo do stanu idealnego, 2 od razu do najwyższego.
    (
        "cpu_incpol",
        "54533251-82be-4824-96c1-47b60b740d00",
        "465e1f50-b610-473a-ab58-00d1077dc418",
        2,
        0,
    ),
    // CPHEADROOM: zajęcie najmniej obciążonego rdzenia, od którego Windows
    // budzi kolejny rdzeń (domyślnie 50 %); niżej - wcześniej.
    (
        "cpu_headroom",
        "54533251-82be-4824-96c1-47b60b740d00",
        "f735a673-2066-4f80-a0c5-ddee0cf1bf5d",
        10,
        50,
    ),
    // Minimalny stan procesora 100 % - to ustawia przykład profilu GameMode
    // z dokumentacji Microsoftu (profil Trybu gry działa tylko w laptopach
    // z włączoną przez producenta obsługą).
    (
        "cpu_min100",
        "54533251-82be-4824-96c1-47b60b740d00",
        "893dee8e-2bef-41e0-89c6-b55d0929964c",
        100,
        5,
    ),
];

/// Plan "Ultimate Performance" (ukryty wzorzec Windows).
#[cfg(windows)]
const ULTIMATE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

#[cfg(windows)]
fn is_ultimate(g: &power::Guid) -> bool {
    if g.text() == ULTIMATE {
        return true;
    }
    if let Some(v) = original("ultimate_created") {
        if v.as_str() == Some(g.text().as_str()) {
            return true;
        }
    }
    let n = power::name(g).to_lowercase();
    n.contains("ultimate")
        || n.contains("najwyższa wydajność")
        || n.contains("maksymalna wydajność")
}

// ------------------------------------------------------- odczyt wszystkiego

/// Stan krótszego okresu silnika dźwięku: bieżący okres domyślnego wyjścia
/// i czy program go trzyma.
#[cfg(windows)]
fn audio_state() -> State {
    use crate::audio_latency::{any_shortens, endpoint_text, endpoints, wanted};
    let list = endpoints();
    if list.is_empty() {
        return State::Unknown(text("brak aktywnych urządzeń dźwięku", "no active audio devices"));
    }
    // Urządzenia domyślne (wyjście, wyjście do rozmów, mikrofon) - na nich
    // program trzyma krótszy okres; pozostałe tylko do informacji.
    let lines: Vec<String> = list.iter().filter(|e| e.default).map(endpoint_text).collect();
    let others: Vec<String> = list.iter().filter(|e| !e.default).map(endpoint_text).collect();
    let mut summary = lines.join("; ");
    if !others.is_empty() {
        summary.push_str(&crate::trf!("; inne: {}", "; others: {}", others.join("; ")));
    }
    if !any_shortens(&list) {
        return State::Unsupported(crate::trf!(
            "sterowniki domyślnych urządzeń nie obsługują krótszego okresu - {summary}",
            "the default devices' drivers support no shorter period - {summary}"
        ));
    }
    let all_short = list.iter().filter(|e| e.default && e.periods.shortens()).all(|e| e.periods.at_min());
    if wanted() && all_short {
        State::Optimized(summary)
    } else {
        State::Default(summary)
    }
}

fn text(pl: &'static str, en: &'static str) -> String {
    crate::i18n::tr(pl, en).to_owned()
}

#[cfg(windows)]
pub(crate) fn read_all(cpu_x3d: bool) -> Vec<Item> {
    let mut items = Vec::new();
    let reg_item = |key: &str| REG_TWEAKS.iter().find(|t| t.key == key).unwrap();

    // --- grupa A
    let t = reg_item("hvci");
    items.push(Item {
        key: t.key.into(),
        name: text("Memory Integrity (integralność pamięci) wyłączona", "Memory Integrity turned off"),
        desc: crate::i18n::tr(
            "Microsoft: wyłączenie podnosi wydajność w grach o kilka % kosztem ochrony przed wstrzykiwaniem kodu do jądra. Zalecane wyłączać na czas grania. Uwaga: część systemów anti-cheat (Vanguard, FACEIT) może wymagać włączonej integralności pamięci - wtedy gra się nie uruchomi.",
            "Microsoft: turning it off gains a few % in games at the cost of protection against code injection into the kernel. Recommended to turn off while gaming. Note: some anti-cheat systems (Vanguard, FACEIT) may require Memory Integrity to be on - the game will not start without it.",
        ),
        group: Group::Proven,
        restart: true,
        state: reg_state(t, t.path),
        warning: Some(text("Obniża bezpieczeństwo systemu.", "Lowers system security.")),
    });
    items.push(Item {
        key: "vmp".into(),
        name: text("Virtual Machine Platform wyłączona", "Virtual Machine Platform turned off"),
        desc: crate::i18n::tr(
            "Microsoft: wyłączenie zwalnia zasoby hiperwizora. Przestają działać WSL, maszyny wirtualne i aplikacje Android.",
            "Microsoft: turning it off frees hypervisor resources. WSL, virtual machines and Android apps stop working.",
        ),
        group: Group::Proven,
        restart: true,
        state: match vmp_enabled() {
            Ok(Some(true)) => State::Default(text("włączona", "enabled")),
            Ok(Some(false)) => State::Optimized(text("wyłączona", "disabled")),
            Ok(None) => State::Unsupported(text("funkcja niedostępna w tym systemie", "feature not available on this system")),
            Err(e) => State::Unknown(e),
        },
        warning: None,
    });
    for (key, keyword, optimized) in NIC_TWEAKS {
        let (name, desc) = if *key == "nic_moderation" {
            (
                text("Karta sieciowa: Interrupt Moderation wyłączone", "Network adapter: Interrupt Moderation off"),
                crate::i18n::tr(
                    "Intel / Microsoft: pakiety obsługiwane od razu, bez grupowania przerwań - mniejsze opóźnienie kosztem większego obciążenia CPU. Przy ruchu gry koszt jest pomijalny; przy pobieraniu z pełną prędkością łącza przerwań jest kilkanaście razy więcej, więc duże pobieranie w tle w trakcie gry będzie bardziej odczuwalne. Karta restartuje się na 2-3 s.",
                    "Intel / Microsoft: packets are handled immediately without interrupt batching - lower latency at the cost of more CPU load. At game traffic rates the cost is negligible; when downloading at full link speed there are over ten times more interrupts, so a big background download during a game will be felt more. The adapter restarts for 2-3 s.",
                ),
            )
        } else {
            (
                text("Karta sieciowa: Energy Efficient Ethernet wyłączone", "Network adapter: Energy Efficient Ethernet off"),
                crate::i18n::tr(
                    "Karta nie przechodzi w stan oszczędzania energii przy braku ruchu (wybudzanie dodaje opóźnienie). Karta restartuje się na 2-3 s.",
                    "The adapter does not enter power saving when idle (waking up adds latency). The adapter restarts for 2-3 s.",
                ),
            )
        };
        let state = match nic_values(keyword) {
            Ok(v) if v.is_empty() => State::Unsupported(text(
                "karta sieciowa nie ma tego ustawienia",
                "the network adapter has no such setting",
            )),
            Ok(v) if v.iter().all(|n| n.value == *optimized) => State::Optimized(
                v.iter()
                    .map(|n| format!("{}: {}", n.name, on_off(&n.value)))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            Ok(v) => State::Default(
                v.iter()
                    .map(|n| format!("{}: {}", n.name, on_off(&n.value)))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            Err(e) => State::Unknown(e),
        };
        items.push(Item {
            key: (*key).into(),
            name,
            desc,
            group: Group::Proven,
            restart: false,
            state,
            warning: None,
        });
    }
    items.push(Item {
        key: "nic_power".into(),
        name: text(
            "Karta sieciowa: oszczędzanie energii wyłączone",
            "Network adapter: power saving off",
        ),
        desc: crate::i18n::tr(
            "Wyłącza oszczędzanie energii, które ma karta: Green Ethernet, Gigabit Lite, Advanced EEE, Power Saving Mode, Auto Disable Gigabit (Realtek), Ultra Low Power Mode (Intel), Selective Suspend oraz wyłączanie karty przez Windows. Wybudzanie karty dodaje opóźnienie do pakietów. Karta restartuje się na 2-3 s.",
            "Turns off the power saving the adapter has: Green Ethernet, Gigabit Lite, Advanced EEE, Power Saving Mode, Auto Disable Gigabit (Realtek), Ultra Low Power Mode (Intel), Selective Suspend and turning the adapter off by Windows. Waking the adapter adds latency to packets. The adapter restarts for 2-3 s.",
        ),
        group: Group::Proven,
        restart: false,
        state: match nic_power() {
            Ok(p) if p.empty() => State::Unsupported(text(
                "karta sieciowa nie ma ustawień oszczędzania energii",
                "the network adapter has no power saving settings",
            )),
            Ok(p) if p.off() => State::Optimized(p.text()),
            Ok(p) => State::Default(p.text()),
            Err(e) => State::Unknown(e),
        },
        warning: None,
    });
    for (key, sub, setting, optimized, _) in POWER_TWEAKS {
        let (name, desc) = match *key {
            "usb_suspend" => (
                text("Zasilanie: USB Selective Suspend wyłączone", "Power: USB Selective Suspend off"),
                crate::i18n::tr(
                    "Porty USB nie usypiają urządzeń (mysz, klawiatura, interfejs audio) - bez opóźnień przy wybudzaniu. Dotyczy aktywnego planu zasilania (zasilanie sieciowe).",
                    "USB ports do not suspend devices (mouse, keyboard, audio interface) - no wake-up delays. Applies to the active power plan (AC power).",
                ),
            ),
            "pcie_aspm" => (
                text("Zasilanie: PCI Express Link State Power Management wyłączone", "Power: PCI Express Link State Power Management off"),
                crate::i18n::tr(
                    "Łącza PCIe (karta graficzna, NVMe, sieć) nie przechodzą w stany oszczędzania - bez opóźnień przy powrocie do pracy. Dotyczy aktywnego planu zasilania.",
                    "PCIe links (graphics card, NVMe, network) do not enter power saving states - no delays when resuming. Applies to the active power plan.",
                ),
            ),
            "cpu_parking_p" => (
                text("Procesor: parkowanie rdzeni P wyłączone", "CPU: P-core parking off"),
                crate::i18n::tr(
                    "Windows nie usypia (nie parkuje) rdzeni wydajnych - przy nagłym obciążeniu nie trzeba ich wybudzać, co wygładza czasy klatek. Kilka W więcej w spoczynku. Dotyczy aktywnego planu zasilania.",
                    "Windows does not park the performance cores - they do not have to wake up on a sudden load, which smooths frame times. A few W more at idle. Applies to the active power plan.",
                ),
            ),
            "cpu_perfcheck" => (
                text("Procesor: sprawdzanie wydajności co 1 ms", "CPU: performance check every 1 ms"),
                crate::i18n::tr(
                    "Windows co ten odstęp ocenia obciążenie i decyduje o taktowaniu oraz o tym, które rdzenie dostają wątki (domyślnie co 30 ms). Krótszy odstęp ma szybciej reagować na nagłe obciążenie. Zgłaszane przez graczy CS2 na procesorach z rdzeniami P i E jako poprawa 1% low; nie ma niezależnych pomiarów, więc zmierz na stronie FPS przed i po. Nieco wyższy pobór mocy. Dotyczy aktywnego planu zasilania.",
                    "At this interval Windows evaluates the load and decides on clock speed and on which cores get threads (default every 30 ms). A shorter interval should react faster to sudden load. Reported by CS2 players on processors with P and E cores as a 1% low improvement; there are no independent measurements, so measure on the FPS page before and after. Slightly higher power draw. Applies to the active power plan.",
                ),
            ),
            "nvme_latency" => (
                text("Dysk NVMe: bez opóźnień po bezczynności (krótka)", "NVMe drive: no delay after idle (short)"),
                crate::i18n::tr(
                    "W planie Zrównoważony dysk NVMe po 0,2 s bezczynności może przejść w stan oszczędzania energii, z którego wraca do 15 ms. Wartość 0 ms to wyklucza, więc pierwszy odczyt po przerwie (np. doczytanie tekstur) nie czeka na dysk. Opisane w dokumentacji Microsoftu; pomiarów w grach nie ma. Dysk w spoczynku pobiera nieco więcej energii i jest cieplejszy. Dotyczy aktywnego planu zasilania (zasilanie sieciowe).",
                    "In the Balanced plan an NVMe drive may enter a power saving state after 0.2 s of idle, and returning from it takes up to 15 ms. A value of 0 ms rules that out, so the first read after a pause (e.g. streaming textures) does not wait for the drive. Described in Microsoft's documentation; there are no in-game measurements. The idle drive draws a little more power and runs warmer. Applies to the active power plan (AC power).",
                ),
            ),
            "nvme_latency2" => (
                text("Dysk NVMe: bez opóźnień po bezczynności (długa)", "NVMe drive: no delay after idle (long)"),
                crate::i18n::tr(
                    "To samo dla drugiego progu: po 2 s bezczynności dysk może przejść w głębszy stan, z którego wraca do 100 ms. Wartość 0 ms to wyklucza. Dotyczy aktywnego planu zasilania (zasilanie sieciowe).",
                    "The same for the second threshold: after 2 s of idle the drive may enter a deeper state, and returning from it takes up to 100 ms. A value of 0 ms rules that out. Applies to the active power plan (AC power).",
                ),
            ),
            "cpu_incpol" => (
                text("Procesor: od razu najwyższe taktowanie (PERFINCPOL)", "CPU: highest clock at once (PERFINCPOL)"),
                crate::i18n::tr(
                    "Gdy rośnie obciążenie, Windows podnosi taktowanie od razu do najwyższego stanu zamiast stopniowo (zasada „Rakieta” z dokumentacji Microsoftu). Może skrócić pierwsze klatki po nagłym obciążeniu; nieco więcej energii. Ustawienie ukryte, dostrojone przez producentów procesorów - zmierz w teście ustawień (Tune Mark) przed i po. Dotyczy aktywnego planu zasilania.",
                    "When the load rises, Windows raises the clock to the highest state at once instead of step by step (the \"Rocket\" policy from Microsoft's documentation). It may shorten the first frames after a sudden load; slightly more power. A hidden setting tuned by processor vendors - measure it in the setting test (Tune Mark) before and after. Applies to the active power plan.",
                ),
            ),
            "cpu_headroom" => (
                text("Procesor: wcześniejsze budzenie rdzeni (CPHEADROOM 10 %)", "CPU: waking cores earlier (CPHEADROOM 10%)"),
                crate::i18n::tr(
                    "Windows budzi kolejny uśpiony (zaparkowany) rdzeń, gdy najmniej zajęty z aktywnych przekroczy ten próg - domyślnie 50 %, tu 10 %. Rdzenie są gotowe wcześniej, zanim wątki gry zaczną na nie czekać. Ma znaczenie, gdy parkowanie rdzeni jest włączone. Zmierz w teście ustawień (Tune Mark). Dotyczy aktywnego planu zasilania.",
                    "Windows wakes another sleeping (parked) core when the least busy active one goes over this threshold - 50% by default, 10% here. Cores are ready sooner, before the game's threads start waiting for them. It matters when core parking is on. Measure it in the setting test (Tune Mark). Applies to the active power plan.",
                ),
            ),
            "cpu_min100" => (
                text("Procesor: minimalny stan 100 % (jak profil GameMode)", "CPU: minimum state 100% (like the GameMode profile)"),
                crate::i18n::tr(
                    "Procesor nie obniża taktowania poniżej nominalnego. To samo ustawia przykład profilu „GameMode” w dokumentacji Microsoftu - sam profil Trybu gry Windows stosuje tylko w laptopach, którym producent go włączył. Wyższy pobór mocy i temperatura w spoczynku. Zmierz w teście ustawień (Tune Mark). Dotyczy aktywnego planu zasilania.",
                    "The processor does not lower its clock below nominal. The \"GameMode\" profile example in Microsoft's documentation sets the same - Windows applies the Game Mode profile itself only on laptops whose maker enabled it. Higher power draw and temperature at idle. Measure it in the setting test (Tune Mark). Applies to the active power plan.",
                ),
            ),
            _ => (
                text("Procesor: parkowanie rdzeni E wyłączone", "CPU: E-core parking off"),
                crate::i18n::tr(
                    "To samo dla rdzeni energooszczędnych (procesory hybrydowe Intel 12.-14. gen.). Na procesorach bez rdzeni E ustawienie nic nie zmienia.",
                    "The same for the efficient cores (Intel 12th-14th gen hybrid CPUs). On CPUs without E-cores the setting changes nothing.",
                ),
            ),
        };
        // NVMe: stany zasilania dysków z ich opisu (ile trwa powrót z uśpienia).
        let extra = if *key == "nvme_latency" {
            crate::disks::nvme_power().iter().map(|p| format!("; {}", crate::disks::nvme_text(p))).collect::<String>()
        } else {
            String::new()
        };
        // Tryb autonomiczny (PERFAUTONOMOUS, np. Intel Speed Shift): procesor sam
        // wybiera taktowanie, a Windows nie stosuje zasady podnoszenia (dokumentacja
        // Microsoftu: „not applicable when autonomous mode is enabled”).
        let autonomous = *key == "cpu_incpol"
            && power::read_ac(&power::Guid::parse(sub), &power::Guid::parse("8baa4a8a-14c6-4451-8e8b-14bdbd197537")) == Some(1);
        let state = match power::read_ac(&power::Guid::parse(sub), &power::Guid::parse(setting)) {
            _ if autonomous => State::Unsupported(text(
                "procesor sam steruje taktowaniem (tryb autonomiczny, np. Intel Speed Shift) - Windows nie stosuje tej zasady; o taktowaniu decyduje wtedy preferencja energii (EPP)",
                "the processor controls its clock itself (autonomous mode, e.g. Intel Speed Shift) - Windows does not apply this policy; the energy preference (EPP) decides the clock then",
            )),
            Some(v) if v == *optimized => State::Optimized(power_text(key, v) + &extra),
            Some(v) => State::Default(power_text(key, v) + &extra),
            // Część planów (np. po zmianach producenta płyty) nie ma tego ustawienia.
            None => State::Unsupported(text(
                "aktywny plan zasilania nie ma tego ustawienia",
                "the active power plan has no such setting",
            )),
        };
        items.push(Item {
            key: (*key).into(),
            name,
            desc,
            // Sprawdzanie wydajności nie ma potwierdzenia w pomiarach - do przetestowania.
            group: if matches!(*key, "cpu_perfcheck" | "cpu_incpol" | "cpu_headroom" | "cpu_min100") { Group::Test } else { Group::Proven },
            restart: false,
            state,
            // Ryzen X3D z dwoma blokami rdzeni: optymalizator AMD działa przez
            // parkowanie bloku bez 3D V-Cache - wyłączenie parkowania go psuje.
            warning: (cpu_x3d && key.starts_with("cpu_parking")).then(|| {
                text(
                    "Ryzen X3D: na procesorach z dwoma blokami rdzeni (np. 7950X3D, 9950X3D) sterownik AMD kieruje grę na rdzenie z 3D V-Cache, parkując pozostałe. Wyłączenie parkowania psuje ten mechanizm - zostaw je włączone i trzymaj włączony Tryb gry.",
                    "Ryzen X3D: on processors with two core blocks (e.g. 7950X3D, 9950X3D) the AMD driver steers the game to the 3D V-Cache cores by parking the others. Turning parking off breaks that mechanism - leave it on and keep Game Mode on.",
                )
            }),
        });
    }
    items.push(Item {
        key: "ultimate".into(),
        name: text("Plan zasilania Ultimate Performance", "Ultimate Performance power plan"),
        desc: crate::i18n::tr(
            "Ukryty plan Windows bez oszczędzania energii (procesor bez głębokich stanów uśpienia). Program tworzy go i aktywuje; przywrócenie wraca do poprzedniego planu.",
            "Hidden Windows plan without power saving (no deep CPU sleep states). The program creates and activates it; restoring returns to the previous plan.",
        ),
        group: Group::Proven,
        restart: false,
        state: match power::active() {
            Some(g) if is_ultimate(&g) => State::Optimized(power::name(&g)),
            Some(g) => State::Default(power::name(&g)),
            None => State::Unknown(text("nie udało się odczytać planu zasilania", "could not read the power plan")),
        },
        warning: cpu_x3d.then(|| {
            text(
                "Ryzen X3D: Ultimate Performance może przeszkadzać w przydzielaniu gier do rdzeni z 3D V-Cache - zostań przy planie Zrównoważony.",
                "Ryzen X3D: Ultimate Performance can interfere with scheduling games on the 3D V-Cache cores - stay on Balanced.",
            )
        }),
    });
    let t = reg_item("game_mode");
    items.push(Item {
        key: t.key.into(),
        name: text("Tryb gry Windows włączony", "Windows Game Mode on"),
        desc: crate::i18n::tr(
            "Windows nadaje grze priorytet i wstrzymuje część zadań w tle (aktualizacje, powiadomienia).",
            "Windows prioritizes the game and pauses some background tasks (updates, notifications).",
        ),
        group: Group::Proven,
        restart: false,
        state: reg_state(t, t.path),
        warning: None,
    });

    let build = windows_build();
    items.push(Item {
        key: "windowed_games".into(),
        name: text(
            "Optymalizacje dla gier w oknie (Windows 11)",
            "Optimizations for windowed games (Windows 11)",
        ),
        desc: crate::i18n::tr(
            "Gry DirectX 10 i 11 w oknie i w oknie bez ramki dostają nowoczesny model wyświetlania: mniejsze opóźnienie klatek, działające VRR (G-SYNC / FreeSync) i Auto HDR. To samo co przełącznik w Ustawieniach > System > Ekran > Grafika. Gry DirectX 12 mają to od razu. Działa po ponownym uruchomieniu gry; gdyby któraś źle działała, wyłącz to dla niej w tych samych Ustawieniach.",
            "DirectX 10 and 11 games in windowed and borderless mode get the modern presentation model: lower frame latency, working VRR (G-SYNC / FreeSync) and Auto HDR. Same as the switch in Settings > System > Display > Graphics. DirectX 12 games have it already. Takes effect after restarting the game; if a game misbehaves, turn it off for that game in the same Settings page.",
        ),
        group: Group::Proven,
        restart: false,
        state: if build >= 22000 {
            windowed_state()
        } else {
            State::Unsupported(text("wymaga Windows 11", "requires Windows 11"))
        },
        warning: None,
    });

    let (dvr, cap) = (reg_item("game_dvr"), reg_item("game_dvr_capture"));
    let dvr_raw = reg::get_dword(dvr.root, dvr.path, dvr.value).or(dvr.absent);
    let cap_raw = reg::get_dword(cap.root, cap.path, cap.value).or(cap.absent);
    let dvr_text = format!(
        "{}, {}",
        reg_value_text(dvr, reg::get_dword(dvr.root, dvr.path, dvr.value)),
        reg_value_text(cap, reg::get_dword(cap.root, cap.path, cap.value))
    );
    items.push(Item {
        key: "game_dvr".into(),
        name: text(
            "Nagrywanie gier (Game Bar / Game DVR) wyłączone",
            "Game recording (Game Bar / Game DVR) off",
        ),
        desc: crate::i18n::tr(
            "Windows nie nagrywa ani nie buforuje obrazu gier w tle, co zdejmuje obciążenie z karty i procesora. Skrót Win+G nadal otwiera Game Bar. Działa po ponownym uruchomieniu gry.",
            "Windows does not record or buffer game video in the background, which takes load off the card and CPU. Win+G still opens Game Bar. Takes effect after restarting the game.",
        ),
        group: Group::Proven,
        restart: false,
        state: if dvr_raw == Some(0) && cap_raw == Some(0) {
            State::Optimized(dvr_text)
        } else {
            State::Default(dvr_text)
        },
        warning: None,
    });

    items.push(Item {
        key: "mouse_accel".into(),
        name: text(
            "Przyspieszanie wskaźnika myszy wyłączone",
            "Mouse pointer acceleration off",
        ),
        desc: crate::i18n::tr(
            "Wyłącza „Popraw precyzję wskaźnika”: kursor przesuwa się zawsze o tyle samo przy tym samym ruchu myszy, niezależnie od szybkości ruchu. Gry z surowym wejściem (raw input) tego nie używają, ale menu, gry bez raw input i pulpit tak. Działa od razu.",
            "Turns off \"Enhance pointer precision\": the cursor always moves the same distance for the same mouse movement, regardless of speed. Games with raw input ignore it, but menus, games without raw input and the desktop use it. Takes effect immediately.",
        ),
        group: Group::Proven,
        restart: false,
        state: mouse_state(),
        warning: None,
    });

    // Kompresja pamięci i dyski HDD (jedno wywołanie PowerShell, potrzebne niżej).
    let mem_disks = memory_and_disks();
    items.push(Item {
        key: "sysmain".into(),
        name: text(
            "SysMain (Superfetch / Prefetch) wyłączony",
            "SysMain (Superfetch / Prefetch) off",
        ),
        desc: crate::i18n::tr(
            "Usługa wstępnie wczytuje często używane programy do pamięci. Na dyskach SSD nie przyspiesza uruchamiania, a w tle czyta dysk i zajmuje pamięć. Microsoft zaleca jej wyłączenie w systemach czasu rzeczywistego. Tylko dla komputerów bez dysków HDD. Usługa jest zatrzymywana od razu.",
            "The service preloads frequently used programs into memory. On SSDs it does not speed up launching, while it reads the disk and uses memory in the background. Microsoft recommends turning it off for real-time systems. Only for PCs without HDDs. The service is stopped right away.",
        ),
        group: Group::Proven,
        restart: false,
        state: match &mem_disks {
            Ok((_, hdd)) if *hdd > 0 => State::Unsupported(crate::trf!(
                "w komputerze jest dysk HDD ({hdd}) - SysMain przyspiesza go",
                "the PC has a hard disk ({hdd}) - SysMain speeds it up"
            )),
            _ => match service::state("SysMain") {
                Ok((start, running)) if start == service::DISABLED => {
                    State::Optimized(service_text(start, running))
                }
                Ok((start, running)) => State::Default(service_text(start, running)),
                Err(e) => State::Unknown(e),
            },
        },
        warning: None,
    });
    items.extend(nvidia_items());
    if let Some(state) = crate::nv_telemetry::state() {
        items.push(Item {
            key: crate::nv_telemetry::KEY.into(),
            name: text("Telemetria NVIDIA wyłączona", "NVIDIA telemetry off"),
            desc: crate::i18n::tr(
                "Blokuje wtyczki telemetrii sterownika (sesje gier, NvTopps, zdarzenia sterownika), wyłącza logi usług NVIDIA i odcina NVIDIA App od serwera telemetrii. Nie zmienia FPS. Zamknij NVIDIA App przed zmianą; usługi NVIDIA uruchomią się ponownie (kilka sekund). Aktualizacja sterownika albo NVIDIA App może to częściowo cofnąć - przełącznik pokaże wtedy OFF.",
                "Blocks the driver's telemetry plugins (game sessions, NvTopps, driver events), turns off NVIDIA service logs and cuts NVIDIA App off from the telemetry server. Does not change FPS. Close NVIDIA App first; NVIDIA services restart (a few seconds). A driver or NVIDIA App update may partly undo it - the switch then shows OFF.",
            ),
            group: Group::Proven,
            restart: false,
            state,
            warning: Some(text(
                "Automatyczne podkręcanie w NVIDIA App przestaje działać (używa NvTopps).",
                "Automatic Tuning in NVIDIA App stops working (it uses NvTopps).",
            )),
        });
    }

    // --- grupa B
    for d in devices::list() {
        let path = devices::msi_path(&d.id);
        // Faktyczny tryb przerwań teraz (po restarcie zmiana MSISupported działa).
        let irq = devices::interrupts(&d.id);
        let now = irq
            .as_ref()
            .map(|(support, max, irqs)| devices::irq_text(devices::irq_mode(*support, irqs), *support, *max))
            .map(|t| format!("; {t}"))
            .unwrap_or_default();
        // Karta sieciowa albo dysk z obsługą wielu komunikatów, który dostał
        // jeden: wszystkie przerwania trafiają na jeden rdzeń.
        let multi = irq.as_ref().is_some_and(|(support, max, _)| support & devices::SUPPORT_MSIX != 0 && max.unwrap_or(0) > 1);
        let single = irq.as_ref().is_some_and(|(support, _, irqs)| matches!(devices::irq_mode(*support, irqs), Some(devices::Irq::MsiX(1)) | Some(devices::Irq::Msi(1))));
        let one_message = matches!(d.class.as_str(), "Net" | "Storage") && multi && single;
        let state = match reg::get_dword(reg::HKLM, &path, "MSISupported") {
            Some(1) => State::Optimized(text("MSISupported = 1 - MSI włączone", "MSISupported = 1 - MSI on") + &now),
            Some(v) => State::Default(format!("MSISupported = {v}{now}")),
            None => State::Default(text("tryb przerwań wg sterownika", "interrupt mode chosen by the driver") + &now),
        };
        items.push(Item {
            key: format!("msi:{}", d.id),
            name: crate::trf!("Tryb MSI przerwań: {}", "MSI interrupt mode: {}", d.name),
            desc: crate::i18n::tr(
                "Message Signaled Interrupts zamiast współdzielonych linii IRQ - mniej opóźnień DPC, gdy urządzenia dzielą przerwanie. Sterownik Nvidii potrafi to cofnąć przy instalacji; zweryfikuj LatencyMon.",
                "Message Signaled Interrupts instead of shared IRQ lines - less DPC latency when devices share an interrupt. The Nvidia driver may undo it on install; verify with LatencyMon.",
            ),
            group: Group::Test,
            restart: true,
            state,
            warning: one_message.then(|| {
                text(
                    "Urządzenie obsługuje wiele komunikatów przerwań (MSI-X), a dostało jeden - wszystkie jego przerwania obsługuje jeden rdzeń. Według Microsoftu, gdy Windows nie może przydzielić żądanej liczby, przydziela jeden; zwykle powodem jest limit MessageNumberLimit albo sterownik. Sprawdź analizatorem DPC, czy ten rdzeń jest przeciążony.",
                    "The device supports many interrupt messages (MSI-X) but got one - one core handles all its interrupts. According to Microsoft, when Windows cannot allocate the requested number it allocates one; the usual reason is a MessageNumberLimit cap or the driver. Check with the DPC analyzer whether that core is overloaded.",
                )
            }),
        });
        // Rozkładanie komunikatów na wszystkie rdzenie (IrqPolicySpreadMessagesAcrossAllProcessors).
        if matches!(d.class.as_str(), "Net" | "Storage") && multi {
            let policy = format!(r"{}Affinity Policy", devices::msi_path(&d.id).trim_end_matches(r"MessageSignaledInterruptProperties"));
            let state = match reg::get_dword(reg::HKLM, &policy, "DevicePolicy") {
                Some(5) => State::Optimized(text("DevicePolicy = 5 - komunikaty na wszystkich rdzeniach", "DevicePolicy = 5 - messages on all cores")),
                Some(v) => State::Default(crate::trf!("DevicePolicy = {v}", "DevicePolicy = {v}")),
                None => State::Default(text("przypisanie domyślne Windows", "Windows default assignment")),
            };
            items.push(Item {
                key: format!("spread:{}", d.id),
                name: crate::trf!("Przerwania na wszystkich rdzeniach: {}", "Interrupts on all cores: {}", d.name),
                desc: crate::i18n::tr(
                    "Komunikaty przerwań urządzenia (MSI-X) rozkładane na wszystkie rdzenie (zasada IrqPolicySpreadMessagesAcrossAllProcessors z dokumentacji Microsoftu) - kolejki karty sieciowej albo dysku NVMe nie obciążają jednego rdzenia. Microsoft zaleca zasadę domyślną, jeśli nie ma zmierzonej korzyści: porównaj analizatorem DPC (czas na rdzeniach) przed i po. Działa po ponownym uruchomieniu urządzenia albo komputera.",
                    "The device's interrupt messages (MSI-X) are spread across all cores (the IrqPolicySpreadMessagesAcrossAllProcessors policy from Microsoft's documentation) - the network card or NVMe queues do not load one core. Microsoft recommends the default policy unless there is a measured benefit: compare with the DPC analyzer (time on cores) before and after. Takes effect after the device or the computer restarts.",
                ),
                group: Group::Test,
                restart: true,
                state,
                warning: None,
            });
        }
    }
    items.push(Item {
        key: "memory_compression".into(),
        name: text("Kompresja pamięci wyłączona", "Memory compression off"),
        desc: crate::i18n::tr(
            "Windows kompresuje rzadko używane strony pamięci zamiast zapisywać je na dysk; kosztuje to czas procesora przy dostępie do nich. Przy dużej ilości RAM (16 GB i więcej) kompresja rzadko jest potrzebna. Działa po restarcie.",
            "Windows compresses rarely used memory pages instead of writing them to disk; accessing them costs CPU time. With plenty of RAM (16 GB or more) compression is rarely needed. Takes effect after a restart.",
        ),
        group: Group::Test,
        restart: true,
        state: match &mem_disks {
            Ok((true, _)) => State::Default(text("włączona", "on")),
            Ok((false, _)) => State::Optimized(text("wyłączona", "off")),
            Err(e) => State::Unknown(e.clone()),
        },
        warning: Some(text(
            "Przy małej ilości RAM może zwiększyć użycie pliku stronicowania.",
            "With little RAM it may increase paging file use.",
        )),
    });
    items.push(Item {
        key: "audio_latency".into(),
        name: text(
            "Krótsze opóźnienie dźwięku (silnik audio co ~3 ms zamiast 10 ms)",
            "Lower audio latency (audio engine every ~3 ms instead of 10 ms)",
        ),
        desc: crate::i18n::tr(
            "Windows przetwarza dźwięk wszystkich programów paczkami co 10 ms. Wiele sterowników (wbudowane karty Realtek, Microsoft HD Audio) pozwala na krótszy okres, ale Windows włącza go tylko na prośbę programu. Tune Center trzyma cichy strumień z najkrótszym okresem na domyślnym wyjściu, na wyjściu do rozmów (słuchawki np. dla Discorda) i na domyślnym mikrofonie - wtedy cały silnik dźwięku tych urządzeń pracuje w tym tempie. Efekt mierzalny: okres silnika spada z 10 ms do 2,67 ms (ok. 3 ms), więc dźwięk z gry (strzały, kroki, głos) trafia do słuchawek ok. 7 ms szybciej. Działa od razu, dopóki program działa (także w zasobniku); po wyłączeniu wraca 10 ms. Karty USB zwykle zyskują mniej, dźwięk przez HDMI nic. Wskazówka: gdy wbudowana karta ze sterownikiem producenta (np. Realtek) pozwala tylko na 10 ms, w Menedżerze urządzeń zmień jej sterownik na wbudowany w Windows „Urządzenie zgodne ze standardem High Definition Audio” - według Microsoftu obsługuje on okres od 128 próbek (2,67 ms); znikają wtedy dodatki sterownika producenta (np. jego efekty i panel).",
            "Windows processes the audio of all programs in batches every 10 ms. Many drivers (onboard Realtek, Microsoft HD Audio) allow a shorter period, but Windows uses it only when a program asks. Tune Center keeps a silent stream with the shortest period on the default output, the communications output (a headset e.g. for Discord) and the default microphone - then the audio engine of those devices runs at that pace. Measurable effect: the engine period drops from 10 ms to 2.67 ms (about 3 ms), so game sound (shots, footsteps, voice) reaches your headphones about 7 ms sooner. Takes effect immediately, while the program runs (also in the tray); turning it off brings back 10 ms. USB audio usually gains less, HDMI audio nothing. Tip: if onboard audio with the vendor driver (e.g. Realtek) allows only 10 ms, switch its driver in Device Manager to the Windows inbox \"High Definition Audio Device\" - Microsoft states it supports periods from 128 samples (2.67 ms); the vendor driver's extras (e.g. its effects and panel) are lost then.",
        ),
        group: Group::Test,
        restart: false,
        state: audio_state(),
        warning: Some(if crate::audio_latency::on_battery() {
            text(
                "Komputer pracuje na baterii: krótszy okres częściej budzi procesor i według Microsoftu skraca czas pracy na baterii. Przy trzaskach albo przerwach w dźwięku wyłącz tę opcję.",
                "The computer is on battery: a shorter period wakes the processor more often and, according to Microsoft, shortens battery life. If you hear crackling or dropouts, turn this option off.",
            )
        } else {
            text(
                "Krótszy okres to trochę więcej pracy procesora dla dźwięku. Przy trzaskach albo przerwach w dźwięku wyłącz tę opcję.",
                "A shorter period means a little more CPU work for audio. If you hear crackling or dropouts, turn this option off.",
            )
        }),
    });
    let t = reg_item("mouse_background");
    items.push(Item {
        key: t.key.into(),
        name: text(
            "Dane myszy dla okien w tle co 3 ms (Windows 11)",
            "Mouse data for background windows every 3 ms (Windows 11)",
        ),
        desc: crate::i18n::tr(
            "Windows 11 ogranicza dane z myszy dla programów w tle do jednej paczki co 8 ms (125 Hz). 3 ms to najmniejsza wartość, jaką system przyjmuje - pomaga nakładkom, programom do nagrywania i drugiemu oknu gry. Działa od razu dla nowych programów.",
            "Windows 11 limits mouse data for background programs to one batch every 8 ms (125 Hz). 3 ms is the lowest value the system accepts - helps overlays, recording software and a second game window. Takes effect for newly started programs.",
        ),
        group: Group::Test,
        restart: false,
        state: if build >= 22621 {
            reg_state(t, t.path)
        } else {
            State::Unsupported(text("wymaga Windows 11 22H2", "requires Windows 11 22H2"))
        },
        warning: None,
    });
    let t = reg_item("fth");
    items.push(Item {
        key: t.key.into(),
        name: text("Fault Tolerant Heap wyłączony", "Fault Tolerant Heap off"),
        desc: crate::i18n::tr(
            "Po kilku awariach programu Windows na stałe włącza dla niego wolniejszy, „bezpieczniejszy” tryb przydzielania pamięci. Wyłączenie zapobiega spowolnieniu gier, które kiedyś się zawiesiły. Działa po restarcie.",
            "After a program crashes a few times, Windows permanently switches it to a slower, \"safer\" memory allocation mode. Turning it off prevents slowing down games that once crashed. Takes effect after a restart.",
        ),
        group: Group::Test,
        restart: true,
        state: reg_state(t, t.path),
        warning: None,
    });
    let t = reg_item("fast_startup");
    items.push(Item {
        key: t.key.into(),
        name: text("Szybkie uruchamianie wyłączone", "Fast startup off"),
        desc: crate::i18n::tr(
            "Zamknięcie systemu jest pełne zamiast częściowej hibernacji jądra: sterowniki i urządzenia uruchamiają się od nowa przy każdym starcie (mniej problemów po aktualizacjach sterowników, zmianach BIOS-u i podkręcaniu). Start trwa kilka sekund dłużej.",
            "Shutdown is complete instead of a partial kernel hibernation: drivers and devices start fresh at every boot (fewer problems after driver updates, BIOS changes and overclocking). Booting takes a few seconds longer.",
        ),
        group: Group::Test,
        restart: false,
        state: reg_state(t, t.path),
        warning: None,
    });
    let t = reg_item("dynamic_lighting");
    items.push(Item {
        key: t.key.into(),
        name: text(
            "Dynamic Lighting Windows wyłączone",
            "Windows Dynamic Lighting off",
        ),
        desc: crate::i18n::tr(
            "Windows 11 sam steruje podświetleniem zgodnych urządzeń (klawiatury, myszy). Wyłączenie zostawia podświetlenie zakładce RGB i aplikacjom producentów - bez nadpisywania kolorów przez system.",
            "Windows 11 controls the lighting of compatible devices (keyboards, mice) itself. Turning it off leaves lighting to the RGB tab and vendor apps - the system no longer overrides colors.",
        ),
        group: Group::Test,
        restart: false,
        state: if build >= 22621 {
            reg_state(t, t.path)
        } else {
            State::Unsupported(text("wymaga Windows 11", "requires Windows 11"))
        },
        warning: None,
    });
    let t = reg_item("priority");
    items.push(Item {
        key: t.key.into(),
        name: text("Krótkie, równe kwanty czasu (Win32PrioritySeparation = 0x28)", "Short, equal time slices (Win32PrioritySeparation = 0x28)"),
        desc: crate::i18n::tr(
            "Krótkie, stałe kwanty czasu procesora, takie same dla gry i programów w tle. Programy w tle (komunikator głosowy, nagrywanie, dźwięk) szybciej dostają procesor: w Tune Mark z obciążeniem w tle 99. percentyl reakcji systemu spadł z 1,6 do 1,0 ms, a najdłuższe opóźnienia z 6-33 ms do ok. 2 ms. Wynik gry, FPS i 1% low bez zmian. Domyślnie 2 (krótkie zmienne kwanty, 3x dłuższe dla programu na pierwszym planie; to samo co 0x26). Działa od razu.",
            "Short, fixed processor time slices, the same for the game and background programs. Background programs (voice chat, recording, audio) get the processor sooner: in Tune Mark with a background load the 99th percentile of system response fell from 1.6 to 1.0 ms and the longest delays from 6-33 ms to about 2 ms. Game score, FPS and 1% low unchanged. Default 2 (short variable slices, 3x longer for the foreground program; the same as 0x26). Takes effect immediately.",
        ),
        group: Group::Test,
        restart: false,
        state: reg_state(t, t.path),
        warning: None,
    });
    let t = reg_item("responsiveness");
    items.push(Item {
        key: t.key.into(),
        name: text("SystemResponsiveness = 10", "SystemResponsiveness = 10"),
        desc: crate::i18n::tr(
            "Harmonogram multimediów (MMCSS) rezerwuje dla zadań w tle 10% CPU zamiast 20%. Mniejszych wartości Windows i tak nie przyjmuje.",
            "The multimedia scheduler (MMCSS) reserves 10% of CPU for background tasks instead of 20%. Windows does not accept lower values anyway.",
        ),
        group: Group::Test,
        restart: true,
        state: reg_state(t, t.path),
        warning: None,
    });
    let t = reg_item("mpo");
    items.push(Item {
        key: t.key.into(),
        name: text(
            "Multi-Plane Overlay (MPO) wyłączone",
            "Multi-Plane Overlay (MPO) off",
        ),
        desc: crate::i18n::tr(
            "Pulpit (DWM) składa obraz bez nakładek sprzętowych. NVIDIA zaleca to przy migotaniu, czarnych mignięciach i przycięciach w grach w oknie bez ramki oraz przy kilku monitorach o różnym odświeżaniu. Działa po restarcie.",
            "The desktop compositor (DWM) builds the image without hardware overlays. NVIDIA recommends this for flicker, black flashes and stutter in borderless games and with several monitors at different refresh rates. Takes effect after a restart.",
        ),
        group: Group::Test,
        restart: true,
        state: reg_state(t, t.path),
        warning: Some(text(
            "Nieoficjalne ustawienie Microsoftu - nowsze wersje Windows 11 mogą je ignorować. Bez problemów z obrazem lepiej zostawić MPO włączone: bez niego gra w oknie bez ramek, której okno nie pokrywa dokładnie ekranu, wraca do kompozycji pulpitu (w pomiarze ok. 10 ms większe opóźnienie i 15 % mniej FPS).",
            "Not an official Microsoft setting - newer Windows 11 builds may ignore it. Without display problems it is better to keep MPO on: without it a borderless game whose window does not cover the screen exactly falls back to desktop composition (about 10 ms more latency and 15 % fewer FPS in a measurement).",
        )),
    });
    items.retain(|i| !user_registry_item(&i.key) && !RETIRED.contains(&i.key.as_str()));
    items
}

/// Pozycje wycofane z listy (bez mierzalnego efektu w testach A/B albo
/// niezwiązane z grą). Definicje zostają, żeby dało się cofnąć zmianę.
const RETIRED: &[&str] = &["cpu_incpol", "cpu_headroom", "fast_startup"];

/// Wycofane pozycje zmienione wcześniej przez program wracają do wartości
/// Windows (z kopii oryginałów).
#[cfg(windows)]
fn revert_retired() {
    let backup = load_backup();
    for key in RETIRED {
        if backup.values.contains_key(*key) {
            let _ = set(key, false);
        }
    }
}

/// Program działa z pakietu (MSIX, np. Microsoft Store): zapis do rejestru
/// użytkownika zostaje wtedy w pakiecie i Windows go nie widzi.
#[cfg(windows)]
fn packaged() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentPackageFullName(length: *mut u32, name: *mut u16) -> i32;
    }
    const APPMODEL_ERROR_NO_PACKAGE: i32 = 15700;
    let mut length = 0u32;
    // SAFETY: pytanie o samą długość, bez bufora.
    unsafe { GetCurrentPackageFullName(&mut length, std::ptr::null_mut()) != APPMODEL_ERROR_NO_PACKAGE }
}

/// Pozycje zapisujące ustawienia użytkownika w HKEY_CURRENT_USER: Tryb gry,
/// nagrywanie Game Bar, dane myszy dla okien w tle, Dynamic Lighting
/// i (tylko w pakiecie) optymalizacje gier w oknie.
///
/// Od 0.32.2 nie ma ich w zakładce TUNE: pakiet do Microsoft Store nie może
/// zapisywać do rejestru użytkownika (zapis jest wirtualizowany w pakiecie),
/// a zakładka ma wyglądać tak samo w obu wersjach.
/// `set` nadal je obsługuje, żeby "Przywróć ustawienia Windows" cofnęło
/// zmiany zrobione wcześniejszą wersją programu.
#[cfg(windows)]
fn user_registry_item(key: &str) -> bool {
    // SystemResponsiveness: pozycja wycofana - brak pomiarów korzyści.
    (key == "windowed_games" && packaged())
        || key == "responsiveness"
        || REG_TWEAKS
            .iter()
            .any(|t| t.key == key && t.root == reg::HKCU)
}

/// Zmienia pozycję: `on` = wartość zalecana, `off` = oryginał.
#[cfg(windows)]
pub(crate) fn set(key: &str, on: bool) -> Result<(), String> {
    // Usunięte pozycje można tylko przywrócić do oryginału.
    if on && user_registry_item(key) {
        return Err(text(
            "ta pozycja została usunięta z programu",
            "this item was removed from the program",
        ));
    }
    match key {
        // Dwie wartości: Game Bar (nagrywanie) i przechwytywanie aplikacji.
        "game_dvr" => {
            for k in ["game_dvr", "game_dvr_capture"] {
                let t = REG_TWEAKS.iter().find(|t| t.key == k).unwrap();
                reg_set(t.key, t.root, t.path, t.value, t.optimized, on)?;
            }
            return Ok(());
        }
        "windowed_games" => return windowed_set(on),
        "mouse_accel" => return mouse_set(on),
        "memory_compression" => return memory_compression_set(on),
        "sysmain" => return sysmain_set(on),
        crate::nv_telemetry::KEY => return crate::nv_telemetry::set(on),
        "audio_latency" => {
            // Oryginał to "wyłączone" - "Przywróć ustawienia Windows" też to cofa.
            if on {
                remember(key, serde_json::json!(false));
            }
            crate::audio_latency::set(on)?;
            if !on {
                forget(key);
            }
            return Ok(());
        }
        _ => {}
    }
    if let Some(t) = REG_TWEAKS.iter().find(|t| t.key == key) {
        return reg_set(t.key, t.root, t.path, t.value, t.optimized, on);
    }
    if let Some(id) = key.strip_prefix("spread:") {
        let policy = format!(r"{}Affinity Policy", devices::msi_path(id).trim_end_matches("MessageSignaledInterruptProperties"));
        // 5 = IrqPolicySpreadMessagesAcrossAllProcessors.
        return reg_set(key, reg::HKLM, &policy, "DevicePolicy", 5, on);
    }
    if let Some(id) = key.strip_prefix("msi:") {
        return reg_set(
            key,
            reg::HKLM,
            &devices::msi_path(id),
            "MSISupported",
            1,
            on,
        );
    }
    if key == "nic_power" {
        if on {
            let current = nic_power()?;
            remember(key, serde_json::to_value(&current).unwrap_or_default());
            // Kopia sprzed aktualizacji sterownika nie zna jego nowych opcji.
            change_backup(|b| {
                let Some(mut saved) = b.values.get(key).and_then(|v| serde_json::from_value::<NicPower>(v.clone()).ok()) else { return false };
                let added = saved.add_missing(&current);
                if added {
                    b.values.insert(key.to_owned(), serde_json::to_value(&saved).unwrap_or_default());
                }
                added
            });
            // Zapisujemy tylko to, co jest włączone.
            let target = NicPower {
                adv: current
                    .adv
                    .iter()
                    .filter(|k| k.value != "0")
                    .map(|k| NicKeyword {
                        value: "0".into(),
                        ..k.clone()
                    })
                    .collect(),
                pm: current
                    .pm
                    .iter()
                    .map(|p| NicPm {
                        name: p.name.clone(),
                        allow: if p.allow == "Enabled" {
                            "Disabled".into()
                        } else {
                            String::new()
                        },
                        suspend: if p.suspend == "Enabled" {
                            "Disabled".into()
                        } else {
                            String::new()
                        },
                    })
                    .collect(),
            };
            nic_power_write(&target)?;
            if !nic_power()?.off() {
                return Err(text(
                    "karta nie przyjęła wszystkich ustawień",
                    "the adapter did not accept every setting",
                ));
            }
        } else {
            let orig: NicPower = original(key)
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            nic_power_write(&orig)?;
            forget(key);
        }
        return Ok(());
    }
    if let Some((_, keyword, optimized)) = NIC_TWEAKS.iter().find(|(k, _, _)| *k == key) {
        let current = nic_values(keyword)?;
        if on {
            remember(key, serde_json::to_value(&current).unwrap_or_default());
            for n in &current {
                if n.value != *optimized {
                    nic_set(&n.name, keyword, optimized)?;
                }
            }
            if nic_values(keyword)?.iter().any(|n| n.value != *optimized) {
                return Err(text(
                    "karta nie przyjęła wartości",
                    "the adapter did not accept the value",
                ));
            }
        } else {
            let orig: Vec<NicValue> = original(key)
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            for o in &orig {
                nic_set(&o.name, keyword, &o.value)?;
            }
            forget(key);
        }
        return Ok(());
    }
    if let Some((_, sub, setting, optimized, default)) =
        POWER_TWEAKS.iter().find(|(k, ..)| *k == key)
    {
        let (sub, setting) = (power::Guid::parse(sub), power::Guid::parse(setting));
        if on {
            remember(key, serde_json::json!(power::read_ac(&sub, &setting)));
            if let Err(e) = power::write_ac(&sub, &setting, *optimized) {
                // Błąd 13: definicja ustawienia bez zakresu (ValueMin/ValueMax) - bywa
                // usunięty przez programy do "optymalizacji". Uzupełniamy standardowy
                // zakres 0-100 % i próbujemy ponownie.
                if !(e.ends_with(": 13") && key.starts_with("cpu_parking")) {
                    return Err(e);
                }
                let (_, sub_s, set_s, ..) = POWER_TWEAKS.iter().find(|(k, ..)| *k == key).unwrap();
                let def = format!(
                    r"SYSTEM\CurrentControlSet\Control\Power\PowerSettings\{sub_s}\{set_s}"
                );
                reg::set_dword(reg::HKLM, &def, "ValueMin", Some(0))?;
                reg::set_dword(reg::HKLM, &def, "ValueMax", Some(100))?;
                power::write_ac(&sub, &setting, *optimized)?;
            }
            if power::read_ac(&sub, &setting) != Some(*optimized) {
                return Err(text(
                    "plan zasilania nie przyjął wartości",
                    "the power plan did not accept the value",
                ));
            }
        } else {
            let orig: Option<u32> = original(key)
                .and_then(|v| serde_json::from_value(v).ok())
                .flatten();
            // Bez kopii: wartość domyślna Windows dla tego ustawienia.
            power::write_ac(&sub, &setting, orig.unwrap_or(*default))?;
            forget(key);
        }
        return Ok(());
    }
    if key.starts_with("nv_") {
        return nv_set(key, on);
    }
    match key {
        "vmp" => {
            if on {
                remember(key, serde_json::json!(vmp_enabled()?));
                dism(&[
                    "/Disable-Feature",
                    "/FeatureName:VirtualMachinePlatform",
                    "/NoRestart",
                ])?;
            } else {
                dism(&[
                    "/Enable-Feature",
                    "/FeatureName:VirtualMachinePlatform",
                    "/All",
                    "/NoRestart",
                ])?;
                forget(key);
            }
            Ok(())
        }
        "ultimate" => {
            if on {
                let prev = power::active().ok_or("PowerGetActiveScheme")?;
                remember(key, serde_json::json!(prev.text()));
                let plan = match original("ultimate_created")
                    .and_then(|v| v.as_str().map(power::Guid::parse))
                {
                    Some(g) if power::set_active(&g).is_ok() => g,
                    _ => {
                        let g = power::duplicate(&power::Guid::parse(ULTIMATE))?;
                        change_backup(|b| {
                            b.values.insert("ultimate_created".into(), serde_json::json!(g.text()));
                            true
                        });
                        g
                    }
                };
                power::set_active(&plan)?;
                if power::active() != Some(plan) {
                    return Err(text(
                        "plan nie został aktywowany",
                        "the plan was not activated",
                    ));
                }
            } else {
                // Poprzedni plan albo "Zrównoważony", gdy kopii brak.
                let prev = original(key)
                    .and_then(|v| v.as_str().map(power::Guid::parse))
                    .unwrap_or_else(|| power::Guid::parse("381b4222-f694-41f0-9685-ff5bb260df2e"));
                power::set_active(&prev)?;
                forget(key);
            }
            Ok(())
        }
        _ => Err(format!("? {key}")),
    }
}

// ---------------------------------------------------------- wątek i stan

/// Stan widoczny dla interfejsu.
#[derive(Default, Clone)]
pub struct Snapshot {
    pub items: Vec<Item>,
    pub loading: bool,
    /// Pozycja w trakcie zmiany.
    pub busy: Option<String>,
    /// Ostatni wynik: (tekst, błąd?).
    pub message: Option<(String, bool)>,
    /// Czy w kopii są wartości do przywrócenia.
    pub has_backup: bool,
}

enum Cmd {
    Refresh,
    Set(String, bool),
    RestoreAll,
    RestorePoint,
}

/// Co „Przywróć ustawienia Windows” robi z pozycją z kopii.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Restore {
    /// W systemie nadal jest wartość ustawiona przez program - cofnąć.
    Revert,
    /// Wartość jest już inna niż ustawiona przez program: zmieniona od tamtej
    /// pory poza programem albo już przywrócona. Nie nadpisujemy jej, a wpis
    /// kopii przestaje być potrzebny.
    Drop,
    /// Pozycji nie da się teraz odczytać - zostaje na później.
    Keep,
}

/// `state` - stan pozycji odczytany przed cofaniem; `None` - wpis kopii bez
/// pozycji na liście (plany zasilania, ustawienia sterownika), cofany jak dotąd.
fn restore_action(state: Option<&State>) -> Restore {
    match state {
        None | Some(State::Optimized(_)) => Restore::Revert,
        Some(State::Default(_)) => Restore::Drop,
        Some(State::Unsupported(_) | State::Unknown(_)) => Restore::Keep,
    }
}

/// Punkt przywracania systemu. Windows pozwala na jeden na dobę, więc na czas
/// tworzenia limit jest zdejmowany (`SystemRestorePointCreationFrequency` = 0)
/// i potem przywracany. Ochrony systemu program nie włącza sam.
#[cfg(windows)]
fn create_restore_point() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const PATH: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore";
    const NAME: &str = "SystemRestorePointCreationFrequency";
    let before = reg::get_dword(reg::HKLM, PATH, NAME);
    reg::set_dword(reg::HKLM, PATH, NAME, Some(0))?;
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", "Checkpoint-Computer -Description 'Tune Center' -RestorePointType MODIFY_SETTINGS -ErrorAction Stop"])
        .creation_flags(0x0800_0000)
        .output();
    let _ = reg::set_dword(reg::HKLM, PATH, NAME, before);
    let out = out.map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let first = err.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Checkpoint-Computer").to_owned();
    Err(crate::trf!(
        "Nie udało się utworzyć punktu przywracania ({first}). Sprawdź, czy ochrona systemu jest włączona dla dysku C: (Właściwości systemu > Ochrona systemu).",
        "Could not create a restore point ({first}). Check that system protection is on for drive C: (System Properties > System Protection)."
    ))
}

/// Wątek zakładki: odczyt i zmiany (DISM i PowerShell trwają kilka sekund).
pub struct Tune {
    tx: Sender<Cmd>,
    shared: Arc<Mutex<Snapshot>>,
    started: bool,
    /// Język, w którym powstały nazwy i opisy pozycji (odczyt w tle
    /// tłumaczy je raz); po zmianie języka lista jest odczytywana ponownie.
    english: bool,
    /// Przewinąć listę na górę przy pierwszym wyświetleniu pozycji.
    scroll_top: bool,
    /// Strona System pokazuje diagnostykę zamiast tweaków.
    pub diagnostics: bool,
    /// Pomiar opóźnienia dźwięku głośnik → mikrofon: w toku i ostatnie wyniki
    /// (opis okresu silnika, ms albo błąd).
    audio_probe: Arc<Mutex<(bool, Vec<(String, Result<f32, String>)>)>>,
}

impl Tune {
    pub fn new(cpu_x3d: bool, repaint: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let shared = Arc::new(Mutex::new(Snapshot::default()));
        let s = shared.clone();
        crate::spawn("tune", move || worker(rx, s, cpu_x3d, repaint));
        Self {
            tx,
            shared,
            started: false,
            english: false,
            scroll_top: true,
            diagnostics: false,
            audio_probe: Arc::default(),
        }
    }

    /// Pierwszy odczyt dopiero przy otwarciu zakładki (PowerShell i DISM).
    pub fn ensure_loaded(&mut self) {
        if !self.started {
            self.started = true;
            self.english = crate::i18n::english();
            let _ = self.tx.send(Cmd::Refresh);
        }
    }

    pub fn refresh(&self) {
        let _ = self.tx.send(Cmd::Refresh);
    }

    pub fn set(&self, key: &str, on: bool) {
        let _ = self.tx.send(Cmd::Set(key.to_owned(), on));
    }

    pub fn restore_all(&self) {
        let _ = self.tx.send(Cmd::RestoreAll);
    }

    pub fn restore_point(&self) {
        let _ = self.tx.send(Cmd::RestorePoint);
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

fn worker(rx: Receiver<Cmd>, shared: Arc<Mutex<Snapshot>>, cpu_x3d: bool, repaint: impl Fn()) {
    let update = |f: &dyn Fn(&mut Snapshot)| {
        if let Ok(mut s) = shared.lock() {
            f(&mut s);
        }
        repaint();
    };
    #[cfg(windows)]
    let mut retired = false;
    while let Ok(cmd) = rx.recv() {
        // Przy pierwszym odczycie: wycofane pozycje wracają do wartości Windows.
        #[cfg(windows)]
        if !retired {
            retired = true;
            revert_retired();
        }
        match cmd {
            Cmd::Refresh => {}
            Cmd::Set(key, on) => {
                update(&|s| s.busy = Some(key.clone()));
                #[cfg(windows)]
                let result = set(&key, on);
                #[cfg(not(windows))]
                let result: Result<(), String> = Err("Windows".into());
                let msg = match result {
                    Ok(()) => (
                        text(
                            "Zapisano i sprawdzono odczytem.",
                            "Saved and verified by reading back.",
                        ),
                        false,
                    ),
                    Err(e) => (e, true),
                };
                update(&|s| s.message = Some(msg.clone()));
            }
            Cmd::RestoreAll => {
                let keys: Vec<String> = load_backup()
                    .values
                    .keys()
                    .filter(|k| !internal(k))
                    .cloned()
                    .collect();
                // Stan sprzed cofania: cofamy tylko to, co nadal ustawił program.
                #[cfg(windows)]
                let before = read_all(cpu_x3d);
                #[cfg(not(windows))]
                let before: Vec<Item> = Vec::new();
                let mut errors = Vec::new();
                let mut skipped = Vec::new();
                for key in keys {
                    let item = before.iter().find(|i| i.key == key);
                    // Telemetria NVIDIA sama pomija to, co zmieniło się od tamtej
                    // pory; po aktualizacji sterownika część zmian nadal działa.
                    #[cfg(windows)]
                    let item = item.filter(|i| i.key != crate::nv_telemetry::KEY);
                    match restore_action(item.map(|i| &i.state)) {
                        Restore::Revert => {
                            update(&|s| s.busy = Some(key.clone()));
                            #[cfg(windows)]
                            if let Err(e) = set(&key, false) {
                                errors.push(format!("{key}: {e}"));
                            }
                        }
                        Restore::Drop => {
                            forget(&key);
                            skipped.push(item.map_or(key.clone(), |i| i.name.clone()));
                        }
                        Restore::Keep => {}
                    }
                }
                let msg = if !errors.is_empty() {
                    (errors.join("; "), true)
                } else if skipped.is_empty() {
                    (
                        text(
                            "Przywrócono ustawienia Windows sprzed zmian.",
                            "Windows settings restored to their state before the changes.",
                        ),
                        false,
                    )
                } else {
                    (
                        crate::trf!(
                            "Przywrócono ustawienia Windows sprzed zmian. Pominięto (zmienione od tamtej pory poza programem albo już przywrócone): {}.",
                            "Windows settings restored to their state before the changes. Skipped (changed outside the program since, or already restored): {}.",
                            skipped.join(", ")
                        ),
                        false,
                    )
                };
                update(&|s| s.message = Some(msg.clone()));
            }
            Cmd::RestorePoint => {
                update(&|s| s.busy = Some("restore_point".into()));
                #[cfg(windows)]
                let result = create_restore_point();
                #[cfg(not(windows))]
                let result: Result<(), String> = Err("Windows".into());
                let msg = match result {
                    Ok(()) => (text("Utworzono punkt przywracania systemu „Tune Center”.", "System restore point “Tune Center” created."), false),
                    Err(e) => (e, true),
                };
                update(&|s| s.message = Some(msg.clone()));
            }
        }
        update(&|s| {
            s.busy = None;
            s.loading = true;
        });
        #[cfg(windows)]
        let items = read_all(cpu_x3d);
        #[cfg(not(windows))]
        let items = Vec::new();
        let has_backup = load_backup().values.keys().any(|k| !internal(k));
        update(&|s| {
            s.items = items.clone();
            s.loading = false;
            s.has_backup = has_backup;
        });
    }
}

#[cfg(test)]
mod backup_tests {
    use super::*;

    #[test]
    fn concurrent_changes_and_broken_file() {
        let dir = std::env::temp_dir().join(format!("tc-backup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tune-backup.json");
        std::thread::scope(|s| {
            for t in 0..4 {
                let path = &path;
                s.spawn(move || {
                    for i in 0..25 {
                        change_backup_at(path, |b| b.values.insert(format!("k{t}_{i}"), i.into()).is_none());
                    }
                });
            }
        });
        assert_eq!(read_backup(&path).values.len(), 100);
        // Uszkodzony plik zostaje obok, nie jest po cichu nadpisany.
        std::fs::write(&path, "{\"values\": {\"a\"").unwrap();
        change_backup_at(&path, |b| b.values.insert("n".into(), 1.into()).is_none());
        assert_eq!(std::fs::read_to_string(path.with_extension("json.bad")).unwrap(), "{\"values\": {\"a\"");
        assert_eq!(read_backup(&path).values.len(), 1);
        assert!(internal("gpu_plan_active") && internal("ultimate_created") && !internal("nic_power"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::power::Guid;

    #[test]
    fn interrupt_modes() {
        use super::devices::{irq_mode, Irq, SUPPORT_MSI, SUPPORT_MSIX};
        // Komunikaty MSI mają ujemne numery przerwań (32 bity ze znakiem).
        let msg = |n: i32| n as u32 as u64;
        assert_eq!(irq_mode(1 | SUPPORT_MSI | SUPPORT_MSIX, &[msg(-2), msg(-3), msg(-4)]), Some(Irq::MsiX(3)));
        assert_eq!(irq_mode(1 | SUPPORT_MSI, &[msg(-5)]), Some(Irq::Msi(1)));
        assert_eq!(irq_mode(1 | SUPPORT_MSI, &[16]), Some(Irq::Line(16)));
        assert_eq!(irq_mode(1, &[]), None);
    }

    /// Nowe pozycje strony System z ich stanem na tym komputerze:
    /// `cargo test tune_new_items_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn tune_new_items_live() {
        for i in super::read_all(false) {
            let k = i.key.as_str();
            if k.starts_with("msi:") || k.starts_with("spread:") || k.starts_with("cpu_") || k.starts_with("nvme_") || k == "audio_latency" {
                eprintln!("{k}
  {:?}
  warning: {:?}", i.state, i.warning.as_deref().map(|w| w.chars().take(60).collect::<String>()));
            }
        }
    }

    /// Tryb przerwań urządzeń z pozycji MSI na tym komputerze:
    /// `cargo test interrupts_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn interrupts_live() {
        for d in super::devices::list() {
            let r = super::devices::interrupts(&d.id);
            let text = r.as_ref().map(|(s, m, i)| super::devices::irq_text(super::devices::irq_mode(*s, i), *s, *m));
            eprintln!("{} [{}]: {:?} -> {:?}", d.name, d.class, r, text);
        }
    }

    #[test]
    fn guid_roundtrip() {
        let s = "e9a42b02-d5df-448d-aa00-03f14749eb61";
        assert_eq!(Guid::parse(s).text(), s);
    }

    /// Selective Suspend bez słowa kluczowego sterownika nie jest do zmiany.
    #[test]
    fn nic_suspend_needs_driver_keyword() {
        use super::{NicKeyword, NicPm, NicPower};
        let pm = |name: &str| NicPm {
            name: name.into(),
            allow: "Disabled".into(),
            suspend: "Enabled".into(),
        };
        let p = NicPower {
            adv: vec![NicKeyword {
                name: "USB".into(),
                keyword: "*SelectiveSuspend".into(),
                value: "1".into(),
            }],
            pm: vec![pm("Ethernet"), pm("USB")],
        }
        .settable();
        assert_eq!(p.pm[0].suspend, "Unsupported");
        assert_eq!(p.pm[1].suspend, "Enabled");
        assert!(!p.off());

        let realtek = NicPower {
            adv: Vec::new(),
            pm: vec![pm("Ethernet")],
        }
        .settable();
        assert!(realtek.off());
        assert!(!realtek.text().contains("Selective"));
    }

    /// Odczyt wszystkich pozycji bez zmian: `cargo test tune_read -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn tune_read() {
        for i in super::read_all(false) {
            println!("{:?} {:<70} {:?}", i.group, i.name, i.state);
        }
    }
}

// ------------------------------------------------------------ interfejs

impl Tune {
    /// `options` rysuje opcje na czas gry nad listą tweaków, `diagnostics` -
    /// drugi widok strony. Każdy widok przewija się w całości: w zwykłym oknie
    /// diagnostyka nad listą zajmowała całą wysokość i tweaków nie było widać.
    pub fn ui(
        &mut self,
        ui: &mut eframe::egui::Ui,
        elevated: bool,
        options: &mut dyn FnMut(&mut eframe::egui::Ui),
        diagnostics: &mut dyn FnMut(&mut eframe::egui::Ui),
    ) {
        use crate::icons::Icon;
        use crate::theme;
        use eframe::egui::{self, RichText};

        self.ensure_loaded();
        if self.english != crate::i18n::english() {
            self.english = crate::i18n::english();
            self.refresh();
        }
        let snap = self.snapshot();
        let idle = snap.busy.is_none() && !snap.loading;

        theme::heading(
            ui,
            Icon::Gauge,
            "System",
        );
        ui.horizontal(|ui| {
            for (page, icon, label) in [
                (false, Icon::Options, crate::i18n::tr("Tweaki", "Tweaks")),
                (true, Icon::Sensors, crate::i18n::tr("Diagnostyka i naprawa", "Diagnostics and repair")),
            ] {
                if theme::sub_tab_icon(ui, Some(icon), label, self.diagnostics == page).clicked() {
                    self.diagnostics = page;
                }
            }
        });
        ui.add_space(4.0);
        if self.diagnostics {
            egui::ScrollArea::vertical().id_salt("tune_diagnostics").auto_shrink([false, false]).show(ui, |ui| diagnostics(ui));
            return;
        }
        theme::info(
            ui,
            crate::i18n::tr(
                "Ustawienia Windows wpływające na opóźnienia wejścia i DPC. Przełącznik pokazuje stan odczytany z systemu: ON (zielony) = ustawiona wartość zalecana, OFF (czerwony) = wartość Windows; kliknięcie przełącza. Przed pierwszą zmianą program zapisuje oryginalne wartości (tune-backup.json) i sprawdza każdy zapis odczytem. Zmieniaj po jednej pozycji i porównuj pomiar na stronie Stutter przed i po.",
                "Windows settings that affect input latency and DPC. The switch shows the state read from the system: ON (green) = recommended value set, OFF (red) = Windows value; click to toggle. Before the first change the program saves the original values (tune-backup.json) and verifies every write by reading back. Change one item at a time and compare a measurement on the Stutter page before and after.",
            ),
        );
        if !elevated {
            ui.label(
                RichText::new(crate::i18n::tr(
                    "Większość pozycji wymaga uprawnień administratora - użyj przycisku \"Uruchom jako administrator\" na dole okna.",
                    "Most items require administrator rights - use the \"Run as administrator\" button at the bottom of the window.",
                ))
                .color(theme::warn()),
            );
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if theme::primary_button(ui, Some(Icon::Refresh), crate::i18n::tr("Odczytaj ponownie", "Read again"), idle).clicked() {
                self.refresh();
            }
            if theme::primary_button(
                ui,
                Some(Icon::Swap),
                crate::i18n::tr("Przywróć ustawienia Windows", "Restore Windows settings"),
                idle && snap.has_backup,
            )
            .on_hover_text(crate::i18n::tr(
                "Cofa zmiany zrobione w tej zakładce do wartości sprzed pierwszej zmiany. Pozycje, które od tamtej pory zmieniłeś poza programem (albo zmieniła je aktualizacja), zostają bez zmian - program ich nie nadpisuje.",
                "Reverts the changes made in this tab to the values before the first change. Items you changed outside the program since (or that an update changed) are left alone - the program does not overwrite them.",
            ))
            .clicked()
            {
                self.restore_all();
            }
            if theme::primary_button(ui, Some(Icon::Check), crate::i18n::tr("Utwórz punkt przywracania", "Create a restore point"), idle)
                .on_hover_text(crate::i18n::tr(
                    "Punkt przywracania systemu Windows przed zmianami - pełne cofnięcie przez Ochronę systemu, gdyby coś poszło źle. Trwa do minuty. Wymaga włączonej ochrony systemu dla dysku C:.",
                    "A Windows system restore point before making changes - a full rollback through System Protection if something goes wrong. Takes up to a minute. Needs system protection turned on for drive C:.",
                ))
                .clicked()
            {
                self.restore_point();
            }
            if snap.loading {
                ui.spinner();
                ui.label(RichText::new(crate::i18n::tr("Odczyt...", "Reading...")).color(theme::muted()));
            }
            if let Some((msg, error)) = &snap.message {
                ui.label(RichText::new(msg).size(12.5).color(if *error { theme::warn() } else { theme::ok() }));
            }
        });
        ui.add_space(8.0);
        let mut change: Option<(String, bool)> = None;
        // Po pierwszym odczycie lista zaczyna się od góry.
        let mut scroll = egui::ScrollArea::vertical();
        if self.scroll_top && !snap.items.is_empty() {
            self.scroll_top = false;
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.id_salt("tune_scroll").auto_shrink([false, false]).show(ui, |ui| {
            options(ui);
            ui.add_space(8.0);
            let width = ui.available_width() - 2.0 * 16.0 - 4.0;
            for (group, title, icon) in [
                (
                    Group::Proven,
                    crate::i18n::tr(
                        "Sprawdzone (Microsoft, producenci sprzętu)",
                        "Proven (Microsoft, hardware vendors)",
                    ),
                    Icon::Check,
                ),
                (
                    Group::Test,
                    crate::i18n::tr(
                        "Do przetestowania na Twoim sprzęcie",
                        "To test on your hardware",
                    ),
                    Icon::Gauge,
                ),
            ] {
                let items: Vec<&Item> = snap.items.iter().filter(|i| i.group == group).collect();
                if items.is_empty() {
                    continue;
                }
                theme::card(12, 16).show(ui, |ui| {
                    ui.set_width(width);
                    theme::subheading(ui, icon, title);
                    let available = items
                        .iter()
                        .filter(|i| matches!(i.state, State::Optimized(_) | State::Default(_)))
                        .count();
                    let on = items
                        .iter()
                        .filter(|i| matches!(i.state, State::Optimized(_)))
                        .count();
                    ui.label(
                        RichText::new(crate::trf!(
                            "Włączone: {on} z {available} dostępnych",
                            "On: {on} of {available} available"
                        ))
                        .size(12.5)
                        .color(theme::muted()),
                    );
                    let mut msi_note = false;
                    for item in items {
                        // Opis trybu MSI raz, nad listą urządzeń.
                        if item.key.starts_with("msi:") && !msi_note {
                            msi_note = true;
                            ui.add_space(6.0);
                            theme::info(ui, item.desc);
                        }
                        ui.add_space(6.0);
                        if let Some(c) = item_ui(
                            ui,
                            item,
                            idle,
                            elevated || item.key == "game_mode",
                            snap.busy.as_deref(),
                        ) {
                            change = Some(c);
                        }
                        if item.key == "audio_latency" {
                            self.audio_probe_ui(ui);
                        }
                    }
                });
                ui.add_space(12.0);
            }
        });
        if let Some((key, on)) = change {
            self.set(&key, on);
        }
    }
}

impl Tune {
    /// Przycisk pomiaru opóźnienia dźwięku pod pozycją „Krótsze opóźnienie
    /// dźwięku” i ostatnie wyniki (z opisem okresu silnika w chwili pomiaru) -
    /// do porównania przed i po włączeniu opcji.
    fn audio_probe_ui(&mut self, ui: &mut eframe::egui::Ui) {
        use eframe::egui::RichText;
        let (running, results) = self.audio_probe.lock().map(|s| (s.0, s.1.clone())).unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.add_space(28.0);
            let button = ui
                .add_enabled(!running, eframe::egui::Button::new(crate::i18n::tr("Zmierz opóźnienie dźwięku", "Measure audio latency")))
                .on_hover_text(crate::i18n::tr(
                    "Odtwarza krótki cichy impuls na domyślnym wyjściu i nagrywa go domyślnym mikrofonem (metoda z dokumentacji Microsoftu). Wynik to czas od podania dźwięku do jego usłyszenia: silnik dźwięku, bufory obu urządzeń i droga głośnik → mikrofon. Zmierz przed i po włączeniu opcji. Przy słuchawkach albo wyjściu, do którego nic nie jest podłączone, mikrofon nie usłyszy impulsu - potrzebny głośnik.",
                    "Plays a short quiet click on the default output and records it with the default microphone (a method from Microsoft's documentation). The result is the time from handing over the sound to hearing it: the audio engine, both devices' buffers and the speaker → microphone path. Measure before and after turning the option on. With headphones or an output with nothing connected the microphone will not hear the click - it needs a speaker.",
                ));
            if button.clicked() {
                let shared = self.audio_probe.clone();
                if let Ok(mut s) = shared.lock() {
                    s.0 = true;
                }
                let ctx = ui.ctx().clone();
                crate::spawn("audio-round-trip", move || {
                    let label = crate::audio_latency::endpoints()
                        .iter()
                        .find(|e| e.default && !e.capture)
                        .map(|e| crate::trf!("okres {} ms", "period {} ms", crate::audio_latency::ms_text(e.periods.current_ms)))
                        .unwrap_or_default();
                    let r = crate::audio_latency::round_trip();
                    if let Ok(mut s) = shared.lock() {
                        s.0 = false;
                        s.1.insert(0, (label, r));
                        s.1.truncate(3);
                    }
                    ctx.request_repaint();
                });
            }
            if running {
                ui.spinner();
            }
            for (label, r) in &results {
                let text = match r {
                    Ok(ms) => crate::trf!("{ms:.1} ms ({label})", "{ms:.1} ms ({label})"),
                    Err(e) => e.clone(),
                };
                ui.label(RichText::new(text).small().color(if r.is_ok() { crate::theme::text() } else { crate::theme::warn() }));
            }
        });
    }
}

/// Wiersz pozycji; zwraca żądaną zmianę (klucz, włączyć zalecaną wartość?).
fn item_ui(
    ui: &mut eframe::egui::Ui,
    item: &Item,
    idle: bool,
    allowed: bool,
    busy: Option<&str>,
) -> Option<(String, bool)> {
    use crate::theme;
    use eframe::egui::{self, RichText};

    let mut change = None;
    let (switch, detail) = match &item.state {
        State::Optimized(v) => (theme::SwitchState::On, v.clone()),
        State::Default(v) => (theme::SwitchState::Off, v.clone()),
        State::Unsupported(v) => (theme::SwitchState::NotApplicable, v.clone()),
        // Nieznany stan: przełącznik nieaktywny, plakietka z błędem.
        State::Unknown(v) => (theme::SwitchState::NotApplicable, v.clone()),
    };
    let detail = Some(detail);
    let toggleable = matches!(item.state, State::Optimized(_) | State::Default(_));
    ui.horizontal(|ui| {
        let on = matches!(item.state, State::Optimized(_));
        let enabled = idle && allowed && toggleable;
        // Przełącznik pokazuje stan odczytany z Windows; kliknięcie zgłasza
        // zmianę, a gałka przesuwa się dopiero po zapisie i odczycie.
        if theme::switch(ui, &item.key, switch, enabled).clicked() {
            change = Some((item.key.clone(), !on));
        }
        ui.add_space(4.0);
        let name_color = if toggleable {
            theme::text()
        } else {
            theme::muted()
        };
        ui.label(RichText::new(&item.name).size(14.0).color(name_color));
        if busy == Some(item.key.as_str()) {
            ui.spinner();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if matches!(item.state, State::Unknown(_)) {
                crate::history::badge(
                    ui,
                    crate::i18n::tr("BŁĄD ODCZYTU", "READ ERROR"),
                    theme::warn(),
                );
            }
            if item.restart {
                crate::history::badge(ui, crate::i18n::tr("RESTART", "RESTART"), theme::warn())
                    .on_hover_text(crate::i18n::tr(
                        "Działa po ponownym uruchomieniu komputera.",
                        "Takes effect after restarting the computer.",
                    ));
            }
        });
    });
    ui.horizontal(|ui| {
        ui.add_space(78.0);
        ui.vertical(|ui| {
            if !item.key.starts_with("msi:") {
                ui.add(
                    egui::Label::new(RichText::new(item.desc).size(12.0).color(theme::muted()))
                        .wrap(),
                );
            }
            if let Some(d) = detail {
                // Bieżąca wartość wyraźnie, przy każdej pozycji.
                let label = if toggleable {
                    crate::i18n::tr("Obecnie ustawione:", "Currently set:")
                } else {
                    crate::i18n::tr("Stan:", "Status:")
                };
                ui.label(
                    RichText::new(format!("{label} {d}"))
                        .size(12.5)
                        .color(theme::accent()),
                );
            }
            if let Some(w) = &item.warning {
                ui.label(RichText::new(w).size(12.0).color(theme::warn()));
            }
        });
    });
    change
}

#[cfg(all(test, windows))]
mod hardware {
    /// Zapis i przywrócenie nowych pozycji (ZMIENIA SYSTEM na chwilę, kopia w
    /// pliku tymczasowym): `cargo test tune_new_roundtrip -- --ignored --nocapture`.
    /// Pozycje, które są już włączone, najpierw wyłącza i potem przywraca.
    #[test]
    #[ignore]
    fn tune_new_roundtrip() {
        let backup = std::env::temp_dir().join("tc-tune-new-backup.json");
        let _ = std::fs::remove_file(&backup);
        std::env::set_var("TC_TUNE_BACKUP", &backup);
        let list = std::env::var("TC_ROUNDTRIP_KEYS").unwrap_or_else(|_| {
            "windowed_games,game_dvr,mouse_accel,mouse_background,dynamic_lighting".into()
        });
        let keys: Vec<&str> = list.split(',').collect();
        let state = |k: &str| {
            super::read_all(false)
                .into_iter()
                .find(|i| i.key == k)
                .map(|i| i.state)
        };
        for k in keys {
            let before = state(k);
            let was_on = matches!(before, Some(super::State::Optimized(_)));
            // Przełączamy w drugą stronę i z powrotem.
            let a = super::set(k, !was_on);
            let mid = state(k);
            let b = super::set(k, was_on);
            let after = state(k);
            println!(
                "{k}: przed {before:?}\n  zmiana {a:?} -> {mid:?}\n  powrót {b:?} -> {after:?}"
            );
            assert!(a.is_ok() && b.is_ok());
            assert_eq!(
                matches!(mid, Some(super::State::Optimized(_))),
                !was_on,
                "{k}: stan po zmianie"
            );
            assert_eq!(
                matches!(after, Some(super::State::Optimized(_))),
                was_on,
                "{k}: powrót"
            );
        }
        let _ = std::fs::remove_file(backup);
    }
}

#[cfg(all(test, windows))]
mod apply {
    /// Stosuje zalecane wartości wybranych pozycji (ZMIENIA SYSTEM):
    /// `TC_TUNE_KEYS=a,b TC_TUNE_BACKUP=<plik> cargo test tune_apply -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn tune_apply() {
        let keys = std::env::var("TC_TUNE_KEYS").expect("TC_TUNE_KEYS");
        for key in keys.split(',') {
            match super::set(key, true) {
                Ok(()) => println!("OK   {key}"),
                Err(e) => println!("BŁĄD {key}: {e}"),
            }
        }
        for i in super::read_all(false) {
            if keys.split(',').any(|k| k == i.key) {
                println!("{:<45} {:?}", i.key, i.state);
            }
        }
    }
}

#[cfg(test)]
mod mpo_test {
    /// Zapis MPO (OverlayTestMode = 5) i przywrócenie (usunięcie wpisu):
    /// `cargo test tune_mpo_roundtrip --release -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn tune_mpo_roundtrip() {
        let t = super::REG_TWEAKS.iter().find(|t| t.key == "mpo").unwrap();
        let before = super::reg::get_dword(t.root, t.path, t.value);
        let backup = std::env::temp_dir().join("tc-mpo-test-backup.json");
        std::env::set_var("TC_TUNE_BACKUP", &backup);
        super::set("mpo", true).unwrap();
        let on = super::reg::get_dword(t.root, t.path, t.value);
        super::set("mpo", false).unwrap();
        let after = super::reg::get_dword(t.root, t.path, t.value);
        let _ = std::fs::remove_file(backup);
        println!("przed {before:?}, po włączeniu {on:?}, po przywróceniu {after:?}");
        assert_eq!(on, Some(5));
        assert_eq!(after, before);
    }
}

#[cfg(test)]
mod dx_tests {
    use super::dx_settings::{get, with};

    #[test]
    fn dx_settings_text() {
        let t = "VRROptimizeEnable=0;";
        assert_eq!(get(t, "SwapEffectUpgradeEnable"), None);
        let on = with(t, "SwapEffectUpgradeEnable", Some("1"));
        assert_eq!(on, "VRROptimizeEnable=0;SwapEffectUpgradeEnable=1;");
        assert_eq!(get(&on, "swapeffectupgradeenable"), Some("1"));
        assert_eq!(
            with(&on, "SwapEffectUpgradeEnable", Some("0")),
            "VRROptimizeEnable=0;SwapEffectUpgradeEnable=0;"
        );
        assert_eq!(with(&on, "SwapEffectUpgradeEnable", None), t);
        assert_eq!(with("", "A", Some("1")), "A=1;");
    }
}

#[cfg(all(test, windows))]
mod listed {
    /// Optymalizacje gier w oknie są na liście poza pakietem; pozostałe
    /// wycofane pozycje użytkownika nadal można tylko cofnąć.
    #[test]
    fn windowed_games_are_back() {
        assert!(!super::packaged());
        assert!(!super::user_registry_item("windowed_games"));
        assert!(super::user_registry_item("game_mode") && super::user_registry_item("responsiveness"));
        assert!(super::set("game_mode", true).is_err());
    }
}

#[cfg(all(test, windows))]
mod nic_power_tests {
    use super::*;

    /// „Pozwól komputerowi wyłączać to urządzenie” na kartach tego komputera:
    /// włączenie, odczyt, wyłączenie i odczyt (stan końcowy: wyłączone).
    /// `cargo test nic_allow_off_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn nic_allow_off_live() {
        let before = nic_power().unwrap();
        println!("przed: {:?}", before.pm);
        let with = |allow: &str| NicPower { adv: Vec::new(), pm: before.pm.iter().map(|p| NicPm { name: p.name.clone(), allow: allow.into(), suspend: String::new() }).collect() };
        nic_power_write(&with("Enabled")).unwrap();
        let on = nic_power().unwrap();
        println!("włączone: {:?}", on.pm);
        nic_power_write(&with("Disabled")).unwrap();
        let off = nic_power().unwrap();
        println!("wyłączone: {:?}", off.pm);
        assert!(on.pm.iter().all(|p| p.allow == "Enabled") && off.pm.iter().all(|p| p.allow == "Disabled"));
    }
}

#[cfg(test)]
mod restore_tests {
    use super::*;

    #[test]
    fn restore_reverts_only_what_the_program_set() {
        assert_eq!(restore_action(Some(&State::Optimized("x".into()))), Restore::Revert);
        assert_eq!(restore_action(Some(&State::Default("zmienione".into()))), Restore::Drop);
        assert_eq!(restore_action(Some(&State::Unknown("?".into()))), Restore::Keep);
        assert_eq!(restore_action(Some(&State::Unsupported("-".into()))), Restore::Keep);
        // Wpisy kopii bez pozycji na liście - jak dotąd.
        assert_eq!(restore_action(None), Restore::Revert);
    }
}

#[cfg(all(test, windows))]
mod nic_backup_tests {
    use super::*;

    #[test]
    fn backup_learns_options_of_a_new_driver() {
        let k = |keyword: &str, value: &str| NicKeyword { name: "Ethernet".into(), keyword: keyword.into(), value: value.into() };
        let mut saved = NicPower { adv: vec![k("GigaLite", "1")], pm: vec![] };
        let current = NicPower { adv: vec![k("GigaLite", "0"), k("PowerSavingMode", "1")], pm: vec![] };
        assert!(saved.add_missing(&current));
        // Zapisany wcześniej oryginał zostaje, nowa opcja dochodzi.
        assert_eq!(saved.adv, vec![k("GigaLite", "1"), k("PowerSavingMode", "1")]);
        assert!(!saved.add_missing(&current));
    }
}
