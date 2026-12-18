//! Dodatkowe ślady do wyjaśniania zacięć (zebrane w trakcie pomiaru FPS):
//!
//! - spowolnienie karty graficznej (NVML: hamulec zasilania, spowolnienie
//!   sprzętowe, temperatura) - odczyt co pół sekundy,
//! - zmiana drogi klatki na ekran (flip niezależny <-> kompozycja pulpitu),
//! - start procesów i zadań Harmonogramu zadań, biblioteki DLL wczytane do
//!   gry, spóźnienia kompozytora pulpitu (DWM),
//! - odczyty myszy przez Windows (mysz 4-8 kHz), otwarcia urządzeń HID
//!   (skanowanie kontrolerów, np. Steam Input),
//! - znaczniki etapów klatki z gier z NVIDIA Reflex.
//!
//! Czasy w taktach licznika wydajności (QPC), jak w reszcie pomiaru.

use std::collections::HashMap;

use crate::stutter::push_recent;

/// Powód spowolnienia karty graficznej odczytany z NVML.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuSlow {
    /// Hamulec zasilania: zasilacz albo złącze zgłosiło przeciążenie.
    PowerBrake,
    /// Spowolnienie sprzętowe (temperatura albo zasilanie poza normą).
    Hardware,
    /// Limit temperatury karty albo pamięci.
    Thermal,
}

impl GpuSlow {
    /// Klucz zapisywany w przyczynie zacięcia (bez tłumaczenia).
    pub fn key(self) -> &'static str {
        match self {
            GpuSlow::PowerBrake => "power-brake",
            GpuSlow::Hardware => "hw-slowdown",
            GpuSlow::Thermal => "thermal",
        }
    }
}

/// Bity `nvmlDeviceGetCurrentClocksEventReasons` (nvml.h): SW thermal 0x20,
/// HW thermal 0x40, HW power brake 0x80, HW slowdown 0x08. Limit mocy (0x04),
/// bezczynność i ustawienia aplikacji to zwykła praca karty - pomijane.
pub fn gpu_slow(reasons: u64) -> Option<GpuSlow> {
    if reasons & 0x80 != 0 {
        Some(GpuSlow::PowerBrake)
    } else if reasons & (0x20 | 0x40) != 0 {
        Some(GpuSlow::Thermal)
    } else if reasons & 0x08 != 0 {
        Some(GpuSlow::Hardware)
    } else {
        None
    }
}

/// Etap klatki gry z NVIDIA Reflex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Logika gry (symulacja).
    Simulation,
    /// Przygotowanie i wysłanie renderowania.
    Render,
    /// Wywołanie Present (sterownik i system).
    Present,
}

impl Stage {
    pub fn key(self) -> &'static str {
        match self {
            Stage::Simulation => "simulation",
            Stage::Render => "render",
            Stage::Present => "present",
        }
    }
}

/// Znaczniki PCL: początek i koniec symulacji (0, 1), wysyłania renderowania
/// (2, 3) i Present (4, 5).
fn stage_of(marker: u64) -> Option<(Stage, bool)> {
    Some(match marker {
        0 => (Stage::Simulation, true),
        1 => (Stage::Simulation, false),
        2 => (Stage::Render, true),
        3 => (Stage::Render, false),
        4 => (Stage::Present, true),
        5 => (Stage::Present, false),
        _ => return None,
    })
}

const CAP: usize = 200_000;

