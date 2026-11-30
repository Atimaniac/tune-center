//! Pomiar klatek gry: FPS, 1% low i 0,1% low - bez wstrzykiwania czegokolwiek
//! do gry. Program słucha systemowych zdarzeń Windows (ETW) o wyświetlaniu
//! klatek: DXGI i Direct3D 9 (wywołanie Present w grze) oraz jądra grafiki
//! DxgKrnl (każda klatka, także Vulkan i OpenGL). Czas między kolejnymi
//! zdarzeniami tego samego procesu to czas klatki.
//!
//! 1% low to średni FPS z najwolniejszego 1 % klatek (0,1% low - z 0,1 %).
//! Przerwy dłuższe niż sekunda (ekran ładowania, przełączenie okna) nie są
//! liczone jako klatki. Wymaga uprawnień administratora.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};

/// Przerwa dłuższa niż tyle ms to nie klatka (ładowanie, przełączenie okna).
const GAP_MS: f32 = 1000.0;
/// Klatka dłuższa niż tyle ms liczy się jako zacięcie.
const HITCH_MS: f32 = 50.0;
/// Plik z historią pomiarów obok ustawień programu.
const FILE: &str = "tunecenter-fps.json";

/// Statystyki z czasów klatek (ms).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub frames: u64,
    pub avg: f32,
    /// Średni FPS z najwolniejszego 1 % i 0,1 % klatek.
    pub low1: f32,
    pub low01: f32,
    pub min: f32,
    pub max: f32,
    /// Zacięcia: klatki 3 razy dłuższe niż typowa (i o co najmniej 8 ms),
    /// a zawsze te od 50 ms.
    pub hitches: u32,
}

/// Średni FPS z najwolniejszej części klatek (`share` = 0,01 dla 1% low).
/// `sorted` - czasy klatek rosnąco.
fn low(sorted: &[f32], share: f64) -> f32 {
    let n = ((sorted.len() as f64 * share).ceil() as usize).clamp(1, sorted.len());
    let worst = &sorted[sorted.len() - n..];
    let mean = worst.iter().map(|v| *v as f64).sum::<f64>() / n as f64;
    if mean > 0.0 {
        (1000.0 / mean) as f32
    } else {
        0.0
    }
}

pub fn stats(frame_ms: &[f32]) -> Stats {
    let mut sorted: Vec<f32> = frame_ms.iter().copied().filter(|v| *v > 0.0 && *v < GAP_MS).collect();
    if sorted.is_empty() {
        return Stats::default();
    }
    sorted.sort_by(f32::total_cmp);
    let sum: f64 = sorted.iter().map(|v| *v as f64).sum();
    Stats {
        frames: sorted.len() as u64,
        avg: (1000.0 * sorted.len() as f64 / sum) as f32,
        low1: low(&sorted, 0.01),
        low01: low(&sorted, 0.001),
        min: 1000.0 / sorted[sorted.len() - 1],
        max: 1000.0 / sorted[0],
        hitches: sorted.iter().filter(|v| **v >= HITCH_MS).count() as u32,
    }
}

/// Jeden słupek wykresu czasu klatek.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Column {
    /// Najdłuższa klatka w tym odcinku czasu (ms); 0 - brak klatek.
    pub ms: f32,
    /// W odcinku było zacięcie.
    pub hitch: bool,
    /// Odcinek leży w przerwie (ekran ładowania, przełączenie okna).
    pub gap: bool,
}

/// Wykres czasu klatek całego pomiaru: czas podzielony na równe odcinki.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    /// Czas od pierwszej do ostatniej klatki w sekundach.
    pub secs: f32,
    pub columns: Vec<Column>,
}

/// Układa czasy klatek (ms, po kolei) na osi czasu z `count` odcinków.
/// Zacięcia są liczone tym samym progiem co w trakcie pomiaru.
pub fn graph(frame_ms: &[f32], count: usize) -> Graph {
    let total: f64 = frame_ms.iter().map(|v| *v as f64).sum();
    if count == 0 || total <= 0.0 {
        return Graph::default();
    }
    let mut columns = vec![Column::default(); count];
    let index = |at: f64| ((at / total * count as f64) as usize).min(count - 1);
    let mut pace = Pace::default();
    let mut at = 0.0f64;
    for ms in frame_ms {
        let (from, to) = (index(at), index(at + *ms as f64));
        at += *ms as f64;
        if *ms >= GAP_MS {
            for c in &mut columns[from..=to] {
                c.gap = true;
            }
            continue;
        }
        // Klatka trafia do odcinka, w którym się skończyła.
        let c = &mut columns[to];
        c.ms = c.ms.max(*ms);
        c.hitch |= *ms >= pace.hitch_ms();
        pace.add(*ms);
    }
    Graph { secs: (total / 1000.0) as f32, columns }
}

/// Skąd pochodzi zdarzenie klatki.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Wywołanie Present w grze (DXGI albo Direct3D 9).
    Api,
    /// Jądro grafiki - każda klatka niezależnie od API.
    Kernel,
}

/// Klatki jednego procesu z obu źródeł.
#[derive(Default)]
struct Proc {
    api: Vec<f32>,
    kernel: Vec<f32>,
    last_api: Option<i64>,
    last_kernel: Option<i64>,
    /// Zacięcia (koniec klatki w tikach, czas w ms) - osobno dla obu źródeł.
    api_hitches: Vec<(i64, f32)>,
    kernel_hitches: Vec<(i64, f32)>,
    /// Typowy czas klatki każdego źródła - do progu zacięcia.
    api_pace: Pace,
    kernel_pace: Pace,
}

/// Typowy czas klatki gry: średnia krocząca, która powoli nadąża za zmianą
/// tempa, ale nie daje się przesunąć pojedynczym długim klatkom.
#[derive(Clone, Copy, Default)]
pub struct Pace {
    ms: f32,
    frames: u32,
}

impl Pace {
    /// Od ilu ms klatka jest zacięciem: 3 razy dłuższa niż typowa i o co
    /// najmniej 8 ms, ale nigdy więcej niż 50 ms. Przy 280 klatkach/s to
    /// ok. 12 ms, przy 144 - 21 ms, od 60 w dół - 50 ms. Zanim zbierze się
    /// 30 klatek, obowiązuje 50 ms.
    pub fn hitch_ms(&self) -> f32 {
        if self.frames < 30 {
            return HITCH_MS;
        }
        (self.ms * 3.0).max(self.ms + 8.0).min(HITCH_MS)
    }

    pub fn add(&mut self, ms: f32) {
        // Jedna klatka przesuwa średnią najwyżej o 5 %.
        let v = if self.frames == 0 { ms } else { ms.min(self.ms * 1.5) };
        self.ms = if self.frames == 0 { v } else { self.ms + (v - self.ms) * 0.1 };
        self.frames = self.frames.saturating_add(1);
    }
}

impl Proc {
    fn hitches(&self) -> &[(i64, f32)] {
        if self.api.len() * 4 >= self.kernel.len() && !self.api.is_empty() {
            &self.api_hitches
        } else {
            &self.kernel_hitches
        }
    }

    /// Źródło do statystyk: wywołania Present gry, a gdy gra ich nie zgłasza
    /// (Vulkan, OpenGL) - zdarzenia jądra.
    fn frames(&self) -> &[f32] {
        // Jądro potrafi zgłosić więcej niż jedno zdarzenie na klatkę, więc
        // wywołania gry wygrywają, gdy jest ich co najmniej ćwierć tego.
        if self.api.len() * 4 >= self.kernel.len() && !self.api.is_empty() {
            &self.api
        } else {
            &self.kernel
        }
    }
}

/// Zbiera klatki wszystkich procesów w trakcie pomiaru.
#[derive(Default)]
pub struct Collector {
    procs: HashMap<u32, Proc>,
    ms_per_tick: f64,
    /// Najwyżej tyle ostatnich klatek procesu jest pamiętanych.
    cap: usize,
    /// Zdarzenia tła do wyjaśniania zacięć.
    pub context: Context,
}

/// Rodzaj operacji na pliku.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Io {
    Read,
    Write,
    /// Odczyt albo zapis pliku pamięci podręcznej shaderów sterownika.
    Shader,
}

/// Zdarzenia tła zebrane w trakcie pomiaru (czasy w tikach licznika).
#[derive(Default)]
pub struct Context {
    /// Długie procedury DPC i ISR: koniec, czas w ms, adres procedury.
    dpcs: Vec<(i64, f32, u64)>,
    /// Twarde błędy stron (odczyt brakującej strony pamięci z dysku).
    faults: Vec<i64>,
    /// Operacje na plikach: czas, proces, bajty, rodzaj (sąsiednie sklejone).
    io: Vec<(i64, u32, u64, Io)>,
    /// Otwarte pliki pamięci podręcznej shaderów (obiekty plików w jądrze).
    shader_files: std::collections::HashSet<u64>,
    /// Tworzenie potoków graficznych Direct3D 12 (kompilacja shaderów):
    /// koniec, czas w ms, proces.
    psos: Vec<(i64, f32, u32)>,
    /// Skanowania antywirusa: koniec, czas w ms.
    scans: Vec<(i64, f32)>,
    /// Rozpoczęte, niezakończone jeszcze operacje wątków (proces, wątek).
    pso_open: HashMap<(u32, u32), i64>,
    scan_open: HashMap<(u32, u32), i64>,
    /// Zasoby gry wyrzucone z pamięci karty graficznej: czas, proces.
    vram: Vec<(i64, u32)>,
    /// Okresy, w których firmware ograniczał szybkość procesora (od, do).
    throttles: Vec<(i64, i64)>,
    /// Liczba odebranych zdarzeń każdego z czterech źródeł (diagnostyka).
    pub raw: [u64; 4],
}

