//! A/B propozycji z dokumentacji Microsoftu wobec obecnych ustawień Tune
//! Center: dynamiczne odświeżanie (DRR), wartości profili PPM (Tryb gry,
//! niskie opóźnienie), ograniczanie programów w tle (tryb wydajności) i
//! najniższy priorytet karty dla programów w tle. Przez cały test działa
//! proces pomocniczy obciążający procesor i kartę (jak przeglądarka albo
//! komunikator w tle). Kolejność: rozgrzewka, potem A B B A; stan wraca po
//! każdym przebiegu ze zmianą:
//! `TC_MS=drr|ppm|bg|gpu|all cargo test ms_ab_live -- --ignored --nocapture`.

use super::*;

use std::process::{Child, Command};

// ------------------------------ DRR ------------------------------------------

mod drr {
    use windows::Win32::Devices::Display::*;
    use windows::Win32::Foundation::ERROR_SUCCESS;

    /// DISPLAYCONFIG_PATH_BOOST_REFRESH_RATE.
    const BOOST: u32 = 0x10;
    /// DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE i pokrewne nie są potrzebne.
    fn query() -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>), String> {
        // SAFETY: bufory o rozmiarach z GetDisplayConfigBufferSizes.
        unsafe {
            let (mut np, mut nm) = (0u32, 0u32);
            let r = GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm);
            if r != ERROR_SUCCESS {
                return Err(format!("GetDisplayConfigBufferSizes {}", r.0));
            }
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
            let r = QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None);
            if r != ERROR_SUCCESS {
                return Err(format!("QueryDisplayConfig {}", r.0));
            }
            paths.truncate(np as usize);
            modes.truncate(nm as usize);
            Ok((paths, modes))
        }
    }

    /// Flaga DRR każdej aktywnej ścieżki ekranu.
    pub fn state() -> Result<Vec<bool>, String> {
        Ok(query()?.0.iter().map(|p| p.flags & BOOST != 0).collect())
    }

    /// Opis ścieżek: flagi i odświeżanie celu.
    pub fn describe() -> String {
        match query() {
            Ok((paths, _)) => paths
                .iter()
                .map(|p| {
                    let r = p.targetInfo.refreshRate;
                    format!("flags {:#x}, {:.2} Hz", p.flags, r.Numerator as f64 / r.Denominator.max(1) as f64)
                })
                .collect::<Vec<_>>()
                .join("; "),
            Err(e) => e,
        }
    }

    pub fn set(states: &[bool]) -> Result<(), String> {
        let (mut paths, modes) = query()?;
        for (p, on) in paths.iter_mut().zip(states) {
            if *on {
                p.flags |= BOOST;
            } else {
                p.flags &= !BOOST;
            }
        }
        // SAFETY: tablice z QueryDisplayConfig.
        let r = unsafe { SetDisplayConfig(Some(&paths), Some(&modes), SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_SAVE_TO_DATABASE | SDC_ALLOW_CHANGES) };
        if r != 0 {
            return Err(format!("SetDisplayConfig {r}"));
        }
        Ok(())
    }
}

// ------------------------- procesy w tle -------------------------------------

mod procs {
    #[repr(C)]
    #[derive(Default, Clone, Copy, Debug)]
    pub struct Throttling {
        version: u32,
        control: u32,
        state: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn CloseHandle(handle: isize) -> i32;
        fn GetProcessInformation(process: isize, class: i32, info: *mut core::ffi::c_void, size: u32) -> i32;
        fn SetProcessInformation(process: isize, class: i32, info: *const core::ffi::c_void, size: u32) -> i32;
        fn GetPriorityClass(process: isize) -> u32;
        fn SetPriorityClass(process: isize, class: u32) -> i32;
        fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
        fn GetCurrentProcessId() -> u32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn D3DKMTSetProcessSchedulingPriorityClass(process: isize, class: i32) -> i32;
        fn D3DKMTGetProcessSchedulingPriorityClass(process: isize, class: *mut i32) -> i32;
    }

