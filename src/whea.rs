//! Błędy sprzętowe zapisane przez Windows (WHEA): skorygowane i krytyczne
//! błędy procesora, pamięci i magistrali PCI Express. Program tylko czyta
//! dziennik "System" - niczego nie zmienia i nie wymaga administratora.
//!
//! Skorygowany błąd nie powoduje awarii, ale pokazuje, że sprzęt pracuje na
//! granicy: typowo po podkręceniu procesora lub pamięci, po obniżeniu napięcia
//! albo przy słabym połączeniu karty w gnieździe.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};

use crate::i18n::tr;
use crate::theme;

/// Element sprzętu, który zgłosił błąd.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Cpu,
    Memory,
    PciExpress,
    Pci,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Czas zdarzenia (sekundy od 1970, UTC).
    pub unix: u64,
    pub id: u16,
    /// Błąd krytyczny (niekorygowalny) - zwykle kończy się awarią systemu.
    pub fatal: bool,
    pub part: Part,
    /// Szczegóły z danych zdarzenia, np. rdzeń albo urządzenie.
    pub detail: String,
    /// Numer APIC procesora logicznego, który zgłosił błąd (zdarzenia procesora).
    pub apic: Option<u32>,
}

/// Liczba ze zdarzenia: dziesiętna albo szesnastkowa (0x...).
fn number(text: &str) -> Option<u32> {
    match text.strip_prefix("0x").or(text.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// Treść znacznika `<name>...</name>`.
fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let from = xml.find(&format!("<{name}>"))? + name.len() + 2;
    let len = xml[from..].find(&format!("</{name}>"))?;
    Some(&xml[from..from + len])
}

/// Wartość pola `<Data Name='name'>...</Data>`.
pub fn data<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<Data Name='{name}'>");
    let from = xml.find(&open)? + open.len();
    let len = xml[from..].find("</Data>")?;
    Some(xml[from..from + len].trim()).filter(|v| !v.is_empty())
}

/// Dni od 1970-01-01 dla daty kalendarza gregoriańskiego.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// "2026-11-09T20:32:28.8002032Z" -> sekundy od 1970 (UTC).
pub fn parse_time(text: &str) -> Option<u64> {
    let n = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, s) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    u64::try_from(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + s).ok()
}

fn part_of(id: u16) -> Part {
    match id {
        18..=21 | 28 | 29 => Part::Cpu,
        22 | 23 | 46..=49 => Part::Memory,
        16 | 17 | 40 | 41 => Part::PciExpress,
        24..=27 | 42..=45 => Part::Pci,
        _ => Part::Other,
    }
}

/// Zdarzenie z jego zapisu XML; `None` dla wpisów informacyjnych (poziom 4)
/// i takich, których nie da się odczytać.
pub fn parse(xml: &str) -> Option<Event> {
    let id: u16 = tag(xml, "EventID")?.trim().parse().ok()?;
    let level: u8 = tag(xml, "Level")?.trim().parse().ok()?;
    if level == 0 || level > 3 {
        return None;
    }
    let at = xml.find("TimeCreated SystemTime='")? + "TimeCreated SystemTime='".len();
    let unix = parse_time(&xml[at..])?;
    let part = part_of(id);
    let apic = (part == Part::Cpu).then(|| data(xml, "ApicId").and_then(number)).flatten();
    let detail = match part {
        Part::Cpu => {
            let mut parts = Vec::new();
            if let Some(apic) = data(xml, "ApicId") {
                parts.push(format!("APIC {apic}"));
            }
            if let Some(kind) = data(xml, "ErrorType") {
                parts.push(crate::trf!("typ {kind}", "type {kind}"));
            }
            if let Some(bank) = data(xml, "MCABank") {
                parts.push(crate::trf!("bank {bank}", "bank {bank}"));
            }
            parts.join(", ")
        }
        Part::PciExpress => {
            let mut parts = Vec::new();
            if let Some(name) = data(xml, "PrimaryDeviceName") {
                parts.push(name.to_owned());
            }
            if let (Some(b), Some(d), Some(f)) = (data(xml, "Bus"), data(xml, "Device"), data(xml, "Function")) {
                parts.push(format!("{b}:{d}:{f}"));
            }
            if let (Some(v), Some(d)) = (data(xml, "VendorID"), data(xml, "DeviceID")) {
                parts.push(format!("{v}:{d}"));
            }
            parts.join(", ")
        }
        Part::Memory => data(xml, "PhysicalAddress").map(|a| crate::trf!("adres {a}", "address {a}")).unwrap_or_default(),
        Part::Pci | Part::Other => String::new(),
    };
    // Zdarzenie 29 (ARM) ma poziom ostrzeżenia, choć opisuje błąd krytyczny.
    Some(Event { unix, id, fatal: level <= 2 || id == 29, part, detail, apic })
}

