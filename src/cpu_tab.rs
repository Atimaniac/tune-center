//! Zakładka "Procesor". Zawartość zależy od wykrytego procesora: dla Intela
//! limity mocy (PL1, PL2, okno czasowe turbo), offsety napięcia rdzeni P,
//! rdzeni E i cache, Core IccMax oraz podgląd mnożników; dla AMD Ryzen
//! Curve Optimizer i limity PBO (moduł `amd_tab`). Opcje drugiego producenta
//! nie są w ogóle pokazywane.
//!
//! Zmiany trafiają do procesora dopiero po kliknięciu "Zastosuj" w danej
//! sekcji i znikają po restarcie komputera - program niczego nie zapisuje
//! na stałe w procesorze. Ustawienia Intela można zapisać jako nazwane
//! profile (`cpu_profiles`), a jeden z nich stosować przy starcie programu;
//! Curve Optimizer Ryzena też można stosować przy starcie (`amd_tab`).

use eframe::egui::{self, Color32, CornerRadius, RichText, Vec2};

use crate::amd_tab::AmdTab;
use crate::cpu::intel::{self, State, OFFSET_MAX_MV, OFFSET_MIN_MV};
use crate::cpu::pawnio::PawnIo;
use crate::cpu::{cpu_info, CpuInfo};
use crate::cpu_profiles::{self, Profile};
use crate::icons::Icon;
use crate::theme::{self, accent, hot, muted, warn};

const GAP: f32 = 14.0;
const MARGIN: f32 = 16.0;

/// Kolory kafelków jak w Intel XTU: rdzenie P niebieskie, rdzenie E zielone.
const P_CORE: Color32 = Color32::from_rgb(0, 104, 181);
const E_CORE: Color32 = Color32::from_rgb(92, 122, 58);
/// Jaśniejsze odcienie tych kolorów do napisów na ciemnym tle.
const P_CORE_TEXT: Color32 = Color32::from_rgb(80, 170, 255);
const E_CORE_TEXT: Color32 = Color32::from_rgb(140, 200, 90);

enum Action {
    Reload,
    Limits,
    Voltages,
    IccMax,
    Ratios,
    /// Zastosuj zapisany profil o tej nazwie.
    Profile(String),
}

/// Zakładka dopasowana do producenta procesora.
pub enum CpuTab {
    Intel(IntelTab),
    Amd(AmdTab),
}

impl CpuTab {
    pub fn new() -> Self {
        let info = cpu_info();
        if info.amd {
            Self::Amd(AmdTab::new(info))
        } else {
            Self::Intel(IntelTab::new(info))
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        match self {
            Self::Intel(tab) => tab.ui(ui),
            Self::Amd(tab) => tab.ui(ui),
        }
    }

    /// Limit mocy procesora odczytany przy starcie lub "Odczytaj z procesora"
    /// (Intel: PL2, AMD: PPT) - do plakietki obciążenia w zakładce POWER.
    pub fn power_limit_w(&self) -> Option<f32> {
        match self {
            Self::Intel(tab) => tab
                .state
                .as_ref()
                .and_then(|s| s.limits.as_ref().ok())
                .map(|l| l.pl2_w as f32),
            Self::Amd(tab) => tab.ppt_limit_w(),
        }
        .filter(|w| *w > 0.0)
    }
}

pub struct IntelTab {
    info: CpuInfo,
    driver: Result<PawnIo, String>,
    state: Option<State>,
    // wartości w edycji
    pl1_w: f64,
    pl2_w: f64,
    tau_s: f64,
    pl4_w: f64,
    /// Offsety w mV, w kolejności `state.voltages`.
    offsets_mv: Vec<i32>,
    /// Procesor odrzucił zapis ujemnego offsetu (Undervolt Protection).
    negative_rejected: bool,
    iccmax_a: f32,
    /// Mnożniki turbo w edycji (rdzenie P i E, 8 grup).
    p_ratios: [u8; 8],
    e_ratios: [u8; 8],
    armed: bool,
    status: String,
    /// Odczyty jak w XTU (osobny wątek).
    monitor: Option<crate::cpu::monitor::Monitor>,
    /// Zapisane profile (`cpu-intel.json`).
    profiles: cpu_profiles::Settings,
    /// Profil wybrany na liście.
    selected: String,
    /// Pole nazwy (zapis nowego profilu, zmiana nazwy).
    name_edit: String,
    /// Pierwsze kliknięcie "Usuń" czeka na potwierdzenie.
    confirm_delete: bool,
}

impl Drop for IntelTab {
    /// Zwykłe zamknięcie programu to nie zawieszenie: usuwamy znacznik
    /// profilu zastosowanego przy starcie.
    fn drop(&mut self) {
        if let Some(marker) = cpu_profiles::pending_marker() {
            let _ = std::fs::remove_file(marker);
        }
    }
}

fn module_path() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join("modules").join("IntelMSR.bin"))
}

impl IntelTab {
    pub fn new(info: CpuInfo) -> Self {
        let driver = if !info.intel {
            Err(crate::i18n::tr(
                "Strojenie jest dostępne tylko dla procesorów Intel i AMD Ryzen.",
                "Tuning is available only for Intel and AMD Ryzen processors.",
            )
            .to_string())
        } else {
            match module_path() {
                Some(path) => PawnIo::open(&path),
                None => Err(crate::i18n::tr(
                    "Nie można ustalić katalogu programu.",
                    "Cannot determine the program folder.",
                )
                .to_string()),
            }
        };
        let mut tab = Self {
            info,
            driver,
            state: None,
            pl1_w: 0.0,
            pl2_w: 0.0,
            tau_s: 0.0,
            pl4_w: 0.0,
            offsets_mv: Vec::new(),
            negative_rejected: false,
            iccmax_a: 0.0,
            p_ratios: [0; 8],
            e_ratios: [0; 8],
            // Zapis dostępny od razu (bez "odblokuj zapis"), jak w zakładce karty.
            armed: true,
            status: String::new(),
            monitor: None,
            profiles: cpu_profiles::Settings::load(),
            selected: String::new(),
            name_edit: String::new(),
            confirm_delete: false,
        };
        tab.selected = tab
            .profiles
            .startup
            .clone()
            .or_else(|| tab.profiles.profiles.keys().next().cloned())
            .unwrap_or_default();
        if tab.driver.is_ok() {
            tab.monitor = module_path().map(crate::cpu::monitor::Monitor::start);
        }
        tab.reload();
        tab.auto_apply_on_start();
        if tab.driver.is_ok() {
            // Bez profilu przy starcie procesor pracuje na ustawieniach z BIOS-u.
            crate::profile_log::started_without_profile(crate::profile_log::Kind::Cpu);
        }
        tab
    }

    /// Odczytuje stan z procesora i ustawia pola edycji na odczytane wartości.
    fn reload(&mut self) {
        let Ok(driver) = &mut self.driver else { return };
        let state = intel::read_state(driver, self.info.hybrid);
        // Pola edycji w granicach zabezpieczeń, także gdy BIOS ustawił więcej.
        if let Ok(limits) = &state.limits {
            self.pl1_w = intel::safe_power(limits.pl1_w);
            self.pl2_w = intel::safe_power(limits.pl2_w);
            self.tau_s = limits.tau_s;
        }
        if let Ok(pl4) = &state.pl4 {
            self.pl4_w = intel::safe_pl4(pl4.watts);
        }
        self.offsets_mv = state
            .voltages
            .iter()
            .map(|(_, v)| v.as_ref().map(|v| v.offset_mv).unwrap_or(0))
            .collect();
        if let Some(Ok(amps)) = &state.iccmax_a {
            self.iccmax_a = *amps;
        }
        if let Ok(r) = &state.p_turbo {
            self.p_ratios = intel::safe_ratios(*r);
        }
        if let Some(Ok(r)) = &state.e_turbo {
            self.e_ratios = intel::safe_ratios(*r);
        }
        self.state = Some(state);
    }