/// Zdarzenie systemu, które może zatrzymać grę (druga runda przyczyn).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Inny program przełączył plan zasilania (ścieżka programu).
    PowerScheme(String),
    /// Oszczędzanie energii Windows włączone albo wyłączone.
    EnergySaver,
    /// Strefa termiczna ACPI (płyta, laptop) zaczęła chłodzić procesor.
    ThermalZone(String),
    /// Metoda firmware ACPI (nazwa) wykonywana przez `ms`.
    Acpi(String),
    /// Proces zamrożony (np. przez inny program).
    Frozen(u32),
    /// Priorytet wątku obniżony: proces, wątek, rodzaj ("cpu", "io", "page").
    Priority(u32, u32, &'static str),
    /// Zmiana domyślnego urządzenia dźwięku albo jego stanu (nazwa).
    AudioDevice(String),
    /// Migawka VSS wstrzymała zapisy na dyskach.
    Snapshot,
    /// Windows obciął budżet pamięci karty procesu.
    VramBudget(u32),
    /// Przechwytywanie ekranu (duplikacja) rozpoczęte albo zakończone.
    Capture,
    /// Skanowanie sieci Wi-Fi.
    WifiScan,
    /// Urządzenie USB budziło się z uśpienia.
    UsbWake,
    /// Reset portu, huba albo kontrolera USB.
    UsbReset,
    /// Ograniczenie procesora: "thermal" (strefa), "bios" (_PPC), "platform" (PCC).
    CpuCap(&'static str),
    /// Inny program uruchomił sesję śledzenia zdarzeń (nazwa sesji).
    TraceSession(String),
    /// Zmiana profilu zarządzania procesorem (nazwa profilu).
    Profile(String),
    /// Przerwanie urządzenia przeniesione na inny rdzeń (adres procedury).
    IrqMoved(u64),
    /// Sterownik długo przydzielał ciągłą pamięć fizyczną.
    Alloc,
    // --- trzecia runda ---
    /// Zrzut pamięci na żywo (kod błędu, np. "141").
    LiveDump(String),
    /// Odśmiecanie pamięci .NET w procesie: proces, generacja.
    Gc(u32, u32),
    /// Odbudowa listy trybów ekranu.
    ModeCache,
    /// Wątek procesu czekał na blokadę sterownika karty.
    AdapterWait(u32),
    /// Proces trzymał wyłączną blokadę sterownika karty.
    AdapterHeld(u32),
    /// Menedżer pamięci karty wstrzymał urządzenie albo porządkował segment.
    VramManager,
    /// Proces czekał na przeniesienie danych do pamięci karty (czy ponad budżet).
    Residency(u32, bool),
    /// Przydział pamięci karty przez proces (bajty).
    GpuAlloc(u32, u64),
    /// Sprawdzanie podpisu pliku wczytywanego przez proces (nazwa pliku).
    CodeCheck(u32, String),
    /// Wątek procesu czekał na zapis rejestru na dysk.
    RegistryWait(u32),
    /// Urządzenie PnP: wykrywanie, start, usunięcie, reset (nazwa).
    Pnp(String),
    /// Opóźnione przełączenie karty na pracę procesu.
    Preempt(u32),
    /// DWM odbudował urządzenie albo zmienił okres odświeżania.
    DwmChange,
    /// Zmiana warstw MPO albo ich wyłączenie.
    Mpo,
    /// Windows zaparkował rdzeń albo zawęził rdzenie wydajne.
    CoreParked,
    /// Wysyłanie poleceń do karty (ExecuteCommandLists) przez proces.
    Submit(u32),
    /// Praca sterownika w tle dla procesu (np. ponowna kompilacja shaderów).
    DriverWork(u32),
    /// Sterownik wstrzymał flip (generowanie klatek).
    FlipDelay,
    /// Present procesu czekał na zwolnienie bufora.
    BufferWait(u32),
    /// Proces zapisał do logu silnika gry (ścieżka).
    EngineLog(u32, String),
    /// Zapytanie WMI programu: proces, zapytanie.
    Wmi(u32, String),
    /// Pamięć podręczna shaderów Windows pełna.
    ShaderCacheFull,
    /// Proces gry używa co najmniej 95 % przydzielonej pamięci karty.
    VramFull(u32),
    // --- czwarta runda ---
    /// Wątek procesu czekał na globalną blokadę interfejsu Windows (UserCrit).
    UiWait(u32),
    /// Proces trzymał globalną blokadę interfejsu Windows.
    UiHeld(u32),
    /// Zapytanie DNS w wątku procesu (szukana nazwa).
    Dns(u32, String),
    /// Duży TRIM na dysku (bajty).
    Trim(u64),
    /// Proces czytał albo zapisywał plik w folderze OneDrive.
    OneDrive(u32),
    /// Od serwera gry nic nie przychodziło, choć gra wysyłała.
    ServerSilent(u32),
    /// Karta w niskim stanie zasilania albo z niskim zegarem pamięci.
    GpuLowClock,
    /// Dysk blisko temperatury ostrzegawczej (nazwa).
    DiskHot(String),
    // --- piąta runda ---
    /// Urządzenie wróciło do pełnego zasilania (nazwa urządzenia).
    DeviceWake(String),
    /// Dysk budził się z oszczędzania energii.
    DiskWake,
    /// Zmiana źródła zasilania laptopa (`true` - ładowarka podłączona).
    PowerSource(bool),
    /// Program włączył albo zmienił ochronę HDCP (proces).
    Hdcp(u32),
    /// Uruchomiło się zadanie aktualizacji Secure Boot.
    SecureBoot,
    /// Karta graficzna zmieniała stan zasilania (sterownik).
    GpuWake,
    /// Sterownik dysku wstrzymał port albo urządzenie.
    DiskPause,
}

/// Moduły zabezpieczeń (bankowość w Korei i Chinach: ochrona klawiatury,
/// blokada przechwytywania ekranu) znane z wstrzymywania gier, małe litery.
pub const SECURITY_MODULES: [&str; 6] = [
    "imgsf50filter_x64.dll",
    "imgsf50filter.dll",
    "protectora.sys",
    "nprotect.dll",
    "npkcrypt.sys",
    "ahnlab safe transaction.dll",
];

/// Czy biblioteka to znany moduł zabezpieczeń.
pub fn is_security_module(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    SECURITY_MODULES.iter().any(|m| n == *m)
}




/// Licznik długości (u16, znaki) i napis UTF-16 od `at`; zwraca napis i
/// miejsce za nim.
pub fn counted_utf16(data: &[u8], at: usize) -> Option<(String, usize)> {
    let n = u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?) as usize;
    let bytes = data.get(at + 2..at + 2 + n * 2)?;
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    Some((String::from_utf16_lossy(&units), at + 2 + n * 2))
}

/// Napis UTF-16 zakończony zerem od `at`; zwraca napis i miejsce za zerem.
pub fn zstr_utf16(data: &[u8], at: usize) -> Option<(String, usize)> {
    let units: Vec<u16> = data.get(at..)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    let next = at + units.len() * 2 + 2;
    (next <= data.len()).then(|| (String::from_utf16_lossy(&units), next))
}
/// Odczytów myszy jest do 8000 na sekundę.
const MOUSE_CAP: usize = 2_000_000;

#[derive(Default)]
pub struct More {
    /// Spowolnienie karty: od, do, powód (odcinki odczytów NVML).
    gpu_slow: Vec<(i64, i64, GpuSlow)>,
    /// Ostatni sposób pokazania klatki każdego procesu (true - flip niezależny).
    flip_last: HashMap<u32, bool>,
    /// Zmiana sposobu pokazania klatek: chwila, proces, czy teraz niezależny.
    flips: Vec<(i64, u32, bool)>,
    /// Start procesu: chwila, nowy proces, nazwa pliku.
    started: Vec<(i64, u32, String)>,
    /// Zadania Harmonogramu zadań: proces zadania -> nazwa zadania.
    tasks: HashMap<u32, String>,
    /// Biblioteki wczytane do procesów: chwila, proces, nazwa pliku.
    dlls: Vec<(i64, u32, String)>,
    /// Spóźnienia kompozytora pulpitu (DWM) - chwile.
    dwm: Vec<i64>,
    /// Odczyty myszy przez Windows.
    mouse: Vec<i64>,
    /// Otwarcia urządzeń HID: chwila, proces.
    hid: Vec<(i64, u32)>,
    /// Etapy klatek z Reflex: od, do, proces, etap.
    stages: Vec<(i64, i64, u32, Stage)>,
    /// Otwarte etapy (proces, etap) -> początek.
    stage_open: HashMap<(u32, u8), i64>,
    /// Zdarzenia systemu: od, do, rodzaj.
    marks: Vec<(i64, i64, Mark)>,
    /// Rozpoczęte, niezakończone okresy (migawka VSS, skanowanie Wi-Fi,
    /// budzenie urządzenia USB) - klucz i początek.
    open: HashMap<(u8, u64), i64>,
    /// Nazwy profili zarządzania procesorem.
    profiles: HashMap<u8, String>,
    /// Rozpoczęte okresy z dodatkową wartością (proces, wyłączność...).
    open_with: HashMap<(u8, u64), (i64, u64)>,
    /// Zapytania WMI w toku: numer operacji -> początek, proces, zapytanie.
    wmi_open: HashMap<u32, (i64, u32, String)>,
    /// Pamięć karty procesu (grupa lokalna): użycie i budżet.
    vram: HashMap<u32, (u64, u64)>,
    /// Filtry blokujące szybki odczyt (BypassIO): filtr, proces.
    bypass: Vec<(String, String)>,
    /// Otwarte logi silnika gry: obiekt pliku -> ścieżka.
    log_files: HashMap<u64, String>,
    /// Ostatni zapisany ślad zapisu do logu każdego procesu.
    log_last: HashMap<u32, i64>,
    /// Sprawdzanie podpisu w toku: wątek -> początek, proces, plik.
    code_open: HashMap<u64, (i64, (u32, String))>,
    /// Foldery OneDrive (ścieżki urządzeń, małe litery) i otwarte w nich pliki.
    onedrive_roots: Vec<String>,
    onedrive_files: std::collections::HashSet<u64>,
    onedrive_last: HashMap<u32, i64>,
    /// Zapytania DNS w toku: wątek -> początek, proces, nazwa.
    dns_open: HashMap<u64, (i64, u32, String)>,
    /// W komputerze jest dysk talerzowy (HDD).
    pub has_hdd: bool,
    /// Wi-Fi w paśmie 2,4 GHz i aktywne urządzenie Bluetooth (wspólne pasmo).
    pub coex: bool,
    /// Tryb hybrydowy obrazu procesu (DXGI HybridPresentMode: 1, 2 - kopia
    /// z karty, która liczy, do karty, która wyświetla).
    hybrid: HashMap<u32, u32>,
}

