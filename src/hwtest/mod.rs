//! Strona TUNE > Testy sprzętu: mysz, internet pod obciążeniem, pamięć karty
//! i procesor rdzeń po rdzeniu. Same pomiary - niczego na stałe nie ustawiają
//! (szukanie offsetu pamięci zmienia go na czas testu i potem przywraca).

pub mod cores;
pub mod mouse;
pub mod net;
pub mod vram;
pub mod mem_scan;

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, RichText};

use crate::i18n::tr;
use crate::icons::Icon;
use crate::theme;

/// Test w osobnym wątku: postęp, wynik i przycisk przerwania.
struct Job<P, R> {
    shared: Arc<Mutex<(P, Option<Result<R, String>>)>>,
    stop: Arc<AtomicBool>,
    running: bool,
}

impl<P: Default + Clone + Send + 'static, R: Clone + Send + 'static> Job<P, R> {
    fn new() -> Self {
        Self { shared: Arc::default(), stop: Arc::default(), running: false }
    }

    fn start(&mut self, ctx: &egui::Context, work: impl FnOnce(&AtomicBool, &dyn Fn(P)) -> Result<R, String> + Send + 'static) {
        self.stop = Arc::default();
        self.shared = Arc::default();
        self.running = true;
        let (shared, stop, ctx) = (self.shared.clone(), self.stop.clone(), ctx.clone());
        crate::spawn("hw-test", move || {
            let progress = |p: P| {
                if let Ok(mut s) = shared.lock() {
                    s.0 = p;
                }
                ctx.request_repaint();
            };
            let result = work(&stop, &progress);
            if let Ok(mut s) = shared.lock() {
                s.1 = Some(result);
            }
            ctx.request_repaint();
        });
    }

    fn read(&mut self) -> (P, Option<Result<R, String>>) {
        let now = self.shared.lock().map(|s| s.clone()).unwrap_or_default();
        self.running &= now.1.is_none();
        now
    }

    /// Przyciski Start i Przerwij; prawda po kliknięciu Start.
    fn buttons(&mut self, ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
        let start = theme::primary_button(ui, Some(Icon::Play), label, enabled && !self.running).clicked();
        if self.running {
            if ui.button(tr("Przerwij", "Stop")).clicked() {
                self.stop.store(true, Relaxed);
            }
            ui.spinner();
        }
        start
    }
}

impl<P, R> Drop for Job<P, R> {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

pub struct HwTest {
    mouse: Job<(f32, usize), Option<mouse::Outcome>>,
    net: Job<u8, net::Outcome>,
    vram: Job<vram::Progress, vram::Progress>,
    mem_scan: Job<mem_scan::Progress, mem_scan::Progress>,
    cores: Job<Vec<cores::Core>, Vec<cores::Core>>,
    /// Droga myszy przez USB i karta sieciowa - odczyt raz, przy otwarciu strony.
    usb: Job<(), Vec<mouse::UsbPath>>,
    link: Job<(), net::Link>,
    checked: bool,
    vram_minutes: u32,
    core_secs: u32,
    /// Rdzeń, na którym urwał się poprzedni test.
    interrupted: Option<String>,
}

impl Default for HwTest {
    fn default() -> Self {
        Self {
            mouse: Job::new(),
            net: Job::new(),
            vram: Job::new(),
            mem_scan: Job::new(),
            cores: Job::new(),
            usb: Job::new(),
            link: Job::new(),
            checked: false,
            vram_minutes: 2,
            core_secs: 30,
            interrupted: cores::interrupted(),
        }
    }
}

const MOUSE_SECS: f32 = 10.0;

fn error(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(theme::warn()));
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(theme::muted())).wrap());
    ui.add_space(3.0);
}

