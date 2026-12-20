//! Kontrola obliczeń karty co do bitu.
//!
//! Skoki obciążenia (po znalezieniu undervoltu): stałe obciążenie nie pokazuje
//! wszystkich niestabilnych ustawień - karta zawiesza się też wtedy, gdy praca
//! nagle się zaczyna albo kończy, bo napięcie na chwilę spada. `run` wysyła
//! impulsy pracy po ok. 2 ms z przerwami od 0,5 do 20 ms.
//!
//! Ciągła kontrola (`sustained`, po każdym przebiegu testu wydajności): kilkanaście
//! sekund obliczeń bez przerw, karta na pełnym zegarze testowanego punktu.
//! Niestabilny undervolt często najpierw liczy źle, a dopiero później
//! zawiesza sterownik - zły bit wychodzi tu od razu. Działa osobno, żeby nie
//! zabierać czasu karty testowi wydajności i nie zaniżać jego wyniku.
//!
//! Oba porównują każdy wynik z wzorcem co do bitu, więc wykrywają ciche błędy
//! obliczeń, a nie tylko awarie sterownika.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Długość impulsu (ms) i przerwy między impulsami (ms).
const PULSE_MS: f64 = 2.0;
const GAPS_MS: [f64; 6] = [0.5, 1.0, 2.0, 5.0, 10.0, 20.0];
/// Liczba wątków shadera (i słów wyniku).
const WORDS: usize = 65_536;
/// Ciągła kontrola: długość jednej porcji obliczeń (ms).
const SUSTAINED_MS: f64 = 15.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outcome {
    pub pulses: u32,
    /// Impulsy z innym wynikiem niż wzorzec.
    pub wrong: u32,
}

/// Przerwa z dokładnością poniżej milisekundy: sen, a końcówka w pętli.
fn gap(ms: f64) {
    let until = Instant::now() + Duration::from_secs_f64(ms / 1000.0);
    if ms > 4.0 {
        std::thread::sleep(Duration::from_secs_f64((ms - 2.0) / 1000.0));
    }
    while Instant::now() < until {
        std::hint::spin_loop();
    }
}

/// Wzorzec: wynik powtórzony w co najmniej dwóch z trzech przebiegów.
fn majority(runs: &[Vec<u32>; 3]) -> Option<Vec<u32>> {
    runs.iter().find(|r| runs.iter().filter(|o| o == r).count() >= 2).cloned()
}

#[cfg(windows)]
mod kernel {
    use windows::core::PCSTR;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
    use windows::Win32::Graphics::Direct3D11::*;

    use super::WORDS;

