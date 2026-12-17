//! Dodatkowe ślady do wyjaśniania zacięć (zebrane w trakcie pomiaru FPS):
//!
//! - spowolnienie karty graficznej (NVML: hamulec zasilania, spowolnienie
//!   sprzętowe, temperatura) - odczyt co pół sekundy,
//! - zmiana drogi klatki na ekran (flip niezależny <-> kompozycja pulpitu),
//! - start procesów i zadań Harmonogramu zadań, biblioteki DLL wczytane do
//!   gry, spóźnienia kompozytora pulpitu (DWM),
//! - odczyty myszy przez Windows (mysz 4-8 kHz), otwarcia urządzeń HID
//!   (skanowanie kontrolerów, np. Steam Input),
//! - znaczniki etapów klatki z gier z NVIDIA Reflex.
//!
//! Czasy w taktach licznika wydajności (QPC), jak w reszcie pomiaru.

use std::collections::HashMap;

use crate::stutter::push_recent;

/// Powód spowolnienia karty graficznej odczytany z NVML.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuSlow {
    /// Hamulec zasilania: zasilacz albo złącze zgłosiło przeciążenie.
    PowerBrake,
    /// Spowolnienie sprzętowe (temperatura albo zasilanie poza normą).
    Hardware,
    /// Limit temperatury karty albo pamięci.
    Thermal,
}

impl GpuSlow {
    /// Klucz zapisywany w przyczynie zacięcia (bez tłumaczenia).
    pub fn key(self) -> &'static str {
        match self {
            GpuSlow::PowerBrake => "power-brake",
            GpuSlow::Hardware => "hw-slowdown",
            GpuSlow::Thermal => "thermal",
        }
    }
}

/// Bity `nvmlDeviceGetCurrentClocksEventReasons` (nvml.h): SW thermal 0x20,
/// HW thermal 0x40, HW power brake 0x80, HW slowdown 0x08. Limit mocy (0x04),
/// bezczynność i ustawienia aplikacji to zwykła praca karty - pomijane.
pub fn gpu_slow(reasons: u64) -> Option<GpuSlow> {
    if reasons & 0x80 != 0 {
        Some(GpuSlow::PowerBrake)
    } else if reasons & (0x20 | 0x40) != 0 {
        Some(GpuSlow::Thermal)
    } else if reasons & 0x08 != 0 {
        Some(GpuSlow::Hardware)
    } else {
        None
    }
}

/// Etap klatki gry z NVIDIA Reflex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Logika gry (symulacja).
    Simulation,
    /// Przygotowanie i wysłanie renderowania.
    Render,
    /// Wywołanie Present (sterownik i system).
    Present,
}

impl Stage {
    pub fn key(self) -> &'static str {
        match self {
            Stage::Simulation => "simulation",
            Stage::Render => "render",
            Stage::Present => "present",
        }
    }
}

/// Znaczniki PCL: początek i koniec symulacji (0, 1), wysyłania renderowania
/// (2, 3) i Present (4, 5).
fn stage_of(marker: u64) -> Option<(Stage, bool)> {
    Some(match marker {
        0 => (Stage::Simulation, true),
        1 => (Stage::Simulation, false),
        2 => (Stage::Render, true),
        3 => (Stage::Render, false),
        4 => (Stage::Present, true),
        5 => (Stage::Present, false),
        _ => return None,
    })
}

const CAP: usize = 200_000;
/// Odczytów myszy jest do 8000 na sekundę.
const MOUSE_CAP: usize = 2_000_000;

#[derive(Default)]
pub struct More {
    /// Spowolnienie karty: od, do, powód (odcinki odczytów NVML).
    gpu_slow: Vec<(i64, i64, GpuSlow)>,
    /// Ostatni sposób pokazania klatki każdego procesu (true - flip niezależny).
    flip_last: HashMap<u32, bool>,
    /// Zmiana sposobu pokazania klatek: chwila, proces, czy teraz niezależny.
    flips: Vec<(i64, u32, bool)>,
    /// Start procesu: chwila, nowy proces, nazwa pliku.
    started: Vec<(i64, u32, String)>,
    /// Zadania Harmonogramu zadań: proces zadania -> nazwa zadania.
    tasks: HashMap<u32, String>,
    /// Biblioteki wczytane do procesów: chwila, proces, nazwa pliku.
    dlls: Vec<(i64, u32, String)>,
    /// Spóźnienia kompozytora pulpitu (DWM) - chwile.
    dwm: Vec<i64>,
    /// Odczyty myszy przez Windows.
    mouse: Vec<i64>,
    /// Otwarcia urządzeń HID: chwila, proces.
    hid: Vec<(i64, u32)>,
    /// Etapy klatek z Reflex: od, do, proces, etap.
    stages: Vec<(i64, i64, u32, Stage)>,
    /// Otwarte etapy (proces, etap) -> początek.
    stage_open: HashMap<(u32, u8), i64>,
}

