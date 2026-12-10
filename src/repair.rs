//! Naprawa po programach do "optymalizacji": wykrywa ustawienia Windows
//! zmienione przez popularne paczki poprawek, które według dokumentacji
//! Microsoftu szkodzą, nic nie robią albo służą tylko do debugowania, i
//! przywraca im wartości domyślne. Poprzednie wartości trafiają do pliku
//! `repair-backup.json` obok programu.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};

use crate::i18n::tr;
use crate::theme::{accent, muted, warn};

/// Ustawienie odbiegające od domyślnego.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub key: &'static str,
    pub name: String,
    /// Wartość znaleziona w systemie.
    pub current: String,
    /// Co zrobi naprawa.
    pub default: String,
    pub why: &'static str,
    /// Naprawa działa po restarcie komputera.
    pub restart: bool,
}

/// Opcje rozruchu (BCD) opisane przez Microsoft jako służące do debugowania.
pub const BCD_OPTIONS: [&str; 4] = ["useplatformclock", "useplatformtick", "disabledynamictick", "tscsyncpolicy"];

/// Opcje z `BCD_OPTIONS` obecne w wyniku `bcdedit /enum {current}`, z
/// wartościami. Nazwy opcji nie są tłumaczone przez Windows.
pub fn bcd_values(output: &str) -> Vec<(&'static str, String)> {
    let mut found = Vec::new();
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else { continue };
        if let Some(option) = BCD_OPTIONS.iter().find(|o| o.eq_ignore_ascii_case(name)) {
            found.push((*option, parts.collect::<Vec<_>>().join(" ")));
        }
    }
    found
}

fn bcd_why(option: &str) -> &'static str {
    match option {
        "useplatformclock" => tr(
            "Wymusza zegar HPET jako licznik czasu systemu. Microsoft opisuje tę opcję jako służącą tylko do debugowania; wymuszony HPET spowalnia odczyt czasu.",
            "Forces the HPET clock as the system time counter. Microsoft describes this option as for debugging only; a forced HPET slows down reading the time.",
        ),
        "useplatformtick" => tr(
            "Wymusza zegar platformy jako źródło taktu systemu. Opcja tylko do debugowania według Microsoftu.",
            "Forces the platform clock as the system tick source. A debugging-only option according to Microsoft.",
        ),
        "disabledynamictick" => tr(
            "Wyłącza usypianie taktu zegara w bezczynności. Opcja tylko do debugowania według Microsoftu; nie ma pomiarów korzyści, a procesor rzadziej wchodzi w stany oszczędzania.",
            "Turns off stopping the clock tick when idle. A debugging-only option according to Microsoft; there are no measurements of a benefit, and the processor enters power saving states less often.",
        ),
        _ => tr(
            "Zmienia sposób synchronizacji licznika TSC między rdzeniami. Opcja tylko do debugowania według Microsoftu.",
            "Changes how the TSC counter is synchronised between cores. A debugging-only option according to Microsoft.",
        ),
    }
}