/// Zamyka operację wątku rozpoczętą przez `start` i zwraca jej czas w ms.
fn span(open: &mut HashMap<(u32, u32), i64>, key: (u32, u32), at: i64, start: bool, ms_per_tick: f64) -> Option<f32> {
    if start {
        // Zgubione zakończenia nie mogą rosnąć bez końca.
        if open.len() < 4096 {
            open.insert(key, at);
        }
        return None;
    }
    let ms = ((at - open.remove(&key)?) as f64 * ms_per_tick) as f32;
    // Krótsze niż 1 ms nie tłumaczą zacięcia.
    (1.0..60_000.0).contains(&ms).then_some(ms)
}

/// Czy ścieżka należy do pamięci podręcznej shaderów sterownika karty.
pub fn is_shader_cache(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    [
        r"\nvidia\dxcache",
        r"\nvidia\glcache",
        r"\nvidia corporation\nv_cache",
        r"\d3dscache",
        r"\amd\dxcache",
        r"\amd\dxccache",
        r"\amd\vkcache",
        r"\amd\glcache",
        r"\intel\shadercache",
    ]
    .iter()
    .any(|k| p.contains(k))
}

impl Context {
    /// DPC albo ISR; krótsze niż 0,25 ms nie tłumaczą zacięcia i są pomijane.
    pub fn dpc(&mut self, end: i64, ms: f32, routine: u64) {
        if (0.25..1000.0).contains(&ms) && self.dpcs.len() < 2_000_000 {
            self.dpcs.push((end, ms, routine));
        }
    }

    pub fn fault(&mut self, at: i64) {
        if self.faults.len() < 4_000_000 {
            self.faults.push(at);
        }
    }

    /// Otwarcie pliku: zapamiętujemy pliki pamięci podręcznej shaderów.
    pub fn file_opened(&mut self, at: i64, pid: u32, object: u64, path: &str) {
        if is_shader_cache(path) {
            self.shader_files.insert(object);
            self.push_io(at, pid, 0, Io::Shader, i64::MAX);
        } else {
            // Adres obiektu mógł zostać użyty ponownie dla innego pliku.
            self.shader_files.remove(&object);
        }
    }

    /// Odczyt albo zapis pliku; `merge_ticks` - odstęp, w którym sąsiednie
    /// operacje tego samego procesu i rodzaju są sklejane w jedną.
    pub fn file_io(&mut self, at: i64, pid: u32, object: u64, bytes: u64, write: bool, merge_ticks: i64) {
        let kind = if self.shader_files.contains(&object) {
            Io::Shader
        } else if write {
            Io::Write
        } else {
            Io::Read
        };
        self.push_io(at, pid, bytes, kind, merge_ticks);
    }

    /// Początek albo koniec tworzenia potoku graficznego w wątku gry.
    pub fn pso(&mut self, at: i64, pid: u32, tid: u32, start: bool, ms_per_tick: f64) {
        if let Some(ms) = span(&mut self.pso_open, (pid, tid), at, start, ms_per_tick) {
            if self.psos.len() < 1_000_000 {
                self.psos.push((at, ms, pid));
            }
        }
    }

    /// Początek albo koniec skanowania w wątku antywirusa.
    pub fn scan(&mut self, at: i64, pid: u32, tid: u32, start: bool, ms_per_tick: f64) {
        if let Some(ms) = span(&mut self.scan_open, (pid, tid), at, start, ms_per_tick) {
            if self.scans.len() < 1_000_000 {
                self.scans.push((at, ms));
            }
        }
    }

    /// Sterownik pamięci karty wyrzucił z niej kolejne zasoby procesu `pid`.
    pub fn vram_demoted(&mut self, at: i64, pid: u32) {
        if self.vram.len() < 1_000_000 {
            self.vram.push((at, pid));
        }
    }

    /// Firmware ograniczał szybkość procesora przez `ticks` do chwili `at`.
    pub fn throttled(&mut self, at: i64, ticks: i64) {
        if self.throttles.len() < 100_000 {
            self.throttles.push((at - ticks.max(0), at));
        }
    }

    fn push_io(&mut self, at: i64, pid: u32, bytes: u64, kind: Io, merge_ticks: i64) {
        if let Some(last) = self.io.last_mut() {
            if last.1 == pid && last.3 == kind && merge_ticks != i64::MAX && at - last.0 <= merge_ticks {
                last.2 += bytes;
                return;
            }
        }
        if self.io.len() < 4_000_000 {
            self.io.push((at, pid, bytes, kind));
        }
    }
}

/// Prawdopodobna przyczyna zacięcia.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Cause {
    /// Sterownik karty zapisywał albo czytał pamięć podręczną shaderów.
    Shader,
    /// Długie procedury DPC/ISR sterownika (nazwa pliku).
    Driver(String),
    /// Stronicowanie: system doczytywał pamięć z dysku.
    Paging,
    /// Gra czytała dużo danych z dysku.
    DiskRead,
    /// Gra zapisywała na dysk.
    DiskWrite,
    /// Nic z powyższych - silnik gry albo procesor.
    Unknown,
    /// Zabrakło pamięci karty graficznej - zasoby gry trafiły do RAM.
    Vram,
    /// Antywirus skanował pliki w czasie klatki.
    Antivirus,
    /// Firmware ograniczał szybkość procesora (temperatura albo limit mocy).
    Thermal,
}

/// Przyczyna i liczba zacięć.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CauseCount {
    pub cause: Cause,
    pub count: u32,
}

/// Co działo się w oknie zacięcia `(koniec, czas ms)` procesu `pid`.
/// `ticks_per_ms` przelicza czas; `driver` zamienia adres procedury na nazwę.
pub fn classify(hitch: (i64, f32), pid: u32, ctx: &Context, ticks_per_ms: f64, driver: &dyn Fn(u64) -> String) -> Cause {
    let (end, ms) = hitch;
    // Okno: cała długa klatka i 2 ms przed nią.
    let start = end - ((ms as f64 + 2.0) * ticks_per_ms) as i64;
    let inside = |t: i64| t >= start && t <= end;

    // Pamięć podręczna shaderów: zapis lub odczyt przez grę w tym oknie.
    if ctx.io.iter().any(|(t, p, _, kind)| *kind == Io::Shader && *p == pid && inside(*t)) {
        return Cause::Shader;
    }
    // Część operacji `(koniec, czas ms)` przypadająca na okno, w ms.
    let overlap = |op_end: i64, op_ms: f32| {
        let op_start = op_end - (op_ms as f64 * ticks_per_ms) as i64;
        let ticks = op_end.min(end) - op_start.max(start);
        if ticks > 0 && ticks_per_ms > 0.0 {
            (ticks as f64 / ticks_per_ms) as f32
        } else {
            0.0
        }
    };
    // Shadery w Direct3D 12: gra tworzyła potoki graficzne przez co najmniej
    // 5 ms i 20 % klatki.
    let compiling: f32 = ctx.psos.iter().filter(|p| p.2 == pid).map(|p| overlap(p.0, p.1)).sum();
    if compiling >= 5.0 && compiling >= ms * 0.2 {
        return Cause::Shader;
    }
    // Pamięć karty: sterownik wyrzucał z niej zasoby gry.
    if ctx.vram.iter().any(|(t, p)| *p == pid && inside(*t)) {
        return Cause::Vram;
    }
    // Sterowniki: łączny czas DPC/ISR w oknie co najmniej 2 ms i 20 % klatki.
    let mut by_driver: HashMap<u64, f32> = HashMap::new();
    let mut total = 0.0f32;
    for (t, d, routine) in &ctx.dpcs {
        if inside(*t) {
            *by_driver.entry(*routine).or_default() += d;
            total += d;
        }
    }
    if total >= 2.0 && total >= ms * 0.2 {
        let mut names: HashMap<String, f32> = HashMap::new();
        for (routine, d) in by_driver {
            *names.entry(driver(routine)).or_default() += d;
        }
        if let Some((name, _)) = names.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))) {
            return Cause::Driver(name);
        }
    }
    // Antywirus: skanowanie przez co najmniej 5 ms i 20 % klatki.
    let scanning: f32 = ctx.scans.iter().map(|s| overlap(s.0, s.1)).sum();
    if scanning >= 5.0 && scanning >= ms * 0.2 {
        return Cause::Antivirus;
    }
    // Stronicowanie: wiele twardych błędów stron naraz.
    if ctx.faults.iter().filter(|t| inside(**t)).count() >= 30 {
        return Cause::Paging;
    }
    // Dysk: gra czytała co najmniej 4 MiB albo zapisała 256 KiB.
    let bytes = |want: Io| ctx.io.iter().filter(|(t, p, _, kind)| *kind == want && *p == pid && inside(*t)).map(|x| x.2).sum::<u64>();
    if bytes(Io::Read) >= 4 << 20 {
        return Cause::DiskRead;
    }
    if bytes(Io::Write) >= 256 << 10 {
        return Cause::DiskWrite;
    }
    // Ograniczenie procesora trwa sekundami, więc tłumaczy zacięcie dopiero
    // wtedy, gdy nie ma bliższej przyczyny.
    if ctx.throttles.iter().any(|(from, to)| *from <= end && start <= *to) {
        return Cause::Thermal;
    }
    Cause::Unknown
}

