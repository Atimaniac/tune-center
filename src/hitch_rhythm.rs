//! Zacięcia powtarzające się w równych odstępach (np. co 60 s).
//!
//! Gra zacina się zwykle nieregularnie: przy wczytywaniu świata albo nowych
//! efektach. Równy odstęp oznacza zegar: program w tle, który co pewien czas
//! coś odczytuje (czujniki, listę monitorów), zadanie systemu albo regularny
//! zapis samej gry. Przykład: TikTok LIVE Studio pyta Windows o monitory co
//! 60 s, co na części komputerów zatrzymuje obraz na 50-80 ms.
//!
//! Sposób: każda para zacięć daje możliwy odstęp, a program liczy, ile
//! kolejnych zacięć do niego pasuje. Wynik jest podawany dopiero wtedy, gdy
//! przypadkowe zacięcia o tej samej gęstości dałyby taki układ rzadziej niż
//! raz na tysiąc pomiarów.

use serde::{Deserialize, Serialize};

/// Najkrótszy i najdłuższy rozpoznawany odstęp (s).
const PERIOD: std::ops::RangeInclusive<f64> = 0.8..=900.0;
/// Zacięcia bliższe niż tyle od początku poprzedniej serii to jedno zdarzenie (s).
const MERGE: f64 = 0.3;
/// Najmniej zacięć w równych odstępach.
const MIN_COUNT: usize = 4;
/// Tyle ostatnich zdarzeń jest sprawdzanych.
const MAX_EVENTS: usize = 200;
/// Dopuszczalne prawdopodobieństwo przypadku.
const CHANCE: f64 = 1e-3;

/// Wynik: co ile sekund i ile zacięć pasuje do tego rytmu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rhythm {
    pub period_s: f32,
    pub count: u32,
    /// Przyczyna wspólna dla co najmniej 3/4 tych zacięć, jeśli jest znana.
    #[serde(default)]
    pub cause: Option<crate::fps::Cause>,
}

/// Dopuszczalne odchylenie od odstępu `period` (s): zegary programów w
/// Windows spóźniają się o kilkanaście milisekund i więcej.
fn tolerance(period: f64) -> f64 {
    (0.04 + 0.0035 * period).min(0.5)
}

/// Prawdopodobieństwo (z góry), że wśród `slots` miejsc co najmniej `hits`
/// trafi się przypadkiem, gdy jedno trafia się z prawdopodobieństwem `p`.
fn chance(slots: usize, hits: usize, p: f64) -> f64 {
    let combinations: f64 = (0..hits).map(|i| (slots - i) as f64 / (i + 1) as f64).product();
    combinations * p.powi(hits as i32)
}

/// Szuka równego odstępu w rosnących czasach zacięć (s). Zwraca odstęp i
/// numery pasujących zacięć z `times`.
pub fn find(times: &[f64]) -> Option<(f64, Vec<usize>)> {
    // Serie zacięć tuż po sobie to jedno zdarzenie (pierwsze z serii).
    let mut events: Vec<(f64, usize)> = Vec::new();
    for (i, t) in times.iter().enumerate() {
        if events.last().is_none_or(|(last, _)| t - last >= MERGE) {
            events.push((*t, i));
        }
    }
    let events = &events[events.len().saturating_sub(MAX_EVENTS)..];
    let n = events.len();
    if n < MIN_COUNT {
        return None;
    }
    let span = events[n - 1].0 - events[0].0;
    let pairs = (n * (n - 1) / 2) as f64;
    let mut best: Option<(f64, f64, Vec<usize>)> = None;
    for a in 0..n - MIN_COUNT + 1 {
        for b in a + 1..n {
            let first = events[b].0 - events[a].0;
            if !PERIOD.contains(&first) {
                continue;
            }
            // Za gęsto: przypadkowe zacięcie trafiałoby w co piąte miejsce.
            let p = 1.0 - (-2.0 * tolerance(first) * n as f64 / span).exp();
            if p > 0.2 {
                continue;
            }
            let (mut period, mut last, mut slot, mut missed) = (first, events[b].0, 1usize, 0usize);
            let mut chain = vec![a, b];
            let mut slots = 1usize;
            let mut from = b + 1;
            // Brak dwóch kolejnych zacięć kończy rytm.
            while missed < 2 {
                let want = last + period * (missed + 1) as f64;
                let tol = tolerance(period);
                if want - tol > events[n - 1].0 {
                    break;
                }
                let at = from + events[from..].partition_point(|e| e.0 < want - tol);
                let hit = (at..n).take_while(|i| events[*i].0 <= want + tol).min_by(|x, y| {
                    (events[*x].0 - want).abs().total_cmp(&(events[*y].0 - want).abs())
                });
                slot += 1;
                match hit {
                    Some(i) => {
                        chain.push(i);
                        last = events[i].0;
                        from = i + 1;
                        missed = 0;
                        slots = slot;
                        // Odstęp doprecyzowany całym dotychczasowym rytmem.
                        period = (last - events[a].0) / slot as f64;
                    }
                    None => missed += 1,
                }
            }
            // Co najmniej 3/4 miejsc trafionych: odrzuca połowę i inne
            // ułamki prawdziwego odstępu.
            if chain.len() < MIN_COUNT || (chain.len() - 1) * 4 < slots * 3 {
                continue;
            }
            let odds = pairs * chance(slots - 1, chain.len() - 2, p);
            if odds < CHANCE && best.as_ref().is_none_or(|b| odds < b.0) {
                best = Some((odds, period, chain));
            }
        }
    }
    best.map(|(_, period, chain)| (period, chain.into_iter().map(|i| events[i].1).collect()))
}

