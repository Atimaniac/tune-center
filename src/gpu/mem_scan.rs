//! Szukanie offsetu pamięci karty NVIDIA po przepustowości.
//!
//! Pamięci GDDR6X i GDDR7 przy zbyt wysokim zegarze nie psują od razu danych:
//! wykrywają błąd transferu i go powtarzają. Karta działa, ale wolniej - więc
//! najwyższy zegar bez błędów nie jest najlepszy. Dla kolejnych offsetów
//! program mierzy czystą przepustowość (kopiowanie dużych buforów na karcie)
//! i sprawdza pamięć testem błędów (`hwtest::vram`). Zaleca najniższy offset, przy
//! którym przepustowość jest już w granicach 0,5 % najlepszej - dalej rośnie
//! tylko ryzyko. Po teście karta wraca do offsetu sprzed niego.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::backend::{Backend, Domain};
use crate::hwtest::vram;

/// Przepustowość w granicach tylu procent najlepszej to „tyle samo”.
const TOLERANCE: f32 = 0.005;
/// Ile kroków z rzędu wyraźnie wolniej od najlepszego kończy szukanie.
const SLOWER_STEPS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Quick,
    Thorough,
}

impl Mode {
    /// Czas szukania błędów na jeden offset.
    pub fn each(self) -> Duration {
        Duration::from_secs(if self == Mode::Quick { 20 } else { 60 })
    }
}

/// Ocena kroku na tle całego szukania.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    Pass,
    /// Bez błędów, ale nie szybciej niż przy niższym zalecanym offsecie.
    NoGain,
    /// Bez błędów, ale wolniej: pamięć powtarza transfery.
    Slower,
    Errors,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub offset_mhz: i32,
    /// Przepustowość kopiowania (GB/s, odczyt + zapis).
    pub bandwidth: f32,
    /// Błędne słowa w teście pamięci.
    pub errors: u64,
    /// Krok nie dał wyniku (awaria sterownika, błąd testu).
    pub failed: Option<String>,
    /// Zegar pamięci (MHz) i jej temperatura zaraz po pomiarze przepustowości.
    #[serde(default)]
    pub clock_mhz: Option<f32>,
    #[serde(default)]
    pub temp_c: Option<f32>,
}

