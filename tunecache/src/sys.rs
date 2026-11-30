//! Funkcje systemu: pamięć RAM, lista dysków, otwieranie plików do odczytu.

use std::fs::File;
use std::path::Path;

pub const GIB: u64 = 1 << 30;

/// Rodzaj dysku.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum DriveKind {
    Nvme,
    Ssd,
    Hdd,
    Usb,
    Unknown,
}

impl DriveKind {
    pub fn label(self) -> &'static str {
        match self {
            DriveKind::Nvme => "NVMe",
            DriveKind::Ssd => "SATA SSD",
            DriveKind::Hdd => "HDD",
            DriveKind::Usb => "USB",
            DriveKind::Unknown => "?",
        }
    }
}

/// Stały dysk z literą.
#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    /// Litera z dwukropkiem, np. "D:".
    pub letter: String,
    /// Ścieżka urządzenia, np. `\Device\HarddiskVolume5`.
    pub device: String,
    pub label: String,
    pub kind: DriveKind,
    /// Rozmiar w bajtach.
    pub size: u64,
}

/// Ile bajtów można trzymać w pamięci, żeby zostawić zapas dla systemu i
/// programów: jedna ósma pamięci RAM, najmniej 2 GB i najwyżej 8 GB zapasu.
/// `avail` to pamięć dostępna (wolna + pamięć podręczna Windows) - dane
/// trzymane przez program też się do niej liczą.
pub fn budget(total: u64, avail: u64) -> u64 {
    avail.saturating_sub(reserve(total))
}

pub fn reserve(total: u64) -> u64 {
    (total / 8).clamp(2 * GIB, 8 * GIB)
}

