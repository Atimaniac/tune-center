//! Mapa "ciepła" odczytów: które fragmenty plików (po 1 MiB) programy czytają
//! z wybranych dysków i jak często. Z niej powstaje lista danych trzymanych w
//! pamięci RAM - najczęściej i najświeżej czytane fragmenty, do limitu.
//!
//! Wynik fragmentu rośnie o 1 za każdy okres (10 minut pracy programu), w
//! którym był czytany, i maleje o połowę co `HALF_LIFE` okresów bez odczytu.
//! Dane czytane codziennie wygrywają więc z czytanymi raz, a dawno nieużywane
//! same ustępują miejsca nowym.

// Zdarzenia odczytów przychodzą tylko w Windows (ETW).
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Rozmiar fragmentu pliku.
pub const CHUNK: u64 = 1 << 20;
/// Po tylu okresach bez odczytu wynik fragmentu spada o połowę (ok. 83
/// godzin pracy komputera).
pub const HALF_LIFE: f32 = 500.0;
/// Fragmenty z wynikiem poniżej tej wartości są zapominane.
const MIN_RANK: f32 = 0.02;
/// Limit zapamiętanych obiektów plików (adresy w jądrze są używane ponownie,
/// a zamknięć plików nie śledzimy).
const MAX_OBJECTS: usize = 200_000;

fn decay(age: u32) -> f32 {
    0.5f32.powf(age as f32 / HALF_LIFE)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    /// Wynik w chwili ostatniego odczytu.
    pub score: f32,
    /// Okres ostatniego odczytu.
    pub last: u32,
    /// Fragment został wczytany do pamięci przy ostatnim odświeżeniu.
    pub cached: bool,
}

impl Cell {
    /// Wynik w okresie `now`.
    pub fn rank(&self, now: u32) -> f32 {
        self.score * decay(now.saturating_sub(self.last))
    }
}

/// Plik w zestawieniu najczęściej używanych.
#[derive(Clone, Debug, PartialEq)]
pub struct FileStat {
    pub path: String,
    /// Bajty poznane (czytane kiedykolwiek) i wczytane do pamięci.
    pub tracked: u64,
    pub cached: u64,
    /// Suma wyników fragmentów.
    pub rank: f32,
}

/// Postać zapisywana na dysku: plik -> (fragment, wynik, okres).
#[derive(Serialize, Deserialize, Default)]
struct Saved {
    version: u32,
    epoch: u32,
    files: BTreeMap<String, Vec<(u32, f32, u32)>>,
}

#[derive(Default)]
pub struct Map {
    /// Bieżący okres (rośnie co 10 minut pracy programu, także między
    /// uruchomieniami).
    pub epoch: u32,
    /// Ścieżka pliku (małe litery, "d:\...") -> fragment -> wynik.
    files: HashMap<Arc<str>, BTreeMap<u32, Cell>>,
    chunks: usize,
    /// Są zmiany do zapisania.
    pub dirty: bool,
}

impl Map {
    /// Odnotowuje odczyt fragmentu. Zwraca, czy fragment był w pamięci.
    pub fn touch(&mut self, file: &Arc<str>, chunk: u32) -> bool {
        let epoch = self.epoch;
        let cells = match self.files.get_mut(file) {
            Some(c) => c,
            None => self.files.entry(file.clone()).or_default(),
        };
        match cells.get_mut(&chunk) {
            Some(cell) => {
                if cell.last != epoch {
                    cell.score = cell.rank(epoch) + 1.0;
                    cell.last = epoch;
                    self.dirty = true;
                }
                cell.cached
            }
            None => {
                cells.insert(chunk, Cell { score: 1.0, last: epoch, cached: false });
                self.chunks += 1;
                self.dirty = true;
                false
            }
        }
    }

    #[cfg(test)]
    pub fn chunks(&self) -> usize {
        self.chunks
    }

    pub fn files(&self) -> usize {
        self.files.len()
    }

    /// Górne oszacowanie poznanych danych (ostatni fragment pliku bywa krótszy).
    pub fn tracked_bytes(&self) -> u64 {
        self.chunks as u64 * CHUNK
    }

