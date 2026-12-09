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
        let _ = l.thread.join();
    }
}

/// Włącza (`on`) albo wyłącza krótszy okres i sprawdza odczytem okresu
/// silnika. Zapamiętuje wybór na kolejne uruchomienia.
pub fn set(on: bool) -> Result<(), String> {
    use crate::i18n::tr;
    if on {
        let p = periods()?;
        if !p.shortens() {
            return Err(tr(
                "sterownik dźwięku nie obsługuje krótszego okresu",
                "the audio driver does not support a shorter period",
            )
            .to_owned());
        }
        save(true)?;
        start();
        // Strumień otwiera się w ułamku sekundy - czekamy na potwierdzenie.
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            if periods().is_ok_and(|p| p.at_min()) {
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
pub fn periods() -> Result<Periods, String> {
    sys::periods()
}

#[cfg(windows)]
mod sys {
    use super::{frames_to_ms, Periods};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::{eConsole, eRender, IAudioClient3, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED};

    /// Klient dźwięku domyślnego wyjścia i jego identyfikator.
    struct Device {
        client: IAudioClient3,
        id: String,
    }

    fn com() {
        // SAFETY: inicjalizacja COM wątku; ponowne wywołanie albo inny tryb
        // wątku tylko zwraca kod, który można pominąć.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
    }

    fn device() -> Result<Device, String> {
        com();
        // SAFETY: zwykłe wywołania COM; wskaźnik identyfikatora zwalniany niżej.
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.message())?;
            let dev = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).map_err(|e| e.message())?;
            let raw = dev.GetId().map_err(|e| e.message())?;
            let id = raw.to_string().unwrap_or_default();
            CoTaskMemFree(Some(raw.0 as _));
            let client: IAudioClient3 = dev.Activate(CLSCTX_ALL, None).map_err(|e| e.message())?;
            Ok(Device { client, id })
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

    pub fn periods() -> Result<Periods, String> {
        let d = device()?;
        // SAFETY: format zwalniany od razu po odczycie.
        unsafe {
            let (format, rate, default, min) = engine(&d.client)?;
            CoTaskMemFree(Some(format as _));
            let current_ms = current_ms(&d.client).unwrap_or(frames_to_ms(default, rate));
            Ok(Periods { default_ms: frames_to_ms(default, rate), min_ms: frames_to_ms(min, rate), current_ms })
        }
    }

    /// Otwiera i uruchamia cichy strumień z najkrótszym okresem.
    fn open() -> Result<Device, String> {
        let d = device()?;
        // SAFETY: format żyje do końca inicjalizacji strumienia.
        unsafe {
            let (format, _, default, min) = engine(&d.client)?;
            if min >= default {
                CoTaskMemFree(Some(format as _));
                return Err("no shorter period".into());
            }
            let result = d.client.InitializeSharedAudioStream(0, min, format, None);
            CoTaskMemFree(Some(format as _));
            result.map_err(|e| e.message())?;
            // Strumień nie dostaje żadnych próbek - silnik odtwarza ciszę.
            d.client.Start().map_err(|e| e.message())?;
        }
        Ok(d)
    }

    /// Pętla wątku: trzyma strumień, dopóki `stop` nie jest ustawione.
    /// Co sekundę sprawdza, czy domyślne wyjście się nie zmieniło i czy
    /// silnik pracuje w najkrótszym okresie; w razie potrzeby otwiera
    /// strumień od nowa (po błędzie najwyżej co 5 s).
    pub fn hold(stop: &AtomicBool) {
        com();
        let mut held: Option<Device> = None;
        let mut retry_at = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            let healthy = held.as_ref().is_some_and(|d| {
                // SAFETY: odczyt stanu własnego klienta.
                let at_min = unsafe { engine(&d.client) }.ok().and_then(|(format, rate, _, min)| {
                    unsafe { CoTaskMemFree(Some(format as _)) };
                    // SAFETY: jw.
                    unsafe { current_ms(&d.client) }.ok().map(|c| (c - frames_to_ms(min, rate)).abs() < 0.05)
                });
                let same = device().is_ok_and(|now| now.id == d.id);
                same && at_min == Some(true)
            });
            if !healthy && Instant::now() >= retry_at {
                if let Some(d) = held.take() {
                    // SAFETY: zatrzymanie własnego strumienia.
                    unsafe {
                        let _ = d.client.Stop();
                    }
                }
                match open() {
                    Ok(d) => held = Some(d),
                    Err(_) => retry_at = Instant::now() + Duration::from_secs(5),
                }
            }
            for _ in 0..10 {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        if let Some(d) = held {
            // SAFETY: zatrzymanie własnego strumienia przed zwolnieniem.
            unsafe {
                let _ = d.client.Stop();
            }
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use super::Periods;
    use std::sync::atomic::AtomicBool;

    pub fn periods() -> Result<Periods, String> {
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

    /// Okresy silnika na tym komputerze, potem włączenie i wyłączenie
    /// blokady w tym procesie: `cargo test audio_latency_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn audio_latency_live() {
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
