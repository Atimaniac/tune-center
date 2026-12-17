//! Test łącza pod obciążeniem („bufferbloat”): ile rośnie opóźnienie, gdy
//! ktoś w domu pobiera albo wysyła dane.
//!
//! Przez cały test co 50 ms pytane są dwa adresy (zwykłe echo ICMP): router
//! i serwer w internecie. W tym czasie `curl` najpierw nic nie robi, potem
//! pobiera, a potem wysyła puste dane do publicznego serwera testu prędkości
//! Cloudflare. Porównanie środkowych czasów pokazuje, czy opóźnienie rośnie i
//! po której stronie: w domu (router, Wi-Fi) czy za nim.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const HOST: &str = "https://speed.cloudflare.com";
const PING: [u8; 4] = [1, 1, 1, 1];
const EVERY: Duration = Duration::from_millis(50);
const TIMEOUT_MS: u32 = 500;
/// Najdłuższe pobieranie i wysyłanie (s); spokojna faza trwa `IDLE`.
pub const LOAD_SECS: u32 = 6;
const IDLE: Duration = Duration::from_secs(5);
/// Rozpędzanie transferu, którego pomiary się nie liczą.
const RAMP: Duration = Duration::from_millis(1000);
const STREAMS: usize = 4;
/// Wielkość jednego transferu i najwięcej danych w każdą stronę.
/// Serwer odrzuca pobranie 100 MB i większe, a przy zbyt wielu testach
/// blokuje adres na godzinę (429) - stąd mało danych na jeden test.
const FILE_MB: usize = 90;
pub const MAX_MB: usize = STREAMS * FILE_MB;

/// Czasy odpowiedzi jednego adresu w jednej fazie (ms; `None` - brak).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pings(pub Vec<Option<f32>>);

impl Pings {
    pub fn median(&self) -> Option<f32> {
        let mut v: Vec<f32> = self.0.iter().flatten().copied().collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied()
    }

    pub fn p95(&self) -> Option<f32> {
        let mut v: Vec<f32> = self.0.iter().flatten().copied().collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len().saturating_sub(1) * 95 / 100).copied()
    }

    /// Pytania bez odpowiedzi (%).
    pub fn lost(&self) -> f32 {
        if self.0.is_empty() {
            return 0.0;
        }
        100.0 * self.0.iter().filter(|p| p.is_none()).count() as f32 / self.0.len() as f32
    }
}

/// Wynik: fazy 0 - spokój, 1 - pobieranie, 2 - wysyłanie.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub router: [Pings; 3],
    pub internet: [Pings; 3],
}

impl Outcome {
    /// O ile ms rośnie środkowe opóźnienie w fazie `phase`.
    pub fn rise(pings: &[Pings; 3], phase: usize) -> Option<f32> {
        // Kilka odpowiedzi to za mało, żeby mówić o wzroście.
        if [0, phase].iter().any(|i| pings[*i].0.len() < 10) {
            return None;
        }
        Some((pings[phase].median()? - pings[0].median()?).max(0.0))
    }

    /// Gorsza z dwóch stron.
    pub fn worst(&self) -> Option<f32> {
        [1, 2].iter().filter_map(|p| Self::rise(&self.internet, *p)).reduce(f32::max)
    }
}

/// Suma bajtów z wyjścia curl (`-w "%{size_...}\n"` po każdym pliku).
fn bytes(text: &str) -> u64 {
    text.lines().filter_map(|l| l.trim().parse::<u64>().ok()).sum()
}

/// Serwer odmówił z powodu zbyt wielu testów (HTTP 429).
fn limited(error: &str) -> bool {
    error.ends_with("429")
}

/// Jeden transfer curl, który sam kończy się po `secs`; zwraca bajty.
fn one(upload: Option<&std::path::Path>, n: usize, secs: f32, stop: &AtomicBool) -> Result<u64, String> {
    use std::process::Stdio;
    let mut cmd = crate::update::curl();
    cmd.args(["-sS", "--fail", "--proto", "=https", "--connect-timeout", "4", "-H", "User-Agent: TuneCenter", "-o", "NUL", "--max-time"]).arg(format!("{secs:.1}"));
    match upload {
        None => cmd.args(["-w", "%{size_download}\\n"]).arg(format!("{HOST}/__down?bytes={}&n={n}", FILE_MB * 1_000_000)),
        Some(file) => {
            cmd.args(["-w", "%{size_upload}\\n", "-X", "POST", "-H", "Content-Type: application/octet-stream", "-T"]).arg(file);
            cmd.arg(format!("{HOST}/__up?n={n}"))
        }
    };
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| crate::trf!("nie udało się uruchomić curl ({e})", "could not run curl ({e})"))?;
    while matches!(child.try_wait(), Ok(None)) {
        if stop.load(Relaxed) {
            let _ = child.kill();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let sum = bytes(&String::from_utf8_lossy(&out.stdout));
    // 28: upłynął czas - tak ma się kończyć transfer na wolniejszym łączu.
    if sum == 0 && !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or_default().trim().to_owned());
    }
    Ok(sum)
}