impl HwTest {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        theme::info(
            ui,
            tr(
                "Pomiary sprzętu i łącza oraz odczyt drogi USB myszy i karty sieciowej. Niczego nie ustawiają ani nie zmieniają - mówią, czy sprzęt działa tak, jak powinien. Zamknij grę przed testem pamięci karty i procesora.",
                "Measurements of your hardware and connection, plus a reading of the mouse USB route and the network adapter. They set and change nothing - they tell whether the hardware works as it should. Close the game before the graphics memory and processor tests.",
            ),
        );
        if !self.checked {
            self.checked = true;
            self.usb.start(ui.ctx(), |_, _| Ok(mouse::usb_paths()));
            self.link.start(ui.ctx(), |_, _| net::link());
        }
        egui::ScrollArea::vertical().id_salt("hwtest").auto_shrink([false, false]).show(ui, |ui| {
            for part in [Self::mouse_ui, Self::link_ui, Self::net_ui, Self::vram_ui, Self::mem_scan_ui, Self::cores_ui] {
                theme::card(8, 14).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    part(self, ui);
                });
                ui.add_space(10.0);
            }
        });
    }

    fn mouse_ui(&mut self, ui: &mut egui::Ui) {
        theme::subheading(ui, Icon::Target, tr("Mysz: prawdziwa częstotliwość odczytu", "Mouse: the real polling rate"));
        note(
            ui,
            tr(
                "Kliknij Start i przez 10 sekund szybko kręć myszą kółka. Test liczy, co ile naprawdę przychodzą raporty myszy i ile ich brakuje. Mierzy dotarcie do Windows, nie opóźnienie w samej myszy.",
                "Click Start and move the mouse fast in circles for 10 seconds. The test counts how often mouse reports really arrive and how many are missing. It measures arrival in Windows, not the delay inside the mouse.",
            ),
        );
        let (progress, result) = self.mouse.read();
        ui.horizontal(|ui| {
            if self.mouse.buttons(ui, "Start", true) {
                self.mouse.start(ui.ctx(), |stop, progress| {
                    let reports = mouse::record(MOUSE_SECS, stop, |secs, n| progress((secs, n)))?;
                    Ok(mouse::analyse(&reports))
                });
            }
            if self.mouse.running {
                ui.label(crate::trf!("kręć myszą... {:.0} s, raportów: {}", "keep moving... {:.0} s, reports: {}", (MOUSE_SECS - progress.0).max(0.0), progress.1));
            }
        });
        match result {
            Some(Err(e)) => error(ui, &e),
            Some(Ok(None)) => error(ui, tr("Za mało szybkiego ruchu - spróbuj ponownie i kręć myszą szybciej.", "Not enough fast movement - try again and move the mouse faster.")),
            Some(Ok(Some(o))) => {
                let good = o.missed < 5.0;
                ui.label(
                    RichText::new(crate::trf!(
                        "{:.0} raportów na sekundę (ustawienie myszy: {:.0} Hz), brakuje {:.1} %",
                        "{:.0} reports per second (mouse setting: {:.0} Hz), {:.1} % missing",
                        o.rate,
                        o.nominal,
                        o.missed
                    ))
                    .strong()
                    .color(if good { theme::ok() } else { theme::warn() }),
                );
                note(
                    ui,
                    &crate::trf!(
                        "99 % odstępów do {:.2} ms, najdłuższy {:.1} ms, raportów w szybkim ruchu: {}.",
                        "99 % of gaps up to {:.2} ms, the longest {:.1} ms, reports in fast movement: {}.",
                        o.p99_ms,
                        o.max_ms,
                        o.reports
                    ),
                );
                if o.nominal < 500.0 {
                    note(
                        ui,
                        &crate::trf!(
                            "Ruch myszy dociera do gry nawet {:.0} ms później niż mógłby. Jeśli program myszy to umożliwia, ustaw 1000 Hz.",
                            "Mouse movement reaches the game up to {:.0} ms later than it could. If the mouse's software allows it, set 1000 Hz.",
                            1000.0 / o.nominal
                        ),
                    );
                }
                if !good {
                    note(
                        ui,
                        tr(
                            "Raporty giną. Sprawdź inne gniazdo USB (najlepiej z tyłu, bez rozdzielacza), odległość odbiornika od myszy i stan baterii, a przy 4000-8000 Hz także niższą częstotliwość. Powtórz test, żeby wykluczyć przypadek.",
                            "Reports are being lost. Try another USB port (best at the back, without a hub), the distance between receiver and mouse and the battery, and at 4000-8000 Hz also a lower rate. Repeat the test to rule out chance.",
                        ),
                    );
                }
            }
            None => {}
        }
        ui.add_space(6.0);
        match self.usb.read().1 {
            Some(Ok(paths)) => mouse::usb_ui(ui, &paths),
            Some(Err(e)) => error(ui, &e),
            None => {}
        }
    }

    fn link_ui(&mut self, ui: &mut egui::Ui) {
        theme::subheading(ui, Icon::Sync, tr("Karta sieciowa: łącze i rdzenie", "Network adapter: link and cores"));
        note(
            ui,
            tr(
                "Odczyt aktywnego połączenia: prędkość kabla albo pasmo i sygnał Wi-Fi oraz rdzenie procesora, które obsługują odbiór pakietów. Niczego nie zmienia.",
                "A reading of the active connection: the cable speed or the Wi-Fi band and signal, and the processor cores that handle incoming packets. It changes nothing.",
            ),
        );
        match self.link.read().1 {
            Some(Ok(l)) => net::link_ui(ui, &l),
            Some(Err(e)) => error(ui, &e),
            None => {
                ui.spinner();
            }
        }
        if !self.link.running && ui.small_button(tr("Sprawdź ponownie", "Check again")).clicked() {
            self.link.start(ui.ctx(), |_, _| net::link());
        }
    }

    fn net_ui(&mut self, ui: &mut egui::Ui) {
        theme::subheading(ui, Icon::Sync, tr("Internet pod obciążeniem", "Internet under load"));
        note(
            ui,
            &crate::trf!(
                "Sprawdza, ile rośnie opóźnienie, gdy ktoś w domu pobiera albo wysyła dane - wtedy gra online zaczyna skakać, choć zwykły ping wygląda dobrze. Trwa ok. 20 s. Łączy się z serwerami Cloudflare (speed.cloudflare.com i 1.1.1.1) i zużywa do {} MB w każdą stronę (na wolniejszym łączu mniej); nie uruchamiaj na łączu z limitem danych.",
                "Checks how much latency rises while someone at home downloads or uploads - that is when an online game starts to jump although the ordinary ping looks fine. Takes about 20 s. It connects to Cloudflare servers (speed.cloudflare.com and 1.1.1.1) and uses up to {} MB each way (less on a slower line); do not run it on a metered connection.",
                net::MAX_MB
            ),
        );
        let (phase, result) = self.net.read();
        ui.horizontal(|ui| {
            if self.net.buttons(ui, "Start", true) {
                self.net.start(ui.ctx(), |stop, progress| net::run(stop, progress));
            }
            if self.net.running {
                ui.label(match phase {
                    1 => tr("pobieranie...", "downloading..."),
                    2 => tr("wysyłanie...", "uploading..."),
                    _ => tr("spokojne łącze...", "idle connection..."),
                });
            }
        });
        let o = match result {
            Some(Ok(o)) => o,
            Some(Err(e)) => return error(ui, &crate::trf!("Test przerwany: {e}", "Test stopped: {e}")),
            None => return,
        };
        let Some(worst) = o.worst() else {
            return error(ui, tr("Za mało odpowiedzi z internetu, żeby policzyć wynik.", "Too few answers from the internet to calculate a result."));
        };
        let verdict = match worst {
            v if v < 5.0 => tr("bardzo dobrze - łącze nie kolejkuje", "very good - the connection does not queue"),
            v if v < 30.0 => tr("dobrze", "good"),
            v if v < 60.0 => tr("odczuwalne w szybkich grach", "noticeable in fast games"),
            _ => tr("źle - gra będzie skakać przy pobieraniu", "bad - games will jump while something downloads"),
        };
        ui.label(
            RichText::new(crate::trf!("Pod obciążeniem opóźnienie rośnie o {worst:.0} ms: {verdict}", "Under load latency rises by {worst:.0} ms: {verdict}"))
                .strong()
                .color(if worst < 30.0 { theme::ok() } else { theme::warn() }),
        );
        let ms = |v: Option<f32>| v.map_or("-".to_owned(), |v| format!("{v:.0} ms"));
        egui::Grid::new("net_result").striped(true).spacing([22.0, 4.0]).show(ui, |ui| {
            for t in ["", tr("Internet", "Internet"), tr("gorsze 5 %", "worst 5 %"), "Router", tr("gorsze 5 %", "worst 5 %"), tr("Bez odpowiedzi", "No answer")] {
                ui.label(RichText::new(t).size(12.0).color(theme::accent()));
            }
            ui.end_row();
            for (i, name) in [tr("Spokój", "Idle"), tr("Pobieranie", "Download"), tr("Wysyłanie", "Upload")].into_iter().enumerate() {
                ui.label(name);
                ui.label(ms(o.internet[i].median()));
                ui.label(ms(o.internet[i].p95()));
                ui.label(ms(o.router[i].median()));
                ui.label(ms(o.router[i].p95()));
                ui.label(crate::trf!("internet {:.0} %, router {:.0} %", "internet {:.0} %, router {:.0} %", o.internet[i].lost(), o.router[i].lost()));
                ui.end_row();
            }
        });
        let router_rise = (1..3).filter_map(|p| net::Outcome::rise(&o.router, p)).fold(0.0, f32::max);
        if worst >= 30.0 && router_rise >= worst * 0.5 {
            note(
                ui,
                tr(
                    "Opóźnienie rośnie już na drodze do routera: to Wi-Fi albo sam router, nie dostawca internetu. Najpierw spróbuj kabla.",
                    "Latency already rises on the way to the router: it is Wi-Fi or the router itself, not your internet provider. Try a cable first.",
                ),
            );
        } else if worst >= 30.0 {
            note(
                ui,
                tr(
                    "Router odpowiada szybko, a kolejka tworzy się na łączu za nim. Pomaga kontrola ruchu w routerze (SQM, Smart Queue albo QoS) ustawiona na ok. 90 % prędkości Twojego łącza.",
                    "The router answers quickly and the queue forms on the line behind it. Traffic control in the router (SQM, Smart Queue or QoS) set to about 90 % of your connection speed helps.",
                ),
            );
        }
        if o.router.iter().any(|p| p.0.len() >= 20 && (1.0..60.0).contains(&p.lost())) {
            note(
                ui,
                tr(
                    "Router chwilami w ogóle nie odpowiadał. Takie przerwy zrywają połączenie z serwerem gry: sprawdź kabel, gniazdo w routerze i sam router.",
                    "At times the router did not answer at all. Such gaps break the connection to a game server: check the cable, the router port and the router itself.",
                ),
            );
        }
    }

    fn vram_ui(&mut self, ui: &mut egui::Ui) {
        theme::subheading(ui, Icon::Gpu, tr("Pamięć karty graficznej: szukanie błędów", "Graphics card memory: error search"));
        note(
            ui,
            tr(
                "Zapełnia wolną pamięć karty wzorem, odczytuje ją i porównuje każdy bajt. Uruchom po podkręceniu pamięci: choć jeden błąd oznacza, że zegar jest za wysoki. Ekran może w tym czasie lekko zwalniać.",
                "Fills the free graphics memory with a pattern, reads it back and compares every byte. Run it after overclocking the memory: even one error means the clock is too high. The screen may slow down a little meanwhile.",
            ),
        );
        let (progress, result) = self.vram.read();
        ui.horizontal(|ui| {
            for m in [2u32, 6, 15] {
                ui.add_enabled_ui(!self.vram.running, |ui| ui.selectable_value(&mut self.vram_minutes, m, format!("{m} min")));
            }
            if self.vram.buttons(ui, "Start", true) {
                let limit = Duration::from_secs(self.vram_minutes as u64 * 60);
                self.vram.start(ui.ctx(), move |stop, progress| vram::run(limit, stop, false, |p| progress(p.clone())));
            }
        });
        let p = match result {
            Some(Ok(p)) => p,
            Some(Err(e)) => return error(ui, &e),
            None => progress,
        };
        if p.passes == 0 {
            return;
        }
        let gb = |b: u64| b as f64 / (1u64 << 30) as f64;
        if p.errors > 0 {
            error(
                ui,
                &crate::trf!(
                    "Znaleziono błędy: {} słów, zmienione bity {:#010x}. Zmniejsz zegar pamięci i powtórz test; jeśli błędy są też na ustawieniach fabrycznych, karta jest uszkodzona.",
                    "Errors found: {} words, changed bits {:#010x}. Lower the memory clock and repeat the test; if errors also appear at factory settings, the card is faulty.",
                    p.errors,
                    p.bits
                ),
            );
        } else {
            let text = if self.vram.running {
                tr("Na razie bez błędów", "No errors so far")
            } else {
                tr("Bez błędów", "No errors")
            };
            ui.label(RichText::new(text).strong().color(theme::ok()));
        }
        note(
            ui,
            &crate::trf!(
                "{}: sprawdzane {:.1} z {:.1} GB, obiegów: {}, czas {:.0} s, odczyt średnio {:.0} GB/s, najwolniej {:.0} GB/s.",
                "{}: testing {:.1} of {:.1} GB, passes: {}, time {:.0} s, reads {:.0} GB/s on average, {:.0} GB/s at the slowest.",
                p.card,
                gb(p.size),
                gb(p.total),
                p.passes,
                p.secs,
                p.speed,
                p.slowest
            ),
        );
        note(
            ui,
            tr(
                "Pamięci GDDR6X i GDDR7 same powtarzają nieudane odczyty, więc brak błędów nie wystarcza: porównaj średni odczyt przed podkręceniem i po nim. Jeśli przy wyższym zegarze nie rośnie albo spada, zegar jest za wysoki.",
                "GDDR6X and GDDR7 memory repeats failed reads by itself, so no errors is not enough: compare the average read speed before and after the overclock. If it does not rise, or falls, at a higher clock, the clock is too high.",
            ),
        );
    }

    /// Szukanie offsetu pamięci karty NVIDIA po przepustowości.
    fn mem_scan_ui(&mut self, ui: &mut egui::Ui) {
        if crate::shaders::vendor() != Some(crate::shaders::Vendor::Nvidia) {
            return;
        }
        theme::subheading(ui, Icon::Gpu, tr("Pamięć karty graficznej: najlepszy offset", "Graphics card memory: best offset"));
        note(
            ui,
            tr(
                "Sprawdza kolejne offsety pamięci (0, +500 ... +2000, dalej co 250 MHz do granicy sterownika). Przy każdym mierzy przepustowość kopiowania na karcie i przez 20 s szuka błędów. Pamięć GDDR7 przy zbyt wysokim zegarze nie psuje danych, tylko powtarza transfery i zwalnia - dlatego zaleca najniższy offset, przy którym przepustowość przestaje rosnąć, a nie najwyższy bez błędów. Trwa kilka minut; na końcu karta wraca do offsetu sprzed testu, a wynik ustawiasz w Overclock > Zegary i zapisujesz w profilu.",
                "Tries memory offsets one by one (0, +500 ... +2000, then every 250 MHz up to the driver limit). At each it measures the copy bandwidth on the card and searches for errors for 20 s. GDDR7 memory clocked too high does not corrupt data, it repeats transfers and slows down - so it recommends the lowest offset where the bandwidth stops rising, not the highest one without errors. Takes a few minutes; at the end the card returns to the offset from before the test, and you set the result in Overclock > Clocks and save it to a profile.",
            ),
        );
        let (progress, result) = self.mem_scan.read();
        ui.horizontal(|ui| {
            if self.mem_scan.buttons(ui, tr("Szukaj offsetu", "Find the offset"), !self.vram.running) {
                self.mem_scan.start(ui.ctx(), |stop, progress| mem_scan::run(Duration::from_secs(20), stop, |p| progress(p.clone())));
            }
        });
        let p = match result {
            Some(Ok(p)) => p,
            Some(Err(e)) => return error(ui, &e),
            None => progress,
        };
        if p.steps.is_empty() && p.testing.is_none() {
            return;
        }
        let best = p.steps.iter().map(|s| s.bandwidth).fold(0.0f32, f32::max);
        egui::Grid::new("mem_scan_steps").striped(true).num_columns(3).spacing([24.0, 4.0]).show(ui, |ui| {
            for h in [tr("Offset", "Offset"), tr("Przepustowość", "Bandwidth"), tr("Błędy", "Errors")] {
                ui.label(RichText::new(h).color(theme::muted()));
            }
            ui.end_row();
            for s in &p.steps {
                let mark = if p.recommended == Some(s.offset_mhz) { " ✓" } else { "" };
                ui.label(RichText::new(format!("{:+} MHz{mark}", s.offset_mhz)).strong());
                match &s.failed {
                    Some(e) => {
                        ui.label(RichText::new(tr("awaria", "failed")).color(theme::hot())).on_hover_text(e);
                        ui.label("-");
                    }
                    None => {
                        let color = if s.bandwidth >= best * 0.995 { theme::ok() } else { theme::text() };
                        ui.label(RichText::new(format!("{:.0} GB/s", s.bandwidth)).color(color));
                        let errors = if s.errors == 0 { RichText::new("0").color(theme::ok()) } else { RichText::new(s.errors.to_string()).color(theme::hot()) };
                        ui.label(errors);
                    }
                }
                ui.end_row();
            }
            if let Some(o) = p.testing {
                ui.label(format!("{o:+} MHz"));
                ui.label(RichText::new(tr("sprawdzanie...", "testing...")).color(theme::muted()));
                ui.label("");
                ui.end_row();
            }
        });
        if !self.mem_scan.running {
            match p.recommended {
                Some(r) => ui.label(
                    RichText::new(crate::trf!(
                        "Zalecany offset pamięci: {r:+} MHz (najniższy z przepustowością w granicach 0,5 % najlepszej, bez błędów). Przywrócono offset sprzed testu: {:+} MHz.",
                        "Recommended memory offset: {r:+} MHz (the lowest with bandwidth within 0.5 % of the best, no errors). The offset from before the test was restored: {:+} MHz.",
                        p.original
                    ))
                    .strong()
                    .color(theme::ok()),
                ),
                None => ui.label(RichText::new(tr("Brak zalecenia - żaden krok nie przeszedł bez błędów.", "No recommendation - no step passed without errors.")).color(theme::warn())),
            };
        }
    }

    fn cores_ui(&mut self, ui: &mut egui::Ui) {
        theme::subheading(ui, Icon::Cpu, tr("Procesor rdzeń po rdzeniu", "Processor core by core"));
        note(
            ui,
            tr(
                "Obciąża po kolei tylko jeden rdzeń, wtedy osiąga on najwyższy zegar - i właśnie wtedy wychodzi na jaw za niskie napięcie (Curve Optimizer, undervolt), którego testy wszystkich rdzeni nie widzą. Każdy wynik jest porównywany z wzorcem. Przy niestabilnym procesorze komputer może się zawiesić albo zrestartować: zapisz wcześniej pracę.",
                "Loads only one core at a time, when it reaches its highest clock - which is exactly when a voltage set too low (Curve Optimizer, undervolt) shows up, and all-core tests miss it. Every result is compared with a reference. With an unstable processor the computer may freeze or restart: save your work first.",
            ),
        );
        if let Some(name) = self.interrupted.clone() {
            ui.horizontal_wrapped(|ui| {
                error(
                    ui,
                    &crate::trf!(
                        "Poprzedni test urwał się na rdzeniu {name}. Jeśli komputer się wtedy zawiesił albo zrestartował, ten rdzeń ma za niskie napięcie.",
                        "The previous test broke off at core {name}. If the computer froze or restarted then, this core's voltage is too low."
                    ),
                );
                if ui.small_button("OK").clicked() {
                    cores::forget();
                    self.interrupted = None;
                }
            });
        }
        let (progress, result) = self.cores.read();
        ui.horizontal(|ui| {
            for s in [10u32, 30, 120] {
                ui.add_enabled_ui(!self.cores.running, |ui| ui.selectable_value(&mut self.core_secs, s, crate::trf!("{s} s na rdzeń", "{s} s per core")));
            }
            if self.cores.buttons(ui, "Start", true) {
                self.interrupted = None;
                let each = Duration::from_secs(self.core_secs as u64);
                self.cores.start(ui.ctx(), move |stop, progress| cores::run(each, stop, |c| progress(c.to_vec())));
            }
        });
        let finished = result.is_some();
        let list = match result {
            Some(Ok(c)) => c,
            Some(Err(e)) => return error(ui, &e),
            None => progress,
        };
        if list.is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for c in &list {
                let (mark, color) = match c.state {
                    cores::State::Waiting => ("·", theme::muted()),
                    cores::State::Running => ("…", theme::accent()),
                    cores::State::Ok => ("OK", theme::ok()),
                    cores::State::Wrong(_) | cores::State::Whea => (tr("BŁĄD", "ERROR"), theme::warn()),
                };
                ui.label(RichText::new(format!("{} {mark}", c.name)).color(color).strong()).on_hover_text(crate::trf!("sprawdzeń: {}", "checks: {}", c.checks));
                ui.add_space(6.0);
            }
        });
        for c in &list {
            match c.state {
                cores::State::Wrong(kind) => error(
                    ui,
                    &crate::trf!(
                        "Rdzeń {}: zły wynik ({}). Podnieś mu napięcie (mniej ujemny Curve Optimizer albo mniejszy undervolt).",
                        "Core {}: wrong result ({}). Raise its voltage (a less negative Curve Optimizer or a smaller undervolt).",
                        c.name,
                        cores::kind_name(kind)
                    ),
                ),
                cores::State::Whea => error(
                    ui,
                    &crate::trf!("Rdzeń {}: Windows zapisał w trakcie testu błąd sprzętowy tego rdzenia (WHEA). Podnieś mu napięcie.", "Core {}: Windows logged a hardware error of this core (WHEA) during the test. Raise its voltage.", c.name),
                ),
                _ => {}
            }
        }
        if finished && list.iter().all(|c| c.state == cores::State::Ok) {
            ui.label(RichText::new(tr("Wszystkie rdzenie liczyły poprawnie.", "All cores calculated correctly.")).strong().color(theme::ok()));
            note(
                ui,
                tr(
                    "Błąd jest dowodem, a brak błędu tylko dobrym znakiem. Przed uznaniem undervoltu za stabilny zrób test po 120 s na rdzeń.",
                    "An error is proof, while no error is only a good sign. Run 120 s per core before you call an undervolt stable.",
                ),
            );
        }
    }
}
