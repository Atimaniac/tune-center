//! Test pamięci karty: shader obliczeniowy zapełnia wolną pamięć wzorem,
//! który da się policzyć z samego adresu, a potem odczytuje ją i porównuje
//! każdy bajt. Po każdym obiegu wzór się zmienia, co drugi jest odwrócony.
//!
//! Różnica to dowód błędu pamięci. Brak różnic nie jest gwarancją: pamięci
//! GDDR6X i GDDR7 same powtarzają nieudane odczyty, więc za wysoki zegar
//! widać tam najpierw po spadku prędkości - dlatego wynik ją podaje.
//!
//! Gdy pamięci zaczyna brakować, Windows przenosi część buforów do zwykłego
//! RAM. Takie fragmenty czyta się przez PCI Express, wielokrotnie wolniej; nie
//! sprawdzałyby pamięci karty, więc test je rozpoznaje po czasie i oddaje.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Wielkość jednego bufora.
const BLOCK: u64 = 256 << 20;
/// Pamięć zostawiona Windows i innym programom.
const SPARE: u64 = 700 << 20;

/// Trwa test pamięci karty - drugi zająłby resztę pamięci i zepsuł oba wyniki.
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn busy() -> bool {
    BUSY.load(Relaxed)
}

pub struct Busy;

impl Busy {
    pub fn take() -> Result<Self, String> {
        if BUSY.swap(true, Relaxed) {
            return Err(crate::i18n::tr("trwa inny test pamięci karty", "another graphics memory test is running").to_owned());
        }
        Ok(Self)
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.store(false, Relaxed);
    }
}

/// Tryby: 0 - zapis, 1 - sprawdzenie, 2 - zerowanie wyniku, 3 - celowy błąd
/// jednego słowa (tylko do sprawdzenia samego testu).
#[cfg(windows)]
const HLSL: &str = r"
RWByteAddressBuffer m : register(u0);
RWByteAddressBuffer r : register(u1);
cbuffer c : register(b0) { uint seed; uint flip; uint mode; uint block; }
uint4 pattern(uint word) {
    uint4 x = (uint4(word, word + 1, word + 2, word + 3) ^ (seed + block * 0x1000193)) * 0x9E3779B1;
    x ^= x >> 15; x *= 0x85EBCA77; x ^= x >> 13;
    return x ^ flip;
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (mode >= 2) {
        if (id.x == 0) {
            if (mode == 2) r.Store4(0, uint4(0, 0, 0, 0));
            else m.Store(4096, m.Load(4096) ^ 0x10);
        }
        return;
    }
    for (uint i = 0; i < 8; i++) {
        uint at = id.x * 128 + i * 16;
        uint4 want = pattern(at / 4);
        if (mode == 0) {
            m.Store4(at, want);
        } else {
            uint4 bad = m.Load4(at) ^ want;
            if (any(bad)) {
                uint4 hit = uint4(bad.x != 0, bad.y != 0, bad.z != 0, bad.w != 0);
                r.InterlockedAdd(0, hit.x + hit.y + hit.z + hit.w);
                r.InterlockedOr(4, bad.x | bad.y | bad.z | bad.w);
            }
        }
    }
}";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub card: String,
    /// Sprawdzana pamięć (bajty) i cała pamięć karty.
    pub size: u64,
    pub total: u64,
    pub passes: u32,
    /// Błędne słowa 32-bitowe i bity, które się zmieniły.
    pub errors: u64,
    pub bits: u32,
    /// Prędkość sprawdzania (GB/s): średnia i najniższa.
    pub speed: f32,
    pub slowest: f32,
    pub secs: f32,
}

/// Numery buforów, które nie leżą w pamięci karty: odczyt trwał ponad 3 razy
/// dłużej niż typowy. `times` - czas odczytu każdego bufora.
fn outside(times: &[f64]) -> Vec<usize> {
    let mut sorted = times.to_vec();
    sorted.sort_by(f64::total_cmp);
    // Najszybsza ćwiartka leży w pamięci karty nawet przy dużym braku miejsca.
    let Some(usual) = sorted.get(sorted.len() / 4) else { return Vec::new() };
    times.iter().enumerate().filter(|(_, t)| **t > usual * 3.0).map(|(i, _)| i).collect()
}