impl Step {
    fn ok(&self) -> bool {
        self.failed.is_none() && self.errors == 0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    pub steps: Vec<Step>,
    /// Offset sprawdzany teraz.
    pub testing: Option<i32>,
    /// Offset sprzed testu (przywracany na końcu).
    pub original: i32,
    pub recommended: Option<i32>,
    pub max_mhz: i32,
    /// Najwięcej kroków, ile może zrobić ten test.
    pub planned: usize,
    /// Przerwany przez użytkownika.
    pub stopped: bool,
}

/// Offsety do sprawdzenia: rzadziej do +2000 MHz, dalej gęściej, do granicy
/// sterownika. Offset ustawiony teraz jest wśród nich zawsze.
pub fn plan(max_mhz: i32, current: i32, mode: Mode) -> Vec<i32> {
    let (coarse, fine) = if mode == Mode::Quick { (500, 250) } else { (250, 125) };
    let mut out: Vec<i32> = (0..=2000).step_by(coarse).chain((2000 + fine as i32..=max_mhz).step_by(fine)).filter(|o| *o <= max_mhz).collect();
    if current > 0 && current <= max_mhz {
        out.push(current);
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn best(steps: &[Step]) -> f32 {
    steps.iter().take_while(|s| s.ok()).map(|s| s.bandwidth).fold(0.0, f32::max)
}

pub fn verdict(p: &Progress, s: &Step) -> Verdict {
    match p.recommended {
        _ if s.failed.is_some() => Verdict::Failed,
        _ if s.errors > 0 => Verdict::Errors,
        Some(r) if s.offset_mhz > r && s.bandwidth < best(&p.steps) * (1.0 - TOLERANCE) => Verdict::Slower,
        Some(r) if s.offset_mhz > r => Verdict::NoGain,
        _ => Verdict::Pass,
    }
}

/// Zalecany offset: najniższy bez błędów, którego przepustowość jest w
/// granicach `TOLERANCE` najlepszej ze stabilnych kroków przed pierwszym błędem.
pub fn recommend(steps: &[Step]) -> Option<i32> {
    let best = best(steps);
    if best <= 0.0 {
        return None;
    }
    steps.iter().take_while(|s| s.ok()).find(|s| s.bandwidth >= best * (1.0 - TOLERANCE)).map(|s| s.offset_mhz)
}

/// Koniec szukania: błąd albo kilka kroków z rzędu wyraźnie wolniej od najlepszego.
pub fn finished(steps: &[Step]) -> bool {
    if steps.last().is_some_and(|s| !s.ok()) {
        return true;
    }
    let best = steps.iter().map(|s| s.bandwidth).fold(0.0f32, f32::max);
    steps.len() > SLOWER_STEPS && steps.iter().rev().take(SLOWER_STEPS).all(|s| s.bandwidth < best * (1.0 - TOLERANCE))
}

/// Przepustowość kopiowania na karcie (GB/s): mediana kilku pomiarów.
#[cfg(windows)]
pub fn bandwidth() -> Result<f32, String> {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
    use windows::Win32::Graphics::Direct3D11::*;
    const SIZE: u32 = 512 << 20;
    const COPIES: u32 = 20;
    let fail = |what: &str, e: windows::core::Error| format!("{what}: {e}");
    let (adapter, ..) = crate::shaders::pick_adapter()?;
    // SAFETY: zwykłe wywołania D3D11 na obiektach żyjących do końca funkcji.
    unsafe {
        let (mut dev, mut ctx) = (None, None);
        D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))
            .map_err(|e| fail("D3D11CreateDevice", e))?;
        let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.ok_or("D3D11")?, ctx.ok_or("D3D11")?);
        let buffer = |desc: &D3D11_BUFFER_DESC| -> Result<ID3D11Buffer, String> {
            let mut b = None;
            dev.CreateBuffer(desc, None, Some(&mut b)).map_err(|e| fail("bufor", e))?;
            b.ok_or_else(|| "bufor".to_owned())
        };
        let big = D3D11_BUFFER_DESC { ByteWidth: SIZE, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_UNORDERED_ACCESS.0 as u32, MiscFlags: D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS.0 as u32, ..Default::default() };
        let (a, b) = (buffer(&big)?, buffer(&big)?);
        let probe = buffer(&D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() })?;
        // Czeka na koniec całej pracy karty: odczyt drobnego fragmentu po kopiach.
        let wait = || -> Result<(), String> {
            let src = D3D11_BOX { left: 0, top: 0, front: 0, right: 16, bottom: 1, back: 1 };
            ctx.CopySubresourceRegion(&probe, 0, 0, 0, 0, &b, 0, Some(&src));
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&probe, 0, D3D11_MAP_READ, 0, Some(&mut map)).map_err(|e| fail("odczyt", e))?;
            ctx.Unmap(&probe, 0);
            dev.GetDeviceRemovedReason().map_err(|e| fail("karta", e))
        };
        // Rozgrzanie: karta (i plan oszczędny poza grą) potrzebuje kilku sekund
        // ciągłej pracy, żeby pamięć weszła na pełny zegar.
        let warm = std::time::Instant::now();
        while warm.elapsed() < std::time::Duration::from_secs(4) {
            for _ in 0..COPIES {
                ctx.CopyResource(&b, &a);
            }
            wait()?;
        }
        let mut runs = Vec::new();
        for _ in 0..7 {
            let t = std::time::Instant::now();
            for i in 0..COPIES {
                if i % 2 == 0 {
                    ctx.CopyResource(&b, &a);
                } else {
                    ctx.CopyResource(&a, &b);
                }
            }
            wait()?;
            let secs = t.elapsed().as_secs_f64();
            // Każda kopia czyta i zapisuje cały bufor.
            runs.push((2.0 * SIZE as f64 * COPIES as f64 / secs / 1e9) as f32);
        }
        runs.sort_by(f32::total_cmp);
        Ok(runs[runs.len() / 2])
    }
}