    fn limits_changed(&self) -> bool {
        match self.state.as_ref().map(|s| &s.limits) {
            Some(Ok(l)) => {
                (l.pl1_w - self.pl1_w).abs() > 0.05
                    || (l.pl2_w - self.pl2_w).abs() > 0.05
                    || (l.tau_s - self.tau_s).abs() > 0.0005
            }
            _ => false,
        }
    }

    fn pl4_changed(&self) -> bool {
        match self.state.as_ref().map(|s| &s.pl4) {
            Some(Ok(p)) => !p.locked && (p.watts - self.pl4_w).abs() > 0.05,
            _ => false,
        }
    }

    fn voltages_changed(&self) -> bool {
        let Some(state) = &self.state else {
            return false;
        };
        state
            .voltages
            .iter()
            .zip(&self.offsets_mv)
            .any(|((_, v), new)| matches!(v, Ok(v) if v.offset_mv != *new))
    }

    fn iccmax_changed(&self) -> bool {
        match self.state.as_ref().and_then(|s| s.iccmax_a.as_ref()) {
            Some(Ok(amps)) => (amps - self.iccmax_a).abs() > 0.1,
            _ => false,
        }
    }

    /// Zapisuje PL1/PL2/okno i PL4 - każdą część tylko wtedy, gdy się zmieniła.
    /// PL1/PL2 idą pierwsze, bo PL4 nie może być niższy niż PL2.
    fn apply_limits(&mut self) {
        let (limits, pl4) = (self.limits_changed(), self.pl4_changed());
        let pl4_w = self.pl4_w;
        let Ok(driver) = &mut self.driver else { return };
        let mut parts = Vec::new();
        if limits {
            parts.push(match intel::set_power_limits(driver, self.pl1_w, self.pl2_w, self.tau_s) {
                Ok(l) => crate::trf!("Zastosowano limity mocy: PL1 {:.0} W, PL2 {:.0} W, okno {:.1} s (odczyt po zapisie).", "Power limits applied: PL1 {:.0} W, PL2 {:.0} W, window {:.1} s (read back after writing).",
                    l.pl1_w, l.pl2_w, l.tau_s
                ),
                Err(e) => crate::trf!("Limity mocy: {e}.", "Power limits: {e}."),
            });
        }
        if pl4 {
            parts.push(match intel::set_pl4(driver, pl4_w) {
                Ok(p) => crate::trf!("Zastosowano PL4: {:.0} W (odczyt po zapisie).", "PL4 applied: {:.0} W (read back after writing).", p.watts),
                Err(e) => format!("PL4: {e}."),
            });
        }
        self.status = parts.join(" ");
        self.reload();
    }

    fn apply_voltages(&mut self) {
        let Ok(driver) = &mut self.driver else { return };
        let Some(state) = &self.state else { return };
        let mut done = Vec::new();
        let mut error = None;
        for ((domain, current), new) in state.voltages.iter().zip(&self.offsets_mv) {
            let Ok(current) = current else { continue };
            if current.offset_mv == *new {
                continue;
            }
            match intel::set_voltage_offset(driver, *domain, *new) {
                Ok(mv) => done.push(format!("{} {mv} mV", domain.label_for(self.info.hybrid))),
                Err(e) => {
                    if *new < 0 {
                        self.negative_rejected = true;
                    }
                    // Po pierwszym błędzie nie próbujemy kolejnych domen.
                    error = Some(e);
                    break;
                }
            }
        }
        self.status = match (done.is_empty(), error) {
            (_, Some(e)) if done.is_empty() => crate::trf!("Napięcie: {e}.", "Voltage: {e}."),
            (_, Some(e)) => crate::trf!(
                "Zastosowano: {}. Potem błąd: {e}.",
                "Applied: {}. Then an error: {e}.",
                done.join(", ")
            ),
            (true, None) => crate::i18n::tr(
                "Brak zmian napięcia do zastosowania.",
                "No voltage changes to apply.",
            )
            .to_string(),
            (false, None) => crate::trf!(
                "Zastosowano offsety: {} (odczyt po zapisie).",
                "Offsets applied: {} (read back after writing).",
                done.join(", ")
            ),
        };
        self.reload();
    }

