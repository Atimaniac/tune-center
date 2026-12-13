//! Test łącza pod obciążeniem („bufferbloat”): ile rośnie opóźnienie, gdy
//! ktoś w domu pobiera albo wysyła dane.
//!
//! Przez cały test co 50 ms pytane są dwa adresy (zwykłe echo ICMP): router
//! i serwer w internecie. W tym czasie `curl` najpierw nic nie robi, potem
//! pobiera, a potem wysyła puste dane do publicznego serwera testu prędkości
//! Cloudflare. Porównanie środkowych czasów pokazuje, czy opóźnienie rośnie i
//! po której stronie: w domu (router, Wi-Fi) czy za nim.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const HOST: &str = "https://speed.cloudflare.com";
const PING: [u8; 4] = [1, 1, 1, 1];
const EVERY: Duration = Duration::from_millis(50);
const TIMEOUT_MS: u32 = 500;
/// Najdłuższe pobieranie i wysyłanie (s); spokojna faza trwa `IDLE`.
pub const LOAD_SECS: u32 = 6;
const IDLE: Duration = Duration::from_secs(5);
/// Rozpędzanie transferu, którego pomiary się nie liczą.
const RAMP: Duration = Duration::from_millis(1000);
const STREAMS: usize = 4;
/// Wielkość jednego transferu i najwięcej danych w każdą stronę.
/// Serwer odrzuca pobranie 100 MB i większe, a przy zbyt wielu testach
/// blokuje adres na godzinę (429) - stąd mało danych na jeden test.
const FILE_MB: usize = 90;
pub const MAX_MB: usize = STREAMS * FILE_MB;

/// Czasy odpowiedzi jednego adresu w jednej fazie (ms; `None` - brak).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pings(pub Vec<Option<f32>>);

impl Pings {
    pub fn median(&self) -> Option<f32> {
        let mut v: Vec<f32> = self.0.iter().flatten().copied().collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied()
    }

    pub fn p95(&self) -> Option<f32> {
        let mut v: Vec<f32> = self.0.iter().flatten().copied().collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len().saturating_sub(1) * 95 / 100).copied()
    }

    /// Pytania bez odpowiedzi (%).
    pub fn lost(&self) -> f32 {
        if self.0.is_empty() {
            return 0.0;
        }
        100.0 * self.0.iter().filter(|p| p.is_none()).count() as f32 / self.0.len() as f32
    }
}

/// Wynik: fazy 0 - spokój, 1 - pobieranie, 2 - wysyłanie.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub router: [Pings; 3],
    pub internet: [Pings; 3],
    /// Megabity na sekundę.
    pub down: Option<f32>,
    pub up: Option<f32>,
}

impl Outcome {
    /// O ile ms rośnie środkowe opóźnienie w fazie `phase`.
    pub fn rise(pings: &[Pings; 3], phase: usize) -> Option<f32> {
        // Kilka odpowiedzi to za mało, żeby mówić o wzroście.
        if [0, phase].iter().any(|i| pings[*i].0.len() < 10) {
            return None;
        }
        Some((pings[phase].median()? - pings[0].median()?).max(0.0))
    }

    /// Gorsza z dwóch stron.
    pub fn worst(&self) -> Option<f32> {
        [1, 2].iter().filter_map(|p| Self::rise(&self.internet, *p)).reduce(f32::max)
    }
}

/// Suma bajtów z wyjścia curl (`-w "%{size_...}\n"` po każdym pliku).
fn bytes(text: &str) -> u64 {
    text.lines().filter_map(|l| l.trim().parse::<u64>().ok()).sum()
}

/// Serwer odmówił z powodu zbyt wielu testów (HTTP 429).
fn limited(error: &str) -> bool {
    error.ends_with("429")
}

