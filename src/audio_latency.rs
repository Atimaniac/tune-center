//! Krótsze opóźnienie dźwięku: silnik dźwięku Windows (współdzielony tryb
//! WASAPI) przetwarza dźwięk paczkami co 10 ms. Sterowniki zgodne z
//! IAudioClient3 (np. Realtek i Microsoft HD Audio) pozwalają na krótszy okres,
//! zwykle 2,67 ms (128 próbek przy 48 kHz), ale Windows włącza go tylko na
//! prośbę programu. Program trzyma więc na domyślnym wyjściu dźwięku cichy
//! strumień z najkrótszym okresem: dopóki strumień jest otwarty, cały silnik
//! (wszystkie gry i programy) pracuje w tym tempie, więc dźwięk trafia do
//! głośników ok. 7 ms szybciej. Po zmianie urządzenia strumień jest otwierany
//! od nowa. Nic nie jest zapisywane w systemie - po zamknięciu programu albo
//! wyłączeniu opcji wraca okres 10 ms.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Plik z ustawieniem (obok programu, jak kopia ustawień TUNE).
const FILE: &str = "audio-latency.json";

/// Okresy silnika dźwięku domyślnego wyjścia w milisekundach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Periods {
    /// Okres domyślny Windows (zwykle 10 ms).
    pub default_ms: f32,
    /// Najkrótszy okres obsługiwany przez sterownik.
    pub min_ms: f32,
    /// Okres, w którym silnik pracuje teraz.
    pub current_ms: f32,
}

impl Periods {
    /// Czy sterownik pozwala na okres krótszy od domyślnego.
    pub fn shortens(&self) -> bool {
        self.min_ms + 0.05 < self.default_ms
    }

    /// Czy silnik pracuje już w najkrótszym okresie.
    pub fn at_min(&self) -> bool {
        (self.current_ms - self.min_ms).abs() < 0.05
    }
}

/// Liczba próbek okresu w milisekundach.
pub fn frames_to_ms(frames: u32, rate: u32) -> f32 {
    if rate == 0 {
        0.0
    } else {
        frames as f32 * 1000.0 / rate as f32
    }
}

/// Milisekundy jako tekst: do dwóch miejsc po przecinku, bez zbędnych zer
/// ("10", "2.67", "7.5").
pub fn ms_text(ms: f32) -> String {
    let text = format!("{ms:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    on: bool,
}

fn path() -> Option<std::path::PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(FILE))
}

/// Czy opcja jest włączona (zapamiętane między uruchomieniami).
pub fn wanted() -> bool {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Saved>(&t).ok())
        .is_some_and(|s| s.on)
}

fn save(on: bool) -> Result<(), String> {
    let p = path().ok_or("brak folderu programu")?;
    let text = serde_json::to_string(&Saved { on }).map_err(|e| e.to_string())?;
    std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))
}