#[cfg(not(windows))]
pub fn bandwidth() -> Result<f32, String> {
    Err("Windows".into())
}

/// Plik z badanym offsetem i offsetem sprzed testu: zostaje, gdy komputer się
/// zawiesi albo program zniknie w trakcie testu.
fn marker() -> Option<std::path::PathBuf> {
    super::data_file("gpu-mem-scan.pending")
}

fn parse_marker(text: &str) -> Option<(i32, i32)> {
    let (at, original) = text.trim().split_once(' ')?;
    Some((at.parse().ok()?, original.parse().ok()?))
}

fn mark(at: i32, original: i32) {
    use std::io::Write;
    let Some(mut f) = marker().and_then(|m| std::fs::File::create(m).ok()) else { return };
    let _ = write!(f, "{at} {original}");
    // Przy zawieszeniu komputera niezapisany bufor by przepadł.
    let _ = f.sync_all();
}

/// Offset, przy którym urwał się poprzedni test, i offset sprzed niego.
pub fn interrupted() -> Option<(i32, i32)> {
    parse_marker(&std::fs::read_to_string(marker()?).ok()?)
}

pub fn forget() {
    if let Some(m) = marker() {
        let _ = std::fs::remove_file(m);
    }
}

fn no_driver() -> String {
    crate::i18n::tr("brak sterownika karty NVIDIA", "no NVIDIA graphics driver").to_owned()
}

/// Karta na czas testu: pamięta offset i krzywą sprzed niego.
struct Card {
    b: Box<dyn Backend>,
    original: i32,
    max: i32,
    curve: Vec<(usize, i32)>,
}

fn deltas(b: &mut dyn Backend) -> Vec<(usize, i32)> {
    b.curve(0).map(|c| c.iter().map(|p| (p.index, p.delta_khz)).collect()).unwrap_or_default()
}

impl Card {
    fn open() -> Result<Self, String> {
        let mut b = super::load_drivers().ok_or_else(no_driver)?;
        let mem = b.offsets(0)?.mem.ok_or_else(|| crate::i18n::tr("sterownik nie pozwala zmieniać zegara pamięci", "the driver does not allow changing the memory clock").to_owned())?;
        let curve = deltas(b.as_mut());
        Ok(Self { b, original: mem.value_khz / 1000, max: mem.max_khz / 1000, curve })
    }

    fn set(&mut self, offset: i32) -> Result<(), String> {
        mark(offset, self.original);
        self.b.set_offset(0, Domain::Memory, offset * 1000)?;
        std::thread::sleep(Duration::from_secs(1));
        Ok(())
    }

    /// Po awarii sterownik mógł się zrestartować.
    fn reopen(&mut self) -> Result<(), String> {
        std::thread::sleep(Duration::from_secs(10));
        self.b = super::load_drivers().ok_or_else(no_driver)?;
        Ok(())
    }

    /// Ustawienia sprzed testu (krzywa tylko wtedy, gdy się zmieniła).
    fn restore(&mut self) -> Result<(), String> {
        let khz = self.original * 1000;
        let mut done = self.b.set_offset(0, Domain::Memory, khz);
        if done.is_err() {
            done = self.reopen().and_then(|()| self.b.set_offset(0, Domain::Memory, khz));
        }
        done.map_err(|e| crate::trf!("nie udało się przywrócić offsetu {:+} MHz: {e}", "could not restore the {:+} MHz offset: {e}", self.original))?;
        if !self.curve.is_empty() && deltas(self.b.as_mut()) != self.curve {
            self.b.set_curve(0, &self.curve)?;
        }
        forget();
        Ok(())
    }
}