/// Jeden transfer curl, który sam kończy się po `secs`; zwraca bajty.
fn one(upload: Option<&std::path::Path>, n: usize, secs: f32, stop: &AtomicBool) -> Result<u64, String> {
    use std::process::Stdio;
    let mut cmd = crate::update::curl();
    cmd.args(["-sS", "--fail", "--proto", "=https", "--connect-timeout", "4", "-H", "User-Agent: TuneCenter", "-o", "NUL", "--max-time"]).arg(format!("{secs:.1}"));
    match upload {
        None => cmd.args(["-w", "%{size_download}\\n"]).arg(format!("{HOST}/__down?bytes={}&n={n}", FILE_MB * 1_000_000)),
        Some(file) => {
            cmd.args(["-w", "%{size_upload}\\n", "-X", "POST", "-H", "Content-Type: application/octet-stream", "-T"]).arg(file);
            cmd.arg(format!("{HOST}/__up?n={n}"))
        }
    };
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| crate::trf!("nie udało się uruchomić curl ({e})", "could not run curl ({e})"))?;
    while matches!(child.try_wait(), Ok(None)) {
        if stop.load(Relaxed) {
            let _ = child.kill();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let sum = bytes(&String::from_utf8_lossy(&out.stdout));
    // 28: upłynął czas - tak ma się kończyć transfer na wolniejszym łączu.
    if sum == 0 && !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or_default().trim().to_owned());
    }
    Ok(sum)
}

/// Obciąża łącze `STREAMS` transferami naraz przez `LOAD_SECS` albo do
/// `MAX_MB`; zwraca Mb/s.
fn transfer(upload: Option<&std::path::Path>, stop: &AtomicBool) -> Result<f32, String> {
    let started = Instant::now();
    let count = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<(u64, Option<String>)> = std::thread::scope(|s| {
        let streams: Vec<_> = (0..STREAMS)
            .map(|_| {
                s.spawn(|| {
                    let mut sum = 0;
                    loop {
                        let left = LOAD_SECS as f32 - started.elapsed().as_secs_f32();
                        let n = count.fetch_add(1, Relaxed);
                        if left < 0.5 || stop.load(Relaxed) || n * FILE_MB >= MAX_MB {
                            return (sum, None);
                        }
                        match one(upload, n, left, stop) {
                            Ok(b) => sum += b,
                            Err(e) => return (sum, Some(e)),
                        }
                    }
                })
            })
            .collect();
        streams.into_iter().filter_map(|t| t.join().ok()).collect()
    });
    let sum: u64 = results.iter().map(|r| r.0).sum();
    if sum == 0 && !stop.load(Relaxed) {
        let error = results.into_iter().find_map(|r| r.1).filter(|e| !e.is_empty());
        if error.as_ref().is_some_and(|e| limited(e)) {
            return Err(crate::i18n::tr(
                "serwer Cloudflare ogranicza liczbę testów z jednego łącza; spróbuj ponownie za godzinę",
                "the Cloudflare server limits the number of tests from one connection; try again in an hour",
            )
            .to_owned());
        }
        return Err(error.unwrap_or_else(|| crate::i18n::tr("serwer testu nie odpowiedział", "the test server did not answer").to_owned()));
    }
    Ok(sum as f32 * 8.0 / 1e6 / started.elapsed().as_secs_f32().max(0.1))
}