/// Teraz w sekundach od 1970 (UTC).
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Błędy sprzętowe zapisane od `since` (sekundy od 1970, z sekundą zapasu);
/// pusto, gdy dziennika nie da się odczytać.
pub fn since(since: u64) -> Vec<Event> {
    read(50).unwrap_or_default().into_iter().filter(|e| e.unix + 1 >= since).collect()
}

/// Krótki opis błędów, np. "2× procesor, 1× PCI Express (krytyczny)".
pub fn describe(events: &[Event]) -> String {
    let mut groups: Vec<(Part, bool, usize)> = Vec::new();
    for e in events {
        match groups.iter_mut().find(|g| g.0 == e.part && g.1 == e.fatal) {
            Some(g) => g.2 += 1,
            None => groups.push((e.part, e.fatal, 1)),
        }
    }
    groups
        .iter()
        .map(|(part, fatal, n)| format!("{n}× {}{}", part_name(*part), if *fatal { tr(" (krytyczny)", " (fatal)") } else { "" }))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Liczba błędów skorygowanych i krytycznych nie starszych niż `days` dni.
pub fn count(events: &[Event], now: u64, days: u64) -> (usize, usize) {
    let recent = events.iter().filter(|e| e.unix + days * 86_400 >= now);
    let fatal = recent.clone().filter(|e| e.fatal).count();
    (recent.count() - fatal, fatal)
}

#[cfg(windows)]
mod sys {
    use super::Event;
    use std::ffi::c_void;

    #[link(name = "wevtapi")]
    extern "system" {
        fn EvtQuery(session: isize, path: *const u16, query: *const u16, flags: u32) -> isize;
        fn EvtNext(set: isize, count: u32, events: *mut isize, timeout: u32, flags: u32, returned: *mut u32) -> i32;
        fn EvtRender(ctx: isize, fragment: isize, flags: u32, size: u32, buffer: *mut c_void, used: *mut u32, props: *mut u32) -> i32;
        fn EvtClose(handle: isize) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLastError() -> u32;
        fn FileTimeToLocalFileTime(utc: *const u64, local: *mut u64) -> i32;
        fn FileTimeToSystemTime(time: *const u64, out: *mut [u16; 8]) -> i32;
    }

    const CHANNEL_PATH: u32 = 0x1;
    const REVERSE: u32 = 0x200;
    const RENDER_XML: u32 = 1;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn render(event: isize) -> Option<String> {
        let mut used = 0u32;
        let mut props = 0u32;
        unsafe {
            // Pierwsze wywołanie podaje potrzebny rozmiar bufora (w bajtach).
            EvtRender(0, event, RENDER_XML, 0, std::ptr::null_mut(), &mut used, &mut props);
            if used == 0 || used > 4 << 20 {
                return None;
            }
            let mut buf = vec![0u16; used as usize / 2 + 1];
            if EvtRender(0, event, RENDER_XML, (buf.len() * 2) as u32, buf.as_mut_ptr() as *mut c_void, &mut used, &mut props) == 0 {
                return None;
            }
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..len]))
        }
    }

    /// Najnowsze błędy sprzętowe z dziennika "System" (najwyżej `max`).
    pub fn read(max: usize) -> Result<Vec<Event>, String> {
        let query = wide("*[System[Provider[@Name='Microsoft-Windows-WHEA-Logger']]]");
        let set = unsafe { EvtQuery(0, wide("System").as_ptr(), query.as_ptr(), CHANNEL_PATH | REVERSE) };
        if set == 0 {
            return Err(format!("EvtQuery: {}", unsafe { GetLastError() }));
        }
        let mut out = Vec::new();
        // Wpisów informacyjnych może być dużo, więc czytamy z zapasem.
        let mut seen = 0usize;
        'all: loop {
            let mut handles = [0isize; 16];
            let mut got = 0u32;
            if unsafe { EvtNext(set, handles.len() as u32, handles.as_mut_ptr(), 2000, 0, &mut got) } == 0 || got == 0 {
                break;
            }
            for h in &handles[..got as usize] {
                seen += 1;
                if out.len() < max {
                    if let Some(e) = render(*h).as_deref().and_then(super::parse) {
                        out.push(e);
                    }
                }
                unsafe { EvtClose(*h) };
            }
            if out.len() >= max || seen >= max * 20 {
                break 'all;
            }
        }
        unsafe { EvtClose(set) };
        Ok(out)
    }

    /// Wpisy dziennika `channel` pasujące do zapytania, od najnowszych, jako
    /// zapis XML; `each` zwraca `false`, żeby przerwać. Najwyżej `max` wpisów.
    pub fn query_xml(channel: &str, query: &str, max: usize, each: &mut dyn FnMut(&str) -> bool) -> Result<(), String> {
        let set = unsafe { EvtQuery(0, wide(channel).as_ptr(), wide(query).as_ptr(), CHANNEL_PATH | REVERSE) };
        if set == 0 {
            return Err(format!("EvtQuery: {}", unsafe { GetLastError() }));
        }
        let mut seen = 0usize;
        let mut more = true;
        while more {
            let mut handles = [0isize; 16];
            let mut got = 0u32;
            if unsafe { EvtNext(set, handles.len() as u32, handles.as_mut_ptr(), 2000, 0, &mut got) } == 0 || got == 0 {
                break;
            }
            for h in &handles[..got as usize] {
                seen += 1;
                if more {
                    more = render(*h).is_none_or(|xml| each(&xml)) && seen < max;
                }
                unsafe { EvtClose(*h) };
            }
        }
        unsafe { EvtClose(set) };
        Ok(())
    }

    /// Lokalna data i godzina "RRRR-MM-DD GG:MM" dla czasu UTC.
    pub fn local(unix: u64) -> String {
        let utc = (unix + 11_644_473_600) * 10_000_000;
        let mut local = 0u64;
        let mut t = [0u16; 8];
        unsafe {
            if FileTimeToLocalFileTime(&utc, &mut local) == 0 || FileTimeToSystemTime(&local, &mut t) == 0 {
                return String::new();
            }
        }
        // SYSTEMTIME: rok, miesiąc, dzień tygodnia, dzień, godzina, minuta.
        format!("{:04}-{:02}-{:02} {:02}:{:02}", t[0], t[1], t[3], t[4], t[5])
    }
}

