//! Skoki obciążenia karty po znalezieniu undervoltu.
//!
//! Stałe obciążenie nie pokazuje wszystkich niestabilnych ustawień: karta
//! zawiesza się też wtedy, gdy praca nagle się zaczyna albo kończy, bo
//! napięcie na chwilę spada. Ten test wysyła impulsy pracy po ok. 2 ms z
//! przerwami od 0,5 do 20 ms i porównuje każdy wynik z wzorcem co do bitu -
//! wykrywa więc także ciche błędy obliczeń, a nie tylko awarie sterownika.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Długość impulsu (ms) i przerwy między impulsami (ms).
const PULSE_MS: f64 = 2.0;
const GAPS_MS: [f64; 6] = [0.5, 1.0, 2.0, 5.0, 10.0, 20.0];
/// Liczba wątków shadera (i słów wyniku).
const WORDS: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq)]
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

/// Impulsy przez `time` na karcie wybranej przez program. Błąd: karta
/// przestała odpowiadać albo nie da się uruchomić testu.
#[cfg(windows)]
pub fn run(time: Duration, stop: &AtomicBool) -> Result<Outcome, String> {
    use windows::core::PCSTR;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
    use windows::Win32::Graphics::Direct3D11::*;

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
    let fail = |what: &str, e: windows::core::Error| format!("{what}: {e}");
    let lost = |e: windows::core::Error| {
        crate::trf!("karta przestała odpowiadać przy skokach obciążenia ({e})", "the card stopped responding during load jumps ({e})")
    };
    let (adapter, ..) = crate::shaders::pick_adapter()?;
    // SAFETY: zwykłe wywołania D3D11 na obiektach żyjących do końca funkcji.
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
        let buffer = |desc: &D3D11_BUFFER_DESC, data: Option<*const D3D11_SUBRESOURCE_DATA>| -> Result<ID3D11Buffer, String> {
            let mut b = None;
            dev.CreateBuffer(desc, data, Some(&mut b)).map_err(|e| fail("bufor", e))?;
            b.ok_or_else(|| "bufor".to_owned())
        };
        let size = (WORDS * 4) as u32;
        let out = buffer(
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
        let back = buffer(&D3D11_BUFFER_DESC { ByteWidth: size, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() }, None)?;
        let mut view = None;
        dev.CreateUnorderedAccessView(&out, None, Some(&mut view)).map_err(|e| fail("widok", e))?;
        ctx.CSSetShader(shader.as_ref(), None);
        ctx.CSSetUnorderedAccessViews(0, 1, Some(&view), None);
        let rounds = |n: u32| -> Result<(), String> {
            let values = [n, 0, 0, 0];
            let data = D3D11_SUBRESOURCE_DATA { pSysMem: values.as_ptr().cast(), ..Default::default() };
            let b = buffer(&D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, Some(&data))?;
            ctx.CSSetConstantBuffers(0, Some(&[Some(b)]));
            Ok(())
        };
        // Jeden impuls z odczytem wyniku (odczyt czeka na koniec pracy karty).
        let pulse = || -> Result<Vec<u32>, String> {
            ctx.Dispatch((WORDS / 256) as u32, 1, 1);
            ctx.CopyResource(&back, &out);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&back, 0, D3D11_MAP_READ, 0, Some(&mut map)).map_err(lost)?;
            let words = std::slice::from_raw_parts(map.pData.cast::<u32>(), WORDS).to_vec();
            ctx.Unmap(&back, 0);
            dev.GetDeviceRemovedReason().map_err(lost)?;
            Ok(words)
        };
        // Długość impulsu dobrana po rozgrzaniu zegarów.
        let mut n = 4096u32;
        for _ in 0..12 {
            rounds(n)?;
            for _ in 0..8 {
                pulse()?;
            }
            let t = Instant::now();
            pulse()?;
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            n = ((n as f64 * (PULSE_MS / ms.max(0.05)).clamp(0.25, 4.0)) as u32).clamp(256, 1 << 22);
        }
        rounds(n)?;
        let wanted = {
            let runs = [pulse()?, pulse()?, pulse()?];
            runs.iter().find(|r| runs.iter().filter(|o| o == r).count() >= 2).cloned()
        };
        let Some(wanted) = wanted else {
            return Ok(Outcome { pulses: 3, wrong: 3 });
        };
        let mut o = Outcome { pulses: 0, wrong: 0 };
        let each = time.div_f64(GAPS_MS.len() as f64 * 2.0);
        // Dwa przejścia przez wszystkie przerwy.
        for ms in GAPS_MS.iter().chain(GAPS_MS.iter().rev()) {
            let t = Instant::now();
            while t.elapsed() < each && !stop.load(Relaxed) {
                o.pulses += 1;
                if pulse()? != wanted {
                    o.wrong += 1;
                }
                gap(*ms);
            }
        }
        Ok(o)
    }
}

#[cfg(not(windows))]
pub fn run(_: Duration, _: &AtomicBool) -> Result<Outcome, String> {
    Err("Windows".into())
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
}
