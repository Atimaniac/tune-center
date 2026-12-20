//! Kontrola łańcucha opóźnienia poza ustawieniami systemu: pad na wolnym
//! łączu, monitor podłączony do karty zintegrowanej, dźwięk przez Bluetooth i
//! tryb zasilania laptopa. Sam odczyt i porada - program niczego tu nie zmienia.
//!
//! Każda uwaga opiera się na opublikowanym pomiarze:
//! - pady: Gamepadla (fizyczne naciśnięcie przycisku): DualSense po kablu
//!   250 Hz i 11,3 ms, przez Bluetooth 6,0 ms; pad Xbox po kablu 6,5 ms,
//!   przez Bluetooth 12,2 ms,
//! - obraz przez kartę zintegrowaną: ASCII.jp (LDAT) 11,5 -> 14,0 ms,
//!   ComputerBase 14-19 % mniej FPS,
//! - dźwięk przez Bluetooth: RTINGS: przewód 7 ms, SBC 173 ms, aptX-LL 34 ms,
//! - tryb zasilania laptopa: Notebookcheck: tryb zrównoważony 12-18 % wolniej.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};

use crate::i18n::tr;
use crate::theme::{muted, warn};

/// Jedna uwaga do pokazania.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// DualSense / DualShock 4 podłączony kablem USB.
    SonyPadUsb(String),
    /// Pad Xbox podłączony przez Bluetooth.
    XboxPadBluetooth(String),
    /// Monitor podłączony do karty zintegrowanej, gdy jest karta dedykowana.
    DisplayOnIntegrated { display: String, integrated: String, dedicated: String },
    /// Domyślne wyjście dźwięku przez Bluetooth.
    BluetoothAudio(String),
    /// Laptop na zasilaczu w trybie zasilania innym niż „najlepsza wydajność”.
    LaptopPowerMode,
    /// Karta graficzna była resetowana w ostatnich 30 dniach.
    GpuResets { count: u32, last: String },
    /// fTPM procesora AMD z oprogramowaniem, które zacina system.
    AmdFtpm(String),
    /// Ryzen z 3D V-Cache na jednym bloku bez działającej usługi AMD.
    X3dService { disabled: bool },
    /// Sterownik Radeon z zacięciami opisanymi przez AMD.
    RadeonDriver { version: String, issues: String },
}

