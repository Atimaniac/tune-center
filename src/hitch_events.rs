//! Dalsze przyczyny zacięć z danych, które Windows już zapisuje - tylko
//! obserwacja, nic nie trafia do gry:
//!
//! - **karta zajęta przez inny program**: zdarzenia DxgKrnl o pracy kolejek
//!   karty (450/451 przy sprzętowym planowaniu HAGS, 175/177 bez niego) razem
//!   ze spisem urządzeń, kontekstów i kolejek mówią, który program pracował na
//!   tym samym silniku karty co gra. Ta sama metoda co w bibliotece Microsoft
//!   `dxtimingcapturelibrary` i PresentMon: zadanie liczy się od zakończenia
//!   poprzedniego na tym silniku,
//! - **reset karty**: zdarzenia TDR DxgKrnl (540, 541, 547), wpisy sterownika
//!   i zrzuty `LiveKernelReports`,
//! - **zatrzymanie systemu na zapis zrzutu pamięci**: dziennik Kernel-LiveDump
//!   (zdarzenie 167 podaje, na ile milisekund stanęły wszystkie rdzenie),
//! - **zmiana trybu ekranu, przebudowa obrazu gry, zmiana aktywnego okna**,
//! - **urządzenia** podłączane, znikające albo blokujące kolejkę sterowników
//!   (dzienniki Kernel-PnP) i **dysk, który przestał odpowiadać** (Storport).

use std::collections::{HashMap, VecDeque};

// --------------------------- praca karty -------------------------------------

/// Długość przedziału, w którym sumowana jest praca karty (ms).
const SLOT_MS: f64 = 5.0;
/// Najwięcej pamiętanych przedziałów (kilka godzin pomiaru).
const SLOTS_MAX: usize = 4_000_000;
/// Krótsza praca w przedziale nie jest pamiętana (np. sama kompozycja pulpitu).
const SLOT_MIN_MS: f32 = 0.5;

/// Silnik karty: adapter i numer węzła (3D, kopiowanie, wideo...).
pub type Node = (u64, u32);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Slot {
    at: i64,
    pid: u32,
    node: Node,
    ms: f32,
}

/// Kto i kiedy pracował na karcie graficznej.
#[derive(Default)]
pub struct GpuWork {
    ms_per_tick: f64,
    /// Urządzenie -> (proces, adapter).
    devices: HashMap<u64, (u32, u64)>,
    /// Kontekst -> (urządzenie, węzeł).
    contexts: HashMap<u64, (u64, u32)>,
    /// Sprzętowa kolejka -> kontekst.
    queues: HashMap<u64, u64>,
    /// Zadania oddane karcie, w kolejności: (numer, chwila).
    open: HashMap<u64, VecDeque<(u64, i64)>>,
    /// Koniec ostatniego zadania na każdym silniku.
    last: HashMap<Node, i64>,
    slots: Vec<Slot>,
    /// Łączna praca procesu na silniku (ms) - do wskazania silnika gry.
    total: HashMap<(u32, Node), f64>,
}

impl GpuWork {
    pub fn set_tick(&mut self, ms_per_tick: f64) {
        self.ms_per_tick = ms_per_tick;
    }

    pub fn device(&mut self, device: u64, pid: u32, adapter: u64) {
        self.devices.insert(device, (pid, adapter));
    }

    pub fn context(&mut self, context: u64, device: u64, node: u32) {
        self.contexts.insert(context, (device, node));
    }

    pub fn queue(&mut self, queue: u64, context: u64) {
        self.queues.insert(queue, context);
    }

    /// Zadanie `seq` kolejki (albo kontekstu) `key` trafiło do karty.
    pub fn start(&mut self, key: u64, seq: u64, at: i64) {
        let q = self.open.entry(key).or_default();
        // Zgubione zakończenia nie mogą rosnąć bez końca.
        if q.len() >= 256 {
            q.pop_front();
        }
        q.push_back((seq, at));
    }

