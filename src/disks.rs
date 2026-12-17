//! Temperatury dysków odczytywane wprost przez API Windows
//! (`IOCTL_STORAGE_QUERY_PROPERTY`, właściwość `StorageDeviceTemperatureProperty`).
//!
//! Nie wymaga sterownika PawnIO ani procesu czujników. Działa dla dysków,
//! których sterownik w Windows podaje temperaturę - przede wszystkim NVMe;
//! część dysków SATA jej tą drogą nie udostępnia i wtedy zostaje odczyt z
//! procesu czujników. Odczyt wykonuje osobny wątek co kilka sekund.

use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    pub name: String,
    pub temp_c: f32,
    /// Temperatura ostrzegawcza podana przez dysk (°C).
    pub warn_c: Option<f32>,
}

pub struct Disks {
    list: Arc<Mutex<Vec<Disk>>>,
}

/// Odstęp między odczytami. Temperatura dysku zmienia się powoli.
const INTERVAL: Duration = Duration::from_secs(10);

impl Disks {
    pub fn start() -> Self {
        let list = Arc::new(Mutex::new(Vec::new()));
        let shared = list.clone();
        crate::spawn("disks", move || loop {
            let found = imp::read_all();
            if let Ok(mut guard) = shared.lock() {
                *guard = found;
            }
            std::thread::sleep(INTERVAL);
        });
        Self { list }
    }

    pub fn list(&self) -> Vec<Disk> {
        self.list.lock().map(|l| l.clone()).unwrap_or_default()
    }
}

fn u16_at(buf: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(buf.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(buf: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(buf.get(at..at + 4)?.try_into().ok()?))
}

/// Najwyższa temperatura (°C) z odpowiedzi STORAGE_TEMPERATURE_DATA_DESCRIPTOR.
///
/// Układ: Version u32, Size u32, CriticalTemperature i16, WarningTemperature i16,
/// InfoCount u16, Reserved0 [u8; 2], Reserved1 [u32; 2], potem InfoCount wpisów
/// STORAGE_TEMPERATURE_INFO po 16 bajtów (Index u16, Temperature i16, ...).
pub fn parse_temperature(buf: &[u8]) -> Option<f32> {
    const HEADER: usize = 24;
    const ENTRY: usize = 16;
    let count = u16_at(buf, 12)? as usize;
    let mut best: Option<i16> = None;
    for i in 0..count.min(32) {
        let Some(raw) = u16_at(buf, HEADER + i * ENTRY + 2) else {
            break;
        };
        let t = raw as i16;
        // Zero i wartości spoza rozsądnego zakresu oznaczają brak odczytu.
        if t > 0 && t < 150 && best.is_none_or(|b| t > b) {
            best = Some(t);
        }
    }
    best.map(f32::from)
}

/// Temperatura ostrzegawcza dysku (WarningTemperature, i16 pod adresem 10).
pub fn parse_warning(buf: &[u8]) -> Option<f32> {
    let t = u16_at(buf, 10)? as i16;
    (t > 0 && t < 150).then_some(t as f32)
}


/// Nazwa dysku z odpowiedzi STORAGE_DEVICE_DESCRIPTOR: producent i model.
/// VendorIdOffset jest pod adresem 12, ProductIdOffset pod 16; zero = brak.
pub fn parse_name(buf: &[u8]) -> Option<String> {
    let text_at = |offset_at: usize| -> String {
        let offset = u32_at(buf, offset_at).unwrap_or(0) as usize;
        if offset == 0 || offset >= buf.len() {
            return String::new();
        }
        let bytes = &buf[offset..];
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).trim().to_owned()
    };
    let vendor = text_at(12);
    let product = text_at(16);
    let name = match (vendor.is_empty(), product.is_empty()) {
        (_, true) => vendor,
        (true, false) => product,
        (false, false) if product.to_lowercase().starts_with(&vendor.to_lowercase()) => product,
        (false, false) => format!("{vendor} {product}"),
    };
    (!name.is_empty()).then_some(name)
}

/// Stan zasilania dysku NVMe z jego opisu (Identify Controller).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PowerState {
    /// Największy pobór (W).
    pub max_w: f32,
    /// Stan bez pracy (dysk nie wykonuje w nim poleceń).
    pub idle: bool,
    /// Czas wejścia i wyjścia ze stanu (µs).
    pub entry_us: u32,
    pub exit_us: u32,
}

