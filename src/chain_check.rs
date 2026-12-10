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
            crate::dll::Library::new("powrprof.dll").ok().is_some_and(|lib| lib.get::<Overlay>(b"PowerGetEffectiveOverlayScheme ").is_ok_and(|f| f(&mut overlay) == 0))
        };
        if !ok {
            return None;
        }
        // battery_flag: 128 = brak baterii, 255 = stan nieznany.
        power_note(s.battery_flag & 128 == 0 && s.battery_flag != 255, s.ac_line == 1, got.then(|| overlay.to_u128()))
    }

    pub fn scan() -> Vec<Note> {
        let mut out = display_notes(&adapters());
        out.extend(crate::audio_latency::default_output_bus().and_then(|(name, bus)| audio_note(&name, &bus)));
        out.extend(power());
        out.extend(pads());
        out
    }

    /// Stan odczytany z systemu, do testu na żywo.
    #[cfg(test)]
    pub fn raw() -> String {
        format!("karty: {:?}\ndźwięk: {:?}\nzasilanie: {:?}\npady: {:?}", adapters(), crate::audio_latency::default_output_bus(), power(), pads())
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn scan() -> Vec<super::Note> {
        Vec::new()
    }
}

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
            ui.label(RichText::new(tr("Sprzęt i połączenia a opóźnienie:", "Hardware and connections vs latency:")).size(13.0));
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
                    "Sprawdza: pad podłączony wolniejszym łączem, monitor podłączony do karty zintegrowanej, dźwięk przez Bluetooth i tryb zasilania laptopa. Sam odczyt - program niczego tu nie zmienia.",
                    "Checks: a controller on the slower link, a monitor connected to the integrated card, sound over Bluetooth and the laptop power mode. Read-only - the program changes nothing here.",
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