    fn apply_iccmax(&mut self) {
        let Ok(driver) = &mut self.driver else { return };
        self.status = match intel::set_iccmax(driver, self.iccmax_a) {
            Ok(amps) => crate::trf!(
                "Zastosowano Core IccMax: {amps:.2} A (odczyt po zapisie).",
                "Core IccMax applied: {amps:.2} A (read back after writing)."
            ),
            Err(e) => format!("Core IccMax: {e}."),
        };
        self.reload();
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let mut action = None;

        if vendor_header(ui, &self.info.name, None) {
            action = Some(Action::Reload);
        }
        ui.add_space(10.0);

        if let Err(e) = &self.driver {
            ui.label(RichText::new(e).color(warn()));
            return;
        }
        let Some(state) = self.state.clone() else {
            return;
        };

        if !self.status.is_empty() {
            theme::info(ui, &self.status);
            ui.add_space(6.0);
        }

        let readings = self.monitor.as_ref().and_then(|m| m.get());
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(1000));
        egui::ScrollArea::vertical().show(ui, |ui| {
            let avail = ui.available_width();
            let card_w = theme::grid_card_width(avail, 400.0, GAP, 3, MARGIN);
            monitor_section(ui, readings.as_ref());
            ui.add_space(18.0);

            // Wiersze składane ręcznie (`horizontal_wrapped` nie zawija ramek).
            let cols = (((avail + GAP) / (400.0 + GAP)).floor().max(1.0) as usize).min(3);
            for row in [0usize, 1, 2].chunks(cols) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(GAP);
                    for card in row {
                        let clicked = match card {
                            0 => self.limits_card(ui, &state, card_w).then_some(Action::Limits),
                            1 => self.voltage_card(ui, &state, card_w).then_some(Action::Voltages),
                            _ => self.iccmax_card(ui, &state, card_w).then_some(Action::IccMax),
                        };
                        if clicked.is_some() {
                            action = clicked;
                        }
                    }
                });
                ui.add_space(GAP);
            }

            ui.add_space(18.0);
            if self.ratio_section(ui, &state) {
                action = Some(Action::Ratios);
            }

            ui.add_space(18.0);
            if let Some(name) = self.profile_section(ui, &state) {
                action = Some(Action::Profile(name));
            }

            ui.add_space(12.0);
            theme::info(
                ui,
                crate::i18n::tr("Ustawienia działają do restartu komputera; automatycznie stosowany jest tylko profil wybrany do startu (sekcja Profile). Zamknij Intel XTU i ThrottleStop - korzystają z tych samych rejestrów. Zmieniaj napięcie po 5-10 mV i testuj stabilność po każdej zmianie.", "Settings last until the computer restarts; only the profile chosen for startup (Profiles section) is applied automatically. Close Intel XTU and ThrottleStop - they use the same registers. Change voltage 5-10 mV at a time and test stability after each change."),
            );
            ui.add_space(12.0);
        });

        match action {
            Some(Action::Reload) => {
                self.reload();
                self.status = crate::i18n::tr(
                    "Odczytano ustawienia z procesora.",
                    "Settings read from the CPU.",
                )
                .to_string();
            }
            Some(Action::Limits) => {
                self.apply_limits();
                self.log_manual();
            }
            Some(Action::Voltages) => {
                self.apply_voltages();
                self.log_manual();
            }
            Some(Action::IccMax) => {
                self.apply_iccmax();
                self.log_manual();
            }
            Some(Action::Ratios) => {
                self.apply_ratios();
                self.log_manual();
            }
            Some(Action::Profile(name)) => {
                self.apply_named_profile(&name);
            }
            None => {}
        }
    }

    /// Karta limitów mocy. Zwraca true po kliknięciu "Zastosuj".
    fn limits_card(&mut self, ui: &mut egui::Ui, state: &State, width: f32) -> bool {
        let mut apply = false;
        theme::card(14, MARGIN as i8).show(ui, |ui| {
            ui.set_width(width);
            ui.vertical(|ui| {
                title(ui, Icon::Power, crate::i18n::tr("Limity mocy", "Power limits"));
                match &state.limits {
                    Err(e) => error(ui, e),
                    Ok(limits) => {
                        egui::Grid::new("cpu_limits").num_columns(3).spacing([14.0, 8.0]).show(ui, |ui| {
                            header_row(ui);

                            ui.label("Turbo Boost Power Max (PL1)");
                            ui.label(format!("{:.0} W", limits.pl1_w));
                            ui.add(
                                egui::DragValue::new(&mut self.pl1_w)
                                    .range(intel::POWER_MIN_W..=intel::POWER_MAX_W)
                                    .speed(1.0)
                                    .max_decimals(0)
                                    .suffix(" W"),
                            );
                            ui.end_row();

                            ui.label("Turbo Boost Short Power Max (PL2)");
                            ui.label(format!("{:.0} W", limits.pl2_w));
                            ui.add(
                                egui::DragValue::new(&mut self.pl2_w)
                                    .range(intel::POWER_MIN_W..=intel::POWER_MAX_W)
                                    .speed(1.0)
                                    .max_decimals(0)
                                    .suffix(" W"),
                            );
                            ui.end_row();

                            ui.label("Turbo Boost Power Time Window");
                            ui.label(format!("{:.1} s", limits.tau_s));
                            ui.add(
                                egui::DragValue::new(&mut self.tau_s)
                                    .range(intel::TAU_MIN_S..=intel::TAU_MAX_S)
                                    .speed(1.0)
                                    .max_decimals(1)
                                    .suffix(" s"),
                            );
                            ui.end_row();

                            if let Ok(pl4) = &state.pl4 {
                                ui.label(crate::i18n::tr("Limit mocy szczytowej (PL4)", "Peak power limit (PL4)"));
                                ui.label(if pl4.watts == 0.0 {
                                    crate::i18n::tr("wyłączony", "off").to_owned()
                                } else {
                                    format!("{:.0} W", pl4.watts)
                                });
                                ui.add_enabled(
                                    !pl4.locked,
                                    egui::DragValue::new(&mut self.pl4_w)
                                        .range(intel::POWER_MIN_W..=intel::PL4_MAX_W)
                                        .speed(1.0)
                                        .max_decimals(0)
                                        .suffix(" W"),
                                );
                                ui.end_row();
                            }
                        });

                        ui.add_space(6.0);
                        if limits.locked {
                            ui.label(RichText::new(crate::i18n::tr("Zablokowane przez BIOS do restartu.", "Locked by the BIOS until restart.")).color(warn()));
                        }
                        if matches!(&state.pl4, Ok(p) if p.locked) {
                            ui.label(RichText::new(crate::i18n::tr("PL4 zablokowany przez BIOS do restartu.", "PL4 locked by the BIOS until restart.")).color(warn()));
                        }
                        let above = limits.pl1_w > intel::POWER_MAX_W
                            || limits.pl2_w > intel::POWER_MAX_W
                            || matches!(&state.pl4, Ok(p) if !p.locked && (p.watts == 0.0 || p.watts > intel::PL4_MAX_W));
                        if above {
                            ui.label(
                                RichText::new(crate::trf!(
                                    "Obecne limity są wyższe niż pozwala zabezpieczenie programu (PL1 i PL2 do {:.0} W, PL4 do {:.0} W). Pola pokazują najwyższe dozwolone wartości - po zastosowaniu limity zostaną obniżone.",
                                    "The current limits are higher than the program's safety cap allows (PL1 and PL2 up to {:.0} W, PL4 up to {:.0} W). The fields show the highest allowed values - applying lowers the limits.",
                                    intel::POWER_MAX_W,
                                    intel::PL4_MAX_W
                                ))
                                .color(warn()),
                            );
                        }
                        let can = self.armed && ((!limits.locked && self.limits_changed()) || self.pl4_changed());
                        if theme::primary_button(ui, Some(Icon::Check), crate::i18n::tr("Zastosuj limity mocy", "Apply power limits"), can).clicked() {
                            apply = true;
                        }
                        note(
                            ui,
                            &crate::trf!("Okno czasowe jest zaokrąglane do najbliższej wartości, którą przyjmuje procesor. Jeśli płyta ma własny, niższy limit, obowiązuje niższy z nich. PL4 to moc, której procesor nie przekracza nawet na ułamek sekundy; nie może być niższy niż PL2. Zabezpieczenie: PL1 i PL2 najwyżej {:.0} W, PL4 najwyżej {:.0} W.", "The time window is rounded to the nearest value the CPU accepts. If the board has its own, lower limit, the lower of the two applies. PL4 is the power the CPU never exceeds, even for a fraction of a second; it cannot be lower than PL2. Safety cap: PL1 and PL2 at most {:.0} W, PL4 at most {:.0} W.",
                                intel::POWER_MAX_W, intel::PL4_MAX_W),
                        );
                    }
                }
            });
        });
        apply
    }

    /// Karta offsetów napięcia. Zwraca true po kliknięciu "Zastosuj".
    fn voltage_card(&mut self, ui: &mut egui::Ui, state: &State, width: f32) -> bool {
        let mut apply = false;
        theme::card(14, MARGIN as i8).show(ui, |ui| {
            ui.set_width(width);
            ui.vertical(|ui| {
                title(ui, Icon::Gauge, crate::i18n::tr("Offset napięcia (Core Voltage Offset)", "Core Voltage Offset"));
                // Procesor odrzuca odczyt wszystkich domen: strojenie napięcia jest
                // zablokowane (np. Core Ultra 200S albo blokada w BIOS-ie).
                let locked = state.voltages.iter().all(|(_, v)| v.is_err());
                if locked {
                    let reason = state.voltages.iter().find_map(|(_, v)| v.as_ref().err()).cloned().unwrap_or_default();
                    note(
                        ui,
                        crate::i18n::tr(
                            "Ten procesor nie pozwala zmieniać offsetu napięcia - strojenie napięcia jest zablokowane przez procesor (np. Intel Core Ultra 200S) albo w BIOS-ie płyty głównej.",
                            "This processor doesn't allow changing the voltage offset - voltage tuning is locked by the processor (e.g. Intel Core Ultra 200S) or in the motherboard BIOS.",
                        ),
                    );
                    ui.label(RichText::new(reason).small().color(theme::muted()));
                    return;
                }
                egui::Grid::new("cpu_voltage").num_columns(3).spacing([14.0, 8.0]).show(ui, |ui| {
                    header_row(ui);
                    for (i, (domain, voltage)) in state.voltages.iter().enumerate() {
                        ui.label(domain.label_for(self.info.hybrid));
                        match voltage {
                            Ok(v) => {
                                let mode = if v.override_mode { crate::i18n::tr("stałe", "override") } else { crate::i18n::tr("adaptacyjne", "adaptive") };
                                ui.label(format!("{} mV, {mode}", v.offset_mv));
                                if let Some(new) = self.offsets_mv.get_mut(i) {
                                    ui.add(
                                        egui::DragValue::new(new)
                                            .range(OFFSET_MIN_MV..=OFFSET_MAX_MV)
                                            .speed(1.0)
                                            .suffix(" mV"),
                                    );
                                }
                            }
                            Err(e) => {
                                ui.label(RichText::new(crate::i18n::tr("niedostępne", "unavailable")).color(hot())).on_hover_text(e);
                                ui.label("");
                            }
                        }
                        ui.end_row();
                    }
                });

                ui.add_space(4.0);
                let voltages: Vec<_> = state.voltages.iter().map(|(_, v)| v.clone()).collect();
                let (text, color) = match intel::uvp_state(&voltages, self.negative_rejected) {
                    intel::Uvp::Off => (
                        crate::i18n::tr("Undervolt Protection: wyłączona - ujemny offset jest aktywny.", "Undervolt Protection: off - a negative offset is active."),
                        theme::ok(),
                    ),
                    intel::Uvp::On => (
                        crate::i18n::tr(
                            "Undervolt Protection: prawdopodobnie włączona - procesor odrzucił ujemny offset, choć odczyt napięć działa. Wyłącz ją w BIOS-ie (zwykle Overclocking > Undervolt Protection), inaczej obniżenie napięcia nie zadziała.",
                            "Undervolt Protection: probably on - the CPU rejected a negative offset although reading voltages works. Turn it off in the BIOS (usually Overclocking > Undervolt Protection), otherwise undervolting will not work.",
                        ),
                        warn(),
                    ),
                    intel::Uvp::Unknown => (
                        crate::i18n::tr(
                            "Undervolt Protection: nieznana - rejestru stanu nie da się odczytać przez sterownik; wyjdzie przy pierwszym zapisie ujemnego offsetu.",
                            "Undervolt Protection: unknown - the status register cannot be read through the driver; it shows up on the first write of a negative offset.",
                        ),
                        theme::muted(),
                    ),
                };
                ui.label(RichText::new(text).size(12.0).color(color)).on_hover_text(crate::i18n::tr(
                    "Intel Undervolt Protection (ochrona po podatności Plundervolt) blokuje obniżanie napięcia z poziomu systemu. Gdy jest włączona w BIOS-ie, procesor odrzuca ujemne offsety (ThrottleStop i Intel XTU też wtedy nie obniżą napięcia).",
                    "Intel Undervolt Protection (added after the Plundervolt vulnerability) blocks lowering the voltage from the operating system. When it is on in the BIOS, the CPU rejects negative offsets (ThrottleStop and Intel XTU cannot undervolt either).",
                ));
                ui.add_space(6.0);
                let can = self.armed && self.voltages_changed();
                if theme::primary_button(ui, Some(Icon::Check), crate::i18n::tr("Zastosuj napięcia", "Apply voltages"), can).clicked() {
                    apply = true;
                }
                note(
                    ui,
                    &crate::trf!("Zakres {OFFSET_MIN_MV}..{OFFSET_MAX_MV} mV. Ujemny offset obniża napięcie (undervolt); zbyt duży zawiesza komputer. Tryb i mnożnik domeny zostają bez zmian.", "Range {OFFSET_MIN_MV}..{OFFSET_MAX_MV} mV. A negative offset lowers the voltage (undervolt); too much freezes the computer. The domain's mode and ratio are left unchanged."
                    ),
                );
            });
        });
        apply
    }

    /// Karta Core IccMax. Zwraca true po kliknięciu "Zastosuj".
    fn iccmax_card(&mut self, ui: &mut egui::Ui, state: &State, width: f32) -> bool {
        let mut apply = false;
        theme::card(14, MARGIN as i8).show(ui, |ui| {
            ui.set_width(width);
            ui.vertical(|ui| {
                title(ui, Icon::Chip, "Core IccMax");
                match &state.iccmax_a {
                    None => note(
                        ui,
                        crate::i18n::tr("Zmiana IccMax jest obsługiwana tylko dla procesorów Alder Lake i Raptor Lake (12., 13. i 14. generacja).", "Changing IccMax is supported only for Alder Lake and Raptor Lake processors (12th, 13th and 14th generation)."),
                    ),
                    Some(Err(e)) => error(ui, e),
                    Some(Ok(amps)) => {
                        egui::Grid::new("cpu_iccmax").num_columns(3).spacing([14.0, 8.0]).show(ui, |ui| {
                            header_row(ui);
                            ui.label(crate::i18n::tr("Limit prądu rdzeni", "Core current limit"));
                            ui.label(format!("{amps:.2} A"));
                            ui.add(
                                egui::DragValue::new(&mut self.iccmax_a)
                                    .range(intel::ICCMAX_MIN_A..=intel::ICCMAX_MAX_A)
                                    .speed(1.0)
                                    .max_decimals(2)
                                    .suffix(" A"),
                            );
                            ui.end_row();
                        });
                        ui.add_space(6.0);
                        let can = self.armed && self.iccmax_changed();
                        if theme::primary_button(ui, Some(Icon::Check), crate::i18n::tr("Zastosuj IccMax", "Apply IccMax"), can).clicked() {
                            apply = true;
                        }
                        note(
                            ui,
                            crate::i18n::tr("Krok 0,25 A. Wartość maksymalna (511,75 A) oznacza brak limitu. Zbyt niski limit obniża wydajność pod obciążeniem.", "Step 0.25 A. The maximum value (511.75 A) means no limit. Too low a limit reduces performance under load."),
                        );
                    }
                }
            });
        });
        apply
    }
}

