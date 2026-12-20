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

use crate::frame_flow::{Judder, Steps};

/// Znaczniki klatki (typy znaczników NVIDIA Reflex / PCL).
pub const SIMULATION_START: u64 = 0;
pub const PRESENT_END: u64 = 5;
pub const PC_LATENCY_PING: u64 = 8;
/// Znaczniki Reflex 2 Frame Warp (nagłówek NVIDIA `sl_pcl.h`): Present i wysyłka
/// klatki przesuniętej tuż przed wyświetleniem. Gra wysyła je tylko, gdy Frame
/// Warp faktycznie pracuje.
pub const LATE_WARP: [u64; 4] = [15, 16, 18, 19];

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
    /// Chwila wysłania znana ze zdarzenia PCLStatsInput (inaczej `input` to
    /// chwila przetworzenia sygnału przez grę).
    input_sent: bool,
    present_end: Option<i64>,
}

/// Wywołanie Present, które czeka na wyświetlenie.
#[derive(Clone, Copy, Debug, Default)]
struct Shot {
    at: i64,
    /// Koniec poprzedniego Present - przybliżony początek pracy nad klatką.
    start: Option<i64>,
    /// Najnowszy odczyt myszy albo klawiatury, który gra pobrała przed klatką.
    input: Option<i64>,
}

/// Jedna próbka opóźnienia (ms).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub input_to_start: f32,
    pub start_to_present: f32,
    /// `None`: wyświetlenia nie dało się ustalić (np. pełny ekran wyłączny).
    pub present_to_display: Option<f32>,
    /// „Wejście → początek klatki” oszacowane jako pół odstępu między
    /// klatkami gry (gra nie zapisuje chwili wysłania sygnału).
    pub estimated: bool,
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
    presents: VecDeque<Shot>,
    present_to_display: Vec<f32>,
    /// Gra zgłasza wywołania Present; bez nich (Vulkan) liczą się klatki jądra.
    api: bool,
    /// Koniec ostatniego Present.
    present_end: Option<i64>,
    /// Początek ostatniego wywołania Present (DXGI/D3D9).
    present_start: Option<i64>,
    /// Czas spędzony w wywołaniu Present (ms).
    in_present: Vec<f32>,
    /// Chwile pokazania klatek gry na ekranie.
    shown: Vec<i64>,
    /// Odczyt urządzenia pobrany przez grę i czekający na najbliższą klatkę.
    pending_input: Option<i64>,
    /// Najnowszy odczyt przypisany już do jakiejś klatki.
    used_input: i64,
    input_to_display: Vec<f32>,
    /// Kroki czasu: ze znaczników gry i przybliżone z wywołań Present.
    game_steps: Steps,
    cpu_steps: Steps,
    /// Odstępy między początkami kolejnych klatek gry (suma w taktach, liczba).
    last_start: Option<i64>,
    interval_sum: i64,
    interval_count: u32,
    /// Czasy klatek liczonych przez grę (odstępy między początkami symulacji, ms).
    game_frames_ms: Vec<f32>,
    /// Proces wysłał choć jeden znacznik PCL.
    reflex: bool,
    /// Liczba wszystkich znaczników i znaczników Frame Warp (dla OSD).
    markers: u64,
    warp: u64,
}

/// Zbieranie znaczników; czasy w taktach licznika (QPC), `ms_per_tick`
/// zamienia je na milisekundy.
#[derive(Default)]
pub struct Tracker {
    procs: HashMap<u32, Proc>,
    ms_per_tick: f64,
    /// Ostatni odczyt myszy albo klawiatury przez Windows.
    device_read: Option<i64>,
    /// Okres odświeżania ekranu (ms); 0 - nieznany.
    period_ms: f32,
}