/// Wątek trzymający cichy strumień.
struct Lock {
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

static LOCK: Mutex<Option<Lock>> = Mutex::new(None);

/// Uruchamia blokadę przy starcie programu, jeśli była włączona.
pub fn start_if_wanted() {
    if wanted() {
        start();
    }
}

fn start() {
    let Ok(mut lock) = LOCK.lock() else { return };
    if lock.as_ref().is_some_and(|l| !l.thread.is_finished()) {
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::Builder::new()
        .name("audio-latency".into())
        .spawn(move || sys::hold(&flag));
    if let Ok(thread) = thread {
        *lock = Some(Lock { stop, thread });
    }
}

fn stop() {
    let taken = LOCK.lock().ok().and_then(|mut l| l.take());
    if let Some(l) = taken {
        l.stop.store(true, Ordering::Relaxed);
        l.thread.thread().unpark();
        let _ = l.thread.join();
    }
}

/// Blokada włączona na czas `work` (pomiar jej obciążenia).
#[cfg(all(test, windows))]
pub fn hold_for_test(work: &dyn Fn()) {
    start();
    work();
    stop();
}

/// Urządzenie dźwięku z okresami silnika.
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    pub name: String,
    /// Mikrofon (nagrywanie) albo wyjście.
    pub capture: bool,
    /// Domyślne urządzenie (zwykłe albo do komunikacji).
    pub default: bool,
    pub periods: Periods,
}

/// Czy którekolwiek z urządzeń blokowanych przez program (domyślne wyjście,
/// wyjście do komunikacji, domyślny mikrofon) pozwala na krótszy okres.
pub fn any_shortens(list: &[Endpoint]) -> bool {
    list.iter().any(|e| e.default && e.periods.shortens())
}

/// Jeden wiersz o urządzeniu: „aune USB DAC: 10 ms (krótszy niemożliwy)”.
pub fn endpoint_text(e: &Endpoint) -> String {
    let p = &e.periods;
    let kind = if e.capture { crate::i18n::tr("mikrofon", "microphone") } else { crate::i18n::tr("wyjście", "output") };
    let tail = if p.shortens() {
        crate::trf!("{} ms (możliwe {} ms)", "{} ms (possible {} ms)", ms_text(p.current_ms), ms_text(p.min_ms))
    } else {
        crate::trf!("{} ms (krótszy niemożliwy)", "{} ms (no shorter period)", ms_text(p.current_ms))
    };
    format!("{} ({kind}): {tail}", e.name)
}

/// Czy komputer pracuje teraz na baterii.
#[cfg(windows)]
pub fn on_battery() -> bool {
    // SYSTEM_POWER_STATUS: ACLineStatus (0 - bateria), BatteryFlag, ... (12 B).
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemPowerStatus(status: *mut [u8; 12]) -> i32;
    }
    let mut s = [0u8; 12];
    // SAFETY: odczyt stanu zasilania do własnego bufora o rozmiarze struktury.
    let ok = unsafe { GetSystemPowerStatus(&mut s) } != 0;
    ok && s[0] == 0
}

#[cfg(not(windows))]
pub fn on_battery() -> bool {
    false
}

