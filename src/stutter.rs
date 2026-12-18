//! Dodatkowa diagnostyka zacięć z pomiaru FPS (metody opisane w Windows
//! Performance Toolkit i dokumentacji DXGI):
//!
//! - **Czekanie wątków gry na procesor („ready time”)**: zdarzenia jądra
//!   ReadyThread (wątek gotowy do pracy) i CSwitch (wątek dostał procesor).
//!   Długie czekanie oznacza, że procesor był zajęty przez inny wątek - z
//!   CSwitch wiadomo który (poprzedni wątek na tym rdzeniu) - albo rdzeń
//!   budził się z głębokiego stanu uśpienia (poprzedni wątek to wątek
//!   bezczynności, z numerem stanu C).
//! - **Powtórzone i pominięte odświeżenia ekranu**: odstępy między klatkami
//!   pokazanymi na ekranie w wielokrotnościach okresu odświeżania; gdy gra
//!   zwykle nadąża za ekranem, klatka trzymana 2+ odświeżenia to pominięte
//!   odświeżenie (algorytm wykrywania „glitch” z dokumentacji DXGI).
//! - **DPC/ISR w 100 ms przed zacięciem**: procedury sterowników od 1 ms tuż
//!   przed długą klatką (zalecenie analizy DPC/ISR w WPA).
//!
//! Wszystko to sama obserwacja zdarzeń Windows - nic nie trafia do gry.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Najkrótsze czekanie zapisywane do analizy (ms) - krótsze to zwykła praca systemu.
pub const WAIT_MS: f32 = 1.0;
/// Wątek bezczynności (rdzeń nic nie robił).
pub const IDLE: u32 = 0;
/// Najkrótsze czekanie wątku na zdarzenie (I/O, inny wątek) zapisywane do analizy (ms).
pub const BLOCK_MS: f32 = 4.0;
/// Proces wątku, który zniknął, zanim udało się go ustalić.
const ENDED: u32 = u32::MAX;

/// Ostatnie wątki na jednym rdzeniu: kto i w jakim czasie na nim działał.
#[derive(Clone, Default)]
pub struct Core {
    runs: [(u32, i64, i64); 16],
    next: usize,
    /// Początek pracy obecnego wątku.
    since: i64,
}

impl Core {
    /// W chwili `at` wątek `old` oddał rdzeń następnemu. Zwraca, jak długo na nim działał.
    pub fn switched(&mut self, old: u32, at: i64) -> i64 {
        let ran = if self.since != 0 { (at - self.since).max(0) } else { 0 };
        if self.since != 0 {
            self.runs[self.next] = (old, self.since, at);
            self.next = (self.next + 1) % self.runs.len();
        }
        self.since = at;
        ran
    }

    /// Wątek, który najdłużej zajmował rdzeń od `from` do `to`.
    pub fn holder(&self, from: i64, to: i64) -> Option<u32> {
        let mut best: Option<(i64, u32)> = None;
        for (tid, ..) in self.runs {
            let time: i64 = self.runs.iter().filter(|r| r.0 == tid).map(|r| (r.2.min(to) - r.1.max(from)).max(0)).sum();
            if time > 0 && best.is_none_or(|b| time > b.0) {
                best = Some((time, tid));
            }
        }
        best.map(|b| b.1)
    }
}

/// Limit zapisanych zdarzeń jednego rodzaju (pomiar może trwać godzinami).
const CAP: usize = 500_000;

/// Jedno długie czekanie wątku na procesor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wait {
    /// Chwila, w której wątek dostał procesor (tiki licznika).
    pub at: i64,
    pub ms: f32,
    pub tid: u32,
    /// Wątek, który najdłużej zajmował rdzeń w czasie tego czekania (0 - rdzeń
    /// był bezczynny).
    pub taker: u32,
    /// Stan uśpienia rdzenia przed przełączeniem (C0, C1...), gdy był bezczynny.
    pub cstate: u8,
    /// Procesy (0 - jeszcze nieustalone).
    pub pid: u32,
    pub taker_pid: u32,
}

/// Wątek czekał na zdarzenie (oddał procesor) i został wybudzony.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    /// Chwila wybudzenia (tiki) i czas czekania.
    pub at: i64,
    pub ms: f32,
    pub tid: u32,
    /// Powód czekania (KWAIT_REASON) z przełączenia kontekstu.
    pub reason: u8,
    /// Wątek, który go wybudził (0 - przerwanie albo procedura DPC: zegar,
    /// koniec pracy karty, dysku, sieci).
    pub waker: u32,
    /// Proces wątku wybudzającego (4 i 0 - jądro systemu).
    pub readier: u32,
    /// Proces czekającego wątku (0 - jeszcze nieustalony).
    pub pid: u32,
}

/// Odcinek pomiaru: najbardziej zajęte wątki procesów.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub from: i64,
    pub to: i64,
    /// Procesy z wątkiem zajmującym co najmniej pół rdzenia: (proces, udział rdzenia).
    pub busy: Vec<(u32, f32)>,
}