/// Sprawdza pamięć karty przez `limit`; `progress` po każdym obiegu.
/// `inject` psuje jedno słowo przed pierwszym sprawdzeniem.
#[cfg(windows)]
pub fn run(limit: Duration, stop: &AtomicBool, inject: bool, progress: impl Fn(&Progress)) -> Result<Progress, String> {
    use windows::core::{Interface, PCSTR};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::{IDXGIAdapter3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    struct Event(HANDLE);
    impl Drop for Event {
        fn drop(&mut self) {
            // SAFETY: uchwyt z CreateEventW.
            unsafe { let _ = CloseHandle(self.0); }
        }
    }

    let (adapter, _, card) = crate::shaders::pick_adapter()?;
    let fail = |what: &str, e: windows::core::Error| format!("{what}: {e}");
    // SAFETY: wywołania D3D12 na obiektach żyjących do końca funkcji; każda
    // lista poleceń kończy się na karcie przed zwolnieniem zasobów.
    unsafe {
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).map_err(|e| fail("D3D12CreateDevice", e))?;
        let device = device.ok_or("D3D12CreateDevice")?;

        let mut code = None;
        D3DCompile(HLSL.as_ptr().cast(), HLSL.len(), PCSTR::null(), None, None, PCSTR(c"main".as_ptr().cast()), PCSTR(c"cs_5_0".as_ptr().cast()), 0, 0, &mut code, None)
            .map_err(|e| fail("D3DCompile", e))?;
        let code = code.ok_or("D3DCompile")?;

        let uav = |register| D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
            Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: register, RegisterSpace: 0 } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let params = [
            uav(0),
            uav(1),
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 4 } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let mut blob = None;
        let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 3, pParameters: params.as_ptr(), ..Default::default() };
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).map_err(|e| fail("root signature", e))?;
        let blob = blob.ok_or("root signature")?;
        let root: ID3D12RootSignature = device
            .CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()))
            .map_err(|e| fail("root signature", e))?;
        let pipeline_desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.GetBufferPointer(), BytecodeLength: code.GetBufferSize() },
            ..Default::default()
        };
        let pipeline: ID3D12PipelineState = device.CreateComputePipelineState(&pipeline_desc).map_err(|e| fail("pipeline", e))?;

        let buffer = |size: u64, heap: D3D12_HEAP_TYPE, flags, state| -> windows::core::Result<ID3D12Resource> {
            let props = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: size,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_UNKNOWN,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: flags,
                ..Default::default()
            };
            let mut out = None;
            device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut out)?;
            out.ok_or_else(windows::core::Error::empty)
        };

        // Ile wolno zająć: limit od Windows minus to, co już zajęte, i zapas.
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let total = adapter.GetDesc1().map(|d| d.DedicatedVideoMemory as u64).unwrap_or(0);
        adapter
            .cast::<IDXGIAdapter3>()
            .and_then(|a| a.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info))
            .map_err(|e| fail("QueryVideoMemoryInfo", e))?;
        let free = info.Budget.saturating_sub(info.CurrentUsage + SPARE);
        let mut blocks = Vec::new();
        for _ in 0..free / BLOCK {
            match buffer(BLOCK, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON) {
                Ok(b) => blocks.push((blocks.len() as u32, b)),
                Err(_) => break,
            }
        }
        if blocks.is_empty() {
            return Err(crate::i18n::tr("za mało wolnej pamięci karty - zamknij grę i spróbuj ponownie", "not enough free graphics memory - close the game and try again").to_owned());
        }
        let result = buffer(256, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON).map_err(|e| fail("bufor", e))?;
        let back = buffer(256, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST).map_err(|e| fail("bufor", e))?;

        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COMPUTE, ..Default::default() }).map_err(|e| fail("kolejka", e))?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE).map_err(|e| fail("lista", e))?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COMPUTE, &allocator, &pipeline).map_err(|e| fail("lista", e))?;
        list.Close().map_err(|e| fail("lista", e))?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(|e| fail("fence", e))?;
        let event = Event(CreateEventW(None, false, false, None).map_err(|e| fail("event", e))?);
        let mut done = 0u64;

        let barrier = |before, after| D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: std::mem::transmute_copy(&result),
                    Subresource: 0,
                    StateBefore: before,
                    StateAfter: after,
                }),
            },
        };
        // Jeden przebieg po całej pamięci w podanym trybie.
        let mut go = |blocks: &[(u32, ID3D12Resource)], seed: u32, flip: u32, mode: u32| -> Result<(), String> {
            let lost = |e: windows::core::Error| {
                crate::trf!("karta przestała odpowiadać w trakcie testu ({e})", "the card stopped responding during the test ({e})")
            };
            allocator.Reset().map_err(lost)?;
            list.Reset(&allocator, &pipeline).map_err(lost)?;
            list.SetComputeRootSignature(&root);
            list.SetComputeRootUnorderedAccessView(1, result.GetGPUVirtualAddress());
            for (i, b) in blocks {
                list.SetComputeRootUnorderedAccessView(0, b.GetGPUVirtualAddress());
                let values = [seed, flip, mode, *i];
                list.SetComputeRoot32BitConstants(2, 4, values.as_ptr().cast(), 0);
                list.Dispatch(if mode >= 2 { 1 } else { (BLOCK / 128 / 64) as u32 }, 1, 1);
                if mode >= 2 {
                    break;
                }
            }
            if mode == 1 {
                list.ResourceBarrier(&[barrier(D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                list.CopyBufferRegion(&back, 0, &result, 0, 16);
            }
            list.Close().map_err(lost)?;
            queue.ExecuteCommandLists(&[Some(list.cast().map_err(lost)?)]);
            done += 1;
            queue.Signal(&fence, done).map_err(lost)?;
            if fence.GetCompletedValue() < done {
                fence.SetEventOnCompletion(done, event.0).map_err(lost)?;
                WaitForSingleObject(event.0, 30_000);
            }
            // Po resecie karty „zakończona” jest największa liczba.
            if fence.GetCompletedValue() == u64::MAX || fence.GetCompletedValue() < done {
                return Err(lost(device.GetDeviceRemovedReason().err().unwrap_or_else(windows::core::Error::empty)));
            }
            Ok(())
        };

        let started = Instant::now();
        let mut p = Progress { card, size: blocks.len() as u64 * BLOCK, total, ..Default::default() };
        let mut speeds = 0.0f64;
        let mut reads = 0u32;
        let mut best = 0.0f64;
        let mut sieve = true;
        go(&blocks, 0, 0, 2)?;
        while !stop.load(Relaxed) && started.elapsed() < limit {
            let seed = 0x1234_5678u32.wrapping_add(p.passes.wrapping_mul(0x9E37_79B9));
            let flip = if p.passes % 2 == 1 { u32::MAX } else { 0 };
            go(&blocks, seed, flip, 0)?;
            // Na początku i po spadku prędkości: które bufory są poza kartą.
            while std::mem::take(&mut sieve) && blocks.len() > 1 {
                let mut times = Vec::with_capacity(blocks.len());
                for b in &blocks {
                    let one = std::slice::from_ref(b);
                    let mut fastest = f64::MAX;
                    for _ in 0..3 {
                        let t = Instant::now();
                        go(one, seed, flip, 1)?;
                        fastest = fastest.min(t.elapsed().as_secs_f64());
                    }
                    times.push(fastest);
                }
                let slow = outside(&times);
                if slow.is_empty() {
                    break;
                }
                // Zwolnione miejsce pozwala reszcie wrócić na kartę - sprawdzamy jeszcze raz.
                for i in slow.into_iter().rev() {
                    blocks.remove(i);
                }
                p.size = blocks.len() as u64 * BLOCK;
                (speeds, reads, best, p.slowest, sieve) = (0.0, 0, 0.0, 0.0, true);
                std::thread::sleep(Duration::from_millis(300));
                go(&blocks, seed, flip, 0)?;
            }
            if inject && p.passes == 0 {
                go(&blocks, seed, flip, 3)?;
            }
            // Cztery odczyty tego samego: błędy odczytu i utrzymania danych.
            for _ in 0..4 {
                let t = Instant::now();
                go(&blocks, seed, flip, 1)?;
                let speed = p.size as f64 / t.elapsed().as_secs_f64() / 1e9;
                speeds += speed;
                reads += 1;
                best = best.max(speed);
                // Inny program zajął pamięć karty w trakcie testu.
                sieve |= speed < best * 0.6;
                // Pierwsze odczyty są wolniejsze, zanim karta podniesie zegary.
                if reads > 8 {
                    p.slowest = if p.slowest == 0.0 { speed as f32 } else { p.slowest.min(speed as f32) };
                }
                p.speed = (speeds / reads as f64) as f32;
                if stop.load(Relaxed) {
                    break;
                }
            }
            let mut data = std::ptr::null_mut();
            back.Map(0, Some(&D3D12_RANGE { Begin: 0, End: 16 }), Some(&mut data)).map_err(|e| fail("Map", e))?;
            let found = std::ptr::read_unaligned(data.cast::<[u32; 4]>());
            back.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
            p.errors = found[0] as u64;
            p.bits = found[1];
            p.passes += 1;
            p.secs = started.elapsed().as_secs_f32();
            progress(&p);
        }
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffers_outside_the_card() {
        let mut times = vec![0.6; 40];
        assert!(outside(&times).is_empty());
        times[3] = 10.0;
        times[39] = 9.0;
        assert_eq!(outside(&times), [3, 39]);
        // Większość poza kartą i zwykły rozrzut.
        assert_eq!(outside(&[0.6, 9.0, 0.7, 10.0, 11.0, 0.6, 9.0, 10.0]), [1, 3, 4, 6, 7]);
        assert!(outside(&[0.6, 0.9, 1.1, 0.7]).is_empty() && outside(&[]).is_empty());
    }

    /// Prawdziwa karta: zdrowa pamięć bez błędów i celowy błąd wykryty.
    /// `cargo test vram_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn vram_live() {
        let stop = AtomicBool::new(false);
        let p = run(Duration::from_secs(6), &stop, false, |_| {}).unwrap();
        println!("{p:?}");
        assert!(p.passes > 0 && p.errors == 0);
        let p = run(Duration::from_secs(1), &stop, true, |_| {}).unwrap();
        println!("{p:?}");
        // Jedno zepsute słowo, widziane w każdym z czterech odczytów.
        assert_eq!((p.errors, p.bits), (4, 0x10));
    }
}