    const SET_INFO: u32 = 0x0200;
    const QUERY_LIMITED: u32 = 0x1000;
    const QUERY: u32 = 0x0400;
    const POWER_THROTTLING: i32 = 4;
    const EXECUTION_SPEED: u32 = 1;
    const IDLE_PRIORITY: u32 = 0x40;
    /// D3DKMT_SCHEDULINGPRIORITYCLASS_IDLE.
    const GPU_IDLE: i32 = 0;

    /// Procesy systemowe i powłoki, których nie ruszamy.
    const KEEP: &[&str] = &[
        "csrss.exe", "dwm.exe", "winlogon.exe", "fontdrvhost.exe", "audiodg.exe", "ctfmon.exe", "sihost.exe", "explorer.exe",
        "svchost.exe", "smss.exe", "lsass.exe", "services.exe", "wininit.exe", "conhost.exe", "tunecenter.exe",
        "textinputhost.exe", "startmenuexperiencehost.exe", "shellexperiencehost.exe", "searchhost.exe", "taskmgr.exe",
    ];

    pub fn me() -> u32 {
        // SAFETY: bez argumentów.
        unsafe { GetCurrentProcessId() }
    }

    fn session(pid: u32) -> Option<u32> {
        let mut s = 0;
        // SAFETY: wskaźnik na zmienną lokalną.
        (unsafe { ProcessIdToSessionId(pid, &mut s) } != 0).then_some(s)
    }

    /// Programy w tle: ta sama sesja co test, poza systemowymi, testem i Tune Mark.
    pub fn background() -> Vec<(u32, String)> {
        let mine = session(me());
        crate::fps_watch::process_names()
            .into_iter()
            .filter(|(pid, name)| {
                let n = name.to_ascii_lowercase();
                *pid != me() && *pid > 4 && session(*pid) == mine && !KEEP.contains(&n.as_str()) && !n.starts_with("tunemark")
            })
            .collect()
    }

    /// Stan sprzed zmiany jednego procesu.
    #[derive(Debug)]
    pub struct Saved {
        pid: u32,
        priority: u32,
        throttling: Option<Throttling>,
        gpu: Option<i32>,
    }

    fn open(pid: u32) -> Option<isize> {
        // SAFETY: zwykłe otwarcie; zamykane niżej.
        let h = unsafe { OpenProcess(SET_INFO | QUERY_LIMITED | QUERY, 0, pid) };
        (h != 0).then_some(h)
    }

    /// Tryb wydajności (EcoQoS + najniższy priorytet, jak Menedżer zadań)
    /// i/lub najniższy priorytet karty. Zwraca stan do przywrócenia.
    pub fn contain(pids: &[u32], eco: bool, gpu: bool) -> Vec<Saved> {
        let mut out = Vec::new();
        for &pid in pids {
            let Some(h) = open(pid) else { continue };
            // SAFETY: uchwyt ważny do CloseHandle; struktury lokalne.
            unsafe {
                let mut saved = Saved { pid, priority: GetPriorityClass(h), throttling: None, gpu: None };
                if eco {
                    let mut t = Throttling { version: 1, ..Default::default() };
                    if GetProcessInformation(h, POWER_THROTTLING, (&mut t as *mut Throttling).cast(), 12) != 0 {
                        let new = Throttling { version: 1, control: EXECUTION_SPEED, state: EXECUTION_SPEED };
                        if SetProcessInformation(h, POWER_THROTTLING, (&new as *const Throttling).cast(), 12) != 0 {
                            saved.throttling = Some(t);
                            SetPriorityClass(h, IDLE_PRIORITY);
                        }
                    }
                }
                if gpu {
                    let mut c = 0;
                    if D3DKMTGetProcessSchedulingPriorityClass(h, &mut c) >= 0 && D3DKMTSetProcessSchedulingPriorityClass(h, GPU_IDLE) >= 0 {
                        saved.gpu = Some(c);
                    }
                }
                CloseHandle(h);
                if saved.throttling.is_some() || saved.gpu.is_some() {
                    out.push(saved);
                }
            }
        }
        out
    }