/// Długie procedury DPC/ISR z rodzajem i rdzeniem (od 1 ms).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dpc {
    pub end: i64,
    pub ms: f32,
    pub routine: u64,
    /// 0 - DPC wątkowe, 1 - ISR, 2 - DPC, 3 - DPC zegara.
    pub kind: u8,
    pub cpu: u16,
}

/// Zdarzenia harmonogramu i ekranu zebrane w trakcie pomiaru.
#[derive(Default)]
pub struct Sched {
    pub waits: Vec<Wait>,
    /// Ile wpisów `waits` ma już ustalone procesy.
    resolved: usize,
    /// Nazwy procesów (z migawek systemu w trakcie pomiaru).
    pub names: HashMap<u32, String>,
    pub dpcs: Vec<Dpc>,
    /// Czasy pokazania klatek na ekranie, po procesie.
    shown: HashMap<u32, Vec<i64>>,
    pub blocks: Vec<Block>,
    blocks_resolved: usize,
    pub samples: Vec<Sample>,
    /// Praca wątków oddających klatki: od, do, wątek (odcinki od 1 ms).
    runs: Vec<(i64, i64, u32)>,
    /// Wątki, które oddawały klatki procesu, i ile ich oddały.
    presenters: HashMap<u32, HashMap<u32, u32>>,
    /// Czas pracy tych wątków na każdym procesorze logicznym (tiki).
    placed: HashMap<u32, [i64; 64]>,
    /// Odcinki pracy tych wątków: od, do, wątek, procesor logiczny.
    core_runs: Vec<(i64, i64, u32, u16)>,
}

/// Co robił wątek gry oddający klatki w czasie zacięcia.
#[derive(Clone, Debug, PartialEq)]
pub enum Own {
    /// Liczył przez co najmniej 60 % klatki.
    Worked,
    /// Co najmniej połowę klatki czekał na inny wątek tej samej gry.
    Waited,
    /// Co najmniej połowę klatki czekał na inny program.
    For(String),
}

/// Dopisuje na koniec; przy limicie `cap` znika starsza połowa, więc długi
/// pomiar zawsze ma najnowsze zdarzenia. Zwraca liczbę usuniętych.
pub fn push_recent<T>(list: &mut Vec<T>, item: T, cap: usize) -> usize {
    let drop = if list.len() >= cap { (cap / 2).max(1).min(list.len()) } else { 0 };
    list.drain(..drop);
    list.push(item);
    drop
}

impl Sched {
    pub fn wait(&mut self, w: Wait) {
        self.resolved = self.resolved.saturating_sub(push_recent(&mut self.waits, w, CAP));
    }

    pub fn block(&mut self, b: Block) {
        self.blocks_resolved = self.blocks_resolved.saturating_sub(push_recent(&mut self.blocks, b, CAP));
    }

    pub fn sample(&mut self, s: Sample) {
        push_recent(&mut self.samples, s, CAP);
    }

    pub fn dpc(&mut self, d: Dpc) {
        if d.ms >= 1.0 {
            push_recent(&mut self.dpcs, d, CAP);
        }
    }

    /// Wątek `tid` oddał klatkę procesu `pid`.
    pub fn presented(&mut self, pid: u32, tid: u32) {
        let threads = self.presenters.entry(pid).or_default();
        if threads.len() < 64 || threads.contains_key(&tid) {
            *threads.entry(tid).or_default() += 1;
        }
    }

    /// Wątki oddające klatki działały na procesorach: (wątek, procesor, tiki,
    /// koniec odcinka).
    pub fn placed(&mut self, runs: &[(u32, u16, i64, i64)]) {
        for (tid, cpu, ticks, end) in runs {
            push_recent(&mut self.core_runs, (end - ticks, *end, *tid, *cpu), CAP * 2);
            if let Some(v) = self.placed.entry(*tid).or_insert([0; 64]).get_mut(*cpu as usize) {
                *v += ticks;
            }
        }
    }

    /// Jaką część czasu główny wątek gry `pid` (oddający klatki) działał na
    /// procesorach `cores`; `None`, gdy działał za krótko.
    pub fn on_cores(&self, pid: u32, cores: &[u16], ticks_per_ms: f64) -> Option<f32> {
        let tid = self.presenters.get(&pid)?.iter().max_by_key(|(tid, n)| (**n, **tid)).map(|(tid, _)| *tid)?;
        let time = self.placed.get(&tid)?;
        let total: i64 = time.iter().sum();
        if (total as f64) < 1000.0 * ticks_per_ms {
            return None;
        }
        let on: i64 = cores.iter().filter_map(|c| time.get(*c as usize)).sum();
        Some(on as f32 / total as f32)
    }

    /// Główny wątek gry `pid` (ten, który oddał najwięcej klatek).
    pub fn main_thread(&self, pid: u32) -> Option<u32> {
        self.presenters.get(&pid)?.iter().max_by_key(|(tid, n)| (**n, **tid)).map(|(tid, _)| *tid)
    }

