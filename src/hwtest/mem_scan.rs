//! Szukanie offsetu pamięci karty NVIDIA po przepustowości.
//!
//! Pamięci GDDR6X i GDDR7 przy zbyt wysokim zegarze nie psują od razu danych:
//! wykrywają błąd transferu i go powtarzają. Karta działa, ale wolniej - więc
//! najwyższy zegar bez błędów nie jest najlepszy. Dla kolejnych offsetów
//! program mierzy czystą przepustowość (kopiowanie dużych buforów na karcie)
//! i sprawdza pamięć testem błędów (`vram`). Zaleca najniższy offset, przy
//! którym przepustowość jest już w granicach 0,5 % najlepszej - dalej rośnie
//! tylko ryzyko. Po teście karta wraca do offsetu sprzed niego.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

/// Przepustowość w granicach tylu procent najlepszej to „tyle samo”.
const TOLERANCE: f32 = 0.005;
/// Ile kroków z rzędu wyraźnie wolniej od najlepszego kończy szukanie.
const SLOWER_STEPS: usize = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub offset_mhz: i32,
    /// Przepustowość kopiowania (GB/s, odczyt + zapis).
    pub bandwidth: f32,
    /// Błędne słowa w teście pamięci.
    pub errors: u64,
    /// Krok nie dał wyniku (awaria sterownika, błąd testu).
    pub failed: Option<String>,
}

impl Step {
    fn ok(&self) -> bool {
        self.failed.is_none() && self.errors == 0
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub steps: Vec<Step>,
    /// Offset sprawdzany teraz.
    pub testing: Option<i32>,
    /// Offset sprzed testu (przywracany na końcu).
    pub original: i32,
    pub recommended: Option<i32>,
    pub max_mhz: i32,
}

/// Offsety do sprawdzenia: co 500 MHz do +2000, dalej co 250 MHz do granicy sterownika.
pub fn plan(max_mhz: i32) -> Vec<i32> {
    let mut out: Vec<i32> = (0..=2000).step_by(500).filter(|o| *o <= max_mhz).collect();
    let mut o = 2250;
    while o <= max_mhz {
        out.push(o);
        o += 250;
    }
    out
}

/// Zalecany offset: najniższy bez błędów, którego przepustowość jest w
/// granicach `TOLERANCE` najlepszej ze stabilnych kroków przed pierwszym błędem.
pub fn recommend(steps: &[Step]) -> Option<i32> {
    let stable: Vec<&Step> = steps.iter().take_while(|s| s.ok()).collect();
    let best = stable.iter().map(|s| s.bandwidth).fold(0.0f32, f32::max);
    if best <= 0.0 {
        return None;
    }
    stable.iter().find(|s| s.bandwidth >= best * (1.0 - TOLERANCE)).map(|s| s.offset_mhz)
}

/// Koniec szukania: błąd albo kilka kroków z rzędu wyraźnie wolniej od najlepszego.
pub fn finished(steps: &[Step]) -> bool {
    if steps.last().is_some_and(|s| !s.ok()) {
        return true;
    }
    let best = steps.iter().map(|s| s.bandwidth).fold(0.0f32, f32::max);
    steps.len() > SLOWER_STEPS && steps.iter().rev().take(SLOWER_STEPS).all(|s| s.bandwidth < best * (1.0 - TOLERANCE))
}

/// Przepustowość kopiowania na karcie (GB/s): mediana kilku pomiarów.
#[cfg(windows)]
pub fn bandwidth() -> Result<f32, String> {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
    use windows::Win32::Graphics::Direct3D11::*;
    const SIZE: u32 = 512 << 20;
    const COPIES: u32 = 20;
    let fail = |what: &str, e: windows::core::Error| format!("{what}: {e}");
    let (adapter, ..) = crate::shaders::pick_adapter()?;
    // SAFETY: zwykłe wywołania D3D11 na obiektach żyjących do końca funkcji.
    unsafe {
        let (mut dev, mut ctx) = (None, None);
        D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))
            .map_err(|e| fail("D3D11CreateDevice", e))?;
        let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.ok_or("D3D11")?, ctx.ok_or("D3D11")?);
        let buffer = |desc: &D3D11_BUFFER_DESC| -> Result<ID3D11Buffer, String> {
            let mut b = None;
            dev.CreateBuffer(desc, None, Some(&mut b)).map_err(|e| fail("bufor", e))?;
            b.ok_or_else(|| "bufor".to_owned())
        };
        let big = D3D11_BUFFER_DESC { ByteWidth: SIZE, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_UNORDERED_ACCESS.0 as u32, MiscFlags: D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS.0 as u32, ..Default::default() };
        let (a, b) = (buffer(&big)?, buffer(&big)?);
        let probe = buffer(&D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() })?;
        // Czeka na koniec całej pracy karty: odczyt drobnego fragmentu po kopiach.
        let wait = || -> Result<(), String> {
            let src = D3D11_BOX { left: 0, top: 0, front: 0, right: 16, bottom: 1, back: 1 };
            ctx.CopySubresourceRegion(&probe, 0, 0, 0, 0, &b, 0, Some(&src));
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&probe, 0, D3D11_MAP_READ, 0, Some(&mut map)).map_err(|e| fail("odczyt", e))?;
            ctx.Unmap(&probe, 0);
            dev.GetDeviceRemovedReason().map_err(|e| fail("karta", e))
        };
        // Rozgrzanie: karta (i plan oszczędny poza grą) potrzebuje kilku sekund
        // ciągłej pracy, żeby pamięć weszła na pełny zegar.
        let warm = std::time::Instant::now();
        while warm.elapsed() < std::time::Duration::from_secs(4) {
            for _ in 0..COPIES {
                ctx.CopyResource(&b, &a);
            }
            wait()?;
        }
        let mut runs = Vec::new();
        for _ in 0..7 {
            let t = std::time::Instant::now();
            for i in 0..COPIES {
                if i % 2 == 0 {
                    ctx.CopyResource(&b, &a);
                } else {
                    ctx.CopyResource(&a, &b);
                }
            }
            wait()?;
            let secs = t.elapsed().as_secs_f64();
            // Każda kopia czyta i zapisuje cały bufor.
            runs.push((2.0 * SIZE as f64 * COPIES as f64 / secs / 1e9) as f32);
        }
        runs.sort_by(f32::total_cmp);
        Ok(runs[runs.len() / 2])
    }
}

