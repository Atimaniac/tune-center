//! Strona Stutter w zakładce TUNE: pomiar czasu DPC i ISR sterowników.

use eframe::egui::{self, RichText};

use crate::dpc::{Dpc, Report, Verdict};
use crate::i18n::tr;
use crate::icons::Icon;
use crate::theme;

/// Kolor czasu procedury: do 0,5 ms dobrze, do 1 ms uwaga, powyżej źle.
fn time_color(us: f64) -> egui::Color32 {
    if us >= 1000.0 {
        theme::hot()
    } else if us >= 500.0 {
        theme::warn()
    } else {
        theme::ok()
    }
}

fn us(v: f64) -> String {
    if v >= 1000.0 {
        format!("{:.2} ms", v / 1000.0)
    } else {
        format!("{v:.0} µs")
    }
}

/// Kafelek z jedną liczbą i opisem; `previous` - wartość z poprzedniego pomiaru.
fn tile(ui: &mut egui::Ui, title: &str, value: String, color: egui::Color32, previous: Option<String>, hover: &str) {
    theme::card(8, 10)
        .show(ui, |ui| {
            // Kafelki stoją w wierszu, więc ich treść wymaga własnej kolumny.
            ui.vertical(|ui| {
                ui.set_min_width(170.0);
                ui.label(RichText::new(title).size(12.0).color(theme::muted()));
                ui.label(RichText::new(value).size(22.0).strong().color(color));
                let prev = previous.map(|p| crate::trf!("poprzednio: {p}", "before: {p}")).unwrap_or_default();
                ui.label(RichText::new(prev).size(11.5).color(theme::muted()));
            });
        })
        .response
        .on_hover_text(hover);
}