/// Nazwa pliku z pełnej ścieżki.
pub fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_owned()
}

/// Pierwszy napis UTF-16 zaczynający się od `\Device\` albo litery dysku w
/// danych zdarzenia (nazwa pliku procesu) - pola przed nim mają różny układ
/// zależnie od wersji zdarzenia.
pub fn image_path(data: &[u8]) -> Option<String> {
    let units: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let device: Vec<u16> = "\\Device\\".encode_utf16().collect();
    for shift in 0..2usize {
        // Napis może zaczynać się na nieparzystym bajcie.
        let units: Vec<u16> = if shift == 0 {
            units.clone()
        } else {
            data.get(1..).unwrap_or(&[]).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
        };
        if let Some(at) = units.windows(device.len()).position(|w| w.iter().zip(&device).all(|(a, b)| a.eq_ignore_ascii_case_u16(*b))) {
            let end = units[at..].iter().position(|&u| u == 0).map_or(units.len(), |e| at + e);
            return Some(String::from_utf16_lossy(&units[at..end]));
        }
    }
    None
}

trait EqU16 {
    fn eq_ignore_ascii_case_u16(&self, other: u16) -> bool;
}

impl EqU16 for u16 {
    fn eq_ignore_ascii_case_u16(&self, other: u16) -> bool {
        let lower = |u: u16| if (b'A' as u16..=b'Z' as u16).contains(&u) { u + 32 } else { u };
        lower(*self) == lower(other)
    }
}

/// Napisy UTF-16 zakończone zerem po kolei od początku danych, potem liczba
/// u32 (zdarzenie 129 Harmonogramu zadań: nazwa zadania, ścieżka, proces).
pub fn task_started(data: &[u8]) -> Option<(String, u32)> {
    let mut at = 0usize;
    let mut texts = Vec::new();
    for _ in 0..2 {
        let units: Vec<u16> = data.get(at..)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
        at += units.len() * 2 + 2;
        texts.push(String::from_utf16_lossy(&units));
    }
    let pid = u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?);
    let name = texts.into_iter().next().filter(|t| !t.is_empty())?;
    Some((name, pid))
}

/// Czy ścieżka otwieranego pliku to urządzenie HID (pad, mysz, klawiatura).
pub fn is_hid_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.contains("hid#") || p.contains("{4d1e55b2-f16f-11cf-88cb-001111000030}")
}

impl More {
    pub fn gpu_sample(&mut self, from: i64, to: i64, slow: Option<GpuSlow>) {
        let Some(slow) = slow else { return };
        if let Some(last) = self.gpu_slow.last_mut() {
            if last.2 == slow && last.1 >= from {
                last.1 = to;
                return;
            }
        }
        push_recent(&mut self.gpu_slow, (from, to, slow), CAP);
    }

    /// Klatka procesu `pid` weszła na ekran bezpośrednio (`independent`) albo
    /// przez kompozycję pulpitu.
    pub fn flip(&mut self, at: i64, pid: u32, independent: bool) {
        if let Some(prev) = self.flip_last.insert(pid, independent) {
            if prev != independent {
                push_recent(&mut self.flips, (at, pid, independent), CAP);
            }
        }
    }

    pub fn process_started(&mut self, at: i64, pid: u32, name: String) {
        push_recent(&mut self.started, (at, pid, name), CAP);
    }

    pub fn task(&mut self, at: i64, pid: u32, name: String) {
        if name.to_ascii_lowercase().contains("secure-boot-update") {
            self.mark(at, at, Mark::SecureBoot);
        }
        if self.tasks.len() < 10_000 {
            self.tasks.insert(pid, name);
        }
    }

    pub fn dll(&mut self, at: i64, pid: u32, name: String) {
        push_recent(&mut self.dlls, (at, pid, name), CAP);
    }

    pub fn dwm_late(&mut self, at: i64) {
        push_recent(&mut self.dwm, at, CAP);
    }

    pub fn mouse_read(&mut self, at: i64) {
        push_recent(&mut self.mouse, at, MOUSE_CAP);
    }

    pub fn hid_opened(&mut self, at: i64, pid: u32) {
        push_recent(&mut self.hid, (at, pid), CAP);
    }

    /// Znacznik Reflex `marker` klatki procesu `pid`.
    pub fn marker(&mut self, pid: u32, marker: u64, at: i64) {
        let Some((stage, start)) = stage_of(marker) else { return };
        let key = (pid, stage as u8);
        if start {
            if self.stage_open.len() < 1000 {
                self.stage_open.insert(key, at);
            }
        } else if let Some(from) = self.stage_open.remove(&key) {
            if at > from {
                push_recent(&mut self.stages, (from, at, pid, stage), MOUSE_CAP);
            }
        }
    }

