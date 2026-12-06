//! Opóźnienie systemu w trakcie pomiaru FPS.
//!
//! Gry z NVIDIA Reflex (biblioteka PCL) wysyłają przez ETW znaczniki
//! etapów każdej klatki (dostawca „PCLStatsTraceLoggingProvider”). Gdy
//! dostawca jest włączony, wątek biblioteki w grze co 100-300 ms wysyła do
//! gry sygnał wejścia (zdarzenie `PCLStatsInput`), a gra oznacza klatkę,
//! która go przetworzyła (znacznik PC_LATENCY_PING). Z tego liczymy to samo
//! co NVIDIA FrameView jako PC Latency:
//!
//! - wejście → początek klatki (sygnał → początek symulacji klatki),
//! - początek klatki → Present (procesor i wysłanie do karty),
//! - Present → ekran (render na karcie, kolejka, kompozycja) - z chwili, gdy
//!   Windows wstawia klatkę na ekran (Win32k, stan tokenu „InFrame”).
//!
//! Czas skanowania matrycy monitora nie jest wliczany (jak w PC Latency).
//! W pełnym ekranie wyłącznym Windows nie wysyła stanu „InFrame” - wtedy
//! jest tylko część do Present.
//!
//! Dla każdej gry (także bez Reflex) liczymy też Present → ekran: od
//! wywołania Present (DXGI/D3D9) do wstawienia klatki na ekran. To dobra
//! miara kolejki klatek i kompozycji pulpitu - np. ustawienia Low Latency
//! albo limitu FPS zmieniają właśnie ją.

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};

/// Znaczniki klatki (typy znaczników NVIDIA Reflex / PCL).
pub const SIMULATION_START: u64 = 0;
pub const PRESENT_END: u64 = 5;
pub const PC_LATENCY_PING: u64 = 8;

/// Klatka czekająca na wyświetlenie dłużej niż tyle jest uznana za
/// niewyświetloną (zastąpioną nowszą albo bez śledzenia ekranu).
const DISPLAY_WAIT_MS: f64 = 250.0;
/// Najwięcej pamiętanych klatek i oczekujących zdarzeń na proces.
const KEEP: usize = 512;
/// Najwięcej próbek na proces (ok. 15 minut przy 5 sygnałach na sekundę).
const SAMPLES_MAX: usize = 5_000;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Frame {
    sim_start: Option<i64>,
    /// Chwila wysłania sygnału wejścia, który przetworzyła ta klatka.
    input: Option<i64>,
    present_end: Option<i64>,
}

/// Jedna próbka opóźnienia (ms).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub input_to_start: f32,
    pub start_to_present: f32,
    /// `None`: wyświetlenia nie dało się ustalić (np. pełny ekran wyłączny).
    pub present_to_display: Option<f32>,
}

#[derive(Default)]
struct Proc {
    /// Sygnały wejścia czekające na znacznik PC_LATENCY_PING (chwile, takty).
    inputs: VecDeque<i64>,
    frames: BTreeMap<u64, Frame>,
    /// Klatki po Present, czekające na wyświetlenie.
    waiting: VecDeque<(i64, u64)>,
    samples: Vec<Sample>,
    /// Początek klatki → ekran (każda klatka z wyświetleniem), ms.
    frames_to_display: Vec<f32>,
    /// Present (DXGI/D3D9) czekające na wyświetlenie - dla wszystkich gier.
    presents: VecDeque<i64>,
    present_to_display: Vec<f32>,
    /// Proces wysłał choć jeden znacznik PCL.
    reflex: bool,
}

/// Zbieranie znaczników; czasy w taktach licznika (QPC), `ms_per_tick`
/// zamienia je na milisekundy.
#[derive(Default)]
pub struct Tracker {
    procs: HashMap<u32, Proc>,
    ms_per_tick: f64,
}

impl Tracker {
    pub fn set_tick(&mut self, ms_per_tick: f64) {
        self.ms_per_tick = ms_per_tick;
    }

    fn ms(&self, from: i64, to: i64) -> f32 {
        ((to - from) as f64 * self.ms_per_tick).max(0.0) as f32
    }