    /// Praca głównego wątku gry w oknie: łączny czas (tiki) i część tego
    /// czasu na rdzeniach energooszczędnych (E); `classes` - klasy wydajności
    /// procesorów logicznych.
    pub fn efficiency_share(&self, pid: u32, start: i64, end: i64, classes: &[u8]) -> Option<(i64, f32)> {
        let tid = self.main_thread(pid)?;
        let (mut all, mut slow) = (0i64, 0i64);
        let from = self.core_runs.partition_point(|r| r.1 < start);
        for r in self.core_runs[from..].iter().filter(|r| r.2 == tid && r.0 <= end) {
            let t = r.1.min(end) - r.0.max(start);
            if t > 0 {
                all += t;
                if crate::irq::core_kind(classes, r.3) == Some('E') {
                    slow += t;
                }
            }
        }
        (all > 0).then(|| (all, slow as f32 / all as f32))
    }

    /// Ile razy główny wątek gry przeszedł w oknie między procesorami bloku
    /// `block` a pozostałymi (np. między blokami rdzeni CCD w Ryzenie).
    pub fn block_switches(&self, pid: u32, start: i64, end: i64, block: &[u16]) -> usize {
        let Some(tid) = self.main_thread(pid) else { return 0 };
        let from = self.core_runs.partition_point(|r| r.1 < start);
        let inside: Vec<bool> = self.core_runs[from..].iter().filter(|r| r.2 == tid && r.0 <= end).map(|r| block.contains(&r.3)).collect();
        inside.windows(2).filter(|w| w[0] != w[1]).count()
    }

    /// Czekania głównego wątku gry w oknie: (czas w oknie w tikach, czy
    /// obudziło go przerwanie, powód, długość czekania w ms), najdłuższe pierwsze.
    pub fn main_blocks(&self, pid: u32, start: i64, end: i64, ticks_per_ms: f64) -> Vec<(i64, bool, u8, f32)> {
        let Some(tid) = self.main_thread(pid) else { return Vec::new() };
        let mut out: Vec<(i64, bool, u8, f32)> = self
            .blocks
            .iter()
            .filter(|b| b.tid == tid)
            .filter_map(|b| {
                let from = b.at - (b.ms as f64 * ticks_per_ms) as i64;
                let t = b.at.min(end) - from.max(start);
                (t > 0).then_some((t, b.waker == 0, b.reason, b.ms))
            })
            .collect();
        out.sort_by_key(|b| std::cmp::Reverse(b.0));
        out
    }

    /// Wątek oddający klatki pracował od `from` do `to`.
    pub fn ran(&mut self, from: i64, to: i64, tid: u32) {
        push_recent(&mut self.runs, (from, to, tid), CAP);
    }

    /// Co robił wątek gry oddający klatki w oknie zacięcia; `None` - brak
    /// danych albo czekał na sprzęt i jądro.
    pub fn own(&self, pid: u32, start: i64, end: i64, ticks_per_ms: f64) -> Option<Own> {
        let tid = self.presenters.get(&pid)?.iter().max_by_key(|(tid, n)| (**n, **tid)).map(|(tid, _)| *tid)?;
        let span = end - start;
        if span <= 0 {
            return None;
        }
        let overlap = |from: i64, to: i64| (to.min(end) - from.max(start)).max(0);
        let worked: i64 = self.runs.iter().filter(|r| r.2 == tid).map(|r| overlap(r.0, r.1)).sum();
        if worked * 10 >= span * 6 {
            return Some(Own::Worked);
        }
        let mut by: HashMap<u32, i64> = HashMap::new();
        for b in self.blocks.iter().filter(|b| b.tid == tid && b.pid == pid && b.reason != SLEEP && b.readier > 4) {
            *by.entry(b.readier).or_default() += overlap(b.at - (b.ms as f64 * ticks_per_ms) as i64, b.at);
        }
        let (who, waited) = by.into_iter().max_by_key(|(p, t)| (*t, *p))?;
        (waited * 2 >= span).then(|| if who == pid { Own::Waited } else { Own::For(self.name(who)) })
    }

    /// Klatka procesu `pid` pokazana na ekranie w chwili `at`.
    pub fn shown(&mut self, pid: u32, at: i64) {
        push_recent(self.shown.entry(pid).or_default(), at, CAP);
    }

    /// Przypisuje nowe czekania do procesów (`threads`: wątek -> proces) i
    /// zapamiętuje nazwy procesów.
    pub fn resolve(&mut self, threads: &HashMap<u32, u32>, names: impl Iterator<Item = (u32, String)>) {
        for (pid, name) in names {
            self.names.insert(pid, name);
        }
        for w in &mut self.waits[self.resolved..] {
            w.pid = threads.get(&w.tid).copied().unwrap_or(0);
            w.taker_pid = if w.taker == IDLE { 0 } else { threads.get(&w.taker).copied().unwrap_or(ENDED) };
        }
        self.resolved = self.waits.len();
        for b in &mut self.blocks[self.blocks_resolved..] {
            b.pid = threads.get(&b.tid).copied().unwrap_or(0);
            b.readier = if b.waker == 0 { 0 } else { threads.get(&b.waker).copied().unwrap_or(0) };
        }
        self.blocks_resolved = self.blocks.len();
    }

    pub fn name(&self, pid: u32) -> String {
        if pid == ENDED {
            return crate::i18n::tr("program już zakończony", "a program that has ended").to_owned();
        }
        self.names.get(&pid).cloned().unwrap_or_else(|| format!("PID {pid}"))
    }
}