fn summary(ui: &mut egui::Ui, r: &Report, prev: Option<&Report>) {
    let (text, color) = match r.verdict() {
        Verdict::Good => (
            tr(
                "Dobrze: żadna procedura nie blokowała procesora dłużej niż 0,5 ms.",
                "Good: no routine held a processor for longer than 0.5 ms.",
            ),
            theme::ok(),
        ),
        Verdict::Fair => (
            tr(
                "Uwaga: są pojedyncze procedury ponad 0,5 ms albo wolne wybudzenia - możliwe sporadyczne przycięcia dźwięku lub obrazu.",
                "Caution: single routines over 0.5 ms or slow wake-ups - occasional audio or frame hitches are possible.",
            ),
            theme::warn(),
        ),
        Verdict::Bad if !r.repeated_1ms() => (
            tr(
                "Źle: wątki o najwyższym priorytecie regularnie czekają na procesor ponad 2 ms.",
                "Bad: top-priority threads regularly wait over 2 ms for a processor.",
            ),
            theme::hot(),
        ),
        Verdict::Bad => (
            tr(
                "Źle: procedury co chwilę trwają ponad 1 ms - sterownik z góry tabeli powoduje przycięcia.",
                "Bad: routines repeatedly take over 1 ms - the driver at the top of the table causes stutter.",
            ),
            theme::hot(),
        ),
    };
    ui.label(RichText::new(text).strong().color(color));
    if r.lost > 0 {
        ui.label(
            RichText::new(crate::trf!(
                "Windows nie zdążył zapisać części danych (zgubione: {}), więc wynik może być zaniżony. Zmierz ponownie, najlepiej przy mniejszym obciążeniu procesora.",
                "Windows did not manage to record part of the data (lost: {}), so the result may read too low. Measure again, preferably with a lower processor load.",
                r.lost
            ))
            .color(theme::warn()),
        );
    }
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        tile(
            ui,
            tr("Najdłuższe DPC", "Longest DPC"),
            us(r.dpc_max_us),
            time_color(r.dpc_max_us),
            prev.map(|p| us(p.dpc_max_us)),
            tr(
                "Najdłuższa pojedyncza procedura DPC. W tym czasie rdzeń nie obsługuje dźwięku ani gry.",
                "The longest single DPC routine. During it the core serves neither audio nor the game.",
            ),
        );
        tile(
            ui,
            tr("Najdłuższe ISR", "Longest ISR"),
            us(r.isr_max_us),
            time_color(r.isr_max_us),
            prev.map(|p| us(p.isr_max_us)),
            tr("Najdłuższa obsługa przerwania sprzętowego.", "The longest hardware interrupt handler."),
        );
        tile(
            ui,
            tr("Opóźnienie wybudzenia (99%)", "Wake-up latency (99%)"),
            us(r.wake.percentile(0.99)),
            time_color(r.wake.percentile(0.99) / 2.0),
            prev.map(|p| us(p.wake.percentile(0.99))),
            &crate::trf!(
                "Czas od sygnału do uruchomienia wątku o najwyższym priorytecie: 99 % wybudzeń jest nie wolniejszych (średnio {}, 99,9 %: {}, najdłużej {}). Przybliżenie wskaźnika \"interrupt to process latency\" z LatencyMon.",
                "The time from a signal to a top-priority thread running: 99 % of wake-ups are no slower (average {}, 99.9 %: {}, longest {}). An approximation of LatencyMon's \"interrupt to process latency\".",
                us(r.wake.avg_us()),
                us(r.wake.percentile(0.999)),
                us(r.wake.max_us)
            ),
        );
        tile(
            ui,
            tr("Twarde błędy stron", "Hard page faults"),
            r.hard_faults.to_string(),
            theme::text(),
            prev.map(|p| p.hard_faults.to_string()),
            tr(
                "Odczyty z dysku brakujących stron pamięci w całym systemie. Dużo w trakcie gry oznacza brak pamięci RAM.",
                "Disk reads of missing memory pages across the system. Many during a game means too little RAM.",
            ),
        );
        tile(
            ui,
            tr("Czas w DPC i ISR", "Time in DPC and ISR"),
            format!("{:.2} %", r.busy_pct),
            theme::text(),
            prev.map(|p| format!("{:.2} %", p.busy_pct)),
            &crate::trf!(
                "Udział czasu wszystkich rdzeni spędzony w DPC i ISR. Procedur ponad 1 ms: {}.",
                "Share of all cores' time spent in DPC and ISR. Routines over 1 ms: {}.",
                r.over_1ms
            ),
        );
    });
    // Czas DPC/ISR na rdzeniach (przed i po zmianie przypisania przerwań).
    if !r.per_cpu.is_empty() {
        let now = crate::dpc::per_cpu_text(&r.per_cpu, 4);
        let line = match prev.filter(|p| !p.per_cpu.is_empty()) {
            Some(p) => crate::trf!(
                "Najbardziej zajęte rdzenie: {now}  (poprzednio: {})",
                "Busiest cores: {now}  (previously: {})",
                crate::dpc::per_cpu_text(&p.per_cpu, 4)
            ),
            None => crate::trf!("Najbardziej zajęte rdzenie: {now}", "Busiest cores: {now}"),
        };
        ui.label(RichText::new(line).size(12.5).color(theme::muted())).on_hover_text(tr(
            "Udział czasu każdego rdzenia spędzony w DPC i ISR (procedury sterowników). Po zmianie przypisania przerwań (karta graficzna, dźwięk, sieć na różne rdzenie) zmierz ponownie - „poprzednio” pokazuje wynik sprzed zmiany. Microsoft zaleca domyślne przypisanie, jeśli nie ma zmierzonej korzyści.",
            "The share of each core's time spent in DPC and ISR (driver routines). After changing the interrupt assignment (graphics, audio, network on different cores) measure again - \"previously\" shows the result from before the change. Microsoft recommends the default assignment unless there is a measured benefit.",
        ));
    }
}

