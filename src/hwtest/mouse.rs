//! Test myszy: jak często naprawdę przychodzą jej raporty.
//!
//! Windows podaje surowe raporty (Raw Input, `WM_INPUT`) także wtedy, gdy
//! okno nie jest na wierzchu. Każdy dostaje znacznik czasu w osobnym wątku o
//! wysokim priorytecie. Liczą się tylko odstępy w trakcie szybkiego ruchu -
//! nieruchoma albo wolna mysz sama wysyła rzadziej.

/// Częstotliwości, które oferują myszy (Hz).
const NOMINAL: [f32; 7] = [125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0];
/// Odstęp dłuższy niż tyle (ms) to zatrzymanie ręki.
const STOP_MS: f64 = 30.0;
/// Najmniejszy ruch w raporcie, przy którym mysz na pewno ma co wysyłać.
const FAST: i32 = 2;
/// Najmniej odstępów, z których warto coś wnioskować.
const MIN: usize = 200;

#[derive(Clone, Copy, Debug)]
pub struct Report {
    /// Chwila odebrania (ms).
    pub at: f64,
    pub dx: i32,
    pub dy: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// Raporty na sekundę w trakcie ruchu.
    pub rate: f32,
    /// Najbliższa częstotliwość, którą ma w ustawieniach mysz.
    pub nominal: f32,
    /// Brakujące raporty (%).
    pub missed: f32,
    pub p99_ms: f32,
    pub max_ms: f32,
    pub reports: usize,
}

/// Wynik z raportów jednej myszy; `None`, gdy ruchu było za mało.
pub fn analyse(reports: &[Report]) -> Option<Outcome> {
    let fast = |r: &Report| r.dx.abs() + r.dy.abs() >= FAST;
    let mut gaps: Vec<f64> =
        reports.windows(2).filter(|w| fast(&w[0]) && fast(&w[1])).map(|w| w[1].at - w[0].at).filter(|g| *g >= 0.0 && *g < STOP_MS).collect();
    if gaps.len() < MIN {
        return None;
    }
    gaps.sort_by(f64::total_cmp);
    // Raporty bywają odbierane parami (0 ms i 2 ms), więc tempo liczy się
    // ze średniej, po odrzuceniu najdłuższych 2 % odstępów.
    let core = &gaps[..gaps.len() * 98 / 100];
    let mean = core.iter().sum::<f64>() / core.len() as f64;
    if mean <= 0.0 {
        return None;
    }
    let measured = (1000.0 / mean) as f32;
    let nominal = NOMINAL.into_iter().min_by(|a, b| (a / measured).ln().abs().total_cmp(&(b / measured).ln().abs()))?;
    let total: f64 = gaps.iter().sum();
    let expected = total * nominal as f64 / 1000.0;
    Some(Outcome {
        rate: (gaps.len() as f64 * 1000.0 / total) as f32,
        nominal,
        missed: ((1.0 - gaps.len() as f64 / expected) * 100.0).clamp(0.0, 100.0) as f32,
        p99_ms: gaps[(gaps.len() - 1) * 99 / 100] as f32,
        max_ms: gaps[gaps.len() - 1] as f32,
        reports: gaps.len(),
    })
}

