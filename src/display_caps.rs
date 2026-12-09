//! Możliwości wyświetlania ważne dla opóźnienia (dokumentacja DXGI, tylko
//! odczyt): obsługa tearing (warunek VRR - G-SYNC/FreeSync - w grach z
//! modelem flip) i sprzętowa kompozycja (skalowanie obrazu przez ekran albo
//! nakładki - wtedy gra w innej rozdzielczości może iść ścieżką DirectFlip
//! bez kompozycji pulpitu).

/// Flagi `DXGI_HARDWARE_COMPOSITION_SUPPORT_FLAGS`.
pub const COMPOSITION_FULLSCREEN: u32 = 1;
pub const COMPOSITION_WINDOWED: u32 = 2;
pub const COMPOSITION_CURSOR_STRETCHED: u32 = 4;

/// Co system zgłasza o wyświetlaniu: tearing / VRR i sprzętowa kompozycja
/// (flagi) głównego ekranu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    pub tearing: Option<bool>,
    pub composition: Option<u32>,
}

#[cfg(windows)]
pub fn read() -> Caps {
    use windows::core::Interface;
    use windows::Win32::Graphics::Dxgi::*;
    // SAFETY: zwykłe zapytania DXGI do własnych zmiennych.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return Caps::default() };
        let tearing = factory.cast::<IDXGIFactory5>().ok().and_then(|f5| {
            let mut allow = windows::core::BOOL(0);
            f5.CheckFeatureSupport(DXGI_FEATURE_PRESENT_ALLOW_TEARING, (&mut allow as *mut windows::core::BOOL).cast(), std::mem::size_of::<windows::core::BOOL>() as u32)
                .ok()
                .map(|_| allow.as_bool())
        });
        let composition = factory
            .EnumAdapters1(0)
            .ok()
            .and_then(|a| a.EnumOutputs(0).ok())
            .and_then(|o| o.cast::<IDXGIOutput6>().ok())
            .and_then(|o| o.CheckHardwareCompositionSupport().ok());
        Caps { tearing, composition }
    }
}

#[cfg(not(windows))]
pub fn read() -> Caps {
    Caps::default()
}

/// Opis sprzętowej kompozycji: gdzie ekran sam skaluje obraz gry.
pub fn composition_text(flags: u32) -> String {
    use crate::i18n::tr;
    let mut parts = Vec::new();
    if flags & COMPOSITION_FULLSCREEN != 0 {
        parts.push(tr("pełny ekran", "full screen"));
    }
    if flags & COMPOSITION_WINDOWED != 0 {
        parts.push(tr("okno", "window"));
    }
    if parts.is_empty() {
        return tr("brak - skalowanie przez kompozycję pulpitu", "none - scaling through desktop composition").to_owned();
    }
    crate::trf!("skalowanie sprzętowe: {}", "hardware scaling: {}", parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composition_flags() {
        assert!(composition_text(COMPOSITION_FULLSCREEN | COMPOSITION_WINDOWED).contains(crate::i18n::tr("okno", "window")));
        assert!(!composition_text(0).is_empty());
    }

    /// Odczyt na tym komputerze: `cargo test display_caps_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn display_caps_live() {
        eprintln!("{:?}; PCIe GPU {:?}", read(), crate::tune::devices::gpu_link());
    }
}