impl Note {
    pub fn text(&self) -> String {
        match self {
            Note::SonyPadUsb(name) => crate::trf!(
                "{name} jest podłączony kablem. Windows odpytuje go wtedy 250 razy na sekundę: w pomiarach przycisk reagował średnio po 11,3 ms, a przez Bluetooth po 6,0 ms (z większymi wahaniami). Jeśli zależy Ci na reakcji, graj nim przez Bluetooth.",
                "{name} is connected by cable. Windows then polls it 250 times a second: in measurements a button responded after 11.3 ms on average, and after 6.0 ms over Bluetooth (with more variation). If response time matters, play over Bluetooth."
            ),
            Note::XboxPadBluetooth(name) => crate::trf!(
                "{name} jest podłączony przez Bluetooth. W pomiarach pad Xbox reagował wtedy średnio po 12,2 ms, a po kablu po 6,5 ms. Podłącz go kablem USB albo przez adapter Xbox Wireless.",
                "{name} is connected over Bluetooth. In measurements an Xbox controller then responded after 12.2 ms on average, and after 6.5 ms by cable. Connect it with a USB cable or the Xbox Wireless adapter."
            ),
            Note::DisplayOnIntegrated { display, integrated, dedicated } => crate::trf!(
                "Ekran {display} jest podłączony do karty zintegrowanej ({integrated}), a gry rysuje {dedicated}. Każda klatka jest wtedy kopiowana między kartami: w pomiarach opóźnienie rosło o ok. 2,5 ms, a FPS spadał o 14-19 %. Podłącz monitor do gniazda karty dedykowanej; w laptopie włącz tryb karty dedykowanej w BIOS-ie albo programie producenta.",
                "Display {display} is connected to the integrated card ({integrated}) while games are rendered by {dedicated}. Every frame is then copied between the cards: in measurements latency rose by about 2.5 ms and FPS fell by 14-19 %. Connect the monitor to a port of the dedicated card; on a laptop turn on the dedicated-GPU mode in the BIOS or the maker's app."
            ),
            Note::BluetoothAudio(name) => crate::trf!(
                "Dźwięk gra przez Bluetooth ({name}). Bluetooth dodaje do dźwięku ok. 150-200 ms (w pomiarze: przewód 7 ms, kodek SBC 173 ms), więc strzały i kroki słychać wyraźnie później niż widać. Do gier użyj słuchawek na kablu albo z własnym odbiornikiem USB.",
                "Sound plays over Bluetooth ({name}). Bluetooth adds about 150-200 ms to audio (measured: wired 7 ms, SBC codec 173 ms), so shots and footsteps are heard clearly later than seen. For games use wired headphones or a headset with its own USB receiver."
            ),
            Note::GpuResets { count, last } => crate::trf!(
                "Karta graficzna przestała odpowiadać i została zresetowana {count} razy w ostatnich 30 dniach (ostatnio {last}). Każdy taki reset zamraża obraz na ok. 2 sekundy albo zamyka grę. Najczęstsze powody: zbyt duże podkręcenie lub za niskie napięcie karty, błąd sterownika, zasilanie.",
                "The graphics card stopped responding and was reset {count} times in the last 30 days (most recently {last}). Each reset freezes the picture for about 2 seconds or closes the game. The most common reasons: too much overclocking or too low a voltage, a driver bug, the power supply."
            ),
            Note::AmdFtpm(version) => crate::trf!(
                "Moduł fTPM procesora AMD ma starsze oprogramowanie ({version}), w którym AMD potwierdziło przycięcia całego systemu na 1-2 sekundy (artykuł PA-410). Rozwiązaniem jest aktualizacja BIOS-u płyty do wersji z AGESA 1.2.0.7 lub nowszą. Jeśli używasz BitLockera, najpierw wstrzymaj go i zapisz klucz odzyskiwania.",
                "The AMD processor's fTPM has older firmware ({version}) for which AMD confirmed whole-system stutters of 1-2 seconds (article PA-410). The fix is a motherboard BIOS update with AGESA 1.2.0.7 or newer. If you use BitLocker, suspend it first and save the recovery key."
            ),
            Note::X3dService { disabled } => {
                let state = if *disabled { tr("jest wyłączona", "is disabled") } else { tr("nie jest zainstalowana", "is not installed") };
                crate::trf!(
                    "Ten procesor ma pamięć 3D V-Cache tylko na jednym z dwóch bloków rdzeni, a usługa AMD, która kieruje na niego gry (amd3dvcacheSvc), {state}. Gra może wtedy pracować na wolniejszym bloku albo skakać między blokami. Zainstaluj najnowszy sterownik chipsetu AMD i włącz Tryb gry w Windows.",
                    "This processor has 3D V-Cache on only one of its two core blocks, and the AMD service that steers games to it (amd3dvcacheSvc) {state}. A game may then run on the slower block or jump between blocks. Install the newest AMD chipset driver and turn on Windows Game Mode."
                )
            }
            Note::RadeonDriver { version, issues } => crate::trf!(
                "Sterownik Radeon {version} ma zacięcia opisane przez AMD w notatkach wydań: {issues}. Jeśli któreś Cię dotyczy, zainstaluj nowszy sterownik.",
                "Radeon driver {version} has stutters that AMD describes in its release notes: {issues}. If one of them affects you, install a newer driver."
            ),
            Note::LaptopPowerMode => tr(
                "Laptop działa na zasilaczu, ale tryb zasilania Windows nie jest ustawiony na „Najlepsza wydajność”. W wielu laptopach ten suwak steruje limitami mocy procesora i karty: w pomiarze tryb zrównoważony dawał 12-18 % niższą wydajność. Zmień go w Ustawienia > System > Zasilanie i bateria albo użyj trybu wydajności w programie producenta.",
                "The laptop runs on AC power, but the Windows power mode is not set to \"Best performance\". On many laptops this slider controls the processor and graphics power limits: in a measurement the balanced mode gave 12-18 % lower performance. Change it in Settings > System > Power & battery or use the performance mode in the maker's app.",
            )
            .to_owned(),
        }
    }
}

// ------------------------------- pady ----------------------------------------

/// Identyfikatory produktów Sony (VID 054C): DualShock 4 i DualSense.
const SONY_PADS: &[&str] = &["05C4", "09CC", "0CE6", "0DF2"];
/// Identyfikatory padów Xbox (VID 045E) łączących się przez Bluetooth.
const XBOX_BT_PADS: &[&str] = &["02E0", "02FD", "0B05", "0B13", "0B20", "0B22"];