/// Zestawienie przyczyn od najczęstszej.
pub fn summarize(causes: impl Iterator<Item = Cause>) -> Vec<CauseCount> {
    let mut counts: HashMap<Cause, u32> = HashMap::new();
    for c in causes {
        *counts.entry(c).or_default() += 1;
    }
    let mut out: Vec<CauseCount> = counts.into_iter().map(|(cause, count)| CauseCount { cause, count }).collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then(format!("{:?}", a.cause).cmp(&format!("{:?}", b.cause))));
    out
}

impl Collector {
    pub fn new(ms_per_tick: f64) -> Self {
        Self::with_cap(ms_per_tick, FRAME_CAP)
    }

    /// Zbieracz pamiętający najwyżej `cap` ostatnich klatek procesu.
    pub fn with_cap(ms_per_tick: f64, cap: usize) -> Self {
        Self { procs: HashMap::new(), ms_per_tick, cap: cap.max(2), context: Context::default() }
    }

    pub fn add(&mut self, pid: u32, source: Source, timestamp: i64) {
        let p = self.procs.entry(pid).or_default();
        let (last, list, hitches, pace) = match source {
            Source::Api => (&mut p.last_api, &mut p.api, &mut p.api_hitches, &mut p.api_pace),
            Source::Kernel => (&mut p.last_kernel, &mut p.kernel, &mut p.kernel_hitches, &mut p.kernel_pace),
        };
        if let Some(prev) = *last {
            let ms = ((timestamp - prev) as f64 * self.ms_per_tick) as f32;
            if ms > 0.0 {
                // Po dojściu do limitu znika starsza połowa: pomiar zawsze
                // ma najnowsze klatki i nie rośnie bez końca.
                if list.len() >= self.cap {
                    list.drain(..self.cap / 2);
                }
                list.push(ms);
                if ms < GAP_MS {
                    if ms >= pace.hitch_ms() && hitches.len() < 100_000 {
                        hitches.push((timestamp, ms));
                    }
                    pace.add(ms);
                }
            }
        }
        *last = Some(timestamp);
    }

    /// Liczba zacięć procesu `pid` (próg zależny od tempa gry).
    pub fn hitch_count(&self, pid: u32) -> u32 {
        self.procs.get(&pid).map(|p| p.hitches().len() as u32).unwrap_or(0)
    }

    /// Przyczyny zacięć procesu `pid`, od najczęstszej.
    pub fn causes(&self, pid: u32, driver: &dyn Fn(u64) -> String) -> Vec<CauseCount> {
        let Some(p) = self.procs.get(&pid) else { return Vec::new() };
        let ticks_per_ms = if self.ms_per_tick > 0.0 { 1.0 / self.ms_per_tick } else { 0.0 };
        summarize(p.hitches().iter().map(|h| classify(*h, pid, &self.context, ticks_per_ms, driver)))
    }

    /// Odstęp sklejania operacji na plikach: 10 ms w tikach.
    pub fn io_merge_ticks(&self) -> i64 {
        if self.ms_per_tick > 0.0 {
            (10.0 / self.ms_per_tick) as i64
        } else {
            0
        }
    }

    /// Liczba klatek każdego procesu.
    pub fn counts(&self) -> Vec<(u32, usize)> {
        self.procs.iter().map(|(pid, p)| (*pid, p.frames().len())).collect()
    }

    pub fn frames(&self, pid: u32) -> &[f32] {
        self.procs.get(&pid).map(|p| p.frames()).unwrap_or(&[])
    }

    /// FPS z ostatnich `ms` milisekund procesu (odczyt na żywo).
    pub fn recent_fps(&self, pid: u32, ms: f32) -> f32 {
        let frames = self.frames(pid);
        let (mut sum, mut n) = (0.0f32, 0u32);
        for v in frames.iter().rev() {
            if *v >= GAP_MS || sum + v > ms {
                break;
            }
            sum += v;
            n += 1;
        }
        if sum > 0.0 {
            1000.0 * n as f32 / sum
        } else {
            0.0
        }
    }
}

/// Procesy, które nie są grą: kompozytor pulpitu, powłoka i sam program.
pub fn is_system(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    matches!(
        n.as_str(),
        "dwm.exe" | "explorer.exe" | "tunecenter.exe" | "searchhost.exe" | "startmenuexperiencehost.exe" | "shellexperiencehost.exe"
            | "textinputhost.exe" | "applicationframehost.exe" | "systemsettings.exe" | "lockapp.exe" | "csrss.exe"
    )
}

/// Proces do pomiaru: działająca gra z wykrytych folderów (`game_pids`), a bez
/// niej - niesystemowy proces z największą liczbą klatek.
pub fn pick(counts: &[(u32, usize)], names: &HashMap<u32, String>, game_pids: &[u32]) -> Option<u32> {
    let best = |list: &mut dyn Iterator<Item = &(u32, usize)>| list.filter(|(_, n)| *n > 0).max_by_key(|(pid, n)| (*n, u32::MAX - *pid)).map(|(pid, _)| *pid);
    best(&mut counts.iter().filter(|(pid, _)| game_pids.contains(pid)))
        .or_else(|| best(&mut counts.iter().filter(|(pid, _)| names.get(pid).is_some_and(|n| !is_system(n)))))
}

/// Jeden zapisany pomiar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    /// Data i godzina zakończenia (tekst lokalny) i znacznik do sortowania.
    pub when: String,
    pub unix: u64,
    /// Nazwa gry (z listy gier) albo nazwa pliku procesu.
    pub game: String,
    pub exe: String,
    /// Czas pomiaru w sekundach (od Start do Stop).
    pub secs: f32,
    pub stats: Stats,
    /// Włączone w trakcie pomiaru opcje programu - do porównań.
    #[serde(default)]
    pub setup: String,
    /// Prawdopodobne przyczyny zacięć, od najczęstszej.
    #[serde(default)]
    pub causes: Vec<CauseCount>,
}

/// Historia pomiarów (najnowsze na początku).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct History {
    pub runs: Vec<Run>,
}

impl History {
    fn path() -> Option<std::path::PathBuf> {
        Some(std::env::current_exe().ok()?.parent()?.join(FILE))
    }

    pub fn load() -> Self {
        Self::path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        if let (Some(p), Ok(text)) = (Self::path(), serde_json::to_string_pretty(self)) {
            let _ = std::fs::write(p, text);
        }
    }

    /// Dopisuje pomiar na początek; zostaje 200 najnowszych.
    pub fn push(&mut self, run: Run) {
        self.runs.insert(0, run);
        self.runs.truncate(200);
        self.save();
    }
}