    /// Sygnał wejścia wysłany przez bibliotekę PCL w grze.
    pub fn input(&mut self, pid: u32, at: i64) {
        let p = self.procs.entry(pid).or_default();
        p.inputs.push_back(at);
        while p.inputs.len() > 8 {
            p.inputs.pop_front();
        }
    }

    /// Znacznik etapu klatki `frame` z gry.
    pub fn marker(&mut self, pid: u32, frame: u64, kind: u64, at: i64) {
        let wait = (DISPLAY_WAIT_MS / self.ms_per_tick.max(1e-9)) as i64;
        let p = self.procs.entry(pid).or_default();
        p.reflex = true;
        match kind {
            SIMULATION_START => {
                p.frames.entry(frame).or_default().sim_start.get_or_insert(at);
            }
            PC_LATENCY_PING => {
                // Najnowszy sygnał wysłany przed przetworzeniem; bez zdarzenia
                // sygnału (starsza biblioteka) - chwila samego znacznika.
                let mut input = None;
                while p.inputs.front().is_some_and(|t| *t <= at) {
                    input = p.inputs.pop_front();
                }
                p.frames.entry(frame).or_default().input.get_or_insert(input.unwrap_or(at));
            }
            PRESENT_END => {
                let f = p.frames.entry(frame).or_default();
                if f.present_end.is_none() {
                    f.present_end = Some(at);
                    if f.sim_start.is_some() {
                        p.waiting.push_back((at, frame));
                    }
                }
            }
            _ => {}
        }
        while p.frames.len() > KEEP {
            p.frames.pop_first();
        }
        // Zbyt długo bez wyświetlenia (pełny ekran wyłączny bez śledzenia
        // ekranu, klatka zastąpiona): próbka bez części „Present → ekran”.
        let stale: Vec<u64> = p
            .waiting
            .iter()
            .take_while(|(t, _)| at - t > wait)
            .map(|(_, f)| *f)
            .collect();
        for _ in 0..stale.len() {
            p.waiting.pop_front();
        }
        for f in stale {
            self.finish(pid, f, None);
        }
    }

    /// Wywołanie Present (DXGI/D3D9) - dla „Present → ekran” każdej gry.
    pub fn present(&mut self, pid: u32, at: i64) {
        let p = self.procs.entry(pid).or_default();
        p.presents.push_back(at);
        while p.presents.len() > KEEP {
            p.presents.pop_front();
        }
    }

    /// Windows wstawił klatkę procesu na ekran (stan tokenu „InFrame”).
    /// Na ekran trafia najnowsza klatka oddana przed tą chwilą; starsze
    /// zostały zastąpione.
    pub fn displayed(&mut self, pid: u32, at: i64) {
        let Some(p) = self.procs.get_mut(&pid) else { return };
        let mut shown = None;
        while p.presents.front().is_some_and(|t| *t <= at) {
            shown = p.presents.pop_front();
        }
        if let Some(t) = shown {
            let ms = ((at - t) as f64 * self.ms_per_tick) as f32;
            if p.present_to_display.len() < SAMPLES_MAX * 50 {
                p.present_to_display.push(ms);
            }
        }
        let mut frame = None;
        while p.waiting.front().is_some_and(|(t, _)| *t <= at) {
            frame = p.waiting.pop_front();
        }
        if let Some((_, f)) = frame {
            self.finish(pid, f, Some(at));
        }
    }

    fn finish(&mut self, pid: u32, frame: u64, display: Option<i64>) {
        let Some(f) = self.procs.get(&pid).and_then(|p| p.frames.get(&frame)).copied() else { return };
        if let (Some(start), Some(d)) = (f.sim_start, display) {
            let ms = self.ms(start, d);
            if let Some(p) = self.procs.get_mut(&pid) {
                if p.frames_to_display.len() < SAMPLES_MAX * 50 {
                    p.frames_to_display.push(ms);
                }
            }
        }
        let (Some(input), Some(present)) = (f.input, f.present_end) else { return };
        // Sygnał przetworzony po początku symulacji tej klatki: liczy się od
        // przetworzenia (klatka i tak go uwzględnia).
        let start = f.sim_start.unwrap_or(input).max(input);
        let sample = Sample {
            input_to_start: self.ms(input, start),
            start_to_present: self.ms(start, present),
            present_to_display: display.map(|d| self.ms(present, d)),
        };
        if let Some(p) = self.procs.get_mut(&pid) {
            if p.samples.len() < SAMPLES_MAX {
                p.samples.push(sample);
            }
        }
    }