    const HLSL: &str = r"
RWStructuredBuffer<uint> o : register(u0);
cbuffer c : register(b0) { uint rounds; uint3 pad; }
[numthreads(256, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint h = id.x * 0x9E3779B1 + 1;
    float4 f = float4(id.x, id.x + 1, id.x + 2, id.x + 3) * 0.0001;
    [loop] for (uint i = 0; i < rounds; i++) {
        f = mad(f, 0.99991, float4(0.37, 0.11, 0.73, 0.05));
        f -= floor(f);
        h = (h ^ (h >> 15)) * 0x85EBCA77 + i;
    }
    o[id.x] = h ^ asuint(f.x) ^ asuint(f.y) ^ asuint(f.z) ^ asuint(f.w);
}";

    /// Shader kontrolny na karcie wybranej przez program.
    pub struct Kernel {
        dev: ID3D11Device,
        ctx: ID3D11DeviceContext,
        out: ID3D11Buffer,
        back: ID3D11Buffer,
    }

    fn fail(what: &str, e: windows::core::Error) -> String {
        format!("{what}: {e}")
    }

    fn lost(e: windows::core::Error) -> String {
        crate::trf!("karta przestała odpowiadać przy kontroli obliczeń ({e})", "the card stopped responding during the compute check ({e})")
    }

    impl Kernel {
        pub fn new() -> Result<Self, String> {
            let (adapter, ..) = crate::shaders::pick_adapter()?;
            // SAFETY: zwykłe wywołania D3D11; obiekty żyją w strukturze.
            unsafe {
                let mut code = None;
                D3DCompile(HLSL.as_ptr().cast(), HLSL.len(), PCSTR::null(), None, None, PCSTR(c"main".as_ptr().cast()), PCSTR(c"cs_5_0".as_ptr().cast()), 0, 0, &mut code, None)
                    .map_err(|e| fail("D3DCompile", e))?;
                let code = code.ok_or("D3DCompile")?;
                let code = std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
                let (mut dev, mut ctx) = (None, None);
                D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))
                    .map_err(|e| fail("D3D11CreateDevice", e))?;
                let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.ok_or("D3D11")?, ctx.ok_or("D3D11")?);
                let mut shader = None;
                dev.CreateComputeShader(code, None, Some(&mut shader)).map_err(|e| fail("shader", e))?;
                let size = (WORDS * 4) as u32;
                let out = Self::buffer(
                    &dev,
                    &D3D11_BUFFER_DESC {
                        ByteWidth: size,
                        Usage: D3D11_USAGE_DEFAULT,
                        BindFlags: D3D11_BIND_UNORDERED_ACCESS.0 as u32,
                        MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
                        StructureByteStride: 4,
                        ..Default::default()
                    },
                    None,
                )?;
                let back = Self::buffer(&dev, &D3D11_BUFFER_DESC { ByteWidth: size, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() }, None)?;
                let mut view = None;
                dev.CreateUnorderedAccessView(&out, None, Some(&mut view)).map_err(|e| fail("widok", e))?;
                ctx.CSSetShader(shader.as_ref(), None);
                ctx.CSSetUnorderedAccessViews(0, 1, Some(&view), None);
                Ok(Self { dev, ctx, out, back })
            }
        }

        fn buffer(dev: &ID3D11Device, desc: &D3D11_BUFFER_DESC, data: Option<*const D3D11_SUBRESOURCE_DATA>) -> Result<ID3D11Buffer, String> {
            let mut b = None;
            // SAFETY: opis i dane żyją na czas wywołania.
            unsafe { dev.CreateBuffer(desc, data, Some(&mut b)) }.map_err(|e| fail("bufor", e))?;
            b.ok_or_else(|| "bufor".to_owned())
        }

        /// Liczba obrotów pętli shadera (długość jednej porcji pracy).
        pub fn rounds(&self, n: u32) -> Result<(), String> {
            let values = [n, 0, 0, 0];
            let data = D3D11_SUBRESOURCE_DATA { pSysMem: values.as_ptr().cast(), ..Default::default() };
            let b = Self::buffer(&self.dev, &D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, Some(&data))?;
            // SAFETY: bufor stały żyje w kontekście po ustawieniu.
            unsafe { self.ctx.CSSetConstantBuffers(0, Some(&[Some(b)])) };
            Ok(())
        }

        /// Jedna porcja pracy z odczytem wyniku (odczyt czeka na koniec pracy karty).
        pub fn pulse(&self) -> Result<Vec<u32>, String> {
            // SAFETY: bufory należą do tego urządzenia; mapa jest zwalniana przed powrotem.
            unsafe {
                self.ctx.Dispatch((WORDS / 256) as u32, 1, 1);
                self.ctx.CopyResource(&self.back, &self.out);
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                self.ctx.Map(&self.back, 0, D3D11_MAP_READ, 0, Some(&mut map)).map_err(lost)?;
                let words = std::slice::from_raw_parts(map.pData.cast::<u32>(), WORDS).to_vec();
                self.ctx.Unmap(&self.back, 0);
                self.dev.GetDeviceRemovedReason().map_err(lost)?;
                Ok(words)
            }
        }

        /// Dobiera długość porcji pracy do `ms` (po rozgrzaniu zegarów) i ją ustawia.
        pub fn calibrate(&self, ms: f64) -> Result<u32, String> {
            let mut n = 4096u32;
            for _ in 0..12 {
                self.rounds(n)?;
                for _ in 0..8 {
                    self.pulse()?;
                }
                let t = std::time::Instant::now();
                self.pulse()?;
                let took = t.elapsed().as_secs_f64() * 1000.0;
                n = ((n as f64 * (ms / took.max(0.05)).clamp(0.25, 4.0)) as u32).clamp(256, 1 << 22);
            }
            self.rounds(n)?;
            Ok(n)
        }
    }
}

/// Impulsy przez `time` na karcie wybranej przez program. Błąd: karta
/// przestała odpowiadać albo nie da się uruchomić testu.
#[cfg(windows)]
pub fn run(time: Duration, stop: &AtomicBool) -> Result<Outcome, String> {
    let k = kernel::Kernel::new()?;
    k.calibrate(PULSE_MS)?;
    let Some(wanted) = majority(&[k.pulse()?, k.pulse()?, k.pulse()?]) else {
        return Ok(Outcome { pulses: 3, wrong: 3 });
    };
    let mut o = Outcome::default();
    let each = time.div_f64(GAPS_MS.len() as f64 * 2.0);
    // Dwa przejścia przez wszystkie przerwy.
    for ms in GAPS_MS.iter().chain(GAPS_MS.iter().rev()) {
        let t = Instant::now();
        while t.elapsed() < each && !stop.load(Relaxed) {
            o.pulses += 1;
            if k.pulse()? != wanted {
                o.wrong += 1;
            }
            gap(*ms);
        }
    }
    Ok(o)
}

#[cfg(not(windows))]
pub fn run(_: Duration, _: &AtomicBool) -> Result<Outcome, String> {
    Err("Windows".into())
}