#[cfg(windows)]
mod sys {
    use super::{Collector, Source};
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex};
    use windows::core::{GUID, HSTRING, PWSTR};
    use windows::Win32::System::Diagnostics::Etw::{
        CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW, CONTROLTRACE_HANDLE,
        EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_FLAG, EVENT_TRACE_FLAG_DPC,
        EVENT_TRACE_FLAG_INTERRUPT, EVENT_TRACE_FLAG_MEMORY_HARD_FAULTS, EVENT_TRACE_LOGFILEW, EVENT_TRACE_SYSTEM_LOGGER_MODE,
        EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, PROCESS_TRACE_MODE_EVENT_RECORD,
        PROCESS_TRACE_MODE_RAW_TIMESTAMP, PROCESS_TRACE_MODE_REAL_TIME, WNODE_FLAG_TRACED_GUID,
    };

    /// Microsoft-Windows-DXGI: Present (start) = zdarzenie 42.
    const DXGI: GUID = GUID::from_u128(0xCA11C036_0102_4A2D_A6AD_F03CFED5D3C9);
    const DXGI_PRESENT: u16 = 42;
    /// Microsoft-Windows-D3D9: Present (start) = zdarzenie 1.
    const D3D9: GUID = GUID::from_u128(0x783ACA0A_790E_4D7F_8451_AA850511C6B9);
    const D3D9_PRESENT: u16 = 1;
    /// Microsoft-Windows-DxgKrnl: Present (info) = zdarzenie 184; słowa
    /// kluczowe "Base" i "Present", żeby nie zbierać reszty zdarzeń jądra.
    const DXGKRNL: GUID = GUID::from_u128(0x802EC45A_1E99_4B83_9920_87C98277BA9D);
    const DXGKRNL_PRESENT: u16 = 184;
    /// "References" (0x4) dodaje zdarzenia pamięci karty.
    const DXGKRNL_KEYWORDS: u64 = 0x0800_0000 | 0x4 | 0x1;
    /// VidMmProcessDemotedCommitmentChange: Commitment, OldCommitment,
    /// pDxgAdapter, ProcessId - ile zasobów procesu leży poza pamięcią karty.
    const DXGKRNL_DEMOTED: u16 = 370;
    /// Microsoft-Windows-Direct3D12, słowo kluczowe "APIs": tworzenie potoku
    /// graficznego (155 start, 156 stop) i obiektu stanu (157, 158).
    const D3D12: GUID = GUID::from_u128(0x5D8087DD_3A9B_4F56_90DF_49196CDC4F11);
    const D3D12_KEYWORDS: u64 = 0x400;
    /// Microsoft-Windows-Kernel-Processor-Power: LongCapInfo (37) - firmware
    /// ograniczał szybkość procesora przez CapDurationInSeconds (od 3 bajtu).
    const PROCESSOR_POWER: GUID = GUID::from_u128(0x0F67E49F_FE51_4E9F_B490_6F2948CC6027);
    const POWER_LONG_CAP: u16 = 37;
    /// Microsoft-Antimalware-Engine: pary start/stop (kody operacji 1 i 2).
    const ANTIMALWARE: GUID = GUID::from_u128(0x0A002690_3839_4E3A_B3B6_96D8DF868D99);


    const ERROR_ALREADY_EXISTS: u32 = 183;

    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceFrequency(value: *mut i64) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        fn Process32FirstW(snap: isize, entry: *mut ProcEntry) -> i32;
        fn Process32NextW(snap: isize, entry: *mut ProcEntry) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }

    #[repr(C)]
    struct ProcEntry {
        size: u32,
        usage: u32,
        pid: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        exe: [u16; 260],
    }

    /// Nazwy plików działających procesów.
    pub fn process_names() -> HashMap<u32, String> {
        let mut out = HashMap::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(2, 0);
            if snap == -1 {
                return out;
            }
            let mut e: ProcEntry = std::mem::zeroed();
            e.size = size_of::<ProcEntry>() as u32;
            let mut ok = Process32FirstW(snap, &mut e);
            while ok != 0 {
                let n = e.exe.iter().position(|&c| c == 0).unwrap_or(260);
                out.insert(e.pid, String::from_utf16_lossy(&e.exe[..n]));
                ok = Process32NextW(snap, &mut e);
            }
            CloseHandle(snap);
        }
        out
    }

    /// Microsoft-Windows-Kernel-File: otwarcia (12), odczyty (15), zapisy (16).
    const KERNEL_FILE: GUID = GUID::from_u128(0xEDD08927_9CC4_4E65_B970_C2560FB5C289);
    const FILE_KEYWORDS: u64 = 0x80 | 0x100 | 0x200;
    const FILE_CREATE: u16 = 12;
    const FILE_READ: u16 = 15;
    const FILE_WRITE: u16 = 16;
    /// Rejestrator jądra: DPC i ISR (PerfInfo) oraz twarde błędy stron.
    const PERF_INFO: GUID = GUID::from_u128(0xCE1DBFB4_137E_4DA6_87B0_3F59AA102CBC);
    const PAGE_FAULT: GUID = GUID::from_u128(0x3D6FA8D3_FE05_11D0_9DDA_00C04FD7BA7C);
    const OP_HARD_FAULT: u8 = 32;

    /// Sesja śledzenia: klatki i pliki (zwykła) albo zdarzenia jądra (systemowa).
    #[derive(Clone, Copy)]
    struct Session {
        name: &'static str,
        guid: GUID,
        kernel: bool,
    }
    const FRAMES: Session = Session { name: "TuneCenterFps", guid: GUID::from_u128(0x7D3C1B5A_41E2_4C8E_9A57_54756E654360), kernel: false };
    const KERNEL: Session =
        Session { name: "TuneCenterFpsKernel", guid: GUID::from_u128(0x7D3C1B5A_41E2_4C8E_9A57_54756E654361), kernel: true };
    /// Sesja OSD: same klatki, bez plików, DPC i pozostałych źródeł.
    const LIGHT: Session = Session { name: "TuneCenterOsd", guid: GUID::from_u128(0x7D3C1B5A_41E2_4C8E_9A57_54756E654362), kernel: false };
    /// Słowa kluczowe DxgKrnl potrzebne do samych klatek.
    const DXGKRNL_PRESENT_KEYWORDS: u64 = 0x0800_0000 | 0x1;
    /// Milisekundy na takt licznika (bity f64) - do odrzucania krótkich DPC
    /// bez brania blokady zbieracza.
    static MS_PER_TICK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    #[repr(C)]
    struct Props {
        p: EVENT_TRACE_PROPERTIES,
        name: [u16; 128],
    }

    fn props(s: Session) -> Props {
        let mut props = Props { p: EVENT_TRACE_PROPERTIES::default(), name: [0; 128] };
        props.p.Wnode.BufferSize = size_of::<Props>() as u32;
        props.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        props.p.Wnode.Guid = s.guid;
        // Znaczniki czasu z licznika wydajności - wspólne dla obu sesji.
        props.p.Wnode.ClientContext = 1;
        props.p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        if s.kernel {
            // Własna sesja systemowa: DPC, przerwania, twarde błędy stron.
            props.p.LogFileMode |= EVENT_TRACE_SYSTEM_LOGGER_MODE;
            props.p.EnableFlags = EVENT_TRACE_FLAG(
                EVENT_TRACE_FLAG_DPC.0 | EVENT_TRACE_FLAG_INTERRUPT.0 | EVENT_TRACE_FLAG_MEMORY_HARD_FAULTS.0,
            );
        }
        props.p.BufferSize = 256;
        props.p.MinimumBuffers = 32;
        props.p.MaximumBuffers = 256;
        props.p.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        props
    }

    fn u64_at(d: &[u8], at: usize) -> Option<u64> {
        Some(u64::from_le_bytes(d.get(at..at + 8)?.try_into().ok()?))
    }

    fn u32_at(d: &[u8], at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
    }

    unsafe extern "system" fn callback(record: *mut EVENT_RECORD) {
        let r = unsafe { &*record };
        if r.UserContext.is_null() {
            return;
        }
        let h = &r.EventHeader;
        let id = h.EventDescriptor.Id;
        let collector = unsafe { &*(r.UserContext as *const Mutex<Collector>) };
        let data: &[u8] = if r.UserData.is_null() {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(r.UserData as *const u8, r.UserDataLength as usize) }
        };

        // Klatki.
        let source = if (h.ProviderId == DXGI && id == DXGI_PRESENT) || (h.ProviderId == D3D9 && id == D3D9_PRESENT) {
            Some(Source::Api)
        } else if h.ProviderId == DXGKRNL && id == DXGKRNL_PRESENT {
            Some(Source::Kernel)
        } else {
            None
        };
        if let Some(source) = source {
            if let Ok(mut c) = collector.lock() {
                c.add(h.ProcessId, source, h.TimeStamp);
            }
            return;
        }

        // Dodatkowe źródła przyczyn zacięć.
        if h.ProviderId == D3D12 {
            if let Ok(mut c) = collector.lock() {
                c.context.raw[0] += 1;
                if matches!(id, 155..=158) {
                    let per_tick = c.ms_per_tick;
                    c.context.pso(h.TimeStamp, h.ProcessId, h.ThreadId, id % 2 == 1, per_tick);
                }
            }
            return;
        }
        if h.ProviderId == DXGKRNL {
            if id == DXGKRNL_DEMOTED {
                if let (Some(now), Some(old)) = (u64_at(data, 0), u64_at(data, 8)) {
                    let pid = u32_at(data, 24).filter(|p| *p != 0).unwrap_or(h.ProcessId);
                    if let Ok(mut c) = collector.lock() {
                        c.context.raw[1] += 1;
                        if now > old {
                            c.context.vram_demoted(h.TimeStamp, pid);
                        }
                    }
                }
            }
            return;
        }
        if h.ProviderId == PROCESSOR_POWER {
            if let Ok(mut c) = collector.lock() {
                c.context.raw[2] += 1;
                if let (POWER_LONG_CAP, Some(secs)) = (id, u32_at(data, 3)) {
                    if c.ms_per_tick > 0.0 && secs <= 86_400 {
                        let ticks = (secs as f64 * 1000.0 / c.ms_per_tick) as i64;
                        c.context.throttled(h.TimeStamp, ticks);
                    }
                }
            }
            return;
        }
        if h.ProviderId == ANTIMALWARE {
            let opcode = h.EventDescriptor.Opcode;
            if let Ok(mut c) = collector.lock() {
                c.context.raw[3] += 1;
                if matches!(opcode, 1 | 2) {
                    let per_tick = c.ms_per_tick;
                    c.context.scan(h.TimeStamp, h.ProcessId, h.ThreadId, opcode == 1, per_tick);
                }
            }
            return;
        }

        // Pliki: otwarcie (Irp, FileObject, ..., nazwa od 32 bajtu) oraz
        // odczyt i zapis (ByteOffset, Irp, FileObject, FileKey, wątek, IOSize).
        if h.ProviderId == KERNEL_FILE {
            match id {
                FILE_CREATE => {
                    let Some(object) = u64_at(data, 8) else { return };
                    let units: Vec<u16> = data
                        .get(32..)
                        .unwrap_or(&[])
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .take_while(|&u| u != 0)
                        .collect();
                    let path = String::from_utf16_lossy(&units);
                    if let Ok(mut c) = collector.lock() {
                        c.context.file_opened(h.TimeStamp, h.ProcessId, object, &path);
                    }
                }
                FILE_READ | FILE_WRITE => {
                    if let (Some(object), Some(size)) = (u64_at(data, 16), u32_at(data, 36)) {
                        if let Ok(mut c) = collector.lock() {
                            let merge = c.io_merge_ticks();
                            c.context.file_io(h.TimeStamp, h.ProcessId, object, size as u64, id == FILE_WRITE, merge);
                        }
                    }
                }
                _ => {}
            }
            return;
        }

        // Jądro: twarde błędy stron oraz DPC/ISR (czas wejścia, adres procedury).
        let opcode = h.EventDescriptor.Opcode;
        if h.ProviderId == PAGE_FAULT {
            if opcode == OP_HARD_FAULT {
                if let Ok(mut c) = collector.lock() {
                    c.context.fault(h.TimeStamp);
                }
            }
        } else if h.ProviderId == PERF_INFO && matches!(opcode, 66..=69) {
            if let (Some(initial), Some(routine)) = (u64_at(data, 0), u64_at(data, 8)) {
                let ticks = h.TimeStamp - initial as i64;
                // Krótkie procedury odrzucamy przed wzięciem blokady - jest ich tysiące na sekundę.
                let per_tick = f64::from_bits(MS_PER_TICK.load(std::sync::atomic::Ordering::Relaxed));
                let ms = (ticks as f64 * per_tick) as f32;
                if ms >= 0.25 {
                    if let Ok(mut c) = collector.lock() {
                        c.context.dpc(h.TimeStamp, ms, routine);
                    }
                }
            }
        }
    }

    fn stop_session(handle: CONTROLTRACE_HANDLE, s: Session) {
        let mut p = props(s);
        unsafe {
            let _ = ControlTraceW(handle, &HSTRING::from(s.name), &mut p.p, EVENT_TRACE_CONTROL_STOP);
        }
    }

    /// Zatrzymuje sesje programu, jeśli zostały (zamknięcie w trakcie pomiaru, awaria).
    pub fn stop_stale() {
        stop_session(CONTROLTRACE_HANDLE::default(), FRAMES);
        stop_session(CONTROLTRACE_HANDLE::default(), KERNEL);
        stop_session(CONTROLTRACE_HANDLE::default(), LIGHT);
    }

    /// Uruchamia sesję i wątek odbierający jej zdarzenia.
    fn open(s: Session, collector: &Arc<Mutex<Collector>>) -> Result<(CONTROLTRACE_HANDLE, std::thread::JoinHandle<()>), String> {
        let name = HSTRING::from(s.name);
        let mut handle = CONTROLTRACE_HANDLE::default();
        let mut p = props(s);
        let mut code = unsafe { StartTraceW(&mut handle, &name, &mut p.p) }.0;
        if code == ERROR_ALREADY_EXISTS {
            // Sesja po poprzednim uruchomieniu programu (awaria) - zamykamy ją.
            stop_session(CONTROLTRACE_HANDLE::default(), s);
            p = props(s);
            code = unsafe { StartTraceW(&mut handle, &name, &mut p.p) }.0;
        }
        match code {
            0 => {}
            5 => return Err(crate::i18n::tr("wymaga uprawnień administratora", "needs administrator rights").to_owned()),
            c => return Err(format!("StartTrace: {c}")),
        }
        if s.name == LIGHT.name {
            for (provider, keywords) in [(DXGI, 0u64), (D3D9, 0), (DXGKRNL, DXGKRNL_PRESENT_KEYWORDS)] {
                let code =
                    unsafe { EnableTraceEx2(handle, &provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, 4, keywords, 0, 0, None) }.0;
                if code != 0 {
                    stop_session(handle, s);
                    return Err(format!("EnableTrace: {code}"));
                }
            }
        } else if !s.kernel {
            for (provider, keywords) in [(DXGI, 0u64), (D3D9, 0), (DXGKRNL, DXGKRNL_KEYWORDS), (KERNEL_FILE, FILE_KEYWORDS)] {
                let code =
                    unsafe { EnableTraceEx2(handle, &provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, 4, keywords, 0, 0, None) }.0;
                if code != 0 {
                    stop_session(handle, s);
                    return Err(format!("EnableTrace: {code}"));
                }
            }
            // Dodatkowe źródła przyczyn zacięć: gdy któregoś nie da się
            // włączyć, pomiar działa bez niego.
            // Zasilanie procesora: tylko ostrzeżenia z kanału systemowego -
            // bez słowa kluczowego dostawca wysyła tysiące zdarzeń na sekundę.
            for (provider, level, keywords) in
                [(D3D12, 4u8, D3D12_KEYWORDS), (PROCESSOR_POWER, 3, 0x8000_0000_0000_0000), (ANTIMALWARE, 4, 0)]
            {
                let _ = unsafe { EnableTraceEx2(handle, &provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, level, keywords, 0, 0, None) };
            }
        }
        let context = Arc::as_ptr(collector) as usize;
        let keep = collector.clone();
        let consumer = crate::spawn(s.name, move || {
            let _keep = keep;
            let mut name: Vec<u16> = s.name.encode_utf16().chain([0]).collect();
            let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_mut_ptr()), ..Default::default() };
            log.Anonymous1.ProcessTraceMode =
                PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
            log.Anonymous2.EventRecordCallback = Some(callback);
            log.Context = context as *mut c_void;
            unsafe {
                let h = OpenTraceW(&mut log);
                if h.Value != u64::MAX {
                    let _ = ProcessTrace(&[h], None, None);
                    let _ = CloseTrace(h);
                }
            }
        });
        Ok((handle, consumer))
    }

    /// Działający pomiar klatek: sesja klatek i plików oraz - gdy się uda -
    /// sesja jądra do wyjaśniania zacięć.
    pub struct Trace {
        pub collector: Arc<Mutex<Collector>>,
        sessions: Vec<(Session, CONTROLTRACE_HANDLE, std::thread::JoinHandle<()>)>,
    }

    // Uchwyty sesji to liczby, a zbieracz jest za muteksem.
    unsafe impl Send for Trace {}

    impl Trace {
        pub fn start() -> Result<Self, String> {
            let mut freq = 0i64;
            unsafe { QueryPerformanceFrequency(&mut freq) };
            let per_tick = 1000.0 / freq.max(1) as f64;
            MS_PER_TICK.store(per_tick.to_bits(), std::sync::atomic::Ordering::Relaxed);
            let collector = Arc::new(Mutex::new(Collector::new(per_tick)));
            let mut trace = Self { collector, sessions: Vec::new() };
            let (handle, consumer) = open(FRAMES, &trace.collector)?;
            trace.sessions.push((FRAMES, handle, consumer));
            // Bez sesji jądra pomiar klatek działa dalej, tylko bez przyczyn
            // związanych ze sterownikami i stronicowaniem.
            if let Ok((handle, consumer)) = open(KERNEL, &trace.collector) {
                trace.sessions.push((KERNEL, handle, consumer));
            }
            Ok(trace)
        }

        /// Lekki pomiar dla OSD: tylko zdarzenia o wyświetlonych klatkach i
        /// pamięć na ostatnie kilka minut gry. Działa obok pełnego pomiaru.
        pub fn start_light() -> Result<Self, String> {
            let mut freq = 0i64;
            unsafe { QueryPerformanceFrequency(&mut freq) };
            let collector = Arc::new(Mutex::new(Collector::with_cap(1000.0 / freq.max(1) as f64, 2 * super::BRIEF_FRAMES)));
            let mut trace = Self { collector, sessions: Vec::new() };
            let (handle, consumer) = open(LIGHT, &trace.collector)?;
            trace.sessions.push((LIGHT, handle, consumer));
            Ok(trace)
        }
    }

    impl Drop for Trace {
        fn drop(&mut self) {
            for (session, handle, consumer) in self.sessions.drain(..) {
                stop_session(handle, session);
                let _ = consumer.join();
            }
        }
    }
}

