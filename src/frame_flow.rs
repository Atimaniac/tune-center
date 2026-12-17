//! Co dzieje się z klatką po drodze na ekran - wyłącznie ze zdarzeń Windows,
//! nic nie trafia do gry. Wzory jak w PresentMon (Intel, licencja MIT):
//!
//! - **chwila na ekranie**: przerwanie karty o pokazaniu klatki (DxgKrnl
//!   273/382) połączone z klatką gry przez numer wysyłki (266),
//! - **szarpanie** („animation error”): o ile krok czasu w grze różni się od
//!   kroku czasu na ekranie. Klatki mogą wychodzić równo, a ruch i tak skacze,
//!   gdy gra policzyła go dla innej chwili, niż została pokazana,
//! - **co ogranicza grę**: w odcinkach po 100 ms sprawdzamy, czy silnik karty,
//!   na którym rysuje gra, pracował bez przerwy.

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};

// --------------------------- chwila na ekranie --------------------------------

/// Najwięcej wysyłek czekających na przerwanie karty.
const PENDING: usize = 32;

#[derive(Clone, Copy, Debug)]
struct Submitted {
    seq: u32,
    token: (u64, u32, u64),
    /// Proces i chwila ze stanu ramki Windows - gdyby przerwanie nie przyszło.
    ready: Option<(u32, i64)>,
}

/// Wysyłki klatek wprost na ekran (independent flip), które czekają na
/// przerwanie karty o ich pokazaniu.
#[derive(Default)]
pub struct Flips {
    pending: VecDeque<Submitted>,
    /// Klatki pokazane, zanim Windows zgłosił stan ramki.
    done: VecDeque<((u64, u32, u64), i64)>,
    /// Pełny ekran wyłączny: numer wysyłki paczki Present i proces.
    legacy: VecDeque<(u32, u32)>,
}

impl Flips {
    /// Windows oddał karcie klatkę `token` (powierzchnia, numer, powiązanie)
    /// z numerem wysyłki `seq`.
    pub fn submitted(&mut self, seq: u32, token: (u64, u32, u64)) {
        self.pending.retain(|p| p.seq != seq);
        if self.pending.len() >= PENDING {
            self.pending.pop_front();
        }
        self.pending.push_back(Submitted { seq, token, ready: None });
    }

    /// Stan ramki Windows: klatka procesu `pid` jest na ekranie (`at`).
    /// Zwraca klatki do zapisania: gdy klatka idzie przez kartę, dokładna
    /// chwila przyjdzie z przerwaniem; starsze bez przerwania kończą się
    /// chwilą ze stanu ramki.
    pub fn in_frame(&mut self, pid: u32, token: (u64, u32, u64), at: i64) -> Vec<(u32, i64)> {
        if let Some(i) = self.done.iter().position(|(t, _)| *t == token) {
            return self.done.remove(i).map(|(_, shown)| vec![(pid, shown)]).unwrap_or_default();
        }
        let Some(i) = self.pending.iter().position(|p| p.token == token) else { return vec![(pid, at)] };
        self.pending[i].ready = Some((pid, at));
        // Trzy kolejne klatki bez przerwania: już nie przyjdzie.
        let waiting = self.pending.iter().filter(|p| p.ready.is_some()).count();
        let mut out = Vec::new();
        if waiting > 3 {
            if let Some(old) = self.pending.iter().position(|p| p.ready.is_some()) {
                out.extend(self.pending.remove(old).and_then(|p| p.ready));
            }
        }
        out
    }

    /// Pełny ekran wyłączny: proces `pid` wysłał paczkę Present z numerem `seq`.
    pub fn legacy_submitted(&mut self, seq: u32, pid: u32) {
        if self.legacy.len() >= PENDING {
            self.legacy.pop_front();
        }
        self.legacy.push_back((seq, pid));
    }

    /// Przerwanie VSync z numerem wysyłki `seq` (pełny ekran wyłączny):
    /// proces, którego klatka weszła na ekran.
    pub fn legacy_shown(&mut self, seq: u32, at: i64) -> Option<(u32, i64)> {
        let i = self.legacy.iter().position(|l| l.0 == seq)?;
        // Starsze wysyłki już nie przyjdą (zastąpione).
        let (_, pid) = self.legacy.drain(..=i).last()?;
        Some((pid, at))
    }

    /// Karta pokazała wysyłkę `seq`.
    pub fn shown(&mut self, seq: u32, at: i64) -> Option<(u32, i64)> {
        let i = self.pending.iter().position(|p| p.seq == seq)?;
        let p = self.pending.remove(i)?;
        if let Some((pid, _)) = p.ready {
            return Some((pid, at));
        }
        if self.done.len() >= PENDING {
            self.done.pop_front();
        }
        self.done.push_back((p.token, at));
        None
    }
}

