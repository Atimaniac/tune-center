//! Dodatkowe źródła przyczyn zacięć w pomiarze FPS, zbierane co pół sekundy
//! w osobnym wątku (zdarzenia ETW obsługuje `fps`):
//!
//! - powód ograniczenia procesora: Intel - rejestr 0x64F
//!   (MSR_CORE_PERF_LIMIT_REASONS: temperatura, PL1, PL2, prąd), AMD - tabela
//!   PM (PPT, TDC, EDC wobec limitów) i temperatura Tctl wobec jej limitu;
//!   oba przez PawnIO, tylko odczyt,
//! - pamięć: wolny RAM i zajęcie pamięci wirtualnej (GlobalMemoryStatusEx),
//! - procesy: czas procesora każdego procesu i lista wątków
//!   (NtQuerySystemInformation) - programy zajmujące procesor, programy w tle
//!   znane z powodowania zacięć (`hitch_apps`) i przypisanie długich odczytów
//!   z dysku do gry,
//! - dziennik Windows: ostrzeżenia i błędy sprzętu, sterowników karty i
//!   dysków, pamięci oraz programów zapisane w trakcie pomiaru.
//!
//! Niczego nie zmienia w systemie. Każde źródło jest opcjonalne: gdy któregoś
//! nie da się otworzyć, pomiar działa bez niego.

use std::collections::HashMap;

use crate::cpu::amd::Layout;
use crate::fps::{Hog, Limit, LogEntry};

/// Odstęp między odczytami.
pub const PERIOD_MS: u64 = 500;
/// Co ile odczytów sprawdzany jest dziennik Windows (5 s).
const LOG_EVERY: u32 = 10;

/// Powód ograniczenia z bitów stanu rejestru 0x64F procesora Intel
/// (bity 0-15: ograniczenie działa teraz).
pub fn intel_limit(reasons: u64) -> Option<Limit> {
    // PROCHOT, temperatura, średnia temperatura, temperatura układu zasilania.
    const THERMAL: u64 = 1 << 0 | 1 << 1 | 1 << 5 | 1 << 6;
    // Prąd układu zasilania (VR TDC) i prąd / EDP.
    const CURRENT: u64 = 1 << 7 | 1 << 8;
    if reasons & THERMAL != 0 {
        Some(Limit::Thermal)
    } else if reasons & (1 << 10) != 0 {
        Some(Limit::Power("PL1"))
    } else if reasons & (1 << 11) != 0 {
        Some(Limit::Power("PL2"))
    } else if reasons & CURRENT != 0 {
        Some(Limit::Power("ICC/VR"))
    } else {
        None
    }
}

/// Temperatura Tctl z rejestru SMN THM_TCON_CUR_TMP procesora AMD.
pub fn amd_tctl_c(raw: u32) -> f32 {
    let adjust = raw & 0x8_0000 != 0 || raw & 0x3_0000 == 0x3_0000;
    let t = ((raw >> 21) * 125) as f32 * 0.001;
    if adjust {
        t - 49.0
    } else {
        t
    }
}

/// Powód ograniczenia procesora AMD: temperatura `tctl_c` przy limicie
/// `tctl_limit_c` albo PPT, TDC lub EDC na poziomie co najmniej 98 % limitu.
/// W tabeli PM wartość bieżąca leży zaraz za swoim limitem; limity mocy i
/// prądu są brane tylko z układu tabeli potwierdzonego na sprzęcie.
pub fn amd_limit(table: &[f32], layout: &Layout, tctl_c: Option<f32>, tctl_limit_c: f32) -> Option<Limit> {
    let pair = |index: usize| -> Option<(f32, f32)> {
        let limit = *table.get(index)?;
        let value = *table.get(index.checked_add(1)?)?;
        (limit.is_finite() && value.is_finite() && (1.0..=2000.0).contains(&limit) && (0.0..=limit * 1.5).contains(&value))
            .then_some((limit, value))
    };
    // Limit temperatury z tabeli, gdy jego pole jest potwierdzone.
    let limit_c = pair(layout.tctl).map(|(limit, _)| limit).filter(|l| layout.tctl_verified && (60.0..=115.0).contains(l));
    if tctl_c.is_some_and(|t| t.is_finite() && t >= limit_c.unwrap_or(tctl_limit_c) - 1.5) {
        return Some(Limit::Thermal);
    }
    if layout.verified {
        for (index, name) in [(layout.ppt, "PPT"), (layout.tdc, "TDC"), (layout.edc, "EDC")] {
            if pair(index).is_some_and(|(limit, value)| value >= limit * 0.98) {
                return Some(Limit::Power(name));
            }
        }
    }
    None
}

/// Czy pamięci brakuje: wolnego RAM poniżej 5 % (albo 512 MB) lub pamięć
/// wirtualna (RAM + plik stronicowania) zajęta w co najmniej 95 %.
pub fn memory_low(total_phys: u64, free_phys: u64, commit_limit: u64, commit_free: u64) -> bool {
    let floor = (total_phys / 20).max(512 << 20).min(total_phys / 2);
    free_phys < floor || (commit_limit > 0 && commit_free < commit_limit / 20)
}

/// Zajęcie pamięci wirtualnej w procentach.
pub fn commit_pct(commit_limit: u64, commit_free: u64) -> u8 {
    if commit_limit == 0 {
        return 0;
    }
    (100 - (commit_free.min(commit_limit) as u128 * 100 / commit_limit as u128) as u64) as u8
}

/// Proces z migawki systemu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProcTimes {
    pub pid: u32,
    pub name: String,
    /// Czas procesora (jądro + użytkownik) w jednostkach 100 ns.
    pub cpu: u64,
    pub threads: Vec<u32>,
    /// Czas procesora każdego wątku (jądro + użytkownik, 100 ns), jak `threads`.
    pub thread_cpu: Vec<u64>,
    /// Pamięć RAM zajęta przez proces i jego pamięć prywatna (bajty).
    pub memory: (u64, u64),
}

/// Windows zabrał procesowi pamięć RAM między migawkami: ile MB. Od zwykłego
/// zwolnienia pamięci odróżnia to pamięć prywatna - wtedy maleje razem z RAM.
pub fn trimmed(before: (u64, u64), now: (u64, u64)) -> Option<u32> {
    let lost = before.0.checked_sub(now.0)?;
    let freed = before.1.saturating_sub(now.1);
    (lost >= 256 << 20 && lost >= before.0 / 5 && freed < lost / 4).then_some((lost >> 20) as u32)
}