fn table(ui: &mut egui::Ui, r: &Report) {
    egui::ScrollArea::vertical().id_salt("dpc_scroll").auto_shrink([false, false]).show(ui, |ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        egui::Grid::new("dpc_drivers").striped(true).num_columns(12).spacing([22.0, 6.0]).show(ui, |ui| {
            for title in [
                tr("Sterownik", "Driver"),
                tr("DPC najdłuższe", "DPC longest"),
                tr("DPC 99%", "DPC 99%"),
                tr("DPC średnie", "DPC average"),
                tr("DPC liczba", "DPC count"),
                tr("ISR najdłuższe", "ISR longest"),
                tr("ISR liczba", "ISR count"),
                tr("Łącznie", "Total"),
            ] {
                ui.label(RichText::new(title).strong().color(theme::accent()));
            }
            for title in ["≥ 0.1 ms", "≥ 0.5 ms", "≥ 1 ms", "≥ 2 ms"] {
                ui.label(RichText::new(title).strong().color(theme::accent())).on_hover_text(tr(
                    "Ile razy DPC i ISR tego sterownika trwały co najmniej tyle. Jeden taki przypadek to zwykle jednorazowy skok, setki oznaczają stały problem ze sterownikiem. Trzaski dźwięku i przycięcia zaczynają się zwykle od 1-2 ms.",
                    "How many times this driver's DPCs and ISRs took at least this long. A single case is usually a one-off spike, hundreds mean a constant problem with the driver. Audio crackle and stutter usually start at 1-2 ms.",
                ));
            }
            ui.end_row();
            for row in r.rows.iter().take(40) {
                ui.label(RichText::new(&row.driver).strong());
                let cell = |ui: &mut egui::Ui, count: u64, value: f64, colored: bool| {
                    if count == 0 {
                        ui.label(RichText::new("-").color(theme::muted()));
                    } else if colored {
                        ui.label(RichText::new(us(value)).color(time_color(value)));
                    } else {
                        ui.label(us(value));
                    }
                };
                cell(ui, row.dpc.count, row.dpc.max_us, true);
                cell(ui, row.dpc.count, row.dpc.percentile(0.99), true);
                cell(ui, row.dpc.count, row.dpc.avg_us(), false);
                ui.label(row.dpc.count.to_string());
                cell(ui, row.isr.count, row.isr.max_us, true);
                ui.label(row.isr.count.to_string());
                ui.label(format!("{:.1} ms", (row.dpc.total_us + row.isr.total_us) / 1000.0));
                for (n, limit) in row.slow().into_iter().zip(crate::dpc::SLOW_US) {
                    let color = if n == 0 { theme::muted() } else { time_color(limit) };
                    ui.label(RichText::new(n.to_string()).color(color));
                }
                ui.end_row();
            }
        });
    });
}