/// Uwaga o padzie z identyfikatora urządzenia Windows (`InstanceId`).
/// USB: `USB\VID_054C&PID_0CE6\...`; Bluetooth: `..._VID&0002054C_PID&0CE6...`.
pub fn pad_note(instance_id: &str, name: &str) -> Option<Note> {
    let id = instance_id.to_ascii_uppercase();
    let pid = id.split("PID_").nth(1).or_else(|| id.split("PID&").nth(1))?.get(..4)?.to_owned();
    let bluetooth = id.starts_with("BTH") || id.contains("VID&0002") || id.contains("VID&02") || id.contains("{00001124-") || id.contains("{00001812-");
    let sony = id.contains("VID_054C") || id.contains("054C_PID");
    let microsoft = id.contains("VID_045E") || id.contains("045E_PID");
    if sony && SONY_PADS.contains(&pid.as_str()) && !bluetooth {
        let model = if matches!(pid.as_str(), "0CE6" | "0DF2") { "DualSense" } else { "DualShock 4" };
        return Some(Note::SonyPadUsb(model.to_owned()));
    }
    if microsoft && XBOX_BT_PADS.contains(&pid.as_str()) && bluetooth {
        return Some(Note::XboxPadBluetooth(if name.trim().is_empty() { "Pad Xbox".to_owned() } else { name.trim().to_owned() }));
    }
    None
}

// ---------------------------- ścieżka obrazu ---------------------------------

/// Karta graficzna z DXGI: nazwa, pamięć własna w MB i podłączone ekrany.
#[derive(Clone, Debug, PartialEq)]
pub struct Adapter {
    pub name: String,
    pub dedicated_mb: u64,
    pub outputs: Vec<String>,
}

/// Ekrany podłączone do karty zintegrowanej, gdy w komputerze jest karta
/// dedykowana (najwięcej własnej pamięci, co najmniej 2 GB).
pub fn display_notes(adapters: &[Adapter]) -> Vec<Note> {
    let Some(dedicated) = adapters.iter().filter(|a| a.dedicated_mb >= 2048).max_by_key(|a| a.dedicated_mb) else { return Vec::new() };
    adapters
        .iter()
        .filter(|a| a.name != dedicated.name && a.dedicated_mb < 2048)
        .flat_map(|a| a.outputs.iter().map(move |o| Note::DisplayOnIntegrated { display: o.clone(), integrated: a.name.clone(), dedicated: dedicated.name.clone() }))
        .collect()
}

// ------------------------------- dźwięk --------------------------------------

/// Uwaga, gdy szyna domyślnego wyjścia to Bluetooth (BTHENUM, BTHHFENUM, BTHLEDEVICE).
pub fn audio_note(name: &str, bus: &str) -> Option<Note> {
    bus.to_ascii_uppercase().starts_with("BTH").then(|| Note::BluetoothAudio(name.to_owned()))
}

// --------------------------- tryb zasilania ----------------------------------

/// Nakładka „Najlepsza wydajność” trybu zasilania Windows.
const BEST_PERFORMANCE: u128 = 0xded574b5_45a0_4f42_8737_46345c09c238;

/// Uwaga dla laptopa (ma baterię) na zasilaczu z inną nakładką niż najlepsza wydajność.
pub fn power_note(has_battery: bool, on_ac: bool, overlay: Option<u128>) -> Option<Note> {
    (has_battery && on_ac && overlay.is_some_and(|o| o != BEST_PERFORMANCE)).then_some(Note::LaptopPowerMode)
}

// --------------------------------- AMD ---------------------------------------