/// Zbiera raporty przez `secs` sekund; `progress` dostaje ich liczbę.
/// Zwraca raporty myszy, która ruszała się najwięcej.
#[cfg(windows)]
pub fn record(secs: f32, stop: &std::sync::atomic::AtomicBool, progress: impl Fn(f32, usize)) -> Result<Vec<Report>, String> {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::atomic::Ordering::Relaxed;
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, HWND_MESSAGE, MSG, PM_REMOVE, QS_ALLINPUT, WINDOW_EX_STYLE,
        WINDOW_STYLE, WM_INPUT,
    };

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct RawDevice {
        page: u16,
        usage: u16,
        flags: u32,
        target: isize,
    }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterRawInputDevices(devices: *const RawDevice, count: u32, size: u32) -> i32;
        fn GetRegisteredRawInputDevices(devices: *mut RawDevice, count: *mut u32, size: u32) -> u32;
        fn GetRawInputData(input: isize, command: u32, data: *mut c_void, size: *mut u32, header: u32) -> u32;
    }
    const DEVICE: u32 = size_of::<RawDevice>() as u32;
    const INPUTSINK: u32 = 0x100;
    const RID_INPUT: u32 = 0x1000_0003;

    let failed = || crate::i18n::tr("Windows nie pozwolił odczytać raportów myszy", "Windows did not allow reading the mouse reports").to_owned();
    // SAFETY: okno tylko na wiadomości, niszczone na końcu funkcji w tym samym wątku.
    let window = unsafe {
        CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)
    }
    .map_err(|e| format!("{}: {e}", failed()))?;
    // Rejestracja jest wspólna dla całego programu - poprzednia wraca po teście.
    let mut before = [RawDevice::default(); 16];
    let mut count = before.len() as u32;
    // SAFETY: bufor na 16 wpisów z podanym rozmiarem.
    let known = unsafe { GetRegisteredRawInputDevices(before.as_mut_ptr(), &mut count, DEVICE) };
    let known = if known == u32::MAX { 0 } else { known as usize };
    let mouse = RawDevice { page: 1, usage: 2, flags: INPUTSINK, target: window.0 as isize };
    // SAFETY: jeden wpis z podanym rozmiarem.
    if unsafe { RegisterRawInputDevices(&mouse, 1, DEVICE) } == 0 {
        // SAFETY: okno utworzone wyżej.
        unsafe { let _ = DestroyWindow(window); }
        return Err(failed());
    }
    // SAFETY: priorytet bieżącego wątku.
    unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST); }

    let mut found: HashMap<usize, Vec<Report>> = HashMap::new();
    let started = std::time::Instant::now();
    let mut shown = std::time::Instant::now();
    let mut total = 0usize;
    while !stop.load(Relaxed) && started.elapsed().as_secs_f32() < secs {
        // SAFETY: czekanie na wiadomości tego wątku, najwyżej 50 ms.
        unsafe { MsgWaitForMultipleObjects(None, false, 50, QS_ALLINPUT) };
        let mut msg = MSG::default();
        // SAFETY: odbiór wiadomości do zmiennej lokalnej.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_INPUT {
                let at = started.elapsed().as_secs_f64() * 1000.0;
                // RAWINPUT dla myszy: nagłówek 24 bajty + 24 bajty danych.
                let mut raw = [0u64; 8];
                let mut size = size_of_val(&raw) as u32;
                // SAFETY: bufor 64 bajty; uchwyt z wiadomości WM_INPUT.
                let n = unsafe { GetRawInputData(msg.lParam.0, RID_INPUT, raw.as_mut_ptr().cast(), &mut size, 24) };
                // SAFETY: odczyt bajtów tego samego bufora.
                let b = unsafe { std::slice::from_raw_parts(raw.as_ptr().cast::<u8>(), 64) };
                let int = |o: usize| i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
                let relative = b[24] & 1 == 0;
                if n != u32::MAX && n >= 48 && int(0) == 0 && relative {
                    let (dx, dy) = (int(36), int(40));
                    if dx != 0 || dy != 0 {
                        found.entry(raw[1] as usize).or_default().push(Report { at, dx, dy });
                        total += 1;
                    }
                }
            }
            // SAFETY: domyślna obsługa zwalnia dane WM_INPUT.
            unsafe { DispatchMessageW(&msg) };
        }
        if shown.elapsed().as_millis() >= 100 {
            shown = std::time::Instant::now();
            progress(started.elapsed().as_secs_f32(), total);
        }
    }
    let removed = RawDevice { page: 1, usage: 2, flags: 1, target: 0 };
    // SAFETY: odwołanie własnej rejestracji, przywrócenie poprzedniej, zamknięcie okna.
    unsafe {
        RegisterRawInputDevices(&removed, 1, DEVICE);
        for d in before[..known].iter().filter(|d| d.page == 1 && d.usage == 2) {
            RegisterRawInputDevices(d, 1, DEVICE);
        }
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
        let _ = DestroyWindow(window);
    }
    Ok(found.into_values().max_by_key(Vec::len).unwrap_or_default())
}

// ---- droga myszy przez USB: koncentratory i sąsiedzi na kontrolerze

