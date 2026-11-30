//! Silnik pamięci podręcznej: śledzi odczyty z wybranych dysków, wybiera
//! najczęściej czytane fragmenty plików i trzyma je w pamięci RAM.
//!
//! Dane trafiają do pamięci podręcznej Windows zwykłym, buforowanym odczytem
//! plików i są w niej odświeżane co kilka minut, żeby system nie usuwał ich
//! jako dawno nieużywanych. Program, który potem czyta taki plik, dostaje
//! dane z pamięci zamiast z dysku. Pliki nie są zmieniane ani blokowane, a
//! gdy innym programom brakuje pamięci, Windows sam zabiera ją z powrotem.
//!
//! Mapa odczytów jest zapisywana na dysku, więc po ponownym uruchomieniu
//! komputera te same dane wracają do pamięci, zanim będą potrzebne.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::heat::{FileStat, Map, Root, Stats, Tracker, CHUNK};
use crate::settings::Config;
use crate::sys::{self, Volume};

/// Długość okresu liczenia odczytów.
const EPOCH: Duration = Duration::from_secs(600);
/// Co ile mapa odczytów jest zapisywana na dysku.
const SAVE_EVERY: Duration = Duration::from_secs(300);
/// Najmniejsza liczba pamiętanych fragmentów (32 GB danych).
const MIN_TRACKED: usize = 32 << 10;
/// Liczba plików w zestawieniu.
const TOP: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Paused,
    /// Pierwsze wczytanie za tyle sekund.
    Waiting(u64),
    Loading {
        done: u64,
        total: u64,
    },
    Active,
}

impl Default for State {
    fn default() -> Self {
        State::Waiting(0)
    }
}

/// Ostatnie odświeżenie danych w pamięci.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refresh {
    pub bytes: u64,
    pub secs: f64,
    pub at: Instant,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub state: State,
    /// Śledzenie odczytów działa.
    pub tracing: bool,
    /// Dlaczego śledzenie nie działa.
    pub trace_error: Option<String>,
    pub ram_total: u64,
    pub ram_avail: u64,
    /// Limit użyty przy ostatnim odświeżeniu (ustawienie albo mniej, gdy
    /// brakuje wolnej pamięci).
    pub limit: u64,
    /// Dane wczytane do pamięci przy ostatnim odświeżeniu.
    pub cached: u64,
    /// Dane poznane (czytane kiedykolwiek) i liczba plików.
    pub tracked: u64,
    pub files: usize,
    pub stats: Stats,
    pub last: Option<Refresh>,
    pub top: Vec<FileStat>,
    pub volumes: Vec<Volume>,
}

enum Cmd {
    Config(Config),
    Refresh,
    Clear,
    Quit,
}