    /// Zdarzenie od `from` do `to`.
    pub fn mark(&mut self, from: i64, to: i64, what: Mark) {
        push_recent(&mut self.marks, (from, to.max(from), what), CAP);
    }

    /// Początek (`start`) albo koniec okresu `kind` dla obiektu `key`;
    /// koniec zapisuje zdarzenie `what` na cały okres.
    pub fn span(&mut self, kind: u8, key: u64, at: i64, start: bool, what: impl FnOnce() -> Mark) {
        if start {
            if self.open.len() < 4096 {
                self.open.insert((kind, key), at);
            }
        } else if let Some(from) = self.open.remove(&(kind, key)) {
            self.mark(from, at, what());
        }
    }

    pub fn hybrid_mode(&mut self, pid: u32, mode: u32) {
        if self.hybrid.len() < 1000 {
            self.hybrid.insert(pid, mode);
        }
    }

    /// Obraz gry kopiowany między kartami (laptop bez przełącznika MUX).
    pub fn hybrid_of(&self, pid: u32) -> Option<u32> {
        self.hybrid.get(&pid).copied().filter(|m| *m != 0)
    }

    /// Jak `span`, z wartością zapamiętaną przy początku (np. proces).
    pub fn span_with(&mut self, kind: u8, key: u64, at: i64, start: Option<u64>, what: impl FnOnce(i64, u64) -> Option<Mark>) {
        match start {
            Some(extra) => {
                if self.open_with.len() < 8192 {
                    self.open_with.insert((kind, key), (at, extra));
                }
            }
            None => {
                if let Some((from, extra)) = self.open_with.remove(&(kind, key)) {
                    if let Some(m) = what(at - from, extra) {
                        self.mark(from, at, m);
                    }
                }
            }
        }
    }

    /// Początek okresu `kind`/`key` (usuwa go); `None` - nie było.
    pub fn take_open(&mut self, kind: u8, key: u64) -> Option<i64> {
        self.open_with.remove(&(kind, key)).map(|o| o.0)
    }

    /// Sprawdzanie podpisu w wątku `tid`: początek (proces, plik) albo koniec.
    pub fn code_check(&mut self, tid: u64, at: i64, start: Option<(u32, String)>) {
        match start {
            Some(v) => {
                if self.code_open.len() < 4096 {
                    self.code_open.insert(tid, (at, v));
                }
            }
            None => {
                if let Some((from, (pid, name))) = self.code_open.remove(&tid) {
                    self.mark(from, at, Mark::CodeCheck(pid, name));
                }
            }
        }
    }

    pub fn wmi_start(
&mut self, at: i64, op: u32, pid: u32, query: String) {
        if self.wmi_open.len() < 1024 {
            self.wmi_open.insert(op, (at, pid, query));
        }
    }

    pub fn wmi_stop(&mut self, at: i64, op: u32) {
        if let Some((from, pid, query)) = self.wmi_open.remove(&op) {
            self.mark(from, at, Mark::Wmi(pid, query));
        }
    }

    /// Użycie (`usage`) albo budżet pamięci karty procesu; przy użyciu od 95 %
    /// budżetu zapisuje zdarzenie.
    pub fn vram_state(&mut self, at: i64, pid: u32, usage: Option<u64>, budget: Option<u64>) {
        let e = self.vram.entry(pid).or_default();
        if let Some(u) = usage {
            e.0 = u;
        }
        if let Some(b) = budget {
            e.1 = b;
        }
        let (u, b) = *e;
        if b > 0 && u * 100 >= b * 95 {
            self.mark(at, at, Mark::VramFull(pid));
        }
    }

    /// Foldery OneDrive jako ścieżki urządzeń (\Device\HarddiskVolumeN\...).
    pub fn set_onedrive(&mut self, roots: Vec<String>) {
        self.onedrive_roots = roots.into_iter().map(|r| r.to_ascii_lowercase().trim_end_matches('\\').to_owned() + "\\").collect();
    }

    /// Odczyt albo zapis pliku: plik w folderze OneDrive (jeden ślad na `gap`).
    pub fn file_io(&mut self, at: i64, pid: u32, object: u64, gap: i64) {
        if !self.onedrive_files.contains(&object) {
            return;
        }
        let last = self.onedrive_last.entry(pid).or_insert(i64::MIN);
        if at.saturating_sub(*last) >= gap {
            *last = at;
            self.mark(at, at, Mark::OneDrive(pid));
        }
    }

    /// Zapytanie DNS w wątku `tid`: początek (proces, nazwa) albo koniec.
    pub fn dns(&mut self, tid: u64, at: i64, start: Option<(u32, String)>) {
        match start {
            Some((pid, name)) => {
                if self.dns_open.len() < 4096 {
                    self.dns_open.insert(tid, (at, pid, name));
                }
            }
            None => {
                if let Some((from, pid, name)) = self.dns_open.remove(&tid) {
                    self.mark(from, at, Mark::Dns(pid, name));
                }
            }
        }
    }

    /// Otwarcie pliku: zapamiętuje logi silnika gry.
    pub fn file_opened(&mut self, object: u64, path: &str) {
        if !self.onedrive_roots.is_empty() {
            let p = path.to_ascii_lowercase();
            if self.onedrive_roots.iter().any(|r| p.starts_with(r.as_str())) {
                if self.onedrive_files.len() < 100_000 {
                    self.onedrive_files.insert(object);
                }
            } else {
                self.onedrive_files.remove(&object);
            }
        }
        if is_engine_log(path) {
            if self.log_files.len() < 1024 {
                self.log_files.insert(object, path.to_owned());
            }
        } else {
            self.log_files.remove(&object);
        }
    }

    /// Zapis do pliku: zapis do logu silnika gry zostaje zapamiętany (silnik
    /// pisze log wiele razy na sekundę - jeden ślad na `gap` tików).
    pub fn file_written(&mut self, at: i64, pid: u32, object: u64, gap: i64) {
        let Some(path) = self.log_files.get(&object).cloned() else { return };
        let last = self.log_last.entry(pid).or_insert(i64::MIN);
        if at.saturating_sub(*last) >= gap {
            *last = at;
            self.mark(at, at, Mark::EngineLog(pid, path));
        }
    }

    pub fn bypass_vetoed(
&mut self, filter: String, process: String) {
        if self.bypass.len() < 64 && !self.bypass.iter().any(|(f, p)| *f == filter && *p == process) {
            self.bypass.push((filter, process));
        }
    }