/// Kto zabrał procesor wątkom gry w oknie `[from, to]` i na jak długo:
/// najdłuższe czekanie, suma i proces z największym udziałem (`None` - rdzeń
/// był bezczynny i budził się). Własne wątki gry nie są liczone jako winne.
pub fn starved(s: &Sched, pid: u32, from: i64, to: i64) -> Option<(f32, f32, Option<String>, u8)> {
    let mut longest = 0.0f32;
    let mut total = 0.0f32;
    let mut by: HashMap<u32, f32> = HashMap::new();
    let mut deepest = 0u8;
    for w in s.waits.iter().filter(|w| w.pid == pid && w.at >= from && w.at <= to && w.taker_pid != pid) {
        longest = longest.max(w.ms);
        total += w.ms;
        *by.entry(w.taker_pid).or_default() += w.ms;
        if w.taker == IDLE {
            deepest = deepest.max(w.cstate);
        }
    }
    if total <= 0.0 {
        return None;
    }
    let (who, _) = by.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))?;
    Some((longest, total, (who != 0).then(|| s.name(who)), deepest))
}

/// Procedury DPC/ISR od 1 ms w ciągu `lookback` tików przed oknem `[from, to]`
/// i w nim: (najdłuższa w ms, adres jej procedury, suma ms).
pub fn dpcs_before(s: &Sched, from: i64, to: i64, lookback: i64) -> Option<(f32, u64, f32)> {
    let near: Vec<&Dpc> = s.dpcs.iter().filter(|d| d.end >= from - lookback && d.end <= to).collect();
    let longest = near.iter().max_by(|a, b| a.ms.total_cmp(&b.ms))?;
    Some((longest.ms, longest.routine, near.iter().map(|d| d.ms).sum()))
}

/// Klatki gry na ekranie w okresach odświeżania.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Refresh {
    /// Okres odświeżania ekranu (ms).
    pub period_ms: f32,
    /// Liczba odstępów między pokazanymi klatkami.
    pub frames: u32,
    /// Ile odświeżeń zwykle trwa jedna klatka gry (mediana; 1 - gra nadąża).
    pub typical: u32,
    /// Klatki trzymane na ekranie dłużej niż zwykle (powtórzone).
    pub repeated: u32,
    /// Odświeżenia ekranu bez nowej klatki ponad zwykły rytm gry.
    pub missed: u32,
}

/// Rytm klatek pokazanych na ekranie: `shown` - czasy pokazania (tiki),
/// `period` - okres odświeżania w tikach. Każdy odstęp to k = zaokrąglona
/// liczba okresów; zwykły rytm to mediana k, a pominięte odświeżenia to
/// suma (k - zwykłe) dla odstępów dłuższych od zwykłego.
pub fn refresh(shown: &[i64], period: f64, period_ms: f32) -> Option<Refresh> {
    if shown.len() < 30 || period <= 0.0 {
        return None;
    }
    let ks: Vec<u32> = shown
        .windows(2)
        .map(|w| (w[1] - w[0]) as f64 / period)
        .filter(|k| *k > 0.25 && *k < 120.0)
        .map(|k| k.round().max(1.0) as u32)
        .collect();
    if ks.len() < 30 {
        return None;
    }
    let mut sorted = ks.clone();
    sorted.sort_unstable();
    let typical = sorted[sorted.len() / 2];
    let (mut repeated, mut missed) = (0u32, 0u32);
    for k in ks.iter().filter(|k| **k > typical) {
        repeated += 1;
        missed += k - typical;
    }
    Some(Refresh { period_ms, frames: ks.len() as u32, typical, repeated, missed })
}

/// Podsumowanie diagnostyki pomiaru (zapisywane w historii).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Czekanie wątków gry na procesor: łącznie (ms), najdłuższe (ms).
    pub wait_total_ms: f32,
    pub wait_longest_ms: f32,
    /// Procesy, które najdłużej zajmowały procesor gotowym wątkom gry
    /// (nazwa, ms); "" - rdzeń budził się z uśpienia.
    pub takers: Vec<(String, f32)>,
    /// Najgłębszy stan uśpienia rdzenia, z którego budził się wątek gry.
    pub deepest_cstate: u8,
    /// Zacięcia z DPC/ISR od 1 ms w 100 ms przed nimi, najdłuższa (ms) i sterownik.
    pub dpc_hitches: u32,
    pub dpc_longest_ms: f32,
    pub dpc_driver: String,
    pub refresh: Option<Refresh>,
    /// Najdłuższe czekanie wątku gry na zdarzenie w zacięciach: ms, powód
    /// (KWAIT_REASON) i kto wybudził ("" - jądro systemu, "*" - sama gra).
    #[serde(default)]
    pub block_ms: f32,
    #[serde(default)]
    pub block_reason: u8,
    #[serde(default)]
    pub block_by: String,
    /// Najbardziej zajęty wątek gry: szczyt (udział rdzenia) i udział odcinków
    /// pomiaru z wątkiem zajętym w co najmniej 90 % (gra ograniczona jednym wątkiem).
    #[serde(default)]
    pub thread_peak: f32,
    #[serde(default)]
    pub thread_bound_pct: f32,
}