    pub fn restore(saved: Vec<Saved>) {
        for s in saved {
            let Some(h) = open(s.pid) else { continue };
            // SAFETY: jak wyżej.
            unsafe {
                if let Some(t) = s.throttling {
                    let t = Throttling { version: 1, ..t };
                    SetProcessInformation(h, POWER_THROTTLING, (&t as *const Throttling).cast(), 12);
                    SetPriorityClass(h, s.priority);
                }
                if let Some(c) = s.gpu {
                    D3DKMTSetProcessSchedulingPriorityClass(h, c);
                }
                CloseHandle(h);
            }
        }
    }

    /// Windows zawsze honoruje rozdzielczość zegara, o którą prosi proces
    /// (bez odbierania jej przy zasłoniętym oknie). Inne bity zostają.
    pub fn honor_timer(pid: u32) -> bool {
        const IGNORE_TIMER: u32 = 4;
        let Some(h) = open(pid) else { return false };
        // SAFETY: uchwyt ważny do CloseHandle; struktury lokalne.
        unsafe {
            let mut t = Throttling { version: 1, ..Default::default() };
            let ok = GetProcessInformation(h, POWER_THROTTLING, (&mut t as *mut Throttling).cast(), 12) != 0 && {
                let new = Throttling { version: 1, control: t.control | IGNORE_TIMER, state: t.state & !IGNORE_TIMER };
                SetProcessInformation(h, POWER_THROTTLING, (&new as *const Throttling).cast(), 12) != 0
            };
            CloseHandle(h);
            ok
        }
    }

    /// Klasa priorytetu karty procesu (do opisu).
    pub fn gpu_class(pid: u32) -> Option<i32> {
        let h = open(pid)?;
        let mut c = -1;
        // SAFETY: jak wyżej.
        let ok = unsafe { D3DKMTGetProcessSchedulingPriorityClass(h, &mut c) >= 0 };
        unsafe { CloseHandle(h) };
        ok.then_some(c)
    }
}

// ------------------------- obciążenie w tle ----------------------------------