/// Nazwa pliku z pełnej ścieżki.
pub fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_owned()
}

/// Pierwszy napis UTF-16 zaczynający się od `\Device\` albo litery dysku w
/// danych zdarzenia (nazwa pliku procesu) - pola przed nim mają różny układ
/// zależnie od wersji zdarzenia.
pub fn image_path(data: &[u8]) -> Option<String> {
    let units: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let device: Vec<u16> = "\\Device\\".encode_utf16().collect();
    for shift in 0..2usize {
        // Napis może zaczynać się na nieparzystym bajcie.
        let units: Vec<u16> = if shift == 0 {
            units.clone()
        } else {
            data.get(1..).unwrap_or(&[]).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
        };
        if let Some(at) = units.windows(device.len()).position(|w| w.iter().zip(&device).all(|(a, b)| a.eq_ignore_ascii_case_u16(*b))) {
            let end = units[at..].iter().position(|&u| u == 0).map_or(units.len(), |e| at + e);
            return Some(String::from_utf16_lossy(&units[at..end]));
        }
    }
    None
}

trait EqU16 {
    fn eq_ignore_ascii_case_u16(&self, other: u16) -> bool;
}

impl EqU16 for u16 {
    fn eq_ignore_ascii_case_u16(&self, other: u16) -> bool {
        let lower = |u: u16| if (b'A' as u16..=b'Z' as u16).contains(&u) { u + 32 } else { u };
        lower(*self) == lower(other)
    }
}

/// Napisy UTF-16 zakończone zerem po kolei od początku danych, potem liczba
/// u32 (zdarzenie 129 Harmonogramu zadań: nazwa zadania, ścieżka, proces).
pub fn task_started(data: &[u8]) -> Option<(String, u32)> {
    let mut at = 0usize;
    let mut texts = Vec::new();
    for _ in 0..2 {
        let units: Vec<u16> = data.get(at..)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
        at += units.len() * 2 + 2;
        texts.push(String::from_utf16_lossy(&units));
    }
    let pid = u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?);
    let name = texts.into_iter().next().filter(|t| !t.is_empty())?;
    Some((name, pid))
}

/// Czy ścieżka otwieranego pliku to urządzenie HID (pad, mysz, klawiatura).
pub fn is_hid_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.contains("hid#") || p.contains("{4d1e55b2-f16f-11cf-88cb-001111000030}")
}

impl More {
    pub fn gpu_sample(&mut self, from: i64, to: i64, slow: Option<GpuSlow>) {
        let Some(slow) = slow else { return };
        if let Some(last) = self.gpu_slow.last_mut() {
            if last.2 == slow && last.1 >= from {
                last.1 = to;
                return;
            }
        }
        push_recent(&mut self.gpu_slow, (from, to, slow), CAP);
    }

    /// Klatka procesu `pid` weszła na ekran bezpośrednio (`independent`) albo
    /// przez kompozycję pulpitu.
    pub fn flip(&mut self, at: i64, pid: u32, independent: bool) {
        if let Some(prev) = self.flip_last.insert(pid, independent) {
            if prev != independent {
                push_recent(&mut self.flips, (at, pid, independent), CAP);
            }
        }
    }

    pub fn process_started(&mut self, at: i64, pid: u32, name: String) {
        push_recent(&mut self.started, (at, pid, name), CAP);
    }

    pub fn task(&mut self, pid: u32, name: String) {
        if self.tasks.len() < 10_000 {
            self.tasks.insert(pid, name);
        }
    }

    pub fn dll(&mut self, at: i64, pid: u32, name: String) {
        push_recent(&mut self.dlls, (at, pid, name), CAP);
    }

    pub fn dwm_late(&mut self, at: i64) {
        push_recent(&mut self.dwm, at, CAP);
    }

    pub fn mouse_read(&mut self, at: i64) {
        push_recent(&mut self.mouse, at, MOUSE_CAP);
    }

    pub fn hid_opened(&mut self, at: i64, pid: u32) {
        push_recent(&mut self.hid, (at, pid), CAP);
    }