fn title(ui: &mut egui::Ui, icon: Icon, text: &str) {
    theme::subheading(ui, icon, text);
    ui.add_space(2.0);
}

/// Nagłówek zakładki: nazwa procesora, rodzina i przycisk
/// "Odczytaj z procesora". Zwraca true po kliknięciu przycisku.
pub fn vendor_header(ui: &mut egui::Ui, name: &str, family: Option<&str>) -> bool {
    let mut clicked = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let name = if name.is_empty() {
            crate::i18n::tr("Procesor", "Processor")
        } else {
            name
        };
        ui.label(RichText::new(name).size(20.0).color(theme::text()));
        if let Some(family) = family {
            ui.label(RichText::new(family).size(14.0).color(muted()));
        }
        theme::vsep(ui, 28.0);
        if theme::primary_button(
            ui,
            Some(Icon::Refresh),
            crate::i18n::tr("Odczytaj z procesora", "Read from CPU"),
            true,
        )
        .clicked()
        {
            clicked = true;
        }
    });
    clicked
}

fn header_row(ui: &mut egui::Ui) {
    ui.label("");
    ui.label(
        RichText::new(crate::i18n::tr("Obecnie", "Current"))
            .size(11.5)
            .color(muted()),
    );
    ui.label(
        RichText::new(crate::i18n::tr("Nowa wartość", "New value"))
            .size(11.5)
            .color(muted()),
    );
    ui.end_row();
}

fn error(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(crate::trf!("Niedostępne: {text}.", "Unavailable: {text}.")).color(hot()),
    );
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    theme::info(ui, text);
}