#[cfg(windows)]
pub use sys::{process_names, stop_stale, Trace};

/// Stan pomiaru na żywo.
#[derive(Clone, Debug, Default)]
pub struct Live {
    /// Proces, który teraz jest mierzony, i jego nazwa.
    pub pid: Option<u32>,
    pub name: String,
    pub exe: String,
    pub fps: f32,
    pub stats: Stats,
    pub secs: f32,
    /// Prawdopodobne przyczyny zacięć, od najczęstszej.
    pub causes: Vec<CauseCount>,
    /// Wykres czasu klatek całego pomiaru.
    pub graph: Graph,
}

#[cfg(windows)]
fn tr_sample() -> String {
    crate::i18n::tr("przykładowe dane", "sample data").to_owned()
}

/// Tyle klatek procesu pamięta pełny pomiar (8 godzin przy 300 klatkach/s).
pub const FRAME_CAP: usize = 9_000_000;

/// Odczyt dla OSD z danych zbieracza: proces z `pids`, który wyświetlił
/// najwięcej klatek.
pub fn brief_of(c: &Collector, pids: &[u32]) -> Option<Brief> {
    let pid = c.counts().into_iter().filter(|(pid, n)| *n > 0 && pids.contains(pid)).max_by_key(|(_, n)| *n).map(|(pid, _)| pid)?;
    let frames = c.frames(pid);
    let tail = &frames[frames.len().saturating_sub(BRIEF_FRAMES)..];
    Some(Brief { fps: c.recent_fps(pid, 1000.0), low1: stats(tail).low1, hitches: c.hitch_count(pid) })
}

/// Odczyt dla OSD.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Brief {
    pub fps: f32,
    pub low1: f32,
    pub hitches: u32,
}