/// Włącza (`on`) albo wyłącza krótszy okres i sprawdza odczytem okresu
/// silnika. Zapamiętuje wybór na kolejne uruchomienia.
pub fn set(on: bool) -> Result<(), String> {
    use crate::i18n::tr;
    if on {
        let list = endpoints();
        if !any_shortens(&list) {
            return Err(tr(
                "sterowniki domyślnych urządzeń dźwięku nie obsługują krótszego okresu",
                "the default audio devices' drivers do not support a shorter period",
            )
            .to_owned());
        }
        save(true)?;
        start();
        // Strumienie otwierają się w ułamku sekundy - czekamy na potwierdzenie
        // na urządzeniach, które pozwalają na krótszy okres.
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            let now = endpoints();
            if now.iter().filter(|e| e.default && e.periods.shortens()).all(|e| e.periods.at_min()) {
                return Ok(());
            }
            if Instant::now() >= until {
                return Err(tr(
                    "silnik dźwięku nie przeszedł na krótszy okres (inny program trzyma go w innym trybie - spróbuje ponownie w tle)",
                    "the audio engine did not switch to the shorter period (another program holds it in another mode - it will retry in the background)",
                )
                .to_owned());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    } else {
        stop();
        save(false)
    }
}

/// Okresy silnika domyślnego wyjścia dźwięku.
#[cfg_attr(not(test), allow(dead_code))]
pub fn periods() -> Result<Periods, String> {
    sys::periods()
}

/// Pomiar opóźnienia głośnik → mikrofon w ms (impuls i nagranie).
pub fn round_trip() -> Result<f32, String> {
    sys::round_trip()
}

/// Domyślne wyjście dźwięku: (nazwa, szyna - np. USB, HDAUDIO, BTHENUM).
#[cfg(windows)]
pub fn default_output_bus() -> Option<(String, String)> {
    sys::default_output_bus()
}

#[cfg(not(windows))]
pub fn default_output_bus() -> Option<(String, String)> {
    None
}

/// Aktywne urządzenia dźwięku (wyjścia i mikrofony) z okresami silnika.
pub fn endpoints() -> Vec<Endpoint> {
    sys::endpoints()
}

#[cfg(windows)]
mod sys {
    use super::{frames_to_ms, Endpoint, Periods};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ};

    /// Nazwa urządzenia w Ustawieniach (PKEY_Device_FriendlyName).
    const FRIENDLY_NAME: PROPERTYKEY =
        PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };

    /// PKEY_Device_EnumeratorName: szyna urządzenia (USB, HDAUDIO, BTHENUM...).
    const ENUMERATOR_NAME: PROPERTYKEY =
        PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 24 };

    /// Domyślne wyjście dźwięku: (nazwa, szyna).
    pub fn default_output_bus() -> Option<(String, String)> {
        let e = enumerator().ok()?;
        // SAFETY: zwykłe wywołania COM.
        unsafe {
            let dev = e.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            let store = dev.OpenPropertyStore(STGM_READ).ok()?;
            let value = store.GetValue(&ENUMERATOR_NAME).ok()?;
            let text = PropVariantToStringAlloc(&value).ok()?;
            let bus = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0 as _));
            Some((name_of(&dev), bus))
        }
    }

    /// Urządzenia, na których program trzyma krótszy okres: domyślne wyjście,
    /// wyjście do komunikacji (słuchawki do rozmów) i domyślny mikrofon.
    const TARGETS: [(EDataFlow, ERole); 3] = [(eRender, eConsole), (eRender, eCommunications), (eCapture, eConsole)];

    /// Klient dźwięku urządzenia i jego identyfikator.
    struct Device {
        dev: IMMDevice,
        client: IAudioClient3,
        id: String,
        /// Okres trzymanego strumienia w ms (0 - jeszcze nie otwarty).
        period_ms: f32,
    }

    fn com() {
        // SAFETY: inicjalizacja COM wątku; ponowne wywołanie albo inny tryb
        // wątku tylko zwraca kod, który można pominąć.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
    }

    fn enumerator() -> Result<IMMDeviceEnumerator, String> {
        com();
        // SAFETY: utworzenie obiektu COM.
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.message()) }
    }

    /// Identyfikator urządzenia (zwalnia bufor COM).
    unsafe fn id_of(dev: &IMMDevice) -> Result<String, String> {
        unsafe {
            let raw = dev.GetId().map_err(|e| e.message())?;
            let id = raw.to_string().unwrap_or_default();
            CoTaskMemFree(Some(raw.0 as _));
            Ok(id)
        }
    }

    unsafe fn name_of(dev: &IMMDevice) -> String {
        unsafe {
            let Ok(store) = dev.OpenPropertyStore(STGM_READ) else { return String::new() };
            let Ok(value) = store.GetValue(&FRIENDLY_NAME) else { return String::new() };
            let Ok(text) = PropVariantToStringAlloc(&value) else { return String::new() };
            let name = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0 as _));
            name
        }
    }

    unsafe fn client_of(dev: &IMMDevice) -> Result<IAudioClient3, String> {
        unsafe { dev.Activate(CLSCTX_ALL, None).map_err(|e| e.message()) }
    }

    fn default_device(flow: EDataFlow, role: ERole) -> Result<Device, String> {
        let e = enumerator()?;
        // SAFETY: zwykłe wywołania COM.
        unsafe {
            let dev = e.GetDefaultAudioEndpoint(flow, role).map_err(|e| e.message())?;
            Ok(Device { id: id_of(&dev)?, client: client_of(&dev)?, dev, period_ms: 0.0 })
        }
    }

    /// Format miksera i okresy w próbkach: (format, częstotliwość, domyślny, najkrótszy).
    /// Format trzeba zwolnić `CoTaskMemFree`.
    unsafe fn engine(client: &IAudioClient3) -> Result<(*mut WAVEFORMATEX, u32, u32, u32), String> {
        unsafe {
            let format = client.GetMixFormat().map_err(|e| e.message())?;
            let (mut default, mut fundamental, mut min, mut max) = (0u32, 0u32, 0u32, 0u32);
            if let Err(e) = client.GetSharedModeEnginePeriod(format, &mut default, &mut fundamental, &mut min, &mut max) {
                CoTaskMemFree(Some(format as _));
                return Err(e.message());
            }
            Ok((format, (*format).nSamplesPerSec, default, min))
        }
    }

    /// Okres, w którym silnik pracuje teraz, w milisekundach.
    unsafe fn current_ms(client: &IAudioClient3) -> Result<f32, String> {
        unsafe {
            let mut format: *mut WAVEFORMATEX = std::ptr::null_mut();
            let mut frames = 0u32;
            client.GetCurrentSharedModeEnginePeriod(&mut format, &mut frames).map_err(|e| e.message())?;
            let rate = if format.is_null() { 0 } else { (*format).nSamplesPerSec };
            if !format.is_null() {
                CoTaskMemFree(Some(format as _));
            }
            Ok(frames_to_ms(frames, rate))
        }
    }

    unsafe fn periods_of(client: &IAudioClient3) -> Result<Periods, String> {
        unsafe {
            let (format, rate, default, min) = engine(client)?;
            CoTaskMemFree(Some(format as _));
            let current_ms = current_ms(client).unwrap_or(frames_to_ms(default, rate));
            Ok(Periods { default_ms: frames_to_ms(default, rate), min_ms: frames_to_ms(min, rate), current_ms })
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn periods() -> Result<Periods, String> {
        let d = default_device(eRender, eConsole)?;
        // SAFETY: odczyt okresów własnego klienta.
        unsafe { periods_of(&d.client) }
    }

    pub fn endpoints() -> Vec<Endpoint> {
        let Ok(e) = enumerator() else { return Vec::new() };
        let defaults: Vec<String> = TARGETS.iter().filter_map(|(f, r)| default_device(*f, *r).ok().map(|d| d.id)).collect();
        let mut out = Vec::new();
        for (flow, capture) in [(eRender, false), (eCapture, true)] {
            // SAFETY: wyliczenie aktywnych urządzeń i odczyt ich właściwości.
            unsafe {
                let Ok(list) = e.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else { continue };
                let n = list.GetCount().unwrap_or(0);
                for i in 0..n {
                    let Ok(dev) = list.Item(i) else { continue };
                    let (Ok(id), Ok(client)) = (id_of(&dev), client_of(&dev)) else { continue };
                    let Ok(periods) = periods_of(&client) else { continue };
                    out.push(Endpoint { name: name_of(&dev), capture, default: defaults.contains(&id), periods });
                }
            }
        }
        out
    }

    /// Otwiera i uruchamia cichy strumień z najkrótszym okresem na `d`.
    /// Najkrótszy okres, który silnik przyjmuje bez przeciążenia: najpierw
    /// najkrótszy, a gdy inicjalizacja się nie uda (np. AUDCLNT_E_CPUUSAGE_EXCEEDED -
    /// przetwarzanie nie mieści się w okresie), kolejne dozwolone wielokrotności
    /// kroku sterownika (dokumentacja IAudioClient3), aż do domyślnego.
    fn open(d: &mut Device) -> Result<(), String> {
        // SAFETY: format żyje do końca prób inicjalizacji; nowy klient na każdą próbę.
        unsafe {
            let format = d.client.GetMixFormat().map_err(|e| e.message())?;
            let rate = (*format).nSamplesPerSec;
            let (mut default, mut fundamental, mut min, mut max) = (0u32, 0u32, 0u32, 0u32);
            let periods = d.client.GetSharedModeEnginePeriod(format, &mut default, &mut fundamental, &mut min, &mut max);
            if periods.is_err() || min >= default || fundamental == 0 {
                CoTaskMemFree(Some(format as _));
                return Err("no shorter period".into());
            }
            let mut period = min;
            let mut last = String::new();
            while period < default {
                let client = if period == min { d.client.clone() } else { client_of(&d.dev)? };
                match client.InitializeSharedAudioStream(0, period, format, None) {
                    Ok(()) => {
                        CoTaskMemFree(Some(format as _));
                        // Strumień nie dostaje żadnych próbek - silnik odtwarza (nagrywa) ciszę.
                        client.Start().map_err(|e| e.message())?;
                        d.client = client;
                        d.period_ms = frames_to_ms(period, rate);
                        return Ok(());
                    }
                    Err(e) => last = e.message(),
                }
                period += fundamental;
            }
            CoTaskMemFree(Some(format as _));
            Err(last)
        }
    }

    /// Pomiar opóźnienia „w obie strony” (metoda z dokumentacji Microsoftu):
    /// krótki impuls na domyślnym wyjściu, nagrywanie domyślnym mikrofonem i czas
    /// od chwili, w której impuls trafił do kolejki odtwarzania, do jego
    /// usłyszenia. Obejmuje silnik dźwięku, bufory obu urządzeń i drogę
    /// głośnik → mikrofon. Wymaga formatu float (typowy format miksera).
    pub fn round_trip() -> Result<f32, String> {
        use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
        const SHARED: AUDCLNT_SHAREMODE = AUDCLNT_SHAREMODE_SHARED;
        let qpc = || {
            let mut v = 0i64;
            // SAFETY: odczyt licznika do własnej zmiennej.
            let _ = unsafe { QueryPerformanceCounter(&mut v) };
            v
        };
        let mut freq = 0i64;
        // SAFETY: jw.
        let _ = unsafe { QueryPerformanceFrequency(&mut freq) };
        let out = default_device(eRender, eConsole)?;
        let mic = default_device(eCapture, eConsole)?;
        // SAFETY: wywołania WASAPI na własnych klientach; bufory urządzeń
        // używane tylko między GetBuffer i ReleaseBuffer w podanych rozmiarach.
        unsafe {
            let rf = out.client.GetMixFormat().map_err(|e| e.message())?;
            let cf = mic.client.GetMixFormat().map_err(|e| e.message())?;
            let (r_rate, r_ch, r_bits) = ((*rf).nSamplesPerSec, (*rf).nChannels as usize, (*rf).wBitsPerSample);
            let (c_rate, c_ch, c_bits) = ((*cf).nSamplesPerSec, (*cf).nChannels as usize, (*cf).wBitsPerSample);
            let init = |c: &IAudioClient3, f: *mut WAVEFORMATEX| c.Initialize(SHARED, 0, 1_000_000, 0, f, None);
            let r = init(&out.client, rf).and_then(|_| init(&mic.client, cf));
            CoTaskMemFree(Some(rf as _));
            CoTaskMemFree(Some(cf as _));
            r.map_err(|e| e.message())?;
            if r_bits != 32 || c_bits != 32 {
                return Err(crate::i18n::tr("format dźwięku inny niż 32-bit float", "audio format other than 32-bit float").to_owned());
            }
            let render: IAudioRenderClient = out.client.GetService().map_err(|e| e.message())?;
            let capture: IAudioCaptureClient = mic.client.GetService().map_err(|e| e.message())?;
            let r_buf = out.client.GetBufferSize().map_err(|e| e.message())?;
            mic.client.Start().map_err(|e| e.message())?;
            out.client.Start().map_err(|e| e.message())?;
            let start = qpc();
            let secs = |t: i64| (t - start) as f64 / freq as f64;
            // Impuls po 0,5 s ciszy: 2 ms o połowie pełnej amplitudy.
            let burst_at = r_rate as u64 / 2;
            let burst_len = (r_rate / 500) as u64;
            let mut written = 0u64;
            let mut sent_at: Option<f64> = None;
            let mut heard_at: Option<f64> = None;
            let mut noise = 0.0f32;
            let mut seen = 0u64;
            while secs(qpc()) < 2.0 && heard_at.is_none() {
                // Odtwarzanie: dopisujemy, ile się mieści.
                let padding = out.client.GetCurrentPadding().map_err(|e| e.message())?;
                let free = r_buf - padding;
                if free > 0 && written < burst_at + r_rate as u64 {
                    let p = render.GetBuffer(free).map_err(|e| e.message())? as *mut f32;
                    let samples = std::slice::from_raw_parts_mut(p, free as usize * r_ch);
                    for f in 0..free as u64 {
                        let i = written + f;
                        let v = if i >= burst_at && i < burst_at + burst_len { 0.5 } else { 0.0 };
                        for c in 0..r_ch {
                            samples[f as usize * r_ch + c] = v;
                        }
                    }
                    if written <= burst_at && burst_at < written + free as u64 {
                        // Impuls wchodzi do kolejki za `padding` ramkami już w niej.
                        sent_at = Some(secs(qpc()) + (padding as u64 + burst_at - written) as f64 / r_rate as f64);
                    }
                    render.ReleaseBuffer(free, 0).map_err(|e| e.message())?;
                    written += free as u64;
                }
                // Nagrywanie: pakiety z czasem pierwszej ramki (100 ns, licznik QPC).
                loop {
                    let mut data: *mut u8 = std::ptr::null_mut();
                    let (mut frames, mut flags, mut pos, mut qpos) = (0u32, 0u32, 0u64, 0u64);
                    if capture.GetBuffer(&mut data, &mut frames, &mut flags, Some(&mut pos), Some(&mut qpos)).is_err() || frames == 0 {
                        break;
                    }
                    let samples = std::slice::from_raw_parts(data as *const f32, frames as usize * c_ch);
                    let packet = (qpos as f64 / 1e7) - (start as f64 / freq as f64);
                    for f in 0..frames as usize {
                        let v = (0..c_ch).map(|c| samples[f * c_ch + c].abs()).fold(0.0f32, f32::max);
                        let t = packet + f as f64 / c_rate as f64;
                        // Tło przed impulsem, potem pierwsza próbka wyraźnie ponad nim.
                        if sent_at.is_none_or(|s| t < s) {
                            noise = noise.max(v);
                            seen += 1;
                        } else if heard_at.is_none() && seen > 0 && v > (noise * 4.0).max(0.02) {
                            heard_at = Some(t);
                        }
                    }
                    let _ = capture.ReleaseBuffer(frames);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = out.client.Stop();
            let _ = mic.client.Stop();
            match (sent_at, heard_at) {
                (Some(s), Some(h)) if h > s => Ok(((h - s) * 1000.0) as f32),
                _ => Err(crate::i18n::tr(
                    "mikrofon nie usłyszał impulsu - domyślne wyjście musi grać przez głośnik, który mikrofon słyszy (przy słuchawkach albo wyjściu, do którego nic nie jest podłączone, pomiar nie działa); sprawdź domyślne wyjście w Ustawieniach dźwięku",
                    "the microphone did not hear the click - the default output must play through a speaker the microphone can hear (it does not work with headphones or an output with nothing connected); check the default output in Sound settings",
                )
                .to_owned()),
            }
        }
    }

    /// Czy trzymany strumień nadal działa w swoim okresie.
    fn healthy(d: &Device) -> bool {
        // SAFETY: odczyt stanu własnego klienta.
        unsafe { current_ms(&d.client).is_ok_and(|c| (c - d.period_ms).abs() < 0.05) }
    }

    fn close(d: Device) {
        // SAFETY: zatrzymanie własnego strumienia przed zwolnieniem.
        unsafe {
            let _ = d.client.Stop();
        }
    }

    /// Pętla wątku: trzyma strumienie, dopóki `stop` nie jest ustawione. Co
    /// sekundę sprawdza, czy domyślne urządzenia się nie zmieniły i czy silnik
    /// pracuje w najkrótszym okresie; w razie potrzeby otwiera strumień od
    /// nowa (po błędzie najwyżej co 5 s).
    pub fn hold(stop: &AtomicBool) {
        com();
        let mut held: [Option<Device>; 3] = [None, None, None];
        let mut retry_at = [Instant::now(); 3];
        while !stop.load(Ordering::Relaxed) {
            for (i, (flow, role)) in TARGETS.iter().enumerate() {
                let want = default_device(*flow, *role).ok();
                // To samo urządzenie trzymane już dla wcześniejszej roli - pomijamy.
                let duplicate = want.as_ref().is_some_and(|w| held[..i].iter().flatten().any(|h| h.id == w.id));
                let ok = held[i].as_ref().is_some_and(|h| want.as_ref().is_some_and(|w| w.id == h.id) && healthy(h));
                if ok {
                    continue;
                }
                if let Some(h) = held[i].take() {
                    close(h);
                }
                if duplicate || Instant::now() < retry_at[i] {
                    continue;
                }
                match want {
                    Some(mut d) => match open(&mut d) {
                        Ok(()) => held[i] = Some(d),
                        Err(_) => retry_at[i] = Instant::now() + Duration::from_secs(5),
                    },
                    None => retry_at[i] = Instant::now() + Duration::from_secs(5),
                }
            }
            // Zmiana urządzenia zauważana w ok. sekundę; pytanie systemu o
            // domyślne urządzenia kosztuje, a zmienia się je rzadko.
            // Wyłączenie blokady budzi wątek od razu (`unpark`).
            if !stop.load(Ordering::Relaxed) {
                std::thread::park_timeout(Duration::from_secs(1));
            }
        }
        for h in held.into_iter().flatten() {
            close(h);
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use super::{Endpoint, Periods};
    use std::sync::atomic::AtomicBool;

    pub fn periods() -> Result<Periods, String> {
        Err("Windows".into())
    }

    pub fn endpoints() -> Vec<Endpoint> {
        Vec::new()
    }

    pub fn round_trip() -> Result<f32, String> {
        Err("Windows".into())
    }

    pub fn hold(_stop: &AtomicBool) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn period_math_and_text() {
        // 480 próbek przy 48 kHz to domyślne 10 ms, 128 próbek - 2,67 ms.
        assert_eq!(ms_text(frames_to_ms(480, 48_000)), "10");
        assert_eq!(ms_text(frames_to_ms(128, 48_000)), "2.67");
        assert_eq!(ms_text(frames_to_ms(336, 48_000)), "7");
        assert_eq!(frames_to_ms(128, 0), 0.0);
        let p = Periods { default_ms: 10.0, min_ms: 2.6667, current_ms: 10.0 };
        assert!(p.shortens() && !p.at_min());
        assert!(Periods { current_ms: 2.6667, ..p }.at_min());
        // Sterownik bez krótszego okresu (np. dźwięk przez HDMI).
        assert!(!Periods { default_ms: 10.0, min_ms: 10.0, current_ms: 10.0 }.shortens());
    }

    /// Pomiar głośnik → mikrofon: `cargo test audio_round_trip_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn audio_round_trip_live() {
        eprintln!("round trip: {:?}", round_trip());
    }

    /// Okresy silnika na tym komputerze, potem włączenie i wyłączenie
    /// blokady w tym procesie: `cargo test audio_latency_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn audio_latency_live() {
        for e in endpoints() {
            eprintln!("{} [domyślne: {}]", endpoint_text(&e), e.default);
        }
        eprintln!("na baterii: {}", on_battery());
        let before = periods().unwrap();
        eprintln!("before: {before:?}");
        start();
        let until = Instant::now() + Duration::from_secs(3);
        let mut during = periods().unwrap();
        while !during.at_min() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
            during = periods().unwrap();
        }
        eprintln!("locked: {during:?}");
        stop();
        std::thread::sleep(Duration::from_millis(300));
        let after = periods().unwrap();
        eprintln!("after: {after:?}");
        if before.shortens() {
            assert!(during.at_min(), "engine did not switch to the shortest period");
        }
    }
}