/// Szuka offsetu: dla każdego z `plan` ustawia offset, szuka błędów pamięci
/// i mierzy przepustowość. Na końcu przywraca offset i krzywą sprzed testu.
pub fn run(mode: Mode, stop: &AtomicBool, progress: impl Fn(&Progress)) -> Result<Progress, String> {
    let _busy = vram::Busy::take()?;
    let mut card = Card::open()?;
    let mut todo = plan(card.max, card.original, mode);
    let mut p = Progress { original: card.original, max_mhz: card.max, planned: todo.len(), ..Default::default() };
    while !todo.is_empty() {
        let offset = todo.remove(0);
        p.testing = Some(offset);
        progress(&p);
        let step = (|| -> Result<Step, String> {
            card.set(offset)?;
            // Najpierw test błędów (rozgrzewa kartę), zaraz po nim przepustowość.
            let check = vram::run(mode.each(), stop, false, |_| {})?;
            let bandwidth = if stop.load(Relaxed) { 0.0 } else { bandwidth()? };
            let m = card.b.monitor(0);
            Ok(Step { offset_mhz: offset, bandwidth, errors: check.errors, failed: None, clock_mhz: m.mem_mhz, temp_c: m.details.mem_temp_c })
        })();
        let step = step.unwrap_or_else(|e| Step { offset_mhz: offset, bandwidth: 0.0, errors: 0, failed: Some(e), clock_mhz: None, temp_c: None });
        // Krok urwany przyciskiem nie jest wynikiem - chyba że znalazł błąd.
        p.stopped = stop.load(Relaxed);
        if p.stopped && step.ok() {
            break;
        }
        let failed = step.failed.is_some();
        p.steps.push(step);
        p.recommended = recommend(&p.steps);
        progress(&p);
        if failed && card.reopen().is_err() {
            break;
        }
        if p.stopped {
            break;
        }
        todo = remaining(&p.steps, todo, p.original);
    }
    p.testing = None;
    card.restore()?;
    progress(&p);
    Ok(p)
}

/// Co jeszcze sprawdzić: po błędzie nic, po spadku przepustowości tylko
/// offset, na którym karta pracuje na co dzień.
fn remaining(steps: &[Step], mut todo: Vec<i32>, original: i32) -> Vec<i32> {
    if steps.last().is_some_and(|s| !s.ok()) {
        todo.clear();
    } else if finished(steps) {
        todo.retain(|o| *o == original);
    }
    todo
}

/// Dłuższy test błędów przy jednym offsecie; potem wraca offset sprzed testu.
pub fn confirm(offset: i32, limit: Duration, stop: &AtomicBool, progress: impl Fn(&vram::Progress)) -> Result<vram::Progress, String> {
    let _busy = vram::Busy::take()?;
    let mut card = Card::open()?;
    let result = card.set(offset).and_then(|()| vram::run(limit, stop, false, progress));
    if result.is_err() {
        // Najpierw przywrócenie, dopiero potem komunikat o awarii.
        let _ = card.reopen();
    }
    card.restore()?;
    let p = result?;
    // Przerwany test bez błędów niczego nie potwierdza.
    if stop.load(Relaxed) && p.errors == 0 {
        return Ok(vram::Progress::default());
    }
    Ok(p)
}