/// Rodzaj urządzenia na tym samym kontrolerze co mysz. Kamera, dźwięk USB i
/// gogle VR przesyłają ciągły strumień (transfery izochroniczne), który
/// rezerwuje stały czas w każdej ramce magistrali.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Other,
    Audio,
    Camera,
    Vr,
}

const CLASS_CAMERA: &str = "{ca3e7ab9-b4c3-4ae6-8251-579ef933890f}";
const CLASS_IMAGE: &str = "{6bdd1fc6-810f-11d0-bec7-08002be2092f}";
const CLASS_MEDIA: &str = "{4d36e96c-e325-11ce-bfc1-08002be10318}";
const CLASS_BLUETOOTH: &str = "{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}";
/// Fragmenty nazw gogli VR (małe litery).
const VR: [&str; 10] = ["oculus", "rift", "quest", "vive", "valve index", "pimax", "reverb g2", "mixed reality", "holographic", "varjo"];

/// Rodzaj z klasy urządzenia (GUID) i jego nazwy.
pub fn kind_of(class: &str, name: &str) -> Kind {
    let name = name.to_lowercase();
    if VR.iter().any(|v| name.contains(v)) {
        Kind::Vr
    } else if class.eq_ignore_ascii_case(CLASS_CAMERA) || class.eq_ignore_ascii_case(CLASS_IMAGE) {
        Kind::Camera
    } else if class.eq_ignore_ascii_case(CLASS_MEDIA) {
        Kind::Audio
    } else {
        Kind::Other
    }
}

/// Węzeł drzewa urządzeń pod kontrolerem USB.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub id: String,
    /// Nazwa podana przez samo urządzenie, a bez niej - z rejestru.
    pub name: String,
    /// Klasa urządzenia (GUID).
    pub class: String,
    /// Sterownik (usługa), np. usbhub3, usbccgp, HidUsb.
    pub service: String,
    pub children: Vec<Node>,
}

impl Node {
    fn root_hub(&self) -> bool {
        self.id.to_ascii_uppercase().contains("ROOT_HUB")
    }

    /// Koncentrator: główny w kontrolerze albo zewnętrzny.
    fn hub(&self) -> bool {
        self.root_hub() || ["usbhub", "usbhub3"].iter().any(|s| self.service.eq_ignore_ascii_case(s))
    }

    /// Najbardziej „strumieniowy” rodzaj w całym poddrzewie. Pod kartą
    /// Bluetooth wiszą urządzenia bezprzewodowe (np. słuchawki) - ich dźwięk
    /// nie jest strumieniem USB, więc karta liczy się jako zwykłe urządzenie.
    fn kind(&self) -> Kind {
        if self.class.eq_ignore_ascii_case(CLASS_BLUETOOTH) {
            return Kind::Other;
        }
        self.children.iter().map(Node::kind).fold(kind_of(&self.class, &self.name), Kind::max)
    }

    /// Czy w poddrzewie jest nazwa z „monitor”.
    fn monitor(&self) -> bool {
        self.name.to_lowercase().contains("monitor") || self.children.iter().any(Node::monitor)
    }

    /// Droga od tego węzła do urządzenia `id` (oba końce włącznie).
    fn path(&self, id: &str) -> Option<Vec<&Node>> {
        if self.id.eq_ignore_ascii_case(id) {
            return Some(vec![self]);
        }
        self.children.iter().find_map(|c| c.path(id)).map(|mut p| {
            p.insert(0, self);
            p
        })
    }

    /// Urządzenia USB (dzieci koncentratorów, bez samych koncentratorów)
    /// razem z koncentratorem, do którego są wpięte.
    fn devices<'a>(&'a self, out: &mut Vec<(&'a Node, &'a Node)>) {
        for c in &self.children {
            if self.hub() && !c.hub() {
                out.push((c, self));
            }
            c.devices(out);
        }
    }
}

/// Inne urządzenie na kontrolerze myszy.
#[derive(Clone, Debug, PartialEq)]
pub struct Peer {
    pub name: String,
    pub kind: Kind,
    /// Wpięte w ten sam zewnętrzny koncentrator co mysz.
    pub same_hub: bool,
}