/// Zacięcia z notatek wydań AMD Software: (od wersji, do wersji, opis PL, opis
/// EN, poprawka). "Do" to ostatnia wersja z tym problemem na liście znanych.
type Known = ([u32; 3], [u32; 3], &'static str, &'static str, &'static str);
const RADEON_ISSUES: &[Known] = &[
    ([25, 1, 1], [25, 2, 1], "Marvel Rivals z generowaniem klatek FSR 3", "Marvel Rivals with FSR 3 frame generation", "25.3.1"),
    ([25, 6, 1], [25, 6, 1], "Alt+Tab i transmisja na Discordzie przy kilku monitorach", "Alt+Tab and Discord streaming with several monitors", "25.6.2"),
    ([25, 6, 1], [25, 6, 3], "filmy 4K z YouTube w Chrome", "4K YouTube videos in Chrome", "25.8.1"),
    ([25, 5, 1], [25, 6, 3], "Call of Duty: Warzone, mapa Verdansk", "Call of Duty: Warzone, Verdansk map", "25.8.1"),
    ([25, 3, 2], [25, 9, 2], "gogle VR 80/90 Hz na kartach RX 7000", "VR headsets at 80/90 Hz on RX 7000 cards", "25.10.2"),
];

/// "25.10.2" -> [25, 10, 2].
fn radeon_version(text: &str) -> Option<[u32; 3]> {
    let v: Vec<u32> = text.trim().split('.').map_while(|p| p.parse().ok()).collect();
    Some([*v.first()?, *v.get(1)?, *v.get(2)?])
}

/// Uwaga o sterowniku Radeon z zacięciami opisanymi przez AMD.
pub fn radeon_note(version: &str) -> Option<Note> {
    let v = radeon_version(version)?;
    let issues: Vec<String> = RADEON_ISSUES
        .iter()
        .filter(|(from, to, ..)| *from <= v && v <= *to)
        .map(|(_, _, pl, en, fixed)| format!("{} ({} {fixed})", tr(pl, en), tr("poprawione w", "fixed in")))
        .collect();
    (!issues.is_empty()).then(|| Note::RadeonDriver { version: version.trim().to_owned(), issues: issues.join("; ") })
}

/// Uwaga o fTPM: producent "AMD" i firmware starsze niż z poprawką. Progi jak w
/// sterowniku TPM jądra Linux: gałąź 6.x od 6.0.18.6, gałąź 3.x od 3.57.0.5.
pub fn ftpm_note(manufacturer: u32, firmware: u64) -> Option<Note> {
    const AMD: u32 = 0x414D_4400;
    let old = match firmware >> 48 {
        6 => firmware < 0x0006_0000_0018_0006,
        3 => firmware < 0x0003_0057_0000_0005,
        _ => false,
    };
    (manufacturer == AMD && old).then(|| {
        Note::AmdFtpm(format!("{:x}.{:x}.{:x}.{:x}", firmware >> 48, (firmware >> 32) & 0xFFFF, (firmware >> 16) & 0xFFFF, firmware & 0xFFFF))
    })
}

/// Procesory z 3D V-Cache na jednym z dwóch bloków rdzeni (9950X3D2 ma na obu).
pub fn one_sided_x3d(cpu: &str) -> bool {
    cpu.split_whitespace().any(|w| ["7900X3D", "7950X3D", "9900X3D", "9950X3D"].contains(&w.to_ascii_uppercase().as_str()))
}

/// Uwaga o usłudze 3D V-Cache; `start` - typ uruchamiania z rejestru (4 =
/// wyłączona), `None` - usługi nie ma.
pub fn x3d_note(cpu: &str, start: Option<u32>) -> Option<Note> {
    (one_sided_x3d(cpu) && start.is_none_or(|s| s == 4)).then(|| Note::X3dService { disabled: start == Some(4) })
}

// ------------------------------ resety karty ---------------------------------

/// Nagłówek zrzutu jądra (64 bity) z kodem zawieszenia karty: 0x117 - cały
/// sterownik, 0x141 - jeden silnik, 0x1B0 - awaria sterownika karty. Kody 0x1A8
/// i 0x1B8 to zrzut wywołany przez użytkownika (Win+Ctrl+Shift+B), nie awaria.
pub fn is_gpu_dump(head: &[u8]) -> bool {
    let code = head.get(0x38..0x3C).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
    head.starts_with(b"PAGEDU64") && matches!(code, Some(0x117 | 0x141 | 0x1B0))
}

/// Osobne resety karty (chwila pierwszego wpisu każdego): wpisy bliżej niż
/// minutę od poprzedniego to ten sam reset.
pub fn group_resets(mut times: Vec<u64>) -> Vec<u64> {
    times.sort_unstable();
    let mut out: Vec<u64> = Vec::new();
    let mut prev: Option<u64> = None;
    for t in times {
        if prev.is_none_or(|p| t - p > 60) {
            out.push(t);
        }
        prev = Some(t);
    }
    out
}

/// Liczba osobnych resetów karty: wpisy bliżej niż minutę to jeden reset.
pub fn reset_count(mut times: Vec<u64>) -> Option<(u32, u64)> {
    times.sort_unstable();
    let last = *times.last()?;
    let count = 1 + times.windows(2).filter(|w| w[1] - w[0] > 60).count() as u32;
    Some((count, last))
}

/// Producent i wersja firmware z odpowiedzi TPM2_GetCapability: po nagłówku
/// (10 bajtów), znaczniku i rodzaju idą liczba i pary (właściwość, wartość).
fn tpm_properties(r: &[u8]) -> Option<(u32, u64)> {
    let be = |at: usize| Some(u32::from_be_bytes(r.get(at..at + 4)?.try_into().ok()?));
    if be(6)? != 0 {
        return None;
    }
    let find = |want: u32| (0..be(15)?.min(64) as usize).find_map(|i| (be(19 + i * 8)? == want).then(|| be(23 + i * 8))?);
    Some((find(0x105)?, (find(0x10B)? as u64) << 32 | find(0x10C)? as u64))
}

// ---------------------------- odczyt z systemu -------------------------------

#[cfg(windows)]
mod sys {
    use super::*;

    fn pads() -> Vec<Note> {
        // Urządzenia Sony i Microsoft obecne w systemie: identyfikator|nazwa.
        let script = "Get-PnpDevice -PresentOnly | Where-Object { $_.InstanceId -match 'VID(_|&0002|&02)(054C|045E)' } | ForEach-Object { $_.InstanceId + '|' + $_.FriendlyName }";
        let Ok(text) = crate::tune::powershell(script) else { return Vec::new() };
        let mut out: Vec<Note> = Vec::new();
        for line in text.lines() {
            let (id, name) = line.split_once('|').unwrap_or((line, ""));
            if let Some(n) = pad_note(id, name) {
                if !out.contains(&n) {
                    out.push(n);
                }
            }
        }
        out
    }

    fn adapters() -> Vec<Adapter> {
        use windows::Win32::Graphics::Dxgi::*;
        let mut out = Vec::new();
        // SAFETY: wyliczenie kart i ekranów DXGI.
        unsafe {
            let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
            let mut i = 0;
            while let Ok(adapter) = factory.EnumAdapters1(i) {
                i += 1;
                let Ok(desc) = adapter.GetDesc1() else { continue };
                // Bez programowej karty Microsoftu.
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    continue;
                }
                let mut outputs = Vec::new();
                let mut o = 0;
                while let Ok(output) = adapter.EnumOutputs(o) {
                    o += 1;
                    if let Ok(d) = output.GetDesc() {
                        if d.AttachedToDesktop.as_bool() {
                            let name = String::from_utf16_lossy(&d.DeviceName);
                            outputs.push(name.trim_end_matches('\0').trim_start_matches(r"\\.\").to_owned());
                        }
                    }
                }
                out.push(Adapter {
                    name: String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').to_owned(),
                    dedicated_mb: desc.DedicatedVideoMemory as u64 / (1024 * 1024),
                    outputs,
                });
            }
        }
        out
    }

    fn power() -> Option<Note> {
        #[repr(C)]
        #[derive(Default)]
        struct Status {
            ac_line: u8,
            battery_flag: u8,
            battery_percent: u8,
            system_status: u8,
            lifetime: u32,
            full_lifetime: u32,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetSystemPowerStatus(status: *mut Status) -> i32;
        }
        let mut s = Status::default();
        let mut overlay = windows::core::GUID::zeroed();
        // SAFETY: wskaźniki na zmienne lokalne.
        let ok = unsafe { GetSystemPowerStatus(&mut s) } != 0;
        // Funkcji nie ma w bibliotece importów powrprof - szukamy jej w pliku DLL.
        type Overlay = unsafe extern "system" fn(*mut windows::core::GUID) -> u32;
        // SAFETY: biblioteka systemowa; sygnatura jak w powrprof.dll.
        let got = unsafe {
            crate::dll::Library::new("powrprof.dll").ok().is_some_and(|lib| lib.get::<Overlay>(b"PowerGetEffectiveOverlayScheme\0").is_ok_and(|f| f(&mut overlay) == 0))
        };
        if !ok {
            return None;
        }
        // battery_flag: 128 = brak baterii, 255 = stan nieznany.
        power_note(s.battery_flag & 128 == 0 && s.battery_flag != 255, s.ac_line == 1, got.then(|| overlay.to_u128()))
    }

    /// Chwile zawieszeń karty ze zrzutów `LiveKernelReports` (kod w nagłówku).
    fn gpu_dumps(since: u64) -> Vec<u64> {
        use std::io::Read;
        let root = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("LiveKernelReports");
        let mut out = Vec::new();
        for dir in [root.clone(), root.join("WATCHDOG")] {
            for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let Some(time) = f.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) else { continue };
                let mut head = [0u8; 0x3C];
                if time.as_secs() >= since && std::fs::File::open(f.path()).and_then(|mut f| f.read_exact(&mut head)).is_ok() && is_gpu_dump(&head) {
                    out.push(time.as_secs());
                }
            }
        }
        out
    }

    /// Resety karty z 30 dni: wpisy sterownika w dzienniku System i zrzuty
    /// nadzoru sterownika obrazu.
    fn gpu_resets() -> Option<Note> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
        reset_count(gpu_reset_times(now - 30 * 86_400)).map(|(count, last)| Note::GpuResets { count, last: crate::whea::local(last) })
    }

    /// Chwile resetów karty od `since` (sekundy od 1970): wpisy sterownika w
    /// dzienniku System i zrzuty nadzoru sterownika obrazu. Jeden reset
    /// zostawia zwykle kilka wpisów - grupuje je `reset_count`/`group_resets`.
    pub fn gpu_reset_times(since: u64) -> Vec<u64> {
        let from = crate::fps_watch::utc_text(since);
        let mut times = gpu_dumps(since);
        let query = format!("*[System[(Provider[@Name='Display'] or Provider[@Name='nvlddmkm']) and TimeCreated[@SystemTime>='{from}']]]");
        let _ = crate::whea::query_xml("System", &query, 2000, &mut |xml| {
            if let Some(r) = crate::fps_watch::parse_log(xml) {
                if crate::hitch_events::is_gpu_reset(&r.provider, r.id, &r.detail) {
                    times.push(r.time / 10_000_000);
                }
            }
            true
        });
        times
    }

    /// Wersja pakietu AMD Software z klucza sterownika karty.
    fn radeon_version() -> Option<String> {
        use crate::tune::reg;
        let class = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        reg::subkeys(reg::HKLM, class).iter().find_map(|k| reg::get_string(reg::HKLM, &format!(r"{class}\{k}"), "RadeonSoftwareVersion")).filter(|v| !v.is_empty())
    }

    /// Producent i wersja firmware modułu TPM 2.0 (polecenie GetCapability
    /// przez usługę TBS Windows - sam odczyt).
    pub fn tpm() -> Option<(u32, u64)> {
        #[repr(C)]
        struct Params {
            version: u32,
            flags: u32,
        }
        type Create = unsafe extern "system" fn(*const Params, *mut isize) -> u32;
        type Submit = unsafe extern "system" fn(isize, u32, u32, *const u8, u32, *mut u8, *mut u32) -> u32;
        type Close = unsafe extern "system" fn(isize) -> u32;
        // TPM2_GetCapability(TPM_CAP_TPM_PROPERTIES, od 0x105 producent, 8 wartości).
        const COMMAND: [u8; 22] = [0x80, 0x01, 0, 0, 0, 22, 0, 0, 0x01, 0x7A, 0, 0, 0, 6, 0, 0, 0x01, 0x05, 0, 0, 0, 8];
        let mut out = [0u8; 512];
        let mut len = out.len() as u32;
        // SAFETY: sygnatury jak w tbs.h; bufory żyją przez całe wywołanie.
        let code = unsafe {
            let lib = crate::dll::Library::new("tbs.dll").ok()?;
            let create = *lib.get::<Create>(b"Tbsi_Context_Create\0").ok()?;
            let submit = *lib.get::<Submit>(b"Tbsip_Submit_Command\0").ok()?;
            let close = *lib.get::<Close>(b"Tbsip_Context_Close\0").ok()?;
            let mut context = 0isize;
            // Wersja 2, TPM 2.0 (bit 2).
            if create(&Params { version: 2, flags: 4 }, &mut context) != 0 {
                return None;
            }
            let code = submit(context, 0, 200, COMMAND.as_ptr(), COMMAND.len() as u32, out.as_mut_ptr(), &mut len);
            close(context);
            code
        };
        (code == 0).then(|| tpm_properties(&out[..(len as usize).min(out.len())])).flatten()
    }

    pub fn scan() -> Vec<Note> {
        let mut out = display_notes(&adapters());
        out.extend(crate::audio_latency::default_output_bus().and_then(|(name, bus)| audio_note(&name, &bus)));
        out.extend(power());
        out.extend(pads());
        out.extend(gpu_resets());
        let cpu = crate::cpu::cpu_info();
        if cpu.amd {
            let start = crate::tune::reg::get_dword(crate::tune::reg::HKLM, r"SYSTEM\CurrentControlSet\Services\amd3dvcacheSvc", "Start");
            out.extend(x3d_note(&cpu.name, start));
            out.extend(tpm().and_then(|(maker, firmware)| ftpm_note(maker, firmware)));
        }
        out.extend(radeon_version().and_then(|v| radeon_note(&v)));
        out
    }

    /// Stan odczytany z systemu, do testu na żywo.
    #[cfg(test)]
    pub fn raw() -> String {
        eprintln!("TPM {:x?}, Radeon {:?}", tpm(), radeon_version());
        format!("karty: {:?}\ndźwięk: {:?}\nzasilanie: {:?}\npady: {:?}", adapters(), crate::audio_latency::default_output_bus(), power(), pads())
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn scan() -> Vec<super::Note> {
        Vec::new()
    }

    pub fn gpu_reset_times(_since: u64) -> Vec<u64> {
        Vec::new()
    }
}