/// Z tylu ostatnich klatek liczony jest 1% low w OSD (kilka minut gry).
pub const BRIEF_FRAMES: usize = 20_000;

/// Liczba słupków wykresu czasu klatek.
const GRAPH_COLUMNS: usize = 400;

/// Pomiar klatek: start, stan na żywo, stop z zapisem do historii.
pub struct Meter {
    #[cfg(windows)]
    trace: Option<Trace>,
    started: Option<Instant>,
    /// Ostatni odczyt na żywo i kiedy go zrobiono.
    live: Live,
    ticked: Option<Instant>,
    /// Foldery gier (małymi literami) z nazwami - wczytywane w tle.
    games: Arc<Mutex<Vec<(String, String)>>>,
    /// Sterowniki jądra (adres bazowy, nazwa) z chwili startu pomiaru.
    modules: Vec<(u64, String)>,
    pub history: History,
    pub error: Option<String>,
}

impl Default for Meter {
    fn default() -> Self {
        Self {
            #[cfg(windows)]
            trace: None,
            started: None,
            live: Live::default(),
            ticked: None,
            games: Arc::default(),
            modules: Vec::new(),
            history: History::load(),
            error: None,
        }
    }
}

/// Identyfikatory procesów uruchomionych z folderów gier i nazwa gry.
#[cfg(windows)]
fn game_pids(games: &[(String, String)]) -> (Vec<u32>, Option<String>) {
    let mut pids = Vec::new();
    let mut name = None;
    for (pid, path) in crate::game_watch::process_list() {
        if let Some((_, game)) = games.iter().find(|(dir, _)| crate::game_watch::matches(dir, &path)) {
            pids.push(pid);
            name.get_or_insert_with(|| game.clone());
        }
    }
    (pids, name)
}

#[cfg(windows)]
impl Meter {
    pub fn running(&self) -> bool {
        self.trace.is_some()
    }

    /// Wykres i nazwa programu z ostatniego odczytu (także po zatrzymaniu).
    pub fn last_graph(&self) -> &Graph {
        &self.live.graph
    }

    pub fn last_name(&self) -> &str {
        &self.live.name
    }

    /// Przykładowy wykres (argument `--fps-sample`): ok. 3 minuty gry przy
    /// 250 klatkach/s z kilkoma zacięciami i jednym ekranem ładowania.
    pub fn sample(&mut self) {
        let mut frames = Vec::with_capacity(45_000);
        for i in 0..45_000u32 {
            // Drobne wahania czasu klatki bez generatora losowego.
            frames.push(match i {
                9_000 => 6_000.0,
                4_200 | 31_500 => 140.0,
                15_300 | 15_340 | 15_390 => 38.0,
                22_000 => 16.0,
                38_800 => 72.0,
                _ => 3.6 + ((i * 37) % 11) as f32 * 0.12,
            });
        }
        self.live = Live { name: tr_sample(), graph: graph(&frames, GRAPH_COLUMNS), ..Default::default() };
    }

    pub fn start(&mut self) {
        if self.trace.is_some() {
            return;
        }
        match Trace::start() {
            Ok(t) => {
                self.trace = Some(t);
                self.started = Some(Instant::now());
                self.error = None;
                self.live = Live::default();
                self.ticked = None;
                // Sterowniki jądra - do nazwania winnego długich DPC.
                self.modules = crate::dpc::kernel_modules();
                // Lista gier do rozpoznania procesu - w tle, żeby nie blokować okna.
                let games = self.games.clone();
                crate::spawn("fps-games", move || {
                    let list: Vec<(String, String)> = crate::shaders::games::find_all()
                        .into_iter()
                        .map(|g| (g.dir.to_string_lossy().to_lowercase(), g.name))
                        .collect();
                    if let Ok(mut g) = games.lock() {
                        *g = list;
                    }
                });
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Odczyt na żywo, odświeżany najwyżej dwa razy na sekundę: wybór procesu
    /// (działająca gra albo program z największą liczbą klatek) i statystyki.
    pub fn live(&mut self) -> Live {
        if self.trace.is_some() && self.ticked.is_none_or(|t| t.elapsed().as_millis() >= 500) {
            self.refresh();
        }
        self.live.clone()
    }

    fn refresh(&mut self) {
        let (Some(trace), Some(started)) = (&self.trace, self.started) else { return };
        self.ticked = Some(Instant::now());
        let names = process_names();
        let games = self.games.lock().map(|g| g.clone()).unwrap_or_default();
        let (pids, game) = game_pids(&games);
        let mut live = Live { secs: started.elapsed().as_secs_f32(), ..Default::default() };
        if let Ok(c) = trace.collector.lock() {
            if let Some(pid) = pick(&c.counts(), &names, &pids) {
                live.pid = Some(pid);
                live.exe = names.get(&pid).cloned().unwrap_or_default();
                live.name = match game {
                    Some(g) if pids.contains(&pid) => g,
                    _ => live.exe.clone(),
                };
                live.fps = c.recent_fps(pid, 1000.0);
                live.stats = stats(c.frames(pid));
                // Zacięcia liczone progiem zależnym od tempa gry - te same,
                // którym przypisywane są przyczyny.
                live.stats.hitches = c.hitch_count(pid);
                live.graph = graph(c.frames(pid), GRAPH_COLUMNS);
                let modules = &self.modules;
                live.causes = c.causes(pid, &|routine| crate::dpc::driver_of(modules, routine));
            }
        }
        self.live = live;
    }

    /// Krótki odczyt dla OSD: FPS z ostatniej sekundy, 1% low z ostatnich
    /// `BRIEF_FRAMES` klatek i liczba zacięć od startu pomiaru. Mierzony jest
    /// proces z `pids`, który wyświetlił najwięcej klatek.
    pub fn brief(&self, pids: &[u32]) -> Option<Brief> {
        let trace = self.trace.as_ref()?;
        let c = trace.collector.lock().ok()?;
        brief_of(&c, pids)
    }

    /// Kończy pomiar i zapisuje go w historii (gdy zebrano klatki).
    /// `setup` - opis włączonych opcji programu, do porównań.
    pub fn stop(&mut self, setup: &str) -> Option<Run> {
        if self.trace.is_none() {
            return None;
        }
        self.refresh();
        self.trace = None;
        self.started = None;
        let live = self.live.clone();
        if live.pid.is_none() || live.stats.frames < 10 {
            self.error = Some(
                crate::i18n::tr("Nie zarejestrowano klatek żadnego programu.", "No frames from any program were recorded.").to_owned(),
            );
            return None;
        }
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let run = Run {
            when: local_time(),
            unix,
            game: live.name,
            exe: live.exe,
            secs: live.secs,
            stats: live.stats,
            setup: setup.to_owned(),
            causes: live.causes,
        };
        self.history.push(run.clone());
        Some(run)
    }
}

#[cfg(windows)]
impl Drop for Meter {
    fn drop(&mut self) {
        // Zamknięcie programu w trakcie pomiaru: sesja śledzenia nie może zostać.
        self.trace = None;
        stop_stale();
    }
}

/// Lokalna data i godzina "RRRR-MM-DD GG:MM".
#[cfg(windows)]
fn local_time() -> String {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        ms: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(time: *mut SystemTime);
    }
    let mut t = SystemTime::default();
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lekki pomiar OSD: uruchamia się obok pełnego pomiaru i sprząta po
    /// sobie (wymaga uprawnień administratora):
    /// `cargo test fps_light_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn fps_light_live() {
        let light = Trace::start_light().expect("light trace");
        let full = Trace::start().expect("full trace next to the light one");
        std::thread::sleep(std::time::Duration::from_secs(3));
        let counts = |t: &Trace| t.collector.lock().unwrap().counts().iter().map(|(_, n)| *n).sum::<usize>();
        eprintln!("frames in 3 s: light {}, full {}", counts(&light), counts(&full));
        let raw = light.collector.lock().unwrap().context.raw;
        // Lekka sesja nie dostaje żadnych zdarzeń poza klatkami.
        assert_eq!(raw, [0; 4]);
        drop(full);
        drop(light);
        // Ponowny start działa, czyli sesja została zamknięta.
        drop(Trace::start_light().expect("restart"));
    }

    #[test]
    fn frame_cap_keeps_the_newest_frames() {
        // Limit 100 klatek: po przepełnieniu znika starsza połowa, a pomiar
        // dalej przyjmuje nowe klatki i liczy zacięcia.
        let mut c = Collector::with_cap(1.0, 100);
        let mut t = 0i64;
        for _ in 0..=1000 {
            t += 10;
            c.add(7, Source::Api, t);
        }
        assert!(c.frames(7).len() <= 100 && c.frames(7).len() >= 50);
        // Długa klatka po przepełnieniu jest widoczna jako ostatnia i jako zacięcie.
        let before = c.hitch_count(7);
        t += 200;
        c.add(7, Source::Api, t);
        assert_eq!(*c.frames(7).last().unwrap(), 200.0);
        assert_eq!(c.hitch_count(7), before + 1);
        // Odczyt dla OSD: tylko proces z listy.
        for _ in 0..200 {
            t += 10;
            c.add(7, Source::Api, t);
        }
        let b = brief_of(&c, &[7]).unwrap();
        assert!((b.fps - 100.0).abs() < 1.0 && b.low1 > 0.0 && b.hitches == before + 1);
        assert_eq!(brief_of(&c, &[8]), None);
    }

    #[test]
    fn stats_math() {
        // 990 klatek po 10 ms i 10 po 40 ms: 1% low to te 10 najwolniejszych.
        let mut f = vec![10.0f32; 990];
        f.extend([40.0f32; 10]);
        let s = stats(&f);
        assert_eq!(s.frames, 1000);
        assert!((s.avg - 1000.0 * 1000.0 / (9900.0 + 400.0)).abs() < 0.01);
        assert!((s.low1 - 25.0).abs() < 0.01);
        // 0,1 % z 1000 klatek to jedna klatka.
        assert!((s.low01 - 25.0).abs() < 0.01);
        assert!((s.min - 25.0).abs() < 0.01 && (s.max - 100.0).abs() < 0.01);
        assert_eq!(s.hitches, 0);
        // Przerwa (ładowanie) nie jest klatką, zacięcie 60 ms jest.
        let s = stats(&[10.0, 10.0, 3000.0, 60.0]);
        assert_eq!((s.frames, s.hitches), (3, 1));
        assert_eq!(stats(&[]), Stats::default());
        assert_eq!(stats(&[5000.0]).frames, 0);
    }

    #[test]
    fn collector_prefers_game_present_calls() {
        let mut c = Collector::new(1.0);
        for t in 0..100 {
            c.add(7, Source::Api, t * 10);
            // Jądro zgłasza te same klatki i dodatkowe zdarzenia.
            c.add(7, Source::Kernel, t * 10);
            c.add(7, Source::Kernel, t * 10 + 1);
            // Gra bez wywołań DXGI (Vulkan): tylko jądro.
            c.add(9, Source::Kernel, t * 5);
        }
        assert_eq!(c.frames(7).len(), 99);
        assert!(c.frames(7).iter().all(|v| (*v - 10.0).abs() < 0.001));
        assert_eq!(c.frames(9).len(), 99);
        assert!((c.recent_fps(7, 500.0) - 100.0).abs() < 0.5);
        assert!(c.frames(1).is_empty());
        assert_eq!(c.recent_fps(1, 500.0), 0.0);
    }

    #[test]
    fn picks_the_game() {
        let names: HashMap<u32, String> =
            [(1, "dwm.exe"), (2, "game.exe"), (3, "browser.exe"), (4, "TuneCenter.exe")].into_iter().map(|(p, n)| (p, n.to_string())).collect();
        let counts = [(1, 9000), (2, 500), (3, 800), (4, 700)];
        // Wykryta gra wygrywa, choć inny program ma więcej klatek.
        assert_eq!(pick(&counts, &names, &[2]), Some(2));
        // Bez wykrytej gry: najwięcej klatek poza kompozytorem i samym programem.
        assert_eq!(pick(&counts, &names, &[]), Some(3));
        assert_eq!(pick(&[(1, 100)], &names, &[]), None);
        assert_eq!(pick(&[(2, 0)], &names, &[2]), None);
    }

    /// Klatki programów na tym komputerze przez 5 s (administrator):
    /// `cargo test fps_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn fps_live() {
        let trace = Trace::start().expect("trace");
        std::thread::sleep(std::time::Duration::from_secs(5));
        let names = process_names();
        let c = trace.collector.lock().unwrap();
        let mut counts = c.counts();
        counts.sort_by(|a, b| b.1.cmp(&a.1));
        for (pid, n) in counts.iter().take(10) {
            let p = &c.procs[pid];
            let s = stats(c.frames(*pid));
            eprintln!(
                "{:<28} pid {:>6}: api {:>5} kernel {:>5} -> {} frames, avg {:.1} fps, 1% low {:.1}",
                names.get(pid).cloned().unwrap_or_default(), pid, p.api.len(), p.kernel.len(), n, s.avg, s.low1
            );
        }
        eprintln!("picked: {:?}", pick(&counts, &names, &[]).and_then(|p| names.get(&p).cloned()));
        assert!(!counts.is_empty(), "no present events");
    }
}