/// Rozmiar nagłówka procesu i opisu wątku w migawce (Windows 64-bit).
const PROCESS_HEADER: usize = 0x100;
const THREAD_ENTRY: usize = 0x50;

/// Procesy z bufora `NtQuerySystemInformation(SystemProcessInformation)`.
/// `base` - adres bufora w pamięci (nazwy są w nim wskazane adresem).
pub fn parse_processes(buf: &[u8], base: usize) -> Vec<ProcTimes> {
    let u32_at = |at: usize| buf.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let u64_at = |at: usize| buf.get(at..at + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
    let mut out = Vec::new();
    let mut at = 0usize;
    while let (Some(next), Some(count), Some(user), Some(kernel), Some(pid)) =
        (u32_at(at), u32_at(at + 4), u64_at(at + 40), u64_at(at + 48), u64_at(at + 80))
    {
        // Nazwa: UNICODE_STRING (długość w bajtach, adres bufora).
        let name_len = buf.get(at + 56..at + 58).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize);
        let name = u64_at(at + 64)
            .and_then(|ptr| (ptr as usize).checked_sub(base))
            .and_then(|from| buf.get(from..from.checked_add(name_len)?))
            .map(|bytes| String::from_utf16_lossy(&bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<u16>>()))
            .unwrap_or_default();
        let mut threads = Vec::new();
        let mut thread_cpu = Vec::new();
        for i in 0..(count as usize).min(100_000) {
            // Czas jądra (0x0) i użytkownika (0x8); CLIENT_ID wątku: proces (0x28), wątek (0x30).
            let t = at + PROCESS_HEADER + i * THREAD_ENTRY;
            match u64_at(t + 0x30) {
                Some(tid) => {
                    threads.push(tid as u32);
                    thread_cpu.push(u64_at(t).unwrap_or(0).wrapping_add(u64_at(t + 8).unwrap_or(0)));
                }
                None => break,
            }
        }
        out.push(ProcTimes { pid: pid as u32, name, cpu: user.wrapping_add(kernel), threads, thread_cpu, memory: (u64_at(at + 144).unwrap_or(0), u64_at(at + 200).unwrap_or(0)) });
        if next == 0 {
            break;
        }
        at += next as usize;
    }
    out
}

/// Najbardziej zajęty wątek każdego procesu w odcinku: (proces, udział
/// rdzenia) dla wątków od pół rdzenia. `prev` - czasy wątków z poprzedniej
/// migawki (aktualizowane), `secs` - długość odcinka.
pub fn busy_threads(procs: &[ProcTimes], prev: &mut HashMap<u32, u64>, secs: f64) -> Vec<(u32, f32)> {
    let mut now = HashMap::with_capacity(prev.len());
    let mut out = Vec::new();
    for p in procs.iter().filter(|p| p.pid != 0) {
        let mut best = 0.0f32;
        for (tid, cpu) in p.threads.iter().zip(&p.thread_cpu) {
            if let Some(before) = prev.get(tid) {
                let share = (cpu.saturating_sub(*before) as f64 / (secs * 1e7)) as f32;
                best = best.max(share.min(1.0));
            }
            now.insert(*tid, *cpu);
        }
        if best >= 0.5 {
            out.push((p.pid, best));
        }
    }
    *prev = now;
    out
}

/// Najmniejsze zużycie procesora (w rdzeniach) programu w tle z katalogu
/// `hitch_apps`, przy którym pracował w danym odcinku (5 % rdzenia, czyli
/// 25 ms czasu procesora na pół sekundy).
pub const KNOWN_CORES: f64 = 0.05;

/// Poprzednie czasy procesora procesów - do liczenia zużycia w odcinku.
#[derive(Default)]
pub struct CpuTracker {
    last: HashMap<u32, u64>,
}

impl CpuTracker {
    /// Zajęcie procesora w odcinku trwającym `secs` na komputerze z `cpus`
    /// procesorami logicznymi: łączne (0-1), procesy, które wzięły co
    /// najmniej pół rdzenia, od najbardziej zajętego, i programy w tle znane
    /// z powodowania zacięć (`hitch_apps`), które pracowały w odcinku (nazwa:
    /// produkt). Proces bezczynności (0) jest pomijany. Pierwsze wywołanie
    /// tylko zapamiętuje liczniki.
    pub fn sample(&mut self, procs: &[ProcTimes], secs: f64, cpus: usize) -> (f32, Vec<Hog>, Vec<Hog>) {
        let first = self.last.is_empty();
        let mut now = HashMap::with_capacity(procs.len());
        let mut total = 0.0f64;
        let mut top = Vec::new();
        let mut known: Vec<Hog> = Vec::new();
        for p in procs.iter().filter(|p| p.pid != 0) {
            now.insert(p.pid, p.cpu);
            // Mniejszy licznik niż poprzednio: numer procesu użyty ponownie.
            let Some(used) = self.last.get(&p.pid).and_then(|last| p.cpu.checked_sub(*last)) else { continue };
            let cores = if secs > 0.0 { used as f64 / 1e7 / secs } else { 0.0 };
            total += cores;
            if cores >= 0.5 {
                let name = match (p.pid, p.name.is_empty()) {
                    (4, _) => "System".to_owned(),
                    (pid, true) => format!("PID {pid}"),
                    _ => p.name.clone(),
                };
                top.push(Hog { pid: p.pid, name, cores: cores as f32 });
            }
            if cores >= KNOWN_CORES {
                if let Some(k) = crate::hitch_apps::background(&p.name) {
                    // Procesy jednego produktu (np. kilka procesów WebView2) razem.
                    match known.iter_mut().find(|h| h.name == k.product) {
                        Some(h) => h.cores += cores as f32,
                        None => known.push(Hog { pid: p.pid, name: k.product.to_owned(), cores: cores as f32 }),
                    }
                }
            }
        }
        self.last = now;
        if first {
            return (0.0, Vec::new(), Vec::new());
        }
        top.sort_by(|a, b| b.cores.total_cmp(&a.cores).then(a.pid.cmp(&b.pid)));
        top.truncate(4);
        known.sort_by(|a, b| b.cores.total_cmp(&a.cores).then(a.name.cmp(&b.name)));
        known.truncate(4);
        ((total / cpus.max(1) as f64).min(1.0) as f32, top, known)
    }
}