/// Informacja o niedostępnym podglądzie; szczegóły błędu są w podpowiedzi.
fn unavailable(ui: &mut egui::Ui, label: &str, details: &str) {
    ui.label(RichText::new(label).color(muted()));
    ui.label(
        RichText::new(
            crate::i18n::tr("Podgląd niedostępny: zainstalowana wersja modułu PawnIO nie pozwala odczytać tego rejestru. Nie wpływa to na pozostałe ustawienia.", "Preview unavailable: the installed PawnIO module version does not allow reading this register. Other settings are not affected."),
        )
        .size(11.5)
        .color(muted()),
    )
    .on_hover_text(details);
}

/// Panel odczytów jak w Intel XTU (wątek `cpu::monitor`).
fn monitor_section(ui: &mut egui::Ui, readings: Option<&crate::cpu::monitor::Readings>) {
    use crate::i18n::tr;
    let Some(r) = readings else {
        ui.label(
            RichText::new(tr("Uruchamianie odczytów...", "Starting readings...")).color(muted()),
        );
        return;
    };
    if let Some(e) = &r.error {
        error(ui, e);
        return;
    }
    let fmt = |v: Option<f32>, unit: &str, dec: usize| match v {
        Some(v) => format!("{v:.dec$} {unit}"),
        None => "—".to_owned(),
    };
    let tiles: Vec<(&str, String)> = vec![
        (
            tr("Temperatura pakietu", "Package temperature"),
            fmt(r.package_c, "°C", 0),
        ),
        (tr("Moc pakietu", "Package power"), fmt(r.package_w, "W", 1)),
        (tr("Moc rdzeni", "Core power"), fmt(r.cores_w, "W", 1)),
        (
            tr("Moc grafiki", "Graphics power"),
            fmt(r.graphics_w, "W", 1),
        ),
        (
            tr("Napięcie rdzenia (VID)", "Core voltage (VID)"),
            fmt(r.vid_v, "V", 3),
        ),
        (
            tr("Zegar cache (ring)", "Cache (ring) clock"),
            fmt(r.ring_ghz, "GHz", 1),
        ),
        (
            tr("Maks. zegar rdzeni P", "Max P-core clock"),
            fmt(r.max_core(false).map(|m| m / 1000.0), "GHz", 2),
        ),
        (
            tr("Maks. zegar rdzeni E", "Max E-core clock"),
            fmt(r.max_core(true).map(|m| m / 1000.0), "GHz", 2),
        ),
        ("TjMax", fmt(r.tjmax_c, "°C", 0)),
        (
            tr("Ograniczenia teraz", "Limits now"),
            if r.limits.is_empty() {
                tr("brak", "none").to_owned()
            } else {
                r.limits.join(", ")
            },
        ),
    ];
    // Kafelki w wierszach - liczba kolumn z szerokości okna.
    theme::card_grid(
        ui,
        &tiles,
        150.0,
        10.0,
        6,
        10,
        10,
        |ui, _, (name, value), _| {
            ui.vertical(|ui| {
                ui.label(RichText::new(*name).size(11.5).color(muted()));
                ui.label(
                    RichText::new(value.as_str())
                        .size(17.0)
                        .strong()
                        .color(accent()),
                );
            });
        },
    );
    // Kafelek na rdzeń: temperatura, zegar i VID.
    theme::card_grid(ui, &r.cores, 150.0, 10.0, 10, 10, 10, |ui, _, c, _| {
        let color = if c.efficient {
            E_CORE_TEXT
        } else {
            P_CORE_TEXT
        };
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(
                RichText::new(crate::trf!("Rdzeń {}", "Core {}", c.label))
                    .size(14.0)
                    .strong()
                    .color(color),
            );
            let t = RichText::new(fmt(c.temp_c, "°C", 0)).size(18.0).strong();
            ui.label(match c.temp_c {
                Some(v) => t.color(theme::temp_color(v)),
                None => t,
            });
            ui.label(
                RichText::new(fmt(c.mhz, "MHz", 0))
                    .size(12.5)
                    .color(theme::text()),
            );
            ui.label(
                RichText::new(format!("VID {}", fmt(c.vid_v, "V", 3)))
                    .size(12.0)
                    .color(muted()),
            );
        });
    });
    ui.add_space(6.0);
    theme::info(
        ui,
        tr(
            "Te same rejestry procesora co Intel XTU (temperatury 0x19C/0x1B1, liczniki energii RAPL, VID 0x198, zegary APERF/MPERF, ograniczenia 0x64F), czytane co sekundę przez moduł PawnIO IntelMSR.",
            "The same CPU registers as Intel XTU (temperatures 0x19C/0x1B1, RAPL energy counters, VID 0x198, APERF/MPERF clocks, limits 0x64F), read every second through the PawnIO IntelMSR module.",
        ),
    );
}

impl IntelTab {
    fn ratios_changed(&self, state: &State) -> bool {
        matches!(&state.p_turbo, Ok(r) if *r != self.p_ratios)
            || matches!(&state.e_turbo, Some(Ok(r)) if *r != self.e_ratios)
    }

    /// Zapisuje zmienione mnożniki turbo (rdzenie P, potem E) z weryfikacją.
    fn apply_ratios(&mut self) {
        let Ok(driver) = &mut self.driver else { return };
        let Some(state) = &self.state else { return };
        let mut done = Vec::new();
        let mut error = None;
        let jobs = [
            (
                intel::CoreKind::Performance,
                state.p_turbo.as_ref().ok().copied(),
                self.p_ratios,
                crate::i18n::tr("rdzenie P", "P-cores"),
            ),
            (
                intel::CoreKind::Efficient,
                state
                    .e_turbo
                    .as_ref()
                    .and_then(|r| r.as_ref().ok())
                    .copied(),
                self.e_ratios,
                crate::i18n::tr("rdzenie E", "E-cores"),
            ),
        ];
        for (kind, current, new, name) in jobs {
            if current.is_none_or(|c| c == new) {
                continue;
            }
            match intel::set_turbo_ratios(driver, kind, new) {
                Ok(r) => done.push(format!(
                    "{name} {:?}",
                    r.iter().filter(|x| **x != 0).collect::<Vec<_>>()
                )),
                Err(e) => {
                    error = Some(format!("{name}: {e}"));
                    break;
                }
            }
        }
        self.status = match (done.is_empty(), error) {
            (_, Some(e)) => crate::trf!("Mnożniki: {e}.", "Ratios: {e}."),
            (true, None) => {
                crate::i18n::tr("Brak zmian mnożników.", "No ratio changes.").to_string()
            }
            (false, None) => crate::trf!(
                "Zastosowano mnożniki: {} (odczyt po zapisie).",
                "Ratios applied: {} (read back after writing).",
                done.join("; ")
            ),
        };
        self.reload();
    }