    /// Znacznik Reflex `marker` klatki procesu `pid`.
    pub fn marker(&mut self, pid: u32, marker: u64, at: i64) {
        let Some((stage, start)) = stage_of(marker) else { return };
        let key = (pid, stage as u8);
        if start {
            if self.stage_open.len() < 1000 {
                self.stage_open.insert(key, at);
            }
        } else if let Some(from) = self.stage_open.remove(&key) {
            if at > from {
                push_recent(&mut self.stages, (from, at, pid, stage), MOUSE_CAP);
            }
        }
    }

    /// Powód spowolnienia karty w oknie `start..=end`.
    pub fn gpu_slowed(&self, start: i64, end: i64) -> Option<GpuSlow> {
        // Hamulec zasilania jest najważniejszy, potem temperatura.
        let mut found: Vec<GpuSlow> = self.gpu_slow.iter().filter(|(a, b, _)| *a <= end && start <= *b).map(|s| s.2).collect();
        found.sort_by_key(|s| match s {
            GpuSlow::PowerBrake => 0,
            GpuSlow::Thermal => 1,
            GpuSlow::Hardware => 2,
        });
        found.first().copied()
    }

    /// Klatki gry `pid` zmieniły drogę na ekran w oknie (z zapasem `near`):
    /// `Some(true)` - wróciły na flip niezależny, `Some(false)` - zeszły z niego.
    pub fn flip_changed(&self, pid: u32, start: i64, end: i64, near: i64) -> Option<bool> {
        self.flips.iter().find(|(t, p, _)| *p == pid && *t >= start - near && *t <= end + near).map(|f| f.2)
    }

    /// Nazwa procesu `pid`, jeśli uruchomił się od `from` do `to`; z nazwą
    /// zadania, gdy uruchomił go Harmonogram zadań.
    pub fn started_name(&self, pid: u32, from: i64, to: i64) -> Option<String> {
        let (_, _, name) = self.started.iter().find(|(t, p, _)| *p == pid && *t >= from && *t <= to)?;
        Some(match self.tasks.get(&pid) {
            Some(task) => format!("{name} ({task})"),
            None => name.clone(),
        })
    }

    /// Biblioteka wczytana do gry `pid` w oknie.
    pub fn dll_in(&self, pid: u32, start: i64, end: i64) -> Option<String> {
        self.dlls.iter().find(|(t, p, _)| *p == pid && *t >= start && *t <= end).map(|d| d.2.clone())
    }

    pub fn dwm_in(&self, start: i64, end: i64) -> bool {
        self.dwm.iter().any(|t| *t >= start && *t <= end)
    }

    /// Odczyty myszy na sekundę w oknie.
    pub fn mouse_rate(&self, start: i64, end: i64, ticks_per_ms: f64) -> f32 {
        let span_ms = (end - start) as f64 / ticks_per_ms.max(1e-9);
        if span_ms <= 0.0 {
            return 0.0;
        }
        let from = self.mouse.partition_point(|t| *t < start);
        let count = self.mouse[from..].iter().take_while(|t| **t <= end).count();
        (count as f64 * 1000.0 / span_ms) as f32
    }

    /// Proces, który w oknie otworzył co najmniej `min` urządzeń HID.
    pub fn hid_scan(&self, start: i64, end: i64, min: usize) -> Option<u32> {
        let mut by: HashMap<u32, usize> = HashMap::new();
        for (t, p) in &self.hid {
            if *t >= start && *t <= end {
                *by.entry(*p).or_default() += 1;
            }
        }
        by.into_iter().filter(|(_, n)| *n >= min).max_by_key(|(p, n)| (*n, *p)).map(|(p, _)| p)
    }

    /// Etap klatki gry `pid`, który zajął co najmniej połowę okna.
    pub fn stage_in(&self, pid: u32, start: i64, end: i64) -> Option<Stage> {
        let span = end - start;
        if span <= 0 {
            return None;
        }
        let mut by: HashMap<u8, (Stage, i64)> = HashMap::new();
        for (a, b, p, s) in &self.stages {
            if *p != pid {
                continue;
            }
            let overlap = (*b).min(end) - (*a).max(start);
            if overlap > 0 {
                by.entry(*s as u8).or_insert((*s, 0)).1 += overlap;
            }
        }
        by.into_values().filter(|(_, t)| t * 2 >= span).max_by_key(|(s, t)| (*t, *s as u8)).map(|(s, _)| s)
    }
}

/// Klatka dłuższa o pełne odświeżenia ekranu: przy V-Sync klatka spóźniona
/// o chwilę czeka na następne odświeżenie (17 ms staje się 33 ms). Gra szła
/// równo z odświeżaniem (`typical_ms` blisko okresu), a długa klatka to
/// prawie dokładnie wielokrotność okresu.
pub fn vsync_rounded(ms: f32, typical_ms: f32, period_ms: f32) -> bool {
    if period_ms <= 0.0 || (typical_ms - period_ms).abs() > period_ms * 0.05 {
        return false;
    }
    let k = (ms / period_ms).round();
    k >= 2.0 && (ms - k * period_ms).abs() <= (period_ms * 0.05).max(0.5)
}