/// Czy wartość Win32PrioritySeparation pochodzi z cudzej paczki poprawek:
/// inna niż domyślna Windows (2) i niż ustawiane przez ten program (0x28,
/// w starszych wersjach 0x26).
pub fn odd_priority(value: u32) -> bool {
    !matches!(value, 2 | 0x26 | 0x28)
}

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::tune::reg::{self, HKLM};

    const MULTIMEDIA: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
    const PRIORITY: &str = r"SYSTEM\CurrentControlSet\Control\PriorityControl";
    const MEMORY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
    const TCPIP6: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters";
    const KERNEL: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel";
    const CI_CONFIG: &str = r"SYSTEM\CurrentControlSet\Control\CI\Config";
    /// Podgrupa procesora i ustawienie „wyłącz bezczynność procesora” (IDLEDISABLE).
    const SUB_PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
    const IDLE_DISABLE: &str = "5d76a2ca-e8c0-402f-a133-2158492d58ad";

    /// Uruchamia program systemowy bez okna konsoli i zwraca jego wynik.
    fn run(program: &str, args: &[&str]) -> Result<String, String> {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new(program)
            .args(args)
            .creation_flags(0x0800_0000)
            .output()
            .map_err(|e| format!("{program}: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if out.status.success() {
            Ok(text)
        } else {
            Err(format!("{program}: {}", text.trim().lines().last().unwrap_or("błąd")))
        }
    }

    fn dword(key: &'static str, name: &str, path: &str, value: &str, bad: impl Fn(u32) -> bool, default: Option<u32>, why: &'static str, restart: bool) -> Option<Finding> {
        let v = reg::get_dword(HKLM, path, value)?;
        bad(v).then(|| Finding {
            key,
            name: name.to_owned(),
            current: format!("{value} = {v} (0x{v:X})"),
            default: match default {
                Some(d) => crate::trf!("ustawi {value} = {d}", "sets {value} = {d}"),
                None => crate::trf!("usunie wpis {value}", "removes the {value} entry"),
            },
            why,
            restart,
        })
    }

    pub fn scan() -> Vec<Finding> {
        let mut out = Vec::new();
        if let Ok(text) = run("bcdedit", &["/enum", "{current}"]) {
            for (option, value) in bcd_values(&text) {
                out.push(Finding {
                    key: option,
                    name: crate::trf!("Opcja rozruchu {option}", "Boot option {option}"),
                    current: format!("{option} = {value}"),
                    default: crate::trf!("usunie opcję {option} z konfiguracji rozruchu", "removes the {option} option from the boot configuration"),
                    why: bcd_why(option),
                    restart: true,
                });
            }
        }
        out.extend(dword(
            "throttling",
            "NetworkThrottlingIndex",
            MULTIMEDIA,
            "NetworkThrottlingIndex",
            |v| v != 10,
            Some(10),
            tr(
                "Paczki poprawek ustawiają tu 0xFFFFFFFF \"dla niższego pingu\". Jedyny opublikowany pomiar pokazuje dłuższe procedury sterownika sieci niż przy domyślnej wartości 10.",
                "Tweak packs set 0xFFFFFFFF here \"for lower ping\". The only published measurement shows longer network driver routines than with the default value of 10.",
            ),
            true,
        ));
        out.extend(dword(
            "responsiveness",
            "SystemResponsiveness",
            MULTIMEDIA,
            "SystemResponsiveness",
            |v| v != 20,
            Some(20),
            tr(
                "Udział procesora zostawiany zadaniom w tle przez harmonogram multimediów. Wartości poniżej 10 Windows zamienia na 20, powyżej 50 psują rejestrację dźwięku, a 100 wyłącza harmonogram. Pomiarów korzyści w grach nie ma.",
                "The processor share the multimedia scheduler leaves to background tasks. Windows turns values below 10 into 20, values above 50 break audio registration and 100 turns the scheduler off. There are no measurements of a benefit in games.",
            ),
            true,
        ));
        out.extend(dword(
            "priority",
            "Win32PrioritySeparation",
            PRIORITY,
            "Win32PrioritySeparation",
            odd_priority,
            Some(2),
            tr(
                "Podział czasu procesora między program na pierwszym planie a resztę. Windows czyta tylko 6 najmłodszych bitów, więc duże \"magiczne\" wartości z paczek poprawek to inne zapisy zwykłych ustawień.",
                "How processor time is split between the foreground program and the rest. Windows reads only the lowest 6 bits, so the large \"magic\" values from tweak packs are other spellings of ordinary settings.",
            ),
            false,
        ));
        for value in ["FeatureSettingsOverride", "FeatureSettingsOverrideMask"] {
            out.extend(dword(
                if value.ends_with("Mask") { "mitigations_mask" } else { "mitigations" },
                value,
                MEMORY,
                value,
                |_| true,
                None,
                tr(
                    "Wyłącza zabezpieczenia procesora przed atakami Spectre i Meltdown. Na nowych procesorach różnica wydajności jest w granicach błędu pomiaru, a część systemów anti-cheat wymaga tych zabezpieczeń.",
                    "Turns off the processor protections against Spectre and Meltdown attacks. On new processors the performance difference is within measurement error, and some anti-cheat systems require these protections.",
                ),
                true,
            ));
        }
        out.extend(dword(
            "ipv6",
            "IPv6 (DisabledComponents)",
            TCPIP6,
            "DisabledComponents",
            |v| v == 0xFF,
            None,
            tr(
                "Wartość 0xFF wyłącza IPv6. Microsoft tego nie zaleca, bo część składników Windows może przestać działać; na opóźnienia w grach nie ma to wpływu.",
                "The value 0xFF turns IPv6 off. Microsoft advises against it because some Windows components may stop working; it has no effect on latency in games.",
            ),
            true,
        ));
        out.extend(dword(
            "blocklist",
            tr("Lista zablokowanych sterowników Windows", "Windows vulnerable driver blocklist"),
            CI_CONFIG,
            "VulnerableDriverBlocklistEnable",
            |v| v == 0,
            Some(1),
            tr(
                "Windows blokuje sterowniki ze znanymi lukami, przez które inny program może przejąć jądro systemu. Poradniki wyłączają tę listę, żeby działały narzędzia zapisujące wprost do sprzętu (np. zmiana moderacji przerwań USB). Dla opóźnień w grach nie ma to znaczenia, a obniża bezpieczeństwo. Po włączeniu starsze narzędzia używające takich sterowników (np. WinRing0) mogą przestać działać.",
                "Windows blocks drivers with known holes through which another program can take over the system kernel. Guides turn this list off so that tools writing straight to hardware work (e.g. changing USB interrupt moderation). It does not matter for latency in games and it lowers security. After turning it on, older tools that use such drivers (e.g. WinRing0) may stop working.",
            ),
            true,
        ));
        out.extend(dword(
            "paging_executive",
            "DisablePagingExecutive",
            MEMORY,
            "DisablePagingExecutive",
            |v| v == 1,
            Some(0),
            tr(
                "Zabrania przenoszenia kodu jądra do pliku stronicowania. Ustawienie z czasów Windows Server 2003; przy dzisiejszej ilości pamięci nic nie zmienia i nie ma pomiarów korzyści.",
                "Forbids moving kernel code to the page file. A setting from the Windows Server 2003 era; with today's amounts of memory it changes nothing and there are no measurements of a benefit.",
            ),
            true,
        ));
        out.extend(dword(
            "global_timer",
            "GlobalTimerResolutionRequests",
            KERNEL,
            "GlobalTimerResolutionRequests",
            |v| v == 1,
            None,
            tr(
                "Przywraca stare zachowanie, w którym jeden program podnosi dokładność zegara wszystkim. Poprawia tylko dokładność usypiania wątków; pomiarów lepszych czasów klatek nie ma, a autorzy narzędzia i badacze zegara Windows odradzają to poza testami. Gry same proszą o dokładny zegar.",
                "Restores the old behaviour in which one program raises the timer resolution for everyone. It only improves thread sleep precision; there are no measurements of better frame times, and the tool's authors and Windows timer researchers advise against it outside testing. Games ask for a precise timer themselves.",
            ),
            true,
        ));
        out.extend(dword(
            "thread_dpc",
            "ThreadDpcEnable",
            KERNEL,
            "ThreadDpcEnable",
            |v| v == 0,
            None,
            tr(
                "Wyłącza wątkowe procedury DPC. Microsoft opisuje to jako opcję do debugowania: wątkowe DPC istnieją po to, żeby zmniejszać opóźnienia, a sterowniki sieci i USB i tak ich nie używają.",
                "Turns off threaded DPCs. Microsoft describes this as a debugging option: threaded DPCs exist to reduce latency, and network and USB drivers do not use them anyway.",
            ),
            true,
        ));
        // Wyłączona bezczynność procesora zostawiona na stałe w planie zasilania.
        {
            use crate::tune::power::{self, Guid};
            if power::read_ac(&Guid::parse(SUB_PROCESSOR), &Guid::parse(IDLE_DISABLE)) == Some(1) {
                out.push(Finding {
                    key: "idle_disable",
                    name: tr("Wyłączona bezczynność procesora (IDLEDISABLE)", "Processor idle disabled (IDLEDISABLE)").to_owned(),
                    current: tr("włączone w aktywnym planie zasilania", "on in the active power plan").to_owned(),
                    default: tr("przywróci stany bezczynności w aktywnym planie", "restores idle states in the active plan").to_owned(),
                    why: tr(
                        "Każdy rdzeń kręci pustą pętlę zamiast zasypiać: procesor stale pobiera pełną moc, grzeje się i traci taktowanie turbo. Jedyny kontrolowany test w grach nie pokazał różnicy w czasach klatek.",
                        "Every core spins an empty loop instead of sleeping: the processor draws full power all the time, runs hot and loses turbo clock speed. The only controlled test in games showed no difference in frame times.",
                    ),
                    restart: false,
                });
            }
        }
        // Automatyczne strojenie okna TCP: nazwy poziomów nie są tłumaczone.
        if let Ok(level) = crate::tune::powershell("(Get-NetTCPSetting -SettingName Internet -ErrorAction Stop).AutoTuningLevelLocal") {
            let level = level.trim().to_owned();
            if !level.is_empty() && !level.eq_ignore_ascii_case("normal") {
                out.push(Finding {
                    key: "autotuning",
                    name: tr("Automatyczne strojenie okna TCP", "TCP window auto-tuning").to_owned(),
                    current: crate::trf!("poziom: {level}", "level: {level}"),
                    default: tr("ustawi poziom normal", "sets the level to normal").to_owned(),
                    why: tr(
                        "Wyłączone strojenie ogranicza okno odbioru do 64 KB. Według Microsoftu łącze 1 Gb/s przy opóźnieniu 10 ms zwalnia wtedy do około 51 Mb/s; pingu to nie obniża.",
                        "With tuning off the receive window is limited to 64 KB. According to Microsoft a 1 Gb/s link with 10 ms latency then slows to about 51 Mb/s; it does not lower ping.",
                    ),
                    restart: false,
                });
            }
        }
        out
    }

    /// Zapisuje poprzednią wartość do pliku obok programu.
    fn record(f: &Finding) {
        let Some(path) = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("repair-backup.json"))) else { return };
        let mut all: Vec<serde_json::Value> =
            std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        all.push(serde_json::json!({ "key": f.key, "name": f.name, "was": f.current, "unix": unix }));
        if let Ok(text) = serde_json::to_string_pretty(&all) {
            let _ = std::fs::write(path, text);
        }
    }

    pub fn fix(f: &Finding) -> Result<(), String> {
        record(f);
        match f.key {
            "throttling" => reg::set_dword(HKLM, MULTIMEDIA, "NetworkThrottlingIndex", Some(10)),
            "responsiveness" => {
                reg::set_dword(HKLM, MULTIMEDIA, "SystemResponsiveness", Some(20))?;
                // Kopia sprzed zmiany zrobionej starszą wersją programu nie
                // może już przywrócić cudzej wartości.
                crate::tune::forget("responsiveness");
                Ok(())
            }
            "priority" => reg::set_dword(HKLM, PRIORITY, "Win32PrioritySeparation", Some(2)),
            "mitigations" => reg::set_dword(HKLM, MEMORY, "FeatureSettingsOverride", None),
            "mitigations_mask" => reg::set_dword(HKLM, MEMORY, "FeatureSettingsOverrideMask", None),
            "ipv6" => reg::set_dword(HKLM, TCPIP6, "DisabledComponents", None),
            "blocklist" => reg::set_dword(HKLM, CI_CONFIG, "VulnerableDriverBlocklistEnable", Some(1)),
            "paging_executive" => reg::set_dword(HKLM, MEMORY, "DisablePagingExecutive", Some(0)),
            "global_timer" => reg::set_dword(HKLM, KERNEL, "GlobalTimerResolutionRequests", None),
            "thread_dpc" => reg::set_dword(HKLM, KERNEL, "ThreadDpcEnable", None),
            "idle_disable" => {
                use crate::tune::power::{self, Guid};
                power::write_ac(&Guid::parse(SUB_PROCESSOR), &Guid::parse(IDLE_DISABLE), 0)
            }
            "autotuning" => run("netsh", &["interface", "tcp", "set", "global", "autotuninglevel=normal"]).map(|_| ()),
            option if BCD_OPTIONS.contains(&option) => run("bcdedit", &["/deletevalue", "{current}", option]).map(|_| ()),
            other => Err(format!("{other}?")),
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use super::Finding;
    pub fn scan() -> Vec<Finding> {
        Vec::new()
    }
    pub fn fix(_: &Finding) -> Result<(), String> {
        Err("Windows only".to_owned())
    }
}

pub use sys::{fix, scan};

#[derive(Default)]
struct State {
    busy: bool,
    findings: Option<Vec<Finding>>,
    errors: Vec<String>,
    fixed: usize,
}

/// Sekcja na stronie System zakładki Tune.
#[derive(Default)]
pub struct Panel {
    state: Arc<Mutex<State>>,
}

impl Panel {
    /// Przegląd (i naprawa wybranych pozycji) w tle - bcdedit i PowerShell
    /// trwają kilka sekund.
    fn run(&self, ctx: &egui::Context, to_fix: Vec<Finding>) {
        let state = self.state.clone();
        if let Ok(mut s) = state.lock() {
            s.busy = true;
            s.errors.clear();
        }
        let ctx = ctx.clone();
        crate::spawn("repair", move || {
            let mut errors = Vec::new();
            let mut fixed = 0;
            for f in &to_fix {
                match fix(f) {
                    Ok(()) => fixed += 1,
                    Err(e) => errors.push(format!("{}: {e}", f.name)),
                }
            }
            let findings = scan();
            if let Ok(mut s) = state.lock() {
                s.busy = false;
                s.findings = Some(findings);
                s.errors = errors;
                s.fixed = fixed;
            }
            ctx.request_repaint();
        });
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, elevated: bool) {
        ui.add_space(10.0);
        ui.label(RichText::new(tr("Naprawa po programach do \"optymalizacji\"", "Repair after \"optimizer\" programs")).strong().color(accent()));
        ui.label(
            RichText::new(tr(
                "Sprawdza ustawienia Windows, które zmieniają popularne paczki poprawek, a które według dokumentacji Microsoftu szkodzą, nic nie robią albo służą tylko do debugowania: opcje rozruchu zegara, NetworkThrottlingIndex, SystemResponsiveness, Win32PrioritySeparation, wyłączone zabezpieczenia procesora, wyłączona lista zablokowanych sterowników, globalny zegar, wyłączona bezczynność procesora, wyłączone IPv6 i strojenie TCP. Niczego nie zmienia, dopóki nie klikniesz przywrócenia; poprzednie wartości zapisuje w pliku repair-backup.json obok programu.",
                "Checks the Windows settings that popular tweak packs change and that, according to Microsoft's documentation, do harm, do nothing or are meant for debugging only: clock boot options, NetworkThrottlingIndex, SystemResponsiveness, Win32PrioritySeparation, disabled processor protections, the disabled vulnerable driver blocklist, the global timer, disabled processor idle, disabled IPv6 and TCP tuning. Nothing is changed until you click restore; the previous values are saved to repair-backup.json next to the program.",
            ))
            .small()
            .color(muted()),
        );
        let (busy, findings, errors, fixed) = match self.state.lock() {
            Ok(s) => (s.busy, s.findings.clone(), s.errors.clone(), s.fixed),
            Err(_) => return,
        };
        let mut to_fix: Option<Vec<Finding>> = None;
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, egui::Button::new(tr("Sprawdź", "Check"))).clicked() {
                to_fix = Some(Vec::new());
            }
            if busy {
                ui.spinner();
                ui.label(tr("Sprawdzam...", "Checking..."));
            }
            if let Some(list) = findings.as_ref().filter(|l| l.len() > 1 && !busy) {
                if ui.add_enabled(elevated, egui::Button::new(tr("Przywróć wszystkie domyślne", "Restore all defaults"))).clicked() {
                    to_fix = Some(list.clone());
                }
            }
        });
        if !elevated {
            ui.label(RichText::new(tr("Przywracanie wymaga uruchomienia programu jako administrator.", "Restoring needs the program to run as administrator.")).color(warn()));
        }
        if fixed > 0 && !busy {
            ui.label(RichText::new(crate::trf!("Przywrócono: {fixed}.", "Restored: {fixed}.")).color(accent()));
        }
        for e in &errors {
            ui.label(RichText::new(e).color(warn()));
        }
        match &findings {
            Some(list) if list.is_empty() => {
                ui.label(tr("Nic do naprawy - sprawdzane ustawienia mają wartości domyślne.", "Nothing to repair - the checked settings have their default values."));
            }
            Some(list) => {
                egui::Grid::new("repair_grid").num_columns(3).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
                    for f in list {
                        ui.label(RichText::new(&f.name).strong()).on_hover_text(f.why);
                        ui.label(&f.current).on_hover_text(f.why);
                        ui.horizontal(|ui| {
                            let button = ui.add_enabled(elevated && !busy, egui::Button::new(tr("Przywróć domyślne", "Restore default"))).on_hover_text(&f.default);
                            if button.clicked() {
                                to_fix = Some(vec![f.clone()]);
                            }
                            if f.restart {
                                ui.label(RichText::new(tr("po restarcie", "after a restart")).small().color(muted()));
                            }
                        });
                        ui.end_row();
                    }
                });
            }
            None => {}
        }
        if let Some(list) = to_fix {
            self.run(ui.ctx(), list);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bcd_parsing() {
        let text = "Windows Boot Loader\r\n-------------------\r\nidentifier              {current}\r\ndevice                  partition=C:\r\npath                    \\WINDOWS\\system32\\winload.efi\r\ndescription             Windows 11\r\nnx                      OptIn\r\nuseplatformclock        Yes\r\ndisabledynamictick      Yes\r\nbootmenupolicy          Standard\r\nhypervisorlaunchtype    Auto\r\ntscsyncpolicy           Enhanced\r\n";
        assert_eq!(
            bcd_values(text),
            vec![("useplatformclock", "Yes".to_owned()), ("disabledynamictick", "Yes".to_owned()), ("tscsyncpolicy", "Enhanced".to_owned())]
        );
        // Czysta konfiguracja i przetłumaczone wartości.
        assert!(bcd_values("identifier {current}\nnx OptIn\n").is_empty());
        assert_eq!(bcd_values("UsePlatformTick   Tak\n"), vec![("useplatformtick", "Tak".to_owned())]);
        // Nazwa opcji musi być pierwszym słowem wiersza.
        assert!(bcd_values("description  useplatformclock test\n").is_empty());
    }

    #[test]
    fn priority_values() {
        assert!(!odd_priority(2));
        assert!(!odd_priority(0x26));
        assert!(!odd_priority(0x28));
        assert!(odd_priority(0x2A));
        assert!(odd_priority(0xFFFF_3F91));
    }

    /// Przegląd tego komputera (tylko odczyt):
    /// `cargo test repair_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn repair_live() {
        for f in scan() {
            eprintln!("{} | {} | {} | restart {}", f.name, f.current, f.default, f.restart);
        }
    }
}