impl Dpc {
    /// Karta z rdzeniami obsługującymi kartę graficzną i dźwięk oraz
    /// przeniesieniem dźwięku na inny rdzeń. `backups` - kopie stanu sprzed
    /// zmian (z ustawień programu); zwraca `true`, gdy lista się zmieniła.
    fn irq_card(&mut self, ui: &mut egui::Ui, elevated: bool, backups: &mut Vec<crate::irq::Backup>) -> bool {
        use crate::irq::{core_kind, core_label, gpu_core, pick_target, shared, Role};
        // Rodzaj rdzenia (P / E) w procesorze hybrydowym.
        let classes = crate::irq::classes();
        let ctx = ui.ctx().clone();
        self.irq.ensure_scanned(elevated, move || ctx.request_repaint());
        let measured = self.irq.measured();
        // Karta, której dotyczy pomiar (w komputerze z dwiema kartami - ta,
        // której sterownik zmierzono), i jej rdzeń.
        let gpu_dev = self.irq.measured_gpu().cloned();
        let gpu = match &gpu_dev {
            Some(d) => measured.or(d.core()),
            None => gpu_core(&self.irq.devices, None),
        };
        let busy = self.irq.busy();
        let mut changed = false;
        let mut rescan = false;
        // Urządzenie do przypięcia, rdzeń i rodzaj.
        let mut pin: Option<(String, u16, Role)> = None;
        let mut undo = false;

        theme::card(8, 10).show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(tr("Rdzenie przerwań: karta graficzna, dźwięk, USB i sieć", "Interrupt cores: graphics card, audio, USB and network")).strong())
                    .on_hover_text(tr(
                        "Sterownik karty graficznej potrafi zająć rdzeń procesora na ułamek milisekundy. Jeśli ten sam rdzeń obsługuje przerwania dźwięku (kontroler HD Audio albo kontroler USB, do którego podłączony jest DAC), dźwięk czeka w kolejce i słychać trzaski. Tak samo czekają pakiety karty sieciowej oraz ruchy myszy i klawisze. Na różnych rdzeniach sobie nie przeszkadzają.",
                        "The graphics driver can hold a processor core for a fraction of a millisecond. If the same core serves audio interrupts (the HD Audio controller or the USB controller your DAC is plugged into), audio waits in the queue and crackles. Network packets, mouse moves and key presses wait the same way. On different cores they do not disturb each other.",
                    ));
                if self.irq.devices.is_empty() {
                    ui.label(RichText::new(tr("Nie znaleziono urządzeń.", "No devices found.")).color(theme::muted()));
                    return;
                }
                ui.add_space(4.0);
                egui::Grid::new("irq_devices").num_columns(3).spacing([22.0, 5.0]).show(ui, |ui| {
                    for d in &self.irq.devices {
                        let kind = match d.role {
                            Role::Gpu => tr("Karta graficzna", "Graphics card"),
                            Role::Audio if d.input => tr("Dźwięk, mysz i klawiatura", "Audio, mouse and keyboard"),
                            Role::Audio => tr("Dźwięk", "Audio"),
                            Role::Usb => tr("Mysz i klawiatura", "Mouse and keyboard"),
                            Role::Net => tr("Sieć", "Network"),
                        };
                        ui.label(RichText::new(kind).color(theme::accent()));
                        let via = if d.role == Role::Audio && d.controller != d.name {
                            crate::trf!("{} (przez: {})", "{} (through: {})", d.name, d.controller)
                        } else {
                            d.name.clone()
                        };
                        ui.label(via);
                        // Rdzeń: zmierzony (karta), przypięty albo z przydziału Windows.
                        let label = |c: u16| core_label(classes, c);
                        // Pomiar dotyczy tylko karty, której sterownik zmierzono.
                        let own = gpu_dev.as_ref().is_some_and(|g| g.instance == d.instance);
                        let (text, hover) = match (d.role, measured.filter(|_| own), d.pinned, d.core()) {
                            (Role::Gpu, Some(m), ..) => (
                                crate::trf!("rdzeń {}, zmierzony", "core {}, measured", label(m)),
                                tr("Rdzeń, na którym przez 2 s wykonywały się DPC sterownika karty.", "The core on which the driver's DPCs ran during a 2 s trace.").to_owned(),
                            ),
                            (_, _, Some(p), _) => (
                                crate::trf!("rdzeń {}, przypięty", "core {}, pinned", label(p)),
                                tr("Rdzeń ustawiony wpisem w rejestrze urządzenia.", "The core set by an entry in the device's registry key.").to_owned(),
                            ),
                            (_, _, None, Some(c)) if d.exact() => (
                                crate::trf!("rdzeń {}", "core {}", label(c)),
                                tr("Rdzeń przydzielony przez Windows.", "The core assigned by Windows.").to_owned(),
                            ),
                            (_, _, None, Some(c)) => (
                                crate::trf!("rdzeń {}, prawdopodobnie", "core {}, probably", label(c)),
                                crate::trf!(
                                    "Windows przydzielił zbiór rdzeni {:?} i zwykle używa pierwszego. Pewny wynik daje pomiar (wymaga administratora).",
                                    "Windows assigned the core set {:?} and usually uses the first one. A measurement gives a sure result (needs administrator rights).",
                                    d.cores
                                ),
                            ),
                            _ => (tr("nieznany", "unknown").to_owned(), String::new()),
                        };
                        let hover = format!(
                            "{hover} {}",
                            tr(
                                "P = rdzeń wydajny, E = rdzeń energooszczędny (tylko w procesorach hybrydowych).",
                                "P = performance core, E = efficient core (hybrid processors only).",
                            )
                        );
                        ui.label(RichText::new(text).strong()).on_hover_text(hover.trim().to_owned());
                        ui.end_row();
                    }
                });
                ui.add_space(4.0);