/// Okres grubego zegara Windows (64 Hz).
pub const COARSE_TIMER_MS: f32 = 15.625;

/// Uśpienie wątku o długości bliskiej wielokrotności 15,6 ms: gra spała
/// (np. ogranicznik FPS), a Windows obudził ją z grubym zegarem.
pub fn coarse_sleep(ms: f32) -> bool {
    let k = (ms / COARSE_TIMER_MS).round();
    k >= 1.0 && (ms - k * COARSE_TIMER_MS).abs() <= 0.8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_reasons() {
        assert_eq!(gpu_slow(0x80 | 0x04), Some(GpuSlow::PowerBrake));
        assert_eq!(gpu_slow(0x40), Some(GpuSlow::Thermal));
        assert_eq!(gpu_slow(0x08), Some(GpuSlow::Hardware));
        assert_eq!(gpu_slow(0x04 | 0x01), None);
    }

    #[test]
    fn gpu_slow_spans_merge_and_match() {
        let mut m = More::default();
        m.gpu_sample(0, 10, Some(GpuSlow::Thermal));
        m.gpu_sample(10, 20, Some(GpuSlow::Thermal));
        m.gpu_sample(20, 30, None);
        m.gpu_sample(30, 40, Some(GpuSlow::PowerBrake));
        assert_eq!(m.gpu_slow.len(), 2);
        assert_eq!(m.gpu_slowed(15, 16), Some(GpuSlow::Thermal));
        assert_eq!(m.gpu_slowed(19, 35), Some(GpuSlow::PowerBrake));
        assert_eq!(m.gpu_slowed(21, 29), None);
    }

    #[test]
    fn flip_changes_only_on_switch() {
        let mut m = More::default();
        m.flip(10, 7, true);
        m.flip(20, 7, true);
        m.flip(30, 7, false);
        m.flip(40, 8, false);
        assert_eq!(m.flips, vec![(30, 7, false)]);
        assert_eq!(m.flip_changed(7, 25, 35, 0), Some(false));
        assert_eq!(m.flip_changed(7, 0, 20, 5), None);
        assert_eq!(m.flip_changed(8, 0, 100, 0), None);
    }

    #[test]
    fn started_programs_and_tasks() {
        let mut m = More::default();
        m.process_started(100, 50, "game.exe".into());
        m.process_started(110, 51, "MpCmdRun.exe".into());
        m.task(51, "\\Microsoft\\Windows\\Windows Defender\\Scheduled Scan".into());
        m.process_started(500, 52, "conhost.exe".into());
        assert_eq!(m.started_name(51, 0, 200).as_deref(), Some("MpCmdRun.exe (\\Microsoft\\Windows\\Windows Defender\\Scheduled Scan)"));
        assert_eq!(m.started_name(50, 0, 200).as_deref(), Some("game.exe"));
        assert_eq!(m.started_name(52, 0, 200), None);
    }

    #[test]
    fn image_names_from_event_data() {
        let mut data = vec![1u8, 0, 0, 0, 9, 9, 9];
        data.extend("\\Device\\HarddiskVolume3\\Windows\\System32\\conhost.exe".encode_utf16().flat_map(|u| u.to_le_bytes()));
        data.extend([0, 0, 5, 0]);
        let path = image_path(&data).unwrap();
        assert_eq!(file_name(&path), "conhost.exe");
        assert_eq!(image_path(&[1, 2, 3, 4]), None);
    }

    #[test]
    fn task_event_fields() {
        let mut data: Vec<u8> = "\\Task".encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect();
        data.extend("C:\\x.exe".encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()));
        data.extend(4242u32.to_le_bytes());
        assert_eq!(task_started(&data), Some(("\\Task".into(), 4242)));
    }

    #[test]
    fn hid_paths() {
        assert!(is_hid_path("\\??\\HID#VID_046D&PID_C539#7&1&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"));
        assert!(!is_hid_path("C:\\Games\\data.pak"));
        let mut m = More::default();
        for t in 0..6 {
            m.hid_opened(10 + t, 77);
        }
        m.hid_opened(12, 78);
        assert_eq!(m.hid_scan(0, 100, 5), Some(77));
        assert_eq!(m.hid_scan(0, 100, 7), None);
    }

    #[test]
    fn mouse_rate_per_second() {
        let mut m = More::default();
        // 1 takt = 1 µs: 100 odczytów w 10 ms = 10 000/s.
        for i in 0..100 {
            m.mouse_read(i * 100);
        }
        assert!((m.mouse_rate(0, 10_000, 1000.0) - 10_000.0).abs() < 200.0);
        assert_eq!(m.mouse_rate(20_000, 30_000, 1000.0), 0.0);
    }

    #[test]
    fn reflex_stage_taking_half_the_window() {
        let mut m = More::default();
        m.marker(5, 0, 0);
        m.marker(5, 1, 70);
        m.marker(5, 2, 70);
        m.marker(5, 3, 80);
        assert_eq!(m.stage_in(5, 0, 100), Some(Stage::Simulation));
        assert_eq!(m.stage_in(5, 60, 100), None);
        assert_eq!(m.stage_in(6, 0, 100), None);
    }

    #[test]
    fn vsync_and_timer_patterns() {
        let period = 1000.0 / 60.0;
        assert!(vsync_rounded(33.4, 16.7, period));
        assert!(!vsync_rounded(40.0, 16.7, period));
        assert!(!vsync_rounded(33.4, 8.0, period));
        assert!(coarse_sleep(15.4));
        assert!(coarse_sleep(31.0));
        assert!(!coarse_sleep(10.0));
    }
}