    /// Filtry blokujące szybki odczyt dla procesu o tej nazwie pliku.
    pub fn bypass_for(&self, exe: &str) -> Vec<String> {
        self.bypass.iter().filter(|(_, p)| p.eq_ignore_ascii_case(exe)).map(|(f, _)| f.clone()).collect()
    }

    /// Łączny czas zdarzeń `want` zachodzących na okno (tiki).
    pub fn overlap(&self, start: i64, end: i64, want: impl Fn(&Mark) -> bool) -> i64 {
        self.marks.iter().filter(|(a, b, m)| *a <= end && start <= *b && want(m)).map(|(a, b, _)| ((*b).min(end) - (*a).max(start)).max(0)).sum()
    }

    pub fn profile_name(&mut self, id: u8, name: String) {

        if self.profiles.len() < 256 {
            self.profiles.insert(id, name);
        }
    }

    pub fn profile_changed(&mut self, at: i64, id: u8) {
        let name = self.profiles.get(&id).cloned().unwrap_or_else(|| format!("#{id}"));
        self.mark(at, at, Mark::Profile(name));
    }

    /// Pierwsze zdarzenie spełniające `want`, które zachodzi na okno
    /// `start - before ..= end`.
    pub fn mark_near(&self, start: i64, end: i64, before: i64, want: impl Fn(&Mark) -> bool) -> Option<&Mark> {
        self.marks.iter().filter(|(a, b, _)| *a <= end && start - before <= *b).map(|m| &m.2).find(|m| want(m))
    }

    /// Powód spowolnienia karty w oknie `start..=end`.
    pub fn gpu_slowed(&self, start: i64, end: i64) -> Option<GpuSlow> {
        // Hamulec zasilania jest najważniejszy, potem temperatura.
        let mut found: Vec<GpuSlow> = self.gpu_slow.iter().filter(|(a, b, _)| *a <= end && start <= *b).map(|s| s.2).collect();
        found.sort_by_key(|s| match s {
            GpuSlow::PowerBrake => 0,
            GpuSlow::Thermal => 1,
            GpuSlow::Hardware => 2,
        });
        found.first().copied()
    }

    /// Klatki gry `pid` zmieniły drogę na ekran w oknie (z zapasem `near`):
    /// `Some(true)` - wróciły na flip niezależny, `Some(false)` - zeszły z niego.
    pub fn flip_changed(&self, pid: u32, start: i64, end: i64, near: i64) -> Option<bool> {
        self.flips.iter().find(|(t, p, _)| *p == pid && *t >= start - near && *t <= end + near).map(|f| f.2)
    }

    /// Nazwa procesu `pid`, jeśli uruchomił się od `from` do `to`; z nazwą
    /// zadania, gdy uruchomił go Harmonogram zadań.
    pub fn started_name(&self, pid: u32, from: i64, to: i64) -> Option<String> {
        let (_, _, name) = self.started.iter().find(|(t, p, _)| *p == pid && *t >= from && *t <= to)?;
        Some(match self.tasks.get(&pid) {
            Some(task) => format!("{name} ({task})"),
            None => name.clone(),
        })
    }

    /// Biblioteka wczytana do gry `pid` w oknie.
    pub fn dll_in(&self, pid: u32, start: i64, end: i64) -> Option<String> {
        self.dlls.iter().find(|(t, p, _)| *p == pid && *t >= start && *t <= end).map(|d| d.2.clone())
    }

    pub fn dwm_in(&self, start: i64, end: i64) -> bool {
        self.dwm.iter().any(|t| *t >= start && *t <= end)
    }

    /// Odczyty myszy na sekundę w oknie.
    pub fn mouse_rate(&self, start: i64, end: i64, ticks_per_ms: f64) -> f32 {
        let span_ms = (end - start) as f64 / ticks_per_ms.max(1e-9);
        if span_ms <= 0.0 {
            return 0.0;
        }
        let from = self.mouse.partition_point(|t| *t < start);
        let count = self.mouse[from..].iter().take_while(|t| **t <= end).count();
        (count as f64 * 1000.0 / span_ms) as f32
    }

    /// Proces, który w oknie otworzył co najmniej `min` urządzeń HID.
    pub fn hid_scan(&self, start: i64, end: i64, min: usize) -> Option<u32> {
        let mut by: HashMap<u32, usize> = HashMap::new();
        for (t, p) in &self.hid {
            if *t >= start && *t <= end {
                *by.entry(*p).or_default() += 1;
            }
        }
        by.into_iter().filter(|(_, n)| *n >= min).max_by_key(|(p, n)| (*n, *p)).map(|(p, _)| p)
    }

    /// Etap klatki gry `pid`, który zajął co najmniej połowę okna.
    pub fn stage_in(&self, pid: u32, start: i64, end: i64) -> Option<Stage> {
        let span = end - start;
        if span <= 0 {
            return None;
        }
        let mut by: HashMap<u8, (Stage, i64)> = HashMap::new();
        for (a, b, p, s) in &self.stages {
            if *p != pid {
                continue;
            }
            let overlap = (*b).min(end) - (*a).max(start);
            if overlap > 0 {
                by.entry(*s as u8).or_insert((*s, 0)).1 += overlap;
            }
        }
        by.into_values().filter(|(_, t)| t * 2 >= span).max_by_key(|(s, t)| (*t, *s as u8)).map(|(s, _)| s)
    }
}

/// Czy ścieżka to log silnika gry (Unity Player.log, Unreal Saved\Logs).
pub fn is_engine_log(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with("\\player.log") || (p.contains("\\saved\\logs\\") && p.ends_with(".log"))
}

/// Rodzaj zacięcia, który silnik gry sam zapisał w ostatnich wierszach logu:
/// "unload" (Unity zwalnia nieużywane zasoby), "async-flush" (Unreal czeka na
/// wczytanie), "pso" (Unreal: zacięcie przy tworzeniu potoku), "hitch".
pub fn engine_log_kind(tail: &str) -> Option<&'static str> {
    for line in tail.lines().rev().take(40) {
        let l = line.to_ascii_lowercase();
        if l.contains("unloading") && l.contains("unused assets") || l.starts_with("unloadtime:") {
            return Some("unload");
        }
        if l.contains("flushasyncloading") {
            return Some("async-flush");
        }
        if l.contains("pso") && (l.contains("hitch") || l.contains("stall")) {
            return Some("pso");
        }
        if l.contains("hitch detected") || l.contains("hitch:") {
            return Some("hitch");
        }
    }
    None
}