/// Wpis dziennika Windows odczytany z zapisu XML.
#[derive(Clone, Debug, PartialEq)]
pub struct LogRecord {
    pub record: u64,
    /// Czas zapisu: jednostki 100 ns od 1970 (UTC).
    pub time: u64,
    pub provider: String,
    pub id: u32,
    pub detail: String,
}

/// Treść pierwszego znacznika `<name ...>...</name>`.
fn element<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}");
    let mut from = 0;
    loop {
        let at = from + xml[from..].find(&open)?;
        let rest = &xml[at + open.len()..];
        // "<Data" nie może trafić na "<DataItem".
        if rest.starts_with('>') || rest.starts_with(' ') {
            let body = &rest[rest.find('>')? + 1..];
            // Znacznik bez treści ("<Data Name='x'/>") nie ma zamknięcia.
            if rest[..rest.find('>')?].ends_with('/') {
                return Some("");
            }
            return Some(&body[..body.find(&format!("</{name}>"))?]);
        }
        from = at + open.len();
    }
}

/// "2026-11-09T20:32:28.8002032Z" -> jednostki 100 ns od 1970 (UTC).
pub fn parse_time_100ns(text: &str) -> Option<u64> {
    let secs = crate::whea::parse_time(text)?;
    let fraction: String = text.get(19..)?.strip_prefix('.').unwrap_or("").chars().take_while(char::is_ascii_digit).take(7).collect();
    let sub = format!("{fraction:0<7}").parse::<u64>().ok()?;
    Some(secs * 10_000_000 + sub)
}

/// Wartości wszystkich pól `<Data>` wpisu, w kolejności.
fn data_values(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in xml.split("<Data").skip(1) {
        let Some((head, rest)) = part.split_once('>') else { continue };
        if head.ends_with('/') {
            continue;
        }
        out.push(rest.split("</Data>").next().unwrap_or("").trim().to_owned());
    }
    out
}

/// Wpis dziennika z jego zapisu XML.
pub fn parse_log(xml: &str) -> Option<LogRecord> {
    let at = xml.find("<Provider Name='")? + "<Provider Name='".len();
    let provider = xml[at..].split('\'').next()?.to_owned();
    let id = element(xml, "EventID")?.trim().parse().ok()?;
    let record = element(xml, "EventRecordID")?.trim().parse().ok()?;
    let at = xml.find("TimeCreated SystemTime='")? + "TimeCreated SystemTime='".len();
    let time = parse_time_100ns(&xml[at..])?;
    // Błędy sprzętowe: rdzeń, typ i urządzenie; reszta: pole, które coś mówi.
    let hardware = provider.ends_with("WHEA-Logger").then(|| crate::whea::parse(xml)).flatten().map(|e| e.detail).filter(|d| !d.is_empty());
    let detail: String = hardware.unwrap_or_else(|| crate::hitch_events::best_detail(&data_values(xml))).chars().take(80).collect();
    Some(LogRecord { record, time, provider, id, detail })
}

/// Czy wpis może tłumaczyć zacięcie: błędy sprzętowe, sterowniki karty
/// graficznej, dyski i system plików, brak pamięci, awarie i zawieszenia
/// programów oraz sterowniki trybu użytkownika.
pub fn log_relevant(provider: &str) -> bool {
    let p = provider.to_ascii_lowercase();
    let p = p.strip_prefix("microsoft-windows-").unwrap_or(&p);
    matches!(
        p,
        "whea-logger" | "display" | "nvlddmkm" | "amdkmdag" | "amdwddmg" | "atikmdag" | "igfx" | "igfxn" | "igfxnd" | "dxgkrnl" | "disk"
            | "stornvme" | "storahci" | "storport" | "nvme" | "iastora" | "iastorac" | "iastorvd" | "rststor" | "ntfs" | "volmgr"
            | "resource-exhaustion-detector" | "application error" | "application hang" | "driverframeworks-usermode"
    )
}

/// Krótka nazwa wpisu: źródło bez przedrostka i numer zdarzenia.
pub fn log_label(provider: &str, id: u32) -> String {
    let name = provider.strip_prefix("Microsoft-Windows-").unwrap_or(provider);
    format!("{name} {id}")
}

/// Sekundy od 1970 (UTC) jako "RRRR-MM-DDTGG:MM:SS.000Z" - do zapytania
/// dziennika.
pub fn utc_text(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    // Algorytm odwrotny do `days_from_civil` (kalendarz gregoriański).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    let s = unix % 86_400;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", s / 3600, s / 60 % 60, s % 60)
}