#[cfg(not(windows))]
pub fn bandwidth() -> Result<f32, String> {
    Err("Windows".into())
}

/// Szuka offsetu: dla każdego z `plan` ustawia offset, mierzy przepustowość
/// i przez `each` szuka błędów pamięci. Na końcu przywraca offset i krzywą
/// sprzed testu.
pub fn run(each: Duration, stop: &AtomicBool, progress: impl Fn(&Progress)) -> Result<Progress, String> {
    use crate::gpu::backend::Domain;
    let no_driver = || crate::i18n::tr("brak sterownika karty NVIDIA", "no NVIDIA graphics driver").to_owned();
    let mut b = crate::gpu::load_drivers().ok_or_else(no_driver)?;
    let mem = b.offsets(0)?.mem.ok_or_else(|| crate::i18n::tr("sterownik nie pozwala zmieniać zegara pamięci", "the driver does not allow changing the memory clock").to_owned())?;
    let curve: Vec<(usize, i32)> = b.curve(0).map(|c| c.iter().map(|p| (p.index, p.delta_khz)).collect()).unwrap_or_default();
    let mut p = Progress { original: mem.value_khz / 1000, max_mhz: mem.max_khz / 1000, ..Default::default() };
    for offset in plan(p.max_mhz) {
        if stop.load(Relaxed) {
            break;
        }
        p.testing = Some(offset);
        progress(&p);
        let step = (|| -> Result<Step, String> {
            b.set_offset(0, Domain::Memory, offset * 1000)?;
            std::thread::sleep(Duration::from_secs(1));
            // Najpierw test błędów (rozgrzewa kartę), zaraz po nim przepustowość.
            let check = crate::hwtest::vram::run(each, stop, false, |_| {})?;
            let bandwidth = bandwidth()?;
            Ok(Step { offset_mhz: offset, bandwidth, errors: check.errors, failed: None })
        })();
        let step = step.unwrap_or_else(|e| Step { offset_mhz: offset, bandwidth: 0.0, errors: 0, failed: Some(e) });
        let failed = step.failed.is_some();
        p.steps.push(step);
        p.recommended = recommend(&p.steps);
        progress(&p);
        if failed {
            // Sterownik mógł się zrestartować po awarii.
            std::thread::sleep(Duration::from_secs(10));
            b = crate::gpu::load_drivers().ok_or_else(no_driver)?;
        }
        if finished(&p.steps) {
            break;
        }
    }
    p.testing = None;
    // Przywrócenie ustawień sprzed testu (krzywa tylko wtedy, gdy się zmieniła).
    let restored = b.set_offset(0, Domain::Memory, p.original * 1000);
    let now: Vec<(usize, i32)> = b.curve(0).map(|c| c.iter().map(|p| (p.index, p.delta_khz)).collect()).unwrap_or_default();
    if !curve.is_empty() && now != curve {
        let _ = b.set_curve(0, &curve);
    }
    restored?;
    progress(&p);
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(offset_mhz: i32, bandwidth: f32, errors: u64) -> Step {
        Step { offset_mhz, bandwidth, errors, failed: None }
    }

    #[test]
    fn plan_follows_the_driver_limit() {
        assert_eq!(plan(3000), vec![0, 500, 1000, 1500, 2000, 2250, 2500, 2750, 3000]);
        assert_eq!(plan(1200), vec![0, 500, 1000]);
    }

    #[test]
    fn lowest_offset_near_the_best_bandwidth() {
        let steps = [s(0, 500.0, 0), s(1000, 560.0, 0), s(2000, 600.0, 0), s(2500, 602.0, 0), s(3000, 590.0, 0)];
        // 600 jest w granicach 0,5 % od 602.
        assert_eq!(recommend(&steps), Some(2000));
        // Błąd odcina dalsze kroki, nawet szybsze.
        let steps = [s(0, 500.0, 0), s(1000, 560.0, 0), s(1500, 580.0, 3), s(2000, 620.0, 0)];
        assert_eq!(recommend(&steps), Some(1000));
        assert_eq!(recommend(&[]), None);
    }

    #[test]
    fn search_stops_on_errors_or_falling_bandwidth() {
        assert!(!finished(&[s(0, 500.0, 0), s(500, 520.0, 0)]));
        assert!(finished(&[s(0, 500.0, 0), s(500, 520.0, 1)]));
        assert!(finished(&[s(0, 500.0, 0), s(500, 600.0, 0), s(1000, 580.0, 0), s(1500, 570.0, 0)]));
        assert!(!finished(&[s(0, 500.0, 0), s(500, 600.0, 0), s(1000, 580.0, 0)]));
        let failed = Step { failed: Some("TDR".into()), ..s(500, 0.0, 0) };
        assert!(finished(&[s(0, 500.0, 0), failed]));
    }
}