/// Ostatnie wiersze logu silnika (do 16 KB z końca; czytane wspólnie z grą).
pub fn log_tail(path: &str) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(16 << 10))).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// Napis ANSI zakończony zerem od `at`; zwraca napis i miejsce za zerem.
pub fn zstr_ansi(data: &[u8], at: usize) -> Option<(String, usize)> {
    let rest = data.get(at..)?;
    let n = rest.iter().position(|b| *b == 0)?;
    Some((String::from_utf8_lossy(&rest[..n]).into_owned(), at + n + 1))
}

/// Cisza w odbiorze UDP gry: odstęp `gap_ms` od poprzedniego odebranego
/// pakietu, typowy odstęp `typical_ms`; gra wysyłała w tym czasie.
pub fn server_silent(gap_ms: f64, typical_ms: f64, sent_meanwhile: bool) -> bool {
    sent_meanwhile && gap_ms >= 150.0f64.max(typical_ms * 4.0) && gap_ms < 30_000.0
}

/// Dysk blisko temperatury ostrzegawczej (2 °C).
pub fn disk_hot(temp_c: f32, warning_c: Option<f32>) -> bool {
    warning_c.is_some_and(|w| w > 0.0 && temp_c >= w - 2.0)
}

/// Klatka dłuższa o pełne odświeżenia ekranu: przy V-Sync klatka spóźniona
/// o chwilę czeka na następne odświeżenie (17 ms staje się 33 ms). Gra szła
/// równo z odświeżaniem (`typical_ms` blisko okresu), a długa klatka to
/// prawie dokładnie wielokrotność okresu.
pub fn vsync_rounded(ms: f32, typical_ms: f32, period_ms: f32) -> bool {
    if period_ms <= 0.0 || (typical_ms - period_ms).abs() > period_ms * 0.05 {
        return false;
    }
    let k = (ms / period_ms).round();
    k >= 2.0 && (ms - k * period_ms).abs() <= (period_ms * 0.05).max(0.5)
}

/// Okres grubego zegara Windows (64 Hz).
pub const COARSE_TIMER_MS: f32 = 15.625;