/// Podsumowanie całego pomiaru gry `pid`; `hitches` - (koniec, ms) długich
/// klatek, `ticks_per_ms` - przelicznik, `period` - okres odświeżania (tiki),
/// `driver` - nazwa sterownika z adresu procedury.
pub fn report(s: &Sched, pid: u32, hitches: &[(i64, f32)], ticks_per_ms: f64, period: f64, period_ms: f32, driver: &dyn Fn(u64) -> String) -> Report {
    let mut r = Report::default();
    let mut takers: HashMap<u32, f32> = HashMap::new();
    for w in s.waits.iter().filter(|w| w.pid == pid && w.taker_pid != pid) {
        r.wait_total_ms += w.ms;
        r.wait_longest_ms = r.wait_longest_ms.max(w.ms);
        *takers.entry(w.taker_pid).or_default() += w.ms;
        if w.taker == IDLE {
            r.deepest_cstate = r.deepest_cstate.max(w.cstate);
        }
    }
    let mut list: Vec<(String, f32)> = takers.into_iter().map(|(p, ms)| (if p == 0 { String::new() } else { s.name(p) }, ms)).collect();
    list.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    list.truncate(5);
    r.takers = list;
    let lookback = (100.0 * ticks_per_ms) as i64;
    let mut longest_routine = 0u64;
    for (end, ms) in hitches {
        let from = end - ((*ms as f64 + 2.0) * ticks_per_ms) as i64;
        if let Some((longest, routine, _)) = dpcs_before(s, from, *end, lookback) {
            r.dpc_hitches += 1;
            if longest > r.dpc_longest_ms {
                r.dpc_longest_ms = longest;
                longest_routine = routine;
            }
        }
    }
    if r.dpc_hitches > 0 {
        r.dpc_driver = driver(longest_routine);
    }
    r.refresh = s.shown.get(&pid).and_then(|v| refresh(v, period, period_ms));
    // Na co czekały wątki gry w oknach zacięć (bez zwykłego uśpienia).
    let window = |end: i64, ms: f32| (end - ((ms as f64 + 2.0) * ticks_per_ms) as i64, end);
    let mut best: Option<&Block> = None;
    // Zacięcia są w kolejności czasu, więc okno znajduje wyszukiwanie połówkowe
    // (pełne porównanie zacięć z czekaniami rosłoby z kwadratem czasu pomiaru).
    for b in s.blocks.iter().filter(|b| b.pid == pid && b.reason != SLEEP) {
        let i = hitches.partition_point(|h| h.0 < b.at);
        let inside = hitches.get(i).is_some_and(|(end, ms)| window(*end, *ms).0 <= b.at);
        if inside && best.is_none_or(|x| b.ms > x.ms) {
            best = Some(b);
        }
    }
    if let Some(b) = best {
        r.block_ms = b.ms;
        r.block_reason = b.reason;
        r.block_by = if b.readier == pid { "*".into() } else if b.readier <= 4 { String::new() } else { s.name(b.readier) };
    }
    // Wątek gry zajmujący cały rdzeń.
    let loads: Vec<f32> = s.samples.iter().filter_map(|x| x.busy.iter().find(|(p, _)| *p == pid).map(|(_, l)| *l)).collect();
    if !s.samples.is_empty() {
        r.thread_peak = loads.iter().copied().fold(0.0, f32::max);
        r.thread_bound_pct = loads.iter().filter(|l| **l >= 0.9).count() as f32 * 100.0 / s.samples.len() as f32;
    }
    r
}

/// Powód czekania „uśpienie” (DelayExecution, np. ogranicznik klatek) - zwykły, pomijany.
pub const SLEEP: u8 = 4;

/// Powód czekania wątku po ludzku (KWAIT_REASON).
pub fn reason_text(reason: u8) -> &'static str {
    use crate::i18n::tr;
    match reason {
        2 | 9 => tr("doczytywanie pamięci z dysku", "paging memory in from disk"),
        3 | 10 => tr("przydział pamięci jądra", "kernel memory allocation"),
        4 | 11 => tr("uśpienie (Sleep)", "sleep"),
        6 | 13 => tr("obiekt synchronizacji (zdarzenie, inny wątek, karta graficzna)", "a synchronization object (event, another thread, the GPU)"),
        15 => tr("kolejka zadań (wejście/wyjście, pula wątków)", "a work queue (I/O, thread pool)"),
        5 | 12 => tr("wstrzymanie wątku", "thread suspension"),
        _ => tr("inne zdarzenie systemowe", "another system event"),
    }
}

/// Okres odświeżania głównego ekranu w ms (`None` - brak odczytu).
#[cfg(windows)]
pub fn refresh_period_ms() -> Option<f32> {
    use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS};
    let mut mode = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    // SAFETY: odczyt bieżącego trybu głównego ekranu do własnej struktury.
    let ok = unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool();
    (ok && mode.dmDisplayFrequency > 1).then(|| 1000.0 / mode.dmDisplayFrequency as f32)
}