#[cfg(windows)]
mod imp {
    use super::{DriveKind, Volume};
    use std::ffi::c_void;
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FileIoPriorityHintInfo, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
        GetVolumeInformationW, IoPriorityHintLow, QueryDosDeviceW, SetFileInformationByHandle,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_IO_PRIORITY_HINT_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    };
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows::Win32::System::IO::DeviceIoControl;

    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const STORAGE_DEVICE_PROPERTY: u32 = 0;
    const STORAGE_DEVICE_SEEK_PENALTY_PROPERTY: u32 = 7;
    const DRIVE_FIXED: u32 = 3;

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// Pamięć RAM: (cała, dostępna).
    pub fn memory() -> (u64, u64) {
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
            (m.ullTotalPhys, m.ullAvailPhys)
        } else {
            (0, 0)
        }
    }

    fn property(h: &Handle, id: u32, out: &mut [u8]) -> Option<usize> {
        // STORAGE_PROPERTY_QUERY: PropertyId, QueryType (0 = standard), dane.
        let mut query = [0u8; 12];
        query[..4].copy_from_slice(&id.to_le_bytes());
        let mut returned = 0u32;
        unsafe {
            DeviceIoControl(
                h.0,
                IOCTL_STORAGE_QUERY_PROPERTY,
                Some(query.as_ptr() as *const c_void),
                query.len() as u32,
                Some(out.as_mut_ptr() as *mut c_void),
                out.len() as u32,
                Some(&mut returned),
                None,
            )
        }
        .ok()
        .map(|_| returned as usize)
    }

    /// Rodzaj dysku woluminu `letter` ("D:"). Uchwyt bez praw odczytu danych
    /// wystarcza do pytań o właściwości.
    fn drive_kind(letter: &str) -> DriveKind {
        let name = HSTRING::from(format!(r"\\.\{letter}"));
        let handle = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
        };
        let Ok(handle) = handle.map(Handle) else { return DriveKind::Unknown };
        let mut buf = [0u8; 1024];
        // STORAGE_DEVICE_DESCRIPTOR: BusType pod przesunięciem 28.
        let bus = match property(&handle, STORAGE_DEVICE_PROPERTY, &mut buf) {
            Some(n) if n >= 32 => u32::from_le_bytes([buf[28], buf[29], buf[30], buf[31]]),
            _ => return DriveKind::Unknown,
        };
        match bus {
            17 => return DriveKind::Nvme,
            7 => return DriveKind::Usb,
            _ => {}
        }
        // DEVICE_SEEK_PENALTY_DESCRIPTOR: IncursSeekPenalty pod przesunięciem 8.
        let mut seek = [0u8; 16];
        match property(&handle, STORAGE_DEVICE_SEEK_PENALTY_PROPERTY, &mut seek) {
            Some(n) if n >= 9 => {
                if seek[8] != 0 {
                    DriveKind::Hdd
                } else {
                    DriveKind::Ssd
                }
            }
            _ => DriveKind::Unknown,
        }
    }

    fn text(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    /// Stałe dyski z literami (bez sieciowych, wymiennych i napędów optycznych).
    pub fn volumes() -> Vec<Volume> {
        let mask = unsafe { GetLogicalDrives() };
        let mut out = Vec::new();
        for i in 0..26u32 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let letter = format!("{}:", (b'A' + i as u8) as char);
            let root = HSTRING::from(format!(r"{letter}\"));
            if unsafe { GetDriveTypeW(&root) } != DRIVE_FIXED {
                continue;
            }
            let mut device = [0u16; 512];
            if unsafe { QueryDosDeviceW(&HSTRING::from(letter.as_str()), Some(&mut device)) } == 0 {
                continue;
            }
            let device = text(&device);
            // Litera utworzona poleceniem SUBST wskazuje na folder innego dysku.
            if device.starts_with(r"\??\") {
                continue;
            }
            let mut label = [0u16; 261];
            let _ = unsafe { GetVolumeInformationW(&root, Some(&mut label), None, None, None, None) };
            let mut size = 0u64;
            let _ = unsafe { GetDiskFreeSpaceExW(&root, None, Some(&mut size), None) };
            out.push(Volume { kind: drive_kind(&letter), letter, device, label: text(&label), size });
        }
        out
    }

    /// Otwiera plik do odczytu z pełnym współdzieleniem (nie blokuje zapisu,
    /// zmiany nazwy ani usunięcia pliku przez inne programy) i niskim
    /// priorytetem odczytów z dysku.
    pub fn open(path: &Path) -> std::io::Result<File> {
        use std::os::windows::fs::MetadataExt;
        // Pliki tylko w chmurze (OneDrive "dostępne online") i przeniesione
        // do archiwum: odczyt ściągnąłby je z powrotem na dysk.
        const OFFLINE: u32 = 0x0000_1000;
        const RECALL_ON_OPEN: u32 = 0x0004_0000;
        const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
        let attributes = std::fs::metadata(path)?.file_attributes();
        if attributes & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0 {
            return Err(std::io::Error::other("offline file"));
        }
        // Bez FILE_FLAG_SEQUENTIAL_SCAN: z tą flagą Windows odkłada
        // przeczytane strony na listę o najniższym priorytecie i usuwa je z
        // pamięci jako pierwsze.
        let file = std::fs::OpenOptions::new().read(true).share_mode(7).open(path)?;
        let hint = FILE_IO_PRIORITY_HINT_INFO { PriorityHint: IoPriorityHintLow };
        // Nieudane ustawienie priorytetu nie przeszkadza w odczycie.
        let _ = unsafe {
            SetFileInformationByHandle(
                HANDLE(file.as_raw_handle()),
                FileIoPriorityHintInfo,
                &hint as *const _ as *const c_void,
                size_of::<FILE_IO_PRIORITY_HINT_INFO>() as u32,
            )
        };
        Ok(file)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Volume;
    use std::fs::File;
    use std::path::Path;

    pub fn memory() -> (u64, u64) {
        (0, 0)
    }

    pub fn volumes() -> Vec<Volume> {
        Vec::new()
    }

    pub fn open(path: &Path) -> std::io::Result<File> {
        File::open(path)
    }
}

pub use imp::{memory, volumes};

/// Otwiera plik do wczytania do pamięci.
pub fn open(path: &Path) -> std::io::Result<File> {
    imp::open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_keeps_reserve() {
        // 16 GB: zapas 2 GB; 32 GB: 4 GB; 128 GB: 8 GB.
        assert_eq!(budget(16 * GIB, 10 * GIB), 8 * GIB);
        assert_eq!(budget(32 * GIB, 20 * GIB), 16 * GIB);
        assert_eq!(budget(128 * GIB, 100 * GIB), 92 * GIB);
        assert_eq!(budget(8 * GIB, GIB), 0);
    }

    /// Dyski tego komputera: `cargo test -p tunecache volumes_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn volumes_live() {
        let (total, avail) = memory();
        eprintln!("RAM {:.1} / {:.1} GB", avail as f64 / GIB as f64, total as f64 / GIB as f64);
        for v in volumes() {
            eprintln!("{} {:<24} {:<8} {:>7.1} GB  {}", v.letter, v.label, v.kind.label(), v.size as f64 / GIB as f64, v.device);
        }
    }
}