    /// Wyniki procesu.
    pub fn summary(&self, pid: u32) -> Option<Summary> {
        let p = self.procs.get(&pid)?;
        summarize(&p.samples, &p.present_to_display, &p.frames_to_display, p.reflex)
    }
}

/// Średnie opóźnienia procesu (ms).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// Gra wysyła znaczniki NVIDIA Reflex (PCL).
    #[serde(default)]
    pub reflex: bool,
    /// PC Latency: wejście → ekran (bez skanowania matrycy).
    #[serde(default)]
    pub pc_latency: Option<f32>,
    /// To samo, 95. percentyl (gorsze chwile).
    #[serde(default)]
    pub pc_latency_p95: Option<f32>,
    #[serde(default)]
    pub input_to_start: Option<f32>,
    #[serde(default)]
    pub start_to_present: Option<f32>,
    /// Present → ekran ze znaczników gry (część PC Latency).
    #[serde(default)]
    pub present_to_display: Option<f32>,
    /// Liczba próbek PC Latency.
    #[serde(default)]
    pub samples: u32,
    /// Present → ekran dla każdej gry (wywołanie Present → wyświetlenie).
    #[serde(default)]
    pub queue_to_display: Option<f32>,
    /// Gry z Reflex: początek klatki (odczyt wejścia) → ekran, każda klatka.
    #[serde(default)]
    pub frame_to_display: Option<f32>,
    #[serde(default)]
    pub frame_to_display_p95: Option<f32>,
}

fn mean(v: impl Iterator<Item = f32>) -> Option<f32> {
    let (mut sum, mut n) = (0.0f64, 0u32);
    for x in v {
        sum += x as f64;
        n += 1;
    }
    (n > 0).then(|| (sum / n as f64) as f32)
}

fn percentile(mut v: Vec<f32>, p: f32) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let i = ((v.len() - 1) as f32 * p).round() as usize;
    v.get(i).copied()
}