#[cfg(not(windows))]
pub fn refresh_period_ms() -> Option<f32> {
    None
}

/// Opis do jednego wiersza pod wynikami pomiaru; puste - nic do pokazania.
pub fn line(r: &Report) -> String {
    let mut parts = Vec::new();
    if r.wait_longest_ms >= 2.0 {
        let who = r.takers.first().map(|(n, _)| if n.is_empty() { crate::i18n::tr("wybudzanie rdzenia", "core wake-up").to_owned() } else { n.clone() });
        parts.push(crate::trf!(
            "czekanie gry na procesor: najdłużej {:.1} ms{}",
            "game waiting for the CPU: longest {:.1} ms{}",
            r.wait_longest_ms,
            who.map(|w| crate::trf!(" (najczęściej: {w})", " (mostly: {w})")).unwrap_or_default()
        ));
    }
    if let Some(f) = r.refresh.filter(|f| f.missed > 0) {
        parts.push(crate::trf!("pominięte odświeżenia ekranu: {}", "missed display refreshes: {}", f.missed));
    }
    if r.block_ms >= 8.0 {
        parts.push(crate::trf!("w zacięciach gra czekała {:.0} ms na: {}", "in hitches the game waited {:.0} ms for: {}", r.block_ms, reason_text(r.block_reason)));
    }
    if r.thread_bound_pct >= 20.0 {
        parts.push(crate::trf!("gra ograniczona jednym wątkiem ({:.0}% czasu)", "game limited by one thread ({:.0}% of the time)", r.thread_bound_pct));
    }
    if r.dpc_hitches > 0 {
        parts.push(crate::trf!(
            "DPC/ISR przed zacięciami: {} (najdłuższa {:.1} ms, {})",
            "DPC/ISR before hitches: {} (longest {:.1} ms, {})",
            r.dpc_hitches,
            r.dpc_longest_ms,
            r.dpc_driver
        ));
    }
    parts.join("  ·  ")
}