/// Obciążenie karty: shader obliczeniowy ok. 4 ms pracy, 4 ms przerwy.
fn gpu_load(stop: &AtomicBool) -> Result<(), String> {
    use windows::core::PCSTR;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D11::*;
    const HLSL: &str = "RWStructuredBuffer<float> o : register(u0);\n[numthreads(256,1,1)] void main(uint3 id : SV_DispatchThreadID) {\n float x = id.x * 0.0001;\n [loop] for (uint i = 0; i < 4096; i++) { x = frac(x * 1.0001 + 0.37) * 3.1; }\n o[id.x & 65535] = x; }";
    let (adapter, _, name) = crate::shaders::pick_adapter()?;
    eprintln!("[pomocnik] karta: {name}");
    // SAFETY: zwykłe wywołania D3D11 na obiektach żyjących do końca funkcji.
    unsafe {
        let mut code = None;
        D3DCompile(HLSL.as_ptr() as *const _, HLSL.len(), PCSTR::null(), None, None, PCSTR(c"main".as_ptr() as *const u8), PCSTR(c"cs_5_0".as_ptr() as *const u8), 0, 0, &mut code, None)
            .map_err(|e| format!("D3DCompile: {e}"))?;
        let code = code.ok_or("brak kodu")?;
        let code = std::slice::from_raw_parts(code.GetBufferPointer() as *const u8, code.GetBufferSize());
        let (mut dev, mut ctx) = (None, None);
        D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))
            .map_err(|e| format!("D3D11CreateDevice: {e}"))?;
        let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.ok_or("dev")?, ctx.ok_or("ctx")?);
        let mut cs = None;
        dev.CreateComputeShader(code, None, Some(&mut cs)).map_err(|e| format!("cs: {e}"))?;
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: 65536 * 4,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_UNORDERED_ACCESS.0 as u32,
            MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
            StructureByteStride: 4,
            ..Default::default()
        };
        let mut buf = None;
        dev.CreateBuffer(&desc, None, Some(&mut buf)).map_err(|e| format!("buf: {e}"))?;
        let mut uav = None;
        dev.CreateUnorderedAccessView(&buf.ok_or("buf")?, None, Some(&mut uav)).map_err(|e| format!("uav: {e}"))?;
        let mut q = None;
        dev.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut q)).map_err(|e| format!("query: {e}"))?;
        let q = q.ok_or("query")?;
        ctx.CSSetShader(cs.as_ref(), None);
        ctx.CSSetUnorderedAccessViews(0, 1, Some(&uav), None);
        let mut groups = 64u32;
        let mut n = 0u32;
        while !stop.load(Relaxed) {
            let t = Instant::now();
            ctx.Dispatch(groups, 1, 1);
            ctx.End(&q);
            ctx.Flush();
            let mut done = 0i32;
            while !stop.load(Relaxed) {
                if ctx.GetData(&q, Some(&mut done as *mut i32 as *mut _), 4, 0).is_ok() && done != 0 {
                    break;
                }
                std::thread::sleep(Duration::from_micros(200));
            }
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            // Wielkość pracy dostrajana do ok. 4 ms.
            groups = ((groups as f64 * (4.0 / ms.max(0.1)).clamp(0.5, 2.0)) as u32).clamp(1, 1 << 20);
            n += 1;
            if n % 500 == 0 {
                eprintln!("[pomocnik] karta: {groups} grup, {ms:.1} ms");
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }
    Ok(())
}