/// Tryb demo: wymyślone wyniki, bez dotykania karty.
pub fn demo(mode: Mode, pause: Duration, stop: &AtomicBool, progress: impl Fn(&Progress)) -> Progress {
    let offsets = plan(2000, 0, mode);
    let mut p = Progress { max_mhz: 2000, planned: offsets.len(), ..Default::default() };
    for o in offsets {
        if stop.load(Relaxed) {
            p.stopped = true;
            break;
        }
        p.testing = Some(o);
        progress(&p);
        std::thread::sleep(pause);
        let x = o as f32;
        let bandwidth = if x <= 1400.0 { 598.0 + x * 0.05 } else { 668.0 - (x - 1400.0) * 0.02 };
        p.steps.push(Step { offset_mhz: o, bandwidth, errors: 0, failed: None, clock_mhz: Some(7000.0 + x), temp_c: Some(58.0 + x / 250.0) });
        p.recommended = recommend(&p.steps);
        progress(&p);
        if finished(&p.steps) {
            break;
        }
    }
    p.testing = None;
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(offset_mhz: i32, bandwidth: f32, errors: u64) -> Step {
        Step { offset_mhz, bandwidth, errors, failed: None, clock_mhz: None, temp_c: None }
    }

    #[test]
    fn plan_follows_the_driver_limit() {
        assert_eq!(plan(3000, 0, Mode::Quick), vec![0, 500, 1000, 1500, 2000, 2250, 2500, 2750, 3000]);
        assert_eq!(plan(1200, 0, Mode::Quick), vec![0, 500, 1000]);
        assert_eq!(plan(2300, 0, Mode::Thorough), vec![0, 250, 500, 750, 1000, 1250, 1500, 1750, 2000, 2125, 2250]);
    }

    #[test]
    fn current_offset_is_always_planned() {
        assert_eq!(plan(3000, 2800, Mode::Quick), vec![0, 500, 1000, 1500, 2000, 2250, 2500, 2750, 2800, 3000]);
        assert_eq!(plan(1000, 500, Mode::Quick), vec![0, 500, 1000]);
        // Ujemny i spoza zakresu sterownika: bez zmian.
        assert_eq!(plan(1000, -200, Mode::Quick), vec![0, 500, 1000]);
        assert_eq!(plan(1000, 1500, Mode::Quick), vec![0, 500, 1000]);
    }

    #[test]
    fn after_a_slowdown_only_the_current_offset_is_left() {
        let slow = [s(0, 500.0, 0), s(500, 600.0, 0), s(1000, 580.0, 0), s(1500, 570.0, 0)];
        assert_eq!(remaining(&slow, vec![2000, 2250, 2800], 2800), vec![2800]);
        assert_eq!(remaining(&slow, vec![2000], 0), Vec::<i32>::new());
        assert_eq!(remaining(&slow[..2], vec![1000, 2800], 2800), vec![1000, 2800]);
        // Po błędzie wyższych offsetów nie ruszamy, także bieżącego.
        assert_eq!(remaining(&[s(0, 500.0, 0), s(500, 520.0, 1)], vec![2800], 2800), Vec::<i32>::new());
    }

    #[test]
    fn verdicts() {
        let failed = Step { failed: Some("TDR".into()), ..s(3000, 0.0, 0) };
        let steps = vec![s(0, 598.0, 0), s(2250, 684.0, 0), s(2500, 687.0, 0), s(2800, 671.0, 0), failed];
        let p = Progress { recommended: recommend(&steps), steps, ..Default::default() };
        let all: Vec<_> = p.steps.iter().map(|s| verdict(&p, s)).collect();
        assert_eq!(p.recommended, Some(2250));
        assert_eq!(all, [Verdict::Pass, Verdict::Pass, Verdict::NoGain, Verdict::Slower, Verdict::Failed]);
        assert_eq!(verdict(&p, &s(2900, 690.0, 2)), Verdict::Errors);
    }

    #[test]
    fn marker_text() {
        assert_eq!(parse_marker("3000 2800\n"), Some((3000, 2800)));
        assert_eq!(parse_marker(""), None);
        assert_eq!(parse_marker("x 1"), None);
    }

    #[test]
    fn lowest_offset_near_the_best_bandwidth() {
        let steps = [s(0, 500.0, 0), s(1000, 560.0, 0), s(2000, 600.0, 0), s(2500, 602.0, 0), s(3000, 590.0, 0)];
        // 600 jest w granicach 0,5 % od 602.
        assert_eq!(recommend(&steps), Some(2000));
        // Błąd odcina dalsze kroki, nawet szybsze.
        let steps = [s(0, 500.0, 0), s(1000, 560.0, 0), s(1500, 580.0, 3), s(2000, 620.0, 0)];
        assert_eq!(recommend(&steps), Some(1000));
        assert_eq!(recommend(&[]), None);
    }

    #[test]
    fn search_stops_on_errors_or_falling_bandwidth() {
        assert!(!finished(&[s(0, 500.0, 0), s(500, 520.0, 0)]));
        assert!(finished(&[s(0, 500.0, 0), s(500, 520.0, 1)]));
        assert!(finished(&[s(0, 500.0, 0), s(500, 600.0, 0), s(1000, 580.0, 0), s(1500, 570.0, 0)]));
        assert!(!finished(&[s(0, 500.0, 0), s(500, 600.0, 0), s(1000, 580.0, 0)]));
        let failed = Step { failed: Some("TDR".into()), ..s(500, 0.0, 0) };
        assert!(finished(&[s(0, 500.0, 0), failed]));
    }
}