/// Wyjaśnienie do podpowiedzi.
pub fn hint(r: &Report) -> String {
    use crate::i18n::tr;
    let mut lines = Vec::new();
    lines.push(crate::trf!(
        "Czekanie wątków gry na procesor (gotowe do pracy, a rdzeń zajęty): łącznie {:.0} ms, najdłużej {:.1} ms.",
        "Game threads waiting for the CPU (ready to run while the core was busy): {:.0} ms in total, longest {:.1} ms.",
        r.wait_total_ms,
        r.wait_longest_ms
    ));
    for (name, ms) in &r.takers {
        if name.is_empty() {
            lines.push(crate::trf!(
                "  rdzeń budził się z uśpienia (najgłębiej C{}): {:.0} ms",
                "  the core was waking from sleep (deepest C{}): {:.0} ms",
                r.deepest_cstate,
                ms
            ));
        } else {
            lines.push(format!("  {name}: {ms:.0} ms"));
        }
    }
    if let Some(f) = r.refresh {
        lines.push(if f.typical <= 1 {
            crate::trf!(
                "Ekran ({:.1} ms na odświeżenie): gra zwykle nadąża; klatki trzymane dłużej: {}, pominięte odświeżenia: {} z {} klatek.",
                "Display ({:.1} ms per refresh): the game usually keeps up; frames held longer: {}, missed refreshes: {} of {} frames.",
                f.period_ms,
                f.repeated,
                f.missed,
                f.frames
            )
        } else {
            crate::trf!(
                "Ekran ({:.1} ms na odświeżenie): gra zwykle pokazuje nową klatkę co {} odświeżenia; klatki trzymane dłużej: {}, pominięte odświeżenia ponad ten rytm: {}.",
                "Display ({:.1} ms per refresh): the game usually shows a new frame every {} refreshes; frames held longer: {}, refreshes missed beyond that rhythm: {}.",
                f.period_ms,
                f.typical,
                f.repeated,
                f.missed
            )
        });
    }
    if r.dpc_hitches > 0 {
        lines.push(crate::trf!(
            "Zacięcia, przed którymi (do 100 ms) sterownik pracował w DPC/ISR co najmniej 1 ms: {}; najdłużej {:.1} ms - {}.",
            "Hitches preceded (within 100 ms) by a driver running a DPC/ISR for 1 ms or more: {}; longest {:.1} ms - {}.",
            r.dpc_hitches,
            r.dpc_longest_ms,
            r.dpc_driver
        ));
    }
    if r.block_ms > 0.0 {
        let by = match r.block_by.as_str() {
            "" => tr("jądro systemu (zakończone wejście/wyjście, zegar, sterownik)", "the system kernel (completed I/O, a timer, a driver)").to_owned(),
            "*" => tr("inny wątek gry", "another game thread").to_owned(),
            name => name.to_owned(),
        };
        lines.push(crate::trf!(
            "Najdłuższe czekanie wątku gry na zdarzenie w trakcie zacięć: {:.1} ms - powód: {}; wybudził: {by}.",
            "The longest game thread wait for an event during hitches: {:.1} ms - reason: {}; woken by: {by}.",
            r.block_ms,
            reason_text(r.block_reason)
        ));
    }
    if r.thread_peak > 0.0 {
        lines.push(crate::trf!(
            "Najbardziej zajęty wątek gry: do {:.0}% rdzenia; w {:.0}% pomiaru co najmniej 90 % - wtedy gra czeka na jeden rdzeń i więcej rdzeni nie pomoże, pomaga szybszy rdzeń (taktowanie, pamięć podręczna).",
            "The busiest game thread: up to {:.0}% of a core; at least 90% for {:.0}% of the run - then the game waits for one core and more cores will not help, a faster core does (clock, cache).",
            r.thread_peak * 100.0,
            r.thread_bound_pct
        ));
    }
    lines.push(
        tr(
            "Dane z Windows (przełączenia wątków, klatki na ekranie, DPC) - metody z Windows Performance Toolkit. Nic nie jest dodawane do gry. Przy G-SYNC/FreeSync odstępy klatek nie są wielokrotnościami odświeżania, więc „pominięte odświeżenia” liczą się tylko przy stałym odświeżaniu.",
            "Data from Windows (thread switches, frames on screen, DPCs) - methods from the Windows Performance Toolkit. Nothing is added to the game. With G-SYNC/FreeSync frame gaps are not multiples of the refresh, so \"missed refreshes\" count only with a fixed refresh rate.",
        )
        .to_owned(),
    );
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_and_takers() {
        let mut s = Sched::default();
        // Gra (pid 10, wątki 1-2), inny program (pid 20, wątek 5), bezczynność.
        s.wait(Wait { at: 100, ms: 6.0, tid: 1, taker: 5, cstate: 0, pid: 0, taker_pid: 0 });
        s.wait(Wait { at: 110, ms: 2.0, tid: 2, taker: IDLE, cstate: 3, pid: 0, taker_pid: 0 });
        s.wait(Wait { at: 120, ms: 9.0, tid: 1, taker: 2, cstate: 0, pid: 0, taker_pid: 0 });
        let threads: HashMap<u32, u32> = [(1, 10), (2, 10), (5, 20)].into();
        s.resolve(&threads, [(20, "obs64.exe".to_owned())].into_iter());
        // Czekanie na własny wątek gry się nie liczy.
        let (longest, total, who, deepest) = starved(&s, 10, 0, 200).unwrap();
        assert_eq!((longest, total, who.as_deref(), deepest), (6.0, 8.0, Some("obs64.exe"), 3));
        let r = report(&s, 10, &[], 1.0, 0.0, 0.0, &|_| String::new());
        assert_eq!(r.takers[0], ("obs64.exe".to_owned(), 6.0));
        assert_eq!(r.takers[1], (String::new(), 2.0));
        assert!(starved(&s, 10, 130, 200).is_none());
    }

    #[test]
    fn blocks_clock_and_threads() {
        let mut s = Sched::default();
        // Gra (pid 10, wątek 1): zacięcie 50 ms kończące się w 1000 (1 tik = 1 ms).
        s.block(Block { at: 990, ms: 30.0, tid: 1, reason: 13, waker: 99, readier: 0, pid: 0 });
        s.block(Block { at: 995, ms: 40.0, tid: 1, reason: SLEEP, waker: 1, readier: 0, pid: 0 });
        s.block(Block { at: 100, ms: 90.0, tid: 1, reason: 13, waker: 99, readier: 0, pid: 0 });
        s.resolve(&[(1, 10), (99, 4)].into(), std::iter::empty());
        s.sample(Sample { from: 900, to: 1000, busy: vec![(10, 0.97)] });
        s.sample(Sample { from: 0, to: 500, busy: vec![(10, 0.6)] });
        let r = report(&s, 10, &[(1000, 50.0)], 1.0, 0.0, 0.0, &|_| String::new());
        // Uśpienie się nie liczy; czekanie poza zacięciem też nie.
        assert_eq!((r.block_ms, r.block_reason, r.block_by.as_str()), (30.0, 13, ""));
        assert_eq!((r.thread_peak, r.thread_bound_pct), (0.97, 50.0));
        assert!(line(&r).contains("50"));
    }

    #[test]
    fn main_thread_on_the_games_cores() {
        let mut s = Sched::default();
        for _ in 0..10 {
            s.presented(7, 70);
        }
        s.presented(7, 71);
        // 1 tik = 1 ms: 3 s na rdzeniach gry (0, 1), 1 s na innym; drugi wątek się nie liczy.
        s.placed(&[(70, 0, 2000, 2000), (70, 1, 1000, 3000), (70, 20, 1000, 4000), (71, 20, 9000, 9000), (70, 99, 5, 4005)]);
        // Przejścia między blokiem rdzeni 0-1 a resztą: 0 -> 1 -> 20 -> 99 = jedno (1 -> 20).
        assert_eq!(s.block_switches(7, 0, 5000, &[0, 1]), 1);
        // Rdzenie 0-1 to P, 20 to E: w oknie 2500-4000 wątek pracował 1500 tików, w tym 1000 na E.
        let mut classes = vec![1u8; 21];
        classes[20] = 0;
        let (all, share) = s.efficiency_share(7, 2500, 4000, &classes).unwrap();
        assert_eq!(all, 1500);
        assert!((share - 2.0 / 3.0).abs() < 1e-4);
        assert_eq!(s.efficiency_share(7, 2500, 4000, &[1; 21]).map(|x| x.1), Some(0.0));
        assert_eq!(s.on_cores(7, &[0, 1], 1.0), Some(0.75));
        assert_eq!(s.on_cores(7, &[0, 1], 10.0), None);
        assert_eq!(s.on_cores(8, &[0, 1], 1.0), None);
        let mut c = Core::default();
        assert_eq!((c.switched(5, 100), c.switched(6, 130)), (0, 30));
    }

    #[test]
    fn who_held_the_core() {
        let mut c = Core::default();
        // Pierwsze przełączenie tylko zaczyna pomiar; potem 5, 9, 5, 0.
        for (old, at) in [(1, 100), (5, 190), (9, 210), (5, 260), (IDLE, 400)] {
            c.switched(old, at);
        }
        // Czekanie 120-262: wątek 5 łącznie 120, choć ostatni był bezczynny.
        assert_eq!(c.holder(120, 262), Some(5));
        assert_eq!(c.holder(192, 208), Some(9));
        assert_eq!(c.holder(270, 400), Some(IDLE));
        assert_eq!(c.holder(500, 600), None);
        // Wątek, którego już nie ma, to nie budzenie rdzenia.
        let mut s = Sched::default();
        s.wait(Wait { at: 100, ms: 6.0, tid: 1, taker: 77, cstate: 0, pid: 0, taker_pid: 0 });
        s.resolve(&[(1, 10)].into(), std::iter::empty());
        assert!(starved(&s, 10, 0, 200).unwrap().2.is_some());
    }

    #[test]
    fn presenting_thread() {
        // Gra 10: wątek 1 oddaje klatki, wątek 2 liczy; program 20 ma wątek 5.
        let wait = |waker: u32, ms: f32| {
            let mut s = Sched::default();
            (0..50).for_each(|_| s.presented(10, 1));
            s.presented(10, 2);
            s.block(Block { at: 980, ms, tid: 1, reason: 13, waker, readier: 0, pid: 0 });
            s.resolve(&[(1, 10), (2, 10), (5, 20), (7, 4)].into(), [(20, "x.exe".to_owned())].into_iter());
            s
        };
        let own = |s: &Sched| s.own(10, 900, 1000, 1.0);
        assert_eq!(own(&wait(2, 70.0)), Some(Own::Waited));
        assert_eq!(own(&wait(5, 70.0)), Some(Own::For("x.exe".into())));
        // Przerwanie (koniec pracy karty), jądro albo krótkie czekanie: nic pewnego.
        assert_eq!(own(&wait(0, 70.0)), None);
        assert_eq!(own(&wait(7, 70.0)), None);
        assert_eq!(own(&wait(2, 30.0)), None);
        // Wątek liczył prawie całą klatkę (odcinek zaczął się przed nią).
        let mut s = wait(2, 20.0);
        s.ran(850, 965, 1);
        s.ran(0, 2000, 2);
        assert_eq!(own(&s), Some(Own::Worked));
        assert_eq!(s.own(99, 900, 1000, 1.0), None);
    }

    #[test]
    fn missed_refreshes() {
        // 144 Hz (okres 1000 tików): 50 klatek co okres, dwie trzymane 2 i 3 okresy.
        let mut t = Vec::new();
        let mut at = 0i64;
        for i in 0..52 {
            at += match i {
                10 => 2000,
                30 => 3000,
                _ => 1000,
            };
            t.push(at);
        }
        let r = refresh(&t, 1000.0, 6.94).unwrap();
        assert_eq!((r.typical, r.repeated, r.missed), (1, 2, 3));
        // Gra w 72 FPS na 144 Hz: zwykły rytm 2, bez pominięć.
        let half: Vec<i64> = (1..60).map(|i| i * 2000).collect();
        let r = refresh(&half, 1000.0, 6.94).unwrap();
        assert_eq!((r.typical, r.missed), (2, 0));
        assert!(refresh(&t[..10], 1000.0, 6.94).is_none());
    }

    #[test]
    fn dpcs_in_lookback() {
        let mut s = Sched::default();
        s.dpc(Dpc { end: 850, ms: 1.5, routine: 0xA, kind: 2, cpu: 0 });
        s.dpc(Dpc { end: 960, ms: 3.0, routine: 0xB, kind: 1, cpu: 2 });
        s.dpc(Dpc { end: 100, ms: 9.0, routine: 0xC, kind: 2, cpu: 0 });
        s.dpc(Dpc { end: 950, ms: 0.5, routine: 0xD, kind: 2, cpu: 0 });
        // Okno 900-1000, 100 tików wstecz: 850 i 960 (0.5 ms nie jest zapisywane).
        assert_eq!(dpcs_before(&s, 900, 1000, 100), Some((3.0, 0xB, 4.5)));
        assert_eq!(dpcs_before(&s, 900, 1000, 10), Some((3.0, 0xB, 3.0)));
        assert!(dpcs_before(&s, 500, 600, 100).is_none());
    }
}