/// Próbki z wyświetleniem dają pełne PC Latency; bez niego (pełny ekran
/// wyłączny) tylko części do Present. Odstające Present → ekran (ponad
/// 1 s - okno w tle, wczytywanie) są pomijane.
pub fn summarize(samples: &[Sample], queue: &[f32], frames: &[f32], reflex: bool) -> Option<Summary> {
    let queue_to_display = mean(queue.iter().copied().filter(|v| *v < 1000.0));
    let frames: Vec<f32> = frames.iter().copied().filter(|v| *v < 1000.0).collect();
    if samples.is_empty() && queue_to_display.is_none() && !reflex {
        return None;
    }
    let full: Vec<f32> = samples
        .iter()
        .filter_map(|s| s.present_to_display.filter(|d| *d < 1000.0).map(|d| s.input_to_start + s.start_to_present + d))
        .collect();
    Some(Summary {
        reflex,
        pc_latency: mean(full.iter().copied()),
        pc_latency_p95: percentile(full.clone(), 0.95),
        input_to_start: mean(samples.iter().map(|s| s.input_to_start)),
        start_to_present: mean(samples.iter().map(|s| s.start_to_present)),
        present_to_display: mean(samples.iter().filter_map(|s| s.present_to_display.filter(|d| *d < 1000.0))),
        samples: samples.len() as u32,
        queue_to_display,
        frame_to_display: mean(frames.iter().copied()),
        frame_to_display_p95: percentile(frames, 0.95),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 takt = 1 ms.
    fn tracker() -> Tracker {
        let mut t = Tracker::default();
        t.set_tick(1.0);
        t
    }

    #[test]
    fn pc_latency_from_markers_and_display() {
        let mut t = tracker();
        // Sygnał w 100 ms, klatka 7: start 104, ping 105, Present 112, ekran 120.
        t.input(1, 100);
        t.marker(1, 7, SIMULATION_START, 104);
        t.marker(1, 7, PC_LATENCY_PING, 105);
        t.marker(1, 7, PRESENT_END, 112);
        t.present(1, 111);
        t.displayed(1, 120);
        let s = t.summary(1).unwrap();
        assert!(s.reflex);
        assert_eq!(s.samples, 1);
        assert_eq!(s.input_to_start, Some(4.0));
        assert_eq!(s.start_to_present, Some(8.0));
        assert_eq!(s.present_to_display, Some(8.0));
        assert_eq!(s.pc_latency, Some(20.0));
        assert_eq!(s.queue_to_display, Some(9.0));
    }

    #[test]
    fn ping_after_frame_start_counts_from_processing() {
        let mut t = tracker();
        t.input(1, 100);
        t.marker(1, 3, SIMULATION_START, 95);
        t.marker(1, 3, PC_LATENCY_PING, 101);
        t.marker(1, 3, PRESENT_END, 110);
        t.displayed(1, 118);
        let s = t.summary(1).unwrap();
        // Początek symulacji przed sygnałem: wejście → start = 0.
        assert_eq!(s.input_to_start, Some(0.0));
        assert_eq!(s.start_to_present, Some(10.0));
        assert_eq!(s.pc_latency, Some(18.0));
    }

    #[test]
    fn only_newest_frame_before_display_is_shown() {
        let mut t = tracker();
        t.present(1, 10);
        t.present(1, 15);
        t.present(1, 30);
        t.displayed(1, 20);
        // Klatka z 10 zastąpiona przez 15, wyświetlona w 20; 30 czeka.
        assert_eq!(t.summary(1).unwrap().queue_to_display, Some(5.0));
    }

    #[test]
    fn exclusive_fullscreen_gives_partial_sample() {
        let mut t = tracker();
        // Brak zdarzeń wyświetlenia: próbka po 250 ms, bez części ekranowej.
        t.input(1, 100);
        t.marker(1, 1, SIMULATION_START, 102);
        t.marker(1, 1, PC_LATENCY_PING, 103);
        t.marker(1, 1, PRESENT_END, 110);
        t.marker(1, 2, SIMULATION_START, 111);
        assert_eq!(t.summary(1).unwrap().samples, 0);
        t.marker(1, 3, SIMULATION_START, 400);
        let s = t.summary(1).unwrap();
        assert_eq!(s.samples, 1);
        assert_eq!(s.pc_latency, None);
        assert_eq!(s.start_to_present, Some(8.0));
    }

    #[test]
    fn game_without_markers_has_only_queue() {
        let mut t = tracker();
        t.present(2, 0);
        t.displayed(2, 12);
        let s = t.summary(2).unwrap();
        assert!(!s.reflex);
        assert_eq!(s.pc_latency, None);
        assert_eq!(s.queue_to_display, Some(12.0));
        assert!(t.summary(3).is_none());
    }

    #[test]
    fn every_reflex_frame_gives_frame_to_screen() {
        let mut t = tracker();
        // Bez sygnałów wejścia: tylko początek klatki → ekran.
        t.marker(1, 1, SIMULATION_START, 100);
        t.marker(1, 1, PRESENT_END, 106);
        t.marker(1, 2, SIMULATION_START, 104);
        t.marker(1, 2, PRESENT_END, 110);
        // Na ekran trafia klatka 2 (nowsza), klatka 1 zastąpiona.
        t.displayed(1, 115);
        let s = t.summary(1).unwrap();
        assert_eq!(s.samples, 0);
        assert_eq!(s.pc_latency, None);
        assert_eq!(s.frame_to_display, Some(11.0));
    }

    #[test]
    fn percentile_of_samples() {
        assert_eq!(percentile(vec![1.0, 2.0, 3.0, 4.0, 100.0], 0.95), Some(100.0));
        assert_eq!(percentile(vec![], 0.5), None);
    }
}