/// Ciągła kontrola obliczeń przez `time` (karta na pełnym zegarze testowanego
/// ustawienia, bez innego obciążenia). Błąd: karta przestała odpowiadać.
#[cfg(windows)]
pub fn sustained(time: Duration, stop: &AtomicBool) -> Result<Outcome, String> {
    let k = kernel::Kernel::new()?;
    k.calibrate(SUSTAINED_MS)?;
    let Some(wanted) = majority(&[k.pulse()?, k.pulse()?, k.pulse()?]) else {
        return Ok(Outcome { pulses: 3, wrong: 3 });
    };
    let mut o = Outcome::default();
    let t = Instant::now();
    while t.elapsed() < time && !stop.load(Relaxed) {
        o.pulses += 1;
        if k.pulse()? != wanted {
            o.wrong += 1;
        }
    }
    Ok(o)
}

#[cfg(not(windows))]
pub fn sustained(_: Duration, _: &AtomicBool) -> Result<Outcome, String> {
    Err("Windows".into())
}

/// Poziomy obciążenia zmiennego (część czasu karty): w górę i z powrotem.
/// Przy częściowym obciążeniu karta sięga po najwyższe zegary, więc
/// ustawienie stabilne przy pełnym obciążeniu potrafi zawieść właśnie tu.
const RAMP: [f64; 15] = [0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2];
/// Długość porcji pracy przy obciążeniu zmiennym (ms).
const RAMP_MS: f64 = 5.0;

/// Przerwa po porcji pracy trwającej `took`, tak by karta liczyła przez
/// `level` czasu.
fn ramp_gap(took: Duration, level: f64) -> Duration {
    if level >= 1.0 {
        return Duration::ZERO;
    }
    took.mul_f64((1.0 - level) / level.max(0.05))
}

/// Obciążenie zmienne przez `time`: kolejne poziomy z `RAMP`, każdy wynik
/// porównany z wzorcem co do bitu. Błąd: karta przestała odpowiadać.
#[cfg(windows)]
pub fn ramp(time: Duration, stop: &AtomicBool) -> Result<Outcome, String> {
    let k = kernel::Kernel::new()?;
    k.calibrate(RAMP_MS)?;
    let Some(wanted) = majority(&[k.pulse()?, k.pulse()?, k.pulse()?]) else {
        return Ok(Outcome { pulses: 3, wrong: 3 });
    };
    let mut o = Outcome::default();
    let each = time.div_f64(RAMP.len() as f64);
    for level in RAMP {
        let t = Instant::now();
        while t.elapsed() < each && !stop.load(Relaxed) {
            let started = Instant::now();
            o.pulses += 1;
            if k.pulse()? != wanted {
                o.wrong += 1;
            }
            gap(ramp_gap(started.elapsed(), level).as_secs_f64() * 1000.0);
        }
    }
    Ok(o)
}

#[cfg(not(windows))]
pub fn ramp(_: Duration, _: &AtomicBool) -> Result<Outcome, String> {
    Err("Windows".into())
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn reference_needs_two_matching_runs() {
        let (a, b) = (vec![1, 2, 3], vec![1, 2, 4]);
        assert_eq!(majority(&[a.clone(), b.clone(), a.clone()]), Some(a.clone()));
        assert_eq!(majority(&[b.clone(), a.clone(), a.clone()]), Some(a.clone()));
        assert_eq!(majority(&[a.clone(), b.clone(), vec![9]]), None);
    }

    #[test]
    fn ramp_keeps_the_load_level() {
        let ms = Duration::from_millis(5);
        assert_eq!(ramp_gap(ms, 1.0), Duration::ZERO);
        assert_eq!(ramp_gap(ms, 0.5), ms);
        assert_eq!(ramp_gap(ms, 0.2), Duration::from_millis(20));
        // Poziomy rosną do pełnego obciążenia i wracają.
        assert_eq!(RAMP.iter().cloned().fold(0.0, f64::max), 1.0);
        assert_eq!(RAMP.first(), RAMP.last());
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Impulsy na karcie tego komputera przy obecnych ustawieniach:
    /// `cargo test pulse_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn pulse_live() {
        let t = Instant::now();
        let o = run(Duration::from_secs(15), &AtomicBool::new(false)).unwrap();
        println!("{o:?} w {:.1} s", t.elapsed().as_secs_f32());
        assert!(o.pulses > 500 && o.wrong == 0);
    }

    /// Ciągła kontrola obliczeń przez 15 s przy obecnych ustawieniach:
    /// `cargo test compute_check_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn compute_check_live() {
        let t = Instant::now();
        let o = sustained(Duration::from_secs(15), &AtomicBool::new(false)).unwrap();
        println!("{o:?} w {:.1} s", t.elapsed().as_secs_f32());
        assert!(o.pulses > 500 && o.wrong == 0);
    }

    /// Obciążenie zmienne przez 15 s przy obecnych ustawieniach:
    /// `cargo test ramp_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn ramp_live() {
        let t = Instant::now();
        let o = ramp(Duration::from_secs(15), &AtomicBool::new(false)).unwrap();
        println!("{o:?} w {:.1} s", t.elapsed().as_secs_f32());
        assert!(o.pulses > 500 && o.wrong == 0);
    }
}