#[cfg(not(windows))]
mod sys {
    use super::Event;
    pub fn read(_: usize) -> Result<Vec<Event>, String> {
        Ok(Vec::new())
    }
    pub fn query_xml(_: &str, _: &str, _: usize, _: &mut dyn FnMut(&str) -> bool) -> Result<(), String> {
        Ok(())
    }
    pub fn local(_: u64) -> String {
        String::new()
    }
}

pub use sys::{local, query_xml, read};

/// Stan odczytu dziennika.
#[derive(Clone, Debug, Default)]
enum State {
    #[default]
    Idle,
    Loading,
    Ready(Vec<Event>),
    Failed(String),
}

/// Karta z błędami sprzętowymi na stronie System.
#[derive(Default)]
pub struct Panel {
    state: Arc<Mutex<State>>,
}

pub fn part_name(part: Part) -> &'static str {
    match part {
        Part::Cpu => tr("procesor", "processor"),
        Part::Memory => tr("pamięć", "memory"),
        Part::PciExpress => "PCI Express",
        Part::Pci => "PCI",
        Part::Other => tr("sprzęt", "hardware"),
    }
}

/// Co zwykle oznacza skorygowany błąd danego elementu.
fn part_hint(part: Part) -> &'static str {
    match part {
        Part::Cpu => tr(
            "Błędy procesora pojawiają się zwykle po podkręceniu albo zbyt dużym obniżeniu napięcia (undervolt). Przywróć ustawienia fabryczne albo podnieś napięcie o krok.",
            "Processor errors usually appear after overclocking or undervolting too far. Restore stock settings or raise the voltage one step.",
        ),
        Part::Memory => tr(
            "Błędy pamięci wskazują na niestabilny profil XMP/EXPO albo uszkodzony moduł. Sprawdź pamięć testem i rozważ łagodniejsze taktowania.",
            "Memory errors point to an unstable XMP/EXPO profile or a faulty module. Test the memory and consider looser timings.",
        ),
        Part::PciExpress | Part::Pci => tr(
            "Błędy magistrali pochodzą zwykle od karty graficznej albo dysku NVMe: słaby styk w gnieździe, riser, zbyt wysoka generacja PCIe albo oszczędzanie energii łącza (ASPM).",
            "Bus errors usually come from the graphics card or an NVMe drive: poor contact in the slot, a riser, too high a PCIe generation or link power saving (ASPM).",
        ),
        Part::Other => tr("Szczegóły są w Podglądzie zdarzeń Windows, dziennik System, źródło WHEA-Logger.", "Details are in Windows Event Viewer, System log, source WHEA-Logger."),
    }
}