/// Proces pomocniczy: 8 wątków po 64 MB (3 ms pracy, 3 ms przerwy) i karta.
#[test]
#[ignore]
fn ms_helper_live() {
    if std::env::var("TC_MS_HELPER").is_err() {
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    for i in 0..8u64 {
        let flag = stop.clone();
        std::thread::spawn(move || {
            let n = 64 * 1024 * 1024 / 8;
            let mut data = vec![1u64; n];
            let mut x = 0x9E37_79B9_7F4A_7C15u64 ^ i;
            while !flag.load(Relaxed) {
                let t = Instant::now();
                while t.elapsed() < Duration::from_millis(3) {
                    for _ in 0..2000 {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        let k = (x as usize) % n;
                        data[k] = data[k].wrapping_add(x);
                    }
                }
                std::thread::sleep(Duration::from_millis(3));
            }
            std::hint::black_box(&data);
        });
    }
    if let Err(e) = gpu_load(&stop) {
        eprintln!("[pomocnik] karta: {e}");
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }
}

struct Helper(Child);

impl Helper {
    fn start() -> Self {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["setting_test::ms_ab::ms_helper_live", "--exact", "--ignored", "--nocapture"])
            .env("TC_MS_HELPER", "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("pomocnik");
        Self(child)
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Najlepsza konfiguracja z tabelki na czas testu; plan i parkowanie rdzeni E
/// planu Intel wracają w Drop.
struct Best {
    plan: Option<crate::tune::power::Guid>,
    e_orig: Option<u32>,
}

impl Best {
    fn start() -> Self {
        let items = crate::tune::read_all(false);
        let c = all_intel_candidate(&items).expect("Intel Power Plan");
        let plan = crate::tune::power::active();
        let intel = guid(crate::tune_plan::INTEL.guid);
        let e_orig = crate::tune::power::read_ac_in(&intel, &guid(SUB_PROCESSOR), &guid(E_PARKING));
        eprintln!("plan przed: {:?}, parkowanie E planu Intel: {e_orig:?}", plan.map(|g| g.text()));
        if let Err(e) = apply(&c, true, plan.as_ref()) {
            eprintln!("najlepsza konfiguracja: {e}");
        }
        eprintln!("plan teraz: {:?}", crate::tune::power::active().map(|g| g.text()));
        Self { plan, e_orig }
    }
}

impl Drop for Best {
    fn drop(&mut self) {
        if let Some(p) = self.plan {
            let _ = crate::tune::power::set_active(&p);
        }
        if let Some(v) = self.e_orig {
            let _ = crate::tune::power::write_ac_in(&guid(crate::tune_plan::INTEL.guid), &guid(SUB_PROCESSOR), &guid(E_PARKING), v);
        }
        eprintln!("plan po: {:?}", crate::tune::power::active().map(|g| g.text()));
    }
}

// ------------------------------ zmiany ---------------------------------------

const PERFEPP: &str = "36687f9e-e3a5-4dbf-b1dc-15eb381c6863";
const PERFEPP1: &str = "36687f9e-e3a5-4dbf-b1dc-15eb381c6864";
const PROCTHROTTLEMIN: &str = "893dee8e-2bef-41e0-89c6-b55d0929964c";

/// Wartości profili PPM tego laptopa: Tryb gry = minimalny stan 100 %,
/// niskie opóźnienie = EPP 10 (rdzenie P i E).
const PPM: &[(&str, u32)] = &[(PERFEPP, 10), (PERFEPP1, 10), (PROCTHROTTLEMIN, 100)];

/// Zasady harmonogramu rdzeni P/E (SCHEDPOLICY, SHORTSCHEDPOLICY):
/// 2 = „preferuj rdzenie wydajne (P)”, domyślnie 5 = automatycznie.
const SCHED: &[(&str, u32)] = &[("93b8b6dc-0698-4d1c-9ee4-0644e900c85d", 2), ("bae08b81-2d5e-4688-ad6a-13243356654b", 2)];

/// Wskazówki opóźnienia (kliknięcie, klawisz): EPP 0, wydajność 100 %,
/// wszystkie rdzenie odparkowane - dla rdzeni P (klasa 1) i E (klasa 0).
const HINTS: &[(&str, u32)] = &[
    ("4b70f900-cdd9-4e66-aa26-ae8417f98173", 0),
    ("4b70f900-cdd9-4e66-aa26-ae8417f98174", 0),
    ("619b7505-003b-4e82-b7a6-4dd29c300971", 100),
    ("619b7505-003b-4e82-b7a6-4dd29c300972", 100),
    ("616cdaa5-695e-4545-97ad-97dc2d1bdd88", 100),
    ("616cdaa5-695e-4545-97ad-97dc2d1bdd89", 100),
];

/// Najgłębszy dozwolony stan bezczynności (IDLESTATEMAX): 1 = tylko najpłytszy.
const IDLEMAX: &[(&str, u32)] = &[("9943e905-9a30-4ec1-9b99-44dd3b76f7a2", 1)];
/// Wyłączenie bezczynności (IDLEDISABLE): rdzenie kręcą pętlę zamiast zasypiać.
const IDLEOFF: &[(&str, u32)] = &[("5d76a2ca-e8c0-402f-a133-2158492d58ad", 1)];
/// Odstęp sprawdzania wydajności: domyślne 30 ms zamiast 1 ms z programu.
const PERFCHECK: &[(&str, u32)] = &[("4d2b0152-7d5c-498b-88e2-34345392a2c5", 30)];

/// Ustawienia spoza podgrupy procesora: (podgrupa, ustawienie, wartość B).
/// `intsteer`: tryb sterowania przerwaniami 4 = zablokuj trasowanie przerwań.
fn other_values(part: &str) -> &'static [(&'static str, &'static str, u32)] {
    match part {
        "intsteer" => &[("48672f38-7a9a-4bb2-8bf8-3d85be19de4e", "2bfc24f9-5ea2-4801-8213-3dbae01aa39d", 4)],
        _ => &[],
    }
}

fn plan_values(part: &str) -> &'static [(&'static str, u32)] {
    match part {
        "idlemax" => IDLEMAX,
        "idleoff" => IDLEOFF,
        "perfcheck" => PERFCHECK,
        "ppm" => PPM,
        "sched" => SCHED,
        "hints" => HINTS,
        _ => &[],
    }
}