pub use sys::gpu_reset_times;

// ------------------------------ interfejs ------------------------------------

#[derive(Default)]
struct Shared {
    running: bool,
    notes: Option<Vec<Note>>,
}

/// Sekcja w TUNE > System: odczyt w tle przy pierwszym wyświetleniu.
#[derive(Default)]
pub struct Panel {
    shared: Arc<Mutex<Shared>>,
}

impl Panel {
    fn scan(&self, ctx: &egui::Context) {
        if let Ok(mut s) = self.shared.lock() {
            if s.running {
                return;
            }
            s.running = true;
        }
        let (shared, ctx) = (self.shared.clone(), ctx.clone());
        crate::spawn("chain-check", move || {
            let notes = sys::scan();
            if let Ok(mut s) = shared.lock() {
                s.notes = Some(notes);
                s.running = false;
            }
            ctx.request_repaint();
        });
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let (running, notes) = self.shared.lock().map(|s| (s.running, s.notes.clone())).unwrap_or_default();
        if notes.is_none() && !running {
            self.scan(ui.ctx());
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Sprzęt a opóźnienie i zacięcia:", "Hardware vs latency and stutter:")).size(13.0));
            match &notes {
                None => {
                    ui.spinner();
                }
                Some(n) if n.is_empty() => {
                    ui.label(RichText::new(tr("bez uwag", "nothing to report")).size(12.5).color(crate::theme::ok()));
                }
                Some(n) => {
                    ui.label(RichText::new(crate::trf!("uwagi: {}", "notes: {}", n.len())).size(12.5).color(warn()));
                }
            }
            if ui
                .add_enabled(!running, egui::Button::new(tr("Sprawdź ponownie", "Check again")).small())
                .on_hover_text(tr(
                    "Sprawdza: pad podłączony wolniejszym łączem, monitor podłączony do karty zintegrowanej, dźwięk przez Bluetooth, tryb zasilania laptopa, resety karty graficznej z 30 dni, a na komputerach AMD także fTPM, usługę 3D V-Cache i sterownik Radeon ze znanymi zacięciami. Sam odczyt - program niczego tu nie zmienia.",
                    "Checks: a controller on the slower link, a monitor connected to the integrated card, sound over Bluetooth, the laptop power mode, graphics card resets from the last 30 days, and on AMD computers also the fTPM, the 3D V-Cache service and a Radeon driver with known stutters. Read-only - the program changes nothing here.",
                ))
                .clicked()
            {
                self.scan(ui.ctx());
            }
        });
        for note in notes.iter().flatten() {
            ui.horizontal(|ui| {
                ui.add_space(22.0);
                ui.add(egui::Label::new(RichText::new(note.text()).size(12.0).color(muted())).wrap());
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads() {
        // DualSense po kablu: uwaga; przez Bluetooth: nie.
        assert_eq!(pad_note(r"USB\VID_054C&PID_0CE6\5&1A2B3C&0&2", "Wireless Controller"), Some(Note::SonyPadUsb("DualSense".into())));
        assert_eq!(pad_note(r"HID\VID_054C&PID_09CC&MI_03\7&1234", ""), Some(Note::SonyPadUsb("DualShock 4".into())));
        assert_eq!(pad_note(r"BTHENUM\{00001124-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0CE6\8&ABC", "Wireless Controller"), None);
        // Pad Xbox przez Bluetooth: uwaga; po kablu: nie.
        assert_eq!(
            pad_note(r"HID\{00001812-0000-1000-8000-00805F9B34FB}_DEV_VID&02045E_PID&0B13_REV&0509\9&DEF", "Xbox Wireless Controller"),
            Some(Note::XboxPadBluetooth("Xbox Wireless Controller".into()))
        );
        assert_eq!(pad_note(r"USB\VID_045E&PID_0B12\3032", "Xbox Controller"), None);
        // Mysz i klawiatura Microsoftu albo inne urządzenia Sony to nie pady.
        assert_eq!(pad_note(r"USB\VID_045E&PID_07A5\6&1", "Mouse"), None);
        assert_eq!(pad_note(r"BTHENUM\{00001124-0000-1000-8000-00805F9B34FB}_VID&0002045E_PID&0800\1", "Keyboard"), None);
        assert_eq!(pad_note(r"USB\VID_054C&PID_0994\1", "Headset"), None);
        assert_eq!(pad_note("ROOT\\SYSTEM\\0001", ""), None);
    }

    #[test]
    fn display_path() {
        let a = |name: &str, mb: u64, outputs: &[&str]| Adapter { name: name.into(), dedicated_mb: mb, outputs: outputs.iter().map(|s| s.to_string()).collect() };
        // Monitor na karcie dedykowanej: bez uwag.
        assert!(display_notes(&[a("NVIDIA GeForce RTX 5070", 12000, &["DISPLAY1"]), a("Intel UHD Graphics", 128, &[])]).is_empty());
        // Laptop hybrydowy albo monitor w gnieździe płyty głównej.
        assert_eq!(
            display_notes(&[a("NVIDIA GeForce RTX 4060 Laptop GPU", 8000, &[]), a("Intel Iris Xe", 128, &["DISPLAY1"])]),
            vec![Note::DisplayOnIntegrated { display: "DISPLAY1".into(), integrated: "Intel Iris Xe".into(), dedicated: "NVIDIA GeForce RTX 4060 Laptop GPU".into() }]
        );
        // Sama karta zintegrowana albo dwie dedykowane: bez uwag.
        assert!(display_notes(&[a("Intel UHD Graphics", 128, &["DISPLAY1"])]).is_empty());
        assert!(display_notes(&[a("RTX 5090", 32000, &["DISPLAY1"]), a("RTX 3060", 12000, &["DISPLAY2"])]).is_empty());
    }

    #[test]
    fn amd_notes() {
        const AMD: u32 = 0x414D_4400;
        assert_eq!(ftpm_note(AMD, 0x0003_0057_0000_0004), Some(Note::AmdFtpm("3.57.0.4".into())));
        assert_eq!(ftpm_note(AMD, 0x0003_0057_0000_0005), None);
        assert!(ftpm_note(AMD, 0x0006_0000_0018_0005).is_some() && ftpm_note(AMD, 0x0006_0000_0018_0006).is_none());
        // Inny producent i nieznana gałąź: bez uwag.
        assert_eq!(ftpm_note(0x494E_5443, 0x0003_0000_0000_0000), None);
        assert_eq!(ftpm_note(AMD, 0x0005_0000_0000_0000), None);

        let dual = "AMD Ryzen 9 7950X3D 16-Core Processor";
        assert_eq!(x3d_note(dual, None), Some(Note::X3dService { disabled: false }));
        assert_eq!(x3d_note(dual, Some(4)), Some(Note::X3dService { disabled: true }));
        assert_eq!(x3d_note(dual, Some(2)), None);
        // Jeden blok rdzeni, V-Cache na obu blokach i zwykły Ryzen.
        for cpu in ["AMD Ryzen 7 9800X3D 8-Core Processor", "AMD Ryzen 9 9950X3D2 16-Core Processor", "AMD Ryzen 9 9950X 16-Core Processor"] {
            assert_eq!(x3d_note(cpu, None), None, "{cpu}");
        }

        let Some(Note::RadeonDriver { issues, .. }) = radeon_note("25.6.1") else { panic!() };
        assert_eq!(issues.split("; ").count(), 4);
        assert!(radeon_note("25.9.2").is_some() && radeon_note("25.10.2").is_none());
        assert!(radeon_note("26.11.2").is_none() && radeon_note("").is_none());
    }

    #[test]
    fn card_resets_are_grouped() {
        let head = |code: u32| {
            let mut h = vec![0u8; 0x3C];
            h[..8].copy_from_slice(b"PAGEDU64");
            h[0x38..0x3C].copy_from_slice(&code.to_le_bytes());
            h
        };
        assert!(is_gpu_dump(&head(0x117)) && is_gpu_dump(&head(0x141)) && !is_gpu_dump(&head(0x1A8)) && !is_gpu_dump(b"PAGE"));
        assert_eq!(reset_count(vec![]), None);
        // Trzy wpisy w kilka sekund to jeden reset.
        assert_eq!(reset_count(vec![1_005, 1_000, 1_002, 90_000]), Some((2, 90_000)));
    }

    #[test]
    fn tpm_answer() {
        let mut r = vec![0x80, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        for v in [6u32, 3, 0x105, 0x414D_4400, 0x10B, 0x0003_0057, 0x10C, 5] {
            r.extend(v.to_be_bytes());
        }
        assert_eq!(tpm_properties(&r), Some((0x414D_4400, 0x0003_0057_0000_0005)));
        r[9] = 1;
        assert_eq!(tpm_properties(&r), None);
    }

    #[test]
    fn audio_and_power() {
        assert_eq!(audio_note("WH-1000XM5", "BTHENUM"), Some(Note::BluetoothAudio("WH-1000XM5".into())));
        assert_eq!(audio_note("Headset", "BTHHFENUM"), Some(Note::BluetoothAudio("Headset".into())));
        assert_eq!(audio_note("aune USB DAC", "USB"), None);
        assert_eq!(audio_note("Speakers", "HDAUDIO"), None);
        // Komputer stacjonarny, laptop na baterii i laptop w najlepszej wydajności: bez uwag.
        assert_eq!(power_note(false, true, Some(0)), None);
        assert_eq!(power_note(true, false, Some(0)), None);
        assert_eq!(power_note(true, true, Some(BEST_PERFORMANCE)), None);
        assert_eq!(power_note(true, true, None), None);
        assert_eq!(power_note(true, true, Some(0)), Some(Note::LaptopPowerMode));
        // Każda uwaga ma tekst.
        assert!(Note::LaptopPowerMode.text().len() > 40);
        assert!(Note::SonyPadUsb("DualSense".into()).text().contains("DualSense"));
    }

    /// Odczyt na tym komputerze: `cargo test chain_check_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn chain_check_live() {
        eprintln!("{}", sys::raw());
        for n in sys::scan() {
            eprintln!("UWAGA: {}", n.text());
        }
    }
}