                // Karta graficzna na rdzeniu E: wolniejsze DPC - propozycja przeniesienia na P.
                if let (Some(g), Some(d)) = (gpu, gpu_dev.as_ref()) {
                    if core_kind(classes, g) == Some('E') {
                        ui.label(
                            RichText::new(crate::trf!(
                                "Karta graficzna jest obsługiwana przez rdzeń energooszczędny ({}). Na rdzeniu P jej sterownik działa szybciej.",
                                "The graphics card is served by an efficient core ({}). Its driver runs faster on a P core.",
                                core_label(classes, g)
                            ))
                            .color(theme::warn()),
                        );
                        let used: Vec<u16> = self.irq.devices.iter().filter(|x| x.role != Role::Gpu).filter_map(|x| x.core()).collect();
                        if let Some(target) = pick_target(None, &used, classes) {
                            let label = crate::trf!(
                                "Przenieś kartę graficzną na rdzeń {}",
                                "Move the graphics card to core {}",
                                core_label(classes, target)
                            );
                            if theme::primary_button(ui, Some(Icon::Swap), &label, elevated && !busy)
                                .on_hover_text(tr(
                                    "Zapisuje przypisanie w rejestrze i restartuje kartę graficzną: ekran zgaśnie na kilka sekund, a otwarte gry i programy korzystające z karty mogą się zamknąć. Poprzedni stan jest zapamiętany - przycisk Cofnij go przywraca. Wymaga administratora.",
                                    "Writes the assignment to the registry and restarts the graphics card: the screen goes black for a few seconds, and open games and programs using the card may close. The previous state is remembered - the Undo button restores it. Needs administrator rights.",
                                ))
                                .clicked()
                            {
                                pin = Some((d.instance.clone(), target, Role::Gpu));
                            }
                        }
                    } else if core_kind(classes, g) == Some('P') {
                        ui.label(
                            RichText::new(crate::trf!(
                                "Karta graficzna jest obsługiwana przez rdzeń wydajny ({}).",
                                "The graphics card is served by a performance core ({}).",
                                core_label(classes, g)
                            ))
                            .color(theme::ok()),
                        );
                    }
                }