    /// Mnożniki turbo dla grup aktywnych rdzeni, edytowalne jak w Intel XTU.
    /// Zwraca true po kliknięciu "Zastosuj mnożniki".
    fn ratio_section(&mut self, ui: &mut egui::Ui, state: &State) -> bool {
        use crate::i18n::tr;
        let mut apply = false;
        theme::heading(ui, Icon::Cpu, tr("Mnożniki turbo", "Turbo ratios"));
        match &state.p_turbo {
            Ok(current) => ratio_editor(
                ui,
                "p",
                tr("Rdzenie P", "P-cores"),
                current,
                &mut self.p_ratios,
                P_CORE,
            ),
            Err(e) => unavailable(ui, tr("Rdzenie P", "P-cores"), e),
        }
        if let Some(e_turbo) = &state.e_turbo {
            ui.add_space(8.0);
            match e_turbo {
                Ok(current) => ratio_editor(
                    ui,
                    "e",
                    tr("Rdzenie E", "E-cores"),
                    current,
                    &mut self.e_ratios,
                    E_CORE,
                ),
                Err(e) => unavailable(ui, tr("Rdzenie E", "E-cores"), e),
            }
        }
        let above = matches!(&state.p_turbo, Ok(r) if r.iter().any(|v| *v > intel::RATIO_MAX))
            || matches!(&state.e_turbo, Some(Ok(r)) if r.iter().any(|v| *v > intel::RATIO_MAX));
        if above {
            ui.add_space(6.0);
            ui.label(
                RichText::new(crate::trf!(
                    "Procesor ma mnożnik wyższy niż pozwala zabezpieczenie programu ({}x). Pola pokazują najwyżej {}x - po zastosowaniu mnożnik zostanie obniżony.",
                    "The CPU has a ratio higher than the program's safety cap allows ({}x). The fields show at most {}x - applying lowers the ratio.",
                    intel::RATIO_MAX,
                    intel::RATIO_MAX
                ))
                .color(warn()),
            );
        }
        ui.add_space(8.0);
        let changed = self.ratios_changed(state);
        ui.horizontal(|ui| {
            if theme::primary_button(
                ui,
                Some(Icon::Check),
                tr("Zastosuj mnożniki", "Apply ratios"),
                self.armed && changed,
            )
            .clicked()
            {
                apply = true;
            }
            if ui
                .add_enabled(
                    changed,
                    egui::Button::new(tr("Cofnij zmiany", "Undo changes")),
                )
                .clicked()
            {
                if let Ok(r) = &state.p_turbo {
                    self.p_ratios = *r;
                }
                if let Some(Ok(r)) = &state.e_turbo {
                    self.e_ratios = *r;
                }
            }
            if let Err(e) =
                intel::check_turbo_ratios(&self.p_ratios).and_then(|_| match &state.e_turbo {
                    Some(Ok(_)) => intel::check_turbo_ratios(&self.e_ratios),
                    _ => Ok(()),
                })
            {
                ui.label(RichText::new(e).size(11.5).color(warn()));
            }
        });
        ui.add_space(6.0);
        theme::info(
            ui,
            tr(
                "Jak \"Active Core Ratio\" w Intel XTU: limit mnożnika (x100 MHz), gdy aktywnych jest tyle rdzeni, ile obejmuje grupa (grupa 1 = 1-2 rdzenie itd. - podział ustala procesor). Przy większej liczbie aktywnych rdzeni mnożnik nie może być wyższy. Działa do restartu; zablokowany procesor (bez K) nie przyjmie zmian - program przywróci wtedy poprzednie wartości. Podnoś po 1 i sprawdzaj stabilność.",
                "Like \"Active Core Ratio\" in Intel XTU: the ratio limit (x100 MHz) when as many cores are active as the group covers (group 1 = 1-2 cores etc. - the split is set by the CPU). With more active cores the ratio may not be higher. Lasts until restart; a locked CPU (non-K) will not accept changes - the program then restores the previous values. Raise by 1 and test stability.",
            ),
        );
        apply && changed
    }
}

/// Kafelki mnożników jednej grupy rdzeni z polem edycji (0 = grupa nieużywana).
fn ratio_editor(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    current: &[u8; 8],
    edit: &mut [u8; 8],
    color: Color32,
) {
    ui.label(RichText::new(label).color(muted()));
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(6.0);
        for i in 0..8 {
            if current[i] == 0 {
                continue;
            }
            let changed = edit[i] != current[i];
            egui::Frame::NONE
                .fill(color)
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(74.0);
                        ui.label(
                            RichText::new(crate::trf!("Grupa {}", "Group {}", i + 1))
                                .size(11.5)
                                .color(Color32::WHITE),
                        );
                        ui.push_id((id, i), |ui| {
                            ui.add(
                                egui::DragValue::new(&mut edit[i])
                                    .range(intel::RATIO_MIN..=intel::RATIO_MAX)
                                    .suffix("x")
                                    .speed(0.1),
                            );
                        });
                        let ghz =
                            RichText::new(format!("{:.1} GHz", edit[i] as f32 / 10.0)).size(11.5);
                        ui.label(if changed {
                            ghz.color(Color32::YELLOW).strong()
                        } else {
                            ghz.color(Color32::WHITE)
                        });
                    });
                });
        }
    });
}

/// Profile ustawień (`cpu_profiles`): zapis, wczytywanie, zmiana nazwy,
/// usuwanie i stosowanie przy starcie programu.
impl IntelTab {
    /// Wartości z pól "Nowa wartość" jako profil. Sekcje, których procesor
    /// nie pozwolił odczytać, zostają puste.
    fn current_profile(&self, state: &State) -> Profile {
        Profile {
            cpu: self.info.name.trim().to_owned(),
            limits: state.limits.is_ok().then_some(cpu_profiles::Limits {
                pl1_w: self.pl1_w,
                pl2_w: self.pl2_w,
                tau_s: self.tau_s,
            }),
            pl4_w: matches!(&state.pl4, Ok(p) if !p.locked).then_some(self.pl4_w),
            offsets_mv: state
                .voltages
                .iter()
                .zip(&self.offsets_mv)
                .filter(|((_, v), _)| v.is_ok())
                .map(|((d, _), mv)| (d.id, *mv))
                .collect(),
            iccmax_a: matches!(state.iccmax_a, Some(Ok(_))).then_some(self.iccmax_a),
            p_ratios: state.p_turbo.is_ok().then_some(self.p_ratios),
            e_ratios: matches!(state.e_turbo, Some(Ok(_))).then_some(self.e_ratios),
        }
    }

    /// Profil z innego procesora nie jest stosowany (inne mnożniki i domeny).
    fn check_cpu(&self, profile: &Profile) -> Result<(), String> {
        if cpu_profiles::same_cpu(&profile.cpu, &self.info.name) {
            Ok(())
        } else {
            Err(crate::trf!(
                "profil zapisano na innym procesorze ({})",
                "the profile was saved on a different processor ({})",
                profile.cpu
            ))
        }
    }

    /// Offsety z profilu do pól edycji (domeny, których profil nie ma, bez zmian).
    fn load_offsets(&mut self, profile: &Profile) {
        let Some(state) = &self.state else { return };
        for ((domain, _), field) in state.voltages.iter().zip(self.offsets_mv.iter_mut()) {
            if let Some((_, mv)) = profile.offsets_mv.iter().find(|(id, _)| *id == domain.id) {
                *field = *mv;
            }
        }
    }

    /// Wpisuje profil do pól edycji bez zapisu do procesora.
    fn load_into_fields(&mut self, profile: &Profile) {
        // Profile z dawnych wersji mogą mieć wartości ponad zabezpieczenia.
        if let Some(l) = profile.limits {
            self.pl1_w = intel::safe_power(l.pl1_w);
            self.pl2_w = intel::safe_power(l.pl2_w);
            self.tau_s = l.tau_s;
        }
        if let Some(w) = profile.pl4_w {
            self.pl4_w = intel::safe_pl4(w);
        }
        self.load_offsets(profile);
        if let Some(a) = profile.iccmax_a {
            self.iccmax_a = a;
        }
        if let Some(r) = profile.p_ratios {
            self.p_ratios = intel::safe_ratios(r);
        }
        if let Some(r) = profile.e_ratios {
            self.e_ratios = intel::safe_ratios(r);
        }
    }

