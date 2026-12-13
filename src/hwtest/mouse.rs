//! Test myszy: jak często naprawdę przychodzą jej raporty.
//!
//! Windows podaje surowe raporty (Raw Input, `WM_INPUT`) także wtedy, gdy
//! okno nie jest na wierzchu. Każdy dostaje znacznik czasu w osobnym wątku o
//! wysokim priorytecie. Liczą się tylko odstępy w trakcie szybkiego ruchu -
//! nieruchoma albo wolna mysz sama wysyła rzadziej.

/// Częstotliwości, które oferują myszy (Hz).
const NOMINAL: [f32; 7] = [125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0];
/// Odstęp dłuższy niż tyle (ms) to zatrzymanie ręki.
const STOP_MS: f64 = 30.0;
/// Najmniejszy ruch w raporcie, przy którym mysz na pewno ma co wysyłać.
const FAST: i32 = 2;
/// Najmniej odstępów, z których warto coś wnioskować.
const MIN: usize = 200;

#[derive(Clone, Copy, Debug)]
pub struct Report {
    /// Chwila odebrania (ms).
    pub at: f64,
    pub dx: i32,
    pub dy: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// Raporty na sekundę w trakcie ruchu.
    pub rate: f32,
    /// Najbliższa częstotliwość, którą ma w ustawieniach mysz.
    pub nominal: f32,
    /// Brakujące raporty (%).
    pub missed: f32,
    pub p99_ms: f32,
    pub max_ms: f32,
    pub reports: usize,
}

/// Wynik z raportów jednej myszy; `None`, gdy ruchu było za mało.
pub fn analyse(reports: &[Report]) -> Option<Outcome> {
    let fast = |r: &Report| r.dx.abs() + r.dy.abs() >= FAST;
    let mut gaps: Vec<f64> =
        reports.windows(2).filter(|w| fast(&w[0]) && fast(&w[1])).map(|w| w[1].at - w[0].at).filter(|g| *g >= 0.0 && *g < STOP_MS).collect();
    if gaps.len() < MIN {
        return None;
    }
    gaps.sort_by(f64::total_cmp);
    // Raporty bywają odbierane parami (0 ms i 2 ms), więc tempo liczy się
    // ze średniej, po odrzuceniu najdłuższych 2 % odstępów.
    let core = &gaps[..gaps.len() * 98 / 100];
    let mean = core.iter().sum::<f64>() / core.len() as f64;
    if mean <= 0.0 {
        return None;
    }
    let measured = (1000.0 / mean) as f32;
    let nominal = NOMINAL.into_iter().min_by(|a, b| (a / measured).ln().abs().total_cmp(&(b / measured).ln().abs()))?;
    let total: f64 = gaps.iter().sum();
    let expected = total * nominal as f64 / 1000.0;
    Some(Outcome {
        rate: (gaps.len() as f64 * 1000.0 / total) as f32,
        nominal,
        missed: ((1.0 - gaps.len() as f64 / expected) * 100.0).clamp(0.0, 100.0) as f32,
        p99_ms: gaps[(gaps.len() - 1) * 99 / 100] as f32,
        max_ms: gaps[gaps.len() - 1] as f32,
        reports: gaps.len(),
    })
}