/// Obciąża łącze `STREAMS` transferami naraz przez `LOAD_SECS` albo do
/// `MAX_MB`; błąd, gdy nic nie przeszło.
fn transfer(upload: Option<&std::path::Path>, stop: &AtomicBool) -> Result<(), String> {
    let started = Instant::now();
    let count = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<(u64, Option<String>)> = std::thread::scope(|s| {
        let streams: Vec<_> = (0..STREAMS)
            .map(|_| {
                s.spawn(|| {
                    let mut sum = 0;
                    loop {
                        let left = LOAD_SECS as f32 - started.elapsed().as_secs_f32();
                        let n = count.fetch_add(1, Relaxed);
                        if left < 0.5 || stop.load(Relaxed) || n * FILE_MB >= MAX_MB {
                            return (sum, None);
                        }
                        match one(upload, n, left, stop) {
                            Ok(b) => sum += b,
                            Err(e) => return (sum, Some(e)),
                        }
                    }
                })
            })
            .collect();
        streams.into_iter().filter_map(|t| t.join().ok()).collect()
    });
    let sum: u64 = results.iter().map(|r| r.0).sum();
    if sum == 0 && !stop.load(Relaxed) {
        let error = results.into_iter().find_map(|r| r.1).filter(|e| !e.is_empty());
        if error.as_ref().is_some_and(|e| limited(e)) {
            return Err(crate::i18n::tr(
                "serwer Cloudflare ogranicza liczbę testów z jednego łącza; spróbuj ponownie za godzinę",
                "the Cloudflare server limits the number of tests from one connection; try again in an hour",
            )
            .to_owned());
        }
        return Err(error.unwrap_or_else(|| crate::i18n::tr("serwer testu nie odpowiedział", "the test server did not answer").to_owned()));
    }
    Ok(())
}

/// Cały test; `phase` dostaje numer fazy (0-2). Trwa ok. 20 s.
#[cfg(windows)]
pub fn run(stop: &AtomicBool, phase: impl Fn(u8)) -> Result<Outcome, String> {
    // 255: odpowiedzi się nie liczą (rozpędzanie, przerwa).
    let now = Arc::new(AtomicU8::new(255));
    let end = Arc::new(AtomicBool::new(false));
    let collect = |address: Option<[u8; 4]>| {
        let found: Arc<Mutex<[Pings; 3]>> = Arc::default();
        let (out, now, end) = (found.clone(), now.clone(), end.clone());
        let thread = crate::spawn("net-test", move || {
            let Some(mut to) = (match address {
                Some(a) => crate::hitch_net::Router::to(a),
                None => crate::hitch_net::Router::open(),
            }) else {
                return;
            };
            while !end.load(Relaxed) {
                let (p, t) = (now.load(Relaxed), Instant::now());
                let ok = to.ask(TIMEOUT_MS);
                let ms = t.elapsed().as_secs_f32() * 1000.0;
                if let (Ok(mut o), true) = (out.lock(), p < 3 && now.load(Relaxed) == p) {
                    o[p as usize].0.push(ok.then_some(ms));
                }
                std::thread::sleep(EVERY.saturating_sub(t.elapsed()));
            }
        });
        (found, thread)
    };
    let (router, t1) = collect(None);
    let (internet, t2) = collect(Some(PING));
    let pause = |d: Duration| {
        let t = Instant::now();
        while t.elapsed() < d && !stop.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let mut out = Outcome::default();
    phase(0);
    now.store(0, Relaxed);
    pause(IDLE);
    now.store(255, Relaxed);
    let file = std::env::temp_dir().join(format!("tunecenter-net-test-{}.bin", std::process::id()));
    let mut error = None;
    for p in [1u8, 2] {
        if stop.load(Relaxed) || error.is_some() {
            break;
        }
        if p == 2 {
            // Same zera; plik bez zapisywania całości na dysk.
            if let Err(e) = std::fs::File::create(&file).and_then(|f| f.set_len(FILE_MB as u64 * 1_000_000)) {
                error = Some(e.to_string());
                break;
            }
        }
        phase(p);
        let ramp = {
            let now = now.clone();
            crate::spawn("net-ramp", move || {
                std::thread::sleep(RAMP);
                // Transfer mógł się już skończyć (błąd) - wtedy nic nie liczymy.
                let _ = now.compare_exchange(255, p, Relaxed, Relaxed);
            })
        };
        let sent = transfer((p == 2).then_some(file.as_path()), stop);
        now.store(254, Relaxed);
        let _ = ramp.join();
        now.store(255, Relaxed);
        error = sent.err();
        // Kolejka w routerze musi się opróżnić.
        pause(Duration::from_millis(1500));
    }
    let _ = std::fs::remove_file(&file);
    end.store(true, Relaxed);
    let _ = (t1.join(), t2.join());
    if let Some(e) = error {
        return Err(e);
    }
    out.router = router.lock().map(|v| v.clone()).unwrap_or_default();
    out.internet = internet.lock().map(|v| v.clone()).unwrap_or_default();
    Ok(out)
}

// ---- aktywna karta sieciowa: rdzenie przerwań i jakość łącza

/// Pasmo Wi-Fi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Band {
    G24,
    G5,
    G6,
}

impl Band {
    pub fn label(self) -> &'static str {
        match self {
            Band::G24 => crate::i18n::tr("2,4 GHz", "2.4 GHz"),
            Band::G5 => "5 GHz",
            Band::G6 => "6 GHz",
        }
    }
}