    /// Karta zakończyła zadania kolejki `key` do numeru `seq` włącznie
    /// (przy HAGS zakończenia przychodzą zbiorczo).
    pub fn finish(&mut self, key: u64, seq: u64, at: i64) {
        let mut first = None;
        if let Some(q) = self.open.get_mut(&key) {
            while q.front().is_some_and(|(s, _)| *s <= seq) {
                let (_, t) = q.pop_front().unwrap_or_default();
                first.get_or_insert(t);
            }
        }
        let Some(submitted) = first else { return };
        let context = self.queues.get(&key).copied().unwrap_or(key);
        let Some(&(device, node)) = self.contexts.get(&context) else { return };
        let Some(&(pid, adapter)) = self.devices.get(&device) else { return };
        let node = (adapter, node);
        let from = submitted.max(self.last.get(&node).copied().unwrap_or(i64::MIN));
        self.last.insert(node, at);
        if pid != 0 && at > from {
            self.worked(pid, node, from, at);
        }
    }

    fn worked(&mut self, pid: u32, node: Node, from: i64, to: i64) {
        if self.ms_per_tick <= 0.0 {
            return;
        }
        *self.total.entry((pid, node)).or_default() += (to - from) as f64 * self.ms_per_tick;
        let size = ((SLOT_MS / self.ms_per_tick) as i64).max(1);
        // Zadanie dłuższe niż 2 s to zawieszona karta - nie liczymy dalej.
        let mut at = from.max(to - size * 400);
        while at < to {
            let slot = at.div_euclid(size) * size;
            let end = (slot + size).min(to);
            let ms = ((end - at) as f64 * self.ms_per_tick) as f32;
            match self.slots.iter_mut().rev().take(64).find(|s| s.at == slot && s.pid == pid && s.node == node) {
                Some(s) => s.ms += ms,
                None => {
                    // Zamknięte przedziały z drobną pracą nie są potrzebne.
                    if let Some(i) = self.slots.len().checked_sub(48) {
                        if self.slots[i].ms < SLOT_MIN_MS && slot - self.slots[i].at > size * 4 {
                            self.slots.remove(i);
                        }
                    }
                    if self.slots.len() < SLOTS_MAX {
                        self.slots.push(Slot { at: slot, pid, node, ms });
                    }
                }
            }
            at = end;
        }
    }

    /// Inny program, który najdłużej pracował na silniku karty używanym przez
    /// grę `pid` w oknie `start..=end`: (proces, ms).
    pub fn other(&self, pid: u32, start: i64, end: i64) -> Option<(u32, f32)> {
        if self.ms_per_tick <= 0.0 {
            return None;
        }
        // Silnik gry: ten, na którym pracowała najdłużej.
        let node = self.total.iter().filter(|((p, _), _)| *p == pid).max_by(|a, b| a.1.total_cmp(b.1)).map(|((_, n), _)| *n)?;
        let size = ((SLOT_MS / self.ms_per_tick) as i64).max(1);
        // Przedziały są dopisywane prawie w kolejności czasu (zapas 2 s).
        let slack = size * 400;
        let from = self.slots.partition_point(|s| s.at < start - slack);
        let mut sum: HashMap<u32, f32> = HashMap::new();
        for s in self.slots[from..].iter().take_while(|s| s.at <= end + slack) {
            if s.node != node || s.pid == pid {
                continue;
            }
            // Część przedziału przypadająca na okno.
            let overlap = (s.at + size).min(end) - s.at.max(start);
            if overlap > 0 {
                *sum.entry(s.pid).or_default() += s.ms * (overlap as f32 / size as f32).min(1.0);
            }
        }
        sum.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
    }