/// Numery wysyłek ze zdarzenia VSyncDPCMultiPlane / HSyncDPCMultiPlane:
/// adapter (u64), liczba warstw, adres każdej warstwy (u64), źródło, numer
/// klatki, liczba wysyłek i same wysyłki (numer w starszej połowie u64).
pub fn completed(data: &[u8]) -> impl Iterator<Item = u32> + '_ {
    let u32_at = |at: usize| data.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
    let planes = u32_at(8).unwrap_or(0).min(64) as usize;
    let count_at = 12 + planes * 8 + 8;
    let count = u32_at(count_at).unwrap_or(0).min(64) as usize;
    (0..count).filter_map(move |i| data.get(count_at + 4 + i * 8 + 4..count_at + 4 + i * 8 + 8).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes))
}

#[cfg(test)]
mod legacy_tests {
    use super::*;

    #[test]
    fn exclusive_fullscreen_flips() {
        let mut f = Flips::default();
        f.legacy_submitted(10, 7);
        f.legacy_submitted(11, 7);
        f.legacy_submitted(12, 7);
        assert_eq!(f.legacy_shown(11, 500), Some((7, 500)));
        // Wysyłka 10 była zastąpiona przez 11 - już jej nie ma.
        assert_eq!(f.legacy_shown(10, 600), None);
        assert_eq!(f.legacy_shown(12, 700), Some((7, 700)));
    }
}

// --------------------------- szarpanie ----------------------------------------

/// Krok dłuższy niż tyle (ms) to wczytywanie albo przerwa, nie ruch w grze.
const STEP_MAX_MS: f32 = 250.0;

/// Kroki czasu kolejnych pokazanych klatek: w grze i na ekranie.
#[derive(Default)]
pub struct Steps {
    last: Option<(i64, i64)>,
    errors: Vec<f32>,
}

impl Steps {
    /// Pokazana klatka: `game` - chwila, dla której gra ją policzyła,
    /// `screen` - chwila na ekranie.
    pub fn add(&mut self, game: i64, screen: i64, ms_per_tick: f64, keep: usize) {
        let ms = |t: i64| (t as f64 * ms_per_tick) as f32;
        if let Some((g, s)) = self.last {
            let (step, shown) = (ms(game - g), ms(screen - s));
            if step > 0.0 && shown > 0.0 && step < STEP_MAX_MS && shown < STEP_MAX_MS {
                crate::stutter::push_recent(&mut self.errors, (step - shown).abs(), keep);
            }
        }
        self.last = Some((game, screen));
    }

    pub fn len(&self) -> usize {
        self.errors.len()
    }

    pub fn judder(&self, from_game: bool) -> Option<Judder> {
        if self.errors.len() < 100 {
            return None;
        }
        let mut sorted = self.errors.clone();
        sorted.sort_by(f32::total_cmp);
        let avg = (sorted.iter().map(|v| *v as f64).sum::<f64>() / sorted.len() as f64) as f32;
        Some(Judder { avg_ms: avg, p99_ms: sorted[(sorted.len() - 1) * 99 / 100], from_game })
    }
}

/// Różnica między krokiem czasu w grze a krokiem na ekranie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Judder {
    pub avg_ms: f32,
    /// 1 % najgorszych klatek jest gorszy niż tyle.
    pub p99_ms: f32,
    /// Chwila klatki ze znaczników gry (NVIDIA Reflex); inaczej koniec
    /// poprzedniego Present, czyli przybliżenie.
    pub from_game: bool,
}

// --------------------------- co ogranicza grę ---------------------------------

/// Odcinek, w którym oceniane jest obciążenie karty (ms).
pub const WINDOW_MS: f64 = 100.0;
/// Od takiego zajęcia silnika odcinek jest ograniczony przez kartę.
const GPU_BOUND: f32 = 0.92;
/// Odcinki „równe”: tempo w granicach 2 % od środkowego.
const CAP_SPREAD: f32 = 0.02;

/// Co ograniczało grę, w procentach czasu pomiaru.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub gpu: f32,
    /// Reszta czasu: karta miała przerwy.
    pub rest: f32,
    /// Reszta szła stałym tempem (FPS) - limit FPS albo V-Sync.
    pub cap: Option<f32>,
}

impl Limits {
    /// "karta 73 % czasu, procesor 27 %".
    pub fn text(&self) -> String {
        let mut parts = Vec::new();
        if self.gpu >= 0.5 {
            parts.push((self.gpu, crate::trf!("karta graficzna {:.0} % czasu", "graphics card {:.0} % of the time", self.gpu)));
        }
        if self.rest >= 0.5 {
            parts.push((
                self.rest,
                match self.cap {
                    Some(fps) => crate::trf!("limit FPS lub V-Sync (równe {fps:.0} FPS) {:.0} %", "FPS limit or V-Sync (a steady {fps:.0} FPS) {:.0} %", self.rest),
                    None => crate::trf!("procesor lub sama gra {:.0} %", "processor or the game itself {:.0} %", self.rest),
                },
            ));
        }
        parts.sort_by(|a, b| b.0.total_cmp(&a.0));
        parts.into_iter().map(|p| p.1).collect::<Vec<_>>().join(", ")
    }