impl Tracker {
    pub fn set_period(&mut self, period_ms: f32) {
        self.period_ms = period_ms;
    }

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
        let ms_per_tick = self.ms_per_tick;
        let wait = (DISPLAY_WAIT_MS / ms_per_tick.max(1e-9)) as i64;
        let p = self.procs.entry(pid).or_default();
        p.reflex = true;
        p.markers += 1;
        if LATE_WARP.contains(&kind) {
            p.warp += 1;
        }
        match kind {
            SIMULATION_START => {
                if let Some(prev) = p.last_start.filter(|prev| at > *prev) {
                    let ms = ((at - prev) as f64 * ms_per_tick) as f32;
                    // Przerwy (wczytywanie, menu) nie są odstępem między klatkami.
                    if ms < 100.0 {
                        p.interval_sum += at - prev;
                        p.interval_count += 1;
                    }
                    // Do 1% low gry liczą się też zacięcia (do sekundy).
                    if ms < 1000.0 {
                        crate::stutter::push_recent(&mut p.game_frames_ms, ms, SAMPLES_MAX * 50);
                    }
                }
                p.last_start = Some(at);
                p.frames.entry(frame).or_default().sim_start.get_or_insert(at);
            }
            PC_LATENCY_PING => {
                // Najnowszy sygnał wysłany przed przetworzeniem; bez zdarzenia
                // sygnału (starsza biblioteka) - chwila samego znacznika.
                let mut input = None;
                while p.inputs.front().is_some_and(|t| *t <= at) {
                    input = p.inputs.pop_front();
                }
                let f = p.frames.entry(frame).or_default();
                if f.input.is_none() {
                    f.input = Some(input.unwrap_or(at));
                    f.input_sent = input.is_some();
                }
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

    /// Windows odczytał ruch, kliknięcie albo klawisz z urządzenia.
    pub fn device_read(&mut self, at: i64) {
        self.device_read = Some(at);
    }

    /// Proces pobrał wejście z kolejki Windows: najnowszy odczyt urządzenia
    /// trafi do jego najbliższej klatki.
    pub fn input_taken(&mut self, pid: u32) {
        let Some(read) = self.device_read else { return };
        let p = self.procs.entry(pid).or_default();
        if read > p.used_input {
            p.pending_input = Some(read);
        }
    }

    /// Wywołanie Present (DXGI/D3D9, `api`) albo klatka z jądra grafiki.
    pub fn present(&mut self, pid: u32, at: i64, api: bool) {
        let p = self.procs.entry(pid).or_default();
        if api && !p.api {
            // Klatki jądra sprzed pierwszego wywołania byłyby liczone drugi raz.
            p.presents.clear();
        }
        p.api |= api;
        if p.api != api {
            return;
        }
        let input = p.pending_input.take();
        p.used_input = input.unwrap_or(p.used_input);
        p.presents.push_back(Shot { at, start: p.present_end.filter(|e| *e < at), input });
        if api {
            p.present_start = Some(at);
        }
        while p.presents.len() > KEEP {
            p.presents.pop_front();
        }
    }

    /// Powrót z wywołania Present: od tej chwili gra pracuje nad następną klatką.
    pub fn present_returned(&mut self, pid: u32, at: i64) {
        let ms_per_tick = self.ms_per_tick;
        let p = self.procs.entry(pid).or_default();
        p.present_end = Some(at);
        if let Some(start) = p.present_start.take().filter(|s| *s <= at) {
            let ms = ((at - start) as f64 * ms_per_tick) as f32;
            if ms < 1000.0 {
                crate::stutter::push_recent(&mut p.in_present, ms, SAMPLES_MAX * 50);
            }
        }
    }

    /// Klatka procesu pojawiła się na ekranie (przerwanie karty albo stan
    /// tokenu „InFrame”).
    /// Na ekran trafia najnowsza klatka oddana przed tą chwilą; starsze
    /// zostały zastąpione.
    pub fn displayed(&mut self, pid: u32, at: i64) {
        let Some(p) = self.procs.get_mut(&pid) else { return };
        let mut shown: Option<Shot> = None;
        // Klatka zastąpiona nowszą oddaje jej swój odczyt wejścia.
        let mut input = None;
        while p.presents.front().is_some_and(|t| t.at <= at) {
            shown = p.presents.pop_front();
            input = shown.and_then(|s| s.input).or(input);
        }
        if let Some(t) = shown {
            crate::stutter::push_recent(&mut p.shown, at, SAMPLES_MAX * 50);
            let ms = |from: i64| ((at - from) as f64 * self.ms_per_tick) as f32;
            crate::stutter::push_recent(&mut p.present_to_display, ms(t.at), SAMPLES_MAX * 50);
            if let Some(i) = input.filter(|i| ms(*i) < 1000.0) {
                crate::stutter::push_recent(&mut p.input_to_display, ms(i), SAMPLES_MAX * 50);
            }
            if let Some(start) = t.start {
                p.cpu_steps.add(start, at, self.ms_per_tick, SAMPLES_MAX * 50);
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
                crate::stutter::push_recent(&mut p.frames_to_display, ms, SAMPLES_MAX * 50);
                p.game_steps.add(start, d, self.ms_per_tick, SAMPLES_MAX * 50);
            }
        }
        let (Some(input), Some(present)) = (f.input, f.present_end) else { return };
        // Sygnał przetworzony po początku symulacji tej klatki: liczy się od
        // przetworzenia (klatka i tak go uwzględnia).
        let start = f.sim_start.unwrap_or(input).max(input);
        // Bez chwili wysłania: sygnał czekał na przetworzenie średnio pół
        // odstępu między klatkami (ruch myszy trafia w losową chwilę klatki).
        let half_frame = self.procs.get(&pid).filter(|p| p.interval_count > 0).map(|p| (p.interval_sum as f64 / p.interval_count as f64 * self.ms_per_tick / 2.0) as f32);
        let (input_to_start, estimated) = match (f.input_sent, half_frame) {
            (true, _) => (self.ms(input, start), false),
            (false, Some(h)) => (h, true),
            (false, None) => (self.ms(input, start), true),
        };
        let sample = Sample {
            input_to_start,
            estimated,
            start_to_present: self.ms(start, present),
            present_to_display: display.map(|d| self.ms(present, d)),
        };
        if let Some(p) = self.procs.get_mut(&pid) {
            crate::stutter::push_recent(&mut p.samples, sample, SAMPLES_MAX);
        }
    }

    /// Liczba znaczników procesu od startu pomiaru: (wszystkie, Frame Warp).
    pub fn marker_counts(&self, pid: u32) -> (u64, u64) {
        self.procs.get(&pid).map_or((0, 0), |p| (p.markers, p.warp))
    }

    /// Wyniki procesu.
    pub fn summary(&self, pid: u32) -> Option<Summary> {
        let p = self.procs.get(&pid)?;
        let mut s = summarize(&p.samples, &p.present_to_display, &p.frames_to_display, p.reflex)?;
        // Poniżej 20 klatek z wejściem średnia jest przypadkowa.
        if p.input_to_display.len() >= 20 {
            s.input_to_display = mean(p.input_to_display.iter().copied());
            s.input_to_display_p95 = percentile(p.input_to_display.clone(), 0.95);
            s.input_frames = p.input_to_display.len() as u32;
        }
        // Znaczniki gry, gdy opisują większość klatek; inaczej przybliżenie.
        let from_game = p.game_steps.len() >= 100 && p.game_steps.len() * 4 >= p.cpu_steps.len();
        s.judder = if from_game { p.game_steps.judder(true) } else { p.cpu_steps.judder(false) };
        s.in_present = mean(p.in_present.iter().copied());
        // Klatki liczone przez grę: odstępy między początkami symulacji (Reflex).
        if p.interval_count >= 100 && p.interval_sum > 0 {
            s.rendered_fps = Some((1000.0 / (p.interval_sum as f64 / p.interval_count as f64 * self.ms_per_tick)) as f32);
        }
        // 1% low z samych klatek gry (bez generowanych) - wraz z zacięciami.
        if p.game_frames_ms.len() >= 100 {
            s.rendered_low1 = Some(crate::fps::stats(&p.game_frames_ms).low1).filter(|v| *v > 0.0);
        }
        let intervals: Vec<f32> = p.shown.windows(2).map(|w| ((w[1] - w[0]) as f64 * self.ms_per_tick) as f32).collect();
        s.vrr = vrr(&intervals, self.period_ms);
        Some(s)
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
    /// „Wejście → początek klatki” oszacowane (pół odstępu między klatkami),
    /// bo gra nie zapisuje chwili wysłania sygnału.
    #[serde(default)]
    pub input_estimated: bool,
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
    /// Odczyt myszy lub klawiatury przez Windows → ekran (każda gra).
    #[serde(default)]
    pub input_to_display: Option<f32>,
    #[serde(default)]
    pub input_to_display_p95: Option<f32>,
    /// Ile klatek miało świeże wejście.
    #[serde(default)]
    pub input_frames: u32,
    /// Szarpanie: krok czasu w grze wobec kroku na ekranie.
    #[serde(default)]
    pub judder: Option<Judder>,
    /// Średni czas w wywołaniu Present (ms): gra czeka tam na V-Sync,
    /// ogranicznik FPS albo miejsce w kolejce klatek.
    #[serde(default)]
    pub in_present: Option<f32>,
    /// Czy zmienne odświeżanie (G-SYNC / FreeSync) działało.
    #[serde(default)]
    pub vrr: Option<Vrr>,
    /// Gry z Reflex: klatki na sekundę liczone przez samą grę (bez klatek
    /// generowanych przez DLSS Frame Generation albo sterownik).
    #[serde(default)]
    pub rendered_fps: Option<f32>,
    /// 1% low z samych klatek gry (bez generowanych).
    #[serde(default)]
    pub rendered_low1: Option<f32>,
}

/// Odstępy między pokazaniami klatek wobec okresu odświeżania ekranu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vrr {
    /// Część klatek wolniejszych niż odświeżanie pokazana w dowolnej chwili
    /// (zmienne odświeżanie działa), a nie na pełne odświeżenia (0-1).
    /// `None` - za mało klatek wolniejszych niż odświeżanie.
    pub active: Option<f32>,
    /// Część klatek szybszych lub równych odświeżaniu (poza zakresem VRR).
    pub above: f32,
    /// Liczba odstępów w pomiarze.
    pub frames: u32,
}

impl Summary {
    /// Główna miara opóźnienia: (ms, rodzaj) - 0: PC Latency, 1: klatka →
    /// ekran (gry z Reflex bez sygnałów wejścia), 2: Present → ekran.
    /// Porównywać można tylko wartości tego samego rodzaju.
    pub fn headline(&self) -> Option<(f32, u8)> {
        self.pc_latency
            .map(|v| (v, 0))
            .or(self.frame_to_display.map(|v| (v, 1)))
            .or(self.queue_to_display.map(|v| (v, 2)))
    }
}

/// Nazwa rodzaju miary z `Summary::headline`.
pub fn kind_name(kind: u8) -> &'static str {
    match kind {
        0 => "PC Latency",
        1 => crate::i18n::tr("Opóźnienie: klatka → ekran", "Latency: frame → screen"),
        _ => crate::i18n::tr("Opóźnienie: Present → ekran", "Latency: Present → screen"),
    }
}

/// Czy klatki trafiały na ekran w dowolnej chwili (VRR), czy tylko na pełne
/// odświeżenia. Bez VRR odstęp dłuższy niż okres to prawie dokładnie jego
/// wielokrotność; z VRR - dowolna długość. `None` - za mało klatek wolniejszych
/// niż odświeżanie albo nieznany okres.
pub fn vrr(intervals: &[f32], period_ms: f32) -> Option<Vrr> {
    if period_ms <= 0.0 {
        return None;
    }
    let all: Vec<f32> = intervals.iter().copied().filter(|v| *v > 0.0 && *v < 200.0).collect();
    let slower: Vec<f32> = all.iter().copied().filter(|v| *v > period_ms * 1.1).collect();
    if all.len() < 100 {
        return None;
    }
    let above = 1.0 - slower.len() as f32 / all.len() as f32;
    // Odchyłka od najbliższej wielokrotności okresu: bez VRR do ok. 0,3 ms.
    let free = slower.iter().filter(|v| {
        let k = (**v / period_ms).round();
        (**v - k * period_ms).abs() > (period_ms * 0.08).max(0.3)
    });
    let active = (slower.len() >= 30).then(|| free.count() as f32 / slower.len() as f32);
    Some(Vrr { active, above, frames: all.len() as u32 })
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
        input_estimated: samples.iter().any(|s| s.estimated),
        queue_to_display,
        frame_to_display: mean(frames.iter().copied()),
        frame_to_display_p95: percentile(frames, 0.95),
        ..Default::default()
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
    fn input_to_screen_without_reflex() {
        let mut t = tracker();
        for i in 1..=30i64 {
            let at = i * 10;
            t.device_read(at);
            t.input_taken(1);
            t.present_returned(1, at + 1);
            t.present(1, at + 5, true);
            // Klatki jądra tej samej gry się nie liczą.
            t.present(1, at + 5, false);
            t.displayed(1, at + 8);
        }
        let s = t.summary(1).unwrap();
        assert_eq!((s.input_to_display, s.input_frames, s.reflex), (Some(8.0), 30, false));
        // Bez nowego odczytu urządzenia klatka nie ma wejścia.
        t.input_taken(1);
        t.present(1, 1000, true);
        t.displayed(1, 1003);
        assert_eq!(t.summary(1).unwrap().input_frames, 30);
        // Klatka zastąpiona nowszą przekazuje jej swoje wejście.
        t.device_read(2000);
        t.input_taken(1);
        t.present(1, 2005, true);
        t.present(1, 2015, true);
        t.displayed(1, 2020);
        assert_eq!(t.summary(1).unwrap().input_frames, 31);
        // Inny proces, który nic nie pobrał.
        t.present(2, 2030, true);
        t.displayed(2, 2040);
        assert_eq!(t.summary(2).unwrap().input_to_display, None);
    }

    #[test]
    fn judder_source() {
        let mut t = tracker();
        for i in 0..200i64 {
            let at = i * 10;
            t.present_returned(1, at);
            t.present(1, at + 6, true);
            t.displayed(1, at + 8 + i % 2);
        }
        let j = t.summary(1).unwrap().judder.unwrap();
        assert!(!j.from_game && (j.avg_ms - 1.0).abs() < 0.01, "{j:?}");
        for i in 0..200i64 {
            let at = 10_000 + i * 10;
            t.marker(2, i as u64, SIMULATION_START, at);
            t.marker(2, i as u64, PRESENT_END, at + 6);
            t.displayed(2, at + 8);
        }
        let j = t.summary(2).unwrap().judder.unwrap();
        assert!(j.from_game && j.avg_ms == 0.0, "{j:?}");
    }

    #[test]
    fn pc_latency_from_markers_and_display() {
        let mut t = tracker();
        // Sygnał w 100 ms, klatka 7: start 104, ping 105, Present 112, ekran 120.
        t.input(1, 100);
        t.marker(1, 7, SIMULATION_START, 104);
        t.marker(1, 7, PC_LATENCY_PING, 105);
        t.marker(1, 7, PRESENT_END, 112);
        t.present(1, 111, true);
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
        t.present(1, 10, true);
        t.present(1, 15, true);
        t.present(1, 30, true);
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
        t.present(2, 0, true);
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
    fn input_wait_is_half_a_frame_without_send_time() {
        let mut t = tracker();
        // Klatki co 10 ms, sygnał przetworzony tuż po starcie klatki 3,
        // bez zdarzenia wysłania.
        for (i, start) in [100, 110, 120].into_iter().enumerate() {
            t.marker(1, i as u64 + 1, SIMULATION_START, start);
        }
        t.marker(1, 3, PC_LATENCY_PING, 121);
        t.marker(1, 3, PRESENT_END, 128);
        t.displayed(1, 135);
        let s = t.summary(1).unwrap();
        assert!(s.input_estimated);
        assert_eq!(s.input_to_start, Some(5.0));
        assert_eq!(s.start_to_present, Some(7.0));
        assert_eq!(s.pc_latency, Some(19.0));
    }

    #[test]
    fn vrr_from_display_intervals() {
        let period = 1000.0 / 144.0;
        // Bez VRR: 40 FPS na 144 Hz - odstępy to 4 albo 3 odświeżenia.
        let fixed: Vec<f32> = (0..200).map(|i| if i % 2 == 0 { period * 4.0 } else { period * 3.0 + 0.1 }).collect();
        let v = vrr(&fixed, period).unwrap();
        assert_eq!(v.active, Some(0.0));
        assert_eq!(v.above, 0.0);
        // Z VRR: dowolne odstępy 20-30 ms.
        let free: Vec<f32> = (0..200).map(|i| 20.0 + (i % 10) as f32 * 1.03).collect();
        assert!(vrr(&free, period).unwrap().active.unwrap() > 0.6);
        // Gra szybsza niż odświeżanie: poza zakresem VRR.
        let fast = vec![period; 200];
        let v = vrr(&fast, period).unwrap();
        assert_eq!((v.above, v.active), (1.0, None));
        assert_eq!(vrr(&fast[..50], period), None);
        assert_eq!(vrr(&fast, 0.0), None);
    }

    #[test]
    fn time_inside_present() {
        let mut t = tracker();
        for i in 0..10i64 {
            t.present(1, i * 10, true);
            t.present_returned(1, i * 10 + 6);
        }
        assert_eq!(t.procs[&1].in_present.len(), 10);
        assert!((t.procs[&1].in_present[0] - 6.0).abs() < 1e-4);
    }

    #[test]
    fn percentile_of_samples() {
        assert_eq!(percentile(vec![1.0, 2.0, 3.0, 4.0, 100.0], 0.95), Some(100.0));
        assert_eq!(percentile(vec![], 0.5), None);
    }
}

#[cfg(test)]
mod marker_tests {
    use super::*;

    #[test]
    fn marker_counts_separate_frame_warp() {
        let mut t = Tracker::default();
        t.set_tick(0.0001);
        assert_eq!(t.marker_counts(7), (0, 0));
        for (i, kind) in [SIMULATION_START, 2, 3, 4, PRESENT_END].into_iter().enumerate() {
            t.marker(7, 1, kind, 1000 + i as i64);
        }
        assert_eq!(t.marker_counts(7), (5, 0));
        // Znaczniki Frame Warp: Present i wysyłka przesuniętej klatki.
        for kind in LATE_WARP {
            t.marker(7, 1, kind, 2000);
        }
        // Zbudowanie kamery (17) to nie praca Frame Warp.
        t.marker(7, 1, 17, 2001);
        assert_eq!(t.marker_counts(7), (10, 4));
        assert_eq!(t.marker_counts(8), (0, 0));
    }
}