    /// Praca samej gry `pid` na jej silniku karty w oknie `start..=end` (ms).
    pub fn own(&self, pid: u32, start: i64, end: i64) -> f32 {
        if self.ms_per_tick <= 0.0 {
            return 0.0;
        }
        let Some(node) = self.total.iter().filter(|((p, _), _)| *p == pid).max_by(|a, b| a.1.total_cmp(b.1)).map(|((_, n), _)| *n) else {
            return 0.0;
        };
        let size = ((SLOT_MS / self.ms_per_tick) as i64).max(1);
        let slack = size * 400;
        let from = self.slots.partition_point(|s| s.at < start - slack);
        let mut sum = 0.0f32;
        for s in self.slots[from..].iter().take_while(|s| s.at <= end + slack) {
            if s.node != node || s.pid != pid {
                continue;
            }
            let overlap = (s.at + size).min(end) - s.at.max(start);
            if overlap > 0 {
                sum += s.ms * (overlap as f32 / size as f32).min(1.0);
            }
        }
        sum
    }

    /// Zajęcie silnika gry `pid` (0-1) w kolejnych odcinkach po `window`
    /// taktów od `from`: wszystkie programy razem, bo karta jest pełna także
    /// wtedy, gdy dzieli ją ktoś jeszcze.
    pub fn busy(&self, pid: u32, from: i64, window: i64, count: usize) -> Vec<f32> {
        let Some(node) = self.total.iter().filter(|((p, _), _)| *p == pid).max_by(|a, b| a.1.total_cmp(b.1)).map(|((_, n), _)| *n) else {
            return Vec::new();
        };
        if self.ms_per_tick <= 0.0 || window <= 0 {
            return Vec::new();
        }
        let mut out = vec![0.0f32; count];
        let window_ms = (window as f64 * self.ms_per_tick) as f32;
        let first = self.slots.partition_point(|s| s.at < from - window);
        for s in self.slots[first..].iter().filter(|s| s.node == node && s.at >= from) {
            if let Some(v) = out.get_mut(((s.at - from) / window) as usize) {
                *v += s.ms / window_ms;
            }
        }
        out
    }

    /// Łączna praca każdego programu na silniku gry (ms), od największej.
    #[cfg(test)]
    pub fn totals(&self, pid: u32) -> Vec<(u32, f64)> {
        let Some(node) = self.total.iter().filter(|((p, _), _)| *p == pid).max_by(|a, b| a.1.total_cmp(b.1)).map(|((_, n), _)| *n) else {
            return Vec::new();
        };
        let mut v: Vec<(u32, f64)> = self.total.iter().filter(|((_, n), _)| *n == node).map(|((p, _), ms)| (*p, *ms)).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v
    }

    /// Liczba pamiętanych przedziałów (do oceny kosztu).
    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.slots.len()
    }
}

// --------------------------- pojedyncze zdarzenia ----------------------------

/// Zdarzenie, które samo zatrzymuje grę na chwilę.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moment {
    /// Karta graficzna przestała odpowiadać i została zresetowana.
    GpuReset,
    /// Windows zatrzymał wszystkie rdzenie, żeby zapisać zrzut pamięci.
    MemoryDump,
    /// Zmiana trybu ekranu albo podłączenie/zgaszenie monitora.
    DisplayMode,
    /// Gra (proces) przebudowała obraz: rozmiar, pełny ekran.
    SwapChain(u32),
    /// Aktywne okno przeszło z procesu do procesu.
    Focus(u32, u32),
    /// Urządzenie podłączone, odłączone albo blokujące sterowniki.
    Device(String),
    /// Dysk nie odpowiedział w terminie albo został zresetowany.
    DiskStall,
}

/// Moment z okresem, którego dotyczy (takty licznika).
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub from: i64,
    pub to: i64,
    pub what: Moment,
}

// --------------------------- dziennik Windows --------------------------------