/// Przyczyna wspólna dla co najmniej 3/4 zacięć; nieustalona się nie liczy.
pub fn common(causes: Vec<crate::fps::Cause>) -> Option<crate::fps::Cause> {
    let all = causes.len();
    let top = crate::fps::summarize(causes.into_iter()).into_iter().next()?;
    (top.cause != crate::fps::Cause::Unknown && top.count as usize * 4 >= all * 3).then_some(top.cause)
}

/// Odstęp słowami: "60 s", "2,5 s" albo "5 min".
pub fn period_text(s: f32) -> String {
    let text = if s >= 180.0 {
        format!("{:.1} min", s / 60.0).replace(".0 ", " ")
    } else if s >= 10.0 {
        format!("{s:.0} s")
    } else {
        format!("{s:.1} s").replace(".0 ", " ")
    };
    if crate::i18n::tr("pl", "en") == "pl" {
        text.replace('.', ",")
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fps::Cause;

    /// Proste liczby losowe 0..1 (xorshift) - test ma być powtarzalny.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    #[test]
    fn every_minute() {
        let times: Vec<f64> = (0..5).map(|i| 20.0 + 60.0 * i as f64).collect();
        let (period, hits) = find(&times).unwrap();
        assert!((period - 60.0).abs() < 0.01, "{period}");
        assert_eq!(hits, vec![0, 1, 2, 3, 4]);
        // Trzy zacięcia to za mało, żeby mówić o rytmie.
        assert!(find(&times[..3]).is_none());
        assert!(find(&[]).is_none());
    }

    #[test]
    fn late_timer_between_other_hitches() {
        // Zegar spóźnia się o 0-20 ms, jedno zacięcie wypadło, obok zwykłe.
        let mut rng = Rng(7);
        let mut times: Vec<f64> = (0..12).filter(|i| *i != 5).map(|i| 30.0 + 60.0 * i as f64 + rng.next() * 0.02).collect();
        times.extend((0..10).map(|_| rng.next() * 700.0));
        times.sort_by(f64::total_cmp);
        let (period, hits) = find(&times).unwrap();
        assert!((period - 60.0).abs() < 0.1, "{period}");
        assert!(hits.len() >= 11, "{hits:?}");
    }

    #[test]
    fn short_period_and_bursts() {
        // Co 2 s po dwa zacięcia pod rząd - odstęp 2 s, a nie 4 czy 1.
        let times: Vec<f64> = (0..20).flat_map(|i| [2.0 * i as f64, 2.0 * i as f64 + 0.05]).collect();
        let (period, hits) = find(&times).unwrap();
        assert!((period - 2.0).abs() < 0.01, "{period}");
        assert_eq!(hits.len(), 20);
    }

    #[test]
    fn random_hitches_have_no_rhythm() {
        // 3000 pomiarów po 10 minut z przypadkowymi zacięciami, od rzadkich
        // po bardzo częste.
        let mut rng = Rng(12345);
        let mut wrong = 0;
        for run in 0..3000 {
            let n = [5, 10, 20, 50, 120, 400][run % 6];
            let mut times: Vec<f64> = (0..n).map(|_| rng.next() * 600.0).collect();
            times.sort_by(f64::total_cmp);
            wrong += find(&times).is_some() as u32;
        }
        assert!(wrong <= 3, "fałszywe rytmy: {wrong} na 3000");
    }

    #[test]
    fn uneven_but_steady_hitches_have_no_rhythm() {
        // Gra zacina się stale, w odstępach od 0,5 do 1,5 średniego - to nie zegar.
        let mut rng = Rng(777);
        let mut wrong = 0;
        for run in 0..3000 {
            let mean = [1.0, 3.0, 10.0, 30.0, 60.0][run % 5];
            let mut t = 0.0;
            let mut times = Vec::new();
            while t < 600.0 {
                t += mean * (0.5 + rng.next());
                times.push(t);
            }
            wrong += find(&times).is_some() as u32;
        }
        println!("{wrong} na 3000");
        assert!(wrong <= 15, "fałszywe rytmy: {wrong} na 3000");
    }

    #[test]
    fn shared_cause() {
        let app = Cause::Starved("a.exe".into());
        assert_eq!(common(vec![app.clone(), app.clone(), app.clone(), Cause::Unknown]), Some(app.clone()));
        assert_eq!(common(vec![app.clone(), app, Cause::Unknown, Cause::Paging]), None);
        assert_eq!(common(vec![Cause::Unknown; 4]), None);
        assert_eq!(common(Vec::new()), None);
    }

    #[test]
    fn worst_case_is_fast() {
        let mut rng = Rng(99);
        let mut times: Vec<f64> = (0..5000).map(|_| rng.next() * 7200.0).collect();
        times.sort_by(f64::total_cmp);
        let start = std::time::Instant::now();
        find(&times);
        let ms = start.elapsed().as_millis();
        println!("{ms} ms");
        assert!(ms < 500, "{ms} ms");
    }
}