/// Cały test; `phase` dostaje numer fazy (0-2). Trwa ok. 20 s.
#[cfg(windows)]
pub fn run(stop: &AtomicBool, phase: impl Fn(u8)) -> Result<Outcome, String> {
    // 255: odpowiedzi się nie liczą (rozpędzanie, przerwa).
    let now = Arc::new(AtomicU8::new(255));
    let end = Arc::new(AtomicBool::new(false));
    let collect = |address: Option<[u8; 4]>| {
        let found: Arc<Mutex<[Pings; 3]>> = Arc::default();
        let (out, now, end) = (found.clone(), now.clone(), end.clone());
        let thread = crate::spawn("net-test", move || {
            let Some(mut to) = (match address {
                Some(a) => crate::hitch_net::Router::to(a),
                None => crate::hitch_net::Router::open(),
            }) else {
                return;
            };
            while !end.load(Relaxed) {
                let (p, t) = (now.load(Relaxed), Instant::now());
                let ok = to.ask(TIMEOUT_MS);
                let ms = t.elapsed().as_secs_f32() * 1000.0;
                if let (Ok(mut o), true) = (out.lock(), p < 3 && now.load(Relaxed) == p) {
                    o[p as usize].0.push(ok.then_some(ms));
                }
                std::thread::sleep(EVERY.saturating_sub(t.elapsed()));
            }
        });
        (found, thread)
    };
    let (router, t1) = collect(None);
    let (internet, t2) = collect(Some(PING));
    let pause = |d: Duration| {
        let t = Instant::now();
        while t.elapsed() < d && !stop.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let mut out = Outcome::default();
    phase(0);
    now.store(0, Relaxed);
    pause(IDLE);
    now.store(255, Relaxed);
    let file = std::env::temp_dir().join(format!("tunecenter-net-test-{}.bin", std::process::id()));
    let mut error = None;
    for p in [1u8, 2] {
        if stop.load(Relaxed) || error.is_some() {
            break;
        }
        if p == 2 {
            // Same zera; plik bez zapisywania całości na dysk.
            if let Err(e) = std::fs::File::create(&file).and_then(|f| f.set_len(FILE_MB as u64 * 1_000_000)) {
                error = Some(e.to_string());
                break;
            }
        }
        phase(p);
        let ramp = {
            let now = now.clone();
            crate::spawn("net-ramp", move || {
                std::thread::sleep(RAMP);
                // Transfer mógł się już skończyć (błąd) - wtedy nic nie liczymy.
                let _ = now.compare_exchange(255, p, Relaxed, Relaxed);
            })
        };
        let speed = transfer((p == 2).then_some(file.as_path()), stop);
        now.store(254, Relaxed);
        let _ = ramp.join();
        now.store(255, Relaxed);
        match speed {
            Ok(v) if p == 1 => out.down = Some(v),
            Ok(v) => out.up = Some(v),
            Err(e) => error = Some(e),
        }
        // Kolejka w routerze musi się opróżnić.
        pause(Duration::from_millis(1500));
    }
    let _ = std::fs::remove_file(&file);
    end.store(true, Relaxed);
    let _ = (t1.join(), t2.join());
    if let Some(e) = error {
        return Err(e);
    }
    out.router = router.lock().map(|v| v.clone()).unwrap_or_default();
    out.internet = internet.lock().map(|v| v.clone()).unwrap_or_default();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rise_under_load() {
        let p = |ms: f32, lost: usize| Pings((0..50).map(|i| (i >= lost).then_some(ms + (i % 3) as f32)).collect());
        let o = Outcome { router: [p(1.0, 0), p(1.0, 0), p(2.0, 0)], internet: [p(10.0, 0), p(45.0, 5), p(130.0, 0)], down: Some(300.0), up: Some(50.0) };
        assert_eq!(Outcome::rise(&o.internet, 1), Some(35.0));
        assert_eq!((o.worst(), Outcome::rise(&o.router, 2)), (Some(120.0), Some(1.0)));
        assert_eq!((o.internet[1].lost(), o.internet[0].lost()), (10.0, 0.0));
        assert_eq!(Outcome::default().worst(), None);
        assert_eq!(Pings(vec![None; 4]).median(), None);
    }

    /// Prawdziwe łącze (pobiera i wysyła dane):
    /// `cargo test net_under_load_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn net_under_load_live() {
        let o = run(&AtomicBool::new(false), |p| println!("faza {p}")).unwrap();
        for i in 0..3 {
            let (n, r) = (&o.internet[i], &o.router[i]);
            println!("{i}: internet {:?}/{:?} ms, brak {:.0} % z {}; router {:?}/{:?} ms, brak {:.0} %", n.median(), n.p95(), n.lost(), n.0.len(), r.median(), r.p95(), r.lost());
        }
        println!("{:?} / {:?} Mb/s", o.down, o.up);
    }

    #[test]
    fn curl_output() {
        assert_eq!(bytes("25000000\n1234\n\nx\n"), 25_001_234);
        assert_eq!(bytes(""), 0);
        assert!(limited("curl: (22) The requested URL returned error: 429") && !limited("curl: (6) Could not resolve host"));
    }
}