/// Dzienniki poza "System" i "Application" oraz numery wpisów, które coś mówią
/// o zacięciach. Poziom wpisu nie wystarcza: zapis zrzutu pamięci to tylko
/// "Informacja", a Storport zgłasza jako błędy zwykłe odmowy poleceń (524, 549).
pub const CHANNELS: &[(&str, &[u32])] = &[
    ("Microsoft-Windows-Kernel-LiveDump/Operational", &[167]),
    ("Microsoft-Windows-WerKernel/Operational", &[1001]),
    ("Microsoft-Windows-Kernel-PnP/Driver Watchdog", &[901, 903, 905, 907, 909]),
    ("Microsoft-Windows-Kernel-PnP/Device Management", &[1010, 1011]),
    ("Microsoft-Windows-Kernel-PnP/Configuration", &[410, 411]),
    ("Microsoft-Windows-Storage-Storport/Operational", &[500, 501, 502, 550, 551, 554, 557]),
    ("Microsoft-Windows-Diagnostics-Performance/Operational", &[500, 501]),
];

/// Zapytanie dziennika: wpisy o podanych numerach od chwili `since`.
pub fn query(ids: &[u32], since: &str) -> String {
    let ids: Vec<String> = ids.iter().map(|i| format!("EventID={i}")).collect();
    format!("*[System[({}) and TimeCreated[@SystemTime>='{since}']]]", ids.join(" or "))
}

/// Wpis dziennika zamieniony na znaczenie dla gry.
#[derive(Clone, Debug, PartialEq)]
pub struct Meaning {
    /// Co się stało; `None` - sama informacja, bez związku z chwilą zacięcia.
    pub what: Option<Moment>,
    /// Ile trwało przed zapisem wpisu (ms).
    pub before_ms: f64,
    /// Ile może trwać po zapisie wpisu (ms).
    pub after_ms: f64,
    pub detail: String,
}