#[cfg(all(test, windows))]
mod meter_live {
    use super::*;

    /// Cały pomiar na tym komputerze (administrator): start, odczyt na żywo,
    /// stop z zapisem. `cargo test fps_meter_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn fps_meter_live() {
        let mut m = Meter::default();
        let before = m.history.runs.len();
        m.start();
        assert!(m.running(), "start: {:?}", m.error);
        std::thread::sleep(std::time::Duration::from_secs(8));
        let live = m.live();
        eprintln!("live: {} ({}) {:.1} fps, {:?}, {:.1} s", live.name, live.exe, live.fps, live.stats, live.secs);
        let run = m.stop("test");
        eprintln!("run: {run:?}; error: {:?}", m.error);
        assert!(!m.running());
        if let Some(r) = run {
            assert_eq!(m.history.runs.len(), before + 1);
            assert_eq!(m.history.runs[0], r);
            assert!(r.stats.frames >= 10 && r.stats.low1 <= r.stats.avg + 0.01 && r.stats.low01 <= r.stats.low1 + 0.01);
            // Test nie zostawia wpisu w historii.
            m.history.runs.remove(0);
            m.history.save();
        }
    }
}

#[cfg(test)]
mod cause_tests {
    use super::*;

    /// Kontekst z tikami w milisekundach (1 tik = 1 ms).
    fn driver(routine: u64) -> String {
        if routine >= 0x5000 { "nvlddmkm.sys".into() } else { "ndis.sys".into() }
    }

    #[test]
    fn shader_cache_paths() {
        assert!(is_shader_cache(r"\Device\HarddiskVolume3\Users\u\AppData\Local\NVIDIA\DXCache\abc.bin"));
        assert!(is_shader_cache(r"\Device\HarddiskVolume3\Users\u\AppData\Local\D3DSCache\x\y.idx"));
        assert!(is_shader_cache(r"C:\Users\u\AppData\Local\AMD\DxcCache\a"));
        assert!(!is_shader_cache(r"\Device\HarddiskVolume5\Games\X\Data\a.pak"));
    }

    #[test]
    fn classification() {
        // Zacięcie 100 ms kończące się w chwili 1000 (okno 898..=1000), gra to proces 7.
        let hitch = (1000i64, 100.0f32);
        let run = |f: &dyn Fn(&mut Context)| {
            let mut ctx = Context::default();
            f(&mut ctx);
            classify(hitch, 7, &ctx, 1.0, &driver)
        };
        assert_eq!(run(&|_| {}), Cause::Unknown);
        // Shadery: plik pamięci podręcznej otwarty przez grę, potem zapis w oknie.
        assert_eq!(
            run(&|c| {
                c.file_opened(10, 7, 0xA, r"\Device\X\Users\u\AppData\Local\NVIDIA\DXCache\a.bin");
                c.file_io(950, 7, 0xA, 4096, true, 10);
            }),
            Cause::Shader
        );
        // Ten sam zapis poza oknem albo przez inny proces nie liczy się.
        assert_eq!(
            run(&|c| {
                c.file_opened(10, 7, 0xA, r"\Device\X\NVIDIA\DXCache\a.bin");
                c.file_io(500, 7, 0xA, 4096, true, 10);
                c.file_opened(10, 9, 0xB, r"\Device\X\NVIDIA\DXCache\b.bin");
                c.file_io(950, 9, 0xB, 4096, true, 10);
            }),
            Cause::Unknown
        );
        // Sterownik: łącznie 25 ms DPC w oknie (co najmniej 2 ms i 20 % klatki).
        assert_eq!(
            run(&|c| {
                c.dpc(920, 5.0, 0x1000);
                c.dpc(940, 20.0, 0x5100);
            }),
            Cause::Driver("nvlddmkm.sys".into())
        );
        // Za mało: 10 ms z 100 ms klatki.
        assert_eq!(run(&|c| c.dpc(940, 10.0, 0x5100)), Cause::Unknown);
        // Krótkie DPC nie są w ogóle zapisywane.
        assert_eq!(
            run(&|c| {
                for t in 900..1000 {
                    c.dpc(t, 0.2, 0x5100);
                }
            }),
            Cause::Unknown
        );
        // Stronicowanie: 30 twardych błędów stron w oknie.
        assert_eq!(
            run(&|c| {
                for t in 0..30 {
                    c.fault(900 + t);
                }
            }),
            Cause::Paging
        );
        // Dysk: 4 MiB odczytu gry; zapis 256 KiB.
        assert_eq!(run(&|c| c.file_io(950, 7, 1, 4 << 20, false, 10)), Cause::DiskRead);
        assert_eq!(run(&|c| c.file_io(950, 7, 1, 256 << 10, true, 10)), Cause::DiskWrite);
        assert_eq!(run(&|c| c.file_io(950, 7, 1, 1 << 20, false, 10)), Cause::Unknown);
        // Shadery mają pierwszeństwo przed sterownikiem.
        assert_eq!(
            run(&|c| {
                c.file_opened(950, 7, 0xA, r"\Device\X\D3DSCache\a");
                c.dpc(940, 50.0, 0x5100);
            }),
            Cause::Shader
        );
    }

