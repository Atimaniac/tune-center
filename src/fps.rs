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
/// Odczyt z dysku trwający co najmniej tyle ms jest zapamiętywany.
pub const SLOW_READ_MS: f32 = 4.0;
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
    /// Płynność: średnia różnica czasu między kolejnymi klatkami (ms).
    /// Im mniej, tym równiejsze tempo klatek; średni FPS i 1% low tego nie
    /// pokazują. 0 w pomiarach sprzed tej miary.
    #[serde(default)]
    pub jitter_ms: f32,
}

/// Średnia różnica czasu między kolejnymi klatkami (ms); pary z przerwą
/// (ekran ładowania, inne okno) są pomijane.
fn jitter(frame_ms: &[f32]) -> f32 {
    let valid = |v: f32| v > 0.0 && v < GAP_MS;
    let (mut sum, mut n) = (0.0f64, 0u64);
    for pair in frame_ms.windows(2) {
        if valid(pair[0]) && valid(pair[1]) {
            sum += (pair[1] - pair[0]).abs() as f64;
            n += 1;
        }
    }
    if n == 0 {
        0.0
    } else {
        (sum / n as f64) as f32
    }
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
        jitter_ms: jitter(frame_ms),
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
    /// Typowy czas klatki źródła, z którego liczone są zacięcia (ms).
    fn typical_ms(&self) -> f32 {
        if self.api.len() * 4 >= self.kernel.len() && !self.api.is_empty() {
            self.api_pace.ms
        } else {
            self.kernel_pace.ms
        }
    }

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
    /// Okresy z ustalonym powodem ograniczenia procesora (od, do, powód) -
    /// z rejestrów procesora Intel albo tabeli PM procesora AMD.
    limits: Vec<(i64, i64, Limit)>,
    /// Okresy, w których brakowało pamięci RAM albo pamięci wirtualnej.
    low_memory: Vec<(i64, i64)>,
    /// Najmniej wolnej pamięci RAM i największe zajęcie pamięci wirtualnej.
    pub memory: Option<MemoryPeak>,
    /// Procesy mocno zajmujące procesor w kolejnych odcinkach pomiaru.
    cpu: Vec<CpuSample>,
    /// Wszystkie odcinki pomiaru, także te bez niczego w `cpu`.
    samples: usize,
    /// Długie odczyty z dysku: koniec, czas w ms, wątek, proces (0 - jeszcze
    /// nieustalony), numer zlecenia.
    slow_io: Vec<(i64, f32, u32, u32, u64)>,
    /// Ile wpisów `slow_io` ma już ustalony proces.
    io_resolved: usize,
    /// Ostrzeżenia i błędy z dziennika Windows zapisane w trakcie pomiaru.
    log: Vec<LogEntry>,
    /// Programy w tle znane z powodowania zacięć, które działały w trakcie
    /// pomiaru (produkt -> rodzaj).
    background: std::collections::BTreeMap<String, crate::hitch_apps::Group>,
    /// Tryby wyświetlania klatek każdego procesu (bezpośrednio, kompozycja).
    pub display: crate::present_mode::Tracker,
    /// Opóźnienie: znaczniki NVIDIA Reflex (PCL) i Present → ekran.
    pub latency: crate::latency::Tracker,
    /// Liczba odebranych zdarzeń każdego z czterech źródeł (diagnostyka).
    pub raw: [u64; 4],
    /// Czekanie wątków na procesor, klatki na ekranie i długie DPC/ISR z rdzeniem.
    pub sched: crate::stutter::Sched,
    /// Kto pracował na karcie graficznej.
    pub gpu: crate::hitch_events::GpuWork,
    /// Klatki oddane karcie, czekające na przerwanie o pokazaniu.
    pub flips: crate::frame_flow::Flips,
    /// Resety karty, zrzuty pamięci, zmiany ekranu i okna, urządzenia, dyski.
    moments: Vec<crate::hitch_events::Span>,
    /// Rozpoczęte przebudowy obrazu (proces, wątek) i zmiana trybu ekranu.
    swap_open: HashMap<(u32, u32), i64>,
    mode_open: Option<i64>,
    /// Przerwy w odpowiedziach routera i ponowne wysyłki TCP.
    pub net: crate::hitch_net::Net,
    /// Pamięć RAM zabrana procesowi: od, do, proces, MB.
    trims: Vec<(i64, i64, u32, u32)>,
    /// Przenoszenie danych w pamięci karty graficznej (chwile).
    moves: Vec<i64>,
    /// Szukanie shaderów w pamięci podręcznej Direct3D 12: chwila, proces,
    /// szukane i nieznalezione.
    lookups: Vec<(i64, u32, u32, u32)>,
    /// Okresy, w których na żadnym rdzeniu nic się nie działo (od, do).
    freezes: Vec<(i64, i64)>,
    /// Chwile, w których Windows zgubił zdarzenia - cisza nic wtedy nie znaczy.
    lost: Vec<i64>,
    /// Przerwy w dźwięku samego urządzenia audio.
    audio: Vec<i64>,
    /// Czas pracy dysku nad operacjami od 1 ms: koniec, ms, numer zlecenia.
    device_io: Vec<(i64, f32, u64)>,
    /// Pozostałe ślady: karta, droga klatki na ekran, procesy, biblioteki,
    /// DWM, mysz, urządzenia HID, etapy klatek Reflex.
    pub more: crate::hitch_more::More,
    /// Okres odświeżania ekranu w ms (0 - nieznany).
    pub period_ms: f32,
}

/// Przerwy w dźwięku w trakcie pomiaru: wszystkie i w chwili zacięcia.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioGaps {
    pub total: u32,
    pub with_hitch: u32,
}

/// Cisza na wszystkich rdzeniach od tylu ms to zatrzymanie komputera.
#[cfg(windows)]
const FREEZE_MS: f64 = 10.0;

/// Ustalony powód ograniczenia szybkości procesora.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// Temperatura procesora albo układu zasilania.
    Thermal,
    /// Limit mocy albo prądu: "PL1", "PL2", "ICC/VR" (Intel), "PPT", "TDC",
    /// "EDC" (AMD).
    Power(&'static str),
}

/// Skrajne wartości pamięci w trakcie pomiaru.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MemoryPeak {
    /// Najmniej wolnej pamięci RAM (MB).
    pub min_free_mb: u32,
    /// Największe zajęcie pamięci wirtualnej (RAM + plik stronicowania), w %.
    pub max_commit_pct: u8,
}

/// Proces, który w odcinku pomiaru mocno zajmował procesor.
#[derive(Clone, Debug, PartialEq)]
pub struct Hog {
    pub pid: u32,
    pub name: String,
    /// Zużyty czas procesora w przeliczeniu na rdzenie (1.0 = jeden cały).
    pub cores: f32,
}

/// Obciążenie procesora w jednym odcinku pomiaru.
#[derive(Clone, Debug, PartialEq)]
pub struct CpuSample {
    pub from: i64,
    pub to: i64,
    /// Zajęcie wszystkich procesorów logicznych razem (0-1).
    pub load: f32,
    /// Liczba procesorów logicznych.
    pub cpus: f32,
    pub top: Vec<Hog>,
    /// Programy w tle znane z powodowania zacięć (`hitch_apps`), które
    /// pracowały w odcinku; nazwa to produkt.
    pub known: Vec<Hog>,
}

/// Wpis dziennika Windows z czasu pomiaru.
#[derive(Clone, Debug, PartialEq)]
pub struct LogEntry {
    /// Czas zapisu w tikach licznika.
    pub at: i64,
    /// Źródło i numer zdarzenia, np. "disk 153".
    pub label: String,
    /// Pierwsze pole danych zdarzenia (urządzenie, program).
    pub detail: String,
}

/// Wpisy dziennika Windows jednego rodzaju i ich liczba.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LogNote {
    pub label: String,
    pub count: u32,
    #[serde(default)]
    pub detail: String,
}

/// Czy proces o tej nazwie pliku to silnik antywirusa.
pub fn is_antivirus(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "msmpeng.exe" | "avp.exe" | "ekrn.exe" | "avastsvc.exe" | "avgsvc.exe" | "bdservicehost.exe" | "vsserv.exe" | "mbamservice.exe"
            | "mcshield.exe" | "nortonsecurity.exe" | "nswscsvc.exe" | "sophosfilescanner.exe" | "coreserviceshell.exe" | "fshoster64.exe"
            | "savservice.exe" | "wrsa.exe" | "avguard.exe" | "sentinelagent.exe" | "csfalconservice.exe"
    )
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
        r"\steamapps\shadercache\",
        ".dxvk-cache",
        ".upipelinecache",
    ]
    .iter()
    .any(|k| p.contains(k))
}

impl Context {
    /// Klatka procesu `pid` jest na ekranie.
    pub fn on_screen(&mut self, pid: u32, at: i64) {
        self.latency.displayed(pid, at);
        self.sched.shown(pid, at);
    }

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
    /// Długie procedury DPC i ISR w pomiarze: liczba i najdłuższa (ms).
    pub fn dpc_summary(&self) -> (u32, f32) {
        (self.dpcs.len() as u32, self.dpcs.iter().map(|d| d.1).fold(0.0, f32::max))
    }

    /// Łączny czas DPC/ISR od 0,25 ms (ms).
    pub fn dpc_total_ms(&self) -> f32 {
        self.dpcs.iter().map(|d| d.1).sum()
    }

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

    /// Od `from` do `to` procesor był ograniczany z powodu `limit`.
    pub fn limited(&mut self, from: i64, to: i64, limit: Limit) {
        if let Some(last) = self.limits.last_mut() {
            if last.2 == limit && last.1 >= from {
                last.1 = to;
                return;
            }
        }
        if self.limits.len() < 200_000 {
            self.limits.push((from, to, limit));
        }
    }

    /// Stan pamięci w odcinku `from..to`: wolna pamięć RAM (MB), zajęcie
    /// pamięci wirtualnej (%) i czy to już niedobór.
    pub fn memory_sample(&mut self, from: i64, to: i64, free_mb: u32, commit_pct: u8, low: bool) {
        let peak = self.memory.get_or_insert(MemoryPeak { min_free_mb: free_mb, max_commit_pct: commit_pct });
        peak.min_free_mb = peak.min_free_mb.min(free_mb);
        peak.max_commit_pct = peak.max_commit_pct.max(commit_pct);
        if !low {
            return;
        }
        if let Some(last) = self.low_memory.last_mut() {
            if last.1 >= from {
                last.1 = to;
                return;
            }
        }
        if self.low_memory.len() < 200_000 {
            self.low_memory.push((from, to));
        }
    }

    /// Windows zabrał procesowi `mb` pamięci RAM w odcinku `from..to`.
    pub fn trimmed(&mut self, from: i64, to: i64, pid: u32, mb: u32) {
        crate::stutter::push_recent(&mut self.trims, (from, to, pid, mb), 10_000);
    }

    /// Sterownik pamięci karty zaczął przenosić zasób w inne miejsce.
    pub fn vram_moved(&mut self, at: i64) {
        crate::stutter::push_recent(&mut self.moves, at, 1_000_000);
    }

    /// Kompilacje shaderów (tworzenie potoków Direct3D 12) procesu w całym
    /// pomiarze; `None`, gdy żadnej nie było i gra nie szukała shaderów w
    /// pamięci podręcznej (np. inne API niż Direct3D 12).
    pub fn compiles(&self, pid: u32) -> Option<Compiles> {
        let mut c = Compiles::default();
        for p in self.psos.iter().filter(|p| p.2 == pid) {
            c.count += 1;
            c.total_ms += p.1;
            c.longest_ms = c.longest_ms.max(p.1);
        }
        let mut looked = false;
        for l in self.lookups.iter().filter(|l| l.1 == pid) {
            looked = true;
            c.cache_misses += l.3;
        }
        (c.count > 0 || looked).then_some(c)
    }

    /// Wynik szukania shaderów potoku w pamięci podręcznej.
    pub fn looked_up(&mut self, at: i64, pid: u32, wanted: u32, missed: u32) {
        if wanted > 0 {
            crate::stutter::push_recent(&mut self.lookups, (at, pid, wanted, missed), 1_000_000);
        }
    }

    /// Na żadnym rdzeniu nic się nie działo od `from` do `to`.
    pub fn frozen(&mut self, from: i64, to: i64) {
        crate::stutter::push_recent(&mut self.freezes, (from, to), 10_000);
    }

    /// Ile razy Windows zgłosił zgubienie zdarzeń.
    #[cfg(test)]
    pub fn lost_count(&self) -> usize {
        self.lost.len()
    }

    /// Windows zgubił zdarzenia.
    pub fn events_lost(&mut self, at: i64) {
        crate::stutter::push_recent(&mut self.lost, at, 10_000);
    }

    pub fn audio_gap(&mut self, at: i64) {
        crate::stutter::push_recent(&mut self.audio, at, 100_000);
    }

    /// Dysk pracował nad zleceniem `irp` przez `ms`.
    pub fn device_io(&mut self, end: i64, ms: f32, irp: u64) {
        crate::stutter::push_recent(&mut self.device_io, (end, ms, irp), 500_000);
    }

    /// Przerwy w dźwięku; `hitches` - (koniec, ms) zacięć, po kolei.
    pub fn audio_gaps(&self, hitches: &[(i64, f32)], ticks_per_ms: f64) -> AudioGaps {
        // Bufor dźwięku opróżnia się chwilę po zatrzymaniu.
        let near = (100.0 * ticks_per_ms) as i64;
        let hit = |at: i64| {
            let i = hitches.partition_point(|h| h.0 + near < at);
            hitches.get(i).is_some_and(|(end, ms)| end - (*ms as f64 * ticks_per_ms) as i64 <= at)
        };
        AudioGaps { total: self.audio.len() as u32, with_hitch: self.audio.iter().filter(|at| hit(**at)).count() as u32 }
    }

    /// Cały komputer stał przez co najmniej 30 % okna zacięcia.
    fn stopped(&self, start: i64, end: i64, ticks_per_ms: f64) -> bool {
        let near = (2000.0 * ticks_per_ms) as i64;
        if self.lost.iter().any(|t| *t >= start - near && *t <= end + near) {
            return false;
        }
        let still: i64 = self.freezes.iter().map(|(a, b)| ((*b).min(end) - (*a).max(start)).max(0)).sum();
        still > 0 && still * 10 >= (end - start) * 3
    }

    /// Wszystkie shadery szukane przez grę w oknie były już gotowe; `None` -
    /// Direct3D nie podał wyniku szukania.
    fn shaders_ready(&self, pid: u32, start: i64, end: i64) -> Option<bool> {
        let mut seen = self.lookups.iter().filter(|l| l.1 == pid && l.0 >= start && l.0 <= end).peekable();
        seen.peek()?;
        Some(seen.all(|l| l.3 == 0))
    }

    /// Czas samego dysku w odczycie, który skończył się w `end` i trwał `ms`
    /// razem z kolejką; `None` - brak pary.
    fn device_ms(&self, end: i64, ms: f32, irp: u64, ticks_per_ms: f64) -> Option<f32> {
        // Dysk kończy przed zgłoszeniem odczytu, najwcześniej na jego początku.
        let from = end - ((ms as f64 + 1.0) * ticks_per_ms) as i64;
        let to = end + ticks_per_ms as i64;
        self.device_io.iter().filter(|d| d.2 == irp && d.0 >= from && d.0 <= to).map(|d| d.1).reduce(f32::max)
    }

    /// Czy w oknie przenoszono dane w pamięci karty wyraźnie częściej niż
    /// zwykle (co najmniej 4 razy i 5 razy gęściej niż w całym pomiarze).
    fn vram_moving(&self, start: i64, end: i64) -> bool {
        let inside = self.moves.iter().filter(|t| **t >= start && **t <= end).count() as f64;
        let (Some(first), Some(last)) = (self.moves.first(), self.moves.last()) else { return false };
        let usual = self.moves.len() as f64 * (end - start) as f64 / (last - first).max(end - start).max(1) as f64;
        // Krótka seria to cały zapis: nie ma z czym porównać.
        inside >= 4.0 && (inside >= usual * 5.0 || inside == self.moves.len() as f64)
    }

    /// Procesy zajmujące procesor w odcinku pomiaru (tylko odcinki, w
    /// których któryś proces coś znaczył).
    pub fn cpu_sample(&mut self, sample: CpuSample) {
        self.samples += 1;
        if (!sample.top.is_empty() || !sample.known.is_empty()) && self.cpu.len() < 400_000 {
            self.cpu.push(sample);
        }
    }

    /// Program z katalogu pracował w co najmniej połowie całego pomiaru: to,
    /// że pracował też w chwili zacięcia, niczego wtedy nie dowodzi.
    fn always_active(&self, name: &str) -> bool {
        let active = self.cpu.iter().filter(|s| s.known.iter().any(|h| h.name == name)).count();
        self.samples >= 20 && active * 2 >= self.samples
    }

    /// Programy w tle z katalogu `hitch_apps` działające teraz.
    pub fn background_running(&mut self, programs: impl Iterator<Item = crate::hitch_apps::Known>) {
        for k in programs {
            if self.background.len() < 200 {
                self.background.entry(k.product.to_owned()).or_insert(k.group);
            }
        }
    }

    /// Programy w tle z katalogu, które działały w trakcie pomiaru.
    pub fn background_list(&self) -> Vec<BackgroundApp> {
        self.background.iter().map(|(product, group)| BackgroundApp { product: product.clone(), group: *group }).collect()
    }

    /// Odczyt z dysku trwający `ms`, zlecony przez wątek `tid`.
    pub fn slow_read(&mut self, end: i64, ms: f32, tid: u32, irp: u64) {
        if (SLOW_READ_MS..60_000.0).contains(&ms) && self.slow_io.len() < 1_000_000 {
            self.slow_io.push((end, ms, tid, 0, irp));
        }
    }

    /// Przypisuje nowe długie odczyty do procesów (`threads`: wątek -> proces).
    pub fn resolve_reads(&mut self, threads: &HashMap<u32, u32>) {
        for io in &mut self.slow_io[self.io_resolved..] {
            io.3 = threads.get(&io.2).copied().unwrap_or(0);
        }
        self.io_resolved = self.slow_io.len();
    }

    /// Zdarzenie zatrzymujące grę w okresie `from..=to`.
    pub fn moment(&mut self, from: i64, to: i64, what: crate::hitch_events::Moment) {
        if self.moments.len() < 10_000 {
            self.moments.push(crate::hitch_events::Span { from, to, what });
        }
    }

    /// Początek albo koniec przebudowy obrazu gry (DXGI ResizeBuffers,
    /// SetFullscreenState); liczy się od 5 ms.
    pub fn swap_chain(&mut self, at: i64, pid: u32, tid: u32, start: bool, ms_per_tick: f64) {
        if let Some(ms) = span(&mut self.swap_open, (pid, tid), at, start, ms_per_tick) {
            if ms >= 5.0 {
                self.moment(at - (ms as f64 / ms_per_tick) as i64, at, crate::hitch_events::Moment::SwapChain(pid));
            }
        }
    }

    /// Zmiana trybu ekranu (Win32k): początek i koniec.
    pub fn mode_change(&mut self, at: i64, start: bool) {
        if start {
            self.mode_open = Some(at);
        } else if let Some(from) = self.mode_open.take() {
            self.moment(from, at, crate::hitch_events::Moment::DisplayMode);
        }
    }

    /// Wpis dziennika Windows.
    pub fn logged(&mut self, entry: LogEntry) {
        if self.log.len() < 10_000 {
            self.log.push(entry);
        }
    }

    /// Wpisy dziennika pogrupowane po źródle, od najczęstszych.
    pub fn log_notes(&self) -> Vec<LogNote> {
        let mut notes: Vec<LogNote> = Vec::new();
        for e in &self.log {
            match notes.iter_mut().find(|n| n.label == e.label) {
                Some(n) => n.count += 1,
                None => notes.push(LogNote { label: e.label.clone(), count: 1, detail: e.detail.clone() }),
            }
        }
        notes.sort_by(|a, b| b.count.cmp(&a.count).then(a.label.cmp(&b.label)));
        notes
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

/// Nazwa procesu kompresji pamięci Windows - jego praca to objaw braku RAM.
const MEMORY_COMPRESSION: &str = "Memory Compression";

/// Po tylu ms od zacięcia jego przyczyna już się nie zmienia.
const SETTLE_MS: f64 = 10_000.0;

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
    /// Firmware ograniczał szybkość procesora, powód nieustalony (w starszych
    /// pomiarach zapisywane jako "Thermal").
    #[serde(rename = "Thermal")]
    Throttle,
    /// Dławienie termiczne: procesor albo jego zasilanie osiągnęły limit
    /// temperatury.
    Overheat,
    /// Procesor ograniczony limitem mocy albo prądu (PL1, PL2, PPT, TDC, EDC).
    PowerLimit(String),
    /// Brakowało pamięci RAM albo pamięci wirtualnej.
    LowMemory,
    /// Dysk długo odpowiadał na odczyt zlecony przez grę.
    SlowDisk,
    /// Inny program pracował w tym czasie na karcie graficznej (nazwa pliku).
    GpuBusy(String),
    /// Karta graficzna przestała odpowiadać i została zresetowana.
    GpuReset,
    /// Windows zatrzymał wszystkie rdzenie, żeby zapisać zrzut pamięci.
    MemoryDump,
    /// Zmiana trybu ekranu albo podłączenie monitora.
    DisplayMode,
    /// Gra przebudowała obraz (rozmiar, pełny ekran).
    SwapChain,
    /// Aktywne okno przeszło z gry do innego programu (nazwa) albo z powrotem.
    Focus(String),
    /// Urządzenie podłączone, odłączone albo blokujące sterowniki (nazwa).
    Device(String),
    /// Dysk nie odpowiedział w terminie albo został zresetowany.
    DiskStall,
    /// Inny program mocno zajmował procesor (nazwa pliku).
    App(String),
    /// Windows zapisał w dzienniku ostrzeżenie albo błąd (źródło i numer).
    Log(String),
    /// Wątek gry był gotowy do pracy, ale czekał na procesor - zajmował go inny
    /// program (nazwa pliku), a pusty tekst: rdzeń budził się z uśpienia.
    Starved(String),
    /// Wczytywanie gotowych shaderów z pamięci podręcznej (bez kompilacji).
    ShaderLoad,
    /// Na żadnym rdzeniu procesora nic się nie działo: stał cały komputer.
    Freeze,
    /// Odczyt gry czekał w kolejce Windows, sam dysk odpowiadał szybko.
    DiskQueue,
    /// Przerwa w sieci: router nie odpowiadał albo gra wysyłała pakiety ponownie.
    Network,
    /// Wątek gry oddający klatki sam liczył przez większość klatki.
    GameWork,
    /// Wątek gry oddający klatki czekał na inny wątek tej samej gry.
    GameWait,
    /// Wątek gry czekał, aż obudzi go inny program (nazwa pliku).
    WaitedFor(String),
    /// Windows zabrał grze pamięć RAM, która potem musiała wrócić.
    Trimmed,
    /// Sterownik przenosił dane w pamięci karty graficznej.
    VramMove,
    /// Pracował program w tle znany z powodowania zacięć (RGB, monitorowanie
    /// sprzętu, nagrywanie, launcher, ukryta aplikacja WWW) - nazwa produktu.
    Background(String),
    /// Karta graficzna zwolniła: hamulec zasilania, spowolnienie sprzętowe
    /// albo temperatura (klucz z `hitch_more::GpuSlow::key`).
    GpuSlow(String),
    /// Główny wątek gry pracował głównie na rdzeniach energooszczędnych (E).
    ECore,
    /// Klatki gry zmieniły drogę na ekran: `true` - wróciły na flip
    /// niezależny, `false` - zeszły z niego do kompozycji pulpitu.
    Flip(bool),
    /// Tuż przed zacięciem uruchomił się program albo zadanie Windows (nazwa).
    Started(String),
    /// Gra wczytała bibliotekę DLL (nazwa pliku).
    DllLoad(String),
    /// Kompozytor pulpitu (DWM) spóźnił się z pokazaniem obrazu.
    DwmLate,
    /// Ta klatka długo liczyła się na karcie graficznej.
    GpuFrame,
    /// Gra czekała, aż karta skończy pracę.
    GpuSync,
    /// Gra z NVIDIA Reflex: etap klatki, który zajął większość zacięcia
    /// (klucz z `hitch_more::Stage::key`).
    Stage(String),
    /// V-Sync: klatka spóźniona o chwilę czekała na kolejne odświeżenie.
    VSync,
    /// Bardzo dużo odczytów myszy (4000+/s) przy pracującym wątku gry.
    MouseFlood,
    /// Gra spała z grubym zegarem Windows (15,6 ms).
    CoarseTimer,
    /// Program skanował urządzenia HID (pady, myszy) - nazwa programu.
    DeviceScan(String),
    /// Gra została zamrożona przez inny program.
    GameFrozen,
    /// Migawka VSS wstrzymała zapisy na dyskach (punkt przywracania, kopia).
    Snapshot,
    /// Zmiana domyślnego urządzenia dźwięku albo jego stanu (nazwa urządzenia).
    AudioDevice(String),
    /// Metoda firmware ACPI wykonywana długo (nazwa metody).
    Acpi(String),
    /// Sterownik długo przydzielał ciągłą pamięć fizyczną.
    MemoryAlloc,
    /// Urządzenie USB: "wake" - budziło się z uśpienia, "reset" - reset.
    Usb(String),
    /// Windows obciął grze budżet pamięci karty.
    VramBudget,
    /// Przechwytywanie ekranu rozpoczęte albo zakończone.
    Capture,
    /// Skanowanie Wi-Fi w czasie przerwy w sieci.
    WifiScan,
    /// Obniżony priorytet gry: "cpu", "io" albo "page".
    GamePriority(String),
    /// Inny program uruchomił śledzenie zdarzeń (nazwa sesji).
    TraceSession(String),
    /// Plan zasilania przełączony przez program (nazwa) albo "energy-saver".
    PowerChange(String),
    /// Ograniczenie procesora z firmware: "thermal", "bios", "platform".
    CpuCap(String),
    /// Strefa termiczna ACPI zaczęła chłodzić (nazwa strefy).
    ThermalZone(String),
    /// Przerwanie urządzenia przeniesione na inny rdzeń (sterownik).
    IrqMoved(String),
    /// Zmiana profilu zarządzania procesorem (nazwa profilu).
    Profile(String),
    /// Windows zatrzymał system, żeby zapisać zrzut pamięci na żywo (kod błędu).
    LiveDump(String),
    /// Odśmiecanie pamięci .NET w grze (generacja).
    GarbageCollection(u32),
    /// Windows odbudowywał listę trybów ekranu (wykrywanie monitora).
    ModeRebuild,
    /// Blokada sterownika karty: "" - gra czekała, inaczej program, który ją trzymał.
    AdapterLock(String),
    /// Menedżer pamięci karty wstrzymał urządzenie albo porządkował pamięć.
    VramManager,
    /// Gra czekała na przeniesienie danych do pamięci karty (`true` - ponad budżet).
    Residency(bool),
    /// Gra używała co najmniej 95 % przydzielonej pamięci karty.
    VramFull,
    /// Seria przydziałów pamięci karty w trakcie klatki.
    GpuAlloc,
    /// Sprawdzanie podpisu wczytywanej biblioteki (nazwa pliku).
    CodeIntegrity(String),
    /// Wątek gry czekał na zapis rejestru na dysk.
    RegistryWait,
    /// Urządzenie PnP: wykrywanie, start, usunięcie albo reset (nazwa).
    Pnp(String),
    /// Karta nie przełączyła się na czas na pracę gry (wywłaszczanie).
    GpuPreempt,
    /// DWM odbudował urządzenie albo zmienił okres odświeżania.
    DwmChange,
    /// Zmiana albo wyłączenie warstw MPO.
    Mpo,
    /// Windows zaparkował rdzenie, a wątek gry czekał na procesor.
    CoreParking,
    /// Długie wysyłanie poleceń do karty (ExecuteCommandLists).
    Submit,
    /// Sterownik pracował w tle dla gry (np. ponowna kompilacja shaderów).
    DriverWork,
    /// Sterownik wstrzymał flip (generowanie klatek).
    FramePacing,
    /// Present czekał na zwolnienie bufora.
    BufferWait,
    /// Silnik gry sam zapisał w logu przyczynę ("unload", "async-flush", "pso", "hitch").
    EngineLog(String),
    /// Zapytanie WMI programu (nazwa programu i zapytanie).
    Wmi(String),
    /// Pamięć podręczna shaderów Windows pełna - shadery kompilują się od nowa.
    ShaderCacheFull,
    /// Globalna blokada interfejsu Windows (UserCrit): "" - gra czekała,
    /// inaczej program, który ją trzymał.
    UiLock(String),
    /// Zapytanie DNS w wątku gry (szukana nazwa).
    Dns(String),
    /// Duży TRIM na dysku w chwili wolnego odczytu.
    Trim,
    /// Gra czytała albo zapisywała plik w folderze OneDrive.
    OneDrive,
    /// Od serwera gry nic nie przychodziło, choć gra wysyłała, a router odpowiadał.
    ServerSilent,
    /// Karta była w niskim stanie zasilania albo z niskim zegarem pamięci.
    GpuLowClock,
    /// Dysk blisko temperatury ostrzegawczej (nazwa).
    DiskHot(String),
    /// Urządzenie wróciło z oszczędzania energii (nazwa urządzenia).
    DeviceWake(String),
    /// Dysk budził się z oszczędzania energii przed odczytem gry.
    DiskWake,
    /// Dysk talerzowy rozpędzał się po uśpieniu.
    DiskSpinUp,
    /// Sterownik dysku wstrzymał port albo urządzenie (reset, odzyskiwanie).
    DiskPause,
    /// Podłączono (`true`) albo odłączono ładowarkę laptopa.
    PowerSource(bool),
    /// Program włączył albo zmienił ochronę HDCP (nazwa programu).
    Hdcp(String),
    /// Zadanie aktualizacji Secure Boot zapisywało zmienne UEFI.
    SecureBoot,
    /// Karta graficzna zmieniała stan zasilania (budzenie).
    GpuWake,
    /// Wi-Fi 2,4 GHz i Bluetooth dzielą pasmo w chwili przerwy w sieci.
    WifiBtCoex,
    /// Główny wątek gry przeskakiwał między blokami rdzeni (CCD).
    CcdHop,
    /// Gra wczytała znany moduł zabezpieczeń (nazwa pliku).
    SecurityModule(String),
}

/// Program w tle znany z powodowania zacięć, działający w trakcie pomiaru.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundApp {
    pub product: String,
    pub group: crate::hitch_apps::Group,
}