/// Zbiera raporty przez `secs` sekund; `progress` dostaje ich liczbę.
/// Zwraca raporty myszy, która ruszała się najwięcej.
#[cfg(windows)]
pub fn record(secs: f32, stop: &std::sync::atomic::AtomicBool, progress: impl Fn(f32, usize)) -> Result<Vec<Report>, String> {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::atomic::Ordering::Relaxed;
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, HWND_MESSAGE, MSG, PM_REMOVE, QS_ALLINPUT, WINDOW_EX_STYLE,
        WINDOW_STYLE, WM_INPUT,
    };

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct RawDevice {
        page: u16,
        usage: u16,
        flags: u32,
        target: isize,
    }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterRawInputDevices(devices: *const RawDevice, count: u32, size: u32) -> i32;
        fn GetRegisteredRawInputDevices(devices: *mut RawDevice, count: *mut u32, size: u32) -> u32;
        fn GetRawInputData(input: isize, command: u32, data: *mut c_void, size: *mut u32, header: u32) -> u32;
    }
    const DEVICE: u32 = size_of::<RawDevice>() as u32;
    const INPUTSINK: u32 = 0x100;
    const RID_INPUT: u32 = 0x1000_0003;

    let failed = || crate::i18n::tr("Windows nie pozwolił odczytać raportów myszy", "Windows did not allow reading the mouse reports").to_owned();
    // SAFETY: okno tylko na wiadomości, niszczone na końcu funkcji w tym samym wątku.
    let window = unsafe {
        CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)
    }
    .map_err(|e| format!("{}: {e}", failed()))?;
    // Rejestracja jest wspólna dla całego programu - poprzednia wraca po teście.
    let mut before = [RawDevice::default(); 16];
    let mut count = before.len() as u32;
    // SAFETY: bufor na 16 wpisów z podanym rozmiarem.
    let known = unsafe { GetRegisteredRawInputDevices(before.as_mut_ptr(), &mut count, DEVICE) };
    let known = if known == u32::MAX { 0 } else { known as usize };
    let mouse = RawDevice { page: 1, usage: 2, flags: INPUTSINK, target: window.0 as isize };
    // SAFETY: jeden wpis z podanym rozmiarem.
    if unsafe { RegisterRawInputDevices(&mouse, 1, DEVICE) } == 0 {
        // SAFETY: okno utworzone wyżej.
        unsafe { let _ = DestroyWindow(window); }
        return Err(failed());
    }
    // SAFETY: priorytet bieżącego wątku.
    unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST); }

    let mut found: HashMap<usize, Vec<Report>> = HashMap::new();
    let started = std::time::Instant::now();
    let mut shown = std::time::Instant::now();
    let mut total = 0usize;
    while !stop.load(Relaxed) && started.elapsed().as_secs_f32() < secs {
        // SAFETY: czekanie na wiadomości tego wątku, najwyżej 50 ms.
        unsafe { MsgWaitForMultipleObjects(None, false, 50, QS_ALLINPUT) };
        let mut msg = MSG::default();
        // SAFETY: odbiór wiadomości do zmiennej lokalnej.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_INPUT {
                let at = started.elapsed().as_secs_f64() * 1000.0;
                // RAWINPUT dla myszy: nagłówek 24 bajty + 24 bajty danych.
                let mut raw = [0u64; 8];
                let mut size = size_of_val(&raw) as u32;
                // SAFETY: bufor 64 bajty; uchwyt z wiadomości WM_INPUT.
                let n = unsafe { GetRawInputData(msg.lParam.0, RID_INPUT, raw.as_mut_ptr().cast(), &mut size, 24) };
                // SAFETY: odczyt bajtów tego samego bufora.
                let b = unsafe { std::slice::from_raw_parts(raw.as_ptr().cast::<u8>(), 64) };
                let int = |o: usize| i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
                let relative = b[24] & 1 == 0;
                if n != u32::MAX && n >= 48 && int(0) == 0 && relative {
                    let (dx, dy) = (int(36), int(40));
                    if dx != 0 || dy != 0 {
                        found.entry(raw[1] as usize).or_default().push(Report { at, dx, dy });
                        total += 1;
                    }
                }
            }
            // SAFETY: domyślna obsługa zwalnia dane WM_INPUT.
            unsafe { DispatchMessageW(&msg) };
        }
        if shown.elapsed().as_millis() >= 100 {
            shown = std::time::Instant::now();
            progress(started.elapsed().as_secs_f32(), total);
        }
    }
    let removed = RawDevice { page: 1, usage: 2, flags: 1, target: 0 };
    // SAFETY: odwołanie własnej rejestracji, przywrócenie poprzedniej, zamknięcie okna.
    unsafe {
        RegisterRawInputDevices(&removed, 1, DEVICE);
        for d in before[..known].iter().filter(|d| d.page == 1 && d.usage == 2) {
            RegisterRawInputDevices(d, 1, DEVICE);
        }
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
        let _ = DestroyWindow(window);
    }
    Ok(found.into_values().max_by_key(Vec::len).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moving(period: f64, n: usize, skip: impl Fn(usize) -> bool) -> Vec<Report> {
        (0..n).filter(|i| !skip(*i)).map(|i| Report { at: i as f64 * period, dx: 5, dy: -3 }).collect()
    }

    #[test]
    fn rates() {
        let o = analyse(&moving(1.0, 5000, |_| false)).unwrap();
        assert!((o.rate - 1000.0).abs() < 1.0 && o.nominal == 1000.0 && o.missed < 0.1);
        let o = analyse(&moving(8.0, 1000, |_| false)).unwrap();
        assert_eq!((o.nominal, o.p99_ms), (125.0, 8.0));
        // Co dziesiąty raport ginie.
        let o = analyse(&moving(1.0, 5000, |i| i % 10 == 9)).unwrap();
        assert_eq!(o.nominal, 1000.0);
        assert!((o.missed - 10.0).abs() < 0.5 && (o.max_ms - 2.0).abs() < 0.001, "{o:?}");
        // Odbiór parami nie zmienia tempa.
        let pairs: Vec<Report> = (0..4000).map(|i| Report { at: (i / 2 * 2) as f64 * 0.125, dx: 9, dy: 0 }).collect();
        assert_eq!(analyse(&pairs).unwrap().nominal, 8000.0);
    }

    #[test]
    fn slow_movement_is_not_counted() {
        // Wolny ruch po jednym kroku i przerwy ręki: za mało danych.
        let slow: Vec<Report> = (0..5000).map(|i| Report { at: i as f64 * 3.0, dx: 1, dy: 0 }).collect();
        assert_eq!(analyse(&slow), None);
        assert_eq!(analyse(&[]), None);
        // Przerwy po 100 ms nie obniżają wyniku.
        let mut r = moving(1.0, 1000, |_| false);
        r.extend(moving(1.0, 1000, |_| false).into_iter().map(|v| Report { at: v.at + 1100.0, ..v }));
        let o = analyse(&r).unwrap();
        assert!(o.missed < 0.1 && o.max_ms < 2.0);
    }
}