/// Uśpienie wątku o długości bliskiej wielokrotności 15,6 ms: gra spała
/// (np. ogranicznik FPS), a Windows obudził ją z grubym zegarem.
pub fn coarse_sleep(ms: f32) -> bool {
    let k = (ms / COARSE_TIMER_MS).round();
    k >= 1.0 && (ms - k * COARSE_TIMER_MS).abs() <= 0.8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_reasons() {
        assert_eq!(gpu_slow(0x80 | 0x04), Some(GpuSlow::PowerBrake));
        assert_eq!(gpu_slow(0x40), Some(GpuSlow::Thermal));
        assert_eq!(gpu_slow(0x08), Some(GpuSlow::Hardware));
        assert_eq!(gpu_slow(0x04 | 0x01), None);
    }

    #[test]
    fn gpu_slow_spans_merge_and_match() {
        let mut m = More::default();
        m.gpu_sample(0, 10, Some(GpuSlow::Thermal));
        m.gpu_sample(10, 20, Some(GpuSlow::Thermal));
        m.gpu_sample(20, 30, None);
        m.gpu_sample(30, 40, Some(GpuSlow::PowerBrake));
        assert_eq!(m.gpu_slow.len(), 2);
        assert_eq!(m.gpu_slowed(15, 16), Some(GpuSlow::Thermal));
        assert_eq!(m.gpu_slowed(19, 35), Some(GpuSlow::PowerBrake));
        assert_eq!(m.gpu_slowed(21, 29), None);
    }

    #[test]
    fn flip_changes_only_on_switch() {
        let mut m = More::default();
        m.flip(10, 7, true);
        m.flip(20, 7, true);
        m.flip(30, 7, false);
        m.flip(40, 8, false);
        assert_eq!(m.flips, vec![(30, 7, false)]);
        assert_eq!(m.flip_changed(7, 25, 35, 0), Some(false));
        assert_eq!(m.flip_changed(7, 0, 20, 5), None);
        assert_eq!(m.flip_changed(8, 0, 100, 0), None);
    }

    #[test]
    fn started_programs_and_tasks() {
        let mut m = More::default();
        m.process_started(100, 50, "game.exe".into());
        m.process_started(110, 51, "MpCmdRun.exe".into());
        m.task(110, 51, "\\Microsoft\\Windows\\Windows Defender\\Scheduled Scan".into());
        m.process_started(500, 52, "conhost.exe".into());
        assert_eq!(m.started_name(51, 0, 200).as_deref(), Some("MpCmdRun.exe (\\Microsoft\\Windows\\Windows Defender\\Scheduled Scan)"));
        assert_eq!(m.started_name(50, 0, 200).as_deref(), Some("game.exe"));
        assert_eq!(m.started_name(52, 0, 200), None);
    }

    #[test]
    fn image_names_from_event_data() {
        let mut data = vec![1u8, 0, 0, 0, 9, 9, 9];
        data.extend("\\Device\\HarddiskVolume3\\Windows\\System32\\conhost.exe".encode_utf16().flat_map(|u| u.to_le_bytes()));
        data.extend([0, 0, 5, 0]);
        let path = image_path(&data).unwrap();
        assert_eq!(file_name(&path), "conhost.exe");
        assert_eq!(image_path(&[1, 2, 3, 4]), None);
    }

    #[test]
    fn task_event_fields() {
        let mut data: Vec<u8> = "\\Task".encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect();
        data.extend("C:\\x.exe".encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()));
        data.extend(4242u32.to_le_bytes());
        assert_eq!(task_started(&data), Some(("\\Task".into(), 4242)));
    }

    #[test]
    fn hid_paths() {
        assert!(is_hid_path("\\??\\HID#VID_046D&PID_C539#7&1&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"));
        assert!(!is_hid_path("C:\\Games\\data.pak"));
        let mut m = More::default();
        for t in 0..6 {
            m.hid_opened(10 + t, 77);
        }
        m.hid_opened(12, 78);
        assert_eq!(m.hid_scan(0, 100, 5), Some(77));
        assert_eq!(m.hid_scan(0, 100, 7), None);
    }

    #[test]
    fn mouse_rate_per_second() {
        let mut m = More::default();
        // 1 takt = 1 µs: 100 odczytów w 10 ms = 10 000/s.
        for i in 0..100 {
            m.mouse_read(i * 100);
        }
        assert!((m.mouse_rate(0, 10_000, 1000.0) - 10_000.0).abs() < 200.0);
        assert_eq!(m.mouse_rate(20_000, 30_000, 1000.0), 0.0);
    }

    #[test]
    fn reflex_stage_taking_half_the_window() {
        let mut m = More::default();
        m.marker(5, 0, 0);
        m.marker(5, 1, 70);
        m.marker(5, 2, 70);
        m.marker(5, 3, 80);
        assert_eq!(m.stage_in(5, 0, 100), Some(Stage::Simulation));
        assert_eq!(m.stage_in(5, 60, 100), None);
        assert_eq!(m.stage_in(6, 0, 100), None);
    }

    #[test]
    fn event_strings() {
        let mut d: Vec<u8> = 3u16.to_le_bytes().to_vec();
        d.extend("_L2".encode_utf16().flat_map(|u| u.to_le_bytes()));
        d.extend([1, 0]);
        assert_eq!(counted_utf16(&d, 0), Some(("_L2".to_owned(), 8)));
        let z: Vec<u8> = "C:\\a.exe".encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).chain([7, 0, 0, 0]).collect();
        assert_eq!(zstr_utf16(&z, 0), Some(("C:\\a.exe".to_owned(), 18)));
        assert_eq!(counted_utf16(&[9, 0, 1], 0), None);
    }

    #[test]
    fn engine_logs() {
        assert!(is_engine_log("C:\\Users\\a\\AppData\\LocalLow\\Studio\\Game\\Player.log"));
        assert!(is_engine_log("C:\\Users\\a\\AppData\\Local\\Game\\Saved\\Logs\\Game.log"));
        assert!(!is_engine_log("C:\\Games\\data.pak"));
        assert_eq!(engine_log_kind("x\nUnloading 12 unused Assets to reduce memory usage. Loaded Objects now: 5\n"), Some("unload"));
        assert_eq!(engine_log_kind("[2026.12.17-10.00.00:000][  1]LogStreaming: Display: FlushAsyncLoading(5): 1 QueuedPackages\n"), Some("async-flush"));
        assert_eq!(engine_log_kind("LogRHI: Encountered 3 PSO creation hitches\n"), Some("pso"));
        assert_eq!(engine_log_kind("all fine\n"), None);
        assert_eq!(zstr_ansi(b"game.exe\0rest", 0), Some(("game.exe".to_owned(), 9)));
    }

    #[test]
    fn spans_with_values_and_wmi() {
        let mut m = More::default();
        m.span_with(8, 5, 100, Some(1), |_, _| None);
        m.span_with(8, 5, 140, None, |d, x| (d >= 30 && x == 1).then_some(Mark::AdapterHeld(9)));
        assert_eq!(m.overlap(0, 1000, |k| *k == Mark::AdapterHeld(9)), 40);
        m.wmi_start(200, 7, 33, "SELECT * FROM Win32_Battery".into());
        m.wmi_stop(260, 7);
        assert!(m.mark_near(250, 255, 0, |k| matches!(k, Mark::Wmi(33, _))).is_some());
        m.vram_state(300, 4, None, Some(1000));
        m.vram_state(301, 4, Some(900), None);
        assert!(m.mark_near(290, 310, 0, |k| *k == Mark::VramFull(4)).is_none());
        m.vram_state(302, 4, Some(960), None);
        assert!(m.mark_near(290, 310, 0, |k| *k == Mark::VramFull(4)).is_some());
        m.bypass_vetoed("bdfsfltr".into(), "Game.exe".into());
        m.bypass_vetoed("bdfsfltr".into(), "Game.exe".into());
        assert_eq!(m.bypass_for("game.exe"), vec!["bdfsfltr".to_owned()]);
    }

    #[test]
    fn fourth_round_helpers() {
        assert!(server_silent(400.0, 16.0, true));
        assert!(!server_silent(400.0, 16.0, false));
        assert!(!server_silent(100.0, 16.0, true));
        assert!(!server_silent(300.0, 100.0, true));
        assert!(disk_hot(69.0, Some(70.0)));
        assert!(!disk_hot(60.0, Some(70.0)));
        assert!(!disk_hot(90.0, None));
        let mut m = More::default();
        m.set_onedrive(vec!["\\Device\\HarddiskVolume3\\Users\\A\\OneDrive".into()]);
        m.file_opened(1, "\\Device\\HarddiskVolume3\\Users\\A\\OneDrive\\Documents\\My Games\\x.sav");
        m.file_opened(2, "\\Device\\HarddiskVolume3\\Games\\x.pak");
        m.file_io(100, 7, 1, 10);
        m.file_io(105, 7, 1, 10);
        m.file_io(100, 7, 2, 10);
        assert_eq!(m.overlap(0, 200, |k| *k == Mark::OneDrive(7)), 0);
        assert!(m.mark_near(90, 110, 0, |k| *k == Mark::OneDrive(7)).is_some());
        assert_eq!(m.marks().iter().filter(|x| x.2 == Mark::OneDrive(7)).count(), 1);
        m.dns(5, 200, Some((7, "api.game.com".into())));
        m.dns(5, 260, None);
        assert_eq!(m.overlap(200, 300, |k| matches!(k, Mark::Dns(7, _))), 60);
    }

    #[test]
    fn security_modules_and_secure_boot_task() {
        assert!(is_security_module("IMGSF50Filter_x64.dll"));
        assert!(!is_security_module("d3d12.dll"));
        let mut m = More::default();
        m.process_started(500, 77, "taskhostw.exe".into());
        m.task(500, 77, "\\Microsoft\\Windows\\PI\\Secure-Boot-Update".into());
        assert!(m.mark_near(400, 600, 0, |k| *k == Mark::SecureBoot).is_some());
    }

    #[test]
    fn vsync_and_timer_patterns() {
        let period = 1000.0 / 60.0;
        assert!(vsync_rounded(33.4, 16.7, period));
        assert!(!vsync_rounded(40.0, 16.7, period));
        assert!(!vsync_rounded(33.4, 8.0, period));
        assert!(coarse_sleep(15.4));
        assert!(coarse_sleep(31.0));
        assert!(!coarse_sleep(10.0));
    }
}