/// Przyczyna i liczba zacięć.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CauseCount {
    pub cause: Cause,
    pub count: u32,
}

/// Co działo się w oknie zacięcia `(koniec, czas ms)` procesu `pid`.
/// `ticks_per_ms` przelicza czas; `driver` zamienia adres procedury na nazwę.
pub fn classify(hitch: (i64, f32), typical_ms: f32, pid: u32, ctx: &Context, ticks_per_ms: f64, driver: &dyn Fn(u64) -> String) -> Cause {
    let (end, ms) = hitch;
    // Okno: cała długa klatka i 2 ms przed nią.
    let start = end - ((ms as f64 + 2.0) * ticks_per_ms) as i64;
    let inside = |t: i64| t >= start && t <= end;

    // Zdarzenia, które same zatrzymują grę: reset karty, zapis zrzutu pamięci,
    // zmiana trybu ekranu i przebudowa obrazu gry (w tej kolejności).
    use crate::hitch_events::Moment;
    let moments = || ctx.moments.iter().filter(|s| s.from <= end && start <= s.to).map(|s| &s.what);
    for (what, cause) in [
        (Moment::GpuReset, Cause::GpuReset),
        (Moment::MemoryDump, Cause::MemoryDump),
        (Moment::DisplayMode, Cause::DisplayMode),
        (Moment::SwapChain(pid), Cause::SwapChain),
    ] {
        if moments().any(|m| *m == what) {
            return cause;
        }
    }

    use crate::hitch_more::Mark as M3;
    let near3 = |ms: f64| (ms * ticks_per_ms) as i64;
    // Zrzut pamięci na żywo zatrzymuje wszystkie rdzenie.
    if let Some(M3::LiveDump(code)) = ctx.more.mark_near(start, end, near3(1000.0), |m| matches!(m, M3::LiveDump(_))) {
        return Cause::LiveDump(code.clone());
    }
    if ctx.more.mark_near(start, end, 0, |m| *m == M3::ModeCache).is_some() {
        return Cause::ModeRebuild;
    }
    // Zadanie aktualizacji Secure Boot (zapis zmiennych UEFI) do 30 s wcześniej.
    if ctx.more.mark_near(start, end, near3(30_000.0), |m| *m == M3::SecureBoot).is_some() {
        return Cause::SecureBoot;
    }
    // Cały komputer stał: żaden program ani sterownik nie jest wtedy winny.
    if ctx.stopped(start, end, ticks_per_ms) {
        return Cause::Freeze;
    }
    // Odśmiecanie pamięci .NET w grze: co najmniej 4 ms i 30 % klatki.
    let gc = ctx.more.overlap(start, end, |m| matches!(m, M3::Gc(p, _) if *p == pid));
    if gc as f64 >= 4.0 * ticks_per_ms && gc as f64 >= ms as f64 * 0.3 * ticks_per_ms {
        if let Some(M3::Gc(_, generation)) = ctx.more.mark_near(start, end, 0, |m| matches!(m, M3::Gc(p, _) if *p == pid)) {
            return Cause::GarbageCollection(*generation);
        }
    }
    // Druga runda: zdarzenia systemu wiązane z oknem (z zapasem przed nim).
    use crate::hitch_more::Mark;
    let before = |ms: f64| (ms * ticks_per_ms) as i64;
    let marks = &ctx.more;
    if marks.mark_near(start, end, before(100.0), |m| *m == Mark::Frozen(pid)).is_some() {
        return Cause::GameFrozen;
    }
    if marks.mark_near(start, end, 0, |m| *m == Mark::Snapshot).is_some() {
        return Cause::Snapshot;
    }
    // Pamięć podręczna shaderów: zapis lub odczyt przez grę w tym oknie.
    let cache_full = ctx.more.mark_near(i64::MIN / 2, i64::MAX / 2, 0, |m| *m == M3::ShaderCacheFull).is_some();
    let shader = || match ctx.shaders_ready(pid, start, end) {
        Some(true) => Cause::ShaderLoad,
        _ if cache_full => Cause::ShaderCacheFull,
        _ => Cause::Shader,
    };
    if ctx.io.iter().any(|(t, p, _, kind)| *kind == Io::Shader && *p == pid && inside(*t)) {
        return shader();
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
        return shader();
    }
    // Pamięć karty: sterownik wyrzucał z niej zasoby gry.
    if ctx.vram.iter().any(|(t, p)| *p == pid && inside(*t)) {
        return Cause::Vram;
    }
    if ctx.vram_moving(start, end) {
        return Cause::VramMove;
    }
    if marks.mark_near(start, end, before(1000.0), |m| *m == Mark::VramBudget(pid)).is_some() {
        return Cause::VramBudget;
    }
    // Gra czekała na przeniesienie danych do pamięci karty (co najmniej 2 ms).
    if ctx.more.overlap(start, end, |m| matches!(m, M3::Residency(p, _) if *p == pid)) as f64 >= 2.0 * ticks_per_ms {
        let over = ctx.more.mark_near(start, end, 0, |m| matches!(m, M3::Residency(p, true) if *p == pid)).is_some();
        return Cause::Residency(over);
    }
    if ctx.more.mark_near(start, end, 0, |m| *m == M3::VramManager).is_some() {
        return Cause::VramManager;
    }
    // Blokada sterownika karty: gra czekała albo inny program trzymał ją wyłącznie.
    let own = std::process::id();
    if ctx.more.overlap(start, end, |m| *m == M3::AdapterWait(pid)) as f64 >= 2.0 * ticks_per_ms {
        let holder = ctx.more.mark_near(start, end, 0, |m| matches!(m, M3::AdapterHeld(p) if *p != pid && *p != own));
        return Cause::AdapterLock(match holder {
            Some(M3::AdapterHeld(p)) => ctx.sched.name(*p),
            _ => String::new(),
        });
    }
    // Seria przydziałów pamięci karty przez grę: 64 MB albo 32 przydziały.
    let (count, bytes) = ctx.more.marks().iter().filter(|(a, _, m)| *a >= start && *a <= end && matches!(m, M3::GpuAlloc(p, _) if *p == pid)).fold((0usize, 0u64), |(n, b), (_, _, m)| match m {
        M3::GpuAlloc(_, size) => (n + 1, b + size),
        _ => (n, b),
    });
    if count >= 32 || bytes >= 64 << 20 {
        return Cause::GpuAlloc;
    }
    if ctx.more.mark_near(start, end, near3(2000.0), |m| *m == M3::VramFull(pid)).is_some() {
        return Cause::VramFull;
    }
    // Dysk bez odpowiedzi albo urządzenie blokujące sterowniki.
    for m in moments() {
        match m {
            Moment::DiskStall => return Cause::DiskStall,
            Moment::Device(name) => return Cause::Device(name.clone()),
            _ => {}
        }
    }
    // Gra wczytała bibliotekę DLL w trakcie klatki (blokada wczytywania,
    // odczyt z dysku, sprawdzenie przez antywirus).
    // Sprawdzanie podpisu biblioteki wczytywanej przez grę: co najmniej 2 ms.
    if let Some((t, M3::CodeCheck(_, name))) = ctx.more.marks().iter().filter(|(a, b, m)| *a <= end && start <= *b && matches!(m, M3::CodeCheck(p, _) if *p == pid)).map(|(a, b, m)| ((*b).min(end) - (*a).max(start), m)).max_by_key(|x| x.0) {
        if t as f64 >= 2.0 * ticks_per_ms {
            return Cause::CodeIntegrity(name.clone());
        }
    }
    if let Some(dll) = ctx.more.dll_in(pid, start, end) {
        if crate::hitch_more::is_security_module(&dll) {
            return Cause::SecurityModule(dll);
        }
        return Cause::DllLoad(dll);
    }
    // Globalna blokada interfejsu Windows: wątek gry czekał co najmniej 4 ms i 30 % klatki.
    let ui = ctx.more.overlap(start, end, |m| *m == M3::UiWait(pid)) as f64;
    if ui >= 4.0 * ticks_per_ms && ui >= ms as f64 * 0.3 * ticks_per_ms {
        let own = std::process::id();
        let holder = ctx.more.marks().iter().filter(|(a, b, m)| *a <= end && start <= *b && matches!(m, M3::UiHeld(p) if *p != pid && *p != own)).max_by_key(|(a, b, _)| b - a);
        return Cause::UiLock(match holder {
            Some((_, _, M3::UiHeld(p))) => ctx.sched.name(*p),
            _ => String::new(),
        });
    }
    // Wątek gry czekał na odpowiedź DNS przez co najmniej pół klatki.
    if let Some((t, M3::Dns(_, name))) = ctx.more.marks().iter().filter(|(a, b, m)| *a <= end && start <= *b && matches!(m, M3::Dns(p, _) if *p == pid)).map(|(a, b, m)| ((*b).min(end) - (*a).max(start), m)).max_by_key(|x| x.0) {
        if t as f64 >= ms as f64 * 0.5 * ticks_per_ms {
            return Cause::Dns(name.clone());
        }
    }
    // Wątek gry czekał na zapis rejestru (co najmniej 2 ms).
    if ctx.more.overlap(start, end, |m| *m == M3::RegistryWait(pid)) as f64 >= 2.0 * ticks_per_ms {
        return Cause::RegistryWait;
    }
    // Skanowanie urządzeń HID: co najmniej 5 otwarć w oknie (np. Steam Input).
    if let Some(p) = ctx.more.hid_scan(start, end, 5) {
        return Cause::DeviceScan(ctx.sched.name(p));
    }
    // Urządzenie PnP: wykrywanie, start, usunięcie, reset w trakcie klatki.
    if let Some(M3::Pnp(name)) = ctx.more.mark_near(start, end, 0, |m| matches!(m, M3::Pnp(_))) {
        return Cause::Pnp(name.clone());
    }
    // Urządzenie wróciło z oszczędzania energii (w oknie albo 50 ms wcześniej).
    if let Some(M3::DeviceWake(name)) = ctx.more.mark_near(start, end, near3(50.0), |m| matches!(m, M3::DeviceWake(_))) {
        return Cause::DeviceWake(name.clone());
    }
    // Urządzenie USB: reset albo budzenie z uśpienia w trakcie klatki.
    if marks.mark_near(start, end, 0, |m| *m == Mark::UsbReset).is_some() {
        return Cause::Usb("reset".into());
    }
    // Dziennik Windows: ostrzeżenie albo błąd sprzętu, sterownika, dysku lub
    // programu zapisany w oknie (z zapasem 250 ms - wpis powstaje po fakcie).
    let slack = (250.0 * ticks_per_ms) as i64;
    if let Some(e) = ctx.log.iter().find(|e| e.at >= start - slack && e.at <= end + slack) {
        return Cause::Log(e.label.clone());
    }
    // Firmware ACPI albo przydział ciągłej pamięci przez sterownik: co
    // najmniej 2 ms (1 ms) w oknie.
    let longest = |want: &dyn Fn(&Mark) -> bool| {
        ctx.more.marks().iter().filter(|(a, b, m)| *a <= end && start <= *b && want(m)).max_by_key(|(a, b, _)| (*b).min(end) - (*a).max(start)).filter(|(a, b, _)| (*b).min(end) - (*a).max(start) > 0).map(|(a, b, m)| ((((*b).min(end) - (*a).max(start)) as f64 / ticks_per_ms) as f32, m.clone()))
    };
    if let Some((t, Mark::Acpi(name))) = longest(&|m| matches!(m, Mark::Acpi(_))) {
        if t >= 2.0 {
            return Cause::Acpi(name);
        }
    }
    if longest(&|m| *m == Mark::Alloc).is_some_and(|(t, _)| t >= 1.0) {
        return Cause::MemoryAlloc;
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
    // Inny program obniżył priorytet gry (procesor, dysk, pamięć) do 1 s wcześniej.
    // Tylko główny wątek gry - gry same obniżają priorytet wątków roboczych
    // i wczytujących dane.
    let main = ctx.sched.main_thread(pid);
    if let Some(Mark::Priority(_, _, kind)) = marks.mark_near(start, end, before(1000.0), |m| matches!(m, Mark::Priority(p, t, _) if *p == pid && Some(*t) == main)) {
        return Cause::GamePriority((*kind).to_owned());
    }
    // Wątek gry czekał na procesor co najmniej 4 ms i łącznie 20 % klatki
    // (przełączenia kontekstu: kto zajmował rdzeń albo budzenie rdzenia).
    if let Some((longest, total, who, _)) = crate::stutter::starved(&ctx.sched, pid, start, end) {
        if longest >= 4.0 && total >= ms * 0.2 {
            // Rdzenie zaparkowane albo zawężone tuż przed czekaniem.
            if ctx.more.mark_near(start, end, near3(100.0), |m| *m == M3::CoreParked).is_some() {
                return Cause::CoreParking;
            }
            return Cause::Starved(who.unwrap_or_default());
        }
    }
    // Karta zmieniała stan zasilania (co najmniej 2 ms w oknie).
    if ctx.more.overlap(start, end, |m| *m == M3::GpuWake) as f64 >= 2.0 * ticks_per_ms {
        return Cause::GpuWake;
    }
    // Karta opóźniła przełączenie się na pracę gry (wywłaszczanie).
    if ctx.more.mark_near(start, end, 0, |m| *m == M3::Preempt(pid)).is_some() {
        return Cause::GpuPreempt;
    }
    // Karta graficzna: inny program pracował na silniku gry co najmniej 4 ms i
    // 30 % klatki.
    if let Some((other, busy)) = ctx.gpu.other(pid, start, end) {
        if busy >= 4.0 && busy >= ms * 0.3 {
            return Cause::GpuBusy(ctx.sched.name(other));
        }
    }
    let touches = |from: i64, to: i64| from <= end && start <= to;
    // Procesy zajmujące procesor w odcinkach pomiaru obejmujących okno.
    let hogs = || ctx.cpu.iter().filter(|s| touches(s.from, s.to)).flat_map(|s| s.top.iter().map(move |h| (s, h))).filter(|(_, h)| h.pid != pid);
    // Pamięć: twarde błędy stron przy niedoborze pamięci albo kompresja
    // pamięci zajmująca procesor; samo stronicowanie od 30 błędów stron.
    let faults = ctx.faults.iter().filter(|t| inside(**t)).count();
    // Pamięć zabrana grze wraca przez błędy stron jeszcze przez chwilę (2 s).
    let returning = (2000.0 * ticks_per_ms) as i64;
    if ctx.trims.iter().any(|t| t.2 == pid && touches(t.0, t.1 + returning)) {
        return Cause::Trimmed;
    }
    let short = ctx.low_memory.iter().any(|(from, to)| touches(*from, *to));
    if (faults >= 10 && short) || hogs().any(|(_, h)| h.name.eq_ignore_ascii_case(MEMORY_COMPRESSION) && h.cores >= 0.5) {
        return Cause::LowMemory;
    }
    if faults >= 30 {
        return Cause::Paging;
    }
    // Wolny dysk: odczyt zlecony przez grę trwał w oknie co najmniej 8 ms i
    // 20 % klatki (odczyty równoległe nie sumują się).
    let waiting = ctx.slow_io.iter().filter(|io| io.3 == pid).map(|io| (overlap(io.0, io.1), io)).max_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, io)) = waiting.filter(|w| w.0 >= 8.0 && w.0 >= ms * 0.2) {
        // Dysk wstrzymany przez sterownik, budzony z oszczędzania energii albo
        // (talerzowy) rozpędzany po uśpieniu.
        if ctx.more.mark_near(start, end, 0, |m| *m == M3::DiskPause).is_some() {
            return Cause::DiskPause;
        }
        if ctx.more.mark_near(start, end, near3(300.0), |m| *m == M3::DiskWake).is_some() {
            return Cause::DiskWake;
        }
        if ctx.more.has_hdd && io.1 >= 1500.0 {
            return Cause::DiskSpinUp;
        }
        // Duży TRIM (od 64 MB), dysk blisko temperatury ostrzegawczej albo plik w OneDrive.
        let slack = (500.0 * ticks_per_ms) as i64;
        if ctx.more.mark_near(start, end, slack, |m| matches!(m, M3::Trim(b) if *b >= 64 << 20)).is_some() {
            return Cause::Trim;
        }
        if let Some(M3::DiskHot(name)) = ctx.more.mark_near(start, end, 0, |m| matches!(m, M3::DiskHot(_))) {
            return Cause::DiskHot(name.clone());
        }
        if ctx.more.mark_near(start, end, 0, |m| *m == M3::OneDrive(pid)).is_some() {
            return Cause::OneDrive;
        }
        // Dysk zajmował najwyżej trzecią część czasu odczytu: reszta to kolejka.
        return match ctx.device_ms(io.0, io.1, io.4, ticks_per_ms) {
            Some(device) if device * 3.0 <= io.1 => Cause::DiskQueue,
            _ => Cause::SlowDisk,
        };
    }
    // Zmiana urządzenia dźwięku do 1 s wcześniej (silnik dźwięku gry się przebudowuje).
    if let Some(Mark::AudioDevice(name)) = marks.mark_near(start, end, before(1000.0), |m| matches!(m, Mark::AudioDevice(_))) {
        return Cause::AudioDevice(name.clone());
    }
    // Przejście między oknem gry a innym programem (z zapasem 100 ms).
    let near = (100.0 * ticks_per_ms) as i64;
    if let Some(other) = ctx.moments.iter().filter(|s| s.from <= end + near && start - near <= s.to).find_map(|s| match s.what {
        Moment::Focus(old, new) if old == pid => Some(new),
        Moment::Focus(old, new) if new == pid => Some(old),
        _ => None,
    }) {
        return Cause::Focus(ctx.sched.name(other));
    }
    // Klatki gry zeszły z flipu niezależnego do kompozycji pulpitu albo na
    // niego wróciły (powiadomienie, nakładka, regulacja głośności).
    if let Some(back) = ctx.more.flip_changed(pid, start, end, near) {
        return Cause::Flip(back);
    }
    if ctx.more.mark_near(start, end, near3(100.0), |m| *m == M3::Mpo).is_some() {
        return Cause::Mpo;
    }
    // Inny program włączył albo zmienił ochronę HDCP (0,5 s wcześniej).
    if let Some(M3::Hdcp(p)) = ctx.more.mark_near(start, end, near3(500.0), |m| matches!(m, M3::Hdcp(p) if *p != pid)) {
        return Cause::Hdcp(ctx.sched.name(*p));
    }
    if ctx.more.mark_near(start, end, near3(500.0), |m| *m == M3::DwmChange).is_some() {
        return Cause::DwmChange;
    }
    // Przechwytywanie ekranu rozpoczęte albo zakończone tuż przed klatką.
    if marks.mark_near(start, end, before(200.0), |m| *m == Mark::Capture).is_some() {
        return Cause::Capture;
    }
    // Skanowanie Wi-Fi w czasie przerwy w sieci.
    if marks.mark_near(start, end, 0, |m| *m == Mark::WifiScan).is_some() && ctx.net.explains(pid, start, end, ticks_per_ms) {
        return Cause::WifiScan;
    }
    // Serwer gry milczał, choć gra wysyłała, a router odpowiadał.
    if ctx.more.mark_near(start, end, 0, |m| *m == M3::ServerSilent(pid)).is_some() && !ctx.net.explains(pid, start, end, ticks_per_ms) {
        return Cause::ServerSilent;
    }
    // Sieć: przerwa w odpowiedziach routera albo ponowne wysyłki gry.
    if ctx.net.explains(pid, start, end, ticks_per_ms) {
        if ctx.more.coex {
            return Cause::WifiBtCoex;
        }
        return Cause::Network;
    }
    // Dysk: gra czytała co najmniej 4 MiB albo zapisała 256 KiB.
    let bytes = |want: Io| ctx.io.iter().filter(|(t, p, _, kind)| *kind == want && *p == pid && inside(*t)).map(|x| x.2).sum::<u64>();
    if bytes(Io::Read) >= 4 << 20 || bytes(Io::Write) >= 256 << 10 {
        if ctx.more.mark_near(start, end, 0, |m| *m == M3::OneDrive(pid)).is_some() {
            return Cause::OneDrive;
        }
    }
    if bytes(Io::Read) >= 4 << 20 {
        return Cause::DiskRead;
    }
    if bytes(Io::Write) >= 256 << 10 {
        return Cause::DiskWrite;
    }
    // Inne programy: antywirus zajmujący co najmniej pół rdzenia albo program,
    // który wziął co najmniej 20 % całego procesora przy zajęciu od 80 %.
    if hogs().any(|(_, h)| is_antivirus(&h.name) && h.cores >= 0.5) {
        return Cause::Antivirus;
    }
    // Inny program uruchomił sesję śledzenia zdarzeń.
    if let Some(Mark::TraceSession(name)) = marks.mark_near(start, end, before(300.0), |m| matches!(m, Mark::TraceSession(_))) {
        return Cause::TraceSession(name.clone());
    }
    // Program, który uruchomił się do 2 s przed zacięciem i zajmował co
    // najmniej ćwierć rdzenia (z nazwą zadania Windows, jeśli to zadanie).
    let fresh = (2000.0 * ticks_per_ms) as i64;
    if let Some(name) = hogs().filter(|(_, h)| h.cores >= 0.25).find_map(|(_, h)| ctx.more.started_name(h.pid, start - fresh, end)) {
        return Cause::Started(name);
    }
    if let Some((_, h)) = hogs()
        .filter(|(s, h)| s.load >= 0.8 && h.cores >= s.cpus * 0.2 && !h.name.eq_ignore_ascii_case(MEMORY_COMPRESSION))
        .max_by(|a, b| a.1.cores.total_cmp(&b.1.cores).then(b.1.name.cmp(&a.1.name)))
    {
        return Cause::App(h.name.clone());
    }
    // Karta zwolniła: hamulec zasilania, temperatura, spowolnienie sprzętowe.
    if let Some(slow) = ctx.more.gpu_slowed(start, end) {
        return Cause::GpuSlow(slow.key().to_owned());
    }
    // Ładowarka laptopa podłączona albo odłączona do 2 s wcześniej.
    if let Some(M3::PowerSource(ac)) = ctx.more.mark_near(start, end, near3(2000.0), |m| matches!(m, M3::PowerSource(_))) {
        return Cause::PowerSource(*ac);
    }
    // Przełączenie planu zasilania albo oszczędzania energii do 0,5 s wcześniej.
    if let Some(m) = marks.mark_near(start, end, before(500.0), |m| matches!(m, Mark::PowerScheme(_) | Mark::EnergySaver)) {
        return Cause::PowerChange(match m {
            Mark::PowerScheme(name) => name.clone(),
            _ => "energy-saver".to_owned(),
        });
    }
    // Ograniczenie procesora przez firmware w chwili zacięcia (od razu, nie po fakcie).
    if let Some(Mark::CpuCap(kind)) = marks.mark_near(start, end, before(200.0), |m| matches!(m, Mark::CpuCap(_))) {
        return Cause::CpuCap((*kind).to_owned());
    }
    if let Some(Mark::ThermalZone(name)) = marks.mark_near(start, end, before(1000.0), |m| matches!(m, Mark::ThermalZone(_))) {
        return Cause::ThermalZone(name.clone());
    }
    // Ograniczenie procesora trwa sekundami, więc tłumaczy zacięcie dopiero
    // wtedy, gdy nie ma bliższej przyczyny. Temperatura wygrywa z limitem mocy.
    let mut power = None;
    for (from, to, limit) in &ctx.limits {
        if touches(*from, *to) {
            match limit {
                Limit::Thermal => return Cause::Overheat,
                Limit::Power(name) => power = power.or(Some(*name)),
            }
        }
    }
    if let Some(name) = power {
        return Cause::PowerLimit(name.to_owned());
    }
    if ctx.throttles.iter().any(|(from, to)| touches(*from, *to)) {
        return Cause::Throttle;
    }
    // Przerwanie urządzenia przeniesione na inny rdzeń w trakcie klatki.
    if let Some(Mark::IrqMoved(routine)) = marks.mark_near(start, end, 0, |m| matches!(m, Mark::IrqMoved(_))) {
        return Cause::IrqMoved(driver(*routine));
    }
    // Sterownik pracował w DPC/ISR co najmniej 1 ms w 100 ms przed długą
    // klatką (analiza DPC/ISR w WPA) - słabszy ślad niż DPC w samym oknie.
    if let Some((longest, routine, _)) = crate::stutter::dpcs_before(&ctx.sched, start, end, (100.0 * ticks_per_ms) as i64) {
        if longest >= 1.0 {
            return Cause::Driver(driver(routine));
        }
    }
    // Główny wątek gry: na co czekał najdłużej w oknie.
    let span = end - start;
    let own_gpu = ctx.gpu.own(pid, start, end);
    let sleep = |reason: u8| matches!(reason, crate::stutter::SLEEP | 11);
    if let Some((t, interrupt, reason, wait_ms)) = ctx.sched.main_blocks(pid, start, end, ticks_per_ms).first().copied() {
        // Spał (ogranicznik FPS) i obudził się z grubym zegarem Windows.
        if sleep(reason) && t * 2 >= span && wait_ms >= typical_ms * 1.5 && crate::hitch_more::coarse_sleep(wait_ms) {
            return Cause::CoarseTimer;
        }
        // Czekał na przerwanie, a karta liczyła w tym czasie klatkę gry.
        if interrupt && !sleep(reason) && t * 2 >= span && own_gpu >= ms * 0.5 {
            if ctx.more.mark_near(start, end, near3(300.0), |m| *m == M3::GpuLowClock).is_some() {
                return Cause::GpuLowClock;
            }
            return Cause::GpuSync;
        }
    }
    // Praca sterownika w tle dla gry (co najmniej 30 % klatki).
    if ctx.more.overlap(start, end, |m| *m == M3::DriverWork(pid)) as f64 >= ms as f64 * 0.3 * ticks_per_ms {
        return Cause::DriverWork;
    }
    // Wysyłanie poleceń do karty: co najmniej 4 ms i 20 % klatki.
    let submit = ctx.more.overlap(start, end, |m| *m == M3::Submit(pid)) as f64;
    if submit >= 4.0 * ticks_per_ms && submit >= ms as f64 * 0.2 * ticks_per_ms {
        return Cause::Submit;
    }
    if ctx.more.mark_near(start, end, 0, |m| *m == M3::BufferWait(pid)).is_some() {
        return Cause::BufferWait;
    }
    // Sterownik wstrzymywał flipy przez co najmniej połowę zacięcia.
    if ctx.more.overlap(start, end, |m| *m == M3::FlipDelay) as f64 >= ms as f64 * 0.5 * ticks_per_ms {
        return Cause::FramePacing;
    }
    if crate::hitch_more::vsync_rounded(ms, typical_ms, ctx.period_ms) {
        return Cause::VSync;
    }
    // Karta liczyła klatkę gry przez co najmniej 70 % zacięcia.
    if own_gpu >= ms * 0.7 {
        // Karta zaczynała klatkę w niskim stanie zasilania (do 0,3 s wcześniej).
        if ctx.more.mark_near(start, end, near3(300.0), |m| *m == M3::GpuLowClock).is_some() {
            return Cause::GpuLowClock;
        }
        return Cause::GpuFrame;
    }
    // Urządzenie USB budziło się z uśpienia w trakcie klatki (słaby ślad).
    if marks.mark_near(start, end, 0, |m| *m == Mark::UsbWake).is_some() {
        return Cause::Usb("wake".into());
    }
    // Silnik gry zapisał w logu przyczynę zacięcia (zapis do 250 ms od klatki).
    if let Some(M3::EngineLog(_, path)) = ctx.more.mark_near(start, end + near3(250.0), near3(250.0), |m| matches!(m, M3::EngineLog(p, _) if *p == pid)) {
        if let Some(kind) = crate::hitch_more::log_tail(path).as_deref().and_then(crate::hitch_more::engine_log_kind) {
            return Cause::EngineLog(kind.to_owned());
        }
    }
    // Zapytanie WMI programu w trakcie klatki (słaby ślad - kto odpytywał czujniki).
    if let Some(M3::Wmi(p, query)) = ctx.more.mark_near(start, end, 0, |m| matches!(m, M3::Wmi(p, _) if *p != pid)) {
        return Cause::Wmi(format!("{} - {}", ctx.sched.name(*p), query.chars().take(80).collect::<String>()));
    }
    // Zmiana profilu zarządzania procesorem tuż przed klatką (słaby ślad).
    if let Some(Mark::Profile(name)) = marks.mark_near(start, end, before(200.0), |m| matches!(m, Mark::Profile(_))) {
        return Cause::Profile(name.clone());
    }
    // Kompozytor pulpitu spóźnił się, a klatki gry szły przez kompozycję.
    if ctx.more.dwm_in(start, end) && ctx.display.modes(pid).is_some_and(|m| m.composed > 0) {
        return Cause::DwmLate;
    }
    // Program w tle znany z powodowania zacięć, który w odcinku obejmującym
    // okno pracował (co najmniej 5 % rdzenia): odczyty czujników i sterowanie
    // RGB przez wolne magistrale wstrzymują rdzeń, choć mało go zajmują.
    // Najsłabszy ślad, więc dopiero przed "nieustalona".
    if let Some(h) = ctx
        .cpu
        .iter()
        .filter(|s| touches(s.from, s.to))
        .flat_map(|s| s.known.iter())
        .filter(|h| h.pid != pid && !ctx.always_active(&h.name))
        .max_by(|a, b| a.cores.total_cmp(&b.cores).then(b.name.cmp(&a.name)))
    {
        return Cause::Background(h.name.clone());
    }
    // Nic z zewnątrz: co robił wątek gry oddający klatki.
    let stage = || ctx.more.stage_in(pid, start, end).map(|s| Cause::Stage(s.key().to_owned()));
    match ctx.sched.own(pid, start, end, ticks_per_ms) {
        Some(crate::stutter::Own::Worked) => {
            // Mysz 4-8 kHz zasypuje grę odczytami.
            if ctx.more.mouse_rate(start, end, ticks_per_ms) >= 4000.0 {
                return Cause::MouseFlood;
            }
            // Wątek pracował co najmniej pół okna, głównie na rdzeniach E.
            if let Some((all, share)) = ctx.sched.efficiency_share(pid, start, end, crate::irq::classes()) {
                if all * 2 >= span && share >= 0.5 {
                    return Cause::ECore;
                }
            }
            // Ryzen z kilkoma blokami rdzeni: wątek gry co najmniej 3 razy
            // przeszedł między blokiem gry a innym blokiem.
            if let (Some((_, crate::irq::GameCores::CacheBlock)), Some(block)) = (crate::irq::game_cores(), crate::irq::game_cpus()) {
                if ctx.sched.block_switches(pid, start, end, block) >= 3 {
                    return Cause::CcdHop;
                }
            }
            stage().unwrap_or(Cause::GameWork)
        }
        Some(crate::stutter::Own::Waited) => Cause::GameWait,
        Some(crate::stutter::Own::For(name)) => Cause::WaitedFor(name),
        None => stage().unwrap_or(Cause::Unknown),
    }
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
        let mut context = Context::default();
        context.latency.set_tick(ms_per_tick);
        context.gpu.set_tick(ms_per_tick);
        Self { procs: HashMap::new(), ms_per_tick, cap: cap.max(2), context }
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

    /// Diagnostyka zacięć procesu `pid` (czekanie na procesor, odświeżenia
    /// ekranu, DPC/ISR przed zacięciami); `period_ms` - okres odświeżania.
    pub fn diag(&self, pid: u32, period_ms: Option<f32>, driver: &dyn Fn(u64) -> String) -> crate::stutter::Report {
        let ticks_per_ms = if self.ms_per_tick > 0.0 { 1.0 / self.ms_per_tick } else { 0.0 };
        let hitches = self.procs.get(&pid).map(|p| p.hitches()).unwrap_or(&[]);
        let period_ms = period_ms.unwrap_or(0.0);
        crate::stutter::report(&self.context.sched, pid, hitches, ticks_per_ms, period_ms as f64 * ticks_per_ms, period_ms, driver)
    }

    /// Co ograniczało proces `pid`: karta czy reszta (procesor, limit FPS).
    pub fn limits(&self, pid: u32) -> Option<crate::frame_flow::Limits> {
        use crate::frame_flow::WINDOW_MS;
        let p = self.procs.get(&pid)?;
        let frames = p.frames();
        let api = std::ptr::eq(frames, p.api.as_slice());
        let last = if api { p.last_api } else { p.last_kernel }?;
        if self.ms_per_tick <= 0.0 {
            return None;
        }
        let total: f64 = frames.iter().map(|v| *v as f64).sum();
        let from = last - (total / self.ms_per_tick) as i64;
        let busy = self.context.gpu.busy(pid, from, (WINDOW_MS / self.ms_per_tick) as i64, (total / WINDOW_MS) as usize + 1);
        let mut at = 0.0f64;
        crate::frame_flow::limits(
            frames.iter().map(|ms| {
                at += *ms as f64;
                (at - 0.001, *ms)
            }),
            &busy,
        )
    }

    /// Liczba zacięć procesu `pid` (próg zależny od tempa gry).
    pub fn hitch_count(&self, pid: u32) -> u32 {
        self.procs.get(&pid).map(|p| p.hitches().len() as u32).unwrap_or(0)
    }

    /// Przyczyny zacięć procesu `pid`, od najczęstszej.
    #[cfg(test)]
    pub fn causes(&self, pid: u32, driver: &dyn Fn(u64) -> String) -> Vec<CauseCount> {
        summarize(self.classified(pid, &mut Vec::new(), driver).into_iter())
    }

    /// Przyczyna każdego zacięcia procesu `pid`, po kolei. `known` pamięta
    /// przyczyny zacięć sprzed co najmniej `SETTLE_MS` (zdarzenia tła, np.
    /// dziennik Windows, przychodzą z opóźnieniem): każde zacięcie przegląda
    /// zdarzenia raz, a nie przy każdym odświeżeniu całego pomiaru.
    pub fn classified(&self, pid: u32, known: &mut Vec<(i64, Cause)>, driver: &dyn Fn(u64) -> String) -> Vec<Cause> {
        let Some(p) = self.procs.get(&pid) else { return Vec::new() };
        let ticks_per_ms = if self.ms_per_tick > 0.0 { 1.0 / self.ms_per_tick } else { 0.0 };
        let hitches = p.hitches();
        // Inny proces albo inne źródło klatek: pamiętane nie pasują.
        let same = known.iter().zip(hitches).take_while(|(k, h)| k.0 == h.0).count();
        known.truncate(same);
        let now = p.last_api.max(p.last_kernel).unwrap_or(0);
        let settled = now - (SETTLE_MS * ticks_per_ms) as i64;
        let mut out: Vec<Cause> = known.iter().map(|k| k.1.clone()).collect();
        for h in &hitches[same..] {
            let cause = classify(*h, p.typical_ms(), pid, &self.context, ticks_per_ms, driver);
            if h.0 <= settled && known.len() == out.len() {
                known.push((h.0, cause.clone()));
            }
            out.push(cause);
        }
        out
    }

    /// Równy odstęp między zacięciami procesu `pid`, jeśli jest; `causes` -
    /// przyczyny z `classified`.
    pub fn rhythm(&self, pid: u32, causes: &[Cause]) -> Option<crate::hitch_rhythm::Rhythm> {
        let hitches = self.procs.get(&pid)?.hitches();
        if self.ms_per_tick <= 0.0 {
            return None;
        }
        // Chwila początku długiej klatki, w sekundach od pierwszego zacięcia.
        let base = hitches.first()?.0;
        let times: Vec<f64> = hitches.iter().map(|(end, ms)| ((end - base) as f64 * self.ms_per_tick - *ms as f64) / 1000.0).collect();
        let (period, hits) = crate::hitch_rhythm::find(&times)?;
        let causes = hits.iter().filter_map(|i| causes.get(*i).cloned()).collect();
        Some(crate::hitch_rhythm::Rhythm { period_s: period as f32, count: hits.len() as u32, cause: crate::hitch_rhythm::common(causes) })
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

/// Proponowany limit FPS, gdy karta pracowała na granicy, a gra nie używa
/// NVIDIA Reflex: przy karcie obciążonej w pełni klatki czekają w kolejce i
/// opóźnienie rośnie (pomiar LDAT: 165 FPS z limitem dało do 7 ms mniej niż
/// 236 FPS przy pełnym obciążeniu). Limit kilka procent poniżej średniej
/// zostawia karcie zapas. `None` - nie ma czego doradzać.
pub fn cap_advice(gpu_load: Option<f32>, reflex: bool, avg_fps: f32) -> Option<u32> {
    let load = gpu_load?;
    (load >= 95.0 && !reflex && avg_fps >= 30.0).then(|| (avg_fps * 0.95).floor() as u32)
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
    /// Zacięcia powtarzające się w równych odstępach.
    #[serde(default)]
    pub rhythm: Option<crate::hitch_rhythm::Rhythm>,
    /// Router i ponowne wysyłki pakietów gry w trakcie pomiaru.
    #[serde(default)]
    pub net: Option<crate::hitch_net::Summary>,
    /// Przerwy w dźwięku urządzenia audio.
    #[serde(default)]
    pub audio: Option<AudioGaps>,
    /// Silnik gry (i API grafiki), jeśli udało się go rozpoznać.
    #[serde(default)]
    pub engine: String,
    /// Ostrzeżenia i błędy z dziennika Windows zapisane w trakcie pomiaru.
    #[serde(default)]
    pub log: Vec<LogNote>,
    /// Skrajne wartości pamięci w trakcie pomiaru.
    #[serde(default)]
    pub memory: Option<MemoryPeak>,
    /// Nakładki i przechwytywanie obrazu wczytane do gry.
    #[serde(default)]
    pub hooks: Vec<crate::hitch_apps::Hook>,
    /// Gra nie pozwoliła odczytać listy swoich bibliotek (zwykle anty-cheat).
    #[serde(default)]
    pub hooks_hidden: bool,
    /// Steam włączył grze zapis potoków Fossilize w każdej klatce.
    #[serde(default)]
    pub fossilize: bool,
    /// Obce biblioteki w grze (spoza jej folderu i Windows) bez ważnego
    /// podpisu cyfrowego - pełne ścieżki.
    #[serde(default)]
    pub unsigned: Vec<String>,
    /// Jak klatki gry trafiały na ekran: bezpośrednio, przez kompozycję
    /// pulpitu, pełny ekran wyłączny, kopia; i klatki odrzucone.
    #[serde(default)]
    pub display: Option<crate::present_mode::Modes>,
    /// Opóźnienie: PC Latency (gry z NVIDIA Reflex) i Present → ekran.
    #[serde(default)]
    pub latency: Option<crate::latency::Summary>,
    /// Co ograniczało grę: karta, procesor albo limit FPS.
    #[serde(default)]
    pub limits: Option<crate::frame_flow::Limits>,
    /// Część czasu głównego wątku gry na rdzeniach dla gry (P albo blok L3).
    #[serde(default)]
    pub on_cores: Option<f32>,
    /// Średnie użycie karty graficznej w trakcie pomiaru (%).
    #[serde(default)]
    pub gpu_load: Option<f32>,
    /// Programy w tle znane z powodowania zacięć, działające w trakcie pomiaru.
    #[serde(default)]
    pub background: Vec<BackgroundApp>,
    /// Czekanie gry na procesor, pominięte odświeżenia ekranu, DPC/ISR przed zacięciami.
    #[serde(default)]
    pub diag: Option<crate::stutter::Report>,
    /// Kompilacje shaderów gry w trakcie pomiaru (Direct3D 12).
    #[serde(default)]
    pub compiles: Option<Compiles>,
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
        EVENT_CONTROL_CODE_CAPTURE_STATE, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_FLAG, EVENT_TRACE_FLAG_DPC,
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
    /// "LongHaul" (0x800) - urządzenia, konteksty i kolejki karty (czyja praca).
    /// "References" (0x4) dodaje zdarzenia pamięci karty.
    const DXGKRNL_KEYWORDS: u64 = 0x0800_0000 | 0x800 | 0x4 | 0x1;
    /// VidMmProcessDemotedCommitmentChange: Commitment, OldCommitment,
    /// pDxgAdapter, ProcessId - ile zasobów procesu leży poza pamięcią karty.
    const DXGKRNL_DEMOTED: u16 = 370;
    /// Początek przenoszenia zasobu w pamięci karty (MigrateAllocation).
    const DXGKRNL_MIGRATE: u16 = 47;

    /// Microsoft-Windows-Kernel-Network: ponowna wysyłka TCP po IPv4 (14) i
    /// IPv6 (30); pierwsze pole - proces.
    const KERNEL_NETWORK: GUID = GUID::from_u128(0x7DD42A49_5329_4832_8DFD_43D979153A88);
    const NETWORK_KEYWORDS: u64 = 0x10 | 0x20;
    const NETWORK_RESENT: [u16; 2] = [14, 30];

    /// Wynik szukania shaderów w pamięci podręcznej (tworzenie potoku, obiektu
    /// stanu i dokładanie do niego): osiem liczb u32 - szukane wymagane,
    /// znalezione w bazie gry, znalezione w pamięci podręcznej...
    const D3D12_LOOKUPS: std::ops::RangeInclusive<u16> = 161..=163;

    /// Microsoft-Windows-StorPort, zdarzenie 201: czas pracy dysku nad
    /// zleceniem (100 ns), numer zlecenia w sterowniku i - na bajcie 18 -
    /// numer zlecenia, które wydał system.
    const STORPORT: GUID = GUID::from_u128(0xC4636A1E_7986_4646_BF10_7BC3B4A76E8E);
    const STORPORT_KEYWORDS: u64 = 0x10_0000;
    const STORPORT_DONE: u16 = 201;

    /// Microsoft-Windows-Audio: przerwy po stronie urządzenia (19, 36, 37, 41,
    /// 48, 49) i silnika dźwięku (142). Przerwy po stronie programów są
    /// pomijane - gra, która sama stanęła, też przestaje podawać dźwięk.
    const AUDIO: GUID = GUID::from_u128(0xAE4BD3BE_F36F_45B6_8D21_BDD6FB832853);
    const AUDIO_KEYWORDS: u64 = 0x1000_0000_0000_0000 | 0x0400_0000_0000_0000 | 0x0200_0000_0000_0000;
    const AUDIO_GAPS: [u16; 7] = [19, 36, 37, 41, 48, 49, 142];

    /// Zgubione zdarzenia sesji (RT_LostEvent).
    const LOST_EVENTS: GUID = GUID::from_u128(0x6A399AE0_4BC6_4DE9_870B_3657F8947E7E);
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
    /// Microsoft-Windows-Win32k, słowo kluczowe "Updates": ramki kompozycji
    /// (201 - proces oddał ramkę, 301 - zmiana jej stanu) do ustalenia, czy
    /// klatka gry szła na ekran bezpośrednio, czy przez kompozycję pulpitu.
    const WIN32K: GUID = GUID::from_u128(0x8C416C79_D49B_4F01_A467_E56D3AA8234C);
    /// "Updates" oraz odczyt i pobieranie wejścia (0x800000, 0x400000).
    const WIN32K_KEYWORDS: u64 = 0x1000 | 0x80_0000 | 0x40_0000;
    const WIN32K_SURFACE: u16 = 201;
    const WIN32K_TOKEN_STATE: u16 = 301;
    /// Aktywne okno przeszło do innego procesu: SessionId, OldProcessId, NewProcessId.
    const WIN32K_FOCUS: u16 = 26;
    /// Zmiana trybu ekranu: początek i koniec (mają tylko znacznik kanału).
    const WIN32K_MODE_START: u16 = 194;
    const WIN32K_MODE_STOP: u16 = 195;
    /// Proces pobrał wejście z kolejki (63); Windows odczytał urządzenie (73,
    /// DeviceType: 0 mysz, 1 klawiatura).
    const WIN32K_INPUT_TAKEN: u16 = 63;
    const WIN32K_DEVICE_READ: u16 = 73;
    const WIN32K_TRACING: u64 = 0x8000_0000_0000_0000;
    /// DXGI: przebudowa obrazu (ResizeBuffers 45/46) i pełny ekran (49/50).
    const DXGI_SWAP: [u16; 4] = [45, 46, 49, 50];
    /// DxgKrnl: kopia klatki do bufora DWM (Blit) i flip klasyczny (Flip).
    const DXGKRNL_BLIT: u16 = 166;
    const DXGKRNL_FLIP: u16 = 168;
    /// DxgKrnl: wysyłka klatki wprost na ekran i przerwania karty o pokazaniu
    /// (przy odświeżeniu i w trakcie rysowania ekranu).
    const DXGKRNL_INDEPENDENT_FLIP: u16 = 266;
    const DXGKRNL_SHOWN: [u16; 2] = [273, 382];
    /// Znaczniki opóźnienia gier z NVIDIA Reflex (biblioteka PCL, TraceLogging).
    const PCL: GUID = GUID::from_u128(0x0D216F06_82A6_4D49_BC4F_8F38AE56EFAB);
    /// Microsoft-Windows-Kernel-Process: start procesu (1; ProcessID na
    /// początku) i wczytanie biblioteki (5; ProcessID od 16 bajtu), w obu
    /// ścieżka pliku jako napis.
    const KERNEL_PROCESS: GUID = GUID::from_u128(0x22FB2CD6_0E7B_422B_A0C7_2FAD1FD0E716);
    const PROCESS_KEYWORDS: u64 = 0x10 | 0x40;
    const PROCESS_START: u16 = 1;
    const IMAGE_LOAD: u16 = 5;
    /// Microsoft-Windows-TaskScheduler: zadanie uruchomiło proces (129:
    /// nazwa zadania, ścieżka, ProcessID).
    const TASK_SCHEDULER: GUID = GUID::from_u128(0xDE7B24EA_73C8_4A09_985D_5BDADCFA9017);
    const TASK_PROCESS: u16 = 129;
    /// Microsoft-Windows-Dwm-Core: spóźnienie kompozytora (24, SCHEDULE_GLITCH;
    /// pole Induced od 24 bajtu - spóźnienie wywołane celowo).
    const DWM_CORE: GUID = GUID::from_u128(0x9E9BBA3C_2E38_40CB_99F4_9E8281425164);
    const DWM_GLITCH: u16 = 24;
    /// Druga runda źródeł (pola sprawdzone w definicjach dostawców Windows).
    const POWER_SERVICE: GUID = GUID::from_u128(0xCE8DEE0B_D539_4000_B0F8_77BED049C590);
    const KERNEL_POWER: GUID = GUID::from_u128(0x331C3B3A_2005_44C2_AC5E_77220C37D6B4);
    const KERNEL_ACPI: GUID = GUID::from_u128(0xC514638F_7723_485B_BCFC_96565D735D4A);
    const VOLSNAP: GUID = GUID::from_u128(0x67FE2216_727A_40CB_94B2_C02211EDB34A);
    const WLAN: GUID = GUID::from_u128(0x9580D7DD_0379_4658_9870_D5BE7D52D6DE);
    const USBHUB3: GUID = GUID::from_u128(0xAC52AD17_CC01_4F85_8DF5_4DCE4333C99B);
    const USBXHCI: GUID = GUID::from_u128(0x30E1D284_5D88_459C_83FD_6345B39B19EC);
    const EVENT_TRACING: GUID = GUID::from_u128(0xB675EC37_BDB6_4648_BC92_F3FDC74D3CA2);
    const IRQ_STEERING: GUID = GUID::from_u128(0x951B41EA_C830_44DC_A671_E2C9958809B8);
    const KERNEL_MEMORY: GUID = GUID::from_u128(0xD1D93EF7_E1F2_4F45_9943_03D245FE6C00);
    /// Microsoft-Windows-Audio: domyślne urządzenie (58, 64) i stan urządzenia (65).
    const AUDIO_DEVICE: [u16; 3] = [58, 64, 65];
    /// Trzecia runda źródeł (pola sprawdzone w definicjach dostawców Windows).
    const LIVE_DUMP: GUID = GUID::from_u128(0xBEF2AA8E_81CD_11E2_A7BB_5EAC6188709B);
    const KERNEL_PNP: GUID = GUID::from_u128(0x9C205A39_1250_487D_ABD7_E831C6290539);
    const WMI_ACTIVITY: GUID = GUID::from_u128(0x1418EF04_B0B4_4623_BF7E_D74AB47BBDAA);
    const CODE_INTEGRITY: GUID = GUID::from_u128(0x4EE76BD8_3CF4_44A0_A0AC_3937643E37A3);
    const KERNEL_REGISTRY: GUID = GUID::from_u128(0x70EB4F03_C1DE_4F73_A051_33D13D5413BD);
    const FILTER_MANAGER: GUID = GUID::from_u128(0xF3C5E28E_63F6_49C7_A204_E48A1BC4B09D);
    const DOTNET: GUID = GUID::from_u128(0xE13C0D23_CCBC_4E12_931B_D9CC2EEE27E4);
    const SHADER_CACHE: GUID = GUID::from_u128(0x2D4EBCA6_EA64_453F_A292_AE2EA0EE513B);
    /// Sterownik NVIDIA: planowany czas flipu (FlipRequest, TraceLogging: alloc,
    /// vidPnSourceId, ts, token) - jak w PresentMon.
    const NV_DISPLAY: GUID = GUID::from_u128(0xAE4F8626_8265_40D1_A70B_11B64240E8E9);
    /// Czwarta runda: klient DNS (3006 zapytanie, 3008 wynik) i diagnostyka
    /// dysków (222: TRIM wyższego poziomu - rozmiar od 48 bajtu).
    const DNS_CLIENT: GUID = GUID::from_u128(0x1C95126E_7EEA_49A9_A3FE_A378B03DDB4D);
    const STOR_DIAG: GUID = GUID::from_u128(0xF5D05B38_80A6_4653_825D_C414E4AB3C68);
    /// Kernel-Network: UDP wysłane / odebrane (IPv4 42/43, IPv6 58/59).
    const UDP_EVENTS: [u16; 4] = [42, 43, 58, 59];

    /// Układ pól zdarzenia TraceLogging: wszystkie mają numer 0, więc
    /// rozróżniamy je po opisie pól dołączonym do zdarzenia.
    fn tracelogging_layout(r: &EVENT_RECORD) -> Option<crate::present_mode::Layout> {
        use std::hash::{Hash, Hasher};
        use std::sync::OnceLock;
        static CACHE: OnceLock<Mutex<HashMap<u64, Option<crate::present_mode::Layout>>>> = OnceLock::new();
        const EXT_SCHEMA_TL: u16 = 11;
        let items: &[windows::Win32::System::Diagnostics::Etw::EVENT_HEADER_EXTENDED_DATA_ITEM] = if r.ExtendedData.is_null() {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(r.ExtendedData, r.ExtendedDataCount as usize) }
        };
        let schema = items.iter().find(|i| i.ExtType == EXT_SCHEMA_TL)?;
        let bytes = unsafe { std::slice::from_raw_parts(schema.DataPtr as *const u8, schema.DataSize as usize) };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
        cache.entry(hasher.finish()).or_insert_with(|| crate::present_mode::sys::record_layout(r)).clone()
    }

    /// Zdarzenia DxgKrnl o pracy karty: urządzenia (27, 29), konteksty (30, 32),
    /// kolejki sprzętowe (422, 424), zadania przy HAGS (450, 451) i bez (175, 177).
    fn gpu_event(id: u16) -> bool {
        matches!(id, 27 | 29 | 30 | 32 | 175 | 177 | 422 | 424 | 450 | 451)
    }

    /// Układ pól zdarzenia (z opisu TDH, raz na rodzaj i wersję zdarzenia).
    fn event_layout(r: &EVENT_RECORD) -> Option<crate::present_mode::Layout> {
        use std::sync::OnceLock;
        static CACHE: OnceLock<Mutex<HashMap<(u128, u16, u8, u16), Option<crate::present_mode::Layout>>>> = OnceLock::new();
        let h = &r.EventHeader;
        let key = (h.ProviderId.to_u128(), h.EventDescriptor.Id, h.EventDescriptor.Version, h.Flags & 0x20);
        let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
        cache.entry(key).or_insert_with(|| crate::present_mode::sys::record_layout(r)).clone()
    }

    /// Włącza Win32k tylko dla zdarzeń ramek kompozycji (201, 301), aktywnego
    /// okna (26), trybu ekranu (194, 195) i wejścia (63, 73) - filtr numerów zdarzeń;
    /// bez filtra słowo kluczowe "Updates" przysyłałoby też inne zdarzenia
    /// okien, które wywołanie zwrotne i tak pomija.
    fn enable_win32k(handle: CONTROLTRACE_HANDLE) {
        const IDS: [u16; 7] =
            [WIN32K_SURFACE, WIN32K_TOKEN_STATE, WIN32K_FOCUS, WIN32K_MODE_START, WIN32K_MODE_STOP, WIN32K_INPUT_TAKEN, WIN32K_DEVICE_READ];
        if !enable_ids(handle, &WIN32K, WIN32K_KEYWORDS | WIN32K_TRACING, &IDS) {
            let _ = unsafe { EnableTraceEx2(handle, &WIN32K, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, 4, 0x1000, 0, 0, None) };
        }
    }

    /// Włącza dostawcę tylko dla zdarzeń o podanych numerach.
    fn enable_ids(handle: CONTROLTRACE_HANDLE, provider: &GUID, keywords: u64, list: &[u16]) -> bool {
        use windows::Win32::System::Diagnostics::Etw::{ENABLE_TRACE_PARAMETERS, ENABLE_TRACE_PARAMETERS_VERSION_2, EVENT_FILTER_DESCRIPTOR};
        const EVENT_FILTER_TYPE_EVENT_ID: u32 = 0x8000_0200;
        // EVENT_FILTER_EVENT_ID: FilterIn, Reserved, Count, Events[].
        let mut ids = vec![1u8, 0];
        ids.extend((list.len() as u16).to_le_bytes());
        ids.extend(list.iter().flat_map(|id| id.to_le_bytes()));
        let mut filter = EVENT_FILTER_DESCRIPTOR { Ptr: ids.as_ptr() as u64, Size: ids.len() as u32, Type: EVENT_FILTER_TYPE_EVENT_ID };
        let params = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableFilterDesc: &mut filter,
            FilterDescCount: 1,
            ..Default::default()
        };
        unsafe { EnableTraceEx2(handle, provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, 5, keywords, 0, 0, Some(&params)) }.0 == 0
    }

    /// Jak `enable_ids`, z podanym poziomem szczegółowości.
    fn enable_ids_level(handle: CONTROLTRACE_HANDLE, provider: &GUID, level: u8, keywords: u64, list: &[u16]) -> bool {
        use windows::Win32::System::Diagnostics::Etw::{ENABLE_TRACE_PARAMETERS, ENABLE_TRACE_PARAMETERS_VERSION_2, EVENT_FILTER_DESCRIPTOR};
        const EVENT_FILTER_TYPE_EVENT_ID: u32 = 0x8000_0200;
        let mut ids = vec![1u8, 0];
        ids.extend((list.len() as u16).to_le_bytes());
        ids.extend(list.iter().flat_map(|id| id.to_le_bytes()));
        let mut filter = EVENT_FILTER_DESCRIPTOR { Ptr: ids.as_ptr() as u64, Size: ids.len() as u32, Type: EVENT_FILTER_TYPE_EVENT_ID };
        let params = ENABLE_TRACE_PARAMETERS { Version: ENABLE_TRACE_PARAMETERS_VERSION_2, EnableFilterDesc: &mut filter, FilterDescCount: 1, ..Default::default() };
        unsafe { EnableTraceEx2(handle, provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, level, keywords, 0, 0, Some(&params)) }.0 == 0
    }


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

    /// Foldery OneDrive użytkownika jako ścieżki urządzeń (tak jak w zdarzeniach
    /// plików): zmienne środowiska OneDrive*, litera dysku zamieniona przez
    /// QueryDosDeviceW na \Device\HarddiskVolumeN.
    pub fn onedrive_roots() -> Vec<String> {
        #[link(name = "kernel32")]
        extern "system" {
            fn QueryDosDeviceW(name: *const u16, target: *mut u16, max: u32) -> u32;
        }
        let mut out = Vec::new();
        for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
            let Ok(path) = std::env::var(var) else { continue };
            let Some((drive, rest)) = path.split_once(':') else { continue };
            let name: Vec<u16> = format!("{drive}:").encode_utf16().chain([0]).collect();
            let mut buf = [0u16; 512];
            // SAFETY: nazwa zakończona zerem, bufor o podanej długości.
            let n = unsafe { QueryDosDeviceW(name.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
            if n == 0 {
                continue;
            }
            let end = buf.iter().position(|c| *c == 0).unwrap_or(n);
            let device = String::from_utf16_lossy(&buf[..end]);
            let root = format!("{device}{rest}");
            if !out.contains(&root) {
                out.push(root);
            }
        }
        out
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
    /// Rejestrator jądra: operacje dyskowe (EVENT_TRACE_FLAG_DISK_IO). Odczyt
    /// (kod 10): numer dysku, flagi, rozmiar, zapas, przesunięcie, obiekt
    /// pliku, Irp, czas odpowiedzi dysku w tikach (od 40 bajtu) i wątek,
    /// który zlecił odczyt (od 48 bajtu).
    const DISK_IO: GUID = GUID::from_u128(0x3D6FA8D4_FE05_11D0_9DDA_00C04FD7BA7C);
    /// Rejestrator jądra: wątki - przełączenie kontekstu (CSwitch, kod 36:
    /// nowy wątek u32, stary wątek u32, priorytety, stan C rdzenia na 10 bajcie)
    /// i wątek gotowy do pracy (ReadyThread, kod 50: wątek u32).
    const THREAD: GUID = GUID::from_u128(0x3D6FA8D1_FE05_11D0_9DDA_00C04FD7BA7C);
    const OP_CSWITCH: u8 = 36;
    const OP_READY: u8 = 50;
    const FLAG_DISK_IO: u32 = 0x100;
    /// Przełączenia kontekstu (CSwitch) i wątki gotowe do pracy (ReadyThread).
    const FLAG_CSWITCH: u32 = 0x10;
    const FLAG_DISPATCHER: u32 = 0x800;
    const OP_DISK_READ: u8 = 10;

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
    /// Testy mają własną sesję, żeby nie zabierać jej działającemu programowi.
    /// Sesja dodatkowa: częste zdarzenia karty i Direct3D 12 z filtrem numerów
    /// (blokada sterownika, menedżer pamięci, przydziały, wysyłanie poleceń).
    const EXTRA: Session =
        Session { name: "TuneCenterFpsExtra", guid: GUID::from_u128(0x7D3C1B5A_41E2_4C8E_9A57_54756E654364), kernel: false };
    const LIGHT: Session = if cfg!(test) {
        Session { name: "TuneCenterOsdTest", guid: GUID::from_u128(0x7D3C1B5A_41E2_4C8E_9A57_54756E654363), kernel: false }
    } else {
        Session { name: "TuneCenterOsd", guid: GUID::from_u128(0x7D3C1B5A_41E2_4C8E_9A57_54756E654362), kernel: false }
    };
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
                EVENT_TRACE_FLAG_DPC.0
                    | EVENT_TRACE_FLAG_INTERRUPT.0
                    | EVENT_TRACE_FLAG_MEMORY_HARD_FAULTS.0
                    | FLAG_DISK_IO
                    | FLAG_CSWITCH
                    | FLAG_DISPATCHER,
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

    /// Wątki oddające ostatnio klatki - miejsce w tablicy wynika z numeru
    /// wątku, więc sprawdzenie przy każdym przełączeniu kontekstu jest tanie.
    static PRESENTERS: [std::sync::atomic::AtomicU32; 64] = [const { std::sync::atomic::AtomicU32::new(0) }; 64];

    fn presenter(tid: u32) -> &'static std::sync::atomic::AtomicU32 {
        &PRESENTERS[(tid / 4) as usize % PRESENTERS.len()]
    }

    /// Zdarzenia drugiej rundy przyczyn; `Some` - zdarzenie obsłużone.
    fn second_round(h: &windows::Win32::System::Diagnostics::Etw::EVENT_HEADER, id: u16, data: &[u8], collector: &Mutex<Collector>) -> Option<()> {
        use crate::hitch_more::{counted_utf16, zstr_utf16, Mark};
        let p = h.ProviderId;
        let at = h.TimeStamp;
        let per_tick = f64::from_bits(MS_PER_TICK.load(std::sync::atomic::Ordering::Relaxed));
        let ticks = |ms: f64| if per_tick > 0.0 { (ms / per_tick) as i64 } else { 0 };
        let with = |f: &mut dyn FnMut(&mut crate::hitch_more::More)| {
            if let Ok(mut c) = collector.lock() {
                f(&mut c.context.more);
            }
        };
        if p == POWER_SERVICE {
            if let (12, Some((path, _))) = (id, zstr_utf16(data, 0)) {
                let name = crate::hitch_more::file_name(&path);
                with(&mut |m| m.mark(at, at, Mark::PowerScheme(name.clone())));
            }
        } else if p == KERNEL_POWER {
            match id {
                148 => with(&mut |m| m.mark(at, at, Mark::EnergySaver)),
                105 => {
                    let ac = u32_at(data, 0).unwrap_or(0) != 0;
                    with(&mut |m| m.mark(at, at, Mark::PowerSource(ac)));
                }
                // Urządzenie: Token, Plugin, stan (u8 od 16 bajtu; 0 - pełne zasilanie),
                // Status, nazwa (licznik od 21 bajtu).
                303 | 304 => {
                    if data.get(16) == Some(&0) {
                        let name = counted_utf16(data, 21).map(|s| s.0).unwrap_or_default();
                        with(&mut |m| m.mark(at, at, Mark::DeviceWake(name.clone())));
                    }
                }
                114 | 144 => {
                    let name = counted_utf16(data, 0).map(|s| s.0).unwrap_or_default();
                    with(&mut |m| m.mark(at, at, Mark::ThermalZone(name.clone())));
                }
                _ => {}
            }
        } else if p == KERNEL_ACPI {
            let (name, next) = counted_utf16(data, 0)?;
            match id {
                // Metoda ACPI: nazwa, stan (u16), czas wykonania (u64, 100 ns).
                7 => {
                    let elapsed = u64_at(data, next + 2)?;
                    let ms = elapsed as f64 / 10_000.0;
                    if (1.0..10_000.0).contains(&ms) {
                        with(&mut |m| m.mark(at - ticks(ms), at, Mark::Acpi(name.clone())));
                    }
                }
                9 if data.get(next).is_some_and(|t| *t < 100) => with(&mut |m| m.mark(at, at, Mark::ThermalZone(name.clone()))),
                _ => {}
            }
        } else if p == VOLSNAP {
            with(&mut |m| m.span(1, 0, at, id == 1024, || Mark::Snapshot));
        } else if p == WLAN {
            let key = u64_at(data, 0).unwrap_or(0);
            with(&mut |m| m.span(2, key, at, id == 20022, || Mark::WifiScan));
        } else if p == USBHUB3 {
            let key = u64_at(data, 0).unwrap_or(0);
            match id {
                51 | 52 => with(&mut |m| m.span(3, key, at, id == 51, || Mark::UsbWake)),
                _ => with(&mut |m| m.mark(at, at, Mark::UsbReset)),
            }
        } else if p == USBXHCI {
            let key = u64_at(data, 0).unwrap_or(0);
            match id {
                16 | 17 => with(&mut |m| m.span(4, key, at, id == 16, || Mark::UsbWake)),
                28 | 29 => with(&mut |m| m.span(5, key, at, id == 28, || Mark::UsbReset)),
                _ => with(&mut |m| m.mark(at, at, Mark::UsbReset)),
            }
        } else if p == EVENT_TRACING {
            // Sesja (10): GUID, tryb (u32), nazwa; dostawca (14): GUID, nazwa sesji.
            let (name, _) = zstr_utf16(data, if id == 10 { 20 } else { 16 })?;
            if !name.starts_with("TuneCenter") {
                with(&mut |m| m.mark(at, at, Mark::TraceSession(name.clone())));
            }
        } else if p == IRQ_STEERING {
            // Gsiv, Group, NewTarget, OldTarget, Vector, ServiceRoutine.
            let routine = u64_at(data, 26)?;
            with(&mut |m| m.mark(at, at, Mark::IrqMoved(routine)));
        } else if p == LIVE_DUMP {
            match id {
                1 => with(&mut |m| m.span_with(15, 0, at, Some(0), |_, _| None)),
                2 => {
                    let code = u32_at(data, 4).unwrap_or(0);
                    with(&mut |m| m.span_with(15, 0, at, None, |_, _| Some(Mark::LiveDump(format!("{code:X}")))));
                }
                104 => with(&mut |m| m.span_with(16, 0, at, Some(0), |_, _| None)),
                105 => with(&mut |m| m.span_with(16, 0, at, None, |_, _| Some(Mark::LiveDump(String::new())))),
                _ => {}
            }
        } else if p == KERNEL_PNP {
            // Nazwa urządzenia: napis na początku (811-832) albo po liczniku
            // długości (840-853, 216/218 - sterownik).
            let start = matches!(id, 811 | 814 | 831 | 216 | 840 | 852);
            let name = if matches!(id, 811..=832) { zstr_utf16(data, 0).map(|s| s.0) } else { counted_utf16(data, 0).map(|s| s.0) }.unwrap_or_default();
            let key = h.ThreadId as u64;
            with(&mut |m| m.span(20, key, at, start, || Mark::Pnp(name.clone())));
        } else if p == WMI_ACTIVITY {
            if id == 11 {
                // CorrelationId, GroupOperationId, OperationId, Operation, 3 napisy, ClientProcessId.
                let (_, at1) = zstr_utf16(data, 0)?;
                let op = u32_at(data, at1 + 4)?;
                let (query, mut next) = zstr_utf16(data, at1 + 8)?;
                for _ in 0..3 {
                    next = zstr_utf16(data, next)?.1;
                }
                let client = u32_at(data, next)?;
                with(&mut |m| m.wmi_start(at, op, client, query.clone()));
            } else if id == 13 {
                let op = u32_at(data, 0)?;
                with(&mut |m| m.wmi_stop(at, op));
            }
        } else if p == CODE_INTEGRITY {
            let key = h.ThreadId as u64;
            if id == 3038 {
                let name = crate::hitch_more::file_name(&counted_utf16(data, 0).map(|s| s.0).unwrap_or_default());
                let pid = h.ProcessId;
                with(&mut |m| m.code_check(key, at, Some((pid, name.clone()))));
            } else if id == 3039 {
                with(&mut |m| m.code_check(key, at, None));
            }
        } else if p == KERNEL_REGISTRY {
            let (key, pid) = (h.ThreadId as u64, h.ProcessId);
            with(&mut |m| m.span(23, key, at, id == 29, || Mark::RegistryWait(pid)));
        } else if p == FILTER_MANAGER {
            // Filtr, wersja (2 x u32), czas (8), nazwa procesu (ANSI).
            let (filter, next) = zstr_utf16(data, 0)?;
            let (process, _) = crate::hitch_more::zstr_ansi(data, next + 16)?;
            with(&mut |m| m.bypass_vetoed(filter.clone(), crate::hitch_more::file_name(&process)));
        } else if p == DOTNET {
            let pid = h.ProcessId;
            match id {
                // Początek: wstrzymanie wątków (9); generacja z GCStart (1, u32 od 4 bajtu).
                9 => with(&mut |m| m.span_with(24, pid as u64, at, Some(0), |_, _| None)),
                1 => {
                    let generation = u32_at(data, 4).unwrap_or(0) as u64;
                    with(&mut |m| {
                        if let Some(from) = m.take_open(24, pid as u64) {
                            m.span_with(24, pid as u64, from, Some(generation), |_, _| None);
                        }
                    });
                }
                3 => with(&mut |m| m.span_with(24, pid as u64, at, None, |_, g| Some(Mark::Gc(pid, g as u32)))),
                _ => {}
            }
        } else if p == SHADER_CACHE {
            with(&mut |m| m.mark(at, at, Mark::ShaderCacheFull));
        } else if p == DNS_CLIENT {
            let key = h.ThreadId as u64;
            if id == 3006 {
                let name = zstr_utf16(data, 0).map(|s| s.0).unwrap_or_default();
                let pid = h.ProcessId;
                with(&mut |m| m.dns(key, at, Some((pid, name.clone()))));
            } else {
                with(&mut |m| m.dns(key, at, None));
            }
        } else if p == STOR_DIAG {
            // GUID (16), numer dysku, Irp, stan, flagi, liczba zakresów, przesunięcie, długość.
            let bytes = u64_at(data, 48)?;
            with(&mut |m| m.mark(at, at, Mark::Trim(bytes)));
        } else if p == KERNEL_MEMORY {
            let us = u64_at(data, 0)?;
            if (1000..10_000_000).contains(&us) {
                let ms = us as f64 / 1000.0;
                with(&mut |m| m.mark(at - ticks(ms), at, Mark::Alloc));
            }
        } else {
            return None;
        }
        Some(())
    }

    /// Zdarzenia DxgKrnl trzeciej rundy; `Some` - obsłużone.
    fn dxgkrnl_more(h: &windows::Win32::System::Diagnostics::Etw::EVENT_HEADER, id: u16, data: &[u8], collector: &Mutex<Collector>) -> Option<()> {
        use crate::hitch_more::Mark;
        let at = h.TimeStamp;
        let per_tick = f64::from_bits(MS_PER_TICK.load(std::sync::atomic::Ordering::Relaxed));
        let ms = |ticks: i64| ticks as f64 * per_tick;
        let tid = h.ThreadId as u64;
        let pid = h.ProcessId;
        let with = |f: &mut dyn FnMut(&mut crate::hitch_more::More)| {
            if let Ok(mut c) = collector.lock() {
                f(&mut c.context.more);
            }
        };
        match id {
            // Blokada sterownika karty: żądanie (wyłączna?), zdobycie, zwolnienie.
            1100 => {
                let exclusive = u32_at(data, 8).unwrap_or(0) as u64;
                with(&mut |m| {
                    m.span_with(10, tid, at, Some(pid as u64), |_, _| None);
                    m.span_with(11, tid, at, Some(((pid as u64) << 1) | exclusive), |_, _| None);
                });
            }
            1101 => with(&mut |m| m.span_with(10, tid, at, None, |d, p| (ms(d) >= 1.0).then_some(Mark::AdapterWait(p as u32)))),
            1102 => with(&mut |m| m.span_with(11, tid, at, None, |d, x| (x & 1 == 1 && ms(d) >= 1.0).then_some(Mark::AdapterHeld((x >> 1) as u32)))),
            // Menedżer pamięci karty: wstrzymanie urządzenia, porządkowanie segmentu.
            350 | 352 => with(&mut |m| m.mark(at, at, Mark::VramManager)),
            1106 | 1107 => {
                let key = u64_at(data, 0).unwrap_or(0);
                with(&mut |m| m.span(12, key, at, id == 1106, || Mark::VramManager));
            }
            // Przydział pamięci karty: proces (wskaźnik), rozmiar od 28 bajtu.
            33 => {
                if let (Some(p), Some(size)) = (u64_at(data, 0), u64_at(data, 28)) {
                    with(&mut |m| m.mark(at, at, Mark::GpuAlloc(p as u32, size)));
                }
            }
            // Opóźnione przełączenie karty na kontekst procesu (proces od 8 bajtu).
            217 => {
                if let Some(p) = u64_at(data, 8) {
                    with(&mut |m| m.mark(at, at, Mark::Preempt(p as u32)));
                }
            }
            // MakeResident: początek w wątku gry, koniec ze stanem (259 - w tle)
            // i liczbą bajtów do zwolnienia (ponad budżet).
            338 => with(&mut |m| m.span_with(13, tid, at, Some(pid as u64), |_, _| None)),
            339 => {
                let (status, trim) = (u32_at(data, 0).unwrap_or(0), u64_at(data, 4).unwrap_or(0));
                if status != 259 {
                    with(&mut |m| m.span_with(13, tid, at, None, |d, p| (ms(d) >= 1.0).then_some(Mark::Residency(p as u32, trim > 0))));
                } else {
                    with(&mut |m| m.span_with(13, tid, at, None, |_, _| None));
                }
            }
            // Ochrona HDCP (1088), zmiana odświeżania DRR (499), stan zasilania
            // karty (154 początek, 155 koniec; klucz - kontekst sterownika).
            1088 => with(&mut |m| m.mark(at, at, Mark::Hdcp(pid))),
            499 => with(&mut |m| m.mark(at, at, Mark::DwmChange)),
            154 | 155 => {
                let key = u64_at(data, 0).unwrap_or(0);
                with(&mut |m| m.span(17, key, at, id == 154, || Mark::GpuWake));
            }
            // Odbudowa listy trybów ekranu; zmiana i wyłączenie warstw MPO.
            112 | 115 => {
                let key = u64_at(data, 0).unwrap_or(0);
                with(&mut |m| m.span(14, key, at, id == 112, || Mark::ModeCache));
            }
            416 | 383 => with(&mut |m| m.mark(at, at, Mark::Mpo)),
            // Pamięć karty używana przez proces (grupa 0 - pamięć karty).
            367 => {
                if let (Some(usage), Some(p), Some(0)) = (u64_at(data, 0), u32_at(data, 24), data.get(30)) {
                    let (p, usage) = (p, usage);
                    with(&mut |m| m.vram_state(at, p, Some(usage), None));
                }
            }
            _ => return None,
        }
        Some(())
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
                c.context.latency.present(h.ProcessId, h.TimeStamp, source == Source::Api);
                c.add(h.ProcessId, source, h.TimeStamp);
                c.context.sched.presented(h.ProcessId, h.ThreadId);
            }
            presenter(h.ThreadId).store(h.ThreadId, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        // Powrót z Present: początek pracy nad następną klatką.
        if (h.ProviderId == DXGI && id == DXGI_PRESENT + 1) || (h.ProviderId == D3D9 && id == D3D9_PRESENT + 1) {
            if let Ok(mut c) = collector.lock() {
                c.context.latency.present_returned(h.ProcessId, h.TimeStamp);
            }
            return;
        }
        if h.ProviderId == STORPORT && id != STORPORT_DONE {
            use crate::hitch_more::Mark;
            // Zasilanie dysku: żądanie pełnego zasilania (225: bool od 15 bajtu,
            // 236: od 12) albo przejście do F0 (230: od 19 bajtu); wstrzymanie
            // portu lub urządzenia, reset, utrata łącza (8, 10, 4, 5).
            let mark = match id {
                225 => (u32_at(data, 15).unwrap_or(0) != 0).then_some(Mark::DiskWake),
                236 => (u32_at(data, 12).unwrap_or(0) != 0).then_some(Mark::DiskWake),
                230 => (u32_at(data, 19) == Some(0)).then_some(Mark::DiskWake),
                4 | 5 | 8 | 10 => Some(Mark::DiskPause),
                _ => None,
            };
            if let (Some(mark), Ok(mut c)) = (mark, collector.lock()) {
                c.context.more.mark(h.TimeStamp, h.TimeStamp, mark);
            }
            return;
        }
        if h.ProviderId == STORPORT {
            if let (STORPORT_DONE, Some(time), Some(own)) = (id, u64_at(data, 0), u64_at(data, 8)) {
                let ms = (time as f64 / 10_000.0) as f32;
                // Krótkie operacje odrzucamy przed wzięciem blokady.
                if ms >= 0.2 && ms < 60_000.0 {
                    let irp = u64_at(data, 18).filter(|i| *i != 0).unwrap_or(own);
                    if let Ok(mut c) = collector.lock() {
                        c.context.device_io(h.TimeStamp, ms, irp);
                    }
                }
            }
            return;
        }
        if h.ProviderId == AUDIO {
            if AUDIO_GAPS.contains(&id) {
                if let Ok(mut c) = collector.lock() {
                    c.context.audio_gap(h.TimeStamp);
                }
            } else if AUDIO_DEVICE.contains(&id) {
                let name = if id == 65 { crate::hitch_more::zstr_utf16(data, 0).map(|s| s.0).unwrap_or_default() } else { String::new() };
                if let Ok(mut c) = collector.lock() {
                    c.context.more.mark(h.TimeStamp, h.TimeStamp, crate::hitch_more::Mark::AudioDevice(name));
                }
            }
            return;
        }
        if h.ProviderId == LOST_EVENTS {
            if let Ok(mut c) = collector.lock() {
                c.context.events_lost(h.TimeStamp);
            }
            return;
        }
        if h.ProviderId == KERNEL_NETWORK && UDP_EVENTS.contains(&id) {
            // Cisza serwera: pamięć wątku na proces (ostatni odbiór, ostatnie
            // wysłanie, typowy odstęp); blokada tylko przy ciszy.
            thread_local! {
                static UDP: std::cell::RefCell<HashMap<u32, (i64, i64, f64)>> = std::cell::RefCell::new(HashMap::new());
            }
            let Some(pid) = u32_at(data, 0).filter(|p| *p > 4) else { return };
            let per_tick = f64::from_bits(MS_PER_TICK.load(std::sync::atomic::Ordering::Relaxed));
            let receive = id == 43 || id == 59;
            let silent = UDP.with(|u| {
                let mut u = u.borrow_mut();
                if u.len() > 4096 {
                    u.clear();
                }
                let s = u.entry(pid).or_insert((0, 0, 0.0));
                if !receive {
                    s.1 = h.TimeStamp;
                    return None;
                }
                let (last, sent) = (s.0, s.1);
                s.0 = h.TimeStamp;
                if last == 0 {
                    return None;
                }
                let gap = (h.TimeStamp - last) as f64 * per_tick;
                let typical = s.2;
                if gap < 1000.0 {
                    s.2 = if typical == 0.0 { gap } else { typical * 0.95 + gap * 0.05 };
                }
                (typical > 0.0 && crate::hitch_more::server_silent(gap, typical, sent > last)).then_some(last)
            });
            if let Some(from) = silent {
                if let Ok(mut c) = collector.lock() {
                    c.context.more.mark(from, h.TimeStamp, crate::hitch_more::Mark::ServerSilent(pid));
                }
            }
            return;
        }
        if h.ProviderId == KERNEL_NETWORK {
            if let (true, Some(pid)) = (NETWORK_RESENT.contains(&id), u32_at(data, 0)) {

                if let Ok(mut c) = collector.lock() {
                    c.context.net.resent(h.TimeStamp, pid);
                }
            }
            return;
        }

        // Znaczniki opóźnienia z gier z NVIDIA Reflex.
        // Sterownik NVIDIA: planowany czas flipu (generowanie klatek) - jak w
        // PresentMon: opóźnienie = ts - chwila zdarzenia, gdy alloc == 0.
        if h.ProviderId == NV_DISPLAY {
            if id == 1 {
                if let Some(layout) = tracelogging_layout(r) {
                    if let (Some(0), Some(ts)) = (layout.uint(data, "alloc"), layout.uint(data, "ts")) {
                        let ts = ts as i64;
                        if ts > h.TimeStamp && ts - h.TimeStamp < (1i64 << 40) {
                            if let Ok(mut c) = collector.lock() {
                                c.context.more.mark(h.TimeStamp, ts, crate::hitch_more::Mark::FlipDelay);
                            }
                        }
                    }
                }
            }
            return;
        }
        if h.ProviderId == PCL {
            let Some(layout) = tracelogging_layout(r) else { return };
            let field = |name: &str| layout.uint(data, name);
            if let Ok(mut c) = collector.lock() {
                if let (Some(marker), Some(frame)) = (field("Marker"), field("FrameID")) {
                    c.context.more.marker(h.ProcessId, marker, h.TimeStamp);
                    c.context.latency.marker(h.ProcessId, frame, marker, h.TimeStamp);
                } else if field("IdThread").is_some() {
                    c.context.latency.input(h.ProcessId, h.TimeStamp);
                }
            }
            return;
        }

        // Start procesów i biblioteki wczytywane przez procesy.
        if h.ProviderId == KERNEL_PROCESS {
            if matches!(id, 7 | 9 | 10 | 11) {
                use crate::hitch_more::Mark;
                let mark = match (id, u32_at(data, 0), data.get(8), data.get(9)) {
                    (11, Some(pid), ..) => Some(Mark::Frozen(pid)),
                    (_, Some(pid), Some(old), Some(new)) if new < old => Some(Mark::Priority(pid, u32_at(data, 4).unwrap_or(0), match id { 7 => "cpu", 9 => "page", _ => "io" })),
                    _ => None,
                };
                // Tylko procesy, które oddają klatki (gra) - Windows zmienia
                // priorytety wątków wszystkich programów setki razy na sekundę.
                if let (Some(mark), Some(pid), Ok(mut c)) = (mark, u32_at(data, 0), collector.lock()) {
                    // Zamrożenie procesu gry albo zmiana na jej głównym wątku.
                    let main = c.context.sched.main_thread(pid);
                    let relevant = match &mark {
                        crate::hitch_more::Mark::Priority(_, tid, _) => main == Some(*tid),
                        _ => c.procs.contains_key(&pid),
                    };
                    if relevant {
                        c.context.more.mark(h.TimeStamp, h.TimeStamp, mark);
                    }
                }
                return;
            }
            let pid = match id {
                PROCESS_START => u32_at(data, 0),
                IMAGE_LOAD => u32_at(data, 16),
                _ => None,
            };
            if let (Some(pid), Some(path)) = (pid, crate::hitch_more::image_path(data)) {
                let name = crate::hitch_more::file_name(&path);
                if let Ok(mut c) = collector.lock() {
                    if id == PROCESS_START {
                        c.context.more.process_started(h.TimeStamp, pid, name);
                    } else {
                        c.context.more.dll(h.TimeStamp, pid, name);
                    }
                }
            }
            return;
        }
        if h.ProviderId == TASK_SCHEDULER {
            if let (TASK_PROCESS, Some((task, pid))) = (id, crate::hitch_more::task_started(data)) {
                if let Ok(mut c) = collector.lock() {
                    c.context.more.task(h.TimeStamp, pid, task);
                }
            }
            return;
        }
        if h.ProviderId == DWM_CORE {
            if id == DWM_GLITCH && u32_at(data, 24) == Some(0) {
                if let Ok(mut c) = collector.lock() {
                    c.context.more.dwm_late(h.TimeStamp);
                }
            } else if id == 409 || id == 410 {
                if let Ok(mut c) = collector.lock() {
                    c.context.more.span(9, 0, h.TimeStamp, id == 409, || crate::hitch_more::Mark::DwmChange);
                }
            } else if id == 309 {
                // Okres odświeżania: stary i nowy (f32 od 4 i 8 bajtu).
                let period = |at: usize| u32_at(data, at).map(f32::from_bits);
                if let (Some(old), Some(new)) = (period(4), period(8)) {
                    if (old - new).abs() > 0.05 {
                        if let Ok(mut c) = collector.lock() {
                            c.context.more.mark(h.TimeStamp, h.TimeStamp, crate::hitch_more::Mark::DwmChange);
                        }
                    }
                }
            }
            return;
        }

        // Dodatkowe źródła przyczyn zacięć.
        if h.ProviderId == D3D12 && matches!(id, 132 | 133 | 139 | 140) {
            use crate::hitch_more::Mark;
            // Wysyłanie poleceń: tysiące na sekundę - parowanie w pamięci wątku,
            // blokada tylko dla wywołań od 1 ms.
            thread_local! {
                static ECL: std::cell::RefCell<HashMap<u32, i64>> = std::cell::RefCell::new(HashMap::new());
            }
            if id == 139 || id == 132 {
                ECL.with(|e| {
                    let mut e = e.borrow_mut();
                    if e.len() > 10_000 {
                        e.clear();
                    }
                    e.insert(h.ThreadId ^ if id == 132 { 0x8000_0000 } else { 0 }, h.TimeStamp);
                });
                return;
            }
            let Some(from) = ECL.with(|e| e.borrow_mut().remove(&(h.ThreadId ^ if id == 133 { 0x8000_0000 } else { 0 }))) else { return };
            let per_tick = f64::from_bits(MS_PER_TICK.load(std::sync::atomic::Ordering::Relaxed));
            if (h.TimeStamp - from) as f64 * per_tick >= 1.0 {
                if let Ok(mut c) = collector.lock() {
                    let mark = if id == 140 { Mark::Submit(h.ProcessId) } else { Mark::DriverWork(h.ProcessId) };
                    c.context.more.mark(from, h.TimeStamp, mark);
                }
            }
            return;
        }
        if h.ProviderId == D3D12 {
            if let Ok(mut c) = collector.lock() {
                c.context.raw[0] += 1;
                if matches!(id, 155..=160) {
                    let per_tick = c.ms_per_tick;
                    c.context.pso(h.TimeStamp, h.ProcessId, h.ThreadId, id % 2 == 1, per_tick);
                } else if D3D12_LOOKUPS.contains(&id) {
                    if let (Some(wanted), Some(game), Some(cache)) = (u32_at(data, 0), u32_at(data, 4), u32_at(data, 8)) {
                        c.context.looked_up(h.TimeStamp, h.ProcessId, wanted, wanted.saturating_sub(game.saturating_add(cache)));
                    }
                }
            }
            return;
        }
        // Present czekał na zwolnienie bufora (FlipCPUSyncTimeout).
        if h.ProviderId == DXGI && id == 54 {
            if let Ok(mut c) = collector.lock() {
                c.context.more.mark(h.TimeStamp, h.TimeStamp, crate::hitch_more::Mark::BufferWait(h.ProcessId));
            }
            return;
        }
        // Utworzenie obrazu gry (10) i przebudowa (45): tryb hybrydowy -
        // klatki kopiowane z karty, która liczy, do karty podłączonej do ekranu.
        if h.ProviderId == DXGI && (id == 10 || id == 45) {
            if let Some(mode) = event_layout(r).and_then(|l| l.uint(data, "HybridPresentMode")) {
                if let Ok(mut c) = collector.lock() {
                    c.context.more.hybrid_mode(h.ProcessId, mode as u32);
                }
            }
            if id == 10 {
                return;
            }
        }
        if h.ProviderId == DXGI && DXGI_SWAP.contains(&id) {
            if let Ok(mut c) = collector.lock() {
                let per_tick = c.ms_per_tick;
                c.context.swap_chain(h.TimeStamp, h.ProcessId, h.ThreadId, id % 2 == 1, per_tick);
            }
            return;
        }
        if h.ProviderId == WIN32K && matches!(id, 164 | 166 | 167) {
            // Czekanie (µs od 8 bajtu) od 4 ms, trzymanie (ms od 8 bajtu) od 8 ms.
            let Some(v) = u32_at(data, 8) else { return };
            let per_tick = f64::from_bits(MS_PER_TICK.load(std::sync::atomic::Ordering::Relaxed));
            let ms = if id == 167 { v as f64 } else { v as f64 / 1000.0 };
            if ms < if id == 167 { 8.0 } else { 4.0 } || ms > 60_000.0 || per_tick <= 0.0 {
                return;
            }
            let from = h.TimeStamp - (ms / per_tick) as i64;
            let mark = if id == 167 { crate::hitch_more::Mark::UiHeld(h.ProcessId) } else { crate::hitch_more::Mark::UiWait(h.ProcessId) };
            if let Ok(mut c) = collector.lock() {
                c.context.more.mark(from, h.TimeStamp, mark);
            }
            return;
        }
        if h.ProviderId == WIN32K {
            if matches!(id, WIN32K_INPUT_TAKEN | WIN32K_DEVICE_READ) {
                // Tylko mysz i klawiatura; pad i dotyk mają inne numery.
                let device = id == WIN32K_DEVICE_READ;
                if device && !matches!(u32_at(data, 0), Some(0 | 1)) {
                    return;
                }
                if let Ok(mut c) = collector.lock() {
                    if device {
                        c.context.latency.device_read(h.TimeStamp);
                        if u32_at(data, 0) == Some(0) {
                            c.context.more.mouse_read(h.TimeStamp);
                        }
                    } else {
                        c.context.latency.input_taken(h.ProcessId);
                    }
                }
                return;
            }
            if matches!(id, WIN32K_FOCUS | WIN32K_MODE_START | WIN32K_MODE_STOP) {
                if let Ok(mut c) = collector.lock() {
                    if id != WIN32K_FOCUS {
                        c.context.mode_change(h.TimeStamp, id == WIN32K_MODE_START);
                    } else if let (Some(old), Some(new)) = (u32_at(data, 4), u32_at(data, 8)) {
                        c.context.moment(h.TimeStamp, h.TimeStamp, crate::hitch_events::Moment::Focus(old, new));
                    }
                }
                return;
            }
            if !matches!(id, WIN32K_SURFACE | WIN32K_TOKEN_STATE) {
                return;
            }
            let Some(layout) = event_layout(r) else { return };
            let field = |name: &str| layout.uint(data, name);
            let (Some(luid), Some(count), Some(bind)) = (field("CompositionSurfaceLuid"), field("PresentCount"), field("BindId")) else {
                return;
            };
            if let Ok(mut c) = collector.lock() {
                if id == WIN32K_SURFACE {
                    c.context.display.surface(h.ProcessId, luid, count, bind);
                } else if let Some(state) = field("NewState") {
                    let independent = field("IndependentFlip").is_some_and(|v| v != 0);
                    if let Some(pid) = c.context.display.state(luid, count as u32, bind, state, independent) {
                        c.context.more.flip(h.TimeStamp, pid, independent);
                        for (pid, at) in c.context.flips.in_frame(pid, (luid, count as u32, bind), h.TimeStamp) {
                            c.context.on_screen(pid, at);
                        }
                    }
                }
            }
            return;
        }
        if h.ProviderId == DXGKRNL {
            // Klatka oddana karcie wprost na ekran i przerwanie o jej pokazaniu.
            if id == DXGKRNL_INDEPENDENT_FLIP {
                if let Some(layout) = event_layout(r) {
                    let field = |name: &str| layout.uint(data, name);
                    if let (Some(seq), Some(luid), Some(bind), Some(count)) =
                        (field("SubmitSequence"), field("CompositionSurfaceLuid"), field("BindId"), field("PresentCount"))
                    {
                        if let Ok(mut c) = collector.lock() {
                            c.context.flips.submitted(seq as u32, (luid, count as u32, bind));
                        }
                    }
                }
                return;
            }
            // Pełny ekran wyłączny (jak w PresentMon): paczka Present gry (178,
            // SubmitSequence, bPresent) i przerwanie VSync (17, FlipFenceId -
            // numer wysyłki w starszych 32 bitach).
            if id == 178 || id == 17 {
                let Some(layout) = event_layout(r) else { return };
                let field = |name: &str| layout.uint(data, name);
                if let Ok(mut c) = collector.lock() {
                    if id == 178 {
                        let legacy = c.context.display.modes(h.ProcessId).is_some_and(|m| m.legacy > 0);
                        if let (true, Some(seq), Some(1..)) = (legacy, field("SubmitSequence"), field("bPresent")) {
                            c.context.flips.legacy_submitted(seq as u32, h.ProcessId);
                        }
                    } else if let Some(fence) = field("FlipFenceId").filter(|f| *f != 0) {
                        if let Some((pid, at)) = c.context.flips.legacy_shown((fence >> 32) as u32, h.TimeStamp) {
                            c.context.on_screen(pid, at);
                        }
                    }
                }
                return;
            }
            if DXGKRNL_SHOWN.contains(&id) {
                for seq in crate::frame_flow::completed(data) {
                    if let Ok(mut c) = collector.lock() {
                        if let Some((pid, at)) = c.context.flips.shown(seq, h.TimeStamp) {
                            c.context.on_screen(pid, at);
                        }
                    }
                }
                return;
            }
            if matches!(id, DXGKRNL_BLIT | DXGKRNL_FLIP) {
                if let Ok(mut c) = collector.lock() {
                    if id == DXGKRNL_FLIP {
                        c.context.display.legacy_flip(h.ProcessId);
                    } else {
                        c.context.display.blit(h.ProcessId);
                    }
                }
                return;
            }
            // Reset karty: silnik albo odświeżanie bez odpowiedzi (2 s), zapis zrzutu.
            if matches!(id, 540 | 541 | 547) {
                if let Ok(mut c) = collector.lock() {
                    let ticks = |ms: f64| if c.ms_per_tick > 0.0 { (ms / c.ms_per_tick) as i64 } else { 0 };
                    let (from, to) = (h.TimeStamp - ticks(2500.0), h.TimeStamp + ticks(2500.0));
                    c.context.moment(from, to, crate::hitch_events::Moment::GpuReset);
                }
                return;
            }
            // Budżet pamięci karty procesu (366) i przechwytywanie ekranu (192, 193).
            if id == 366 {
                if let (Some(new), Some(old), Some(pid)) = (u64_at(data, 0), u64_at(data, 8), u32_at(data, 24)) {
                    if let Ok(mut c) = collector.lock() {
                        if new < old {
                            c.context.more.mark(h.TimeStamp, h.TimeStamp, crate::hitch_more::Mark::VramBudget(pid));
                        }
                        // Grupa pamięci: bajt 30 (0 - pamięć karty).
                        if data.get(30) == Some(&0) {
                            c.context.more.vram_state(h.TimeStamp, pid, None, Some(new));
                        }
                    }
                }
                return;
            }
            if let Some(()) = dxgkrnl_more(h, id, data, collector) {
                return;
            }
            if matches!(id, 192 | 193) {
                if let Ok(mut c) = collector.lock() {
                    c.context.more.mark(h.TimeStamp, h.TimeStamp, crate::hitch_more::Mark::Capture);
                }
                return;
            }
            if gpu_event(id) {
                let Some(layout) = event_layout(r) else { return };
                let field = |name: &str| layout.uint(data, name);
                let Ok(mut c) = collector.lock() else { return };
                let gpu = &mut c.context.gpu;
                match id {
                    27 | 29 => {
                        if let (Some(d), Some(pid), Some(a)) = (field("hDevice"), field("hProcessId"), field("pDxgAdapter")) {
                            gpu.device(d, pid as u32, a);
                        }
                    }
                    30 | 32 => {
                        if let (Some(x), Some(d), Some(n)) = (field("hContext"), field("hDevice"), field("NodeOrdinal")) {
                            gpu.context(x, d, n as u32);
                        }
                    }
                    422 | 424 => {
                        if let (Some(q), Some(x)) = (field("ParentDxgHwQueue"), field("hContext")) {
                            gpu.queue(q, x);
                        }
                    }
                    450 | 451 => {
                        if let (Some(q), Some(n)) = (field("hHwQueue"), field("ProgressFenceValue")) {
                            if id == 450 { gpu.start(q, n, h.TimeStamp) } else { gpu.finish(q, n, h.TimeStamp) }
                        }
                    }
                    _ => {
                        if let (Some(x), Some(n)) = (field("hContext"), field("ulQueueSubmitSequence")) {
                            if id == 175 { gpu.start(x, n, h.TimeStamp) } else { gpu.finish(x, n, h.TimeStamp) }
                        }
                    }
                }
                return;
            }
            if id == DXGKRNL_MIGRATE {
                if let Ok(mut c) = collector.lock() {
                    c.context.vram_moved(h.TimeStamp);
                }
                return;
            }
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
            use crate::hitch_more::Mark;
            if let Ok(mut c) = collector.lock() {
                c.context.raw[2] += 1;
                match id {
                    46..=48 => {
                        if let Some(cap) = u32_at(data, 3).filter(|c| *c < 100) {
                            let _ = cap;
                            let kind = match id { 46 => "platform", 47 => "bios", _ => "thermal" };
                            c.context.more.mark(h.TimeStamp, h.TimeStamp, Mark::CpuCap(kind));
                        }
                    }
                    103 => {
                        if let Some((name, at)) = crate::hitch_more::zstr_utf16(data, 0) {
                            if let Some(id) = data.get(at) {
                                c.context.more.profile_name(*id, name);
                            }
                        }
                    }
                    104 => {
                        if let Some(next) = data.get(1) {
                            c.context.more.profile_changed(h.TimeStamp, *next);
                        }
                    }
                    // Zaparkowanie rdzenia (14), wymuszone (204, bajt 11), zawężenie
                    // rdzeni wydajnych (209: przed i po, u16 od 11 i 17 bajtu).
                    14 => c.context.more.mark(h.TimeStamp, h.TimeStamp, Mark::CoreParked),
                    204 if data.get(11).is_some_and(|b| *b != 0) => c.context.more.mark(h.TimeStamp, h.TimeStamp, Mark::CoreParked),
                    209 => {
                        let count = |at: usize| data.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
                        if let (Some(before), Some(after)) = (count(11), count(17)) {
                            if after < before {
                                c.context.more.mark(h.TimeStamp, h.TimeStamp, Mark::CoreParked);
                            }
                        }
                    }
                    _ => {}
                }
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
                        if crate::hitch_more::is_hid_path(&path) {
                            c.context.more.hid_opened(h.TimeStamp, h.ProcessId);
                        }
                        c.context.more.file_opened(object, &path);
                        c.context.file_opened(h.TimeStamp, h.ProcessId, object, &path);
                    }
                }
                FILE_READ | FILE_WRITE => {
                    if let (Some(object), Some(size)) = (u64_at(data, 16), u32_at(data, 36)) {
                        if let Ok(mut c) = collector.lock() {
                            let merge = c.io_merge_ticks();
                            c.context.more.file_io(h.TimeStamp, h.ProcessId, object, merge * 5);
                            if id == FILE_WRITE {
                                let gap = merge * 5;
                                c.context.more.file_written(h.TimeStamp, h.ProcessId, object, gap);
                            }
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
        // Cisza na wszystkich rdzeniach: w trakcie gry przełączenia wątków i
        // procedury DPC przychodzą wiele razy na milisekundę. Liczą się tylko
        // zdarzenia jądra - inne (np. DXGI) przychodzą raz na klatkę.
        if h.ProviderId == THREAD || h.ProviderId == PERF_INFO {
            thread_local! {
                static LAST: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
            }
            let last = LAST.with(|l| l.replace(l.get().max(h.TimeStamp)));
            let per_tick = f64::from_bits(MS_PER_TICK.load(std::sync::atomic::Ordering::Relaxed));
            let gap = (h.TimeStamp - last) as f64 * per_tick;
            if last != 0 && (super::FREEZE_MS..10_000.0).contains(&gap) {
                if let Ok(mut c) = collector.lock() {
                    c.context.frozen(last, h.TimeStamp);
                }
            }
        }
        if h.ProviderId == THREAD {
            // Tysiące zdarzeń na sekundę: mapa gotowych wątków jest w pamięci
            // wątku odbierającego (zdarzenia sesji przychodzą po kolei), a
            // blokada zbieracza tylko przy długim czekaniu.
            thread_local! {
                // Wątek gotowy do pracy: od kiedy.
                static READY: std::cell::RefCell<HashMap<u32, i64>> = std::cell::RefCell::new(HashMap::new());
                // Wątek działający teraz na każdym rdzeniu - zdarzenia jądra nie
                // podają, kto wybudził wątek.
                static CURRENT: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
                // Kto ostatnio zajmował każdy rdzeń i jak długo.
                static CORES: std::cell::RefCell<Vec<crate::stutter::Core>> = const { std::cell::RefCell::new(Vec::new()) };
                // Praca wątków oddających klatki: od kiedy i do kiedy (sąsiednie
                // odcinki sklejone; 0 - właśnie pracuje).
                static RUN: std::cell::RefCell<HashMap<u32, (i64, i64)>> = std::cell::RefCell::new(HashMap::new());
                static PLACED: std::cell::RefCell<Vec<(u32, u16, i64, i64)>> = const { std::cell::RefCell::new(Vec::new()) };
                // Wątek, który oddał procesor, czekając na coś: od kiedy i na co.
                static OUT: std::cell::RefCell<HashMap<u32, (i64, u8)>> = std::cell::RefCell::new(HashMap::new());
            }
            let per_tick = f64::from_bits(MS_PER_TICK.load(std::sync::atomic::Ordering::Relaxed));
            let cpu = unsafe { r.BufferContext.Anonymous.ProcessorIndex } as usize;
            match opcode {
                OP_READY => {
                    let Some(tid) = u32_at(data, 0) else { return };
                    READY.with(|r| {
                        let mut r = r.borrow_mut();
                        if r.len() > 200_000 {
                            r.clear();
                        }
                        r.entry(tid).or_insert(h.TimeStamp);
                    });
                    // Czekanie na zdarzenie: od oddania procesora do wybudzenia.
                    if let Some((out, reason)) = OUT.with(|o| o.borrow_mut().remove(&tid)) {
                        let ms = ((h.TimeStamp - out) as f64 * per_tick) as f32;
                        if (crate::stutter::BLOCK_MS..1000.0).contains(&ms) {
                            // Flaga 1: wybudzenie z procedury DPC - wątek na tym
                            // rdzeniu nie ma z nim nic wspólnego.
                            let interrupt = data.get(6).is_none_or(|f| f & 1 != 0);
                            let waker = if interrupt { 0 } else { CURRENT.with(|c| c.borrow().get(cpu).copied().unwrap_or(0)) };
                            if let Ok(mut c) = collector.lock() {
                                c.context.sched.block(crate::stutter::Block { at: h.TimeStamp, ms, tid, reason, waker, readier: 0, pid: 0 });
                            }
                        }
                    }
                }
                OP_CSWITCH => {
                    let (Some(new), Some(old)) = (u32_at(data, 0), u32_at(data, 4)) else { return };
                    if cpu < 4096 {
                        CURRENT.with(|c| {
                            let mut c = c.borrow_mut();
                            if c.len() <= cpu {
                                c.resize(cpu + 1, 0);
                            }
                            c[cpu] = new;
                        });
                        CORES.with(|c| {
                            let mut c = c.borrow_mut();
                            if c.len() <= cpu {
                                c.resize(cpu + 1, Default::default());
                            }
                            let ran = c[cpu].switched(old, h.TimeStamp);
                            if ran > 0 && old != 0 && presenter(old).load(std::sync::atomic::Ordering::Relaxed) == old {
                                PLACED.with(|p| p.borrow_mut().push((old, cpu as u16, ran, h.TimeStamp)));
                            }
                        });
                        // Rdzenie głównego wątku gry: zapisywane partiami.
                        let batch = PLACED.with(|p| if p.borrow().len() >= 256 { std::mem::take(&mut *p.borrow_mut()) } else { Vec::new() });
                        if !batch.is_empty() {
                            if let Ok(mut c) = collector.lock() {
                                c.context.sched.placed(&batch);
                            }
                        }
                    }
                    // Praca wątków oddających klatki (przerwy do 0,5 ms sklejone).
                    let presents = |tid: u32| tid != 0 && presenter(tid).load(std::sync::atomic::Ordering::Relaxed) == tid;
                    if presents(old) {
                        RUN.with(|r| {
                            r.borrow_mut().entry(old).and_modify(|s| s.1 = h.TimeStamp);
                        });
                    }
                    if presents(new) {
                        let done = RUN.with(|r| {
                            let mut r = r.borrow_mut();
                            if r.len() > 1000 {
                                r.clear();
                            }
                            let s = r.entry(new).or_insert((h.TimeStamp, 0));
                            if s.1 != 0 && (h.TimeStamp - s.1) as f64 * per_tick > 0.5 {
                                let done = *s;
                                *s = (h.TimeStamp, 0);
                                return Some(done);
                            }
                            None
                        });
                        if let Some((from, to)) = done.filter(|s| (s.1 - s.0) as f64 * per_tick >= 1.0) {
                            if let Ok(mut c) = collector.lock() {
                                c.context.sched.ran(from, to, new);
                            }
                        }
                    }
                    // Stary wątek przechodzi w czekanie (stan 5): zapamiętujemy powód.
                    if data.get(14) == Some(&5) && old != crate::stutter::IDLE {
                        let reason = data.get(12).copied().unwrap_or(0);
                        OUT.with(|o| {
                            let mut o = o.borrow_mut();
                            if o.len() > 200_000 {
                                o.clear();
                            }
                            o.insert(old, (h.TimeStamp, reason));
                        });
                    }
                    let Some(readied) = READY.with(|r| r.borrow_mut().remove(&new)) else { return };
                    let ms = ((h.TimeStamp - readied) as f64 * per_tick) as f32;
                    if (crate::stutter::WAIT_MS..1000.0).contains(&ms) {
                        let cstate = data.get(10).copied().unwrap_or(0);
                        let taker = CORES.with(|c| c.borrow().get(cpu).and_then(|c| c.holder(readied, h.TimeStamp))).unwrap_or(old);
                        if let Ok(mut c) = collector.lock() {
                            c.context.sched.wait(crate::stutter::Wait { at: h.TimeStamp, ms, tid: new, taker, cstate, pid: 0, taker_pid: 0 });
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        if h.ProviderId == DISK_IO {
            if let (OP_DISK_READ, Some(ticks)) = (opcode, u64_at(data, 40)) {
                // Szybkie odczyty odrzucamy przed wzięciem blokady.
                let per_tick = f64::from_bits(MS_PER_TICK.load(std::sync::atomic::Ordering::Relaxed));
                let ms = (ticks as f64 * per_tick) as f32;
                if ms >= super::SLOW_READ_MS {
                    if let Ok(mut c) = collector.lock() {
                        c.context.slow_read(h.TimeStamp, ms, u32_at(data, 48).unwrap_or(0), u64_at(data, 32).unwrap_or(0));
                    }
                }
            }
        } else if h.ProviderId == PAGE_FAULT {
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
                        if ms >= 1.0 {
                            let cpu = unsafe { r.BufferContext.Anonymous.ProcessorIndex };
                            c.context.sched.dpc(crate::stutter::Dpc { end: h.TimeStamp, ms, routine, kind: opcode - 66, cpu });
                        }
                    }
                }
            }
        } else if h.ProviderId != PERF_INFO {
            // Druga runda źródeł - tu trafiają już tylko rzadkie zdarzenia.
            let _ = second_round(h, id, data, collector);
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
        stop_session(CONTROLTRACE_HANDLE::default(), EXTRA);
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
        if s.name == EXTRA.name {
            let _ = enable_ids(handle, &DXGKRNL, 0x0100_0000 | 0x20_0000 | 0x40, &[1100, 1101, 1102, 350, 352, 1106, 1107, 33]);
            let _ = enable_ids(handle, &D3D12, 0x2 | 0x8, &[132, 133, 139, 140]);
            // Globalna blokada interfejsu (UserCrit): tysiące zdarzeń na sekundę,
            // krótkie odrzucane przed blokadą zbieracza.
            let _ = enable_ids(handle, &WIN32K, 0x1000_0000, &[164, 166, 167]);
        } else if s.name == LIGHT.name {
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
                [(D3D12, 4u8, D3D12_KEYWORDS), (ANTIMALWARE, 4, 0)]
            {
                let _ = unsafe { EnableTraceEx2(handle, &provider, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, level, keywords, 0, 0, None) };
            }
            // Spis istniejących urządzeń, kontekstów i kolejek karty.
            let _ = unsafe { EnableTraceEx2(handle, &DXGKRNL, EVENT_CONTROL_CODE_CAPTURE_STATE.0, 4, DXGKRNL_KEYWORDS, 0, 0, None) };
            enable_win32k(handle);
            // Bez filtra numerów przychodziłby każdy pakiet - wtedy wcale.
            let network: Vec<u16> = NETWORK_RESENT.iter().chain(&UDP_EVENTS).copied().collect();
            let _ = enable_ids(handle, &KERNEL_NETWORK, NETWORK_KEYWORDS, &network);
            let _ = enable_ids_level(handle, &DNS_CLIENT, 4, 0x8000_0000_0000_0000, &[3006, 3008]);
            let _ = enable_ids_level(handle, &STOR_DIAG, 4, 0x4000_0000_0000, &[222]);
            let _ = enable_ids(handle, &STORPORT, STORPORT_KEYWORDS | 0x1_0000_0000 | 0x4 | 0x2, &[STORPORT_DONE, 225, 236, 230, 4, 5, 8, 10]);
            let audio: Vec<u16> = AUDIO_GAPS.iter().chain(&AUDIO_DEVICE).copied().collect();
            let _ = enable_ids(handle, &AUDIO, AUDIO_KEYWORDS | 0x4000_0000_0000_0000, &audio);
            // Zasilanie procesora: ostrzeżenie o ograniczeniu (37), limity w
            // chwili startu (46-48), profile (103, 104) - tylko te numery.
            let _ = enable_ids(handle, &PROCESSOR_POWER, 0x8000_0000_0000_0000 | 0x2 | 0x40, &[POWER_LONG_CAP, 46, 47, 48, 103, 104, 14, 204, 209]);
            let _ = unsafe { EnableTraceEx2(handle, &PROCESSOR_POWER, EVENT_CONTROL_CODE_CAPTURE_STATE.0, 4, 0x40, 0, 0, None) };
            // Tylko słowa kluczowe tych zdarzeń (z definicji dostawców):
            // wszystkie naraz włączyłyby kosztowne śledzenie w całym systemie.
            const CHANNEL: u64 = 0x8000_0000_0000_0000;
            for (provider, keywords, ids) in [
                (POWER_SERVICE, 0u64, &[12u16][..]),
                (KERNEL_POWER, 0x829 | 0x100 | 0x400, &[148, 114, 144, 105, 303, 304]),
                (KERNEL_ACPI, 0x3, &[7, 9]),
                (VOLSNAP, CHANNEL, &[1024, 1025]),
                (WLAN, 0x4000_0000_0020, &[20022, 20023]),
                (USBHUB3, 0x4409, &[51, 52, 62, 64, 65, 66, 120, 121, 122]),
                (USBXHCI, 0x4000_0000_1009, &[16, 17, 28, 29, 30]),
                (EVENT_TRACING, 0x430, &[10, 14]),
                (IRQ_STEERING, 0x1, &[6]),
                (KERNEL_MEMORY, 0x200, &[10, 11]),
            ] {
                let _ = enable_ids(handle, &provider, keywords, ids);
            }
            let _ = enable_ids(handle, &KERNEL_PROCESS, PROCESS_KEYWORDS | 0x80 | 0x100 | 0x200, &[PROCESS_START, IMAGE_LOAD, 7, 9, 10, 11]);
            let _ = enable_ids(handle, &TASK_SCHEDULER, 0x8000_0000_0000_0000, &[TASK_PROCESS]);
            let _ = enable_ids(handle, &DWM_CORE, 0x8000_0000_0000_0085, &[DWM_GLITCH, 409, 410, 309]);
            for (provider, level, keywords, ids) in [
                (LIVE_DUMP, 4u8, 0xC000_0000_0000_0000u64, &[1u16, 2, 104, 105][..]),
                (KERNEL_PNP, 4, 0x80_0000 | 0x8020, &[811, 812, 814, 815, 831, 832, 852, 853, 840, 841, 216, 218]),
                (WMI_ACTIVITY, 4, 0x8000_0000_0000_0000, &[11, 13]),
                (CODE_INTEGRITY, 5, 0x4000_0000_0000_0000, &[3038, 3039]),
                (KERNEL_REGISTRY, 4, 0x4000_0000_0000_0000, &[29, 30]),
                (FILTER_MANAGER, 3, 0x8000_0000_0000_0000, &[12]),
                (DOTNET, 4, 0x1, &[1, 3, 9]),
                (SHADER_CACHE, 4, 0x8000_0000_0000_0004, &[120, 121, 102]),
            ] {
                let _ = enable_ids_level(handle, &provider, level, keywords, ids);
            }
            let _ = unsafe { EnableTraceEx2(handle, &NV_DISPLAY, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, 4, 0x1000_0000_0000_0000, 0, 0, None) };
            // Gry z NVIDIA Reflex: znaczniki opóźnienia (włączenie dostawcy
            // uruchamia w grze wysyłanie sygnałów wejścia, jak w FrameView).
            let _ = unsafe { EnableTraceEx2(handle, &PCL, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, 5, u64::MAX, 0, 0, None) };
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
        /// Limity procesora, pamięć, procesy i dziennik Windows - tylko w
        /// pełnym pomiarze.
        watch: Option<crate::fps_watch::Watcher>,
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
            if let Ok(mut c) = collector.lock() {
                c.context.period_ms = crate::stutter::refresh_period_ms().unwrap_or(0.0);
                let period = c.context.period_ms;
                c.context.latency.set_period(period);
                c.context.more.set_onedrive(onedrive_roots());
            }
            let mut trace = Self { collector, sessions: Vec::new(), watch: None };
            let (handle, consumer) = open(FRAMES, &trace.collector)?;
            trace.sessions.push((FRAMES, handle, consumer));
            // Bez sesji jądra pomiar klatek działa dalej, tylko bez przyczyn
            // związanych ze sterownikami i stronicowaniem.
            if let Ok((handle, consumer)) = open(KERNEL, &trace.collector) {
                trace.sessions.push((KERNEL, handle, consumer));
            }
            if let Ok((handle, consumer)) = open(EXTRA, &trace.collector) {
                trace.sessions.push((EXTRA, handle, consumer));
            }
            trace.watch = Some(crate::fps_watch::Watcher::start(trace.collector.clone()));
            Ok(trace)
        }

        /// Odbiera wpisy dziennika Windows zapisane od ostatniego sprawdzenia
        /// (przed końcowym odczytem pomiaru).
        pub fn flush(&self) {
            if let Some(w) = &self.watch {
                w.flush();
            }
        }

        /// Lekki pomiar dla OSD: tylko zdarzenia o wyświetlonych klatkach i
        /// pamięć na ostatnie kilka minut gry. Działa obok pełnego pomiaru.
        /// `reflex` - także znaczniki NVIDIA Reflex (dla OSD).
        pub fn start_light(reflex: bool) -> Result<Self, String> {
            let mut freq = 0i64;
            unsafe { QueryPerformanceFrequency(&mut freq) };
            let collector = Arc::new(Mutex::new(Collector::with_cap(1000.0 / freq.max(1) as f64, 2 * super::BRIEF_FRAMES)));
            let mut trace = Self { collector, sessions: Vec::new(), watch: None };
            let (handle, consumer) = open(LIGHT, &trace.collector)?;
            if reflex {
                // SAFETY: uchwyt działającej sesji; niepowodzenie zostawia sam pomiar klatek.
                let _ = unsafe { EnableTraceEx2(handle, &PCL, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, 5, u64::MAX, 0, 0, None) };
            }
            trace.sessions.push((LIGHT, handle, consumer));
            Ok(trace)
        }
    }

    impl Drop for Trace {
        fn drop(&mut self) {
            self.watch = None;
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
    /// Zacięcia powtarzające się w równych odstępach.
    pub rhythm: Option<crate::hitch_rhythm::Rhythm>,
    /// Router i ponowne wysyłki pakietów gry w trakcie pomiaru.
    pub net: Option<crate::hitch_net::Summary>,
    /// Przerwy w dźwięku urządzenia audio.
    pub audio: Option<AudioGaps>,
    /// Wykres czasu klatek całego pomiaru.
    pub graph: Graph,
    /// Silnik gry (i API grafiki), jeśli udało się go rozpoznać.
    pub engine: String,
    /// Ostrzeżenia i błędy z dziennika Windows zapisane w trakcie pomiaru.
    pub log: Vec<LogNote>,
    /// Skrajne wartości pamięci w trakcie pomiaru.
    pub memory: Option<MemoryPeak>,
    /// Nakładki i przechwytywanie obrazu wczytane do gry.
    pub hooks: Vec<crate::hitch_apps::Hook>,
    /// Gra nie pozwoliła odczytać listy swoich bibliotek (zwykle anty-cheat).
    pub hooks_hidden: bool,
    /// Steam włączył grze zapis potoków Fossilize w każdej klatce.
    pub fossilize: bool,
    /// Obce biblioteki w grze (spoza jej folderu i Windows) bez ważnego
    /// podpisu cyfrowego - pełne ścieżki.
    pub unsigned: Vec<String>,
    /// Jak klatki gry trafiały na ekran: bezpośrednio, przez kompozycję
    /// pulpitu, pełny ekran wyłączny, kopia; i klatki odrzucone.
    pub display: Option<crate::present_mode::Modes>,
    /// Opóźnienie: PC Latency (gry z NVIDIA Reflex) i Present → ekran.
    pub latency: Option<crate::latency::Summary>,
    /// Kompilacje shaderów gry od startu pomiaru (Direct3D 12).
    pub compiles: Option<Compiles>,
    /// Co ograniczało grę: karta, procesor albo limit FPS.
    pub limits: Option<crate::frame_flow::Limits>,
    /// Część czasu głównego wątku gry na rdzeniach dla gry (P albo blok L3).
    /// Obraz gry kopiowany między kartami (DXGI HybridPresentMode).
    pub hybrid: Option<u32>,
    /// Filtry dysku blokujące grze szybki odczyt (BypassIO).
    pub bypass: Vec<String>,
    /// Aktywne monitory pośrednie (DisplayLink, ekrany wirtualne).
    pub indirect: usize,
    /// Windows ogranicza szybkość gry (EcoQoS / tryb wydajności).
    pub ecoqos: bool,
    /// Znane błędy zainstalowanego sterownika karty.
    pub driver_issues: Vec<String>,
    pub on_cores: Option<f32>,
    /// Programy w tle znane z powodowania zacięć, działające w trakcie pomiaru.
    pub background: Vec<BackgroundApp>,
    /// Czekanie gry na procesor, pominięte odświeżenia ekranu, DPC/ISR przed zacięciami.
    pub diag: Option<crate::stutter::Report>,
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

/// Znaczniki NVIDIA Reflex procesów `pids` od startu pomiaru: (wszystkie, Frame Warp).
pub fn reflex_of(c: &Collector, pids: &[u32]) -> (u64, u64) {
    pids.iter().map(|pid| c.context.latency.marker_counts(*pid)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

/// Kompilacje shaderów gry w pomiarze (Direct3D 12): przed i po rozgrzaniu
/// pamięci shaderów widać, czy rozgrzanie zadziałało.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Compiles {
    /// Utworzone potoki graficzne (kompilacje) i ich łączny oraz najdłuższy czas (ms).
    pub count: u32,
    pub total_ms: f32,
    pub longest_ms: f32,
    /// Shadery nieznalezione w pamięci podręcznej sterownika.
    #[serde(default)]
    pub cache_misses: u32,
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
    /// Ile trwał ostatni odczyt: następny dopiero po 20 razy dłuższej przerwie
    /// (przy milionach klatek liczenie całego pomiaru zajmuje już dużo czasu).
    cost: std::time::Duration,
    /// Ustalone przyczyny zacięć (patrz `Collector::classified`).
    known_causes: Vec<(i64, Cause)>,
    /// Foldery gier (małymi literami) z nazwami - wczytywane w tle.
    games: Arc<Mutex<Vec<(String, String)>>>,
    /// Sterowniki jądra (adres bazowy, nazwa) z chwili startu pomiaru.
    modules: Vec<(u64, String)>,
    /// Silniki gier według ścieżki pliku .exe (małymi literami); pusty tekst -
    /// rozpoznawanie trwa albo silnik jest nieznany.
    engines: Arc<Mutex<HashMap<String, String>>>,
    /// Biblioteki i środowisko mierzonej gry, odczytywane w tle.
    inspection: Arc<Mutex<Inspection>>,
    pub history: History,
    pub error: Option<String>,
    /// Okres odświeżania głównego ekranu (ms), odczytany przy Start.
    refresh_ms: Option<f32>,
    /// Opóźnienia dysków z ostatniej doby (dziennik Windows), czytane w tle.
    disks: Option<Arc<Mutex<Vec<crate::disk_latency::Disk>>>>,
    /// Użycie karty w trakcie pomiaru: suma odczytów, ich liczba i chwila ostatniego.
    gpu_load: (f64, u32, Option<Instant>),
}

/// Co wczytała mierzona gra: nakładki z jej listy bibliotek i tryb Steam
/// Fossilize z jej zmiennych środowiskowych.
#[derive(Default)]
struct Inspection {
    pid: u32,
    /// Kiedy zaczął się ostatni odczyt; trwający odczyt blokuje kolejny.
    at: Option<Instant>,
    busy: bool,
    /// Odczyt listy bibliotek się udał (choć raz) / nie udał się.
    readable: bool,
    denied: bool,
    hooks: Vec<crate::hitch_apps::Hook>,
    fossilize: bool,
    /// Obce biblioteki (spoza folderu gry i Windows), których podpis już
    /// sprawdzono (małymi literami), i te bez ważnego podpisu (pełne ścieżki).
    checked: std::collections::HashSet<String>,
    unsigned: Vec<String>,
}

/// Najwięcej obcych bibliotek sprawdzanych w jednym odczycie (podpis
/// sprawdza się kilka milisekund).
const SIGNATURE_CHECKS: usize = 64;

/// Co ile sekund ponawiany jest odczyt bibliotek gry (nakładki ładowane w trakcie gry).
const INSPECT_EVERY_SECS: u64 = 10;

/// Dopisuje nowe nakładki do znanych (bez powtórzeń).
fn merge_hooks(known: &mut Vec<crate::hitch_apps::Hook>, found: Vec<crate::hitch_apps::Hook>) {
    for h in found {
        if !known.iter().any(|k| k.file.eq_ignore_ascii_case(&h.file)) {
            known.push(h);
        }
    }
    known.sort();
}

impl Default for Meter {
    fn default() -> Self {
        Self {
            #[cfg(windows)]
            trace: None,
            started: None,
            live: Live::default(),
            ticked: None,
            cost: Default::default(),
            known_causes: Vec::new(),
            games: Arc::default(),
            modules: Vec::new(),
            engines: Arc::default(),
            inspection: Arc::default(),
            history: History::load(),
            error: None,
            refresh_ms: None,
            disks: None,
            gpu_load: (0.0, 0, None),
        }
    }
}

/// Identyfikatory procesów (`processes`: numer i ścieżka pliku) uruchomionych
/// z folderów gier i nazwa gry.
#[cfg(windows)]
fn game_pids(games: &[(String, String)], processes: &[(u32, String)]) -> (Vec<u32>, Option<String>) {
    let mut pids = Vec::new();
    let mut name = None;
    for (pid, path) in processes {
        if let Some((_, game)) = games.iter().find(|(dir, _)| crate::game_watch::matches(dir, path)) {
            pids.push(*pid);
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

    /// Dyski z ostatniej doby; pierwsze pytanie (i pierwsze po pomiarze)
    /// uruchamia odczyt dziennika w tle.
    pub fn slow_disks(&mut self) -> Vec<crate::disk_latency::Disk> {
        let slot = self.disks.get_or_insert_with(|| {
            let slot: Arc<Mutex<Vec<crate::disk_latency::Disk>>> = Arc::default();
            let out = slot.clone();
            crate::spawn("disk-latency", move || {
                let found = crate::disk_latency::last_day();
                if let Ok(mut o) = out.lock() {
                    *o = found;
                }
            });
            slot
        });
        slot.lock().map(|d| d.clone()).unwrap_or_default()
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
                self.gpu_load = (0.0, 0, None);
                self.started = Some(Instant::now());
                self.refresh_ms = crate::stutter::refresh_period_ms();
                self.error = None;
                self.live = Live::default();
                self.ticked = None;
                self.cost = Default::default();
                self.known_causes.clear();
                // Sterowniki jądra - do nazwania winnego długich DPC.
                self.modules = crate::dpc::kernel_modules();
                if let Ok(mut state) = self.inspection.lock() {
                    *state = Inspection::default();
                }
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
        if self.trace.is_some() && self.ticked.is_none_or(|t| t.elapsed() >= (self.cost * 20).max(std::time::Duration::from_millis(500))) {
            let start = Instant::now();
            self.refresh();
            self.cost = start.elapsed();
        }
        self.live.clone()
    }

    fn refresh(&mut self) {
        let (Some(trace), Some(started)) = (&self.trace, self.started) else { return };
        self.ticked = Some(Instant::now());
        // Użycie karty raz na sekundę (odczyt z wątku czujników karty).
        if self.gpu_load.2.is_none_or(|t| t.elapsed().as_millis() >= 1000) {
            self.gpu_load.2 = Some(Instant::now());
            let usage = crate::gpu::GPU_USAGE.load(std::sync::atomic::Ordering::Relaxed);
            if usage <= 100 {
                self.gpu_load.0 += usage as f64;
                self.gpu_load.1 += 1;
            }
        }
        let names = process_names();
        let games = self.games.lock().map(|g| g.clone()).unwrap_or_default();
        let processes = crate::game_watch::process_list();
        let (pids, game) = game_pids(&games, &processes);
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
                let causes = c.classified(pid, &mut self.known_causes, &|routine| crate::dpc::driver_of(modules, routine));
                live.rhythm = c.rhythm(pid, &causes);
                live.causes = summarize(causes.into_iter());
                live.diag = Some(c.diag(pid, self.refresh_ms, &|routine| crate::dpc::driver_of(modules, routine)));
            }
            live.log = c.context.log_notes();
            live.memory = c.context.memory;
            live.background = c.context.background_list();
            live.display = live.pid.and_then(|pid| c.context.display.modes(pid));
            live.audio = live.pid.and_then(|pid| c.procs.get(&pid)).map(|p| c.context.audio_gaps(p.hitches(), 1.0 / c.ms_per_tick)).filter(|a| a.total > 0);
            live.net = live.pid.and_then(|pid| c.context.net.summary(pid, c.ms_per_tick));
            live.on_cores = live.pid.and_then(|pid| c.context.sched.on_cores(pid, crate::irq::game_cpus()?, 1.0 / c.ms_per_tick));
            live.limits = live.pid.and_then(|pid| c.limits(pid));
            live.latency = live.pid.and_then(|pid| c.context.latency.summary(pid));
            live.compiles = live.pid.and_then(|pid| c.context.compiles(pid));
            live.hybrid = live.pid.and_then(|pid| c.context.more.hybrid_of(pid));
            live.bypass = c.context.more.bypass_for(crate::hitch_more::file_name(&live.exe).as_str());
            {
                static ISSUES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
                live.driver_issues = ISSUES.get_or_init(crate::sys_checks::driver_issues).clone();
            }
            live.indirect = crate::sys_checks::indirect_displays();
            live.ecoqos = live.pid.is_some_and(crate::sys_checks::ecoqos);
        }
        let mut game_dir = String::new();
        if let Some((_, exe)) = processes.iter().find(|(pid, _)| Some(*pid) == live.pid) {
            live.engine = self.engine(exe, &games);
            // Folder gry z listy sklepów, a bez niej - folder pliku .exe.
            game_dir = games
                .iter()
                .find(|(dir, _)| crate::game_watch::matches(dir, exe))
                .map(|(dir, _)| dir.clone())
                .or_else(|| std::path::Path::new(exe).parent().map(|p| p.to_string_lossy().into_owned()))
                .unwrap_or_default();
        }
        if let Some(pid) = live.pid {
            self.inspect(pid, game_dir, &mut live);
        }
        self.live = live;
    }

    /// Nakładki wczytane do gry `pid`, obce biblioteki bez podpisu i tryb
    /// Steam Fossilize - z ostatniego odczytu; co `INSPECT_EVERY_SECS`
    /// uruchamia w tle kolejny odczyt. `game_dir` - folder gry.
    fn inspect(&self, pid: u32, game_dir: String, live: &mut Live) {
        let Ok(mut state) = self.inspection.lock() else { return };
        if state.pid != pid {
            *state = Inspection { pid, ..Default::default() };
        }
        live.hooks = state.hooks.clone();
        live.hooks_hidden = state.denied && !state.readable;
        live.fossilize = state.fossilize;
        live.unsigned = state.unsigned.clone();
        if state.busy || state.at.is_some_and(|t| t.elapsed().as_secs() < INSPECT_EVERY_SECS) {
            return;
        }
        state.busy = true;
        state.at = Some(Instant::now());
        let shared = self.inspection.clone();
        crate::spawn("fps-hooks", move || {
            let modules = crate::hitch_apps::sys::modules(pid);
            let fossilize = crate::hitch_apps::sys::environment(pid).is_some_and(|env| crate::hitch_apps::fossilize_per_frame(&env));
            let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
            // Obce biblioteki jeszcze niesprawdzone - zaznaczane od razu, żeby
            // kolejny odczyt nie sprawdzał ich drugi raz.
            let fresh: Vec<String> = {
                let Ok(mut state) = shared.lock() else { return };
                if state.pid != pid {
                    return;
                }
                let candidates = modules.as_deref().map(|list| crate::hitch_apps::foreign(list, &game_dir, &windows)).unwrap_or_default();
                let fresh: Vec<String> = candidates
                    .into_iter()
                    .filter(|p| !state.checked.contains(&p.to_lowercase()))
                    .take(SIGNATURE_CHECKS)
                    .collect();
                for p in &fresh {
                    state.checked.insert(p.to_lowercase());
                }
                fresh
            };
            let unsigned: Vec<String> =
                fresh.into_iter().filter(|p| crate::nvcp::upscalers::signer(std::path::Path::new(p)).is_err()).collect();
            let Ok(mut state) = shared.lock() else { return };
            if state.pid != pid {
                return;
            }
            state.busy = false;
            match modules {
                Some(list) => {
                    state.readable = true;
                    merge_hooks(&mut state.hooks, crate::hitch_apps::hooks_in(&list));
                }
                None => state.denied = true,
            }
            state.fossilize |= fossilize;
            state.unsigned.extend(unsigned);
            state.unsigned.sort_by_key(|p| p.to_lowercase());
        });
    }

    /// Silnik gry z pliku `exe`; pierwsze pytanie uruchamia rozpoznanie w tle
    /// i zwraca pusty tekst.
    fn engine(&self, exe: &str, games: &[(String, String)]) -> String {
        let key = exe.to_lowercase();
        let Ok(mut known) = self.engines.lock() else { return String::new() };
        if let Some(name) = known.get(&key) {
            return name.clone();
        }
        known.insert(key.clone(), String::new());
        let dir = games.iter().find(|(dir, _)| crate::game_watch::matches(dir, exe)).map(|(dir, _)| std::path::PathBuf::from(dir));
        let (engines, exe) = (self.engines.clone(), std::path::PathBuf::from(exe));
        crate::spawn("fps-engine", move || {
            let name = crate::shaders::engine::quick_for_exe(&exe, dir.as_deref()).unwrap_or_default();
            if let Ok(mut known) = engines.lock() {
                known.insert(key, name.to_owned());
            }
        });
        String::new()
    }

    /// Krótki odczyt dla OSD: FPS z ostatniej sekundy, 1% low z ostatnich
    /// `BRIEF_FRAMES` klatek i liczba zacięć od startu pomiaru. Mierzony jest
    /// proces z `pids`, który wyświetlił najwięcej klatek.
    pub fn brief(&self, pids: &[u32]) -> Option<Brief> {
        let trace = self.trace.as_ref()?;
        let c = trace.collector.lock().ok()?;
        brief_of(&c, pids)
    }

    /// Znaczniki NVIDIA Reflex procesów `pids` w trwającym pomiarze.
    pub fn reflex(&self, pids: &[u32]) -> Option<(u64, u64)> {
        let trace = self.trace.as_ref()?;
        let c = trace.collector.lock().ok()?;
        Some(reflex_of(&c, pids))
    }

    /// Kończy pomiar i zapisuje go w historii (gdy zebrano klatki).
    /// `setup` - opis włączonych opcji programu, do porównań.
    pub fn stop(&mut self, setup: &str) -> Option<Run> {
        self.trace.as_ref()?.flush();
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
            rhythm: live.rhythm,
            net: live.net,
            audio: live.audio,
            engine: live.engine,
            log: live.log,
            memory: live.memory,
            hooks: live.hooks,
            hooks_hidden: live.hooks_hidden,
            fossilize: live.fossilize,
            unsigned: live.unsigned,
            display: live.display,
            latency: live.latency,
            limits: live.limits,
            on_cores: live.on_cores,
            gpu_load: (self.gpu_load.1 >= 5).then(|| (self.gpu_load.0 / self.gpu_load.1 as f64) as f32),
            background: live.background,
            diag: live.diag,
            compiles: live.compiles,
        };
        self.history.push(run.clone());
        self.disks = None;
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
pub(crate) fn local_time() -> String {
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

    /// Tryby wyświetlania klatek wszystkich procesów przez 5 s (wymaga
    /// administratora; najlepiej z grą na pełnym ekranie albo w oknie bez
    /// ramek): `cargo test fps_display_modes_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn fps_display_modes_live() {
        let trace = Trace::start().expect("trace");
        std::thread::sleep(std::time::Duration::from_secs(std::env::var("TC_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(5)));
        let names = process_names();
        let c = trace.collector.lock().unwrap();
        for (pid, m) in c.context.display.all() {
            let frames = c.counts().iter().find(|(p, _)| *p == pid).map_or(0, |(_, n)| *n);
            eprintln!("{pid} {}: {frames} frames, {m:?}", names.get(&pid).map(String::as_str).unwrap_or("?"));
            eprintln!("    latency {:?}", c.context.latency.summary(pid));
        }
    }

    /// Lekki pomiar OSD: uruchamia się obok pełnego pomiaru i sprząta po
    /// sobie (wymaga uprawnień administratora):
    /// `cargo test fps_light_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn fps_light_live() {
        let light = Trace::start_light(false).expect("light trace");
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
        drop(Trace::start_light(true).expect("restart"));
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
        // Płynność: jedna zmiana 10 -> 40 ms na 999 par kolejnych klatek.
        assert!((s.jitter_ms - 30.0 / 999.0).abs() < 0.0001);
        // Przerwa (ładowanie) nie jest klatką, zacięcie 60 ms jest; pary
        // z przerwą nie liczą się do płynności (zostaje para 10, 10).
        let s = stats(&[10.0, 10.0, 3000.0, 60.0]);
        assert_eq!((s.frames, s.hitches), (3, 1));
        assert_eq!(s.jitter_ms, 0.0);
        // Naprzemienne 4 i 6 ms: równy FPS, ale nierówne tempo - 2 ms.
        assert!((stats(&[4.0, 6.0, 4.0, 6.0, 4.0]).jitter_ms - 2.0).abs() < 0.0001);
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
            classify(hitch, 0.0, 7, &ctx, 1.0, &driver)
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
            classify((1000, 100.0), 0.0, 7, &ctx, 1.0, &driver)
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
        assert_eq!(run(&|c| c.throttled(1001, 3)), Cause::Throttle);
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
    fn system_sources() {
        // Zacięcie 100 ms kończące się w chwili 1000 (okno 898..=1000), gra to proces 7.
        let run = |f: &dyn Fn(&mut Context)| {
            let mut ctx = Context::default();
            f(&mut ctx);
            classify((1000, 100.0), 0.0, 7, &ctx, 1.0, &driver)
        };
        let hog = |pid: u32, name: &str, cores: f32| Hog { pid, name: name.into(), cores };
        let sample = |load: f32, top: Vec<Hog>| CpuSample { from: 600, to: 1100, load, cpus: 16.0, top, known: Vec::new() };
        let entry = |at: i64| LogEntry { at, label: "disk 153".into(), detail: "\\Device\\Harddisk1\\DR1".into() };

        // Ustalony powód ograniczenia procesora; temperatura wygrywa z mocą,
        // a ustalony powód - ze zgłoszeniem Windows bez powodu.
        assert_eq!(run(&|c| c.limited(500, 1000, Limit::Power("PL1"))), Cause::PowerLimit("PL1".into()));
        assert_eq!(run(&|c| c.limited(500, 950, Limit::Power("EDC"))), Cause::PowerLimit("EDC".into()));
        assert_eq!(run(&|c| c.limited(500, 1000, Limit::Thermal)), Cause::Overheat);
        assert_eq!(
            run(&|c| {
                c.limited(0, 950, Limit::Power("PPT"));
                c.limited(950, 1200, Limit::Thermal);
                c.throttled(2000, 5000);
            }),
            Cause::Overheat
        );
        assert_eq!(run(&|c| c.limited(100, 800, Limit::Thermal)), Cause::Unknown);
        // Kolejne odczyty tego samego powodu sklejają się w jeden okres.
        let mut c = Context::default();
        c.limited(0, 500, Limit::Thermal);
        c.limited(500, 1000, Limit::Thermal);
        c.limited(1000, 1500, Limit::Power("PL2"));
        assert_eq!(c.limits, vec![(0, 1000, Limit::Thermal), (1000, 1500, Limit::Power("PL2"))]);

        // Pamięć: 10 twardych błędów stron przy niedoborze to brak pamięci,
        // bez niedoboru - nic; 30 błędów bez niedoboru to stronicowanie.
        let faults = |c: &mut Context, n: i64| (0..n).for_each(|i| c.fault(900 + i));
        assert_eq!(
            run(&|c| {
                faults(c, 10);
                c.memory_sample(500, 1000, 300, 97, true);
            }),
            Cause::LowMemory
        );
        assert_eq!(
            run(&|c| {
                faults(c, 10);
                c.memory_sample(500, 1000, 9000, 60, false);
            }),
            Cause::Unknown
        );
        assert_eq!(
            run(&|c| {
                faults(c, 30);
                c.memory_sample(500, 1000, 9000, 60, false);
            }),
            Cause::Paging
        );
        // Kompresja pamięci zajmująca procesor to też brak pamięci.
        assert_eq!(run(&|c| c.cpu_sample(sample(0.3, vec![hog(2000, "Memory Compression", 0.8)]))), Cause::LowMemory);
        // Skrajne wartości pamięci z całego pomiaru.
        let mut c = Context::default();
        c.memory_sample(0, 500, 4000, 70, false);
        c.memory_sample(500, 1000, 900, 96, true);
        c.memory_sample(1000, 1500, 950, 95, true);
        c.memory_sample(1500, 2000, 5000, 60, false);
        assert_eq!(c.memory, Some(MemoryPeak { min_free_mb: 900, max_commit_pct: 96 }));
        assert_eq!(c.low_memory, vec![(500, 1500)]);

        // Wolny dysk: odczyt gry trwający 40 ms w oknie. Wątek 55 należy do
        // gry dopiero po przypisaniu; odczyt innego procesu się nie liczy.
        let threads: HashMap<u32, u32> = [(55, 7), (66, 9)].into();
        assert_eq!(
            run(&|c| {
                c.slow_read(980, 40.0, 55, 0);
                c.resolve_reads(&threads);
            }),
            Cause::SlowDisk
        );
        assert_eq!(run(&|c| c.slow_read(980, 40.0, 55, 0)), Cause::Unknown);
        assert_eq!(
            run(&|c| {
                c.slow_read(980, 40.0, 66, 0);
                c.slow_read(980, 10.0, 55, 0);
                c.slow_read(960, 10.0, 55, 0);
                c.slow_read(980, 2.0, 55, 0);
                c.resolve_reads(&threads);
            }),
            Cause::Unknown
        );
        // Długi odczyt tylko w części w oknie: 300 ms, z czego 8 ms w oknie
        // to za mało wobec 20 % klatki.
        assert_eq!(
            run(&|c| {
                c.slow_read(906, 300.0, 55, 0);
                c.resolve_reads(&threads);
            }),
            Cause::Unknown
        );

        // Inny program: 4 rdzenie z 16 przy zajęciu 85 %. Sama gra, niskie
        // zajęcie całości albo mały udział nie wystarczają.
        assert_eq!(run(&|c| c.cpu_sample(sample(0.85, vec![hog(7, "game.exe", 8.0), hog(300, "encoder.exe", 4.0)]))), Cause::App("encoder.exe".into()));
        assert_eq!(run(&|c| c.cpu_sample(sample(0.85, vec![hog(7, "game.exe", 12.0)]))), Cause::Unknown);
        assert_eq!(run(&|c| c.cpu_sample(sample(0.5, vec![hog(300, "encoder.exe", 4.0)]))), Cause::Unknown);
        assert_eq!(run(&|c| c.cpu_sample(sample(0.85, vec![hog(300, "encoder.exe", 2.0)]))), Cause::Unknown);
        // Odcinek pomiaru poza oknem zacięcia.
        assert_eq!(
            run(&|c| c.cpu_sample(CpuSample { from: 0, to: 500, load: 0.9, cpus: 16.0, top: vec![hog(300, "encoder.exe", 6.0)], known: Vec::new() })),
            Cause::Unknown
        );
        // Program w tle z katalogu (RGB), który pracował w odcinku okna -
        // tylko gdy nic innego nie tłumaczy zacięcia.
        let known = |cores: f32| CpuSample { from: 600, to: 1100, load: 0.3, cpus: 16.0, top: Vec::new(), known: vec![hog(500, "Corsair iCUE", cores), hog(501, "Microsoft Edge WebView2", 0.06)] };
        assert_eq!(run(&|c| c.cpu_sample(known(0.1))), Cause::Background("Corsair iCUE".into()));
        assert_eq!(run(&|c| c.cpu_sample(known(0.05))), Cause::Background("Microsoft Edge WebView2".into()));
        assert_eq!(
            run(&|c| {
                c.cpu_sample(known(0.1));
                c.limited(500, 1000, Limit::Power("PL1"));
            }),
            Cause::PowerLimit("PL1".into())
        );
        assert_eq!(
            run(&|c| c.cpu_sample(CpuSample { from: 0, to: 500, ..known(0.1) })),
            Cause::Unknown
        );
        // Lista programów w tle działających w trakcie pomiaru, bez powtórzeń.
        let mut ctx = Context::default();
        ctx.background_running(["iCUE.exe", "lghub.exe", "Corsair.Service.exe", "game.exe"].iter().filter_map(|n| crate::hitch_apps::background(n)));
        let list = ctx.background_list();
        assert_eq!(list.iter().map(|b| b.product.as_str()).collect::<Vec<_>>(), ["Corsair iCUE", "Logitech G HUB"]);
        assert_eq!(list[0].group, crate::hitch_apps::Group::Rgb);
        // Antywirus innego producenta zajmujący pół rdzenia.
        assert_eq!(run(&|c| c.cpu_sample(sample(0.2, vec![hog(400, "ekrn.exe", 0.6)]))), Cause::Antivirus);
        assert!(is_antivirus("MsMpEng.exe") && !is_antivirus("game.exe"));
        // Program wygrywa z ograniczeniem procesora.
        assert_eq!(
            run(&|c| {
                c.cpu_sample(sample(0.9, vec![hog(300, "encoder.exe", 5.0)]));
                c.limited(500, 1000, Limit::Power("PL1"));
            }),
            Cause::App("encoder.exe".into())
        );

        // Dziennik Windows: wpis w oknie albo do 250 ms obok niego.
        assert_eq!(run(&|c| c.logged(entry(950))), Cause::Log("disk 153".into()));
        assert_eq!(run(&|c| c.logged(entry(1200))), Cause::Log("disk 153".into()));
        assert_eq!(run(&|c| c.logged(entry(1300))), Cause::Unknown);
        assert_eq!(run(&|c| c.logged(entry(600))), Cause::Unknown);
        // Zestawienie wpisów: od najczęstszych, szczegół z pierwszego.
        let mut c = Context::default();
        c.logged(LogEntry { at: 1, label: "WHEA-Logger 17".into(), detail: "4".into() });
        c.logged(entry(2));
        c.logged(entry(3));
        assert_eq!(
            c.log_notes(),
            vec![
                LogNote { label: "disk 153".into(), count: 2, detail: "\\Device\\Harddisk1\\DR1".into() },
                LogNote { label: "WHEA-Logger 17".into(), count: 1, detail: "4".into() },
            ]
        );
    }

    #[test]
    fn history_keeps_old_runs() {
        // Pomiar zapisany przed tą zmianą: przyczyna "Thermal", bez silnika,
        // dziennika i pamięci.
        let old = r#"{"runs":[{"when":"2026-11-30 20:00","unix":1,"game":"Gra","exe":"g.exe","secs":60.0,
            "stats":{"frames":10,"avg":60.0,"low1":40.0,"low01":30.0,"min":20.0,"max":90.0,"hitches":2},
            "setup":"","causes":[{"cause":"Thermal","count":1},{"cause":{"Driver":"a.sys"},"count":1}]}]}"#;
        let h: History = serde_json::from_str(old).unwrap();
        assert_eq!(h.runs[0].causes[0].cause, Cause::Throttle);
        assert!(h.runs[0].engine.is_empty() && h.runs[0].log.is_empty() && h.runs[0].memory.is_none());
        // Nowe przyczyny przechodzą przez zapis i odczyt.
        let mut run = h.runs[0].clone();
        run.causes = [Cause::Overheat, Cause::PowerLimit("PPT".into()), Cause::LowMemory, Cause::SlowDisk, Cause::App("a.exe".into()), Cause::Log("disk 153".into()), Cause::Throttle]
            .into_iter()
            .map(|cause| CauseCount { cause, count: 1 })
            .collect();
        run.engine = "Unreal Engine".into();
        run.log = vec![LogNote { label: "disk 153".into(), count: 2, detail: String::new() }];
        run.memory = Some(MemoryPeak { min_free_mb: 900, max_commit_pct: 96 });
        let text = serde_json::to_string(&run).unwrap();
        assert!(text.contains("\"Thermal\""));
        assert_eq!(serde_json::from_str::<Run>(&text).unwrap(), run);
    }

    /// Dodatkowe źródła na żywo (wymaga uprawnień administratora):
    /// `cargo test fps_watch_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn fps_watch_live() {
        let trace = Trace::start().expect("trace");
        // Czytanie dużego pliku, żeby pojawiły się odczyty z dysku.
        let _ = std::fs::read(std::env::current_exe().unwrap());
        std::thread::sleep(std::time::Duration::from_secs(4));
        trace.flush();
        let c = trace.collector.lock().unwrap();
        let ctx = &c.context;
        eprintln!("memory {:?}, low periods {}", ctx.memory, ctx.low_memory.len());
        eprintln!("cpu samples {}: {:?}", ctx.cpu.len(), ctx.cpu.last());
        eprintln!("limits {:?}", ctx.limits);
        eprintln!("slow reads {} (resolved {}): {:?}", ctx.slow_io.len(), ctx.slow_io.iter().filter(|io| io.3 != 0).count(), ctx.slow_io.iter().take(5).collect::<Vec<_>>());
        eprintln!("log {:?}", ctx.log_notes());
        assert!(ctx.memory.is_some_and(|m| m.min_free_mb > 0 && m.max_commit_pct > 0));
    }

    /// Źródła niewymagające administratora (pamięć, procesy, dziennik):
    /// `cargo test fps_watch_sources_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn fps_watch_sources_live() {
        let collector = Arc::new(Mutex::new(Collector::new(0.0001)));
        let watch = crate::fps_watch::Watcher::start(collector.clone());
        // Zajęcie jednego rdzenia przez ten proces - ma trafić do odczytu.
        let until = Instant::now() + std::time::Duration::from_millis(2200);
        let mut spin = 0u64;
        while Instant::now() < until {
            spin = spin.wrapping_add(1);
        }
        watch.flush();
        drop(watch);
        let c = collector.lock().unwrap();
        let ctx = &c.context;
        eprintln!("spin {spin}, memory {:?}, low periods {}", ctx.memory, ctx.low_memory.len());
        eprintln!("cpu samples {}: {:?}", ctx.cpu.len(), ctx.cpu);
        eprintln!("limits {:?}", ctx.limits);
        eprintln!("log {:?}", ctx.log_notes());
        assert!(ctx.memory.is_some_and(|m| m.min_free_mb > 0 && m.max_commit_pct > 0));
        let me = std::process::id();
        assert!(ctx.cpu.iter().any(|s| s.load > 0.0 && s.top.iter().any(|h| h.pid == me && h.cores > 0.7 && h.name.to_lowercase().starts_with("tunecenter"))));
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
    fn collector_finds_even_spacing() {
        // 100 klatek/s przez 5 minut, co 60 s klatka 60 ms (1 tik = 1 us).
        let mut c = Collector::new(0.001);
        let (mut t, mut next) = (0i64, 20_000_000i64);
        while t < 300_000_000 {
            let long = t >= next;
            t += if long { 60_000 } else { 10_000 };
            next += if long { 60_000_000 } else { 0 };
            c.add(7, Source::Api, t);
        }
        let r = c.rhythm(7, &c.classified(7, &mut Vec::new(), &driver)).unwrap();
        assert!((r.period_s - 60.0).abs() < 0.1, "{r:?}");
        assert_eq!((r.count, r.cause), (5, None));
        assert_eq!(c.rhythm(99, &[]), None);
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

    /// Czekanie wątków na procesor przy zajętych rdzeniach (administrator):
    /// `cargo test stutter_waits_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn stutter_waits_live() {
        // Wątki zajmujące wszystkie rdzenie i jeden wątek „gry”, który co 2 ms
        // śpi i budzi się - jego czekanie na procesor musi trafić do zdarzeń.
        let trace = Trace::start().expect("trace (administrator)");
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
        let mut hogs = Vec::new();
        for _ in 0..cpus * 2 {
            let s = stop.clone();
            hogs.push(std::thread::spawn(move || {
                let mut x = 0u64;
                while !s.load(std::sync::atomic::Ordering::Relaxed) {
                    x = x.wrapping_mul(31).wrapping_add(1);
                }
                x
            }));
        }
        let game = std::thread::spawn(|| {
            #[link(name = "kernel32")]
            extern "system" {
                fn GetCurrentThreadId() -> u32;
            }
            for _ in 0..1500 {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            unsafe { GetCurrentThreadId() }
        });
        let tid = game.join().unwrap();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        for h in hogs {
            let _ = h.join();
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        let mut c = trace.collector.lock().unwrap();
        let s = &mut c.context.sched;
        let own: Vec<&crate::stutter::Wait> = s.waits.iter().filter(|w| w.tid == tid).collect();
        let idle = s.waits.iter().filter(|w| w.taker == crate::stutter::IDLE).count();
        let longest = own.iter().map(|w| w.ms).fold(0.0f32, f32::max);
        eprintln!(
            "waits >= 1 ms: {} (from idle cores: {}, deepest C{}), test thread: {} waits, longest {:.1} ms; long DPC/ISR: {}",
            s.waits.len(),
            idle,
            s.waits.iter().map(|w| w.cstate).max().unwrap_or(0),
            own.len(),
            longest,
            s.dpcs.len()
        );
        eprintln!("blocked waits >= 4 ms: {} (test thread: {})", s.blocks.len(), s.blocks.iter().filter(|b| b.tid == tid).count());
        assert!(!own.is_empty(), "the test thread's waits for the CPU were not recorded");
    }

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

#[cfg(test)]
mod cap_tests {
    #[test]
    fn cap_advice_rules() {
        use super::cap_advice;
        // Karta na granicy bez Reflex: limit 5 % poniżej średniej.
        assert_eq!(cap_advice(Some(98.0), false, 200.0), Some(190));
        // Z Reflex, przy zapasie karty, bez odczytu karty albo przy bardzo niskim FPS - nic.
        assert_eq!(cap_advice(Some(98.0), true, 200.0), None);
        assert_eq!(cap_advice(Some(80.0), false, 200.0), None);
        assert_eq!(cap_advice(None, false, 200.0), None);
        assert_eq!(cap_advice(Some(99.0), false, 20.0), None);
    }
}

/// Przyczyny z `hitch_events`: kolejność i progi.
#[cfg(test)]
mod event_cause_tests {
    use super::*;
    use crate::hitch_events::Moment;

    fn cause(ctx: &Context) -> Cause {
        // Zacięcie 900-1000 ms gry 7; takt = 1 ms.
        classify((1000, 100.0), 0.0, 7, ctx, 1.0, &|_| String::new())
    }

    #[test]
    fn network_memory_and_the_game_itself() {
        // Przerwa routera 600-950 ms, po co najmniej 8 odpowiedziach.
        let mut ctx = Context::default();
        (0..20).for_each(|i| ctx.net.ping(i * 10, i * 10 + 1, true));
        [600, 700, 800].into_iter().for_each(|t| ctx.net.ping(t, t + 90, false));
        ctx.net.ping(945, 950, true);
        assert_eq!(cause(&ctx), Cause::Network);
        // Mocniejszy ślad wygrywa.
        ctx.dpc(980, 30.0, 1);
        assert_eq!(cause(&ctx), Cause::Driver(String::new()));

        let mut ctx = Context::default();
        ctx.trimmed(0, 500, 7, 4000);
        assert_eq!(cause(&ctx), Cause::Trimmed);
        let mut ctx = Context::default();
        ctx.trimmed(0, 500, 8, 4000);
        assert_eq!(cause(&ctx), Cause::Unknown);

        // Dane karty: rzadko przez cały pomiar, seria w zacięciu.
        let mut ctx = Context::default();
        (0..100).for_each(|i| ctx.vram_moved(i * 1000));
        assert_eq!(cause(&ctx), Cause::Unknown);
        let mut ctx = Context::default();
        (0..9).for_each(|i| ctx.vram_moved(i * 100));
        (0..6).for_each(|i| ctx.vram_moved(950 + i));
        (1..100).for_each(|i| ctx.vram_moved(1000 + i * 1000));
        assert_eq!(cause(&ctx), Cause::VramMove);

        let mut ctx = Context::default();
        ctx.sched.presented(7, 4);
        ctx.sched.ran(880, 990, 4);
        assert_eq!(cause(&ctx), Cause::GameWork);
    }

    #[test]
    fn freeze_shader_cache_and_disk_queue() {
        // Stał cały komputer: wygrywa nawet z długą procedurą sterownika.
        let mut ctx = Context::default();
        ctx.dpc(980, 60.0, 1);
        ctx.frozen(920, 970);
        assert_eq!(cause(&ctx), Cause::Freeze);
        // Za krótko albo zgubione zdarzenia: cisza nic nie znaczy.
        let mut ctx = Context::default();
        ctx.frozen(920, 940);
        assert_eq!(cause(&ctx), Cause::Unknown);
        let mut ctx = Context::default();
        ctx.frozen(920, 970);
        ctx.events_lost(1500);
        assert_eq!(cause(&ctx), Cause::Unknown);

        // Shadery: wszystkie gotowe, jeden nowy, brak wyniku szukania, inna gra.
        let shaders = |pid: u32, missed: &[u32]| {
            let mut ctx = Context::default();
            ctx.psos.push((970, 50.0, 7));
            missed.iter().for_each(|m| ctx.looked_up(960, pid, 4, *m));
            cause(&ctx)
        };
        assert_eq!(shaders(7, &[0, 0]), Cause::ShaderLoad);
        assert_eq!(shaders(7, &[0, 1]), Cause::Shader);
        assert_eq!(shaders(7, &[]), Cause::Shader);
        assert_eq!(shaders(8, &[0]), Cause::Shader);

        // Odczyt 40 ms: praca dysku 35 ms, 2 ms i nieznana.
        let disk = |device: Option<(f32, u64)>| {
            let mut ctx = Context::default();
            ctx.slow_read(980, 40.0, 5, 0xAB);
            ctx.resolve_reads(&HashMap::from([(5, 7)]));
            if let Some((ms, irp)) = device {
                ctx.device_io(979, ms, irp);
            }
            cause(&ctx)
        };
        assert_eq!(disk(Some((35.0, 0xAB))), Cause::SlowDisk);
        assert_eq!(disk(Some((2.0, 0xAB))), Cause::DiskQueue);
        assert_eq!(disk(Some((2.0, 0xCD))), Cause::SlowDisk);
        assert_eq!(disk(None), Cause::SlowDisk);
    }

    #[test]
    fn sound_gaps_next_to_hitches() {
        let mut ctx = Context::default();
        // Zacięcia: 900-1000 i 4950-5000; dźwięk także chwilę po nich.
        [300, 950, 1080, 3000, 5001].into_iter().for_each(|t| ctx.audio_gap(t));
        let gaps = ctx.audio_gaps(&[(1000, 100.0), (5000, 50.0)], 1.0);
        assert_eq!(gaps, AudioGaps { total: 5, with_hitch: 3 });
        assert_eq!(ctx.audio_gaps(&[], 1.0), AudioGaps { total: 5, with_hitch: 0 });
    }

    #[test]
    fn always_active_background_program_is_not_blamed() {
        let sample = |i: i64, active: bool| CpuSample {
            from: i * 100,
            to: i * 100 + 100,
            load: 0.2,
            cpus: 8.0,
            top: Vec::new(),
            known: if active { vec![Hog { pid: 9, name: "HWiNFO".into(), cores: 0.1 }] } else { Vec::new() },
        };
        // Zacięcie leży w odcinkach 8-10.
        let mut rare = Context::default();
        (0..40).for_each(|i| rare.cpu_sample(sample(i, i == 9)));
        assert_eq!(cause(&rare), Cause::Background("HWiNFO".into()));
        let mut always = Context::default();
        (0..40).for_each(|i| always.cpu_sample(sample(i, true)));
        assert_eq!(cause(&always), Cause::Unknown);
    }

    fn named() -> Context {
        let mut ctx = Context::default();
        ctx.sched.names.insert(9, "brave.exe".into());
        ctx.gpu.set_tick(1.0);
        for (pid, node) in [(7u32, 0u32), (9, 0), (9, 4)] {
            let key = pid as u64 * 100 + node as u64;
            ctx.gpu.device(key, pid, 1);
            ctx.gpu.context(key, key, node);
        }
        // Gra pracuje na silniku 3D (węzeł 0).
        ctx.gpu.start(700, 1, 0);
        ctx.gpu.finish(700, 1, 500);
        ctx
    }

    #[test]
    fn card_taken_by_another_program() {
        let mut ctx = named();
        ctx.gpu.start(900, 1, 900);
        ctx.gpu.finish(900, 1, 960);
        assert_eq!(cause(&ctx), Cause::GpuBusy("brave.exe".into()));
        // Praca na silniku wideo nie zabiera karty grze.
        let mut ctx = named();
        ctx.gpu.start(904, 1, 900);
        ctx.gpu.finish(904, 1, 990);
        assert_eq!(cause(&ctx), Cause::Unknown);
        // Krócej niż 30 % klatki: za słaby ślad.
        let mut ctx = named();
        ctx.gpu.start(900, 1, 900);
        ctx.gpu.finish(900, 1, 920);
        assert_eq!(cause(&ctx), Cause::Unknown);
    }

    #[test]
    fn moments_win_in_order() {
        let mut ctx = named();
        ctx.moment(950, 950, Moment::Focus(7, 9));
        assert_eq!(cause(&ctx), Cause::Focus("brave.exe".into()));
        // Zmiana okna między innymi programami nie dotyczy gry.
        let mut other = named();
        other.moment(950, 950, Moment::Focus(9, 11));
        assert_eq!(cause(&other), Cause::Unknown);
        ctx.moment(940, 980, Moment::Device("USB VID_1".into()));
        assert_eq!(cause(&ctx), Cause::Device("USB VID_1".into()));
        ctx.moment(940, 980, Moment::SwapChain(9));
        assert_eq!(cause(&ctx), Cause::Device("USB VID_1".into()));
        ctx.moment(940, 980, Moment::SwapChain(7));
        assert_eq!(cause(&ctx), Cause::SwapChain);
        ctx.moment(940, 980, Moment::DisplayMode);
        assert_eq!(cause(&ctx), Cause::DisplayMode);
        ctx.moment(940, 980, Moment::MemoryDump);
        assert_eq!(cause(&ctx), Cause::MemoryDump);
        ctx.moment(0, 2000, Moment::GpuReset);
        assert_eq!(cause(&ctx), Cause::GpuReset);
        // Poza oknem zacięcia nic się nie liczy.
        let mut late = named();
        late.moment(1200, 1300, Moment::GpuReset);
        assert_eq!(cause(&late), Cause::Unknown);
    }

    #[test]
    fn start_stop_pairs() {
        let mut ctx = named();
        ctx.swap_chain(950, 7, 1, true, 1.0);
        ctx.swap_chain(953, 7, 1, false, 1.0);
        assert_eq!(cause(&ctx), Cause::Unknown, "przebudowa 3 ms nie tłumaczy zacięcia");
        ctx.swap_chain(950, 7, 1, true, 1.0);
        ctx.swap_chain(990, 7, 1, false, 1.0);
        assert_eq!(cause(&ctx), Cause::SwapChain);
        let mut ctx = named();
        ctx.mode_change(930, true);
        ctx.mode_change(970, false);
        assert_eq!(cause(&ctx), Cause::DisplayMode);
        // Wpis z dzienników szczegółowych jest na liście, ale sam nie jest przyczyną.
        let mut ctx = named();
        ctx.logged(LogEntry { at: i64::MIN, label: "Diagnostics-Performance 500".into(), detail: "DWM".into() });
        assert_eq!((cause(&ctx), ctx.log_notes().len()), (Cause::Unknown, 1));
    }

    #[test]
    fn new_causes_survive_the_history_file() {
        for c in [Cause::GpuBusy("a.exe".into()), Cause::GpuReset, Cause::MemoryDump, Cause::DisplayMode, Cause::SwapChain, Cause::Focus("b".into()), Cause::Device("c".into()), Cause::DiskStall] {
            let json = serde_json::to_string(&c).unwrap();
            assert_eq!(serde_json::from_str::<Cause>(&json).unwrap(), c);
            assert!(!crate::fps_ui::cause_name(&c).is_empty());
        }
    }

    #[test]
    fn more_causes_in_classification() {
        // Zacięcie 100 ms kończące się w chwili 1000 (okno 898..=1000), gra to proces 7.
        let run = |typical: f32, f: &dyn Fn(&mut Context)| {
            let mut ctx = Context::default();
            f(&mut ctx);
            classify((1000, 100.0), typical, 7, &ctx, 1.0, &|_| String::new())
        };
        assert_eq!(run(0.0, &|_| {}), Cause::Unknown);
        // Biblioteka wczytana do gry w oknie; do innego procesu - bez znaczenia.
        assert_eq!(run(0.0, &|c| c.more.dll(950, 7, "overlay64.dll".into())), Cause::DllLoad("overlay64.dll".into()));
        assert_eq!(run(0.0, &|c| c.more.dll(950, 8, "x.dll".into())), Cause::Unknown);
        // Pięć otwarć urządzeń HID przez jeden proces.
        assert_eq!(
            run(0.0, &|c| {
                for t in 0..5 {
                    c.more.hid_opened(910 + t, 9);
                }
            }),
            Cause::DeviceScan("PID 9".into())
        );
        // Klatki gry zeszły z flipu niezależnego.
        assert_eq!(
            run(0.0, &|c| {
                c.more.flip(500, 7, true);
                c.more.flip(990, 7, false);
            }),
            Cause::Flip(false)
        );
        // Karta zwolniła (hamulec zasilania) w odcinku obejmującym okno.
        assert_eq!(run(0.0, &|c| c.more.gpu_sample(500, 1500, Some(crate::hitch_more::GpuSlow::PowerBrake))), Cause::GpuSlow("power-brake".into()));
        // V-Sync 60 Hz: gra szła co 16,7 ms, zacięcie trwa 100 ms = 6 odświeżeń.
        assert_eq!(
            run(1000.0 / 60.0, &|c| {
                c.period_ms = 1000.0 / 60.0;
            }),
            Cause::VSync
        );
        // Etap Reflex: logika gry przez 80 % okna.
        assert_eq!(
            run(0.0, &|c| {
                c.more.marker(7, 0, 910);
                c.more.marker(7, 1, 990);
            }),
            Cause::Stage("simulation".into())
        );
    }

    #[test]
    fn second_round_causes_in_classification() {
        use crate::hitch_more::Mark;
        let run = |f: &dyn Fn(&mut Context)| {
            let mut ctx = Context::default();
            f(&mut ctx);
            classify((1000, 100.0), 0.0, 7, &ctx, 1.0, &|r| format!("drv{r}"))
        };
        assert_eq!(run(&|c| c.more.mark(950, 950, Mark::Frozen(7))), Cause::GameFrozen);
        assert_eq!(run(&|c| c.more.mark(950, 950, Mark::Frozen(8))), Cause::Unknown);
        assert_eq!(run(&|c| c.more.span(1, 0, 500, true, || Mark::Snapshot)), Cause::Unknown);
        assert_eq!(
            run(&|c| {
                c.more.span(1, 0, 500, true, || Mark::Snapshot);
                c.more.span(1, 0, 1500, false, || Mark::Snapshot);
            }),
            Cause::Snapshot
        );
        assert_eq!(run(&|c| c.more.mark(300, 300, Mark::AudioDevice("Słuchawki".into()))), Cause::AudioDevice("Słuchawki".into()));
        // ACPI: 5 ms w oknie - tak, 1 ms - za mało.
        assert_eq!(run(&|c| c.more.mark(950, 955, Mark::Acpi("_GPE._L02".into()))), Cause::Acpi("_GPE._L02".into()));
        assert_eq!(run(&|c| c.more.mark(950, 951, Mark::Acpi("_GPE._L02".into()))), Cause::Unknown);
        assert_eq!(run(&|c| c.more.mark(990, 990, Mark::VramBudget(7))), Cause::VramBudget);
        // Priorytet: tylko główny wątek gry (70), nie wątek roboczy (71).
        let main = |c: &mut Context| {
            for _ in 0..5 {
                c.sched.presented(7, 70);
            }
        };
        assert_eq!(
            run(&|c| {
                main(c);
                c.more.mark(990, 990, Mark::Priority(7, 70, "io"));
            }),
            Cause::GamePriority("io".into())
        );
        assert_eq!(
            run(&|c| {
                main(c);
                c.more.mark(990, 990, Mark::Priority(7, 71, "io"));
            }),
            Cause::Unknown
        );
        assert_eq!(run(&|c| c.more.mark(900, 900, Mark::PowerScheme("Cortex.exe".into()))), Cause::PowerChange("Cortex.exe".into()));
        assert_eq!(run(&|c| c.more.mark(990, 990, Mark::CpuCap("bios"))), Cause::CpuCap("bios".into()));
        assert_eq!(run(&|c| c.more.mark(950, 950, Mark::IrqMoved(5))), Cause::IrqMoved("drv5".into()));
        assert_eq!(run(&|c| c.more.mark(950, 950, Mark::UsbReset)), Cause::Usb("reset".into()));
        assert_eq!(run(&|c| c.more.mark(950, 950, Mark::TraceSession("EDR".into()))), Cause::TraceSession("EDR".into()));
        assert_eq!(
            run(&|c| {
                c.more.profile_name(12, "GameMode".into());
                c.more.profile_changed(950, 12);
            }),
            Cause::Profile("GameMode".into())
        );
    }

    #[test]
    fn third_round_causes_in_classification() {
        use crate::hitch_more::Mark;
        let run = |f: &dyn Fn(&mut Context)| {
            let mut ctx = Context::default();
            f(&mut ctx);
            classify((1000, 100.0), 0.0, 7, &ctx, 1.0, &|_| String::new())
        };
        assert_eq!(run(&|c| c.more.mark(900, 980, Mark::LiveDump("141".into()))), Cause::LiveDump("141".into()));
        assert_eq!(run(&|c| c.more.mark(950, 990, Mark::ModeCache)), Cause::ModeRebuild);
        // .NET: 40 ms w oknie - tak; 2 ms - za mało; inny proces - nie.
        assert_eq!(run(&|c| c.more.mark(920, 960, Mark::Gc(7, 2))), Cause::GarbageCollection(2));
        assert_eq!(run(&|c| c.more.mark(920, 922, Mark::Gc(7, 2))), Cause::Unknown);
        assert_eq!(run(&|c| c.more.mark(920, 960, Mark::Gc(8, 2))), Cause::Unknown);
        assert_eq!(run(&|c| c.more.mark(950, 960, Mark::Residency(7, true))), Cause::Residency(true));
        assert_eq!(run(&|c| c.more.mark(950, 960, Mark::AdapterWait(7))), Cause::AdapterLock(String::new()));
        assert_eq!(
            run(&|c| {
                c.more.mark(950, 960, Mark::AdapterWait(7));
                c.more.mark(945, 965, Mark::AdapterHeld(55));
            }),
            Cause::AdapterLock("PID 55".into())
        );
        assert_eq!(
            run(&|c| {
                for i in 0..40 {
                    c.more.mark(910 + i, 910 + i, Mark::GpuAlloc(7, 1 << 20));
                }
            }),
            Cause::GpuAlloc
        );
        assert_eq!(run(&|c| c.more.mark(950, 960, Mark::CodeCheck(7, "x.dll".into()))), Cause::CodeIntegrity("x.dll".into()));
        assert_eq!(run(&|c| c.more.mark(950, 960, Mark::RegistryWait(7))), Cause::RegistryWait);
        assert_eq!(run(&|c| c.more.mark(950, 960, Mark::Pnp("USB\\VID_1".into()))), Cause::Pnp("USB\\VID_1".into()));
        assert_eq!(run(&|c| c.more.mark(950, 950, Mark::Preempt(7))), Cause::GpuPreempt);
        assert_eq!(run(&|c| c.more.mark(950, 950, Mark::Mpo)), Cause::Mpo);
        assert_eq!(run(&|c| c.more.mark(700, 700, Mark::DwmChange)), Cause::DwmChange);
        assert_eq!(run(&|c| c.more.mark(910, 990, Mark::Submit(7))), Cause::Submit);
        assert_eq!(run(&|c| c.more.mark(910, 990, Mark::DriverWork(7))), Cause::DriverWork);
        assert_eq!(run(&|c| c.more.mark(950, 950, Mark::BufferWait(7))), Cause::BufferWait);
        assert_eq!(run(&|c| c.more.mark(900, 1000, Mark::FlipDelay)), Cause::FramePacing);
        assert_eq!(run(&|c| c.more.mark(950, 990, Mark::Wmi(33, "SELECT * FROM Win32_Battery".into()))), Cause::Wmi("PID 33 - SELECT * FROM Win32_Battery".into()));
        // Pamięć podręczna shaderów pełna: kompilacja w tym pomiarze to ShaderCacheFull.
        assert_eq!(
            run(&|c| {
                c.more.mark(10, 10, Mark::ShaderCacheFull);
                c.pso(940, 7, 1, true, 1.0);
                c.pso(980, 7, 1, false, 1.0);
            }),
            Cause::ShaderCacheFull
        );
        assert!(is_shader_cache("C:\\Program Files (x86)\\Steam\\steamapps\\shadercache\\123\\fozpipelinesv6\\x.foz"));
        assert!(is_shader_cache("C:\\Games\\X\\game.dxvk-cache"));
    }

    #[test]
    fn fourth_round_causes_in_classification() {
        use crate::hitch_more::Mark;
        let run = |f: &dyn Fn(&mut Context)| {
            let mut ctx = Context::default();
            f(&mut ctx);
            classify((1000, 100.0), 0.0, 7, &ctx, 1.0, &|_| String::new())
        };
        assert_eq!(run(&|c| c.more.mark(920, 980, Mark::UiWait(7))), Cause::UiLock(String::new()));
        assert_eq!(
            run(&|c| {
                c.more.mark(920, 980, Mark::UiWait(7));
                c.more.mark(900, 990, Mark::UiHeld(44));
            }),
            Cause::UiLock("PID 44".into())
        );
        assert_eq!(run(&|c| c.more.mark(910, 990, Mark::Dns(7, "api.x".into()))), Cause::Dns("api.x".into()));
        assert_eq!(run(&|c| c.more.mark(950, 960, Mark::Dns(7, "api.x".into()))), Cause::Unknown);
        assert_eq!(run(&|c| c.more.mark(930, 990, Mark::ServerSilent(7))), Cause::ServerSilent);
        // Wolny odczyt gry: TRIM 128 MB, gorący dysk, plik w OneDrive.
        let slow = |c: &mut Context| {
            c.slow_read(990, 40.0, 1, 5);
            c.slow_io.last_mut().unwrap().3 = 7;
        };
        assert_eq!(run(&|c| { slow(c); c.more.mark(960, 960, Mark::Trim(128 << 20)); }), Cause::Trim);
        assert_eq!(run(&|c| { slow(c); c.more.mark(900, 1000, Mark::DiskHot("NM760".into())); }), Cause::DiskHot("NM760".into()));
        assert_eq!(run(&|c| { slow(c); c.more.mark(960, 960, Mark::OneDrive(7)); }), Cause::OneDrive);
        assert_eq!(run(&|c| slow(c)), Cause::SlowDisk);
    }

    #[test]
    fn fifth_round_causes_in_classification() {
        use crate::hitch_more::Mark;
        let run = |f: &dyn Fn(&mut Context)| {
            let mut ctx = Context::default();
            f(&mut ctx);
            classify((1000, 100.0), 0.0, 7, &ctx, 1.0, &|_| String::new())
        };
        assert_eq!(run(&|c| c.more.mark(990, 990, Mark::DeviceWake("HD Audio".into()))), Cause::DeviceWake("HD Audio".into()));
        assert_eq!(run(&|c| c.more.mark(500, 500, Mark::PowerSource(false))), Cause::PowerSource(false));
        assert_eq!(run(&|c| c.more.mark(700, 700, Mark::Hdcp(33))), Cause::Hdcp("PID 33".into()));
        assert_eq!(run(&|c| c.more.mark(700, 700, Mark::Hdcp(7))), Cause::Unknown);
        assert_eq!(run(&|c| c.more.mark(100, 100, Mark::SecureBoot)), Cause::SecureBoot);
        assert_eq!(run(&|c| c.more.mark(950, 960, Mark::GpuWake)), Cause::GpuWake);
        assert_eq!(run(&|c| c.more.dll(950, 7, "IMGSF50Filter_x64.dll".into())), Cause::SecurityModule("IMGSF50Filter_x64.dll".into()));
        // Wolny odczyt gry: wstrzymany dysk, budzenie dysku, dysk talerzowy (od 1,5 s).
        let slow = |c: &mut Context, ms: f32| {
            c.slow_read(990, ms, 1, 5);
            c.slow_io.last_mut().unwrap().3 = 7;
        };
        assert_eq!(run(&|c| { slow(c, 40.0); c.more.mark(950, 950, Mark::DiskPause); }), Cause::DiskPause);
        assert_eq!(run(&|c| { slow(c, 40.0); c.more.mark(800, 800, Mark::DiskWake); }), Cause::DiskWake);
        assert_eq!(run(&|c| { slow(c, 2000.0); c.more.has_hdd = true; }), Cause::DiskSpinUp);
        assert_eq!(run(&|c| { slow(c, 2000.0); }), Cause::SlowDisk);
    }

    #[test]
    fn more_causes_survive_the_history_file() {
        for c in [
            Cause::GpuSlow("thermal".into()),
            Cause::ECore,
            Cause::Flip(true),
            Cause::Started("a.exe (\\Task)".into()),
            Cause::DllLoad("b.dll".into()),
            Cause::DwmLate,
            Cause::GpuFrame,
            Cause::GpuSync,
            Cause::Stage("render".into()),
            Cause::VSync,
            Cause::MouseFlood,
            Cause::CoarseTimer,
            Cause::DeviceScan("steam.exe".into()),
            Cause::GameFrozen,
            Cause::Snapshot,
            Cause::AudioDevice(String::new()),
            Cause::Acpi("_GPE._L02".into()),
            Cause::MemoryAlloc,
            Cause::Usb("wake".into()),
            Cause::VramBudget,
            Cause::Capture,
            Cause::WifiScan,
            Cause::GamePriority("cpu".into()),
            Cause::TraceSession("x".into()),
            Cause::PowerChange("energy-saver".into()),
            Cause::CpuCap("thermal".into()),
            Cause::ThermalZone("TZ0".into()),
            Cause::IrqMoved("ndis.sys".into()),
            Cause::Profile("Eco".into()),
            Cause::LiveDump("141".into()),
            Cause::GarbageCollection(2),
            Cause::ModeRebuild,
            Cause::AdapterLock(String::new()),
            Cause::VramManager,
            Cause::Residency(true),
            Cause::VramFull,
            Cause::GpuAlloc,
            Cause::CodeIntegrity("a.dll".into()),
            Cause::RegistryWait,
            Cause::Pnp(String::new()),
            Cause::GpuPreempt,
            Cause::DwmChange,
            Cause::Mpo,
            Cause::CoreParking,
            Cause::Submit,
            Cause::DriverWork,
            Cause::FramePacing,
            Cause::BufferWait,
            Cause::EngineLog("unload".into()),
            Cause::Wmi("x".into()),
            Cause::ShaderCacheFull,
            Cause::UiLock(String::new()),
            Cause::Dns("a".into()),
            Cause::Trim,
            Cause::OneDrive,
            Cause::ServerSilent,
            Cause::GpuLowClock,
            Cause::DiskHot("d".into()),
            Cause::DeviceWake(String::new()),
            Cause::DiskWake,
            Cause::DiskSpinUp,
            Cause::DiskPause,
            Cause::PowerSource(true),
            Cause::Hdcp("x".into()),
            Cause::SecureBoot,
            Cause::GpuWake,
            Cause::WifiBtCoex,
            Cause::CcdHop,
            Cause::SecurityModule("x.dll".into()),
        ] {
            let json = serde_json::to_string(&c).unwrap();
            assert_eq!(serde_json::from_str::<Cause>(&json).unwrap(), c);
            assert!(!crate::fps_ui::cause_name(&c).is_empty());
        }
    }
}

/// Kto zajmował kartę w działającej grze: `TC_GAME=tunemark-win64 cargo test
/// gpu_busy_live -- --ignored --nocapture` (administrator).
#[cfg(all(test, windows))]
mod gpu_busy_live {
    #[test]
    #[ignore]
    fn gpu_busy_live() {
        let want = std::env::var("TC_GAME").unwrap_or_else(|_| "tunemark-win64".into());
        let pid = crate::game_watch::process_list().into_iter().find(|(_, p)| p.to_lowercase().contains(&want)).map(|(p, _)| p).expect("gra nie działa");
        let cpu = || {
            use windows::Win32::Foundation::FILETIME;
            use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
            let (mut a, mut b, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            // SAFETY: wskaźniki na zmienne lokalne.
            unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u) }.ok();
            let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 10_000.0;
            t(k) + t(u)
        };
        let t = super::Trace::start().expect("trace");
        let (secs, before) = (15.0, cpu());
        std::thread::sleep(std::time::Duration::from_secs_f64(secs));
        println!("procesor: {:.2} % rdzenia", (cpu() - before) / secs / 10.0);
        let c = t.collector.lock().unwrap();
        for (p, ms) in c.context.gpu.totals(pid).iter().take(6) {
            println!("{} ({p}): {:.1} % silnika gry", c.context.sched.name(*p), ms / secs / 10.0);
        }
        println!("przedziałów {}, zacięć {}, klatek {}", c.context.gpu.kept(), c.hitch_count(pid), c.frames(pid).len());
        for m in c.context.moments.iter().take(12) {
            println!("moment {:.0} ms {:?}", (m.to - m.from) as f64 * c.ms_per_tick, m.what);
        }
        println!("przyczyny {:?}", c.causes(pid, &|_| "sterownik".into()));
    }
}

#[cfg(all(test, windows))]
mod flow_live {
    /// Opóźnienie, szarpanie i ograniczenie na Tune Marku (administrator):
    /// `TC_ARGS="-ResX=640|-ResY=360|-windowed" cargo test fps_flow_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn fps_flow_live() {
        let args: Vec<String> = std::env::var("TC_ARGS").unwrap_or_default().split('|').map(str::to_owned).collect();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let mut trace = None;
        let t0 = std::time::Instant::now();
        let _ = crate::tunemark::run_blocking_with(&stop, std::time::Duration::from_secs(120), &args, || {
            let s = t0.elapsed().as_secs();
            if s >= 18 && trace.is_none() {
                trace = Some(super::Trace::start().expect("trace"));
            }
            if std::env::var("TC_MOUSE").is_ok() && trace.is_some() {
                use windows::Win32::UI::Input::KeyboardAndMouse::{mouse_event, MOUSEEVENTF_MOVE};
                for i in 0..20 {
                    // SAFETY: ruch kursora o piksel w tę i z powrotem.
                    unsafe { mouse_event(MOUSEEVENTF_MOVE, if i % 2 == 0 { 1 } else { -1 }, 0, 0, 0) };
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            stop.store(s >= 38, std::sync::atomic::Ordering::Relaxed);
        });
        let trace = trace.expect("Tune Mark skończył się za wcześnie");
        let c = trace.collector.lock().unwrap();
        for (pid, n) in c.counts() {
            let s = super::stats(c.frames(pid));
            println!("{pid}: {n} klatek, {:.0} FPS, płynność {:.2} ms, {:?}", s.avg, s.jitter_ms, c.limits(pid));
            println!("   rdzenie gry: {:?}", crate::irq::game_cpus().and_then(|cpus| c.context.sched.on_cores(pid, cpus, 1.0 / c.ms_per_tick)));
            println!("   {:?}", c.context.latency.summary(pid));
        }
    }
}

#[cfg(test)]
mod compiles_tests {
    use super::*;

    #[test]
    fn shader_compiles_per_game() {
        let mut c = Context::default();
        assert_eq!(c.compiles(7), None);
        c.pso(1000, 7, 1, true, 1.0);
        c.pso(1030, 7, 1, false, 1.0);
        c.pso(2000, 7, 2, true, 1.0);
        c.pso(2010, 7, 2, false, 1.0);
        c.pso(3000, 9, 1, true, 1.0);
        c.pso(3050, 9, 1, false, 1.0);
        c.looked_up(4000, 7, 10, 3);
        let got = c.compiles(7).unwrap();
        assert_eq!((got.count, got.cache_misses), (2, 3));
        assert!((got.total_ms - 40.0).abs() < 0.01 && (got.longest_ms - 30.0).abs() < 0.01);
        // Sama pamięć podręczna bez kompilacji też jest wynikiem (0 kompilacji).
        let mut d = Context::default();
        d.looked_up(10, 5, 4, 0);
        assert_eq!(d.compiles(5).map(|x| x.count), Some(0));
    }
}