/// Pasmo ze środkowej częstotliwości kanału (kHz).
pub fn band_from_khz(khz: u32) -> Option<Band> {
    match khz {
        2_400_000..2_500_000 => Some(Band::G24),
        4_900_000..5_925_000 => Some(Band::G5),
        5_925_000..7_125_000 => Some(Band::G6),
        _ => None,
    }
}

/// Pasmo z samego numeru kanału - gdy częstotliwości brak. Kanały 6 GHz
/// mają te same numery, więc to tylko przybliżenie.
pub fn band_from_channel(channel: u32) -> Option<Band> {
    match channel {
        1..=14 => Some(Band::G24),
        32..=177 => Some(Band::G5),
        _ => None,
    }
}

/// Połączenie Wi-Fi.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Radio {
    pub band: Option<Band>,
    pub channel: u32,
    /// Jakość sygnału według Windows (0-100 %).
    pub quality: u32,
    pub rssi: Option<i32>,
    /// Prędkość odbioru i wysyłania (Mb/s).
    pub rx: f32,
    pub tx: f32,
}

impl Radio {
    /// 2,4 GHz albo słaby sygnał.
    pub fn risky(&self) -> bool {
        self.band == Some(Band::G24) || self.quality < 60
    }
}

/// Aktywna karta sieciowa (z najlepszą trasą domyślną).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    pub name: String,
    pub wifi: bool,
    /// Prędkość odbioru (b/s).
    pub speed: u64,
    pub full_duplex: Option<bool>,
    /// Karta fizyczna (PCI albo USB), a nie wirtualna (VPN, maszyny wirtualne).
    pub physical: bool,
    /// Kontroler USB, przez który idą przerwania karty na USB.
    pub usb: Option<String>,
    /// Rdzenie przerwań karty (albo jej kontrolera USB).
    pub irq: Vec<u16>,
    /// Rdzeń przypięty wpisem w rejestrze.
    pub pinned: bool,
    /// Rdzenie odbioru (RSS), gdy RSS jest włączone.
    pub rss: Option<Vec<u16>>,
    /// Rdzeń przerwań karty graficznej, jeśli jest jednoznaczny.
    pub gpu: Option<u16>,
    pub radio: Option<Radio>,
}

impl Link {
    /// Rdzenie, na których naprawdę obsługiwany jest odbiór: RSS, a bez niego
    /// rdzenie przerwań.
    pub fn cores(&self) -> &[u16] {
        match &self.rss {
            Some(r) if !r.is_empty() => r,
            _ => &self.irq,
        }
    }

    /// Ethernet 100 Mb/s albo wolniejszy.
    pub fn slow(&self) -> bool {
        !self.wifi && self.speed > 0 && self.speed <= 100_000_000
    }

    pub fn half_duplex(&self) -> bool {
        !self.wifi && self.full_duplex == Some(false)
    }
}

/// Rdzenie sieci na rdzeniu 0 albo na rdzeniu karty graficznej.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CoreRisk {
    pub zero: bool,
    pub gpu: bool,
    /// Wszystkie rdzenie sieci są takimi rdzeniami.
    pub only: bool,
}

pub fn core_risk(cores: &[u16], gpu: Option<u16>) -> CoreRisk {
    let bad = |c: &u16| *c == 0 || Some(*c) == gpu;
    CoreRisk {
        zero: cores.contains(&0),
        gpu: gpu.is_some_and(|g| cores.contains(&g)),
        only: !cores.is_empty() && cores.iter().all(bad),
    }
}

/// Wynik zapytania PowerShell o kartę z trasą domyślną.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
struct Adapter {
    #[serde(rename = "Desc")]
    desc: String,
    #[serde(rename = "Pnp")]
    pnp: Option<String>,
    /// NdisPhysicalMedium: 9 - Wi-Fi (Native 802.11).
    #[serde(rename = "Medium")]
    medium: Option<u32>,
    #[serde(rename = "Speed")]
    speed: Option<u64>,
    #[serde(rename = "Duplex")]
    duplex: Option<bool>,
    #[serde(rename = "Guid")]
    guid: Option<String>,
    #[serde(rename = "Rss")]
    rss: Option<bool>,
    #[serde(rename = "Base")]
    base: Option<u16>,
    #[serde(rename = "MaxNum")]
    max_num: Option<u16>,
    #[serde(rename = "MaxProcs")]
    max_procs: Option<u16>,
    /// Rdzenie z tablicy przekierowań RSS.
    #[serde(rename = "Used")]
    used: Vec<u16>,
}

impl Adapter {
    /// Rdzenie RSS: z tablicy przekierowań, a bez niej - zakres od rdzenia
    /// bazowego (co drugi, bo Windows pomija drugie wątki rdzeni).
    fn rss_cores(&self) -> Option<Vec<u16>> {
        if self.rss != Some(true) {
            return None;
        }
        if !self.used.is_empty() {
            return Some(self.used.clone());
        }
        let base = self.base?;
        let max = self.max_num.unwrap_or(base).max(base);
        Some((base..=max).take(self.max_procs.unwrap_or(1).max(1) as usize).collect())
    }
}