    pub fn hint() -> &'static str {
        crate::i18n::tr(
            "Pomiar dzieli grę na odcinki po 0,1 s i sprawdza w zdarzeniach Windows, czy karta graficzna pracowała bez przerwy (od 92 % odcinka). Wtedy ogranicza ją karta: pomogą niższe ustawienia grafiki, DLSS/FSR albo podkręcenie karty. Gdy karta miała przerwy, czekała na procesor albo grę: pomogą ustawienia obciążające procesor (tłum, cienie, odległość rysowania), szybszy procesor i pamięć, a niższa rozdzielczość nic nie da. Równe tempo przy wolnej karcie oznacza limit FPS albo V-Sync.",
            "The measurement splits the game into 0.1 s slices and checks in Windows events whether the graphics card worked without a break (from 92 % of a slice). If so, the card is the limit: lower graphics settings, DLSS/FSR or an overclock help. If the card had breaks, it was waiting for the processor or the game: settings that load the processor (crowds, shadows, draw distance) and a faster processor and memory help, while a lower resolution does nothing. A steady pace with a free card means an FPS limit or V-Sync.",
        )
    }
}

impl Judder {
    pub fn text(&self) -> String {
        let about = if self.from_game { "" } else { "≈" };
        crate::trf!("szarpanie ruchu {about}{:.1} ms (1 % najgorszych klatek: {:.1} ms)", "motion judder {about}{:.1} ms (worst 1 % of frames: {:.1} ms)", self.avg_ms, self.p99_ms)
    }

    pub fn hint(&self) -> String {
        let source = if self.from_game {
            crate::i18n::tr(
                "Chwilę w grze podają jej znaczniki NVIDIA Reflex.",
                "The time in the game comes from its NVIDIA Reflex markers.",
            )
        } else {
            crate::i18n::tr(
                "Gra nie podaje tej chwili, więc jest przybliżona końcem poprzedniej klatki (znak ≈). Przy generowaniu klatek ta liczba jest zawyżona.",
                "The game does not report that time, so it is approximated by the end of the previous frame (the ≈ sign). With frame generation this number reads too high.",
            )
        };
        format!(
            "{}\n\n{source}",
            crate::i18n::tr(
                "O ile krok ruchu policzony przez grę różni się od czasu, po którym klatka naprawdę pojawiła się na ekranie. Gdy te kroki się rozjeżdżają, obraz szarpie, nawet jeśli FPS jest wysoki i równy. Im mniej, tym lepiej; porównuj pomiary tej samej gry.",
                "How much the motion step computed by the game differs from the time after which the frame really appeared on screen. When these steps drift apart, the picture judders even if FPS is high and steady. Lower is better; compare runs of the same game.",
            )
        )
    }
}