/// Przelicza czas wpisu dziennika na tiki licznika: `start` to para (tiki,
/// czas w jednostkach 100 ns) z jednej chwili.
pub fn log_entry(r: &LogRecord, start: (i64, u64), ticks_per_ms: f64) -> LogEntry {
    let ms = (r.time as f64 - start.1 as f64) / 10_000.0;
    LogEntry { at: start.0 + (ms * ticks_per_ms) as i64, label: log_label(&r.provider, r.id), detail: r.detail.clone() }
}

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::cpu::amd::{self, Generation, Smu};
    use crate::cpu::intel::Msr;
    use crate::cpu::pawnio::{AmdDriver, PawnIo};
    use crate::fps::{Collector, CpuSample};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    const PERF_LIMIT_REASONS: u64 = 0x64F;
    const THM_TCON_CUR_TMP: u32 = 0x0005_9800;
    const SYSTEM_PROCESS_INFORMATION: u32 = 5;
    const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQuerySystemInformation(class: u32, buffer: *mut u8, length: u32, returned: *mut u32) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceCounter(value: *mut i64) -> i32;
        fn QueryPerformanceFrequency(value: *mut i64) -> i32;
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
        fn GetSystemTimePreciseAsFileTime(time: *mut u64);
    }

    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatus {
        length: u32,
        load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended: u64,
    }

    fn qpc() -> i64 {
        let mut v = 0i64;
        unsafe { QueryPerformanceCounter(&mut v) };
        v
    }

    /// Czas systemowy w jednostkach 100 ns od 1970 (UTC).
    fn now_100ns() -> u64 {
        let mut ft = 0u64;
        unsafe { GetSystemTimePreciseAsFileTime(&mut ft) };
        ft.saturating_sub(116_444_736_000_000_000)
    }

    /// Odczyt powodu ograniczenia procesora.
    enum Probe {
        Intel(PawnIo),
        Amd { driver: AmdDriver, layout: Layout, tctl_limit_c: f32 },
        None,
    }

    impl Probe {
        fn open() -> Self {
            let info = crate::cpu::cpu_info();
            let module = crate::hw::module_path;
            if info.intel {
                if let Some(io) = module("IntelMSR.bin").and_then(|m| PawnIo::open(&m).ok()) {
                    return Probe::Intel(io);
                }
            } else if let (true, Some(generation)) = (info.amd, Generation::detect(info.family, info.model)) {
                if let (Some(smu), Some(smn)) = (module("RyzenSMU.bin"), module("AMDFamily17.bin")) {
                    if let Ok(mut driver) = AmdDriver::open(&smu, &smn) {
                        let version = driver.pm_table().map(|(version, _)| version).unwrap_or(0);
                        let layout = amd::layout(generation, version);
                        let tctl_limit_c = amd::tctl_max(generation, &info.name) as f32;
                        return Probe::Amd { driver, layout, tctl_limit_c };
                    }
                }
            }
            Probe::None
        }

        fn read(&mut self) -> Option<Limit> {
            match self {
                Probe::Intel(io) => intel_limit(io.read(PERF_LIMIT_REASONS).ok()? & 0xFFFF),
                Probe::Amd { driver, layout, tctl_limit_c } => {
                    let tctl = driver.read_smn(THM_TCON_CUR_TMP).ok().map(amd_tctl_c);
                    let table = driver.pm_table().map(|(_, table)| table).unwrap_or_default();
                    amd_limit(&table, layout, tctl, *tctl_limit_c)
                }
                Probe::None => None,
            }
        }
    }

    /// Migawka procesów; `buf` rośnie do potrzebnego rozmiaru.
    pub(super) fn processes(buf: &mut Vec<u8>) -> Vec<ProcTimes> {
        if buf.is_empty() {
            buf.resize(1 << 20, 0);
        }
        for _ in 0..4 {
            let mut needed = 0u32;
            let status = unsafe { NtQuerySystemInformation(SYSTEM_PROCESS_INFORMATION, buf.as_mut_ptr(), buf.len() as u32, &mut needed) };
            if status == STATUS_INFO_LENGTH_MISMATCH {
                buf.resize((needed as usize).max(buf.len()) + (256 << 10), 0);
                continue;
            }
            if status < 0 {
                break;
            }
            let len = if needed == 0 { buf.len() } else { (needed as usize).min(buf.len()) };
            return parse_processes(&buf[..len], buf.as_ptr() as usize);
        }
        Vec::new()
    }

    /// Stan czytania dziennika: początek pomiaru i ostatnie odebrane wpisy.
    struct Log {
        /// Tiki licznika i czas systemowy z tej samej chwili.
        start: (i64, u64),
        ticks_per_ms: f64,
        /// Największy numer wpisu odebrany z każdego dziennika.
        seen: Vec<u64>,
    }

    const CHANNELS: [&str; 2] = ["System", "Application"];
    /// Dzienniki szczegółowe (zrzuty pamięci, urządzenia, dyski).
    use crate::hitch_events::CHANNELS as EXTRA;

    impl Log {
        fn poll(&mut self, collector: &Mutex<Collector>) {
            let since = utc_text(self.start.1 / 10_000_000);
            let query = format!("*[System[(Level=1 or Level=2 or Level=3) and TimeCreated[@SystemTime>='{since}']]]");
            for (channel, seen) in CHANNELS.iter().zip(&mut self.seen) {
                // Od najnowszych; przerywamy na pierwszym już odebranym.
                let mut newest = *seen;
                let mut fresh = Vec::new();
                let last = *seen;
                let _ = crate::whea::query_xml(channel, &query, 400, &mut |xml| {
                    let Some(r) = parse_log(xml) else { return true };
                    if r.record <= last {
                        return false;
                    }
                    newest = newest.max(r.record);
                    if r.time >= self.start.1 && log_relevant(&r.provider) {
                        fresh.push(r);
                    }
                    true
                });
                *seen = newest;
                if let (false, Ok(mut c)) = (fresh.is_empty(), collector.lock()) {
                    for r in fresh.iter().rev() {
                        let entry = log_entry(r, self.start, self.ticks_per_ms);
                        if crate::hitch_events::is_gpu_reset(&r.provider, r.id, &r.detail) {
                            let ticks = (2500.0 * self.ticks_per_ms) as i64;
                            c.context.moment(entry.at - ticks, entry.at + ticks, crate::hitch_events::Moment::GpuReset);
                        }
                        c.context.logged(entry);
                    }
                }
            }
            self.poll_extra(collector, &since);
        }

        /// Dzienniki szczegółowe: tylko wpisy o znanym znaczeniu.
        fn poll_extra(&mut self, collector: &Mutex<Collector>, since: &str) {
            for (i, (channel, ids)) in EXTRA.iter().enumerate() {
                let seen = &mut self.seen[CHANNELS.len() + i];
                let (last, mut newest) = (*seen, *seen);
                let mut fresh = Vec::new();
                let _ = crate::whea::query_xml(channel, &crate::hitch_events::query(ids, since), 100, &mut |xml| {
                    let Some(r) = parse_log(xml) else { return true };
                    if r.record <= last {
                        return false;
                    }
                    newest = newest.max(r.record);
                    if r.time >= self.start.1 {
                        if let Some(m) = crate::hitch_events::meaning(&r.provider, r.id, xml, &crate::irq::device_friendly) {
                            fresh.push((r, m));
                        }
                    }
                    true
                });
                *seen = newest;
                let Ok(mut c) = collector.lock() else { continue };
                for (r, m) in fresh.into_iter().rev() {
                    let mut entry = log_entry(&r, self.start, self.ticks_per_ms);
                    let ticks = |ms: f64| (ms * self.ticks_per_ms) as i64;
                    if let Some(what) = m.what {
                        c.context.moment(entry.at - ticks(m.before_ms), entry.at + ticks(m.after_ms), what);
                    }
                    // Do listy wpisów; z zacięciem łączy je już `moment`.
                    entry.at = i64::MIN;
                    entry.detail = m.detail;
                    c.context.logged(entry);
                }
            }
        }
    }

    /// Wątek zbierający dodatkowe źródła w trakcie pomiaru.
    pub struct Watcher {
        stop: Arc<AtomicBool>,
        log: Arc<Mutex<Log>>,
        collector: Arc<Mutex<Collector>>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Watcher {
        pub fn start(collector: Arc<Mutex<Collector>>) -> Self {
            let mut freq = 0i64;
            unsafe { QueryPerformanceFrequency(&mut freq) };
            let ticks_per_ms = freq.max(1) as f64 / 1000.0;
            let stop = Arc::new(AtomicBool::new(false));
            let log = Arc::new(Mutex::new(Log { start: (qpc(), now_100ns()), ticks_per_ms, seen: vec![0; CHANNELS.len() + EXTRA.len()] }));
            let net = collector.clone();
            crate::hitch_net::watch(stop.clone(), qpc, move |sent, now, ok| {
                if let Ok(mut c) = net.lock() {
                    c.context.net.ping(sent, now, ok);
                }
            });
            // Dysk talerzowy i Wi-Fi 2,4 GHz z Bluetooth: raz, w tle.
            let hw = collector.clone();
            crate::spawn("fps-hw-state", move || {
                let (hdd, coex) = crate::sys_checks::hdd_and_coex();
                if let Ok(mut c) = hw.lock() {
                    c.context.more.has_hdd = hdd;
                    c.context.more.coex = coex;
                }
            });
            let (s, l, c) = (stop.clone(), log.clone(), collector.clone());
            let thread = crate::spawn("fps-watch", move || {
                let mut probe = Probe::open();
                // Karta NVIDIA: przyczyny obniżenia zegara (hamulec zasilania,
                // temperatura). Odczyt co pół sekundy - częstsze potrafi
                // spowalniać grę na niektórych kartach.
                let nvml = crate::gpu::nvml::Nvml::load();
                let (mut mem_max, mut gpu_last) = (0u32, qpc());
                let mut tracker = CpuTracker::default();
                let mut thread_prev: HashMap<u32, u64> = HashMap::new();
                let mut memory_prev: HashMap<u32, (u64, u64)> = HashMap::new();
                let mut buf = Vec::new();
                let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
                let mut last = qpc();
                let mut round = 0u32;
                while !s.load(Ordering::Relaxed) {
                    // Krótkie drzemki, żeby zatrzymanie pomiaru nie czekało.
                    for tick in 0..PERIOD_MS / 50 {
                        if s.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                        // Stan zasilania karty co 100 ms: niski stan (P5 i niżej)
                        // albo zegar pamięci poniżej połowy najwyższego w pomiarze.
                        if tick % 2 == 1 {
                            if let Some(n) = nvml.as_ref() {
                                let (pstate, mem) = n.pstate_mem(0);
                                mem_max = mem_max.max(mem.unwrap_or(0));
                                let low = pstate.is_some_and(|p| p >= 5) || mem.is_some_and(|m| mem_max > 0 && m * 2 < mem_max);
                                let now = qpc();
                                if low {
                                    if let Ok(mut c) = c.lock() {
                                        c.context.more.mark(gpu_last, now, crate::hitch_more::Mark::GpuLowClock);
                                    }
                                }
                                gpu_last = now;
                            }
                        }
                    }
                    round += 1;
                    let now = qpc();
                    let secs = (now - last) as f64 / ticks_per_ms / 1000.0;
                    let limit = probe.read();
                    let gpu_slow = nvml.as_ref().and_then(|n| n.clock_reasons(0)).and_then(crate::hitch_more::gpu_slow);
                    let mut memory = MemoryStatus { length: size_of::<MemoryStatus>() as u32, ..Default::default() };
                    let memory_ok = unsafe { GlobalMemoryStatusEx(&mut memory) } != 0;
                    let procs = processes(&mut buf);
                    let (load, top, known) = tracker.sample(&procs, secs, cpus);
                    let threads: HashMap<u32, u32> = procs.iter().flat_map(|p| p.threads.iter().map(|t| (*t, p.pid))).collect();
                    let busy = busy_threads(&procs, &mut thread_prev, secs);
                    let trims: Vec<(u32, u32)> =
                        procs.iter().filter_map(|p| Some((p.pid, trimmed(*memory_prev.get(&p.pid)?, p.memory)?))).collect();
                    memory_prev = procs.iter().map(|p| (p.pid, p.memory)).collect();
                    if let Ok(mut c) = c.lock() {
                        let ctx = &mut c.context;
                        if let Some(limit) = limit {
                            ctx.limited(last, now, limit);
                        }
                        ctx.more.gpu_sample(last, now, gpu_slow);
                        if memory_ok {
                            ctx.memory_sample(
                                last,
                                now,
                                (memory.avail_phys >> 20) as u32,
                                commit_pct(memory.total_page_file, memory.avail_page_file),
                                memory_low(memory.total_phys, memory.avail_phys, memory.total_page_file, memory.avail_page_file),
                            );
                        }
                        ctx.cpu_sample(CpuSample { from: last, to: now, load, cpus: cpus as f32, top, known });
                        ctx.background_running(procs.iter().filter_map(|p| crate::hitch_apps::background(&p.name)));
                        for (pid, mb) in trims {
                            ctx.trimmed(last, now, pid, mb);
                        }
                        ctx.resolve_reads(&threads);
                        ctx.sched.resolve(&threads, procs.iter().map(|p| (p.pid, p.name.clone())));
                        ctx.sched.sample(crate::stutter::Sample { from: last, to: now, busy });
                    }
                    // Temperatura dysków co 2 s: blisko progu ostrzegawczego.
                    if round % 4 == 0 {
                        for d in crate::disks::read_now() {
                            if crate::hitch_more::disk_hot(d.temp_c, d.warn_c) {
                                if let Ok(mut c) = c.lock() {
                                    c.context.more.mark(last, now, crate::hitch_more::Mark::DiskHot(d.name.clone()));
                                }
                            }
                        }
                    }
                    if round % LOG_EVERY == 0 {
                        if let Ok(mut log) = l.lock() {
                            log.poll(&c);
                        }
                    }
                    last = now;
                }
            });
            Self { stop, log, collector, thread: Some(thread) }
        }

        /// Odbiera wpisy dziennika zapisane od ostatniego sprawdzenia.
        pub fn flush(&self) {
            if let Ok(mut log) = self.log.lock() {
                log.poll(&self.collector);
            }
        }
    }

    impl Drop for Watcher {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

/// Wątki wszystkich procesów: wątek -> proces (migawka systemu).
#[cfg(windows)]
pub fn thread_owners() -> HashMap<u32, u32> {
    let mut buf = Vec::new();
    sys::processes(&mut buf).iter().flat_map(|p| p.threads.iter().map(move |t| (*t, p.pid))).collect()
}

/// Procesy systemu: (pid, nazwa).
#[cfg(windows)]
pub fn process_names() -> Vec<(u32, String)> {
    let mut buf = Vec::new();
    sys::processes(&mut buf).into_iter().map(|p| (p.pid, p.name)).collect()
}

#[cfg(windows)]
pub use sys::Watcher;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_taken_from_the_game() {
        let gb = |v: f64| (v * (1u64 << 30) as f64) as u64;
        // RAM znika, pamięć prywatna zostaje: zabrał ją system albo "czyściciel RAM".
        assert_eq!(trimmed((gb(8.0), gb(10.0)), (gb(2.0), gb(10.0))), Some(6144));
        // Gra sama zwolniła pamięć (koniec poziomu).
        assert_eq!(trimmed((gb(8.0), gb(10.0)), (gb(5.0), gb(7.0))), None);
        // Drobne wahania i wzrost.
        assert_eq!(trimmed((gb(8.0), gb(10.0)), (gb(7.9), gb(10.0))), None);
        assert_eq!(trimmed((gb(1.0), gb(1.0)), (gb(2.0), gb(2.0))), None);
    }
    use crate::cpu::amd::{layout, Generation};

    #[test]
    fn intel_reasons() {
        assert_eq!(intel_limit(0), None);
        // Sam limit maksymalnego turbo to zwykła praca.
        assert_eq!(intel_limit(1 << 12), None);
        assert_eq!(intel_limit(1 << 10), Some(Limit::Power("PL1")));
        assert_eq!(intel_limit(1 << 11), Some(Limit::Power("PL2")));
        assert_eq!(intel_limit(1 << 8), Some(Limit::Power("ICC/VR")));
        // Temperatura wygrywa z limitem mocy.
        assert_eq!(intel_limit(1 << 10 | 1 << 1), Some(Limit::Thermal));
        assert_eq!(intel_limit(1), Some(Limit::Thermal));
        assert_eq!(intel_limit(1 << 6), Some(Limit::Thermal));
    }

    #[test]
    fn amd_reasons() {
        // Ryzen 5000 (tabela 0x380805, układ potwierdzony): PPT 0/1, TDC 2/3,
        // limit temperatury 4/5, EDC 8/9.
        let l = layout(Generation::Zen3, 0x38_0805);
        let mut t = vec![0.0f32; 16];
        (t[0], t[1], t[2], t[3], t[4], t[5], t[8], t[9]) = (142.0, 90.0, 95.0, 60.0, 90.0, 70.0, 140.0, 100.0);
        assert_eq!(amd_limit(&t, &l, Some(70.0), 90.0), None);
        t[1] = 141.5;
        assert_eq!(amd_limit(&t, &l, Some(70.0), 90.0), Some(Limit::Power("PPT")));
        t[1] = 90.0;
        t[9] = 139.0;
        assert_eq!(amd_limit(&t, &l, Some(70.0), 90.0), Some(Limit::Power("EDC")));
        t[3] = 95.0;
        assert_eq!(amd_limit(&t, &l, Some(70.0), 90.0), Some(Limit::Power("TDC")));
        // Temperatura przy limicie z tabeli (90) wygrywa; limit obniżony w
        // tabeli do 80 działa już przy 79.
        assert_eq!(amd_limit(&t, &l, Some(89.0), 95.0), Some(Limit::Thermal));
        t[4] = 80.0;
        t[3] = 60.0;
        t[9] = 100.0;
        assert_eq!(amd_limit(&t, &l, Some(79.0), 95.0), Some(Limit::Thermal));
        assert_eq!(amd_limit(&t, &l, Some(75.0), 95.0), None);

        // Układ niepotwierdzony (nieznana wersja tabeli Ryzen 9000): limity
        // mocy pomijane, temperatura wobec limitu fabrycznego.
        let l = layout(Generation::Zen5, 0x62_9999);
        assert!(!l.verified);
        let mut t = vec![0.0f32; 80];
        (t[l.ppt], t[l.ppt + 1]) = (162.0, 162.0);
        assert_eq!(amd_limit(&t, &l, Some(80.0), 95.0), None);
        assert_eq!(amd_limit(&t, &l, Some(94.0), 95.0), Some(Limit::Thermal));
        // Brak pola limitu temperatury i pusta tabela nie przeszkadzają.
        let l = layout(Generation::Zen4, 0x54_0000);
        assert_eq!(amd_limit(&[], &l, Some(96.0), 95.0), Some(Limit::Thermal));
        assert_eq!(amd_limit(&[], &l, None, 95.0), None);
    }

    #[test]
    fn amd_tctl() {
        // 75,5 st. bez przesunięcia i z przesunięciem zakresu o 49 st.
        assert!((amd_tctl_c(604 << 21) - 75.5).abs() < 0.01);
        assert!((amd_tctl_c(996 << 21 | 0x8_0000) - 75.5).abs() < 0.01);
    }

    #[test]
    fn memory() {
        let gb = 1u64 << 30;
        assert!(!memory_low(32 * gb, 8 * gb, 40 * gb, 20 * gb));
        // Poniżej 5 % wolnego RAM.
        assert!(memory_low(32 * gb, gb, 40 * gb, 20 * gb));
        // Pamięć wirtualna zajęta w ponad 95 %.
        assert!(memory_low(32 * gb, 8 * gb, 40 * gb, gb));
        // Mały komputer: próg 512 MB.
        assert!(memory_low(8 * gb, 500 << 20, 12 * gb, 6 * gb));
        assert!(!memory_low(8 * gb, 600 << 20, 12 * gb, 6 * gb));
        assert_eq!(commit_pct(40 * gb, 10 * gb), 75);
        assert_eq!(commit_pct(0, 0), 0);
    }

    /// Bufor migawki z dwoma procesami pod adresem `base`.
    fn snapshot(base: usize) -> Vec<u8> {
        let mut buf = vec![0u8; 0x400];
        let mut put = |at: usize, bytes: &[u8]| buf[at..at + bytes.len()].copy_from_slice(bytes);
        // Proces 0 (bezczynność): jeden wątek, bez nazwy, następny za 0x150.
        put(0, &0x150u32.to_le_bytes());
        put(4, &1u32.to_le_bytes());
        put(40, &900u64.to_le_bytes());
        put(0x100 + 0x30, &8u64.to_le_bytes());
        // Proces 1234 "game.exe": dwa wątki, czas 300 + 200.
        let at = 0x150;
        put(at + 4, &2u32.to_le_bytes());
        put(at + 40, &300u64.to_le_bytes());
        put(at + 48, &200u64.to_le_bytes());
        let name: Vec<u8> = "game.exe".encode_utf16().flat_map(u16::to_le_bytes).collect();
        put(at + 56, &(name.len() as u16).to_le_bytes());
        put(at + 64, &((base + 0x300) as u64).to_le_bytes());
        put(at + 80, &1234u64.to_le_bytes());
        put(at + 0x100 + 0x30, &77u64.to_le_bytes());
        put(at + 0x100 + 0x50 + 0x30, &78u64.to_le_bytes());
        // Czas wątku 78: jądro 40, użytkownik 2.
        put(at + 0x100 + 0x50, &40u64.to_le_bytes());
        put(at + 0x100 + 0x50 + 8, &2u64.to_le_bytes());
        put(0x300, &name);
        buf
    }

    #[test]
    fn busiest_thread() {
        let p = |cpu: [u64; 2]| ProcTimes { pid: 7, name: "game.exe".into(), cpu: 0, threads: vec![1, 2], thread_cpu: cpu.to_vec(), ..Default::default() };
        let mut prev = HashMap::new();
        // Pierwsza migawka nic nie mierzy; potem wątek 2 zużył 0,45 s w 0,5 s (90 % rdzenia).
        assert!(busy_threads(&[p([0, 0])], &mut prev, 0.5).is_empty());
        assert_eq!(busy_threads(&[p([1_000_000, 4_500_000])], &mut prev, 0.5), vec![(7, 0.9)]);
        // Poniżej pół rdzenia - pomijane.
        assert!(busy_threads(&[p([1_100_000, 4_600_000])], &mut prev, 0.5).is_empty());
    }

    #[test]
    fn process_snapshot() {
        let procs = parse_processes(&snapshot(0x7000_0000), 0x7000_0000);
        assert_eq!(procs.len(), 2);
        assert_eq!(procs[0], ProcTimes { pid: 0, name: String::new(), cpu: 900, threads: vec![8], thread_cpu: vec![0], ..Default::default() });
        assert_eq!(procs[1], ProcTimes { pid: 1234, name: "game.exe".into(), cpu: 500, threads: vec![77, 78], thread_cpu: vec![0, 42], ..Default::default() });
        // Ucięty bufor nie powoduje błędu.
        assert_eq!(parse_processes(&snapshot(0)[..0x160], 0).len(), 1);
        assert!(parse_processes(&[], 0).is_empty());
    }

    #[test]
    fn cpu_usage() {
        let p = |pid: u32, name: &str, cpu: u64| ProcTimes { pid, name: name.into(), cpu, threads: Vec::new(), thread_cpu: Vec::new(), ..Default::default() };
        let mut t = CpuTracker::default();
        // Pierwszy odczyt tylko zapamiętuje liczniki.
        assert_eq!(t.sample(&[p(0, "", 0), p(10, "a.exe", 0), p(11, "b.exe", 0), p(4, "", 0)], 0.5, 8), (0.0, Vec::new(), Vec::new()));
        // Pół sekundy: a.exe 2 rdzenie, b.exe 0,2 rdzenia, System 1 rdzeń,
        // bezczynność pominięta, nowy proces bez poprzedniego licznika też.
        let (load, top, known) = t.sample(
            &[p(0, "", 90_000_000), p(10, "a.exe", 10_000_000), p(11, "b.exe", 1_000_000), p(4, "", 5_000_000), p(12, "new.exe", 50_000_000)],
            0.5,
            8,
        );
        assert!((load - 0.4).abs() < 0.001);
        assert_eq!(top.len(), 2);
        assert_eq!((top[0].pid, top[0].name.as_str(), top[0].cores), (10, "a.exe", 2.0));
        assert_eq!((top[1].pid, top[1].name.as_str(), top[1].cores), (4, "System", 1.0));
        assert!(known.is_empty());
        // Numer procesu użyty ponownie (licznik mniejszy) nie daje zużycia.
        let (load, top, _) = t.sample(&[p(10, "c.exe", 5)], 0.5, 8);
        assert_eq!((load, top.len()), (0.0, 0));
    }

    #[test]
    fn known_background_programs() {
        let p = |pid: u32, name: &str, cpu: u64| ProcTimes { pid, name: name.into(), cpu, threads: Vec::new(), thread_cpu: Vec::new(), ..Default::default() };
        let mut t = CpuTracker::default();
        let start = [p(20, "iCUE.exe", 0), p(21, "msedgewebview2.exe", 0), p(22, "msedgewebview2.exe", 0), p(23, "HWiNFO64.EXE", 0), p(24, "game.exe", 0)];
        t.sample(&start, 0.5, 8);
        // Pół sekundy: iCUE 0,1 rdzenia, dwa procesy WebView2 po 0,03 (razem
        // 0,06 - ale każdy osobno poniżej progu), HWiNFO 0,02 (poniżej progu),
        // gra 1 rdzeń (nie jest w katalogu).
        let (_, _, known) = t.sample(
            &[p(20, "iCUE.exe", 500_000), p(21, "msedgewebview2.exe", 150_000), p(22, "msedgewebview2.exe", 150_000), p(23, "HWiNFO64.EXE", 100_000), p(24, "game.exe", 5_000_000)],
            0.5,
            8,
        );
        assert_eq!(known.len(), 1);
        assert_eq!((known[0].pid, known[0].name.as_str()), (20, "Corsair iCUE"));
        assert!((known[0].cores - 0.1).abs() < 0.001);
        // Dwa procesy jednego produktu nad progiem są sumowane.
        let (_, _, known) = t.sample(
            &[p(20, "iCUE.exe", 500_000), p(21, "msedgewebview2.exe", 650_000), p(22, "msedgewebview2.exe", 650_000)],
            0.5,
            8,
        );
        assert_eq!(known.len(), 1);
        assert_eq!(known[0].name, "Microsoft Edge WebView2");
        assert!((known[0].cores - 0.2).abs() < 0.001);
    }

    const DISK: &str = "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='disk'/><EventID Qualifiers='32772'>153</EventID><Version>0</Version><Level>3</Level><Task>0</Task><Opcode>0</Opcode><Keywords>0x80000000000000</Keywords><TimeCreated SystemTime='2026-12-02T15:04:05.2500000Z'/><EventRecordID>4711</EventRecordID><Correlation/><Execution ProcessID='4' ThreadID='8'/><Channel>System</Channel><Computer>pc</Computer><Security/></System><EventData><Data>\\Device\\Harddisk1\\DR1</Data><Data>0x2a</Data><Binary>0F01</Binary></EventData></Event>";
    const WHEA: &str = "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Microsoft-Windows-WHEA-Logger' Guid='{c26c4f3c-3f66-4e99-8f8a-39405cfed220}'/><EventID>17</EventID><Level>3</Level><TimeCreated SystemTime='2026-12-02T15:04:06.0000000Z'/><EventRecordID>4712</EventRecordID></System><EventData><Data Name='ErrorSource'>4</Data></EventData></Event>";

    #[test]
    fn log_parsing() {
        let d = parse_log(DISK).unwrap();
        assert_eq!((d.provider.as_str(), d.id, d.record, d.detail.as_str()), ("disk", 153, 4711, "\\Device\\Harddisk1\\DR1"));
        // 2026-12-02T15:04:05,25 UTC.
        assert_eq!(d.time, crate::whea::parse_time("2026-12-02T15:04:05").unwrap() * 10_000_000 + 2_500_000);
        let w = parse_log(WHEA).unwrap();
        assert_eq!((w.provider.as_str(), w.id, w.detail.as_str()), ("Microsoft-Windows-WHEA-Logger", 17, "4"));
        assert_eq!(log_label(&w.provider, w.id), "WHEA-Logger 17");
        assert_eq!(log_label("disk", 153), "disk 153");
        assert!(parse_log("<Event/>").is_none());
        // Puste pole danych i brak danych.
        assert_eq!(parse_log(&WHEA.replace("<Data Name='ErrorSource'>4</Data>", "<Data Name='x'/>")).unwrap().detail, "");
        assert_eq!(parse_log(&WHEA.replace("<EventData><Data Name='ErrorSource'>4</Data></EventData>", "")).unwrap().detail, "");
    }

    /// Prawdziwy dziennik Windows z ostatnich 30 dni (bez administratora):
    /// `cargo test fps_watch_log_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn fps_watch_log_live() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let query = format!("*[System[(Level=1 or Level=2 or Level=3) and TimeCreated[@SystemTime>='{}']]]", utc_text(now - 30 * 86_400));
        for channel in ["System", "Application"] {
            let (mut all, mut bad) = (0, 0);
            let mut kept: Vec<String> = Vec::new();
            crate::whea::query_xml(channel, &query, 400, &mut |xml| {
                all += 1;
                match parse_log(xml) {
                    Some(r) if log_relevant(&r.provider) => kept.push(format!("{} [{}]", log_label(&r.provider, r.id), r.detail)),
                    Some(_) => {}
                    None => bad += 1,
                }
                true
            })
            .unwrap();
            kept.sort();
            kept.dedup();
            eprintln!("{channel}: {all} entries, {bad} unparsed, relevant: {kept:?}");
            assert!(all > 0 && bad == 0);
        }
    }

    #[test]
    fn log_filter() {
        for p in ["Microsoft-Windows-WHEA-Logger", "nvlddmkm", "Display", "disk", "stornvme", "Ntfs", "Application Error", "Application Hang"] {
            assert!(log_relevant(p), "{p}");
        }
        assert!(log_relevant("Microsoft-Windows-Resource-Exhaustion-Detector"));
        for p in ["Microsoft-Windows-DistributedCOM", "Service Control Manager", "Microsoft-Windows-Kernel-Processor-Power", "DiskHelper"] {
            assert!(!log_relevant(p), "{p}");
        }
    }

    #[test]
    fn log_times() {
        assert_eq!(utc_text(0), "1970-01-01T00:00:00.000Z");
        let unix = crate::whea::parse_time("2026-12-02T15:04:05").unwrap();
        assert_eq!(utc_text(unix), "2026-12-02T15:04:05.000Z");
        assert_eq!(utc_text(crate::whea::parse_time("2024-02-29T23:59:59").unwrap()), "2024-02-29T23:59:59.000Z");
        assert_eq!(parse_time_100ns("2026-12-02T15:04:05Z"), Some(unix * 10_000_000));
        assert_eq!(parse_time_100ns("2026-12-02T15:04:05.5Z"), Some(unix * 10_000_000 + 5_000_000));
        // Wpis 250 ms po starcie pomiaru, licznik 10 tików na ms od 1000.
        let r = parse_log(DISK).unwrap();
        let e = log_entry(&r, (1000, unix * 10_000_000), 10.0);
        assert_eq!((e.at, e.label.as_str()), (3500, "disk 153"));
    }
}