                let audio = self.irq.devices.iter().filter(|d| d.role == Role::Audio).count();
                let clash = shared(&self.irq.devices, gpu);
                if audio == 0 {
                    ui.label(RichText::new(tr("Nie znaleziono włączonego urządzenia dźwiękowego.", "No enabled audio device found.")).color(theme::muted()));
                }
                let mut used: Vec<u16> = self.irq.devices.iter().filter_map(|d| d.pinned).collect();
                for d in &clash {
                    let core = gpu.unwrap_or(0);
                    let text = match d.role {
                        Role::Net => crate::trf!("Sieć ({}) dzieli rdzeń {core} z kartą graficzną.", "The network ({}) shares core {core} with the graphics card.", d.name),
                        Role::Usb => crate::trf!("Mysz i klawiatura ({}) dzielą rdzeń {core} z kartą graficzną.", "The mouse and keyboard ({}) share core {core} with the graphics card.", d.name),
                        _ => crate::trf!("Dźwięk ({}) dzieli rdzeń {core} z kartą graficzną.", "Audio ({}) shares core {core} with the graphics card.", d.name),
                    };
                    // Bez przypięcia Windows podaje tylko zbiór dozwolonych rdzeni.
                    let text = if d.exact() { text } else { format!("{text} {}", tr("To przypuszczenie: Windows podaje tylko zbiór dozwolonych rdzeni.", "This is a guess: Windows only gives the set of allowed cores.")) };
                    ui.label(RichText::new(text).color(theme::warn()));
                    let Some(target) = pick_target(gpu, &used, classes) else { continue };
                    used.push(target);
                    let to = core_label(classes, target);
                    let (label, hover) = match d.role {
                        Role::Net => (
                            crate::trf!("Przenieś sieć na rdzeń {to}", "Move the network to core {to}"),
                            tr(
                                "Zapisuje przypisanie w rejestrze karty sieciowej i restartuje ją: połączenie zniknie na kilka sekund, więc nie rób tego w trakcie gry online ani pobierania. Pakiety przestają czekać na sterownik karty graficznej (do ułamka milisekundy); średni ping zwykle się nie zmienia. Poprzedni stan jest zapamiętany - przycisk Cofnij go przywraca. Wymaga administratora.",
                                "Writes the assignment to the network card's registry key and restarts it: the connection drops for a few seconds, so do not do it during an online game or a download. Packets stop waiting for the graphics driver (up to a fraction of a millisecond); the average ping usually stays the same. The previous state is remembered - the Undo button restores it. Needs administrator rights.",
                            ),
                        ),
                        role => (
                            if role == Role::Usb {
                                crate::trf!("Przenieś mysz i klawiaturę na rdzeń {to}", "Move the mouse and keyboard to core {to}")
                            } else {
                                crate::trf!("Przenieś dźwięk na rdzeń {to}", "Move audio to core {to}")
                            },
                            tr(
                                "Zapisuje przypisanie w rejestrze urządzenia i restartuje kontroler. Jeśli to kontroler USB, podłączone do niego urządzenia (także mysz i klawiatura) rozłączą się na kilka sekund, a gdy Windows nie pozwoli go zrestartować, zmiana zadziała po restarcie komputera. Poprzedni stan jest zapamiętany - przycisk Cofnij go przywraca. Wymaga administratora.",
                                "Writes the assignment to the device's registry key and restarts the controller. If it is a USB controller, devices plugged into it (mouse and keyboard included) disconnect for a few seconds, and when Windows does not allow restarting it, the change takes effect after restarting the computer. The previous state is remembered - the Undo button restores it. Needs administrator rights.",
                            ),
                        ),
                    };
                    if theme::primary_button(ui, Some(Icon::Swap), &label, elevated && !busy).on_hover_text(hover).clicked() {
                        pin = Some((d.instance.clone(), target, d.role));
                    }
                }
                if clash.is_empty() && self.irq.devices.iter().any(|d| d.role != Role::Gpu) {
                    let text = if self.irq.devices.iter().all(|d| d.rss || d.exact() || (d.role == Role::Gpu && measured.is_some())) {
                        tr("Karta graficzna nie dzieli rdzenia z żadnym z tych urządzeń.", "The graphics card shares its core with none of these devices.")
                    } else {
                        tr(
                            "Karta graficzna prawdopodobnie nie dzieli rdzenia z żadnym z tych urządzeń (Windows podaje tylko zbiór dozwolonych rdzeni).",
                            "The graphics card probably shares its core with none of these devices (Windows only gives the set of allowed cores).",
                        )
                    };
                    ui.label(RichText::new(text).color(theme::ok()));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy, egui::Button::new(tr("Sprawdź ponownie", "Check again"))).clicked() {
                        rescan = true;
                    }
                    if busy {
                        ui.spinner();
                        ui.label(RichText::new(tr("Restart urządzenia...", "Restarting the device...")).size(12.5).color(theme::muted()));
                    }
                    if !backups.is_empty()
                        && ui
                            .add_enabled(elevated && !busy, egui::Button::new(tr("Cofnij przypisania rdzeni", "Undo the core assignments")))
                            .on_hover_text(tr(
                                "Przywraca stan sprzed przeniesień i restartuje zmienione urządzenia (przy karcie graficznej ekran zgaśnie na kilka sekund).",
                                "Restores the state before the moves and restarts the changed devices (with the graphics card the screen goes black for a few seconds).",
                            ))
                            .clicked()
                    {
                        undo = true;
                    }
                    if let Some((msg, error)) = &self.irq.message {
                        ui.label(RichText::new(msg).size(12.5).color(if *error { theme::warn() } else { theme::ok() }));
                    }
                });
            });
        });

        // Wynik operacji z wątku w tle: kopie stanu i komunikat.
        if let Some(outcome) = self.irq.take_outcome() {
            if let Some(b) = outcome.add {
                // Jedna kopia na urządzenie: pierwsza opisuje stan sprzed zmian.
                if !backups.iter().any(|x| x.instance.eq_ignore_ascii_case(&b.instance)) {
                    backups.push(b);
                    changed = true;
                }
            }
            if !outcome.restored.is_empty() {
                // Kopie nieprzywróconych urządzeń zostają do ponownej próby.
                backups.retain(|x| !outcome.restored.iter().any(|r| r.eq_ignore_ascii_case(&x.instance)));
                changed = true;
            }
            self.irq.message = Some(outcome.message);
            rescan = true;
        }
        // Zapis w rejestrze i restart urządzenia trwają kilka sekund - w tle,
        // żeby okno nie zamarzało.
        if let Some((instance, target, role)) = pin {
            let core = core_label(classes, target);
            let ctx = ui.ctx().clone();
            self.irq.run(move || {
                let outcome = match crate::irq::pin(&instance, target) {
                    Ok(backup) => crate::dpc::IrqOutcome {
                        add: Some(backup),
                        restored: Vec::new(),
                        message: (
                            match role {
                                Role::Gpu => crate::trf!("Karta graficzna przeniesiona na rdzeń {core}.", "Graphics card moved to core {core}."),
                                Role::Audio => crate::trf!("Dźwięk przeniesiony na rdzeń {core}.", "Audio moved to core {core}."),
                                Role::Usb => crate::trf!("Mysz i klawiatura przeniesione na rdzeń {core}.", "Mouse and keyboard moved to core {core}."),
                                Role::Net => crate::trf!("Sieć przeniesiona na rdzeń {core}.", "Network moved to core {core}."),
                            },
                            false,
                        ),
                    },
                    Err((backup, e)) => crate::dpc::IrqOutcome { add: backup, restored: Vec::new(), message: (e, true) },
                };
                ctx.request_repaint();
                outcome
            });
        }
        if undo {
            let list = backups.clone();
            let ctx = ui.ctx().clone();
            self.irq.run(move || {
                let mut restored = Vec::new();
                let mut failed = None;
                for b in list.iter().rev() {
                    match crate::irq::restore(b) {
                        Ok(()) => restored.push(b.instance.clone()),
                        // Wpis przywrócony, ale urządzenie niezrestartowane też
                        // liczy się jako cofnięte (zadziała po restarcie komputera).
                        Err(e) => failed = Some(e),
                    }
                }
                ctx.request_repaint();
                crate::dpc::IrqOutcome {
                    add: None,
                    restored,
                    message: match failed {
                        Some(e) => (e, true),
                        None => (tr("Przywrócono poprzednie przypisanie.", "The previous assignment is restored.").to_owned(), false),
                    },
                }
            });
        }
        if rescan {
            let ctx = ui.ctx().clone();
            self.irq.rescan(elevated, move || ctx.request_repaint());
        }
        changed
    }

    /// Karta "Eksperymentalne (NVIDIA)": firmware GSP. Bez karty NVIDIA jej
    /// nie ma.
    fn experimental_card(&mut self, ui: &mut egui::Ui) {
        if !self.gsp.available() {
            return;
        }
        theme::card(8, 10).show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(tr("Eksperymentalne (NVIDIA)", "Experimental (NVIDIA)")).strong());
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr("Firmware GSP:", "GSP firmware:")).on_hover_text(crate::gsp::HOVER.get());
                    self.gsp.controls(ui);
                });
                ui.label(
                    RichText::new(tr(
                        "Część pracy sterownika przechodzi z procesora na kartę, co może skrócić jego DPC. Zmierz tutaj przed włączeniem i po restarcie - kafelki pokażą poprzedni wynik.",
                        "Part of the driver's work moves from the processor to the card, which may shorten its DPC. Measure here before turning it on and after the restart - the tiles show the previous result.",
                    ))
                    .size(12.0)
                    .color(theme::muted()),
                );
                if let Some(text) = self.gsp.finish(ui) {
                    self.gsp_status = Some(text);
                }
                if let Some(text) = &self.gsp_status {
                    ui.label(RichText::new(text).color(theme::warn()));
                }
            });
        });
        ui.add_space(8.0);
    }

    /// Strona Stutter. Zwraca `true`, gdy zmieniły się `backups` (do zapisania).
    pub fn ui(&mut self, ui: &mut egui::Ui, elevated: bool, backups: &mut Vec<crate::irq::Backup>) -> bool {
        let state = self.state();
        theme::heading(ui, Icon::Gauge, "Stutter");
        theme::info(
            ui,
            tr(
                "Mierzy, jak długo sterowniki blokują procesor w procedurach DPC i obsłudze przerwań (ISR) - to one powodują trzaski dźwięku i przycięcia mimo wysokiego FPS. Pomiar tylko obserwuje system (śledzenie ETW Windows), niczego nie zmienia. Zmierz w trakcie typowego obciążenia (gra, muzyka), zmień jedno ustawienie na stronie System i zmierz ponownie - kafelki pokażą poprzedni wynik. Rzadkie przycięcia najłatwiej złapać pomiarem bez limitu: włącz go, graj, a potem kliknij Zakończ teraz; wynik widać na bieżąco.",
                "Measures how long drivers hold a processor in DPC routines and interrupt handlers (ISR) - these cause audio crackle and stutter despite high FPS. The measurement only observes the system (Windows ETW tracing) and changes nothing. Measure under a typical load (game, music), change one setting on the System page and measure again - the tiles show the previous result. Rare stutter is easiest to catch with the no-limit measurement: start it, play, then click Finish now; the result is shown live.",
            ),
        );
        if !elevated {
            ui.label(
                RichText::new(tr(
                    "Pomiar wymaga uprawnień administratora - użyj przycisku \"Uruchom jako administrator\" na dole okna.",
                    "The measurement needs administrator rights - use the \"Run as administrator\" button at the bottom of the window.",
                ))
                .color(theme::warn()),
            );
        }
        ui.add_space(6.0);
        let changed = self.irq_card(ui, elevated, backups);
        ui.add_space(8.0);
        self.experimental_card(ui);
        ui.horizontal(|ui| {
            let running = state.running.is_some();
            if theme::primary_button(ui, Some(Icon::Gauge), tr("Zmierz", "Measure"), elevated && !running).clicked() {
                let ctx = ui.ctx().clone();
                self.saved = None;
                self.start(move || ctx.request_repaint());
            }
            if ui
                .add_enabled(!running && state.report.is_some(), egui::Button::new(tr("Zapisz do pliku", "Save to file")))
                .on_hover_text(tr(
                    "Zapisuje ostatni pomiar obok programu: tekst do przeczytania i JSON do porównań, z planem zasilania i wersjami systemu i sterowników.",
                    "Saves the last measurement next to the program: text to read and JSON to compare, with the power plan and the system and driver versions.",
                ))
                .clicked()
            {
                if let Some(r) = &state.report {
                    self.saved = Some(match crate::dpc_report::save(r, &state.context) {
                        Ok(p) => (crate::trf!("Zapisano: {}", "Saved: {}", p.display()), false),
                        Err(e) => (e, true),
                    });
                }
            }
            if theme::primary_button(ui, None, tr("Zakończ teraz", "Finish now"), running).clicked() {
                self.stop();
            }
            ui.label(tr("Czas:", "Duration:"));
            for secs in [15u64, 30, 60, 300, 0] {
                let label = if secs == 0 { tr("bez limitu", "no limit").to_owned() } else if secs >= 60 { format!("{} min", secs / 60) } else { format!("{secs} s") };
                if ui.add_enabled(!running, egui::Button::selectable(self.secs == secs, label)).clicked() {
                    self.secs = secs;
                }
            }
            if let Some((started, secs)) = state.running {
                let done = started.elapsed().as_secs_f32();
                if secs == 0 {
                    ui.spinner();
                    let t = done as u64;
                    ui.label(crate::trf!("mierzę od {}:{:02}:{:02}", "measuring for {}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60));
                } else {
                    ui.add(
                        egui::ProgressBar::new(done / secs as f32)
                            .desired_width(220.0)
                            .text(format!("{:.0} / {secs} s", done.min(secs as f32))),
                    );
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
            }
        });
        if let Some(e) = &state.error {
            ui.label(RichText::new(e).color(theme::warn()));
        }
        if let Some((text, error)) = &self.saved {
            ui.label(RichText::new(text).color(if *error { theme::warn() } else { theme::ok() }));
        }
        ui.add_space(8.0);
        // W trakcie pomiaru: dotychczasowy wynik, a „poprzednio” to ostatni gotowy.
        let (shown, previous) = match &state.live {
            Some(live) => (Some(live), state.report.as_ref()),
            None => (state.report.as_ref(), state.previous.as_ref()),
        };
        match shown {
            Some(r) => {
                summary(ui, r, previous);
                ui.add_space(8.0);
                table(ui, r);
            }
            None if state.running.is_none() => {
                ui.label(RichText::new(tr("Brak pomiaru - kliknij Zmierz.", "No measurement yet - click Measure.")).color(theme::muted()));
            }
            None => {}
        }
        changed
    }
}
