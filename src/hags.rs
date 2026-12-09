//! HAGS (Hardware-accelerated GPU scheduling): odczyt i zmiana ustawienia Windows.
//!
//! Ustawienie to wartość `HwSchMode` w kluczu
//! `HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers`: 2 = włączone,
//! 1 = wyłączone. To ta sama wartość, którą zmienia przełącznik w
//! Ustawieniach Windows (Ekran > Grafika). Zmiana działa po restarcie komputera.

/// Stan ustawienia: `Some(true)` włączone, `Some(false)` wyłączone,
/// `None` - wartości nie ma w rejestrze (system lub sterownik bez HAGS
/// albo ustawienie nigdy nie było zmieniane).
pub fn read() -> Option<bool> {
    imp::read().map(|mode| mode == 2)
}

pub fn set(enabled: bool) -> Result<(), String> {
    imp::write(if enabled { 2 } else { 1 })
}

/// Sprzętowa kolejka flipów (WDDM 3.0, Windows 11): gotowa klatka trafia na
/// ekran bez powrotu do procesora. Windows włącza ją tylko przy włączonym HAGS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlipQueue {
    /// Kolejka działa.
    Active,
    /// Sterownik ją obsługuje (stabilnie albo eksperymentalnie), ale jest wyłączona.
    Inactive { experimental: bool },
    /// Sterownik jej nie obsługuje.
    Unsupported,
    /// Brak odczytu (Windows 10 albo sterownik bez WDDM 3.0).
    Unknown,
}

/// Stan kolejki z pola bitowego `D3DKMT_WDDM_3_0_CAPS`: bity 0-1 - obsługa
/// (0 zawsze wyłączona, 1 eksperymentalna, 2 stabilna, 3 zawsze włączona),
/// bit 2 - kolejka włączona teraz.
pub fn flip_queue_from_caps(value: u32) -> FlipQueue {
    let support = value & 0b11;
    if value & 0b100 != 0 {
        FlipQueue::Active
    } else if support == 0 {
        FlipQueue::Unsupported
    } else {
        FlipQueue::Inactive { experimental: support == 1 }
    }
}

/// Stan sprzętowej kolejki flipów pierwszej karty graficznej (nie programowej).
pub fn flip_queue() -> FlipQueue {
    imp::flip_queue_caps().map(flip_queue_from_caps).unwrap_or(FlipQueue::Unknown)
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as i32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    const REG_DWORD: u32 = 4;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            key: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
        fn RegSetKeyValueW(
            key: isize,
            subkey: *const u16,
            value: *const u16,
            kind: u32,
            data: *const c_void,
            size: u32,
        ) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    const SUBKEY: &str = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
    const VALUE: &str = "HwSchMode";

    pub fn read() -> Option<u32> {
        let subkey = wide(SUBKEY);
        let value = wide(VALUE);
        let mut data = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: wskaźniki wskazują na żywe bufory o podanych rozmiarach.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&mut data as *mut u32).cast(),
                &mut size,
            )
        };
        (status == 0).then_some(data)
    }

    pub fn write(mode: u32) -> Result<(), String> {
        let subkey = wide(SUBKEY);
        let value = wide(VALUE);
        // SAFETY: jak wyżej; zapisujemy 4 bajty wartości DWORD.
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_LOCAL_MACHINE,
                subkey.as_ptr(),
                value.as_ptr(),
                REG_DWORD,
                (&mode as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(crate::trf!(
                "zapis do rejestru nie powiódł się (kod {status}); program musi działać jako administrator",
                "writing to the registry failed (code {status}); the program must run as administrator"
            ))
        }
    }

    /// Pole bitowe `D3DKMT_WDDM_3_0_CAPS` pierwszej sprzętowej karty
    /// (DXGI → LUID → D3DKMTOpenAdapterFromLuid → D3DKMTQueryAdapterInfo).
    pub fn flip_queue_caps() -> Option<u32> {
        use windows::Wdk::Graphics::Direct3D::*;
        use windows::Win32::Graphics::Dxgi::*;
        // SAFETY: zwykłe zapytania DXGI/D3DKMT; bufor wyniku należy do funkcji,
        // uchwyt karty zamykany przed powrotem.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            let mut i = 0;
            let luid = loop {
                let adapter = factory.EnumAdapters1(i).ok()?;
                i += 1;
                let desc = adapter.GetDesc1().ok()?;
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
                    break desc.AdapterLuid;
                }
            };
            let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, hAdapter: 0 };
            if D3DKMTOpenAdapterFromLuid(&mut open).is_err() {
                return None;
            }
            let mut caps = D3DKMT_WDDM_3_0_CAPS::default();
            let mut query = D3DKMT_QUERYADAPTERINFO {
                hAdapter: open.hAdapter,
                Type: KMTQAITYPE_WDDM_3_0_CAPS,
                pPrivateDriverData: (&mut caps as *mut D3DKMT_WDDM_3_0_CAPS).cast(),
                PrivateDriverDataSize: std::mem::size_of::<D3DKMT_WDDM_3_0_CAPS>() as u32,
            };
            let ok = D3DKMTQueryAdapterInfo(&mut query).is_ok();
            let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
            ok.then(|| caps.Anonymous.Value)
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn read() -> Option<u32> {
        None
    }

    pub fn write(_mode: u32) -> Result<(), String> {
        Err(crate::i18n::tr(
            "HAGS jest ustawieniem systemu Windows.",
            "HAGS is a Windows setting.",
        )
        .to_owned())
    }

    pub fn flip_queue_caps() -> Option<u32> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flip_queue_bits() {
        // Bity 0-1: obsługa sterownika, bit 2: włączona.
        assert_eq!(flip_queue_from_caps(0b110), FlipQueue::Active);
        assert_eq!(flip_queue_from_caps(0b010), FlipQueue::Inactive { experimental: false });
        assert_eq!(flip_queue_from_caps(0b001), FlipQueue::Inactive { experimental: true });
        assert_eq!(flip_queue_from_caps(0), FlipQueue::Unsupported);
    }

    /// Stan kolejki flipów na tym komputerze: `cargo test flip_queue_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn flip_queue_live() {
        eprintln!("HAGS {:?}, caps {:?}, flip queue {:?}", read(), imp::flip_queue_caps(), flip_queue());
    }
}