/// Prawdziwe wpisy z dzienników szczegółowych z ostatnich 30 dni:
/// `cargo test extra_log_live -- --ignored --nocapture`.
#[cfg(all(test, windows))]
mod extra_live {
    use super::*;

    #[test]
    #[ignore]
    fn extra_log_live() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let since = utc_text(now - 30 * 86_400);
        for (channel, ids) in crate::hitch_events::CHANNELS {
            let (mut all, mut used) = (0, std::collections::BTreeMap::<String, (u32, String)>::new());
            let t = std::time::Instant::now();
            let r = crate::whea::query_xml(channel, &crate::hitch_events::query(ids, &since), 5000, &mut |xml| {
                all += 1;
                let rec = parse_log(xml).expect("wpis");
                if let Some(m) = crate::hitch_events::meaning(&rec.provider, rec.id, xml, &crate::irq::device_friendly) {
                    let e = used.entry(format!("{} {:?}", log_label(&rec.provider, rec.id), m.what)).or_default();
                    e.0 += 1;
                    e.1 = format!("{} (przed {:.0} ms)", m.detail, m.before_ms);
                }
                true
            });
            println!("{channel}: {all} wpisów, {:?}, {:.1} ms", r.err(), t.elapsed().as_secs_f64() * 1000.0);
            for (k, v) in used {
                println!("   {} x {k} | {}", v.0, v.1);
            }
        }
        let query = format!("*[System[Provider[@Name='nvlddmkm'] and TimeCreated[@SystemTime>='{since}']]]");
        let mut resets = 0;
        let _ = crate::whea::query_xml("System", &query, 200, &mut |xml| {
            let r = parse_log(xml).unwrap();
            resets += u32::from(crate::hitch_events::is_gpu_reset(&r.provider, r.id, &r.detail));
            if r.id == 153 && resets <= 2 {
                println!("{} | {}", log_label(&r.provider, r.id), r.detail);
            }
            true
        });
        println!("wpisów o resecie karty: {resets}");
    }
}