/// „Zawsze honoruj zegar”: procesom Tune Mark Windows nie odbiera
/// rozdzielczości zegara, gdy okno jest zasłonięte albo zminimalizowane
/// (PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION wyłączone).
struct TimerGuard {
    stop: Arc<AtomicBool>,
    done: Arc<Mutex<Vec<u32>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl TimerGuard {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(Mutex::new(Vec::new()));
        let (s, d) = (stop.clone(), done.clone());
        let handle = std::thread::spawn(move || {
            while !s.load(Relaxed) {
                for (pid, name) in crate::fps_watch::process_names() {
                    if name.to_ascii_lowercase().starts_with("tunemark") && !d.lock().unwrap().contains(&pid) && procs::honor_timer(pid) {
                        d.lock().unwrap().push(pid);
                    }
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        });
        Self { stop, done, handle: Some(handle) }
    }
}

impl Drop for TimerGuard {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        eprintln!("  zegar honorowany dla procesów: {:?}", self.done.lock().unwrap());
    }
}

/// Przypisuje procesy Tune Mark do rdzeni P (zestawy procesorów): wszystkie
/// wątki rdzeni P albo jeden wątek na rdzeń (bez drugiego wątku HT).
struct CpuSetGuard {
    stop: Arc<AtomicBool>,
    done: Arc<Mutex<Vec<u32>>>,
    ids: usize,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl CpuSetGuard {
    fn start(one_per_core: bool) -> Self {
        #[link(name = "kernel32")]
        extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
            fn SetProcessDefaultCpuSets(process: isize, ids: *const u32, count: u32) -> i32;
            fn CloseHandle(handle: isize) -> i32;
        }
        let all: Vec<u32> = crate::irq::game_cores().map(|g| g.0.to_vec()).unwrap_or_default();
        // Wątki HT jednego rdzenia mają sąsiednie identyfikatory.
        let ids: Vec<u32> = if one_per_core { all.iter().step_by(2).copied().collect() } else { all };
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(Mutex::new(Vec::new()));
        let (s, d, count) = (stop.clone(), done.clone(), ids.len());
        let handle = std::thread::spawn(move || {
            while !s.load(Relaxed) {
                for (pid, name) in crate::fps_watch::process_names() {
                    if name.to_ascii_lowercase().starts_with("tunemark") && !d.lock().unwrap().contains(&pid) {
                        // SAFETY: uchwyt zamykany od razu; tablica identyfikatorów żyje dłużej.
                        unsafe {
                            let h = OpenProcess(0x2000, 0, pid);
                            if h != 0 {
                                if SetProcessDefaultCpuSets(h, ids.as_ptr(), ids.len() as u32) != 0 {
                                    d.lock().unwrap().push(pid);
                                }
                                CloseHandle(h);
                            }
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        });
        Self { stop, done, ids: count, handle: Some(handle) }
    }
}

impl Drop for CpuSetGuard {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        eprintln!("  zestawy procesorów ({} wątków) dla procesów: {:?}", self.ids, self.done.lock().unwrap());
    }
}

#[derive(Default)]
struct Undo {
    drr: Option<Vec<bool>>,
    ppm: Vec<(&'static str, u32)>,
    other: Vec<(&'static str, &'static str, u32)>,
    cpu_sets: Option<CpuSetGuard>,
    procs: Vec<procs::Saved>,
    timer: Option<TimerGuard>,
}

fn guid(s: &str) -> crate::tune::power::Guid {
    crate::tune::power::Guid::parse(s)
}

/// Włącza wariant B: lista z `drr`, `ppm`, `bg`, `gpu`.
fn apply_b(parts: &[&str]) -> Undo {
    let mut u = Undo::default();
    if parts.contains(&"drr") {
        if let Ok(s) = drr::state() {
            if s.iter().any(|b| *b) {
                match drr::set(&vec![false; s.len()]) {
                    Ok(()) => u.drr = Some(s),
                    Err(e) => eprintln!("DRR: {e}"),
                }
            }
        }
    }
    let plan = crate::tune::power::active().expect("plan");
    for (g, v) in parts.iter().flat_map(|p| plan_values(p)) {
        match crate::tune::power::read_ac_in(&plan, &guid(SUB_PROCESSOR), &guid(g)) {
            Some(old) => match crate::tune::power::write_ac_in(&plan, &guid(SUB_PROCESSOR), &guid(g), *v) {
                Ok(()) => u.ppm.push((g, old)),
                Err(e) => eprintln!("  {g}: {e}"),
            },
            None => eprintln!("  {g}: brak w planie"),
        }
    }
    for (sub, g, v) in parts.iter().flat_map(|p| other_values(p)) {
        match crate::tune::power::read_ac_in(&plan, &guid(sub), &guid(g)) {
            Some(old) => match crate::tune::power::write_ac_in(&plan, &guid(sub), &guid(g), *v) {
                Ok(()) => u.other.push((sub, g, old)),
                Err(e) => eprintln!("  {g}: {e}"),
            },
            None => eprintln!("  {g}: brak w planie"),
        }
    }
    if parts.contains(&"timer") {
        u.timer = Some(TimerGuard::start());
    }
    // Tune Mark na rdzeniach P: wszystkie wątki (pcores) albo jeden na rdzeń (pcore1).
    if parts.contains(&"pcores") || parts.contains(&"pcore1") {
        u.cpu_sets = Some(CpuSetGuard::start(parts.contains(&"pcore1")));
    }
    let (eco, gpu) = (parts.contains(&"bg"), parts.contains(&"gpu"));
    if eco || gpu {
        let pids: Vec<u32> = procs::background().into_iter().map(|p| p.0).collect();
        u.procs = procs::contain(&pids, eco, gpu);
    }
    u
}

fn undo(u: Undo) {
    if let Some(s) = u.drr {
        if let Err(e) = drr::set(&s) {
            eprintln!("DRR przywrócenie: {e}");
        }
    }
    if !u.ppm.is_empty() {
        let plan = crate::tune::power::active().expect("plan");
        for (g, v) in u.ppm {
            let _ = crate::tune::power::write_ac_in(&plan, &guid(SUB_PROCESSOR), &guid(g), v);
        }
    }
    if !u.other.is_empty() {
        let plan = crate::tune::power::active().expect("plan");
        for (sub, g, v) in u.other {
            let _ = crate::tune::power::write_ac_in(&plan, &guid(sub), &guid(g), v);
        }
    }
    procs::restore(u.procs);
}

/// Stan przed testem: DRR, profile PPM, procesy w tle i ich priorytety karty.
#[test]
#[ignore]
fn ms_probe_live() {
    eprintln!("DRR: {:?} ({})", drr::state(), drr::describe());
    let plan = crate::tune::power::active().expect("plan");
    eprintln!("plan {}", plan.text());
    for (g, v) in PPM.iter().chain(SCHED).chain(HINTS) {
        eprintln!("  {g}: {:?} (B = {v})", crate::tune::power::read_ac_in(&plan, &guid(SUB_PROCESSOR), &guid(g)));
    }
    let bg = procs::background();
    eprintln!("programy w tle: {}", bg.len());
    for (pid, name) in &bg {
        eprintln!("  {pid} {name} gpu={:?} eco={:?}", procs::gpu_class(*pid), crate::power_plan::eco::throttled(*pid));
    }
    let helper = Helper::start();
    std::thread::sleep(Duration::from_secs(3));
    let pid = helper.0.id();
    let saved = procs::contain(&[pid], true, true);
    eprintln!("pomocnik {pid}: zmieniony {saved:?}, gpu={:?}, eco={:?}", procs::gpu_class(pid), crate::power_plan::eco::throttled(pid));
    procs::restore(saved);
    eprintln!("pomocnik po przywróceniu: gpu={:?}, eco={:?}", procs::gpu_class(pid), crate::power_plan::eco::throttled(pid));
}

#[test]
#[ignore]
fn ms_ab_live() {
    let which = std::env::var("TC_MS").unwrap_or_else(|_| "drr".into());
    let parts: Vec<&str> = if which == "all" { vec!["drr", "ppm", "bg", "gpu"] } else { vec![which.as_str()] };
    eprintln!("test {which}: B = {parts:?}");
    eprintln!("DRR przed: {:?}", drr::state());
    let _cap = CapLift::start();
    // TC_MS_BEST: najlepsza konfiguracja z tabelki (ustawienia Tune Center +
    // Intel Power Plan bez parkowania rdzeni E, tryb ograniczony przez procesor).
    let best = std::env::var("TC_MS_BEST").is_ok();
    let _best = best.then(Best::start);
    // TC_MS_NOLOAD: bez procesu obciążającego w tle.
    let helper = std::env::var("TC_MS_NOLOAD").is_err().then(Helper::start);
    eprintln!("najlepsza konfiguracja: {best}, obciążenie w tle: {}", helper.is_some());
    std::thread::sleep(Duration::from_secs(5));
    let stop = AtomicBool::new(false);
    // TC_MS_CPU: tryb ograniczony przez procesor także bez najlepszej konfiguracji.
    let opts = Options { load: false, small_window: best || std::env::var("TC_MS_CPU").is_ok(), cpu_bench: true, reflex: None };
    eprintln!("rozgrzewka: {:?}", run_once(opts, &stop).map(|m| m.score));
    let mut o = Outcome::default();
    for (i, b) in [false, true, true, false].into_iter().enumerate() {
        let u = b.then(|| apply_b(&parts));
        if let Some(u) = &u {
            eprintln!("  B: DRR {:?}, PPM {:?}, procesy {}", u.drr, u.ppm, u.procs.len());
            std::thread::sleep(Duration::from_secs(2));
        }
        let m = run_once(opts, &stop);
        if let Some(u) = u {
            undo(u);
        }
        let m = m.expect("przebieg");
        eprintln!("{i} {} {m:?}", if b { "B" } else { "A" });
        if b { o.changed.push(m) } else { o.base.push(m) }
    }
    for (name, d, higher, unit) in metrics(&o) {
        eprintln!("{name}: {d:?} higher_better={higher} {unit}");
    }
    eprintln!("verdict {:?}", verdict(&o));
    eprintln!("DRR po: {:?}", drr::state());
    let saved = serde_json::to_string(&o).unwrap_or_default();
    let dir = std::env::var("TC_MS_OUT").unwrap_or_else(|_| ".".into());
    let _ = std::fs::write(std::path::Path::new(&dir).join(format!("ms-ab-{which}{}{}.json", if best { "-best" } else { "" }, if helper.is_none() { "-noload" } else { "" })), saved);
}

/// Czy ekran przyjmuje DRR: włączenie na 3 s i powrót.
#[test]
#[ignore]
fn ms_drr_try_live() {
    let before = drr::state().unwrap();
    eprintln!("przed: {before:?} ({})", drr::describe());
    eprintln!("włączenie: {:?}", drr::set(&vec![true; before.len()]));
    std::thread::sleep(Duration::from_secs(3));
    eprintln!("po włączeniu: {:?} ({})", drr::state(), drr::describe());
    eprintln!("powrót: {:?}", drr::set(&before));
    eprintln!("po powrocie: {:?} ({})", drr::state(), drr::describe());
}