    /// Fragmenty do trzymania w pamięci: najwyższe wyniki, najwyżej `limit`
    /// bajtów. Pliki posortowane po ścieżce, fragmenty rosnąco (odczyt z dysku
    /// talerzowego idzie wtedy po kolei).
    pub fn plan(&self, limit: u64) -> Vec<(Arc<str>, Vec<u32>)> {
        let max = (limit / CHUNK) as usize;
        if max == 0 {
            return Vec::new();
        }
        let now = self.epoch;
        let mut all: Vec<(f32, &Arc<str>, u32)> = self
            .files
            .iter()
            .flat_map(|(f, cells)| cells.iter().map(move |(c, cell)| (cell.rank(now), f, *c)))
            .collect();
        if all.len() > max {
            // Przy równych wynikach decyduje ścieżka i numer fragmentu, żeby
            // wybór nie zmieniał się między odświeżeniami.
            all.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then_with(|| (a.1, a.2).cmp(&(b.1, b.2))));
            all.truncate(max);
        }
        let mut by_file: BTreeMap<&Arc<str>, Vec<u32>> = BTreeMap::new();
        for (_, f, c) in all {
            by_file.entry(f).or_default().push(c);
        }
        by_file
            .into_iter()
            .map(|(f, mut chunks)| {
                chunks.sort_unstable();
                (f.clone(), chunks)
            })
            .collect()
    }

    /// Zapamiętuje, które fragmenty są teraz w pamięci (pozostałe przestają
    /// być liczone jako wczytane).
    pub fn mark_cached(&mut self, done: &[(Arc<str>, Vec<u32>)]) {
        for cells in self.files.values_mut() {
            for cell in cells.values_mut() {
                cell.cached = false;
            }
        }
        for (file, chunks) in done {
            if let Some(cells) = self.files.get_mut(file) {
                for c in chunks {
                    if let Some(cell) = cells.get_mut(c) {
                        cell.cached = true;
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub fn cached_bytes(&self) -> u64 {
        self.files.values().flat_map(|c| c.values()).filter(|c| c.cached).count() as u64 * CHUNK
    }

    /// Usuwa plik (skasowany z dysku).
    pub fn forget(&mut self, file: &str) {
        if let Some(cells) = self.files.remove(file) {
            self.chunks -= cells.len();
            self.dirty = true;
        }
    }

    /// Usuwa fragmenty pliku od numeru `from` (plik został skrócony).
    pub fn truncate(&mut self, file: &str, from: u32) {
        if let Some(cells) = self.files.get_mut(file) {
            let before = cells.len();
            cells.retain(|c, _| *c < from);
            self.chunks -= before - cells.len();
            self.dirty |= before != cells.len();
        }
    }

    /// Zostawia tylko pliki spełniające warunek (np. z nadal wybranych dysków).
    pub fn retain_files(&mut self, keep: impl Fn(&str) -> bool) {
        let before = self.files.len();
        self.files.retain(|f, _| keep(f));
        if self.files.len() != before {
            self.chunks = self.files.values().map(|c| c.len()).sum();
            self.dirty = true;
        }
    }

    pub fn clear(&mut self) {
        self.files.clear();
        self.chunks = 0;
        self.dirty = true;
    }

    /// Zapomina fragmenty o znikomym wyniku, a gdy mapa nadal ma więcej niż
    /// `max_chunks` fragmentów - także te o najniższych wynikach.
    pub fn prune(&mut self, max_chunks: usize) {
        let now = self.epoch;
        let mut cut = MIN_RANK;
        if self.chunks > max_chunks {
            let mut ranks: Vec<f32> = self.files.values().flat_map(|c| c.values()).map(|c| c.rank(now)).collect();
            let at = ranks.len() - max_chunks;
            ranks.select_nth_unstable_by(at, |a, b| a.total_cmp(b));
            cut = cut.max(ranks[at]);
        }
        let before = self.chunks;
        for cells in self.files.values_mut() {
            cells.retain(|_, c| c.cached || c.rank(now) >= cut);
        }
        self.files.retain(|_, c| !c.is_empty());
        self.chunks = self.files.values().map(|c| c.len()).sum();
        self.dirty |= self.chunks != before;
    }

    /// Pliki o najwyższej sumie wyników.
    pub fn top_files(&self, n: usize) -> Vec<FileStat> {
        let now = self.epoch;
        let mut all: Vec<FileStat> = self
            .files
            .iter()
            .map(|(f, cells)| FileStat {
                path: f.to_string(),
                tracked: cells.len() as u64 * CHUNK,
                cached: cells.values().filter(|c| c.cached).count() as u64 * CHUNK,
                rank: cells.values().map(|c| c.rank(now)).sum(),
            })
            .collect();
        all.sort_by(|a, b| b.rank.total_cmp(&a.rank).then_with(|| a.path.cmp(&b.path)));
        all.truncate(n);
        all
    }

    pub fn to_json(&self) -> String {
        let saved = Saved {
            version: 1,
            epoch: self.epoch,
            files: self
                .files
                .iter()
                .map(|(f, cells)| (f.to_string(), cells.iter().map(|(c, cell)| (*c, cell.score, cell.last)).collect()))
                .collect(),
        };
        serde_json::to_string(&saved).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Option<Self> {
        let saved: Saved = serde_json::from_str(text).ok()?;
        let mut map = Map { epoch: saved.epoch, ..Default::default() };
        for (file, cells) in saved.files {
            let cells: BTreeMap<u32, Cell> = cells
                .into_iter()
                .filter(|(_, score, _)| score.is_finite() && *score > 0.0)
                // Okres z przyszłości (uszkodzony plik) liczymy jak bieżący.
                .map(|(c, score, last)| (c, Cell { score, last: last.min(saved.epoch), cached: false }))
                .collect();
            if !cells.is_empty() {
                map.chunks += cells.len();
                map.files.insert(file.into(), cells);
            }
        }
        Some(map)
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|t| Self::from_json(&t)).unwrap_or_default()
    }

    /// Zapis przez plik tymczasowy, żeby przerwanie (wyłączenie komputera)
    /// nie zostawiło uciętego pliku.
    pub fn save(&mut self, path: &Path) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, self.to_json()).is_ok() && std::fs::rename(&tmp, path).is_ok() {
            self.dirty = false;
        }
    }
}

/// Fragmenty obejmujące odczyt `size` bajtów od `offset`, z liczbą bajtów
/// odczytu przypadającą na każdy.
fn spans(offset: u64, size: u64) -> impl Iterator<Item = (u32, u64)> {
    let end = offset.saturating_add(size);
    let first = offset / CHUNK;
    let last = end.saturating_sub(1).max(offset) / CHUNK;
    (first..=last.min(u32::MAX as u64)).map(move |c| {
        let (from, to) = ((c * CHUNK).max(offset), ((c + 1) * CHUNK).min(end));
        (c as u32, to.saturating_sub(from))
    })
}

/// Dysk obserwowany: ścieżka urządzenia i litera, małymi literami, obie z "\"
/// na końcu (np. `\device\harddiskvolume5\` i `d:\`).
#[derive(Clone, Debug, PartialEq)]
pub struct Root {
    pub device: String,
    pub letter: String,
}

impl Root {
    pub fn new(device: &str, letter: &str) -> Self {
        let norm = |s: &str| {
            let mut s = s.to_lowercase();
            if !s.ends_with('\\') {
                s.push('\\');
            }
            s
        };
        Self { device: norm(device), letter: norm(letter) }
    }
}

/// Pliki, których nie warto trzymać: plik wymiany i hibernacji oraz pliki
/// systemu plików (`$MFT`, `$Recycle.Bin`, `System Volume Information`).
fn system_file(rel: &str) -> bool {
    rel.starts_with('$')
        || rel.starts_with("system volume information\\")
        || matches!(rel, "pagefile.sys" | "hiberfil.sys" | "swapfile.sys" | "dumpstack.log.tmp")
}

/// Liczniki odczytów od startu programu.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// Bajty czytane przez programy z obserwowanych dysków.
    pub read: u64,
    /// Z tego bajty z fragmentów wczytanych do pamięci.
    pub hit: u64,
}

/// Odbiera zdarzenia odczytów (ze śledzenia systemowego) i prowadzi mapę.
#[derive(Default)]
pub struct Tracker {
    roots: Vec<Root>,
    /// Foldery wyłączone przez użytkownika (małe litery, z "\" na końcu).
    excluded: Vec<String>,
    own_pid: u32,
    /// Otwarte pliki: obiekt pliku w jądrze -> ścieżka.
    objects: HashMap<u64, Arc<str>>,
    pub map: Map,
    pub stats: Stats,
}

impl Tracker {
    pub fn new(map: Map, own_pid: u32) -> Self {
        Self { map, own_pid, ..Default::default() }
    }

    /// Ustawia obserwowane dyski i wyłączone foldery. Dane z dysków
    /// odznaczonych (`off`, litery "D:") i z wyłączonych folderów są
    /// zapominane; dane dysku chwilowo odłączonego zostają.
    pub fn configure(&mut self, roots: Vec<Root>, off: &[String], excluded: &[String]) {
        let prefix = |s: &String| Root::new("", s).letter;
        self.roots = roots;
        self.excluded = excluded.iter().map(prefix).collect();
        self.objects.clear();
        let dropped: Vec<String> = off.iter().map(prefix).chain(self.excluded.iter().cloned()).collect();
        self.map.retain_files(|f| !dropped.iter().any(|d| f.starts_with(d.as_str())));
    }

    /// Ścieżka z literą dysku dla ścieżki urządzenia, jeśli plik leży na
    /// obserwowanym dysku i nie jest wyłączony.
    fn resolve(&self, name: &str) -> Option<String> {
        let name = name.to_lowercase();
        let root = self.roots.iter().find(|r| name.starts_with(&r.device))?;
        let rel = &name[root.device.len()..];
        if rel.is_empty() || system_file(rel) {
            return None;
        }
        let path = format!("{}{rel}", root.letter);
        (!self.excluded.iter().any(|e| path.starts_with(e.as_str()))).then_some(path)
    }

    /// Otwarcie pliku. Własne odczyty programu (wczytywanie do pamięci) są
    /// pomijane.
    pub fn on_create(&mut self, pid: u32, object: u64, name: &str) {
        match self.resolve(name) {
            Some(path) if pid != self.own_pid => {
                if self.objects.len() >= MAX_OBJECTS {
                    self.objects.clear();
                }
                self.objects.insert(object, path.into());
            }
            // Adres obiektu mógł zostać użyty ponownie dla innego pliku.
            _ => {
                self.objects.remove(&object);
            }
        }
    }

    pub fn on_read(&mut self, object: u64, offset: u64, size: u64) {
        let Some(path) = self.objects.get(&object) else { return };
        for (chunk, bytes) in spans(offset, size) {
            self.stats.read += bytes;
            if self.map.touch(path, chunk) {
                self.stats.hit += bytes;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(s: &str) -> Arc<str> {
        s.into()
    }

    #[test]
    fn spans_split_a_read_into_chunks() {
        assert_eq!(spans(0, 1).collect::<Vec<_>>(), vec![(0, 1)]);
        assert_eq!(spans(CHUNK - 1, 2).collect::<Vec<_>>(), vec![(0, 1), (1, 1)]);
        assert_eq!(spans(3 * CHUNK, CHUNK).collect::<Vec<_>>(), vec![(3, CHUNK)]);
        assert_eq!(spans(5 * CHUNK, 0).collect::<Vec<_>>(), vec![(5, 0)]);
        assert_eq!(spans(CHUNK / 2, 2 * CHUNK).map(|s| s.1).sum::<u64>(), 2 * CHUNK);
    }

    #[test]
    fn score_counts_periods_and_decays() {
        let mut m = Map::default();
        let f = name(r"d:\a.bin");
        // Wiele odczytów w jednym okresie liczy się raz.
        for _ in 0..10 {
            m.touch(&f, 0);
        }
        assert_eq!(m.files[&f][&0].score, 1.0);
        m.epoch = 1;
        m.touch(&f, 0);
        let s = m.files[&f][&0].score;
        assert!(s > 1.99 && s < 2.0);
        // Po okresie połowicznego zaniku zostaje połowa.
        let cell = m.files[&f][&0];
        let half = cell.rank(1 + HALF_LIFE as u32);
        assert!((half - s / 2.0).abs() < 1e-3);
        assert_eq!(m.chunks(), 1);
    }

    #[test]
    fn plan_takes_hottest_chunks_within_limit() {
        let mut m = Map::default();
        let (a, b) = (name(r"d:\a.bin"), name(r"d:\b.bin"));
        for c in 0..4 {
            m.touch(&a, c);
        }
        m.touch(&b, 7);
        m.epoch = 1;
        // Drugi okres: b[7] i a[2] czytane ponownie.
        m.touch(&b, 7);
        m.touch(&a, 2);
        assert_eq!(m.plan(0), vec![]);
        assert_eq!(m.plan(2 * CHUNK), vec![(a.clone(), vec![2]), (b.clone(), vec![7])]);
        // Miejsce na trzy: do gorących dochodzi pierwszy z pozostałych.
        assert_eq!(m.plan(3 * CHUNK), vec![(a.clone(), vec![0, 2]), (b.clone(), vec![7])]);
        assert_eq!(m.plan(u64::MAX), vec![(a.clone(), vec![0, 1, 2, 3]), (b.clone(), vec![7])]);
    }

    #[test]
    fn cached_flags_and_hits() {
        let mut t = Tracker::new(Map::default(), 7);
        t.configure(vec![Root::new(r"\Device\HarddiskVolume5", "D:")], &[], &[r"D:\Temp".into()]);
        t.on_create(100, 1, r"\Device\HarddiskVolume5\Games\X\a.pak");
        t.on_create(100, 2, r"\Device\HarddiskVolume3\Windows\x.dll");
        t.on_create(100, 3, r"\Device\HarddiskVolume5\pagefile.sys");
        t.on_create(100, 4, r"\Device\HarddiskVolume5\$Extend\x");
        t.on_create(100, 5, r"\Device\HarddiskVolume5\Temp\x.tmp");
        // Własny proces nie jest zapisywany.
        t.on_create(7, 6, r"\Device\HarddiskVolume5\Games\X\b.pak");
        for object in 1..=6 {
            t.on_read(object, CHUNK / 2, CHUNK);
        }
        t.on_read(99, 0, 100);
        assert_eq!(t.map.files(), 1);
        assert_eq!(t.map.chunks(), 2);
        assert_eq!(t.stats, Stats { read: CHUNK, hit: 0 });

        let plan = t.map.plan(CHUNK);
        assert_eq!(plan, vec![(name(r"d:\games\x\a.pak"), vec![0])]);
        t.map.mark_cached(&plan);
        assert_eq!(t.map.cached_bytes(), CHUNK);
        t.on_read(1, 0, 2 * CHUNK);
        assert_eq!(t.stats, Stats { read: 3 * CHUNK, hit: CHUNK });
        let top = t.map.top_files(5);
        assert_eq!(top.len(), 1);
        assert_eq!((top[0].tracked, top[0].cached), (2 * CHUNK, CHUNK));

        // Ten sam adres obiektu dla pliku spoza dysku - poprzedni wpis znika.
        t.on_create(100, 1, r"\Device\HarddiskVolume3\other.bin");
        t.on_read(1, 10 * CHUNK, 1);
        assert_eq!(t.map.chunks(), 2);

        // Dysk chwilowo odłączony zachowuje dane; odznaczony je traci.
        t.configure(vec![Root::new(r"\Device\HarddiskVolume3", "C:")], &[], &[]);
        assert_eq!(t.map.chunks(), 2);
        t.configure(vec![Root::new(r"\Device\HarddiskVolume3", "C:")], &["d:".into()], &[]);
        assert_eq!(t.map.chunks(), 0);
    }

    #[test]
    fn prune_forget_truncate() {
        let mut m = Map::default();
        let (a, b) = (name(r"d:\a.bin"), name(r"d:\b.bin"));
        for c in 0..6 {
            m.touch(&a, c);
        }
        m.epoch = 1;
        m.touch(&b, 0);
        m.touch(&a, 5);
        // Limit 2: zostają dwa najwyższe wyniki (a[5] i b[0]).
        m.prune(2);
        assert_eq!(m.chunks(), 2);
        assert_eq!(m.plan(u64::MAX), vec![(a.clone(), vec![5]), (b.clone(), vec![0])]);
        m.truncate(&a, 5);
        assert_eq!(m.chunks(), 1);
        m.forget(&b);
        assert_eq!((m.chunks(), m.files()), (0, 1));
        // Dawno nieczytane fragmenty znikają same.
        m.touch(&a, 0);
        m.epoch += (HALF_LIFE * 8.0) as u32;
        m.prune(usize::MAX);
        assert_eq!((m.chunks(), m.files()), (0, 0));
    }

    #[test]
    fn json_round_trip() {
        let mut m = Map::default();
        let a = name(r"d:\a.bin");
        m.touch(&a, 3);
        m.epoch = 9;
        m.touch(&a, 3);
        m.touch(&a, 4);
        let back = Map::from_json(&m.to_json()).unwrap();
        assert_eq!(back.epoch, 9);
        assert_eq!(back.chunks(), 2);
        assert_eq!(back.files[&a], m.files[&a]);
        assert!(Map::from_json("{").is_none());
        // Okres z przyszłości nie daje wyniku większego niż zapisany.
        let odd = Map::from_json(r#"{"version":1,"epoch":2,"files":{"d:\\a":[[0,1.0,50],[1,-1.0,0]]}}"#).unwrap();
        assert_eq!(odd.chunks(), 1);
        assert_eq!(odd.files[&name(r"d:\a")][&0].rank(2), 1.0);
    }
}