impl Panel {
    /// Czyta dziennik w tle; `repaint` odświeża okno po zakończeniu.
    pub fn load(&self, repaint: impl Fn() + Send + 'static) {
        if let Ok(mut s) = self.state.lock() {
            if matches!(*s, State::Loading) {
                return;
            }
            *s = State::Loading;
        }
        let state = self.state.clone();
        crate::spawn("whea", move || {
            let result = match read(200) {
                Ok(events) => State::Ready(events),
                Err(e) => State::Failed(e),
            };
            if let Ok(mut s) = state.lock() {
                *s = result;
            }
            repaint();
        });
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let state = self.state.lock().map(|s| s.clone()).unwrap_or_default();
        if matches!(state, State::Idle) {
            let ctx = ui.ctx().clone();
            self.load(move || ctx.request_repaint());
        }
        let hover = tr(
            "Windows zapisuje błędy zgłaszane przez sam sprzęt (WHEA): procesor, pamięć i magistralę PCI Express. Błąd skorygowany nie powoduje awarii, ale oznacza pracę na granicy stabilności - to najlepszy wczesny sygnał zbyt mocnego podkręcenia albo obniżenia napięcia. Program tylko czyta dziennik System.",
            "Windows records errors reported by the hardware itself (WHEA): processor, memory and the PCI Express bus. A corrected error does not crash anything but means the hardware runs at the edge of stability - the best early sign of too much overclocking or undervolting. The program only reads the System log.",
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Błędy sprzętowe (WHEA):", "Hardware errors (WHEA):")).strong()).on_hover_text(hover);
            match &state {
                State::Idle | State::Loading => {
                    ui.spinner();
                }
                State::Failed(e) => {
                    ui.label(RichText::new(crate::trf!("nie udało się odczytać dziennika ({e})", "could not read the log ({e})")).color(theme::warn()));
                }
                State::Ready(events) => {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                    let (corrected, fatal) = count(events, now, 30);
                    if events.is_empty() {
                        ui.label(RichText::new(tr("brak w dzienniku systemu", "none in the system log")).color(theme::ok())).on_hover_text(hover);
                    } else if corrected + fatal == 0 {
                        ui.label(
                            RichText::new(crate::trf!("brak w ostatnich 30 dniach (starszych: {})", "none in the last 30 days (older: {})", events.len()))
                                .color(theme::ok()),
                        )
                        .on_hover_text(hover);
                    } else {
                        ui.label(
                            RichText::new(crate::trf!(
                                "ostatnie 30 dni: skorygowane {corrected}, krytyczne {fatal}",
                                "last 30 days: corrected {corrected}, fatal {fatal}"
                            ))
                            .color(theme::warn()),
                        )
                        .on_hover_text(hover);
                    }
                }
            }
            if !matches!(state, State::Idle | State::Loading) && ui.small_button(tr("Odśwież", "Refresh")).clicked() {
                let ctx = ui.ctx().clone();
                self.load(move || ctx.request_repaint());
            }
        });
        let State::Ready(events) = &state else { return };
        if events.is_empty() {
            return;
        }
        egui::CollapsingHeader::new(crate::trf!("Ostatnie błędy ({})", "Latest errors ({})", events.len().min(20))).id_salt("whea_list").show(ui, |ui| {
            egui::Grid::new("whea_events").striped(true).num_columns(4).spacing([18.0, 4.0]).show(ui, |ui| {
                for e in events.iter().take(20) {
                    ui.label(local(e.unix));
                    let (kind, color) =
                        if e.fatal { (tr("krytyczny", "fatal"), theme::warn()) } else { (tr("skorygowany", "corrected"), theme::text()) };
                    ui.label(RichText::new(kind).color(color));
                    ui.label(part_name(e.part)).on_hover_text(part_hint(e.part));
                    ui.label(RichText::new(crate::trf!("{}  (zdarzenie {})", "{}  (event {})", e.detail, e.id)).color(theme::muted()));
                    ui.end_row();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CPU: &str = "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Microsoft-Windows-WHEA-Logger' Guid='{c26c4f3c-3f66-4e99-8f8a-39405cfed220}'/><EventID>19</EventID><Version>0</Version><Level>3</Level><Task>0</Task><TimeCreated SystemTime='2026-11-09T20:32:28.8002032Z'/><Channel>System</Channel></System><EventData><Data Name='ErrorSource'>1</Data><Data Name='ApicId'>4</Data><Data Name='MCABank'>0</Data><Data Name='ErrorType'>10</Data><Data Name='Length'>928</Data></EventData></Event>";

    #[test]
    fn errors_are_grouped_in_the_description() {
        let e = |part, fatal| Event { unix: 0, id: 19, fatal, part, detail: String::new(), apic: None };
        assert_eq!(describe(&[]), "");
        let list = [e(Part::Cpu, false), e(Part::PciExpress, true), e(Part::Cpu, false)];
        let text = describe(&list);
        assert!(text.starts_with("2× "), "{text}");
        assert!(text.contains("1× PCI Express"), "{text}");
    }

    #[test]
    fn time_parsing() {
        assert_eq!(parse_time("1970-01-01T00:00:00.0000000Z"), Some(0));
        assert_eq!(parse_time("2000-03-01T00:00:00Z"), Some(951_868_800));
        assert_eq!(parse_time("2026-11-09T20:32:28.8002032Z"), Some(1_794_256_348));
        assert_eq!(parse_time("2026-13-09T20:32:28Z"), None);
        assert_eq!(parse_time("garbage"), None);
    }

    #[test]
    fn event_parsing() {
        let e = parse(CPU).unwrap();
        assert_eq!((e.id, e.fatal, e.part, e.unix), (19, false, Part::Cpu, 1_794_256_348));
        assert!(e.detail.contains("APIC 4") && e.detail.contains("10") && e.detail.contains("bank 0"));
        // Krytyczny błąd PCI Express z nazwą urządzenia.
        let pci = CPU
            .replace("<EventID>19<", "<EventID>16<")
            .replace("<Level>3<", "<Level>2<")
            .replace("<Data Name='ApicId'>4</Data>", "<Data Name='Bus'>0x1</Data><Data Name='Device'>0x0</Data><Data Name='Function'>0x0</Data><Data Name='VendorID'>0x10DE</Data><Data Name='DeviceID'>0x2F04</Data>");
        let e = parse(&pci).unwrap();
        assert_eq!((e.fatal, e.part), (true, Part::PciExpress));
        assert_eq!(e.detail, "0x1:0x0:0x0, 0x10DE:0x2F04");
        // Wpis informacyjny (poziom 4) nie jest błędem.
        assert_eq!(parse(&CPU.replace("<Level>3<", "<Level>4<")), None);
        assert_eq!(parse("<Event></Event>"), None);
        assert_eq!(part_of(47), Part::Memory);
        assert_eq!(part_of(2), Part::Other);
    }

    #[test]
    fn counting() {
        let e = |unix, fatal| Event { unix, id: 19, fatal, part: Part::Cpu, detail: String::new(), apic: None };
        let day = 86_400;
        let now = 100 * day;
        let events = [e(now - day, false), e(now - 2 * day, true), e(now - 40 * day, false)];
        assert_eq!(count(&events, now, 30), (1, 1));
        assert_eq!(count(&events, now, 60), (2, 1));
        assert_eq!(count(&[], now, 30), (0, 0));
    }

    /// Dziennik tego komputera: `cargo test whea_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn whea_live() {
        let events = read(200).expect("read");
        eprintln!("{} hardware errors in the System log", events.len());
        for e in events.iter().take(10) {
            eprintln!("{} id {} fatal {} {:?} {}", local(e.unix), e.id, e.fatal, e.part, e.detail);
        }
        eprintln!("local time check: {}", local(1_794_256_348));
    }
}