/// Droga jednej myszy do kontrolera USB.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsbPath {
    pub mouse: String,
    /// Zewnętrzne koncentratory między myszą a kontrolerem.
    pub hubs: Vec<String>,
    /// Któryś z nich ma w poddrzewie urządzenie z „monitor” w nazwie.
    pub monitor_hub: bool,
    pub controller: String,
    pub peers: Vec<Peer>,
    /// Kontrolery USB w komputerze.
    pub controllers: usize,
}

/// Droga do myszy `mouse` (identyfikator urządzenia USB) w drzewie kontrolera.
pub fn usb_path(controller: &Node, mouse: &str) -> Option<UsbPath> {
    let path = controller.path(mouse)?;
    let me = *path.last()?;
    let ext: Vec<&Node> = path.iter().copied().filter(|n| n.hub() && !n.root_hub()).collect();
    // Koncentrator, w który mysz jest wpięta bezpośrednio.
    let parent = path.iter().rev().nth(1).filter(|n| n.hub() && !n.root_hub()).map(|n| n.id.clone());
    let mut all = Vec::new();
    controller.devices(&mut all);
    let peers = all
        .into_iter()
        .filter(|(d, _)| !d.id.eq_ignore_ascii_case(&me.id))
        .map(|(d, hub)| Peer {
            name: if d.name.is_empty() { d.id.clone() } else { d.name.clone() },
            kind: d.kind(),
            same_hub: parent.as_deref().is_some_and(|p| hub.id.eq_ignore_ascii_case(p)),
        })
        .collect();
    Some(UsbPath {
        mouse: if me.name.is_empty() { me.id.clone() } else { me.name.clone() },
        hubs: ext.iter().map(|n| if n.name.is_empty() { n.id.clone() } else { n.name.clone() }).collect(),
        monitor_hub: ext.iter().any(|n| n.monitor()),
        controller: controller.name.clone(),
        peers,
        controllers: 0,
    })
}

/// Klawiatury też zgłaszają „mysz” (dodatkowe klawisze); pomijamy je, jeśli
/// jest choć jedna inna mysz.
pub fn pick_mice(list: Vec<UsbPath>) -> Vec<UsbPath> {
    let keyboard = |p: &UsbPath| ["keyboard", "klawiatura"].iter().any(|k| p.mouse.to_lowercase().contains(k));
    if list.iter().all(keyboard) {
        return list;
    }
    list.into_iter().filter(|p| !keyboard(p)).collect()
}

#[cfg(windows)]
pub(super) mod usb {
    use super::{Node, UsbPath};
    use std::ffi::c_void;

    const CR_SUCCESS: u32 = 0;
    /// CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT.
    const FILTER_PRESENT_CLASS: u32 = 0x200 | 0x100;
    const CM_DRP_SERVICE: u32 = 0x05;
    const CM_DRP_CLASSGUID: u32 = 0x09;
    const CLASS_MOUSE: &str = "{4d36e96f-e325-11ce-bfc1-08002be10318}";
    const CLASS_USB: &str = "{36fc9e60-c465-11cf-8056-444553540000}";

    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    #[repr(C)]
    struct PropKey {
        fmtid: Guid,
        pid: u32,
    }
    /// DEVPKEY_Device_BusReportedDeviceDesc - nazwa podana przez samo urządzenie.
    const BUS_NAME: PropKey = PropKey { fmtid: Guid(0x540b947e, 0x8b40, 0x45bc, [0xa8, 0xa2, 0x6a, 0x0b, 0x89, 0x4c, 0xbd, 0xa2]), pid: 4 };