/// Wartość pola wpisu z zamienionymi znakami XML.
pub(crate) fn field(xml: &str, name: &str) -> Option<String> {
    crate::whea::data(xml, name).map(|v| v.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
}

/// Urządzenia, których pojawianie się nie ma związku z grą: kopie woluminów,
/// urządzenia programowe i wirtualne.
fn virtual_device(id: &str) -> bool {
    let id = id.to_ascii_uppercase();
    ["STORAGE\\", "SWD\\", "ROOT\\", "SW\\", "SCSI\\", "HTREE\\", "VHF\\", "LGHUBDEVICE\\"].iter().any(|p| id.starts_with(p))
}

/// Nazwa urządzenia dla użytkownika: z Windows (`friendly`), a bez niej skrót
/// identyfikatora. Monitor i Bluetooth są nazwane wprost.
fn shown_name(id: &str, friendly: &dyn Fn(&str) -> Option<String>) -> String {
    let name = friendly(id).map(|n| n.trim().trim_end_matches("%0").trim().to_owned()).filter(|n| !n.is_empty());
    let upper = id.to_ascii_uppercase();
    if upper.starts_with("DISPLAY\\") {
        return format!("{} {}", crate::i18n::tr("monitor", "monitor"), device_name(id).trim_start_matches("DISPLAY ")).trim().to_owned();
    }
    if upper.starts_with("BTH") {
        return name.map_or("Bluetooth".to_owned(), |n| format!("Bluetooth {n}"));
    }
    name.unwrap_or_else(|| device_name(id))
}

/// Krótki opis urządzenia z jego identyfikatora: szyna i numery producenta i
/// produktu ("USB VID_046D&PID_C343").
pub fn device_name(id: &str) -> String {
    let mut parts = id.split('\\');
    let bus = parts.next().unwrap_or_default();
    let hw: Vec<&str> = parts.next().unwrap_or_default().split('&').filter(|p| !p.starts_with("REV_") && !p.starts_with("SUBSYS_") && !p.starts_with("MI_") && !p.starts_with("COL")).take(2).collect();
    format!("{bus} {}", hw.join("&")).trim().to_owned()
}

/// Znaczenie wpisu z dzienników `CHANNELS`; `None` - wpis bez znaczenia dla gry.
pub fn meaning(provider: &str, id: u32, xml: &str, friendly: &dyn Fn(&str) -> Option<String>) -> Option<Meaning> {
    let p = provider.strip_prefix("Microsoft-Windows-").unwrap_or(provider);
    let num = |name: &str| field(xml, name).and_then(|v| v.parse::<f64>().ok());
    let some = |what: Moment, before_ms: f64, after_ms: f64, detail: String| Some(Meaning { what: Some(what), before_ms, after_ms, detail });
    match (p, id) {
        ("Kernel-LiveDump", 167) => {
            let ms = num("SystemQuiescedDuration_ms")?;
            some(Moment::MemoryDump, ms, 50.0, format!("{ms:.0} ms"))
        }
        // Nadzór sterownika obrazu poprosił o zrzut: karta nie odpowiadała
        // (domyślnie 2 s), po wpisie trwa jeszcze jej ponowne uruchomienie.
        ("WerKernel", 1001) => (field(xml, "ComponentName")? == "WATCHDOG").then(|| Meaning {
            what: Some(Moment::GpuReset),
            before_ms: 2500.0,
            after_ms: 2500.0,
            detail: "WATCHDOG".to_owned(),
        }),
        ("Kernel-PnP", 901 | 903 | 905 | 907 | 909) => {
            let ms = num("ElapsedTimeMs")?;
            let who = field(xml, "ServiceName").or_else(|| field(xml, "DriverName")).or_else(|| field(xml, "DeviceInstanceId").map(|d| shown_name(&d, friendly)))?;
            some(Moment::Device(who.clone()), ms, 0.0, format!("{who}, {ms:.0} ms"))
        }
        ("Kernel-PnP", 410 | 411 | 1010 | 1011) => {
            let device = field(xml, "DeviceInstanceId")?;
            if virtual_device(&device) {
                return None;
            }
            let name = shown_name(&device, friendly);
            some(Moment::Device(name.clone()), 1000.0, 500.0, name)
        }
        ("StorPort", _) => {
            let disk = [field(xml, "VendorId"), field(xml, "ProductId")].into_iter().flatten().map(|v| v.trim().to_owned()).collect::<Vec<_>>().join(" ");
            // Wpis powstaje po odczekaniu limitu: czas zadania, gdy jest podany.
            let ms = num("RequestDuration_ms").or_else(|| num("SrbTimeout").map(|s| s * 1000.0)).unwrap_or(1000.0);
            some(Moment::DiskStall, ms.min(60_000.0), 500.0, disk.trim().to_owned())
        }
        // Menedżer okien zgłasza to po fakcie, bez chwili zdarzenia.
        ("Diagnostics-Performance", 500 | 501) => Some(Meaning { what: None, before_ms: 0.0, after_ms: 0.0, detail: "DWM".to_owned() }),
        _ => None,
    }
}

/// Wpis sterownika karty w dzienniku System oznaczający jej reset: 4101 Windows
/// ("sterownik ekranu przestał odpowiadać") i wpisy NVIDIA z tekstem "TDR".
pub fn is_gpu_reset(provider: &str, id: u32, detail: &str) -> bool {
    let p = provider.to_ascii_lowercase();
    (p == "display" && id == 4101) || (p == "nvlddmkm" && detail.contains("TDR"))
}

/// Najbardziej mówiące pole wpisu: sterownik NVIDIA podaje najpierw nazwę
/// urządzenia, a dopiero potem treść błędu.
pub fn best_detail(values: &[String]) -> String {
    let useful = |v: &&String| !v.is_empty() && !v.starts_with("\\Device\\Video") && !v.starts_with("\\Device\\0000");
    values.iter().find(useful).or(values.first()).cloned().unwrap_or_default()
}

// --------------------------------- testy -------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// Takt = 0,001 ms; gra 7 i program 9 na węźle 0, wideo 9 na węźle 4.
    fn card() -> GpuWork {
        let mut g = GpuWork::default();
        g.set_tick(0.001);
        for (device, pid) in [(70, 7), (90, 9)] {
            g.device(device, pid, 1);
        }
        g.context(700, 70, 0);
        g.context(900, 90, 0);
        g.context(904, 90, 4);
        g.queue(71, 700);
        g.queue(91, 900);
        g.queue(94, 904);
        g
    }

    #[test]
    fn other_program_on_the_games_engine() {
        let mut g = card();
        // Gra 0-5 ms; program dostał kartę po niej i trzymał ją do 25 ms.
        g.start(71, 1, 0);
        g.start(91, 1, 1_000);
        g.finish(71, 1, 5_000);
        g.finish(91, 1, 25_000);
        // Wideo tego samego programu na innym silniku nie zabiera karty grze.
        g.start(94, 1, 0);
        g.finish(94, 1, 30_000);
        let (pid, ms) = g.other(7, 0, 30_000).unwrap();
        assert_eq!(pid, 9);
        // Czas liczony od końca zadania gry, nie od oddania zadania.
        assert!((ms - 20.0).abs() < 0.1, "{ms}");
        // Okno obejmujące połowę pracy programu.
        let (_, half) = g.other(7, 15_000, 30_000).unwrap();
        assert!((half - 10.0).abs() < 0.1, "{half}");
        // Z punktu widzenia programu 9 kartę zajmowała gra - ale nie na wideo.
        assert!(g.other(9, 0, 30_000).is_none());
        assert!(g.other(123, 0, 30_000).is_none());
    }

    #[test]
    fn batched_completions_and_unknown_queues() {
        let mut g = card();
        // Zakończenie o numerze 3 zamyka też zadania 1 i 2.
        for (seq, at) in [(1, 0), (2, 2_000), (3, 4_000)] {
            g.start(71, seq, at);
        }
        g.finish(71, 3, 9_000);
        g.finish(71, 3, 12_000);
        assert!((g.totals(7)[0].1 - 9.0).abs() < 0.01);
        // Kolejka spoza spisu i zakończenie bez początku nic nie zmieniają.
        g.start(555, 1, 0);
        g.finish(555, 1, 50_000);
        g.finish(91, 9, 50_000);
        assert_eq!(g.totals(7).len(), 1);
        // Bez HAGS kluczem jest sam kontekst.
        g.start(900, 1, 10_000);
        g.finish(900, 1, 14_000);
        assert!((g.other(7, 0, 20_000).unwrap().1 - 4.0).abs() < 0.1);
    }

    #[test]
    fn small_work_is_not_kept_forever() {
        let mut g = card();
        for i in 0..5_000i64 {
            // Pulpit: 0,2 ms co 5 ms.
            g.start(91, i as u64, i * 5_000);
            g.finish(91, i as u64, i * 5_000 + 200);
        }
        assert!(g.kept() < 100, "{}", g.kept());
    }

    fn none(_: &str) -> Option<String> {
        None
    }

    fn event(provider: &str, id: u32, data: &[(&str, &str)]) -> String {
        let fields: String = data.iter().map(|(n, v)| format!("<Data Name='{n}'>{v}</Data>")).collect();
        format!("<Event><System><Provider Name='{provider}'/><EventID>{id}</EventID></System><EventData>{fields}</EventData></Event>")
    }

    #[test]
    fn log_entries_with_meaning() {
        // Prawdziwe wartości z komputera testowego (2026-12-04).
        let xml = event("Microsoft-Windows-Kernel-LiveDump", 167, &[("MemoryCaptureDuration_ms", "306"), ("SystemQuiescedDuration_ms", "305")]);
        let m = meaning("Microsoft-Windows-Kernel-LiveDump", 167, &xml, &none).unwrap();
        assert_eq!((m.what, m.before_ms, m.detail.as_str()), (Some(Moment::MemoryDump), 305.0, "305 ms"));

        let xml = event("Microsoft-Windows-WerKernel", 1001, &[("ComponentName", "WATCHDOG"), ("GrantedPolicy", "1")]);
        assert_eq!(meaning("Microsoft-Windows-WerKernel", 1001, &xml, &none).unwrap().what, Some(Moment::GpuReset));
        let xml = event("Microsoft-Windows-WerKernel", 1001, &[("ComponentName", "PoW32kWatchdog")]);
        assert!(meaning("Microsoft-Windows-WerKernel", 1001, &xml, &none).is_none());

        let xml = event("Microsoft-Windows-Kernel-PnP", 901, &[("DeviceInstanceId", r"ROOT\SYSTEM\0001"), ("ServiceName", "logi_joy_bus_enum"), ("ElapsedTimeMs", "5236")]);
        let m = meaning("Microsoft-Windows-Kernel-PnP", 901, &xml, &none).unwrap();
        assert_eq!((m.what, m.before_ms), (Some(Moment::Device("logi_joy_bus_enum".into())), 5236.0));

        let usb = event("Microsoft-Windows-Kernel-PnP", 1011, &[("DeviceInstanceId", r"USB\VID_046D&amp;PID_C343\5&amp;c454196&amp;0&amp;1")]);
        assert_eq!(meaning("Microsoft-Windows-Kernel-PnP", 1011, &usb, &none).unwrap().what, Some(Moment::Device("USB VID_046D&PID_C343".into())));
        // Z nazwą z Windows; monitor po modelu.
        let named = |_: &str| Some("Logitech LIGHTSPEED".to_owned());
        assert_eq!(meaning("Microsoft-Windows-Kernel-PnP", 1011, &usb, &named).unwrap().detail, "Logitech LIGHTSPEED");
        assert!(shown_name(r"DISPLAY\LEN68CF\4&1", &named).ends_with("LEN68CF"));
        assert_eq!(shown_name(r"BTHENUM\{0000110b}_VID&0001\7", &none), "Bluetooth");
        // Kopie woluminów pojawiają się przy kopii zapasowej - to nie urządzenie.
        let snap = event("Microsoft-Windows-Kernel-PnP", 1010, &[("DeviceInstanceId", r"STORAGE\VolumeSnapshot\HarddiskVolumeSnapshot1")]);
        assert!(meaning("Microsoft-Windows-Kernel-PnP", 1010, &snap, &none).is_none());

        let disk = event("Microsoft-Windows-StorPort", 557, &[("VendorId", "NVMe    "), ("ProductId", "SSD X"), ("RequestDuration_ms", "3200")]);
        let m = meaning("Microsoft-Windows-StorPort", 557, &disk, &none).unwrap();
        assert_eq!((m.what, m.before_ms, m.detail.as_str()), (Some(Moment::DiskStall), 3200.0, "NVMe SSD X"));

        // Zgłoszenie DWM nie ma chwili zdarzenia.
        assert_eq!(meaning("Microsoft-Windows-Diagnostics-Performance", 500, &event("x", 500, &[]), &none).unwrap().what, None);
    }

    #[test]
    fn card_reset_entries() {
        assert!(is_gpu_reset("Display", 4101, ""));
        assert!(is_gpu_reset("nvlddmkm", 153, "UCodeReset TDR occurred on GPUID:100"));
        assert!(!is_gpu_reset("nvlddmkm", 153, "Error occurred on GPUID: 100"));
        assert!(!is_gpu_reset("disk", 153, "TDR"));
        // Treść błędu zamiast nazwy urządzenia.
        let v = [r"\Device\Video3".to_owned(), "Resetting TDR occurred on GPUID:100".to_owned()];
        assert_eq!(best_detail(&v), "Resetting TDR occurred on GPUID:100");
        assert_eq!(best_detail(&[r"\Device\Harddisk1\DR1".to_owned()]), r"\Device\Harddisk1\DR1");
        assert_eq!(best_detail(&[]), "");
    }

    #[test]
    fn query_by_event_ids() {
        assert_eq!(
            query(&[500, 557], "2026-12-12T00:00:00.000Z"),
            "*[System[(EventID=500 or EventID=557) and TimeCreated[@SystemTime>='2026-12-12T00:00:00.000Z']]]"
        );
        assert_eq!(device_name(r"HID\VID_046D&PID_C54D&MI_00\7&3C8"), "HID VID_046D&PID_C54D");
    }
}