/// Zasilanie dysku NVMe: stany z opisu, bieżący stan i autonomiczne
/// przejścia (APST).
#[derive(Clone, Debug, PartialEq)]
pub struct NvmePower {
    pub name: String,
    pub states: Vec<PowerState>,
    pub current: Option<u8>,
    pub apst_supported: bool,
    pub apst_enabled: Option<bool>,
}

/// Stany zasilania z 4096 B odpowiedzi Identify Controller: NPSS (bajt 263,
/// liczba stanów - 1), APSTA (bajt 265, bit 0), opisy stanów od bajtu 2048 po
/// 32 B: MP (u16, setne W; bit MXPS bajtu 3 - dziesięciotysięczne), NOPS
/// (bit 1 bajtu 3), ENLAT (u32 od 4) i EXLAT (u32 od 8) w µs.
pub fn parse_identify(data: &[u8]) -> Option<(Vec<PowerState>, bool)> {
    if data.len() < 2048 + 32 {
        return None;
    }
    let count = data[263] as usize + 1;
    let apst = data[265] & 1 != 0;
    let mut states = Vec::new();
    for i in 0..count.min(32) {
        let at = 2048 + i * 32;
        let Some(d) = data.get(at..at + 32) else { break };
        let mp = u16_at(d, 0)? as f32;
        let flags = d[3];
        let max_w = if flags & 1 != 0 { mp / 10_000.0 } else { mp / 100.0 };
        states.push(PowerState { max_w, idle: flags & 2 != 0, entry_us: u32_at(d, 4)?, exit_us: u32_at(d, 8)? });
    }
    Some((states, apst))
}

/// Opis zasilania dysku do jednego wiersza.
pub fn nvme_text(p: &NvmePower) -> String {
    let current = p.current.map(|c| format!("PS{c}")).unwrap_or_else(|| "?".into());
    let deepest = p.states.iter().enumerate().filter(|(_, s)| s.idle).max_by_key(|(_, s)| s.exit_us);
    let deep = match deepest {
        Some((i, s)) => crate::trf!(
            "najgłębszy stan PS{i}: wyjście do {:.1} ms",
            "deepest state PS{i}: exit up to {:.1} ms",
            s.exit_us as f32 / 1000.0
        ),
        None => crate::i18n::tr("bez stanów uśpienia", "no sleep states").to_owned(),
    };
    let apst = match (p.apst_supported, p.apst_enabled) {
        (false, _) => String::new(),
        (true, Some(true)) => crate::i18n::tr(", APST włączone", ", APST on").to_owned(),
        (true, Some(false)) => crate::i18n::tr(", APST wyłączone (zarządza Windows)", ", APST off (managed by Windows)").to_owned(),
        (true, None) => String::new(),
    };
    crate::trf!("{}: teraz {current}, {deep}{apst}", "{}: now {current}, {deep}{apst}", p.name)
}

/// Zasilanie dysków NVMe (tylko odczyt, przez sterownik Windows).
pub fn nvme_power() -> Vec<NvmePower> {
    imp::nvme_power()
}

#[cfg(windows)]
mod imp {
    use super::{parse_name, parse_temperature, parse_warning, Disk};
    use std::ffi::c_void;

    const FILE_SHARE_READ_WRITE: u32 = 0x1 | 0x2;
    const OPEN_EXISTING: u32 = 3;
    const INVALID_HANDLE: isize = -1;
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const STORAGE_DEVICE_PROPERTY: u32 = 0;
    const STORAGE_DEVICE_TEMPERATURE_PROPERTY: u32 = 52;
    /// Największy numer sprawdzanego dysku (\\.\PhysicalDriveN).
    const MAX_DRIVES: u32 = 24;

    /// STORAGE_PROPERTY_QUERY: PropertyId, QueryType (0 = standardowe), parametry.
    #[repr(C)]
    struct Query {
        property: u32,
        query_type: u32,
        extra: [u8; 4],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            disposition: u32,
            flags: u32,
            template: isize,
        ) -> isize;
        fn DeviceIoControl(
            device: isize,
            code: u32,
            input: *const c_void,
            input_size: u32,
            output: *mut c_void,
            output_size: u32,
            returned: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }

    /// Wykonuje zapytanie o właściwość; zwraca wypełnioną część bufora.
    fn query(handle: isize, property: u32) -> Option<Vec<u8>> {
        let request = Query {
            property,
            query_type: 0,
            extra: [0; 4],
        };
        let mut buf = vec![0u8; 1024];
        let mut returned = 0u32;
        // SAFETY: bufory żyją przez całe wywołanie, rozmiary są zgodne.
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                (&request as *const Query).cast(),
                std::mem::size_of::<Query>() as u32,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return None;
        }
        buf.truncate((returned as usize).min(buf.len()));
        Some(buf)
    }

    /// Zapytanie NVMe przez sterownik (STORAGE_PROTOCOL_SPECIFIC_DATA):
    /// `property` 49 - kontroler, 50 - urządzenie; `data_type` 1 - Identify,
    /// 3 - funkcja (Get Features); `value` - CNS albo numer funkcji; `len` -
    /// rozmiar danych zwrotnych. Zwraca (dane, wartość zwrotna polecenia).
    fn nvme(handle: isize, property: u32, data_type: u32, value: u32, len: u32) -> Option<(Vec<u8>, u32)> {
        const SPECIFIC: usize = 40;
        let mut buf = vec![0u8; 8 + SPECIFIC + len as usize];
        let put = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut buf, 0, property);
        put(&mut buf, 4, 0);
        put(&mut buf, 8, 3); // ProtocolTypeNvme
        put(&mut buf, 12, data_type);
        put(&mut buf, 16, value);
        put(&mut buf, 20, 0);
        put(&mut buf, 24, if len > 0 { SPECIFIC as u32 } else { 0 });
        put(&mut buf, 28, len);
        let mut returned = 0u32;
        // SAFETY: jeden bufor wejścia i wyjścia o podanym rozmiarze, żyje przez wywołanie.
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                buf.as_ptr().cast(),
                buf.len() as u32,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return None;
        }
        // STORAGE_PROTOCOL_DATA_DESCRIPTOR: Version, Size, potem dane protokołu
        // (FixedProtocolReturnData od 24), dane od przesunięcia z nagłówka.
        let fixed = u32::from_le_bytes(buf[8 + 24..8 + 28].try_into().ok()?);
        let offset = u32::from_le_bytes(buf[8 + 16..8 + 20].try_into().ok()?) as usize;
        let data = buf.get(8 + offset..8 + offset + len as usize).map(|d| d.to_vec()).unwrap_or_default();
        Some((data, fixed))
    }

    pub fn nvme_power() -> Vec<super::NvmePower> {
        let mut out = Vec::new();
        for n in 0..MAX_DRIVES {
            let path: Vec<u16> = format!(r"\\.\PhysicalDrive{n}").encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: `path` jest zakończone zerem; dostęp 0 - same zapytania.
            let handle = unsafe { CreateFileW(path.as_ptr(), 0, FILE_SHARE_READ_WRITE, std::ptr::null(), OPEN_EXISTING, 0, 0) };
            if handle == INVALID_HANDLE || handle == 0 {
                continue;
            }
            if let Some((states, apst_supported)) = nvme(handle, 49, 1, 1, 4096).and_then(|(d, _)| super::parse_identify(&d)) {
                let name = query(handle, STORAGE_DEVICE_PROPERTY).and_then(|buf| parse_name(&buf)).unwrap_or_else(|| format!("Disk {n}"));
                // Get Features: 0x02 - zarządzanie zasilaniem (bity 0-4: stan),
                // 0x0C - APST (bit 0: włączone).
                let current = nvme(handle, 50, 3, 0x02, 0).map(|(_, v)| (v & 0x1F) as u8);
                let apst_enabled = if apst_supported { nvme(handle, 50, 3, 0x0C, 0).map(|(_, v)| v & 1 != 0) } else { None };
                out.push(super::NvmePower { name, states, current, apst_supported, apst_enabled });
            }
            // SAFETY: uchwyt jest poprawny i zamykany dokładnie raz.
            unsafe { CloseHandle(handle) };
        }
        out
    }

    pub fn read_all() -> Vec<Disk> {
        let mut out = Vec::new();
        for n in 0..MAX_DRIVES {
            let path: Vec<u16> = format!(r"\\.\PhysicalDrive{n}")
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            // Dostęp 0: samo zapytanie o właściwości, bez czytania danych dysku.
            // SAFETY: `path` jest zakończone zerem.
            let handle = unsafe {
                CreateFileW(
                    path.as_ptr(),
                    0,
                    FILE_SHARE_READ_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    0,
                )
            };
            if handle == INVALID_HANDLE || handle == 0 {
                continue;
            }
            let descriptor = query(handle, STORAGE_DEVICE_TEMPERATURE_PROPERTY);
            let warn_c = descriptor.as_deref().and_then(parse_warning);
            let temp = descriptor.and_then(|buf| parse_temperature(&buf));
            if let Some(temp_c) = temp {
                let name = query(handle, STORAGE_DEVICE_PROPERTY)
                    .and_then(|buf| parse_name(&buf))
                    .unwrap_or_else(|| format!("Disk {n}"));
                out.push(Disk { name, temp_c, warn_c });
            }
            // SAFETY: uchwyt jest poprawny i zamykany dokładnie raz.
            unsafe { CloseHandle(handle) };
        }
        out
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Disk;

    pub fn nvme_power() -> Vec<super::NvmePower> {
        Vec::new()
    }

    pub fn read_all() -> Vec<Disk> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(temps: &[i16]) -> Vec<u8> {
        let mut buf = vec![0u8; 24 + 16 * temps.len()];
        buf[12..14].copy_from_slice(&(temps.len() as u16).to_le_bytes());
        for (i, t) in temps.iter().enumerate() {
            let at = 24 + 16 * i;
            buf[at..at + 2].copy_from_slice(&(i as u16).to_le_bytes());
            buf[at + 2..at + 4].copy_from_slice(&t.to_le_bytes());
        }
        buf
    }

    #[test]
    fn reads_temperature() {
        assert_eq!(parse_temperature(&descriptor(&[41])), Some(41.0));
        assert_eq!(parse_temperature(&descriptor(&[38, 52, 0])), Some(52.0));
        // Brak wpisów, zero, wartości bez sensu i ucięty bufor.
        assert_eq!(parse_temperature(&descriptor(&[])), None);
        assert_eq!(parse_temperature(&descriptor(&[0])), None);
        assert_eq!(parse_temperature(&descriptor(&[-40, 300])), None);
        assert_eq!(parse_temperature(&[0u8; 8]), None);
        let mut cut = descriptor(&[45, 50]);
        cut.truncate(24 + 16);
        assert_eq!(parse_temperature(&cut), Some(45.0));
    }

    #[test]
    fn nvme_power_states() {
        let mut d = vec![0u8; 4096];
        d[263] = 2; // trzy stany
        d[265] = 1; // APST obsługiwane
        let mut ps = |i: usize, mp: u16, flags: u8, enlat: u32, exlat: u32| {
            let at = 2048 + i * 32;
            d[at..at + 2].copy_from_slice(&mp.to_le_bytes());
            d[at + 3] = flags;
            d[at + 4..at + 8].copy_from_slice(&enlat.to_le_bytes());
            d[at + 8..at + 12].copy_from_slice(&exlat.to_le_bytes());
        };
        ps(0, 800, 0, 0, 0);
        ps(1, 300, 0, 0, 0);
        ps(2, 50, 2, 2000, 8000);
        let (states, apst) = parse_identify(&d).unwrap();
        assert!(apst);
        assert_eq!(states.len(), 3);
        assert_eq!(states[0].max_w, 8.0);
        assert!(states[2].idle && states[2].exit_us == 8000);
        let p = NvmePower { name: "SSD".into(), states, current: Some(0), apst_supported: true, apst_enabled: Some(false) };
        assert!(nvme_text(&p).contains("PS2") && nvme_text(&p).contains("8.0"));
        assert!(parse_identify(&[0u8; 100]).is_none());
    }

    /// Zasilanie dysków NVMe na tym komputerze: `cargo test nvme_power_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn nvme_power_live() {
        for p in nvme_power() {
            eprintln!("{} | {:?}", nvme_text(&p), p.states);
        }
    }

    #[test]
    fn reads_name() {
        let mut buf = vec![0u8; 40];
        buf[16..20].copy_from_slice(&40u32.to_le_bytes());
        buf.extend_from_slice(b"Samsung SSD 980 PRO 1TB \0");
        assert_eq!(parse_name(&buf).as_deref(), Some("Samsung SSD 980 PRO 1TB"));

        // Producent osobno od modelu.
        let mut buf = vec![0u8; 40];
        buf[12..16].copy_from_slice(&40u32.to_le_bytes());
        buf[16..20].copy_from_slice(&44u32.to_le_bytes());
        buf.extend_from_slice(b"WDC\0WD40EZRZ\0");
        assert_eq!(parse_name(&buf).as_deref(), Some("WDC WD40EZRZ"));

        assert_eq!(parse_name(&[0u8; 40]), None);
        assert_eq!(parse_name(&[0u8; 4]), None);
    }
}

/// Jednorazowy odczyt temperatur dysków (diagnostyka).
pub fn read_now() -> Vec<Disk> {
    imp::read_all()
}