impl More {
    /// Liczba zebranych śladów każdego rodzaju (do testu na żywo).
    #[cfg(test)]
    pub fn counts(&self) -> String {
        format!(
            "gpu_slow {} flips {} started {} tasks {} dlls {} dwm {} mouse {} hid {} stages {}",
            self.gpu_slow.len(),
            self.flips.len(),
            self.started.len(),
            self.tasks.len(),
            self.dlls.len(),
            self.dwm.len(),
            self.mouse.len(),
            self.hid.len(),
            self.stages.len()
        )
    }

    #[cfg(test)]
    pub fn samples(&self) -> String {
        let started: Vec<&str> = self.started.iter().rev().take(5).map(|s| s.2.as_str()).collect();
        let dlls: Vec<&str> = self.dlls.iter().rev().take(5).map(|s| s.2.as_str()).collect();
        let mut kinds: std::collections::BTreeMap<String, (usize, i64)> = Default::default();
        for (a, b, m) in &self.marks {
            let k = format!("{m:?}");
            let k = k.split('(').next().unwrap_or("").to_owned();
            let e = kinds.entry(k).or_default();
            e.0 += 1;
            e.1 = e.1.max(b - a);
        }
        let acpi: Vec<String> = self.marks.iter().filter_map(|(a, b, m)| match m { Mark::Acpi(n) => Some(format!("{n}:{}", b - a)), _ => None }).take(8).collect();
        format!("started {started:?}\ndlls {dlls:?}\ntasks {:?}\nmarks (count, longest ticks) {kinds:?}\nacpi {acpi:?}\nprofiles {:?}", self.tasks.values().take(5).collect::<Vec<_>>(), self.profiles)
    }
}

/// Nowe źródła na żywo (administrator): `cargo test hitch_more_live --
/// --ignored --nocapture`; `TC_SECS` - czas zbierania (domyślnie 20 s).
#[cfg(all(test, windows))]
mod live {
    #[test]
    #[ignore]
    fn hitch_more_live() {
        let secs: u64 = std::env::var("TC_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(20);
        let trace = crate::fps::Trace::start().expect("trace");
        std::thread::sleep(std::time::Duration::from_secs(2));
        // Start procesu i wczytanie bibliotek przez niego.
        let _ = std::process::Command::new("cmd").args(["/c", "ver"]).output();
        // Zapytanie DNS w tym wątku i usunięcie pliku 256 MB (TRIM).
        let _ = std::net::ToSocketAddrs::to_socket_addrs(&("tunecenter-test.invalid", 80));
        let big = std::env::temp_dir().join("tc_trim_test.bin");
        let _ = std::fs::write(&big, vec![1u8; 256 << 20]);
        std::thread::sleep(std::time::Duration::from_secs(2));
        let _ = std::fs::remove_file(&big);
        std::thread::sleep(std::time::Duration::from_secs(secs));
        let c = trace.collector.lock().unwrap();
        eprintln!("period {} ms", c.context.period_ms);
        eprintln!("{}", c.context.more.counts());
        eprintln!("{}", c.context.more.samples());
    }

    /// Przyczyny zacięć w teście Tune Mark: `cargo test hitch_more_game_live
    /// -- --ignored --nocapture` (administrator, zainstalowany Tune Mark).
    #[test]
    #[ignore]
    fn hitch_more_game_live() {
        let trace = crate::fps::Trace::start().expect("trace");
        let stop = std::sync::atomic::AtomicBool::new(false);
        let ran = crate::tunemark::run_blocking(&stop, std::time::Duration::from_secs(300), || {});
        eprintln!("tunemark: {:?}", ran.map(|_| "done"));
        trace.flush();
        let c = trace.collector.lock().unwrap();
        let pid = c.counts().into_iter().max_by_key(|(_, n)| *n).map(|(p, _)| p).expect("frames");
        let hitches = c.hitch_count(pid);
        let causes = crate::fps::summarize(c.classified(pid, &mut Vec::new(), &|r| format!("{r:#x}")).into_iter());
        eprintln!("pid {pid} frames {} hitches {hitches}", c.frames(pid).len());
        for cc in causes {
            eprintln!("  {:>4}  {}", cc.count, crate::fps_ui::cause_name(&cc.cause));
        }
        eprintln!("{}", c.context.more.counts());
        eprintln!("modes {:?}", c.context.display.modes(pid));
        let l = c.context.latency.summary(pid);
        eprintln!("in_present {:?} queue {:?} vrr {:?} rendered {:?} lost events {}", l.and_then(|l| l.in_present), l.and_then(|l| l.queue_to_display), l.and_then(|l| l.vrr), l.and_then(|l| l.rendered_fps), c.context.lost_count());
        eprintln!("{}", c.context.more.samples().lines().filter(|l| l.starts_with("marks")).collect::<String>());
    }

    /// Wpływ nakładki OSD na wyświetlanie gry: Tune Mark bez i z oknem
    /// identycznym z OSD (`TC_OSD=1`): `cargo test osd_flip_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn osd_flip_live() {
        let with_osd = std::env::var("TC_OSD").is_ok();
        let trace = crate::fps::Trace::start().expect("trace");
        let stop = std::sync::atomic::AtomicBool::new(false);
        let shower = with_osd.then(|| std::thread::spawn(|| crate::osd::show_for_test(240)));
        let ran = crate::tunemark::run_blocking(&stop, std::time::Duration::from_secs(300), || {});
        eprintln!("osd {with_osd} tunemark: {:?}", ran.map(|_| "done"));
        let c = trace.collector.lock().unwrap();
        let pid = c.counts().into_iter().max_by_key(|(_, n)| *n).map(|(p, _)| p).expect("frames");
        let s = crate::fps::stats(c.frames(pid));
        let l = c.context.latency.summary(pid);
        eprintln!("fps {:.1} low1 {:.1} modes {:?}", s.avg, s.low1, c.context.display.modes(pid));
        eprintln!("present->screen {:?} in_present {:?} vrr {:?}", l.and_then(|l| l.queue_to_display), l.and_then(|l| l.in_present), l.and_then(|l| l.vrr));
        drop(c);
        drop(shower);
    }
}

impl More {
    /// Wszystkie zdarzenia systemu: od, do, rodzaj.
    pub fn marks(&self) -> &[(i64, i64, Mark)] {
        &self.marks
    }
}