const ADAPTER_SCRIPT: &str = "$r = Get-NetRoute -DestinationPrefix 0.0.0.0/0,::/0 -ErrorAction SilentlyContinue | Sort-Object { $_.RouteMetric + $_.InterfaceMetric } | Select-Object -First 1; \
if (-not $r) { return }; \
$a = Get-NetAdapter -InterfaceIndex $r.ifIndex -ErrorAction SilentlyContinue; if (-not $a) { return }; \
$s = Get-NetAdapterRss -Name $a.Name -ErrorAction SilentlyContinue; \
[pscustomobject]@{ Desc = $a.InterfaceDescription; Pnp = $a.PnPDeviceID; Medium = $a.NdisPhysicalMedium; Speed = $a.ReceiveLinkSpeed; Duplex = $a.FullDuplex; Guid = [string]$a.InterfaceGuid; \
Rss = $s.Enabled; Base = $s.BaseProcessorNumber; MaxNum = $s.MaxProcessorNumber; MaxProcs = $s.MaxProcessors; \
Used = @($s.IndirectionTable | Where-Object { $_.ProcessorGroup -eq 0 } | ForEach-Object { [int]$_.ProcessorNumber } | Sort-Object -Unique) } | ConvertTo-Json -Compress";

/// GUID z tekstu "{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}" w układzie pamięci Windows.
pub fn parse_guid(text: &str) -> Option<[u8; 16]> {
    let hex: String = text.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 32 || text.trim_matches(|c| c == '{' || c == '}').split('-').map(str::len).collect::<Vec<_>>() != [8, 4, 4, 4, 12] {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok();
    let mut g = [0u8; 16];
    for (i, b) in g.iter_mut().enumerate() {
        *b = byte(i)?;
    }
    // Pierwsze trzy pola są w pamięci little-endian.
    g[..4].reverse();
    g[4..6].reverse();
    g[6..8].reverse();
    Some(g)
}

/// Z WLAN_CONNECTION_ATTRIBUTES: stan (u32 pod 0), SSID (36 bajtów pod 520),
/// typ sieci (u32 pod 556), BSSID (6 bajtów pod 560), jakość (u32 pod 576),
/// prędkości odbioru i wysyłania (kb/s, u32 pod 580 i 584).
fn parse_connection(b: &[u8]) -> Option<([u8; 36], u32, [u8; 6], u32, u32, u32)> {
    let u = |o: usize| b.get(o..o + 4).map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]));
    if u(0)? != 1 {
        return None;
    }
    Some((b.get(520..556)?.try_into().ok()?, u(556)?, b.get(560..566)?.try_into().ok()?, u(576)?, u(580)?, u(584)?))
}

/// Z WLAN_BSS_LIST (rozmiar, liczba, potem wpisy po 360 bajtów) częstotliwość
/// (kHz, pod 92) i RSSI (pod 56) punktu o podanym BSSID (pod 40).
fn parse_bss(b: &[u8], bssid: &[u8; 6]) -> Option<(u32, i32)> {
    let count = u32::from_le_bytes(b.get(4..8)?.try_into().ok()?) as usize;
    (0..count.min(256)).find_map(|i| {
        let e = b.get(8 + i * 360..8 + (i + 1) * 360)?;
        (&e[40..46] == bssid).then(|| (u32::from_le_bytes(e[92..96].try_into().unwrap()), i32::from_le_bytes(e[56..60].try_into().unwrap())))
    })
}

#[cfg(windows)]
mod sys {
    use super::{parse_bss, parse_connection, Band, Radio};
    use std::ffi::c_void;

    type Handle = isize;
    const CURRENT_CONNECTION: i32 = 7;
    const CHANNEL_NUMBER: i32 = 8;
    const RSSI: i32 = 0x1000_0102;
    const HKLM: isize = 0x8000_0002u32 as i32 as isize;
    /// RRF_RT_ANY.
    const ANY: u32 = 0xffff;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(key: isize, sub: *const u16, name: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, len: *mut u32) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn value(path: &str, name: &str) -> Option<u64> {
        let mut buf = [0u8; 64];
        let mut len = buf.len() as u32;
        // SAFETY: bufor z podaną długością.
        let code = unsafe { RegGetValueW(HKLM, wide(path).as_ptr(), wide(name).as_ptr(), ANY, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len) };
        (code == 0).then(|| crate::irq::mask_from_bytes(&buf[..(len as usize).min(8)]))
    }

    /// Rdzenie przerwań urządzenia PCI: przypięte wpisem (DevicePolicy 4) albo
    /// przydzielone przez Windows. Prawda w drugim polu - przypięte.
    pub fn irq_cores(instance: &str) -> (Vec<u16>, bool) {
        let base = format!(r"SYSTEM\CurrentControlSet\Enum\{instance}\Device Parameters\Interrupt Management");
        let policy = format!(r"{base}\Affinity Policy");
        if value(&policy, "DevicePolicy") == Some(4) {
            if let Some(m) = value(&policy, "AssignmentSetOverride").filter(|m| *m != 0) {
                return (crate::irq::mask_cores(m), true);
            }
        }
        let cores = value(&format!(r"{base}\Affinity Policy - Temporal"), "TargetSet").map(crate::irq::mask_cores).unwrap_or_default();
        (cores, false)
    }

    struct Wlan {
        handle: Handle,
        close: unsafe extern "system" fn(Handle, *const c_void) -> u32,
        query: unsafe extern "system" fn(Handle, *const [u8; 16], i32, *const c_void, *mut u32, *mut *mut c_void, *mut u32) -> u32,
        bss: unsafe extern "system" fn(Handle, *const [u8; 16], *const c_void, u32, i32, *const c_void, *mut *mut c_void) -> u32,
        free: unsafe extern "system" fn(*mut c_void),
    }