    /// Zapisuje do procesora te sekcje profilu, które różnią się od bieżących
    /// ustawień, sekcja po sekcji (każdy zapis kończy się odczytem kontrolnym,
    /// który nadpisuje pola edycji - dlatego pola każdej sekcji są ustawiane
    /// tuż przed jej zapisem). Zwraca komunikaty z kolejnych sekcji.
    fn apply_profile(&mut self, profile: &Profile) -> Vec<String> {
        let mut messages = Vec::new();
        if self.driver.is_err() || self.state.is_none() {
            return messages;
        }
        // Niezastosowane zmiany w polach nie mogą trafić do procesora razem
        // z profilem: zaczynamy od wartości odczytanych z procesora.
        self.reload();
        if let Some(l) = profile.limits {
            let locked = matches!(self.state.as_ref().map(|s| &s.limits), Some(Ok(x)) if x.locked);
            if locked {
                messages.push(
                    crate::i18n::tr(
                        "Limity mocy zablokowane przez BIOS - pominięto.",
                        "Power limits locked by the BIOS - skipped.",
                    )
                    .to_owned(),
                );
            } else {
                self.pl1_w = l.pl1_w;
                self.pl2_w = l.pl2_w;
                self.tau_s = l.tau_s;
                if self.limits_changed() {
                    self.apply_limits();
                    messages.push(std::mem::take(&mut self.status));
                }
            }
        }
        if let Some(w) = profile.pl4_w {
            self.pl4_w = w;
            if self.pl4_changed() {
                self.apply_limits();
                messages.push(std::mem::take(&mut self.status));
            }
        }
        self.load_offsets(profile);
        if self.voltages_changed() {
            self.apply_voltages();
            messages.push(std::mem::take(&mut self.status));
        }
        if let Some(a) = profile.iccmax_a {
            self.iccmax_a = a;
            if self.iccmax_changed() {
                self.apply_iccmax();
                messages.push(std::mem::take(&mut self.status));
            }
        }
        if let Some(r) = profile.p_ratios {
            self.p_ratios = r;
        }
        if let Some(r) = profile.e_ratios {
            self.e_ratios = r;
        }
        if let Some(state) = self.state.clone() {
            if self.ratios_changed(&state) {
                self.apply_ratios();
                messages.push(std::mem::take(&mut self.status));
            }
        }
        messages
    }

    /// Stosuje zapisany profil i ustawia komunikat. Zwraca false, gdy
    /// profilu nie dało się zastosować (brak profilu, inny procesor).
    fn apply_named_profile(&mut self, name: &str) -> bool {
        let Some(profile) = self.profiles.profiles.get(name).cloned() else {
            self.status = crate::trf!("Nie ma profilu „{name}”.", "There is no profile “{name}”.");
            return false;
        };
        if let Err(e) = self.check_cpu(&profile) {
            self.status = crate::trf!(
                "Profil „{name}” nie został zastosowany: {e}.",
                "Profile “{name}” was not applied: {e}."
            );
            return false;
        }
        let messages = self.apply_profile(&profile);
        self.status = if messages.is_empty() {
            crate::trf!(
                "Profil „{name}”: procesor ma już te ustawienia.",
                "Profile “{name}”: the CPU already has these settings."
            )
        } else {
            crate::trf!("Profil „{name}”: {}", "Profile “{name}”: {}", messages.join(" "))
        };
        crate::profile_log::record(crate::profile_log::Kind::Cpu, name);
        true
    }

    /// Ręczna zmiana ustawień procesora trafia do dziennika profili (awarie a profile).
    fn log_manual(&self) {
        let name = crate::trf!(
            "własne ustawienia (PL1 {:.0} W, PL2 {:.0} W)",
            "custom settings (PL1 {:.0} W, PL2 {:.0} W)",
            self.pl1_w,
            self.pl2_w
        );
        crate::profile_log::record(crate::profile_log::Kind::Cpu, &name);
    }