/// `frames` - koniec każdej klatki (ms od początku) i jej czas; `busy` -
/// zajęcie silnika gry w kolejnych odcinkach `WINDOW_MS` (0-1).
pub fn limits(frames: impl Iterator<Item = (f64, f32)>, busy: &[f32]) -> Option<Limits> {
    let mut windows: HashMap<usize, (f32, u32)> = HashMap::new();
    for (end, ms) in frames {
        // Klatka dłuższa niż odcinek to zacięcie albo wczytywanie.
        if end < 0.0 || ms as f64 >= WINDOW_MS {
            continue;
        }
        let w = windows.entry((end / WINDOW_MS) as usize).or_default();
        w.0 += ms;
        w.1 += 1;
    }
    let (mut gpu, mut rest) = (0u32, Vec::new());
    for (i, (ms, n)) in windows {
        // Odcinek w większości bez klatek (początek, koniec, przerwa).
        if (ms as f64) < WINDOW_MS * 0.5 {
            continue;
        }
        let Some(load) = busy.get(i) else { continue };
        if *load >= GPU_BOUND {
            gpu += 1;
        } else {
            rest.push(1000.0 * n as f32 / ms);
        }
    }
    let total = gpu as f32 + rest.len() as f32;
    // Mniej niż 3 s gry nic nie mówi.
    if total < 30.0 {
        return None;
    }
    rest.sort_by(f32::total_cmp);
    let cap = (rest.len() >= 30)
        .then(|| rest[rest.len() / 2])
        .filter(|mid| rest.iter().filter(|v| (**v - mid).abs() <= mid * CAP_SPREAD).count() * 10 >= rest.len() * 7);
    Some(Limits { gpu: 100.0 * gpu as f32 / total, rest: 100.0 * rest.len() as f32 / total, cap })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_screen_time() {
        let mut f = Flips::default();
        let t = |n| (1u64, n, 2u64);
        // Przez kompozycję (bez wysyłki na kartę): od razu chwila Windows.
        assert_eq!(f.in_frame(7, t(1), 100), vec![(7, 100)]);
        // Stan ramki przed przerwaniem i po nim - zawsze chwila przerwania.
        f.submitted(10, t(2));
        assert!(f.in_frame(7, t(2), 200).is_empty());
        assert_eq!(f.shown(10, 203), Some((7, 203)));
        f.submitted(12, t(3));
        assert_eq!(f.shown(12, 300), None);
        assert_eq!(f.in_frame(7, t(3), 301), vec![(7, 300)]);
        assert_eq!(f.shown(99, 400), None);
        // Przerwanie nigdy nie przychodzi: czwarta klatka zwalnia pierwszą.
        for n in 4..8 {
            f.submitted(n * 2, t(n));
            let out = f.in_frame(7, t(n), n as i64 * 100);
            assert_eq!(out, if n == 7 { vec![(7, 400)] } else { vec![] });
        }
    }

    #[test]
    fn interrupt_event() {
        // Adapter, 1 warstwa, adres, źródło, klatka, 2 wysyłki.
        let mut d = Vec::new();
        d.extend(5u64.to_le_bytes());
        d.extend(1u32.to_le_bytes());
        d.extend(0xABCDu64.to_le_bytes());
        d.extend(0u32.to_le_bytes());
        d.extend(77u32.to_le_bytes());
        d.extend(2u32.to_le_bytes());
        d.extend(((388u64 << 32) | 1).to_le_bytes());
        d.extend((390u64 << 32).to_le_bytes());
        assert_eq!(completed(&d).collect::<Vec<_>>(), [388, 390]);
        assert_eq!(completed(&d[..30]).count(), 0);
        assert_eq!(completed(&[]).count(), 0);
    }

    #[test]
    fn judder_is_game_step_against_screen_step() {
        // Równo na ekranie (10), w grze na przemian 8 i 12: błąd 2 ms.
        let (mut s, mut game, mut screen) = (Steps::default(), 0i64, 0i64);
        for i in 0..300 {
            game += if i % 2 == 0 { 8 } else { 12 };
            screen += 10;
            s.add(game, screen, 1.0, 10_000);
        }
        let j = s.judder(true).unwrap();
        assert!((j.avg_ms - 2.0).abs() < 0.001 && (j.p99_ms - 2.0).abs() < 0.001 && j.from_game);
        // Wczytywanie nie jest szarpaniem.
        let n = s.len();
        s.add(game + 5000, screen + 5000, 1.0, 10_000);
        assert_eq!(s.len(), n);
        // Ten sam rytm w grze i na ekranie: zero, choć klatki są nierówne.
        let mut s = Steps::default();
        let mut t = 0;
        for i in 0..200 {
            t += if i % 2 == 0 { 5 } else { 25 };
            s.add(t, t + 30, 1.0, 10_000);
        }
        assert_eq!(s.judder(false).unwrap().avg_ms, 0.0);
        assert!(Steps::default().judder(false).is_none());
    }

    #[test]
    fn what_limits_the_game() {
        // 100 odcinków po 10 klatek; pierwsze 70 z pełną kartą.
        let even = |ms: f32, n: usize| (1..=n).map(move |i| (i as f64 * ms as f64 - 0.01, ms));
        let busy: Vec<f32> = (0..100).map(|i| if i < 70 { 0.99 } else { 0.6 }).collect();
        let l = limits(even(10.0, 1000), &busy).unwrap();
        assert_eq!((l.gpu.round(), l.rest.round()), (70.0, 30.0));
        // Stałe 100 FPS przy wolnej karcie: limit.
        assert!((l.cap.unwrap() - 100.0).abs() < 0.5);
        // Zmienne tempo przy wolnej karcie: to nie limit.
        let mut t = 0.0;
        let frames: Vec<(f64, f32)> = (0..2000)
            .map(|i| {
                let ms = 8.0 + (i / 37 % 5) as f32 * 2.0;
                t += ms as f64;
                (t, ms)
            })
            .collect();
        let l = limits(frames.iter().copied(), &vec![0.5; 300]).unwrap();
        assert_eq!((l.gpu, l.cap), (0.0, None));
        // Za krótko albo bez danych karty.
        assert!(limits(even(10.0, 100), &[1.0; 10]).is_none());
        assert!(limits(even(10.0, 1000), &[]).is_none());
    }
}