    impl Wlan {
        fn open() -> Option<Self> {
            use windows::core::{s, w};
            use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
            // SAFETY: biblioteka systemowa; typy funkcji zgodne z wlanapi.h.
            unsafe {
                let lib = LoadLibraryExW(w!("wlanapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
                let open: unsafe extern "system" fn(u32, *const c_void, *mut u32, *mut Handle) -> u32 = std::mem::transmute(GetProcAddress(lib, s!("WlanOpenHandle"))?);
                let (mut version, mut handle) = (0, 0);
                if open(2, std::ptr::null(), &mut version, &mut handle) != 0 {
                    return None;
                }
                Some(Self {
                    handle,
                    close: std::mem::transmute(GetProcAddress(lib, s!("WlanCloseHandle"))?),
                    query: std::mem::transmute(GetProcAddress(lib, s!("WlanQueryInterface"))?),
                    bss: std::mem::transmute(GetProcAddress(lib, s!("WlanGetNetworkBssList"))?),
                    free: std::mem::transmute(GetProcAddress(lib, s!("WlanFreeMemory"))?),
                })
            }
        }

        /// Surowe bajty odpowiedzi WlanQueryInterface.
        fn query(&self, card: &[u8; 16], what: i32) -> Option<Vec<u8>> {
            let (mut size, mut data) = (0u32, std::ptr::null_mut());
            // SAFETY: pamięć przydziela Windows, kopiujemy `size` bajtów i zwalniamy.
            unsafe {
                if (self.query)(self.handle, card, what, std::ptr::null(), &mut size, &mut data, std::ptr::null_mut()) != 0 || data.is_null() {
                    return None;
                }
                let v = std::slice::from_raw_parts(data.cast::<u8>(), size as usize).to_vec();
                (self.free)(data);
                Some(v)
            }
        }

        fn bss_list(&self, card: &[u8; 16], ssid: &[u8; 36], kind: u32) -> Option<Vec<u8>> {
            let mut data = std::ptr::null_mut();
            // SAFETY: lista przydzielona przez Windows; długość z pierwszego pola.
            unsafe {
                if (self.bss)(self.handle, card, ssid.as_ptr().cast(), kind, 0, std::ptr::null(), &mut data) != 0 || data.is_null() {
                    // Drugie podejście: z włączonym zabezpieczeniem sieci.
                    if (self.bss)(self.handle, card, ssid.as_ptr().cast(), kind, 1, std::ptr::null(), &mut data) != 0 || data.is_null() {
                        return None;
                    }
                }
                let size = std::ptr::read_unaligned(data.cast::<u32>()) as usize;
                let v = std::slice::from_raw_parts(data.cast::<u8>(), size).to_vec();
                (self.free)(data);
                Some(v)
            }
        }
    }

    impl Drop for Wlan {
        fn drop(&mut self) {
            // SAFETY: uchwyt z WlanOpenHandle.
            unsafe { (self.close)(self.handle, std::ptr::null()) };
        }
    }

    /// Połączenie Wi-Fi karty o podanym GUID; `None`, gdy niepołączona.
    pub fn radio(card: &[u8; 16]) -> Option<Radio> {
        let w = Wlan::open()?;
        let (ssid, kind, bssid, quality, rx, tx) = parse_connection(&w.query(card, CURRENT_CONNECTION)?)?;
        let int = |v: Vec<u8>| v.get(..4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let channel = w.query(card, CHANNEL_NUMBER).and_then(int).unwrap_or(0) as u32;
        let bss = w.bss_list(card, &ssid, kind).and_then(|l| parse_bss(&l, &bssid));
        let band: Option<Band> = bss.and_then(|b| super::band_from_khz(b.0)).or_else(|| super::band_from_channel(channel));
        let rssi = w.query(card, RSSI).and_then(int).or(bss.map(|b| b.1)).filter(|r| *r < 0);
        Some(Radio { band, channel, quality, rssi, rx: rx as f32 / 1000.0, tx: tx as f32 / 1000.0 })
    }
}

/// Odczyt aktywnej karty sieciowej (PowerShell, ok. 1-2 s).
#[cfg(windows)]
pub fn link() -> Result<Link, String> {
    let out = crate::tune::powershell(ADAPTER_SCRIPT)?;
    let out = out.trim();
    if out.is_empty() {
        return Err(crate::i18n::tr("nie znaleziono aktywnego połączenia sieciowego", "no active network connection found").to_owned());
    }
    let a: Adapter = serde_json::from_str(out).map_err(|e| e.to_string())?;
    let pnp = a.pnp.clone().unwrap_or_default();
    let upper = pnp.to_ascii_uppercase();
    let mut link = Link {
        name: a.desc.clone(),
        wifi: a.medium == Some(9),
        speed: a.speed.unwrap_or(0),
        full_duplex: a.duplex,
        physical: upper.starts_with(r"PCI\") || upper.starts_with(r"USB\"),
        rss: a.rss_cores(),
        ..Link::default()
    };
    let pci = if upper.starts_with(r"PCI\") {
        Some(pnp.clone())
    } else if upper.starts_with(r"USB\") {
        let c = super::mouse::usb::pci_ancestor(&pnp);
        link.usb = c.as_deref().and_then(crate::irq::device_friendly).or_else(|| c.clone());
        c
    } else {
        None
    };
    if let Some(pci) = pci {
        (link.irq, link.pinned) = sys::irq_cores(&pci);
    }
    // Rdzeń karty graficznej tylko wtedy, gdy Windows przydzielił jej jeden.
    link.gpu = crate::irq::scan().iter().find(|d| d.role == crate::irq::Role::Gpu && d.exact()).and_then(crate::irq::Device::core);
    if link.wifi {
        link.radio = a.guid.as_deref().and_then(parse_guid).and_then(|g| sys::radio(&g));
    }
    Ok(link)
}

#[cfg(not(windows))]
pub fn link() -> Result<Link, String> {
    Err("Windows".into())
}

fn core_list(cores: &[u16]) -> String {
    let classes = crate::irq::classes();
    cores.iter().map(|c| crate::irq::core_label(classes, *c)).collect::<Vec<_>>().join(", ")
}

/// Wynik sprawdzenia karty sieciowej na stronie testów.
pub(super) fn link_ui(ui: &mut eframe::egui::Ui, l: &Link) {
    use crate::i18n::tr;
    use crate::theme;
    use eframe::egui::RichText;
    let strong = |ui: &mut eframe::egui::Ui, text: String, good: bool| {
        ui.label(RichText::new(text).strong().color(if good { theme::ok() } else { theme::warn() }));
    };
    // Łącze.
    if let Some(r) = &l.radio {
        let band = r.band.map_or(tr("pasmo nieznane", "unknown band"), Band::label);
        let rssi = r.rssi.map_or(String::new(), |v| format!(", {v} dBm"));
        strong(
            ui,
            crate::trf!(
                "Wi-Fi {}: {}, kanał {}, sygnał {} %{}, {:.0}/{:.0} Mb/s",
                "Wi-Fi {}: {}, channel {}, signal {} %{}, {:.0}/{:.0} Mb/s",
                l.name,
                band,
                r.channel,
                r.quality,
                rssi,
                r.rx,
                r.tx
            ),
            !r.risky(),
        );
        if r.risky() {
            super::note(
                ui,
                tr(
                    "Pasmo 2,4 GHz jest zatłoczone (sąsiednie sieci, Bluetooth, mikrofalówki), a przy słabym sygnale karta częściej powtarza pakiety i obniża prędkość - w grze widać to jako skoki pingu, nie jako niższy średni ping. Pomaga pasmo 5 lub 6 GHz, bliżej routera albo kabel. Wynik to chwilowy odczyt: sygnał zmienia się z miejscem i porą.",
                    "The 2.4 GHz band is crowded (neighbouring networks, Bluetooth, microwave ovens), and with a weak signal the card retransmits more and lowers its rate - in a game this shows as ping spikes, not a higher average ping. The 5 or 6 GHz band, being closer to the router or a cable helps. This is a momentary reading: the signal changes with place and time.",
                ),
            );
        }
    } else if l.wifi {
        strong(ui, crate::trf!("Wi-Fi {}: nie udało się odczytać połączenia", "Wi-Fi {}: could not read the connection", l.name), false);
    } else {
        let speed = match l.speed {
            0 => tr("prędkość nieznana", "speed unknown").to_owned(),
            s if s >= 1_000_000_000 => format!("{} Gb/s", s as f64 / 1e9),
            s => format!("{} Mb/s", s / 1_000_000),
        };
        let duplex = match l.full_duplex {
            Some(true) => tr(", pełny dupleks", ", full duplex"),
            Some(false) => tr(", półdupleks", ", half duplex"),
            None => "",
        };
        strong(ui, crate::trf!("{}: {}{}", "{}: {}{}", l.name, speed, duplex), !l.slow() && !l.half_duplex());
        if l.slow() || l.half_duplex() {
            super::note(
                ui,
                tr(
                    "Karta wynegocjowała z routerem 100 Mb/s albo półdupleks, choć zwykle potrafi więcej. Najczęstsze przyczyny to uszkodzony albo stary kabel (np. tylko 4 żyły), luźna wtyczka lub gniazdo routera ustawione na niższą prędkość. Przy półdupleksie pakiety czekają na wolną linię i zderzają się, co dokłada opóźnienia przy jednoczesnym pobieraniu i wysyłaniu. Wymień kabel na kat. 5e lub lepszy i sprawdź ponownie.",
                    "The card negotiated 100 Mb/s or half duplex with the router, although it can usually do more. The most common causes are a damaged or old cable (e.g. only 4 wires), a loose plug or a router port set to a lower speed. In half duplex packets wait for a free line and collide, which adds delay when downloading and uploading at once. Replace the cable with Cat 5e or better and check again.",
                ),
            );
        }
    }
    // Rdzenie.
    if !l.physical {
        return super::note(ui, tr("To karta wirtualna (VPN albo maszyna wirtualna) - jej rdzeni przerwań nie da się wskazać.", "This is a virtual adapter (VPN or a virtual machine) - its interrupt cores cannot be shown."));
    }
    let cores = l.cores();
    if cores.is_empty() {
        return super::note(ui, tr("Windows nie zapisał rdzeni przerwań tej karty.", "Windows has not recorded this adapter's interrupt cores."));
    }
    let risk = core_risk(cores, l.gpu);
    let source = match (&l.rss, &l.usb) {
        (Some(r), _) if !r.is_empty() => crate::trf!("odbiór (RSS) na rdzeniach {}", "receive (RSS) on cores {}", core_list(r)),
        (_, Some(usb)) => crate::trf!("przerwania kontrolera USB ({usb}) na rdzeniach {}", "interrupts of the USB controller ({usb}) on cores {}", core_list(cores)),
        _ if l.pinned => crate::trf!("przerwania przypięte do rdzenia {}", "interrupts pinned to core {}", core_list(cores)),
        _ => crate::trf!("przerwania na rdzeniach {}", "interrupts on cores {}", core_list(cores)),
    };
    let irq = if l.rss.as_ref().is_some_and(|r| !r.is_empty()) && !l.irq.is_empty() {
        crate::trf!(", przerwania: {}", ", interrupts: {}", core_list(&l.irq))
    } else {
        String::new()
    };
    let gpu = l.gpu.map_or(String::new(), |g| crate::trf!("; karta graficzna: rdzeń {}", "; graphics card: core {}", core_list(&[g])));
    let line = crate::trf!("Sieć: {source}{irq}{gpu}", "Network: {source}{irq}{gpu}");
    if risk.only {
        strong(ui, line, false);
    } else {
        super::note(ui, &line);
    }
    if risk.zero || risk.gpu {
        let which = match (risk.zero, risk.gpu) {
            (true, true) => tr("rdzeń 0 i rdzeń karty graficznej", "core 0 and the graphics card's core"),
            (true, false) => tr("rdzeń 0", "core 0"),
            _ => tr("rdzeń karty graficznej", "the graphics card's core"),
        };
        super::note(
            ui,
            &crate::trf!(
                "Wśród rdzeni sieci jest {which}. Rdzeń 0 obsługuje wiele przerwań systemu, a rdzeń karty graficznej - jej procedury DPC; pakiety gry czekają wtedy w tej samej kolejce. Przy RSS jedno połączenie gry trafia zawsze na jeden rdzeń z listy, więc dotyczy to tylko części połączeń. Rdzeń bazowy RSS można zmienić we właściwościach zaawansowanych karty (RSS Base Processor) albo poleceniem Set-NetAdapterRss; rdzeń karty graficznej pokazuje strona Stutter (Rdzenie przerwań). Sprawdź zmianę pomiarem zacięć, a nie samym odczytem.",
                "The network cores include {which}. Core 0 handles many system interrupts and the graphics card's core runs its DPC routines; game packets then wait in the same queue. With RSS one game connection always lands on one core from the list, so this affects only some connections. The RSS base core can be changed in the adapter's advanced properties (RSS Base Processor) or with Set-NetAdapterRss; the graphics card's core is shown on the Stutter page (Interrupt cores). Check a change with a stutter measurement, not just this reading."
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rise_under_load() {
        let p = |ms: f32, lost: usize| Pings((0..50).map(|i| (i >= lost).then_some(ms + (i % 3) as f32)).collect());
        let o = Outcome { router: [p(1.0, 0), p(1.0, 0), p(2.0, 0)], internet: [p(10.0, 0), p(45.0, 5), p(130.0, 0)] };
        assert_eq!(Outcome::rise(&o.internet, 1), Some(35.0));
        assert_eq!((o.worst(), Outcome::rise(&o.router, 2)), (Some(120.0), Some(1.0)));
        assert_eq!((o.internet[1].lost(), o.internet[0].lost()), (10.0, 0.0));
        assert_eq!(Outcome::default().worst(), None);
        assert_eq!(Pings(vec![None; 4]).median(), None);
    }

    /// Prawdziwe łącze (pobiera i wysyła dane):
    /// `cargo test net_under_load_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn net_under_load_live() {
        let o = run(&AtomicBool::new(false), |p| println!("faza {p}")).unwrap();
        for i in 0..3 {
            let (n, r) = (&o.internet[i], &o.router[i]);
            println!("{i}: internet {:?}/{:?} ms, brak {:.0} % z {}; router {:?}/{:?} ms, brak {:.0} %", n.median(), n.p95(), n.lost(), n.0.len(), r.median(), r.p95(), r.lost());
        }
    }

    #[test]
    fn wifi_bands() {
        assert_eq!(band_from_khz(2_437_000), Some(Band::G24));
        assert_eq!(band_from_khz(5_180_000), Some(Band::G5));
        assert_eq!(band_from_khz(5_885_000), Some(Band::G5));
        assert_eq!(band_from_khz(5_955_000), Some(Band::G6));
        assert_eq!(band_from_khz(0), None);
        assert_eq!((band_from_channel(6), band_from_channel(149), band_from_channel(0)), (Some(Band::G24), Some(Band::G5), None));
        let r = |band, quality| Radio { band: Some(band), quality, ..Radio::default() };
        assert!(r(Band::G24, 100).risky() && r(Band::G5, 59).risky() && !r(Band::G6, 60).risky());
    }

    #[test]
    fn ethernet_link() {
        let l = |speed, full_duplex| Link { speed, full_duplex, ..Link::default() };
        assert!(l(100_000_000, Some(true)).slow() && !l(1_000_000_000, Some(true)).slow() && !l(0, None).slow());
        assert!(l(1_000_000_000, Some(false)).half_duplex() && !l(1_000_000_000, None).half_duplex());
        assert!(!Link { wifi: true, ..l(54_000_000, Some(false)) }.slow());
    }

    #[test]
    fn network_cores() {
        assert_eq!(core_risk(&[0], None), CoreRisk { zero: true, gpu: false, only: true });
        assert_eq!(core_risk(&[0, 2], Some(4)), CoreRisk { zero: true, gpu: false, only: false });
        assert_eq!(core_risk(&[4], Some(4)), CoreRisk { zero: false, gpu: true, only: true });
        assert_eq!(core_risk(&[0, 4], Some(4)), CoreRisk { zero: true, gpu: true, only: true });
        assert_eq!(core_risk(&[6, 8], Some(4)), CoreRisk::default());
        assert_eq!(core_risk(&[], Some(0)), CoreRisk::default());
        // RSS ma pierwszeństwo przed przerwaniami.
        let l = Link { irq: vec![4], rss: Some(vec![0, 2]), ..Link::default() };
        assert_eq!(l.cores(), &[0, 2]);
        assert_eq!(Link { rss: Some(vec![]), ..l }.cores(), &[4]);
    }

    #[test]
    fn adapter_json() {
        let a: Adapter = serde_json::from_str(
            r#"{"Desc":"Realtek Gaming 2.5GbE Family Controller","Pnp":"PCI\\VEN_10EC&DEV_8125","Medium":14,"Speed":2500000000,"Duplex":true,"Guid":"{429899D8-5AF1-4C45-AC10-8A549E1A6171}","Rss":true,"Base":0,"MaxNum":27,"MaxProcs":8,"Used":[0,2]}"#,
        )
        .unwrap();
        assert_eq!((a.speed, a.duplex, a.rss_cores()), (Some(2_500_000_000), Some(true), Some(vec![0, 2])));
        // Bez tablicy przekierowań: zakres od rdzenia bazowego; RSS wyłączone - nic.
        let b = Adapter { used: vec![], base: Some(2), max_num: Some(27), max_procs: Some(4), ..a.clone() };
        assert_eq!(b.rss_cores(), Some(vec![2, 3, 4, 5]));
        assert_eq!(Adapter { rss: Some(false), ..a }.rss_cores(), None);
        // Wi-Fi bez RSS (pola puste).
        let w: Adapter = serde_json::from_str(r#"{"Desc":"Intel Wi-Fi 6E AX211","Medium":9,"Rss":null,"Used":[]}"#).unwrap();
        assert_eq!((w.medium, w.rss_cores()), (Some(9), None));
    }

    #[test]
    fn guid_bytes() {
        let g = parse_guid("{429899D8-5AF1-4C45-AC10-8A549E1A6171}").unwrap();
        assert_eq!(g, [0xD8, 0x99, 0x98, 0x42, 0xF1, 0x5A, 0x45, 0x4C, 0xAC, 0x10, 0x8A, 0x54, 0x9E, 0x1A, 0x61, 0x71]);
        assert_eq!(parse_guid("429899d8-5af1-4c45-ac10-8a549e1a6171"), Some(g));
        assert_eq!(parse_guid("{429899D8-5AF1-4C45-AC10}"), None);
    }

    #[test]
    fn wlan_structures() {
        let mut c = vec![0u8; 600];
        c[0] = 1;
        c[520] = 4;
        c[524..528].copy_from_slice(b"home");
        c[556] = 1;
        c[560..566].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        c[576..580].copy_from_slice(&72u32.to_le_bytes());
        c[580..584].copy_from_slice(&866_700u32.to_le_bytes());
        c[584..588].copy_from_slice(&720_000u32.to_le_bytes());
        let (ssid, kind, bssid, q, rx, tx) = parse_connection(&c).unwrap();
        assert_eq!((&ssid[4..8], kind, bssid, q, rx, tx), (&b"home"[..], 1, [1, 2, 3, 4, 5, 6], 72, 866_700, 720_000));
        c[0] = 0;
        assert_eq!(parse_connection(&c), None);
        assert_eq!(parse_connection(&[1, 0, 0, 0]), None);

        let entry = |bssid: [u8; 6], khz: u32, rssi: i32| {
            let mut e = vec![0u8; 360];
            e[40..46].copy_from_slice(&bssid);
            e[56..60].copy_from_slice(&rssi.to_le_bytes());
            e[92..96].copy_from_slice(&khz.to_le_bytes());
            e
        };
        let list = [vec![0, 0, 0, 0, 2, 0, 0, 0], entry([9; 6], 2_412_000, -40), entry([1, 2, 3, 4, 5, 6], 5_500_000, -61)].concat();
        assert_eq!(parse_bss(&list, &[1, 2, 3, 4, 5, 6]), Some((5_500_000, -61)));
        assert_eq!(parse_bss(&list, &[7; 6]), None);
        assert_eq!(parse_bss(&list[..300], &[9; 6]), None);
    }

    /// Karta sieciowa tego komputera: `cargo test link_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn link_live() {
        let l = link().unwrap();
        println!("{l:#?}");
        println!("rdzenie sieci {:?}, ryzyko {:?}", l.cores(), core_risk(l.cores(), l.gpu));
    }

    #[test]
    fn curl_output() {
        assert_eq!(bytes("25000000\n1234\n\nx\n"), 25_001_234);
        assert_eq!(bytes(""), 0);
        assert!(limited("curl: (22) The requested URL returned error: 429") && !limited("curl: (6) Could not resolve host"));
    }
}