    #[link(name = "cfgmgr32")]
    extern "system" {
        fn CM_Get_Device_ID_List_SizeW(len: *mut u32, filter: *const u16, flags: u32) -> u32;
        fn CM_Get_Device_ID_ListW(filter: *const u16, buffer: *mut u16, len: u32, flags: u32) -> u32;
        fn CM_Locate_DevNodeW(dev: *mut u32, id: *const u16, flags: u32) -> u32;
        fn CM_Get_Parent(parent: *mut u32, dev: u32, flags: u32) -> u32;
        fn CM_Get_Child(child: *mut u32, dev: u32, flags: u32) -> u32;
        fn CM_Get_Sibling(sibling: *mut u32, dev: u32, flags: u32) -> u32;
        fn CM_Get_Device_IDW(dev: u32, buffer: *mut u16, len: u32, flags: u32) -> u32;
        fn CM_Get_DevNode_Registry_PropertyW(dev: u32, prop: u32, kind: *mut u32, buffer: *mut c_void, len: *mut u32, flags: u32) -> u32;
        fn CM_Get_DevNode_PropertyW(dev: u32, key: *const PropKey, kind: *mut u32, buffer: *mut u8, len: *mut u32, flags: u32) -> u32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn text(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    fn id_of(dev: u32) -> Option<String> {
        let mut buf = [0u16; 400];
        // SAFETY: bufor z podaną długością.
        (unsafe { CM_Get_Device_IDW(dev, buf.as_mut_ptr(), buf.len() as u32, 0) } == CR_SUCCESS).then(|| text(&buf))
    }

    fn locate(id: &str) -> Option<u32> {
        let mut dev = 0;
        // SAFETY: identyfikator zakończony zerem.
        (unsafe { CM_Locate_DevNodeW(&mut dev, wide(id).as_ptr(), 0) } == CR_SUCCESS).then_some(dev)
    }

    fn parent(dev: u32) -> Option<u32> {
        let mut p = 0;
        // SAFETY: wskaźnik na zmienną lokalną.
        (unsafe { CM_Get_Parent(&mut p, dev, 0) } == CR_SUCCESS).then_some(p)
    }

    fn registry(dev: u32, prop: u32) -> String {
        let mut buf = [0u16; 260];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: bufor z podaną długością w bajtach.
        let ok = unsafe { CM_Get_DevNode_Registry_PropertyW(dev, prop, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len, 0) } == CR_SUCCESS;
        if ok { text(&buf) } else { String::new() }
    }

    fn bus_name(dev: u32) -> String {
        let mut buf = [0u16; 260];
        let (mut kind, mut len) = (0u32, (buf.len() * 2) as u32);
        // SAFETY: bufor z podaną długością w bajtach; wartość to tekst.
        let ok = unsafe { CM_Get_DevNode_PropertyW(dev, &BUS_NAME, &mut kind, buf.as_mut_ptr().cast(), &mut len, 0) } == CR_SUCCESS;
        if ok { text(&buf).trim().to_owned() } else { String::new() }
    }

    fn node(dev: u32, depth: u32) -> Node {
        let id = id_of(dev).unwrap_or_default();
        // Kontroler podaje tylko ogólną nazwę klasy - jego nazwa z rejestru mówi więcej.
        let own = if id.to_ascii_uppercase().starts_with(r"PCI\") { String::new() } else { bus_name(dev) };
        let name = Some(own).filter(|n| !n.is_empty()).or_else(|| crate::irq::device_friendly(&id)).unwrap_or_default();
        let mut n = Node { name, class: registry(dev, CM_DRP_CLASSGUID), service: registry(dev, CM_DRP_SERVICE), id, children: Vec::new() };
        if depth == 0 {
            return n;
        }
        let mut child = 0;
        // SAFETY: przejście po dzieciach węzła; wskaźniki na zmienne lokalne.
        let mut found = unsafe { CM_Get_Child(&mut child, dev, 0) } == CR_SUCCESS;
        while found && n.children.len() < 64 {
            n.children.push(node(child, depth - 1));
            let mut next = 0;
            // SAFETY: jak wyżej.
            found = unsafe { CM_Get_Sibling(&mut next, child, 0) } == CR_SUCCESS;
            child = next;
        }
        n
    }

    /// Obecne urządzenia danej klasy.
    fn class_ids(class: &str) -> Vec<String> {
        let filter = wide(class);
        let mut len = 0u32;
        // SAFETY: najpierw rozmiar, potem bufor tej wielkości.
        unsafe {
            if CM_Get_Device_ID_List_SizeW(&mut len, filter.as_ptr(), FILTER_PRESENT_CLASS) != CR_SUCCESS || len == 0 {
                return Vec::new();
            }
            let mut buf = vec![0u16; len as usize];
            if CM_Get_Device_ID_ListW(filter.as_ptr(), buf.as_mut_ptr(), len, FILTER_PRESENT_CLASS) != CR_SUCCESS {
                return Vec::new();
            }
            buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
        }
    }

    /// Najbliższy przodek na magistrali PCI (np. kontroler USB karty sieciowej na USB).
    pub fn pci_ancestor(id: &str) -> Option<String> {
        let mut dev = locate(id)?;
        for _ in 0..16 {
            dev = parent(dev)?;
            let id = id_of(dev)?;
            if id.to_ascii_uppercase().starts_with(r"PCI\") {
                return Some(id);
            }
        }
        None
    }

    /// Myszy na USB: od urządzenia myszy w górę do kontrolera, potem całe
    /// drzewo kontrolera. Myszy Bluetooth, PS/2 i wirtualne są pomijane.
    pub fn paths() -> Vec<UsbPath> {
        let controllers = class_ids(CLASS_USB).iter().filter(|id| id.to_ascii_uppercase().starts_with(r"PCI\")).count();
        let mut out: Vec<UsbPath> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for id in class_ids(CLASS_MOUSE) {
            let Some(mut dev) = locate(&id) else { continue };
            // Urządzenie USB myszy: węzeł tuż pod koncentratorem.
            let (mut below, mut usb, mut controller) = (id.clone(), None, None);
            for _ in 0..16 {
                let Some(p) = parent(dev) else { break };
                let Some(pid) = id_of(p) else { break };
                let hub = Node { id: pid.clone(), service: registry(p, CM_DRP_SERVICE), ..Node::default() }.hub();
                if hub && usb.is_none() {
                    usb = Some(below.clone());
                }
                if pid.to_ascii_uppercase().starts_with(r"PCI\") {
                    controller = Some(p);
                    break;
                }
                (below, dev) = (pid, p);
            }
            let (Some(usb), Some(controller)) = (usb, controller) else { continue };
            if seen.iter().any(|s| s.eq_ignore_ascii_case(&usb)) {
                continue;
            }
            seen.push(usb.clone());
            let tree = node(controller, 10);
            if let Some(mut p) = super::usb_path(&tree, &usb) {
                p.controllers = controllers;
                out.push(p);
            }
        }
        super::pick_mice(out)
    }
}

/// Myszy na USB i ich droga do kontrolera (odczyt drzewa urządzeń, kilka ms).
pub fn usb_paths() -> Vec<UsbPath> {
    #[cfg(windows)]
    return usb::paths();
    #[cfg(not(windows))]
    Vec::new()
}

/// Wynik drogi myszy na stronie testów.
pub(super) fn usb_ui(ui: &mut eframe::egui::Ui, paths: &[UsbPath]) {
    use crate::i18n::tr;
    use eframe::egui::RichText;
    if paths.is_empty() {
        return super::note(ui, tr("Nie znaleziono myszy na USB.", "No USB mouse found."));
    }
    let mut advice = false;
    for p in paths {
        let iso: Vec<&Peer> = p.peers.iter().filter(|x| x.kind != Kind::Other).collect();
        advice |= !p.hubs.is_empty() || !iso.is_empty();
        let way = match (p.hubs.is_empty(), p.monitor_hub) {
            (true, _) => tr("wpięta bezpośrednio w gniazdo komputera", "plugged directly into a computer port").to_owned(),
            (false, true) => crate::trf!("przez koncentrator USB, prawdopodobnie w monitorze ({})", "through a USB hub, probably in the monitor ({})", p.hubs.join(", ")),
            (false, false) => crate::trf!("przez koncentrator USB ({})", "through a USB hub ({})", p.hubs.join(", ")),
        };
        ui.label(
            RichText::new(crate::trf!("USB: {} - {}", "USB: {} - {}", p.mouse, way))
                .strong()
                .color(if p.hubs.is_empty() && iso.is_empty() { crate::theme::ok() } else { crate::theme::warn() }),
        );
        let mut names: Vec<String> = p
            .peers
            .iter()
            .map(|x| {
                let kind = match x.kind {
                    Kind::Camera => tr(" (kamera)", " (camera)"),
                    Kind::Audio => tr(" (dźwięk USB)", " (USB audio)"),
                    Kind::Vr => tr(" (gogle VR)", " (VR headset)"),
                    Kind::Other => "",
                };
                let hub = if x.same_hub { tr(", ten sam koncentrator", ", same hub") } else { "" };
                format!("{}{kind}{hub}", x.name)
            })
            .collect();
        names.sort_by_key(|n| !n.contains('('));
        if names.len() > 8 {
            let more = names.len() - 8;
            names.truncate(8);
            names.push(crate::trf!("i {more} innych", "and {more} more"));
        }
        let others = if names.is_empty() {
            tr("brak innych urządzeń", "no other devices").to_owned()
        } else {
            names.join(", ")
        };
        super::note(ui, &crate::trf!("Kontroler: {}. Na nim także: {}.", "Controller: {}. Also on it: {}.", p.controller, others));
    }
    if advice {
        let n = paths[0].controllers;
        let other = if n > 1 {
            crate::trf!(" Ten komputer ma {n} kontrolery USB - wybierz gniazdo, po którym wynik wyżej pokaże inny kontroler.", " This computer has {n} USB controllers - pick a port after which the result above shows a different controller.")
        } else {
            String::new()
        };
        super::note(
            ui,
            &crate::trf!(
                "Mysz najlepiej wpiąć bezpośrednio w gniazdo z tyłu komputera (na płycie głównej), bez koncentratora i bez gniazd monitora. Koncentrator dokłada własne kolejkowanie, a kamera, dźwięk USB i gogle VR rezerwują stały czas w każdej ramce magistrali, więc na wspólnym kontrolerze raporty myszy mogą przychodzić mniej równo. Nie każdy taki układ szkodzi: porównaj test powyżej przed przełożeniem myszy i po nim.{other}",
                "The mouse is best plugged directly into a port at the back of the computer (on the motherboard), without a hub and without the monitor's ports. A hub adds its own queuing, and a camera, USB audio and VR headsets reserve fixed time in every bus frame, so on a shared controller mouse reports may arrive less evenly. Not every such layout hurts: compare the test above before and after moving the mouse.{other}"
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moving(period: f64, n: usize, skip: impl Fn(usize) -> bool) -> Vec<Report> {
        (0..n).filter(|i| !skip(*i)).map(|i| Report { at: i as f64 * period, dx: 5, dy: -3 }).collect()
    }

    #[test]
    fn rates() {
        let o = analyse(&moving(1.0, 5000, |_| false)).unwrap();
        assert!((o.rate - 1000.0).abs() < 1.0 && o.nominal == 1000.0 && o.missed < 0.1);
        let o = analyse(&moving(8.0, 1000, |_| false)).unwrap();
        assert_eq!((o.nominal, o.p99_ms), (125.0, 8.0));
        // Co dziesiąty raport ginie.
        let o = analyse(&moving(1.0, 5000, |i| i % 10 == 9)).unwrap();
        assert_eq!(o.nominal, 1000.0);
        assert!((o.missed - 10.0).abs() < 0.5 && (o.max_ms - 2.0).abs() < 0.001, "{o:?}");
        // Odbiór parami nie zmienia tempa.
        let pairs: Vec<Report> = (0..4000).map(|i| Report { at: (i / 2 * 2) as f64 * 0.125, dx: 9, dy: 0 }).collect();
        assert_eq!(analyse(&pairs).unwrap().nominal, 8000.0);
    }

    #[test]
    fn slow_movement_is_not_counted() {
        // Wolny ruch po jednym kroku i przerwy ręki: za mało danych.
        let slow: Vec<Report> = (0..5000).map(|i| Report { at: i as f64 * 3.0, dx: 1, dy: 0 }).collect();
        assert_eq!(analyse(&slow), None);
        assert_eq!(analyse(&[]), None);
        // Przerwy po 100 ms nie obniżają wyniku.
        let mut r = moving(1.0, 1000, |_| false);
        r.extend(moving(1.0, 1000, |_| false).into_iter().map(|v| Report { at: v.at + 1100.0, ..v }));
        let o = analyse(&r).unwrap();
        assert!(o.missed < 0.1 && o.max_ms < 2.0);
    }

    fn n(id: &str, name: &str, class: &str, service: &str, children: Vec<Node>) -> Node {
        Node { id: id.into(), name: name.into(), class: class.into(), service: service.into(), children }
    }

    fn mouse(id: &str, name: &str) -> Node {
        let hid = n(&format!("HID\\{id}"), "", "{4d36e96f-e325-11ce-bfc1-08002be10318}", "mouhid", vec![]);
        n(id, name, "{36fc9e60-c465-11cf-8056-444553540000}", "usbccgp", vec![hid])
    }

    #[test]
    fn device_kinds() {
        assert_eq!(kind_of(CLASS_CAMERA, "Logitech BRIO"), Kind::Camera);
        assert_eq!(kind_of(&CLASS_IMAGE.to_uppercase(), "Webcam"), Kind::Camera);
        assert_eq!(kind_of(CLASS_MEDIA, "Speakers"), Kind::Audio);
        assert_eq!(kind_of("", "Meta Quest 3"), Kind::Vr);
        assert_eq!(kind_of(CLASS_MEDIA, "Rift S Audio"), Kind::Vr);
        assert_eq!(kind_of("{745a17a0-74d3-11d0-b6fe-00a0c90f57da}", "USB Receiver"), Kind::Other);
    }

    #[test]
    fn direct_port_with_camera_on_the_controller() {
        let cam = n("USB\\CAM", "BRIO", "", "usbccgp", vec![n("USB\\CAM&MI_00", "", CLASS_CAMERA, "usbvideo", vec![]), n("USB\\CAM&MI_02", "", CLASS_MEDIA, "usbaudio", vec![])]);
        // Słuchawki Bluetooth pod kartą Bluetooth to nie strumień USB.
        let bt = n("USB\\BT", "Intel Wireless Bluetooth", CLASS_BLUETOOTH, "BTHUSB", vec![n("BTHENUM\\HS", "Headset", CLASS_MEDIA, "", vec![])]);
        let root = n("USB\\ROOT_HUB30\\1", "", "", "USBHUB3", vec![mouse("USB\\M", "USB Receiver"), cam, n("USB\\KB", "Keyboard", "", "usbccgp", vec![]), bt]);
        let ctl = n("PCI\\XHCI", "Intel USB 3.20", "", "USBXHCI", vec![root]);
        let p = usb_path(&ctl, "USB\\M").unwrap();
        assert_eq!((p.mouse.as_str(), p.hubs.len(), p.monitor_hub, p.controller.as_str()), ("USB Receiver", 0, false, "Intel USB 3.20"));
        assert_eq!(p.peers.len(), 3);
        assert_eq!((p.peers[0].kind, p.peers[0].same_hub), (Kind::Camera, false));
        assert_eq!((p.peers[1].kind, p.peers[2].kind), (Kind::Other, Kind::Other));
        assert_eq!(usb_path(&ctl, "USB\\NONE"), None);
    }

    #[test]
    fn through_monitor_hub() {
        let hub = n(
            "USB\\VID_05E3&PID_0610\\1",
            "USB2.1 Hub",
            "",
            "USBHUB3",
            vec![mouse("USB\\M", "G Pro"), n("USB\\MON", "DELL Monitor Control", "", "HidUsb", vec![])],
        );
        let root = n("USB\\ROOT_HUB30\\1", "", "", "USBHUB3", vec![hub, n("USB\\VR", "Valve Index HMD", "", "usbccgp", vec![])]);
        let ctl = n("PCI\\XHCI", "AMD USB 3.10", "", "USBXHCI", vec![root]);
        let p = usb_path(&ctl, "usb\\m").unwrap();
        assert_eq!((p.hubs, p.monitor_hub), (vec!["USB2.1 Hub".to_owned()], true));
        let names: Vec<(&str, Kind, bool)> = p.peers.iter().map(|x| (x.name.as_str(), x.kind, x.same_hub)).collect();
        assert_eq!(names, vec![("DELL Monitor Control", Kind::Other, true), ("Valve Index HMD", Kind::Vr, false)]);
    }

    #[test]
    fn keyboards_are_skipped() {
        let p = |name: &str| UsbPath { mouse: name.into(), ..UsbPath::default() };
        let picked = pick_mice(vec![p("G915 TKL Wireless Keyboard"), p("USB Receiver")]);
        assert_eq!(picked, vec![p("USB Receiver")]);
        // Sama klawiatura zostaje - lepsze to niż nic.
        assert_eq!(pick_mice(vec![p("Klawiatura")]).len(), 1);
    }

    /// Droga myszy tego komputera: `cargo test usb_path_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn usb_path_live() {
        for p in usb_paths() {
            println!("{p:#?}");
        }
    }
}