impl More {
    /// Liczba zebranych śladów każdego rodzaju (do testu na żywo).
    #[cfg(test)]
    pub fn counts(&self) -> String {
        format!(
            "gpu_slow {} flips {} started {} tasks {} dlls {} dwm {} mouse {} hid {} stages {}",
            self.gpu_slow.len(),
            self.flips.len(),
            self.started.len(),
            self.tasks.len(),
            self.dlls.len(),
            self.dwm.len(),
            self.mouse.len(),
            self.hid.len(),
            self.stages.len()
        )
    }

    #[cfg(test)]
    pub fn samples(&self) -> String {
        let started: Vec<&str> = self.started.iter().rev().take(5).map(|s| s.2.as_str()).collect();
        let dlls: Vec<&str> = self.dlls.iter().rev().take(5).map(|s| s.2.as_str()).collect();
        format!("started {started:?}\ndlls {dlls:?}\ntasks {:?}", self.tasks.values().take(5).collect::<Vec<_>>())
    }
}

/// Nowe źródła na żywo (administrator): `cargo test hitch_more_live --
/// --ignored --nocapture`; `TC_SECS` - czas zbierania (domyślnie 20 s).
#[cfg(all(test, windows))]
mod live {
    #[test]
    #[ignore]
    fn hitch_more_live() {
        let secs: u64 = std::env::var("TC_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(20);
        let trace = crate::fps::Trace::start().expect("trace");
        std::thread::sleep(std::time::Duration::from_secs(2));
        // Start procesu i wczytanie bibliotek przez niego.
        let _ = std::process::Command::new("cmd").args(["/c", "ver"]).output();
        std::thread::sleep(std::time::Duration::from_secs(secs));
        let c = trace.collector.lock().unwrap();
        eprintln!("period {} ms", c.context.period_ms);
        eprintln!("{}", c.context.more.counts());
        eprintln!("{}", c.context.more.samples());
    }

    /// Przyczyny zacięć w teście Tune Mark: `cargo test hitch_more_game_live
    /// -- --ignored --nocapture` (administrator, zainstalowany Tune Mark).
    #[test]
    #[ignore]
    fn hitch_more_game_live() {
        let trace = crate::fps::Trace::start().expect("trace");
        let stop = std::sync::atomic::AtomicBool::new(false);
        let ran = crate::tunemark::run_blocking(&stop, std::time::Duration::from_secs(300), || {});
        eprintln!("tunemark: {:?}", ran.map(|_| "done"));
        trace.flush();
        let c = trace.collector.lock().unwrap();
        let pid = c.counts().into_iter().max_by_key(|(_, n)| *n).map(|(p, _)| p).expect("frames");
        let hitches = c.hitch_count(pid);
        let causes = crate::fps::summarize(c.classified(pid, &mut Vec::new(), &|r| format!("{r:#x}")).into_iter());
        eprintln!("pid {pid} frames {} hitches {hitches}", c.frames(pid).len());
        for cc in causes {
            eprintln!("  {:>4}  {}", cc.count, crate::fps_ui::cause_name(&cc.cause));
        }
        eprintln!("{}", c.context.more.counts());
        eprintln!("modes {:?}", c.context.display.modes(pid));
    }
}