    #[test]
    fn hitch_threshold_follows_the_game() {
        let pace = |ms: f32, n: u32| {
            let mut p = Pace::default();
            for _ in 0..n {
                p.add(ms);
            }
            p
        };
        // Za mało klatek - stały próg.
        assert_eq!(pace(3.6, 10).hitch_ms(), 50.0);
        // 280 klatek/s: ok. 11,6 ms; 144: ok. 20,8 ms; 60 i mniej: 50 ms.
        assert!((pace(3.6, 100).hitch_ms() - 11.6).abs() < 0.1);
        assert!((pace(6.94, 100).hitch_ms() - 20.8).abs() < 0.1);
        assert_eq!(pace(16.7, 100).hitch_ms(), 50.0);
        assert_eq!(pace(33.3, 100).hitch_ms(), 50.0);
        // Pojedyncza długa klatka prawie nie rusza typowego czasu...
        let mut p = pace(4.0, 100);
        p.add(200.0);
        assert!(p.hitch_ms() < 12.7);
        // ...ale trwała zmiana tempa (menu 30 klatek/s) przesuwa go w ok. 60 klatek.
        for _ in 0..60 {
            p.add(33.3);
        }
        assert_eq!(p.hitch_ms(), 50.0);

        // Gra 250 klatek/s (tik = 1 ms, klatki co 4 ms): klatka 20 ms to zacięcie.
        let mut c = Collector::new(1.0);
        let mut t = 0i64;
        for i in 0..200 {
            t += if i == 150 { 20 } else { 4 };
            c.add(7, Source::Api, t);
        }
        assert_eq!(c.hitch_count(7), 1);
        // Ta sama klatka 20 ms w grze 60 klatek/s zacięciem nie jest.
        let mut c = Collector::new(1.0);
        let mut t = 0i64;
        for i in 0..200 {
            t += if i == 150 { 20 } else { 16 };
            c.add(7, Source::Api, t);
        }
        assert_eq!(c.hitch_count(7), 0);
    }

    #[test]
    fn graph_columns() {
        assert_eq!(graph(&[], 10), Graph::default());
        // 100 klatek po 10 ms, w środku jedna 200 ms i przerwa 2 s: razem 3,2 s.
        let mut f = vec![10.0f32; 50];
        f.push(200.0);
        f.push(2000.0);
        f.extend([10.0f32; 50]);
        let g = graph(&f, 32);
        assert!((g.secs - 3.2).abs() < 0.001);
        assert_eq!(g.columns.len(), 32);
        // Odcinek ma 100 ms: zacięcie kończy się w 700. ms, czyli w odcinku 6 albo 7.
        let hitches: Vec<usize> = g.columns.iter().enumerate().filter(|(_, c)| c.hitch).map(|(i, _)| i).collect();
        assert_eq!(hitches.len(), 1);
        assert!((6..=7).contains(&hitches[0]));
        assert_eq!(g.columns[hitches[0]].ms, 200.0);
        // Przerwa (700-2700 ms) jest zaznaczona, ale nie jest słupkiem ani zacięciem.
        assert!(g.columns[10].gap && g.columns[20].gap && g.columns[10].ms == 0.0);
        assert!(!g.columns[2].gap && g.columns[2].ms == 10.0 && !g.columns[2].hitch);
        assert_eq!(g.columns[30].ms, 10.0);
        // Liczba zacięć na wykresie zgadza się z licznikiem pomiaru.
        let mut c = Collector::new(1.0);
        let mut t = 0i64;
        c.add(7, Source::Api, 0);
        for ms in &f {
            t += *ms as i64;
            c.add(7, Source::Api, t);
        }
        assert_eq!(c.hitch_count(7), 1);
    }

    #[test]
    fn extra_sources() {
        // Zacięcie 100 ms kończące się w chwili 1000 (okno 898..=1000), gra to proces 7.
        let run = |f: &dyn Fn(&mut Context)| {
            let mut ctx = Context::default();
            f(&mut ctx);
            classify((1000, 100.0), 7, &ctx, 1.0, &driver)
        };
        // Potok graficzny tworzony 40 ms w wątku gry - kompilacja shaderów.
        assert_eq!(
            run(&|c| {
                c.pso(940, 7, 1, true, 1.0);
                c.pso(980, 7, 1, false, 1.0);
            }),
            Cause::Shader
        );
        // Za krótko (10 ms z 100), inny proces albo koniec bez początku.
        assert_eq!(
            run(&|c| {
                c.pso(940, 7, 1, true, 1.0);
                c.pso(950, 7, 1, false, 1.0);
                c.pso(900, 9, 2, true, 1.0);
                c.pso(990, 9, 2, false, 1.0);
                c.pso(990, 7, 3, false, 1.0);
            }),
            Cause::Unknown
        );
        // Liczy się tylko część wewnątrz okna: 500 ms kompilacji, z czego 2 ms w oknie.
        assert_eq!(
            run(&|c| {
                c.pso(400, 7, 1, true, 1.0);
                c.pso(900, 7, 1, false, 1.0);
            }),
            Cause::Unknown
        );
        // Pamięć karty: zasoby gry wyrzucone w oknie; innego procesu - nie.
        assert_eq!(run(&|c| c.vram_demoted(950, 7)), Cause::Vram);
        assert_eq!(run(&|c| c.vram_demoted(950, 9)), Cause::Unknown);
        assert_eq!(run(&|c| c.vram_demoted(500, 7)), Cause::Unknown);
        // Antywirus: 30 ms skanowania w oknie (dowolny proces antywirusa).
        assert_eq!(
            run(&|c| {
                c.scan(950, 4000, 1, true, 1.0);
                c.scan(980, 4000, 1, false, 1.0);
            }),
            Cause::Antivirus
        );
        // Ograniczenie procesora zgłoszone po fakcie: 3 tiki do chwili 1001.
        assert_eq!(run(&|c| c.throttled(1001, 3)), Cause::Thermal);
        assert_eq!(run(&|c| c.throttled(800, 3)), Cause::Unknown);
        // Bliższa przyczyna wygrywa z ograniczeniem procesora.
        assert_eq!(
            run(&|c| {
                c.throttled(2000, 5000);
                c.file_io(950, 7, 1, 4 << 20, false, 10);
            }),
            Cause::DiskRead
        );
    }

    #[test]
    fn io_merging_and_summary() {
        let mut c = Context::default();
        c.file_io(100, 7, 1, 1000, false, 10);
        c.file_io(105, 7, 1, 1000, false, 10);
        // Inny rodzaj albo za duży odstęp - nowy wpis.
        c.file_io(106, 7, 1, 500, true, 10);
        c.file_io(200, 7, 1, 500, true, 10);
        assert_eq!(c.io, vec![(100, 7, 2000, Io::Read), (106, 7, 500, Io::Write), (200, 7, 500, Io::Write)]);

        let s = summarize([Cause::Shader, Cause::Unknown, Cause::Shader, Cause::Driver("a.sys".into())].into_iter());
        assert_eq!(s[0], CauseCount { cause: Cause::Shader, count: 2 });
        assert_eq!(s.len(), 3);
        assert!(summarize(std::iter::empty()).is_empty());
    }

    #[test]
    fn collector_records_hitches_and_causes() {
        let mut c = Collector::new(1.0);
        // Klatki co 10 ms, jedna 80 ms (zacięcie) i przerwa 3 s (nie zacięcie).
        for t in [0i64, 10, 20, 100, 110, 3110, 3120] {
            c.add(7, Source::Api, t);
        }
        c.context.dpc(90, 30.0, 0x5100);
        let causes = c.causes(7, &driver);
        assert_eq!(causes, vec![CauseCount { cause: Cause::Driver("nvlddmkm.sys".into()), count: 1 }]);
        assert!(c.causes(99, &driver).is_empty());
    }
}

#[cfg(all(test, windows))]
mod context_live {
    use super::*;

    /// Zdarzenia tła na tym komputerze przez 6 s (administrator): DPC, błędy
    /// stron i operacje na plikach. `cargo test fps_context_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn fps_context_live() {
        let trace = Trace::start().expect("trace");
        // Odczyt pliku z tego procesu - musi trafić do zdarzeń plików.
        let exe = std::env::current_exe().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let bytes = std::fs::read(&exe).unwrap().len();
        std::thread::sleep(std::time::Duration::from_secs(4));
        let c = trace.collector.lock().unwrap();
        let own = std::process::id();
        let own_read: u64 = c.context.io.iter().filter(|x| x.1 == own && x.3 == Io::Read).map(|x| x.2).sum();
        let longest = c.context.dpcs.iter().map(|d| d.1).fold(0.0f32, f32::max);
        eprintln!(
            "dpc/isr >= 0.25 ms: {} (longest {:.2} ms), hard faults: {}, io entries: {}, shader files: {}, own reads: {} of {} bytes",
            c.context.dpcs.len(), longest, c.context.faults.len(), c.context.io.len(), c.context.shader_files.len(), own_read, bytes
        );
        eprintln!(
            "extra sources - events: d3d12 {}, vram {}, power {}, antimalware {}; kept: pso {}, scans {} (longest {:.1} ms), demotions {}, throttles {}",
            c.context.raw[0], c.context.raw[1], c.context.raw[2], c.context.raw[3],
            c.context.psos.len(), c.context.scans.len(), c.context.scans.iter().map(|s| s.1).fold(0.0f32, f32::max),
            c.context.vram.len(), c.context.throttles.len()
        );
        assert!(!c.context.io.is_empty(), "no file events");
        assert!(own_read as usize >= bytes / 2, "own read not seen");
        assert!(!c.context.dpcs.is_empty(), "no DPC events - kernel session not running");
    }
}