    /// Przy starcie programu stosuje profil startowy. Jeśli poprzednie takie
    /// zastosowanie skończyło się zawieszeniem albo restartem w ciągu minuty,
    /// stosowanie przy starcie wyłącza się samo.
    fn auto_apply_on_start(&mut self) {
        let Some(name) = self.profiles.startup_profile().map(|(n, _)| n.to_owned()) else {
            return;
        };
        if self.driver.is_err() || self.state.is_none() {
            return;
        }
        let Some(marker) = cpu_profiles::pending_marker() else {
            return;
        };
        if marker.exists() {
            let _ = std::fs::remove_file(&marker);
            self.profiles.set_startup(None);
            let _ = self.profiles.save();
            self.status = crate::trf!(
                "Stosowanie profilu „{name}” przy starcie zostało wyłączone: po poprzednim zastosowaniu program nie przepracował minuty (zawieszenie albo restart). Procesor działa na ustawieniach z BIOS-u.",
                "Applying profile “{name}” at startup has been turned off: after the previous apply the program did not stay up for a minute (freeze or restart). The CPU runs the BIOS settings."
            );
            return;
        }
        if let Some(Err(e)) = self.profiles.profiles.get(&name).map(|p| self.check_cpu(p)) {
            self.status = crate::trf!(
                "Profil startowy „{name}” nie został zastosowany: {e}.",
                "Startup profile “{name}” was not applied: {e}."
            );
            return;
        }
        let _ = std::fs::write(&marker, b"");
        let applied = self.apply_named_profile(&name);
        self.status = crate::trf!(
            "Przy starcie: {}",
            "At startup: {}",
            std::mem::take(&mut self.status)
        );
        if applied {
            // Po minucie stabilnej pracy uznajemy ustawienia za bezpieczne.
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(cpu_profiles::GRACE_SECS));
                let _ = std::fs::remove_file(marker);
            });
        } else {
            let _ = std::fs::remove_file(&marker);
        }
    }

    fn save_profiles(&mut self) -> bool {
        match self.profiles.save() {
            Ok(()) => true,
            Err(e) => {
                self.status = crate::trf!(
                    "Nie udało się zapisać profili: {e}.",
                    "Could not save the profiles: {e}."
                );
                false
            }
        }
    }

    /// Sekcja "Profile". Zwraca nazwę profilu do zastosowania po kliknięciu
    /// "Zastosuj profil".
    fn profile_section(&mut self, ui: &mut egui::Ui, state: &State) -> Option<String> {
        use crate::i18n::tr;
        let mut apply = None;
        theme::heading(ui, Icon::Save, tr("Profile", "Profiles"));

        let names: Vec<String> = self.profiles.profiles.keys().cloned().collect();
        if !names.contains(&self.selected) {
            self.selected = names.first().cloned().unwrap_or_default();
        }
        if names.is_empty() {
            ui.label(
                RichText::new(tr(
                    "Nie ma jeszcze zapisanych profili. Ustaw wartości w polach powyżej, wpisz nazwę i kliknij „Zapisz bieżące jako profil”.",
                    "There are no saved profiles yet. Set the values in the fields above, enter a name and click “Save current as profile”.",
                ))
                .color(muted()),
            );
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let before = self.selected.clone();
                egui::ComboBox::from_id_salt("intel_cpu_profile")
                    .selected_text(self.selected.as_str())
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for name in &names {
                            let label = if self.profiles.startup.as_deref() == Some(name) {
                                crate::trf!("{name} (przy starcie)", "{name} (at startup)")
                            } else {
                                name.clone()
                            };
                            ui.selectable_value(&mut self.selected, name.clone(), label);
                        }
                    });
                if self.selected != before {
                    self.confirm_delete = false;
                    self.name_edit = self.selected.clone();
                }
                if theme::primary_button(
                    ui,
                    Some(Icon::Check),
                    tr("Zastosuj profil", "Apply profile"),
                    self.armed,
                )
                .on_hover_text(tr(
                    "Zapisuje do procesora te ustawienia profilu, które różnią się od obecnych.",
                    "Writes to the CPU those profile settings that differ from the current ones.",
                ))
                .clicked()
                {
                    self.confirm_delete = false;
                    apply = Some(self.selected.clone());
                }
                if ui
                    .button(tr("Wczytaj do pól", "Load into fields"))
                    .on_hover_text(tr(
                        "Wpisuje wartości profilu w pola „Nowa wartość” bez zapisu do procesora - potem można je poprawić i zastosować przyciskami sekcji.",
                        "Puts the profile's values into the “New value” fields without writing to the CPU - you can then adjust them and apply with the section buttons.",
                    ))
                    .clicked()
                {
                    self.confirm_delete = false;
                    if let Some(profile) = self.profiles.profiles.get(&self.selected).cloned() {
                        self.status = match self.check_cpu(&profile) {
                            Err(e) => crate::trf!(
                                "Profil „{}” nie został wczytany: {e}.",
                                "Profile “{}” was not loaded: {e}.",
                                self.selected
                            ),
                            Ok(()) => {
                                self.load_into_fields(&profile);
                                crate::trf!(
                                    "Wczytano profil „{}” do pól. Do procesora trafi po kliknięciu „Zastosuj” w sekcjach.",
                                    "Profile “{}” loaded into the fields. It reaches the CPU after you click “Apply” in the sections.",
                                    self.selected
                                )
                            }
                        };
                    }
                }
                let delete_label = if self.confirm_delete {
                    tr("Potwierdź usunięcie", "Confirm delete")
                } else {
                    tr("Usuń", "Delete")
                };
                let delete = egui::Button::new(if self.confirm_delete {
                    RichText::new(delete_label).color(hot())
                } else {
                    RichText::new(delete_label)
                });
                if ui.add(delete).clicked() {
                    if self.confirm_delete {
                        let name = self.selected.clone();
                        self.confirm_delete = false;
                        if self.profiles.delete(&name) && self.save_profiles() {
                            self.status =
                                crate::trf!("Usunięto profil „{name}”.", "Profile “{name}” deleted.");
                        }
                    } else {
                        self.confirm_delete = true;
                    }
                }
            });
            if let Some(profile) = self.profiles.profiles.get(&self.selected) {
                ui.label(RichText::new(profile.summary()).size(11.5).color(muted()));
                if let Err(e) = self.check_cpu(profile) {
                    ui.label(RichText::new(crate::trf!("Uwaga: {e}.", "Note: {e}.")).size(11.5).color(warn()));
                }
            }
        }

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(tr("Nazwa:", "Name:"));
            ui.add(
                egui::TextEdit::singleline(&mut self.name_edit)
                    .char_limit(cpu_profiles::NAME_MAX)
                    .desired_width(220.0),
            );
            let typed = self.name_edit.trim().to_owned();
            let exists = self.profiles.profiles.contains_key(&typed);
            let save_label = if exists {
                tr("Nadpisz profil", "Overwrite profile")
            } else {
                tr("Zapisz bieżące jako profil", "Save current as profile")
            };
            if theme::primary_button(ui, Some(Icon::Save), save_label, !typed.is_empty())
                .on_hover_text(tr(
                    "Zapisuje wartości z pól „Nowa wartość” wszystkich sekcji: limity mocy, offsety napięcia, Core IccMax i mnożniki turbo.",
                    "Saves the “New value” fields of all sections: power limits, voltage offsets, Core IccMax and turbo ratios.",
                ))
                .clicked()
            {
                self.confirm_delete = false;
                let profile = self.current_profile(state);
                match self.profiles.store(&typed, profile) {
                    Err(e) => self.status = e,
                    Ok(name) => {
                        if self.save_profiles() {
                            self.status = if exists {
                                crate::trf!("Nadpisano profil „{name}”.", "Profile “{name}” overwritten.")
                            } else {
                                crate::trf!("Zapisano profil „{name}”.", "Profile “{name}” saved.")
                            };
                        }
                        self.selected = name;
                    }
                }
            }
            let can_rename = !self.selected.is_empty() && !typed.is_empty() && !exists;
            if ui
                .add_enabled(can_rename, egui::Button::new(tr("Zmień nazwę wybranego", "Rename selected")))
                .clicked()
            {
                self.confirm_delete = false;
                let old = self.selected.clone();
                match self.profiles.rename(&old, &typed) {
                    Err(e) => self.status = e,
                    Ok(new) => {
                        if self.save_profiles() {
                            self.status = crate::trf!(
                                "Zmieniono nazwę profilu „{old}” na „{new}”.",
                                "Profile “{old}” renamed to “{new}”."
                            );
                        }
                        self.selected = new;
                    }
                }
            }
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(tr("Przy starcie Windows stosuj:", "Apply at Windows startup:"));
            let none = tr("żaden profil", "no profile");
            let mut startup = self.profiles.startup.clone();
            egui::ComboBox::from_id_salt("intel_cpu_startup_profile")
                .selected_text(startup.as_deref().unwrap_or(none))
                .width(220.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut startup, None, none);
                    for name in &names {
                        ui.selectable_value(&mut startup, Some(name.clone()), name.as_str());
                    }
                });
            if startup != self.profiles.startup {
                self.confirm_delete = false;
                self.profiles.set_startup(startup.as_deref());
                if self.save_profiles() {
                    self.status = match &self.profiles.startup {
                        None => tr(
                            "Wyłączono stosowanie profilu przy starcie.",
                            "Applying a profile at startup turned off.",
                        )
                        .to_owned(),
                        Some(name) if crate::autostart::is_enabled() => crate::trf!(
                            "Profil „{name}” będzie stosowany przy każdym starcie Windows.",
                            "Profile “{name}” will be applied at every Windows startup."
                        ),
                        Some(name) => crate::trf!(
                            "Profil „{name}” będzie stosowany przy każdym uruchomieniu programu. Aby działo się to przy starcie Windows, włącz „Uruchamiaj z Windows” w zakładce OPTIONS.",
                            "Profile “{name}” will be applied every time the program starts. To make that happen at Windows startup, turn on “Start with Windows” in the OPTIONS tab."
                        ),
                    };
                }
            }
        });

        ui.add_space(6.0);
        theme::info(
            ui,
            tr(
                "Profil zapamiętuje wartości z pól „Nowa wartość” (limity mocy, offsety napięcia, Core IccMax, mnożniki turbo); sekcje, których procesor nie pozwala odczytać, są pomijane. „Zastosuj profil” zapisuje do procesora tylko to, co się różni. Profil startowy jest stosowany przy każdym uruchomieniu programu - przy starcie Windows, gdy w OPTIONS włączone jest „Uruchamiaj z Windows” (program startuje wtedy z uprawnieniami administratora). Jeśli w ciągu minuty po takim zastosowaniu komputer się zawiesi albo zrestartuje, stosowanie przy starcie wyłączy się samo. Profil zapisany na innym procesorze nie jest stosowany.",
                "A profile remembers the “New value” fields (power limits, voltage offsets, Core IccMax, turbo ratios); sections the CPU does not allow reading are skipped. “Apply profile” writes to the CPU only what differs. The startup profile is applied every time the program starts - at Windows startup when “Start with Windows” is on in OPTIONS (the program then starts with administrator rights). If the computer freezes or restarts within a minute after such an apply, applying at startup turns itself off. A profile saved on a different processor is not applied.",
            ),
        );
        apply
    }
}