pub struct Engine {
    tx: Sender<Cmd>,
    status: Arc<Mutex<Status>>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Engine {
    /// `elevated` - program ma uprawnienia administratora (śledzenie
    /// odczytów); `first_load` - po jakim czasie pierwsze wczytanie.
    pub fn new(cfg: Config, elevated: bool, first_load: Duration, repaint: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (s, st) = (status.clone(), stop.clone());
        let worker = crate::spawn("engine", move || {
            Worker::new(cfg, elevated, first_load, s, st, Box::new(repaint)).run(rx);
        });
        Self { tx, status, stop, worker: Some(worker) }
    }

    /// Nowe ustawienia; trwające odświeżanie jest przerywane i zaczyna się
    /// od nowa z nowymi.
    pub fn set_config(&self, cfg: Config) {
        let _ = self.tx.send(Cmd::Config(cfg));
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn refresh_now(&self) {
        let _ = self.tx.send(Cmd::Refresh);
    }

    /// Zapomina wszystkie poznane dane.
    pub fn clear(&self) {
        let _ = self.tx.send(Cmd::Clear);
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn status(&self) -> Status {
        let mut s = self.status.lock().map(|s| s.clone()).unwrap_or_default();
        (s.ram_total, s.ram_avail) = sys::memory();
        s
    }


    /// Koniec programu: zapis mapy i zamknięcie sesji śledzenia.
    pub fn shutdown(&mut self) {
        if let Some(w) = self.worker.take() {
            let _ = self.tx.send(Cmd::Quit);
            self.stop.store(true, Ordering::Relaxed);
            let _ = w.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Wynik wczytywania fragmentów do pamięci.
#[derive(Debug, Default, PartialEq)]
pub struct Loaded {
    /// Fragmenty przeczytane w całości.
    pub done: Vec<(Arc<str>, Vec<u32>)>,
    /// Pliki, których już nie ma.
    pub missing: Vec<Arc<str>>,
    /// Pliki krótsze niż zapamiętane: pierwszy fragment za końcem pliku.
    pub shrunk: Vec<(Arc<str>, u32)>,
    pub bytes: u64,
}

/// Czyta fragmenty plików (buforowany odczyt - dane zostają w pamięci
/// podręcznej systemu). `progress` dostaje liczbę przeczytanych bajtów;
/// `false` z `go_on` przerywa.
pub fn load(plan: &[(Arc<str>, Vec<u32>)], progress: &mut dyn FnMut(u64), go_on: &dyn Fn() -> bool) -> Loaded {
    let mut out = Loaded::default();
    let mut buf = vec![0u8; CHUNK as usize];
    let mut reported = Instant::now();
    // Czy istnieje dysk pliku: po odłączeniu dysku jego dane zostają w mapie.
    let mut roots: HashMap<PathBuf, bool> = HashMap::new();
    'files: for (file, chunks) in plan {
        let path = Path::new(&**file);
        let mut f = match sys::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let root = path.ancestors().last().unwrap_or(path).to_path_buf();
                if *roots.entry(root.clone()).or_insert_with(|| root.exists()) {
                    out.missing.push(file.clone());
                }
                continue;
            }
            // Plik zajęty na wyłączność albo bez prawa odczytu - pomijamy.
            Err(_) => continue,
        };
        let Ok(size) = f.metadata().map(|m| m.len()) else { continue };
        let mut ok = Vec::new();
        let mut pos = u64::MAX;
        for &chunk in chunks {
            if !go_on() {
                if !ok.is_empty() {
                    out.done.push((file.clone(), ok));
                }
                break 'files;
            }
            let offset = chunk as u64 * CHUNK;
            if offset >= size {
                out.shrunk.push((file.clone(), chunk));
                break;
            }
            if pos != offset && f.seek(SeekFrom::Start(offset)).is_err() {
                break;
            }
            let want = CHUNK.min(size - offset) as usize;
            if f.read_exact(&mut buf[..want]).is_err() {
                break;
            }
            pos = offset + want as u64;
            out.bytes += want as u64;
            ok.push(chunk);
            if reported.elapsed() >= Duration::from_millis(200) {
                reported = Instant::now();
                progress(out.bytes);
            }
        }
        if !ok.is_empty() {
            out.done.push((file.clone(), ok));
        }
    }
    progress(out.bytes);
    out
}

struct Worker {
    cfg: Config,
    elevated: bool,
    tracker: Arc<Mutex<Tracker>>,
    status: Arc<Mutex<Status>>,
    stop: Arc<AtomicBool>,
    repaint: Box<dyn Fn() + Send>,
    state_path: PathBuf,
    volumes: Vec<Volume>,
    #[cfg(windows)]
    trace: Option<crate::etw::Trace>,
    /// Kiedy ponowić nieudane uruchomienie śledzenia.
    trace_retry: Instant,
    next_refresh: Instant,
    /// Pierwsze wczytanie jeszcze się nie odbyło.
    first: bool,
    epoch_at: Instant,
    saved_at: Instant,
    volumes_at: Instant,
    /// Kiedy ostatnio powstało zestawienie plików.
    top_at: Instant,
}

impl Worker {
    fn new(
        cfg: Config,
        elevated: bool,
        first_load: Duration,
        status: Arc<Mutex<Status>>,
        stop: Arc<AtomicBool>,
        repaint: Box<dyn Fn() + Send>,
    ) -> Self {
        let state_path = crate::settings::state_path();
        let now = Instant::now();
        let tracker = Arc::new(Mutex::new(Tracker::new(Map::load(&state_path), std::process::id())));
        Self {
            cfg,
            elevated,
            tracker,
            status,
            stop,
            repaint,
            state_path,
            volumes: Vec::new(),
            #[cfg(windows)]
            trace: None,
            trace_retry: now,
            next_refresh: now + first_load,
            first: true,
            epoch_at: now,
            saved_at: now,
            volumes_at: now,
            top_at: now,
        }
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        self.rescan_volumes();
        self.publish(true);
        'main: loop {
            // Flaga przerwania dotyczyła odświeżania, które właśnie się
            // skończyło; polecenia, które ją ustawiły, są już w kolejce.
            self.stop.store(false, Ordering::Relaxed);
            let mut wait = Duration::from_secs(1);
            loop {
                match rx.recv_timeout(wait) {
                    Ok(Cmd::Config(cfg)) => self.reconfigure(cfg),
                    Ok(Cmd::Refresh) => self.next_refresh = Instant::now(),
                    Ok(Cmd::Clear) => {
                        if let Ok(mut t) = self.tracker.lock() {
                            t.map.clear();
                            t.map.save(&self.state_path);
                        }
                        if let Ok(mut s) = self.status.lock() {
                            s.cached = 0;
                        }
                        self.publish(true);
                    }
                    Ok(Cmd::Quit) | Err(RecvTimeoutError::Disconnected) => break 'main,
                    Err(RecvTimeoutError::Timeout) => break,
                }
                // Pozostałe polecenia z kolejki bez czekania.
                wait = Duration::ZERO;
            }
            self.tick();
        }
        self.save();
    }

    fn reconfigure(&mut self, cfg: Config) {
        let scope = cfg.volumes_off != self.cfg.volumes_off || cfg.excluded != self.cfg.excluded;
        let limit = cfg.limit_gb != self.cfg.limit_gb;
        let resumed = self.cfg.paused && !cfg.paused;
        if cfg.paused && !self.cfg.paused {
            // Wstrzymane: danych nikt nie odświeża, więc nie liczą się jako
            // trzymane w pamięci.
            if let Ok(mut t) = self.tracker.lock() {
                t.map.mark_cached(&[]);
            }
            if let Ok(mut s) = self.status.lock() {
                s.cached = 0;
            }
        }
        self.cfg = cfg;
        if scope {
            self.apply_roots();
        }
        // Zmiana zakresu albo limitu: dane w pamięci dopasowujemy od razu.
        if (scope || limit || resumed) && !self.first {
            self.next_refresh = Instant::now();
        }
        self.publish(scope);
    }

    fn rescan_volumes(&mut self) {
        self.volumes_at = Instant::now();
        let volumes = sys::volumes();
        if volumes != self.volumes {
            self.volumes = volumes;
            self.apply_roots();
        }
    }

    /// Przekazuje do mapy obserwowane dyski i wyłączone foldery.
    fn apply_roots(&mut self) {
        let roots: Vec<Root> = self
            .volumes
            .iter()
            .filter(|v| self.cfg.volume_on(&v.letter))
            .map(|v| Root::new(&v.device, &v.letter))
            .collect();
        if let Ok(mut t) = self.tracker.lock() {
            t.configure(roots, &self.cfg.volumes_off, &self.cfg.excluded);
        }
    }

    fn watched(&self) -> bool {
        self.volumes.iter().any(|v| self.cfg.volume_on(&v.letter))
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if now.duration_since(self.epoch_at) >= EPOCH {
            self.epoch_at = now;
            if let Ok(mut t) = self.tracker.lock() {
                t.map.epoch += 1;
                t.map.dirty = true;
            }
        }
        if now.duration_since(self.volumes_at) >= Duration::from_secs(120) {
            self.rescan_volumes();
        }
        self.sync_trace(now);
        if !self.cfg.paused && now >= self.next_refresh {
            self.refresh();
        }
        if now.duration_since(self.saved_at) >= SAVE_EVERY {
            self.save();
        }
        self.publish(false);
    }

    /// Włącza albo wyłącza śledzenie odczytów zgodnie z ustawieniami.
    #[cfg(windows)]
    fn sync_trace(&mut self, now: Instant) {
        let want = self.elevated && !self.cfg.paused && self.watched();
        if !want {
            self.trace = None;
            return;
        }
        if self.trace.is_some() || now < self.trace_retry {
            return;
        }
        let error = match crate::etw::Trace::start(self.tracker.clone()) {
            Ok(t) => {
                self.trace = Some(t);
                None
            }
            Err(e) => {
                self.trace_retry = now + Duration::from_secs(60);
                Some(e)
            }
        };
        if let Ok(mut s) = self.status.lock() {
            s.trace_error = error;
        }
    }

    #[cfg(not(windows))]
    fn sync_trace(&mut self, now: Instant) {
        let _ = (self.elevated, self.watched(), self.trace_retry, now);
    }

    #[cfg(windows)]
    fn tracing(&self) -> bool {
        self.trace.is_some()
    }

    #[cfg(not(windows))]
    fn tracing(&self) -> bool {
        false
    }

    /// Wczytuje do pamięci najczęściej czytane fragmenty (albo odświeża te,
    /// które już w niej są).
    fn refresh(&mut self) {
        self.first = false;
        let (total, avail) = sys::memory();
        let limit = self.cfg.limit_bytes(total).min(sys::budget(total, avail));
        let plan = self.tracker.lock().map(|t| t.map.plan(limit)).unwrap_or_default();
        let goal = plan.iter().map(|(_, c)| c.len() as u64).sum::<u64>() * CHUNK;
        self.set_state(State::Loading { done: 0, total: goal });
        let started = Instant::now();
        let floor = sys::reserve(total) / 2;
        let stop = self.stop.clone();
        // Przerwanie poleceniem albo gdy programy zajęły pamięć z zapasu.
        let go_on = move || !stop.load(Ordering::Relaxed) && sys::memory().1 >= floor;
        let (status, repaint) = (self.status.clone(), &self.repaint);
        let loaded = load(
            &plan,
            &mut |done| {
                if let Ok(mut s) = status.lock() {
                    s.state = State::Loading { done, total: goal };
                }
                repaint();
            },
            &go_on,
        );
        let cached = loaded.done.iter().map(|(_, c)| c.len() as u64).sum::<u64>() * CHUNK;
        if let Ok(mut t) = self.tracker.lock() {
            for f in &loaded.missing {
                t.map.forget(f);
            }
            for (f, from) in &loaded.shrunk {
                t.map.truncate(f, *from);
            }
            t.map.mark_cached(&loaded.done);
        }
        let interrupted = self.stop.load(Ordering::Relaxed);
        // Przerwane poleceniem (nowe ustawienia) zaczyna się zaraz od nowa.
        let pause = if interrupted { Duration::from_secs(2) } else { Duration::from_secs(self.cfg.interval_min as u64 * 60) };
        self.next_refresh = Instant::now() + pause;
        if let Ok(mut s) = self.status.lock() {
            s.limit = limit;
            s.cached = cached;
            s.last = Some(Refresh { bytes: loaded.bytes, secs: started.elapsed().as_secs_f64(), at: Instant::now() });
        }
        self.publish(true);
    }

    fn set_state(&self, state: State) {
        if let Ok(mut s) = self.status.lock() {
            s.state = state;
        }
        (self.repaint)();
    }

    fn save(&mut self) {
        self.saved_at = Instant::now();
        let (total, _) = sys::memory();
        let keep = ((self.cfg.limit_bytes(total) / CHUNK) as usize * 4).max(MIN_TRACKED);
        if let Ok(mut t) = self.tracker.lock() {
            if t.map.dirty {
                t.map.prune(keep);
                t.map.save(&self.state_path);
            }
        }
    }

    /// Uzupełnia stan dla okna; `full` - także zestawienie plików.
    fn publish(&mut self, full: bool) {
        let now = Instant::now();
        let state = if self.cfg.paused {
            State::Paused
        } else if self.first {
            State::Waiting(self.next_refresh.saturating_duration_since(now).as_secs())
        } else {
            State::Active
        };
        let Ok(t) = self.tracker.lock() else { return };
        let Ok(mut s) = self.status.lock() else { return };
        // Zestawienie plików także co 15 s, gdy mapa się zmienia.
        let full = full || (t.map.dirty && now.duration_since(self.top_at) >= Duration::from_secs(15));
        let changed = s.state != state || s.stats != t.stats || full;
        s.state = state;
        s.tracing = self.tracing();
        if s.tracing {
            s.trace_error = None;
        }
        s.tracked = t.map.tracked_bytes();
        s.files = t.map.files();
        s.stats = t.stats;
        if full {
            s.top = t.map.top_files(TOP);
            s.volumes = self.volumes.clone();
        }
        drop((t, s));
        if full {
            self.top_at = now;
        }
        if changed {
            (self.repaint)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tunecache-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn load_reads_chunks_and_reports_changes() {
        let dir = temp("load");
        let big = dir.join("big.bin");
        // 2,5 fragmentu.
        std::fs::write(&big, vec![7u8; (2 * CHUNK + CHUNK / 2) as usize]).unwrap();
        let name = |p: &Path| -> Arc<str> { p.to_string_lossy().as_ref().into() };
        let (big, gone) = (name(&big), name(&dir.join("gone.bin")));
        let plan = vec![(big.clone(), vec![0, 2, 3, 9]), (gone.clone(), vec![0])];
        let mut last = 0;
        let out = load(&plan, &mut |d| last = d, &|| true);
        // Fragment 2 jest krótszy, 3 leży już za końcem pliku.
        assert_eq!(out.done, vec![(big.clone(), vec![0, 2])]);
        assert_eq!(out.bytes, CHUNK + CHUNK / 2);
        assert_eq!(last, out.bytes);
        assert_eq!(out.shrunk, vec![(big.clone(), 3)]);
        assert_eq!(out.missing, vec![gone]);
        // Przerwanie przed pierwszym odczytem.
        let out = load(&plan, &mut |_| {}, &|| false);
        assert_eq!((out.done.len(), out.bytes), (0, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
