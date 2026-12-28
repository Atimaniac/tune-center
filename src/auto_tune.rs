//! Strona Auto Tune w zakładce TUNE: przegląd całego systemu jednym
//! kliknięciem.
//!
//! Zbiera w jednym miejscu to, co program już umie sprawdzić i zmienić:
//! - pozycje strony System (`tune`): każda z odczytem stanu, wartością
//!   zalecaną, kopią oryginału w `tune-backup.json` i cofaniem,
//! - ustawienia zepsute przez programy do "optymalizacji" (`repair`),
//! - HAGS (`hags`) - potrzebny do generowania klatek DLSS na kartach RTX 40
//!   i 50,
//! - programy w tle znane z powodowania zacięć, działające teraz
//!   (`hitch_apps`) - tylko informacja, program niczego nie zamyka,
//! - wnioski z ostatnich pomiarów FPS (przyczyny zacięć, tryb wyświetlania,
//!   nakładki).
//!
//! Każda zalecana zmiana ma opis spodziewanego efektu i kosztu. Zmiany
//! sprawdzone (udokumentowane przez Microsoft albo producentów) są
//! zaznaczone od razu, zmiany "do sprawdzenia na własnym sprzęcie" - nie.
//! Program zapamiętuje, co zastosował i kiedy (`auto_tune` w ustawieniach),
//! więc umie to cofnąć i porównać pomiar FPS tej samej gry sprzed zmian
//! z pomiarem po nich - to jest faktyczna różnica na tym komputerze.

use serde::{Deserialize, Serialize};

use crate::fps::Run;
use crate::i18n::tr;
use crate::tune::{Group, Item, State};

/// Co zostało zastosowane przez Auto Tune (w pliku ustawień programu).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Klucze zmienionych pozycji strony System.
    pub tune: Vec<String>,
    /// HAGS przed włączeniem przez Auto Tune (`None` - nie był zmieniany).
    pub hags_before: Option<bool>,
    /// Liczba ustawień przywróconych do domyślnych (naprawa).
    pub repaired: u32,
    /// Kiedy zastosowano zmiany (sekundy od 1970); 0 - nigdy.
    pub at: u64,
    /// Znacznik systemu (`system_stamp`), przy którym zmiany były ostatnio na
    /// miejscu; pusty - jeszcze nie sprawdzano.
    pub system: String,
}

/// Zmiana Auto Tune, której już nie ma w systemie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lost {
    pub key: String,
    pub name: String,
}

const HAGS_KEY: &str = "hags";

/// Zmiany zastosowane przez Auto Tune, które ktoś cofnął poza programem
/// (aktualizacja Windows, nowy sterownik, inny program). Pozycja cofnięta
/// w programie nie ma już kopii oryginału (`in_backup`), więc się nie liczy;
/// pozycji, których nie da się odczytać, nie zgłaszamy.
pub fn lost(items: &[Item], saved: &Saved, hags: Option<bool>, in_backup: &dyn Fn(&str) -> bool) -> Vec<Lost> {
    let mut out: Vec<Lost> = items
        .iter()
        .filter(|i| matches!(i.state, State::Default(_)) && saved.tune.contains(&i.key) && in_backup(&i.key))
        .map(|i| Lost { key: i.key.clone(), name: i.name.clone() })
        .collect();
    if saved.hags_before.is_some() && hags == Some(false) {
        out.push(Lost { key: HAGS_KEY.into(), name: "HAGS".into() });
    }
    out
}

/// Skąd pochodzi zalecenie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Tune,
    Repair,
    Hags,
}

/// Siła zalecenia.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// Ustawienie zepsute przez program do "optymalizacji" - przywrócić.
    Repair,
    /// Sprawdzone, zalecane.
    Recommended,
    /// Do sprawdzenia na własnym sprzęcie (zmierz przed i po).
    Test,
}

impl Tier {
    pub fn label(self) -> &'static str {
        match self {
            Self::Repair => tr("Do naprawy", "To repair"),
            Self::Recommended => tr("Zalecane", "Recommended"),
            Self::Test => tr("Do sprawdzenia", "To try"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Repair => tr(
                "Ustawienie zmienione przez program do \"optymalizacji\", które według dokumentacji Microsoftu szkodzi albo nic nie daje. Auto Tune przywraca wartość domyślną Windows.",
                "A setting changed by an \"optimizer\" program that, according to Microsoft's documentation, does harm or does nothing. Auto Tune restores the Windows default.",
            ),
            Self::Recommended => tr(
                "Zmiana udokumentowana przez Microsoft albo producentów sprzętu. Zaznaczona od razu.",
                "A change documented by Microsoft or hardware makers. Ticked from the start.",
            ),
            Self::Test => tr(
                "Zmiana, której efekt zależy od sprzętu. Nie jest zaznaczona - włącz ją, zmierz grę przed i po (strona FPS) i zostaw, jeśli pomaga.",
                "A change whose effect depends on the hardware. Not ticked - turn it on, measure a game before and after (FPS page) and keep it if it helps.",
            ),
        }
    }
}

/// Jedno zalecenie.
#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    pub source: Source,
    pub key: String,
    pub tier: Tier,
    pub name: String,
    /// Stan teraz.
    pub current: String,
    /// Pełny opis pozycji.
    pub desc: String,
    pub restart: bool,
    pub warning: Option<String>,
    /// Spodziewany efekt i koszt.
    pub effect: &'static str,
    pub cost: &'static str,
}

/// Spodziewany efekt i koszt zmiany pozycji strony System. Liczby to
/// typowe wartości z dokumentacji i testów - faktyczną różnicę na danym
/// komputerze pokazuje porównanie pomiarów FPS przed i po.
pub fn impact(key: &str) -> (&'static str, &'static str) {
    let key = if key.starts_with("msi:") { "msi" } else { key };
    match key {
        "hvci" => (
            tr("FPS: zwykle +2-10 % w grach (Microsoft potwierdza spadek wydajności z włączoną funkcją).", "FPS: usually +2-10 % in games (Microsoft confirms the performance hit with it on)."),
            tr("Słabsza ochrona jądra przed wstrzykiwanym kodem. Restart.", "Weaker protection of the kernel against injected code. Restart."),
        ),
        "vmp" => (
            tr("FPS: kilka % w części gier - bez warstwy wirtualizacji pod systemem.", "FPS: a few % in some games - no virtualization layer under the system."),
            tr("Nie działają WSL 2, Windows Sandbox i podsystem Android. Restart.", "WSL 2, Windows Sandbox and the Android subsystem stop working. Restart."),
        ),
        "nic_moderation" => (
            tr("Gry sieciowe: pakiety obsługiwane od razu - ping niższy o ułamek milisekundy i równiejszy.", "Online games: packets handled at once - ping a fraction of a millisecond lower and steadier."),
            tr("Więcej przerwań procesora przy dużych pobieraniach.", "More processor interrupts during big downloads."),
        ),
        "nic_eee" | "nic_power" => (
            tr("Gry sieciowe: bez skoków pingu, gdy karta sieciowa budzi się z oszczędzania energii.", "Online games: no ping spikes while the network card wakes from power saving."),
            tr("Odrobinę większy pobór energii.", "Slightly higher power draw."),
        ),
        "usb_suspend" => (
            tr("Mysz, pad i słuchawki USB bez opóźnień i zgubionych ruchów po chwili bezczynności portu.", "USB mouse, pad and headset without delays or lost movement after a port was idle."),
            tr("Na laptopie trochę krótsza praca na baterii.", "Slightly shorter battery life on a laptop."),
        ),
        "pcie_aspm" => (
            tr("Karta graficzna i dysk NVMe bez opóźnień przy wybudzaniu łącza PCI Express - mniej mikrozacięć.", "Graphics card and NVMe drive without delays while the PCI Express link wakes - fewer micro-stutters."),
            tr("Kilka watów więcej w spoczynku.", "A few watts more at idle."),
        ),
        "cpu_parking_p" | "cpu_parking_e" => (
            tr("Równiejsze 1% low: rdzenie nie są usypiane, więc gra nie czeka na ich wybudzenie przy nagłym wzroście obciążenia.", "Steadier 1% low: cores are not parked, so the game does not wait for them to wake when the load jumps."),
            tr("Wyższy pobór i temperatura w spoczynku.", "Higher power draw and temperature at idle."),
        ),
        "cpu_perfcheck" => (
            tr("Taktowanie reaguje na obciążenie co 1 ms zamiast co 15-30 ms - krótsze spadki na początku sceny.", "Clocks react to load every 1 ms instead of every 15-30 ms - shorter dips at the start of a scene."),
            tr("Trochę więcej pracy planisty; efekt zależy od procesora - zmierz.", "A bit more scheduler work; the effect depends on the processor - measure."),
        ),
        "nvme_latency" | "nvme_latency2" => (
            tr("Bez opóźnień pierwszego odczytu po bezczynności dysku - mniej zacięć przy wczytywaniu i doczytywaniu tekstur.", "No first-read delay after the drive was idle - fewer hitches while loading and streaming textures."),
            tr("Dysk pobiera więcej energii i jest cieplejszy.", "The drive draws more power and runs warmer."),
        ),
        "ultimate" => (
            tr("Stałe wysokie taktowanie i brak usypiania - równiejsze 1% low, zwłaszcza na laptopie podłączonym do zasilacza.", "Steady high clocks and no sleeping - steadier 1% low, especially on a laptop on its charger."),
            tr("Więcej energii i ciepła; na procesorach X3D bywa gorzej (zobacz ostrzeżenie).", "More power and heat; on X3D processors it can be worse (see the warning)."),
        ),
        "game_mode" => (
            tr("Windows daje grze pierwszeństwo i wstrzymuje aktualizacje oraz powiadomienia w trakcie gry.", "Windows gives the game priority and holds updates and notifications while it runs."),
            tr("Praktycznie żaden.", "Practically none."),
        ),
        "windowed_games" => (
            tr("Gry DirectX 10/11 w oknie bez ramek trafiają na ekran bezpośrednio - niższe opóźnienie i działa G-SYNC (sprawdzisz w wierszu Obraz testu FPS).", "DirectX 10/11 games in a borderless window reach the screen directly - lower latency and G-SYNC works (check the Picture line of the FPS test)."),
            tr("Praktycznie żaden.", "Practically none."),
        ),
        "game_dvr" => (
            tr("Bez nagrywania w tle przez Game Bar - mniej pracy karty i dysku, w części gier kilka % FPS.", "No background recording by Game Bar - less graphics card and drive work, a few % FPS in some games."),
            tr("Nie działa „Nagraj to, co się stało” (Win+Alt+G).", "\"Record what happened\" (Win+Alt+G) stops working."),
        ),
        "mouse_accel" => (
            tr("Ruch myszy 1:1 - ten sam ruch ręki zawsze daje ten sam obrót w grze.", "1:1 mouse movement - the same hand movement always gives the same turn in a game."),
            tr("Inne odczucie kursora na pulpicie (może być potrzebna wyższa czułość).", "The desktop cursor feels different (a higher sensitivity may be needed)."),
        ),
        "sysmain" => (
            tr("Mniej odczytów dysku w tle w trakcie gry.", "Fewer background drive reads while playing."),
            tr("Programy z dysku talerzowego mogą uruchamiać się wolniej.", "Programs on a hard disk may start more slowly."),
        ),
        "nv_vsync" => (
            tr("Z G-SYNC: bez rozrywania obrazu także przy nagłych skokach FPS.", "With G-SYNC: no tearing even when FPS jumps suddenly."),
            tr("Bez limitu klatek poniżej odświeżania dodaje opóźnienie - dlatego idzie w parze z limitem.", "Without a frame cap below the refresh rate it adds latency - that is why it goes with the cap."),
        ),
        "nv_fps_cap" => (
            tr("G-SYNC zostaje aktywny cały czas, a opóźnienie jest niższe niż przy pracy na samym V-Sync.", "G-SYNC stays active all the time and latency is lower than when running into V-Sync."),
            tr("FPS nie przekroczy limitu (kilka klatek poniżej odświeżania).", "FPS will not go above the cap (a few frames below the refresh rate)."),
        ),
        "nv_low_latency" => (
            tr("Niższe opóźnienie wejścia, gdy karta graficzna jest w pełni obciążona (najwyżej 1 klatka w kolejce).", "Lower input latency when the graphics card is fully loaded (at most 1 frame queued)."),
            tr("Gdy hamuje procesor, średni FPS bywa minimalnie niższy.", "When the processor is the limit, average FPS can be marginally lower."),
        ),
        "nv_power" => (
            tr("Karta nie obniża taktowania w lżejszych scenach - równiejsze 1% low.", "The card does not drop its clocks in lighter scenes - steadier 1% low."),
            tr("Wyższy pobór energii, gdy gra działa w tle albo w menu.", "Higher power draw while a game idles in the background or in menus."),
        ),
        "msi" => (
            tr("Krótsze procedury przerwań urządzenia (DPC) - mniej trzasków dźwięku i mikrozacięć (zmierz na stronie Stutter).", "Shorter interrupt routines of the device (DPC) - fewer audio crackles and micro-stutters (measure on the Stutter page)."),
            tr("Rzadko urządzenie przestaje działać po restarcie - wtedy cofnij zmianę.", "Rarely the device stops working after a restart - then undo the change."),
        ),
        "memory_compression" => (
            tr("Mniej pracy procesora na kompresję pamięci (przy 32 GB RAM i więcej).", "Less processor work on memory compression (with 32 GB of RAM or more)."),
            tr("Przy małej ilości RAM więcej stronicowania na dysk. Restart.", "With little RAM, more paging to disk. Restart."),
        ),
        "mouse_background" => (
            tr("Nakładki, nagrywanie i drugie okno gry dostają dane myszy co 3 ms zamiast co 8 ms.", "Overlays, recording and a second game window get mouse data every 3 ms instead of every 8 ms."),
            tr("Odrobinę więcej pracy procesora przy ruchu myszy.", "Slightly more processor work while the mouse moves."),
        ),
        "fth" => (
            tr("Windows nie spowalnia na stałe gier, które kiedyś się zawiesiły.", "Windows does not permanently slow down games that once crashed."),
            tr("Brak automatycznej ochrony pamięci dla często padających programów. Restart.", "No automatic memory protection for programs that crash often. Restart."),
        ),
        "fast_startup" => (
            tr("Sterowniki startują od nowa przy każdym uruchomieniu - mniej dziwnych błędów po aktualizacjach i podkręcaniu.", "Drivers start fresh at every boot - fewer odd problems after updates and overclocking."),
            tr("Start systemu dłuższy o kilka sekund.", "Booting takes a few seconds longer."),
        ),
        "dynamic_lighting" => (
            tr("Windows przestaje sterować podświetleniem w tle - bez konfliktów z zakładką RGB i aplikacjami producentów.", "Windows stops driving lighting in the background - no conflicts with the RGB tab and vendor apps."),
            tr("Brak sterowania RGB z Ustawień Windows.", "No RGB control from Windows Settings."),
        ),
        "priority" => (
            tr("Programy w tle (komunikator głosowy, nagrywanie, dźwięk) szybciej dostają procesor - krótsze opóźnienia poza grą (zmierzone: 99. percentyl reakcji 1,6 -> 1,0 ms).", "Background programs (voice chat, recording, audio) get the processor sooner - shorter delays outside the game (measured: 99th percentile of response 1.6 -> 1.0 ms)."),
            tr("Gra traci 3x dłuższy kwant czasu na pierwszym planie; w pomiarach FPS i 1% low bez zmian.", "The game loses its 3x longer foreground time slice; FPS and 1% low were unchanged in measurements."),
        ),
        "responsiveness" => (
            tr("Mniej czasu procesora zarezerwowanego dla zadań w tle.", "Less processor time reserved for background tasks."),
            tr("Brak pomiarów korzyści.", "No measured benefit."),
        ),
        "mpo" => (
            tr("Bez migotania, czarnych mignięć i zacięć w oknie bez ramek przy części sterowników i kilku monitorach.", "No flicker, black flashes or stutter in a borderless window with some drivers and several monitors."),
            tr("Gry w oknie bez ramek mogą przejść przez kompozycję pulpitu (wyższe opóźnienie) - zostaw włączone, jeśli nie masz tych problemów. Restart.", "Borderless games may go through desktop composition (higher latency) - leave it on if you don't have these problems. Restart."),
        ),
        _ => (
            tr("Zgodnie z opisem pozycji.", "As described for the item."),
            tr("Zobacz opis pozycji.", "See the item's description."),
        ),
    }
}

/// Pozycje strony System, które warto zmienić (stan inny niż zalecany), i
/// te już ustawione. Pozycje nieobsługiwane i nieodczytane są pomijane.
pub fn from_tune(items: &[Item]) -> (Vec<Rec>, Vec<String>) {
    let mut recs = Vec::new();
    let mut done = Vec::new();
    for item in items {
        match &item.state {
            State::Optimized(_) => done.push(item.name.clone()),
            State::Default(current) => {
                // Pozycje wycofane z programu można tylko przywrócić; telemetria
                // NVIDIA to wybór prywatności, nie wydajności.
                if matches!(item.key.as_str(), "responsiveness" | "nv_telemetry") {
                    continue;
                }
                let (effect, cost) = impact(&item.key);
                recs.push(Rec {
                    source: Source::Tune,
                    key: item.key.clone(),
                    tier: if item.group == Group::Proven { Tier::Recommended } else { Tier::Test },
                    name: item.name.clone(),
                    current: current.clone(),
                    desc: item.desc.to_owned(),
                    restart: item.restart,
                    warning: item.warning.clone(),
                    effect,
                    cost,
                });
            }
            _ => {}
        }
    }
    (recs, done)
}

/// Zalecenia z naprawy po programach do "optymalizacji".
pub fn from_repair(findings: &[crate::repair::Finding]) -> Vec<Rec> {
    findings
        .iter()
        .map(|f| Rec {
            source: Source::Repair,
            key: f.key.to_owned(),
            tier: Tier::Repair,
            name: f.name.clone(),
            current: f.current.clone(),
            desc: f.why.to_owned(),
            restart: f.restart,
            warning: None,
            effect: tr(
                "Przywraca zachowanie Windows sprawdzone przez Microsoft - usuwa zmianę, która szkodzi albo nic nie daje.",
                "Restores Windows behaviour tested by Microsoft - removes a change that does harm or does nothing.",
            ),
            cost: tr("Brak.", "None."),
        })
        .collect()
}

/// Czy karta obsługuje generowanie klatek DLSS (RTX 40 i 50), które
/// wymaga HAGS.
pub fn frame_generation_gpu(label: &str) -> bool {
    let l = label.to_ascii_uppercase();
    ["RTX 40", "RTX 50"].iter().any(|p| l.contains(p))
}

/// Zalecenie HAGS: tylko gdy jest wyłączony, a karta ma generowanie klatek.
pub fn hags_rec(enabled: Option<bool>, gpu: Option<&str>) -> Option<Rec> {
    let gpu = gpu.filter(|g| frame_generation_gpu(g))?;
    (enabled == Some(false)).then(|| Rec {
        source: Source::Hags,
        key: HAGS_KEY.to_owned(),
        tier: Tier::Test,
        name: tr("HAGS (sprzętowe planowanie GPU) włączone", "HAGS (hardware-accelerated GPU scheduling) on").to_owned(),
        current: tr("wyłączone", "off").to_owned(),
        desc: crate::trf!(
            "{gpu}: generowanie klatek DLSS (Frame Generation) działa tylko z włączonym HAGS. Przełącznik w Ustawieniach Windows: Ekran > Grafika.",
            "{gpu}: DLSS Frame Generation works only with HAGS on. The switch in Windows Settings: Display > Graphics."
        ),
        restart: true,
        warning: None,
        effect: tr(
            "Generowanie klatek DLSS staje się dostępne w grach; często też nieco niższe opóźnienie.",
            "DLSS Frame Generation becomes available in games; often also slightly lower latency.",
        ),
        cost: tr(
            "W części starszych gier i przy nagrywaniu bywa minimalnie gorzej - zmierz. Restart.",
            "In some older games and while recording it can be marginally worse - measure. Restart.",
        ),
    })
}

/// Wynik porównania pomiarów FPS jednej gry: przed zmianami i po nich.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    pub game: String,
    pub before: Run,
    pub after: Run,
}

/// Porównanie dla zmian z chwili `at`: najnowszy pomiar po zmianach i
/// najnowszy pomiar tej samej gry (ten sam plik .exe) sprzed nich.
/// `runs` - historia, najnowsze na początku.
pub fn compare(runs: &[Run], at: u64) -> Option<Comparison> {
    if at == 0 {
        return None;
    }
    let after = runs.iter().find(|r| r.unix > at)?;
    let before = runs.iter().find(|r| r.unix <= at && r.exe.eq_ignore_ascii_case(&after.exe))?;
    Some(Comparison { game: after.game.clone(), before: before.clone(), after: after.clone() })
}

/// Gry zmierzone przed zmianami z chwili `at` (bez powtórzeń, od najnowszej).
pub fn measured_before(runs: &[Run], at: u64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in runs.iter().filter(|r| at == 0 || r.unix <= at) {
        if !out.contains(&r.game) {
            out.push(r.game.clone());
        }
    }
    out
}

/// Zmiana w procentach (`None`, gdy brak wartości odniesienia).
pub fn pct(before: f32, after: f32) -> Option<f32> {
    (before > 0.0).then(|| (after / before - 1.0) * 100.0)
}

/// Opóźnienie przed i po zmianach, gdy oba pomiary mają tę samą miarę
/// (PC Latency, klatka → ekran albo Present → ekran): (nazwa, przed, po).
pub fn latency_pair(before: &Run, after: &Run) -> Option<(&'static str, f32, f32)> {
    let (b, kb) = before.latency.as_ref()?.headline()?;
    let (a, ka) = after.latency.as_ref()?.headline()?;
    (kb == ka).then(|| (crate::latency::kind_name(ka), b, a))
}

/// Zacięcia na minutę pomiaru.
pub fn hitches_per_min(r: &Run) -> f32 {
    if r.secs > 0.0 {
        r.stats.hitches as f32 * 60.0 / r.secs
    } else {
        0.0
    }
}

/// Wskazówki z ostatniego pomiaru każdej gry: najczęstsza przyczyna
/// zacięć, obraz przez kompozycję pulpitu, nakładki i biblioteki bez
/// podpisu. Najwyżej 3 gry.
pub fn fps_findings(runs: &[Run]) -> Vec<(String, Vec<String>)> {
    let mut seen: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for r in runs {
        if seen.contains(&r.exe.as_str()) {
            continue;
        }
        seen.push(&r.exe);
        let mut notes = Vec::new();
        if let Some(top) = r.causes.iter().filter(|c| !matches!(c.cause, crate::fps::Cause::Unknown)).max_by_key(|c| c.count) {
            if r.stats.hitches > 0 && top.count * 4 >= r.stats.hitches {
                notes.push(crate::trf!(
                    "najczęstsza przyczyna zacięć: {} ({} z {})",
                    "most common hitch cause: {} ({} of {})",
                    crate::fps_ui::cause_name(&top.cause),
                    top.count,
                    r.stats.hitches
                ));
            }
        }
        if let Some(m) = r.display.filter(|m| m.total() > 0 && m.composed_pct() >= 50.0) {
            notes.push(crate::trf!(
                "{:.0} % klatek szło przez kompozycję pulpitu - pełny ekran albo okno bez ramek i bez nakładek obniży opóźnienie",
                "{:.0} % of frames went through desktop composition - full screen or a borderless window without overlays lowers latency",
                m.composed_pct()
            ));
        }
        if !r.hooks.is_empty() {
            let mut names: Vec<&str> = r.hooks.iter().map(|h| h.product.as_str()).collect();
            names.dedup();
            notes.push(crate::trf!("nakładki w grze: {}", "overlays in the game: {}", names.join(", ")));
        }
        if !r.unsigned.is_empty() {
            notes.push(crate::trf!("obce biblioteki bez podpisu: {}", "unsigned foreign libraries: {}", r.unsigned.len()));
        }
        if r.fossilize {
            notes.push(tr("Steam Fossilize w każdej klatce", "Steam Fossilize in every frame").to_owned());
        }
        if !notes.is_empty() {
            out.push((r.game.clone(), notes));
        }
        if seen.len() >= 3 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fps::{Run, Stats};

    fn item(key: &str, group: Group, state: State) -> Item {
        Item { key: key.into(), name: key.into(), desc: "d", group, restart: false, state, warning: None }
    }

    #[test]
    fn recommendations_from_tune() {
        let items = vec![
            item("hvci", Group::Proven, State::Default("on".into())),
            item("cpu_perfcheck", Group::Test, State::Default("15 ms".into())),
            item("sysmain", Group::Proven, State::Optimized("off".into())),
            item("pcie_aspm", Group::Proven, State::Unsupported("no".into())),
            item("responsiveness", Group::Test, State::Default("20".into())),
            item("nv_telemetry", Group::Proven, State::Default("on".into())),
            item("msi:PCI\\VEN_10DE", Group::Test, State::Default("off".into())),
        ];
        let (recs, done) = from_tune(&items);
        let keys: Vec<(&str, Tier)> = recs.iter().map(|r| (r.key.as_str(), r.tier)).collect();
        assert_eq!(keys, vec![("hvci", Tier::Recommended), ("cpu_perfcheck", Tier::Test), ("msi:PCI\\VEN_10DE", Tier::Test)]);
        assert_eq!(done, vec!["sysmain".to_string()]);
        assert_eq!(recs[0].current, "on");
        // Każda pozycja z programu ma własny opis efektu (nie ogólny).
        let generic = impact("nieznana").0;
        for key in [
            "hvci", "vmp", "nic_moderation", "nic_eee", "nic_power", "usb_suspend", "pcie_aspm", "cpu_parking_p", "cpu_parking_e",
            "cpu_perfcheck", "nvme_latency", "nvme_latency2", "ultimate", "game_mode", "windowed_games", "game_dvr", "mouse_accel",
            "sysmain", "nv_vsync", "nv_fps_cap", "nv_low_latency", "nv_power", "msi:x", "memory_compression", "mouse_background",
            "fth", "fast_startup", "dynamic_lighting", "priority", "mpo",
        ] {
            assert_ne!(impact(key).0, generic, "{key}");
        }
    }

    #[test]
    fn lost_changes_are_only_those_reverted_outside_the_program() {
        let items = vec![
            item("sysmain", Group::Proven, State::Default("on".into())),
            item("fth", Group::Test, State::Optimized("off".into())),
            item("nic_power", Group::Proven, State::Unknown("?".into())),
            item("usb_suspend", Group::Proven, State::Default("on".into())),
            item("mouse_accel", Group::Proven, State::Default("on".into())),
        ];
        let saved = Saved { tune: ["sysmain", "fth", "nic_power", "usb_suspend"].map(String::from).to_vec(), hags_before: Some(false), ..Default::default() };
        // usb_suspend: cofnięte w programie (bez kopii); mouse_accel: nie z Auto Tune.
        let keys = |hags| lost(&items, &saved, hags, &|k| k != "usb_suspend").into_iter().map(|l| l.key).collect::<Vec<_>>();
        assert_eq!(keys(Some(true)), vec!["sysmain"]);
        assert_eq!(keys(None), vec!["sysmain"]);
        assert_eq!(keys(Some(false)), vec!["sysmain", HAGS_KEY]);
        assert!(lost(&items, &Saved::default(), Some(false), &|_| true).is_empty());
    }

    /// Cofnięte zmiany na tym komputerze (sam odczyt), dla ustawień
    /// zainstalowanego programu: `TC_CONFIG=...\tunecenter-config.json
    /// TC_TUNE_BACKUP=...\tune-backup.json cargo test lost_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn lost_live() {
        let text = std::fs::read_to_string(std::env::var("TC_CONFIG").expect("TC_CONFIG")).unwrap();
        let config: serde_json::Value = serde_json::from_str(&text).unwrap();
        let saved: Saved = serde_json::from_value(config["auto_tune"].clone()).unwrap();
        let items = crate::tune::read_all(false);
        for i in items.iter().filter(|i| saved.tune.contains(&i.key)) {
            eprintln!("{} {:?} backup={}", i.key, i.state, crate::tune::original(&i.key).is_some());
        }
        eprintln!("system: {}", crate::system_stamp::full());
        for l in lost(&items, &saved, crate::hags::read(), &|k| crate::tune::original(k).is_some()) {
            eprintln!("LOST {} ({})", l.name, l.key);
        }
    }

    #[test]
    fn hags_only_for_frame_generation_cards() {
        assert!(frame_generation_gpu("RTX 5070") && frame_generation_gpu("GeForce RTX 4090"));
        assert!(!frame_generation_gpu("RTX 3080") && !frame_generation_gpu("RX 7900 XTX"));
        assert!(hags_rec(Some(false), Some("RTX 5070")).is_some());
        assert!(hags_rec(Some(true), Some("RTX 5070")).is_none());
        assert!(hags_rec(None, Some("RTX 5070")).is_none());
        assert!(hags_rec(Some(false), Some("RTX 3070")).is_none());
        assert!(hags_rec(Some(false), None).is_none());
    }

    fn run(unix: u64, exe: &str, low1: f32) -> Run {
        Run {
            when: String::new(),
            unix,
            game: exe.trim_end_matches(".exe").into(),
            exe: exe.into(),
            secs: 120.0,
            stats: Stats { avg: 100.0, low1, hitches: 6, ..Default::default() },
            setup: String::new(),
            causes: Vec::new(),
            rhythm: None,
            net: None,
            audio: None,
            engine: String::new(),
            log: Vec::new(),
            memory: None,
            hooks: Vec::new(),
            hooks_hidden: false,
            fossilize: false,
            unsigned: Vec::new(),
            background: Vec::new(),
            display: None,
            latency: None,
            compiles: None,
            limits: None,
            on_cores: None,
            gpu_load: None,
            diag: None,
        }
    }

    #[test]
    fn latency_compared_only_with_same_measure() {
        let lat = |pc: Option<f32>, queue: Option<f32>| Some(crate::latency::Summary { pc_latency: pc, queue_to_display: queue, ..Default::default() });
        let (mut b, mut a) = (run(1, "g.exe", 60.0), run(2, "g.exe", 60.0));
        b.latency = lat(Some(30.0), Some(9.0));
        a.latency = lat(Some(25.0), Some(8.0));
        assert_eq!(latency_pair(&b, &a), Some(("PC Latency", 30.0, 25.0)));
        a.latency = lat(None, Some(8.0));
        assert_eq!(latency_pair(&b, &a), None);
        b.latency = None;
        assert_eq!(latency_pair(&b, &a), None);
    }

    #[test]
    fn before_and_after() {
        // Historia od najnowszego: po zmianach (2000) gra B, wcześniej A i B.
        let runs = vec![run(2500, "b.exe", 80.0), run(1500, "a.exe", 60.0), run(1200, "b.exe", 70.0), run(900, "b.exe", 50.0)];
        let c = compare(&runs, 2000).unwrap();
        assert_eq!((c.game.as_str(), c.before.unix, c.after.unix), ("b", 1200, 2500));
        assert!((pct(c.before.stats.low1, c.after.stats.low1).unwrap() - 14.2857).abs() < 0.01);
        // Bez pomiaru po zmianach, bez zmian albo bez pomiaru tej gry przed nimi - brak.
        assert!(compare(&runs, 3000).is_none());
        assert!(compare(&runs, 0).is_none());
        assert!(compare(&runs, 1000).map(|c| c.before.unix) == Some(900));
        assert!(compare(&[run(2500, "c.exe", 1.0), run(100, "a.exe", 1.0)], 2000).is_none());
        assert_eq!(measured_before(&runs, 2000), vec!["a".to_string(), "b".to_string()]);
        assert!((hitches_per_min(&runs[0]) - 3.0).abs() < 0.001);
        assert_eq!(pct(0.0, 10.0), None);
    }

    #[test]
    fn saved_state_file() {
        assert_eq!(serde_json::from_str::<Saved>("{}").unwrap(), Saved::default());
        let s = Saved { tune: vec!["hvci".into()], hags_before: Some(false), repaired: 2, at: 1_700_000_000, system: "29728/1".into() };
        assert_eq!(serde_json::from_str::<Saved>(&serde_json::to_string(&s).unwrap()).unwrap(), s);
    }
}

// ------------------------------------------------------------ interfejs

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};

use crate::icons::Icon;
use crate::theme::{self, accent, muted, ok, warn};

/// Co program ma zrobić po narysowaniu strony.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// Zapisać ustawienia programu (zmienił się `Saved`).
    Save,
    /// Przejść do strony FPS.
    OpenFps,
}

/// Wynik przeglądu w tle (naprawa, HAGS, programy w tle).
#[derive(Default)]
struct Scan {
    busy: bool,
    done: bool,
    repair: Vec<crate::repair::Finding>,
    hags: Option<bool>,
    background: Vec<(String, crate::hitch_apps::Group)>,
    /// Błędy ostatniego zastosowania (naprawa, HAGS).
    errors: Vec<String>,
}

/// Strona Auto Tune.
#[derive(Default)]
pub struct AutoTune {
    scan: Arc<Mutex<Scan>>,
    /// Zaznaczone zalecenia (klucze) i te, które już widziano (żeby
    /// zaznaczyć domyślne tylko raz).
    selected: HashSet<String>,
    seen: HashSet<String>,
    started: bool,
    message: Option<(String, bool)>,
    /// Zastosowane zmiany wymagają restartu.
    restart: bool,
    /// Zmiany Auto Tune cofnięte poza programem.
    lost: Vec<Lost>,
    lost_at: Option<std::time::Instant>,
    watch: Watch,
}

/// Sprawdzenie po starcie, czy zmiany Auto Tune nadal działają.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Watch {
    #[default]
    Waiting,
    /// Trwa odczyt pozycji strony System.
    Reading,
    Done,
}

/// Odczyt pozycji uruchamia PowerShell i DISM, więc nie zaraz po starcie.
pub const WATCH_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl AutoTune {
    /// Tryb demonstracyjny: bez sprawdzania po starcie.
    pub fn without_watch() -> Self {
        Self { watch: Watch::Done, ..Default::default() }
    }

    pub fn lost(&self) -> &[Lost] {
        &self.lost
    }

    /// Nowa lista cofniętych zmian; gdy wszystko jest na miejscu, zapamiętuje
    /// bieżący system. Zwraca `true`, gdy `saved` trzeba zapisać.
    fn update_lost(&mut self, items: &[Item], hags: Option<bool>, saved: &mut Saved) -> bool {
        self.lost = lost(items, saved, hags, &|key| crate::tune::original(key).is_some());
        if !self.lost.is_empty() {
            return false;
        }
        let system = crate::system_stamp::full();
        let changed = saved.system != system;
        saved.system = system;
        changed
    }

    /// Z `App::logic`: raz po starcie, gdy od ostatniego sprawdzenia zmienił
    /// się Windows albo sterownik, sprawdza, czy zmiany Auto Tune zostały.
    /// Bez uprawnień administratora części pozycji nie da się odczytać.
    pub fn watch(&mut self, tune: &mut crate::tune::Tune, saved: &mut Saved, elevated: bool, running: std::time::Duration, ctx: &egui::Context) -> bool {
        match self.watch {
            Watch::Done => false,
            Watch::Waiting => {
                if !elevated || (saved.tune.is_empty() && saved.hags_before.is_none()) {
                    self.watch = Watch::Done;
                } else if running < WATCH_AFTER {
                    ctx.request_repaint_after(WATCH_AFTER - running);
                } else if saved.system == crate::system_stamp::full() {
                    self.watch = Watch::Done;
                } else {
                    tune.ensure_loaded();
                    self.watch = Watch::Reading;
                    ctx.request_repaint_after(std::time::Duration::from_secs(1));
                }
                false
            }
            Watch::Reading => {
                let snap = tune.snapshot();
                if snap.loading || snap.busy.is_some() || snap.items.is_empty() {
                    ctx.request_repaint_after(std::time::Duration::from_secs(1));
                    return false;
                }
                self.watch = Watch::Done;
                self.update_lost(&snap.items, crate::hags::read(), saved)
            }
        }
    }

    /// Przegląd: pozycje strony System (wątek zakładki), a w tle naprawa,
    /// HAGS i programy w tle.
    fn rescan(&mut self, tune: &mut crate::tune::Tune, ctx: &egui::Context) {
        self.started = true;
        tune.ensure_loaded();
        tune.refresh();
        let scan = self.scan.clone();
        if let Ok(mut s) = scan.lock() {
            if s.busy {
                return;
            }
            s.busy = true;
        }
        let ctx = ctx.clone();
        crate::spawn("auto-tune", move || {
            let repair = crate::repair::scan();
            let hags = crate::hags::read();
            let mut background: Vec<(String, crate::hitch_apps::Group)> = Vec::new();
            for (_, path) in crate::game_watch::process_list() {
                if let Some(k) = crate::hitch_apps::background(&path) {
                    if !background.iter().any(|(p, _)| p == k.product) {
                        background.push((k.product.to_owned(), k.group));
                    }
                }
            }
            background.sort();
            if let Ok(mut s) = scan.lock() {
                s.busy = false;
                s.done = true;
                s.repair = repair;
                s.hags = hags;
                s.background = background;
            }
            ctx.request_repaint();
        });
    }

    /// Wszystkie zalecenia: naprawa, pozycje strony System, HAGS.
    fn recs(&self, items: &[Item]) -> (Vec<Rec>, Vec<String>) {
        let (tune, done) = from_tune(items);
        let mut out = Vec::new();
        if let Ok(s) = self.scan.lock() {
            out.extend(from_repair(&s.repair));
            out.extend(tune);
            out.extend(hags_rec(s.hags, crate::hw_names::gpu_label()));
        } else {
            out.extend(tune);
        }
        out.sort_by_key(|r| r.tier);
        (out, done)
    }

    /// Zastosowanie zaznaczonych zaleceń.
    fn apply(&mut self, recs: &[Rec], tune: &crate::tune::Tune, saved: &mut Saved, ctx: &egui::Context) {
        let chosen: Vec<&Rec> = recs.iter().filter(|r| self.selected.contains(&r.key)).collect();
        if chosen.is_empty() {
            return;
        }
        for r in chosen.iter().filter(|r| r.source == Source::Tune) {
            tune.set(&r.key, true);
            if !saved.tune.contains(&r.key) {
                saved.tune.push(r.key.clone());
            }
        }
        let findings: Vec<crate::repair::Finding> = match self.scan.lock() {
            Ok(s) => s.repair.iter().filter(|f| chosen.iter().any(|r| r.source == Source::Repair && r.key == f.key)).cloned().collect(),
            Err(_) => Vec::new(),
        };
        let hags = chosen.iter().any(|r| r.source == Source::Hags);
        if hags && saved.hags_before.is_none() {
            saved.hags_before = Some(false);
        }
        saved.repaired += findings.len() as u32;
        saved.at = now();
        self.restart |= chosen.iter().any(|r| r.restart);
        self.selected.clear();
        self.message = Some((
            crate::trf!(
                "Zastosowano {} zmian(y). Kopie oryginalnych wartości są zapisane - „Cofnij zmiany Auto Tune” je przywróci.",
                "{} change(s) applied. The original values are saved - \"Undo Auto Tune changes\" restores them.",
                chosen.len()
            ),
            false,
        ));
        if findings.is_empty() && !hags {
            return;
        }
        let scan = self.scan.clone();
        let ctx = ctx.clone();
        crate::spawn("auto-tune-apply", move || {
            let mut errors = Vec::new();
            for f in &findings {
                if let Err(e) = crate::repair::fix(f) {
                    errors.push(format!("{}: {e}", f.name));
                }
            }
            if hags {
                if let Err(e) = crate::hags::set(true) {
                    errors.push(format!("HAGS: {e}"));
                }
            }
            let repair = crate::repair::scan();
            let hags_now = crate::hags::read();
            if let Ok(mut s) = scan.lock() {
                s.repair = repair;
                s.hags = hags_now;
                s.errors = errors;
            }
            ctx.request_repaint();
        });
    }

    /// Cofnięcie zmian Auto Tune (pozycje strony System i HAGS; naprawy
    /// przywracają ustawienia domyślne Windows, więc zostają).
    fn undo(&mut self, tune: &crate::tune::Tune, saved: &mut Saved, ctx: &egui::Context) {
        for key in &saved.tune {
            tune.set(key, false);
        }
        if let Some(before) = saved.hags_before {
            let scan = self.scan.clone();
            let ctx = ctx.clone();
            crate::spawn("auto-tune-undo", move || {
                let result = crate::hags::set(before);
                if let Ok(mut s) = scan.lock() {
                    s.hags = crate::hags::read();
                    if let Err(e) = result {
                        s.errors = vec![format!("HAGS: {e}")];
                    }
                }
                ctx.request_repaint();
            });
            self.restart = true;
        }
        let count = saved.tune.len() + saved.hags_before.is_some() as usize;
        *saved = Saved::default();
        self.message = Some((
            crate::trf!(
                "Cofnięto {count} zmian(y) Auto Tune - przywrócono wartości sprzed nich.",
                "{count} Auto Tune change(s) undone - the values from before them are back."
            ),
            false,
        ));
    }

    /// Rysuje stronę.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        tune: &mut crate::tune::Tune,
        history: &[Run],
        saved: &mut Saved,
        elevated: bool,
    ) -> Action {
        let mut action = Action::None;
        let ctx = ui.ctx().clone();
        if !self.started {
            self.rescan(tune, &ctx);
        }
        let snap = tune.snapshot();
        let (scan_busy, scan_done, background, errors) = match self.scan.lock() {
            Ok(s) => (s.busy, s.done, s.background.clone(), s.errors.clone()),
            Err(_) => (false, false, Vec::new(), Vec::new()),
        };
        let busy = scan_busy || snap.loading || snap.busy.is_some() || !scan_done;
        let (recs, done) = self.recs(&snap.items);
        // Najwyżej raz na sekundę: porównanie czyta plik kopii i rejestr.
        let due = self.lost_at.is_none_or(|t| t.elapsed().as_secs() >= 1);
        if !busy && elevated && due {
            self.lost_at = Some(std::time::Instant::now());
            let hags = self.scan.lock().ok().and_then(|s| s.hags);
            if (!saved.tune.is_empty() || saved.hags_before.is_some()) && self.update_lost(&snap.items, hags, saved) {
                action = Action::Save;
            }
            self.watch = Watch::Done;
        }
        // Domyślne zaznaczenie: naprawy i zmiany sprawdzone, raz na pozycję.
        if !busy {
            for r in &recs {
                if self.seen.insert(r.key.clone()) && r.tier != Tier::Test {
                    self.selected.insert(r.key.clone());
                }
            }
        }

        theme::heading(ui, Icon::Target, "Auto Tune");
        theme::info(
            ui,
            tr(
                "Program sam sprawdza ten komputer: ustawienia Windows, zasilania, karty sieciowej i graficznej, przerwania urządzeń, zmiany po programach do \"optymalizacji\", HAGS, programy w tle i Twoje pomiary FPS. Przy każdej zalecanej zmianie mówi, co da i co kosztuje. Sprawdzone zmiany są zaznaczone, a te zależne od sprzętu - do Twojej decyzji. Kopie oryginalnych wartości są zapisywane, więc wszystko da się cofnąć. Żeby zobaczyć faktyczną różnicę, zmierz grę na stronie FPS przed zmianami i po nich - porównanie pojawi się na dole.",
                "The program checks this computer by itself: Windows, power, network and graphics settings, device interrupts, changes left by \"optimizer\" programs, HAGS, background programs and your FPS measurements. For every recommended change it says what it gives and what it costs. Tested changes are ticked, hardware-dependent ones are up to you. The original values are saved, so everything can be undone. To see the real difference, measure a game on the FPS page before and after the changes - the comparison shows at the bottom.",
            ),
        );
        ui.add_space(6.0);
        if !elevated {
            ui.label(RichText::new(tr("Zmiany wymagają uprawnień administratora - uruchom program jako administrator.", "Changes need administrator rights - run the program as administrator.")).color(warn()));
        }

        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!busy, egui::Button::new(tr("Skanuj ponownie", "Scan again"))).clicked() {
                self.seen.clear();
                self.selected.clear();
                if let Ok(mut s) = self.scan.lock() {
                    s.done = false;
                }
                self.rescan(tune, &ctx);
            }
            if busy {
                ui.spinner();
                let what = snap.busy.as_deref().map(|k| crate::trf!("Zmieniam: {k}...", "Changing: {k}...")).unwrap_or_else(|| tr("Skanuję system...", "Scanning the system...").to_owned());
                ui.label(what);
            } else {
                let count = |t: Tier| recs.iter().filter(|r| r.tier == t).count();
                ui.label(
                    RichText::new(crate::trf!(
                        "Do zmiany: {} zalecanych, {} do sprawdzenia, {} do naprawy  ·  już ustawione: {}",
                        "To change: {} recommended, {} to try, {} to repair  ·  already set: {}",
                        count(Tier::Recommended),
                        count(Tier::Test),
                        count(Tier::Repair),
                        done.len()
                    ))
                    .strong(),
                );
            }
        });
        if let Some((text, error)) = &self.message {
            ui.label(RichText::new(text).color(if *error { warn() } else { ok() }));
        }
        if let Some((text, error)) = &snap.message {
            if *error {
                ui.label(RichText::new(text).color(warn()));
            }
        }
        for e in &errors {
            ui.label(RichText::new(e).color(warn()));
        }
        if self.restart {
            ui.label(RichText::new(tr("Część zmian zadziała po restarcie komputera.", "Some changes take effect after the computer restarts.")).color(warn()));
        }
        if !self.lost.is_empty() {
            ui.add_space(4.0);
            theme::card(8, 10).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(crate::trf!(
                        "Cofnięte zmiany Auto Tune: {}",
                        "Auto Tune changes that were reverted: {}",
                        self.lost.len()
                    ))
                    .strong()
                    .color(warn()),
                );
                ui.label(RichText::new(self.lost.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(", ")));
                ui.label(
                    RichText::new(tr(
                        "Program je zastosował, ale system ma znów inne wartości. Zwykle robi to aktualizacja Windows albo sterownika, czasem inny program.",
                        "The program applied them, but the system has other values again. Usually a Windows or driver update does this, sometimes another program.",
                    ))
                    .size(12.5)
                    .color(muted()),
                );
                let (again, leave) = ui
                    .horizontal(|ui| {
                        (
                            theme::primary_button(ui, Some(Icon::Check), tr("Zastosuj ponownie", "Apply again"), elevated && !busy).clicked(),
                            ui.add_enabled(!busy, egui::Button::new(tr("Zostaw, jak jest", "Leave as is")))
                                .on_hover_text(tr("Program przestaje pilnować tych pozycji. Niczego nie zmienia w systemie.", "The program stops watching these items. It changes nothing in the system."))
                                .clicked(),
                        )
                    })
                    .inner;
                if leave {
                    for l in std::mem::take(&mut self.lost) {
                        if l.key == HAGS_KEY {
                            saved.hags_before = None;
                        }
                        saved.tune.retain(|k| *k != l.key);
                    }
                    action = Action::Save;
                }
                if again {
                    // Zaznaczenie innych zaleceń zostaje, jak było.
                    let ticked = std::mem::take(&mut self.selected);
                    self.selected = self.lost.iter().map(|l| l.key.clone()).collect();
                    let again = self.selected.clone();
                    self.apply(&recs, tune, saved, &ctx);
                    self.selected = ticked.difference(&again).cloned().collect();
                    action = Action::Save;
                }
            });
        }
        ui.add_space(6.0);

        egui::ScrollArea::vertical().id_salt("auto_tune").auto_shrink([false, false]).show(ui, |ui| {
            // Zalecenia w grupach.
            if recs.is_empty() && !busy {
                ui.label(RichText::new(tr("Nie ma nic do zmiany - ten komputer ma już zalecane ustawienia.", "Nothing to change - this computer already has the recommended settings.")).color(ok()));
            }
            for tier in [Tier::Repair, Tier::Recommended, Tier::Test] {
                let list: Vec<&Rec> = recs.iter().filter(|r| r.tier == tier).collect();
                if list.is_empty() {
                    continue;
                }
                ui.add_space(6.0);
                ui.label(RichText::new(crate::trf!("{} ({})", "{} ({})", tier.label(), list.len())).strong().color(accent())).on_hover_text(tier.hint());
                for r in list {
                    rec_row(ui, r, &mut self.selected, busy);
                }
            }

            ui.add_space(10.0);
            let chosen = recs.iter().filter(|r| self.selected.contains(&r.key)).count();
            let measured = !history.is_empty();
            ui.horizontal_wrapped(|ui| {
                let label = crate::trf!("Zastosuj zaznaczone ({chosen})", "Apply ticked ({chosen})");
                if theme::primary_button(ui, Some(Icon::Check), &label, elevated && !busy && chosen > 0).clicked() {
                    self.apply(&recs, tune, saved, &ctx);
                    action = Action::Save;
                }
                let undo = saved.tune.len() + saved.hags_before.is_some() as usize;
                if undo > 0
                    && ui
                        .add_enabled(elevated && !busy, egui::Button::new(crate::trf!("Cofnij zmiany Auto Tune ({undo})", "Undo Auto Tune changes ({undo})")))
                        .clicked()
                {
                    self.undo(tune, saved, &ctx);
                    action = Action::Save;
                }
            });
            if !measured {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tr("Nie masz jeszcze pomiaru FPS - zmierz grę przed zmianami, żeby zobaczyć różnicę.", "You have no FPS measurement yet - measure a game before the changes to see the difference.")).color(warn()));
                    if ui.button(tr("Przejdź do FPS", "Go to FPS")).clicked() {
                        action = Action::OpenFps;
                    }
                });
            }

            // Porównanie przed / po.
            ui.add_space(12.0);
            ui.label(RichText::new(tr("Różnica przed i po zmianach", "Difference before and after the changes")).strong().color(accent()));
            match compare(history, saved.at) {
                Some(c) => comparison_ui(ui, &c, "auto_tune_compare"),
                None if saved.at > 0 => {
                    let games = measured_before(history, saved.at);
                    let text = if games.is_empty() {
                        tr(
                            "Zmiany zastosowano bez wcześniejszego pomiaru FPS, więc nie ma z czym porównać. Możesz cofnąć zmiany, zmierzyć grę i zastosować je ponownie.",
                            "The changes were applied without an earlier FPS measurement, so there is nothing to compare with. You can undo the changes, measure a game and apply them again.",
                        )
                        .to_owned()
                    } else {
                        crate::trf!(
                            "Zmierz teraz tę samą grę i scenę na stronie FPS (po restarcie, jeśli był potrzebny). Pomiary sprzed zmian: {}.",
                            "Now measure the same game and scene on the FPS page (after a restart, if one was needed). Measurements from before the changes: {}.",
                            games.join(", ")
                        )
                    };
                    ui.label(RichText::new(text).color(muted()));
                    if ui.button(tr("Przejdź do FPS", "Go to FPS")).clicked() {
                        action = Action::OpenFps;
                    }
                }
                None => {
                    ui.label(
                        RichText::new(tr(
                            "1. Zmierz grę na stronie FPS (ta sama scena, minuta lub dłużej).  2. Zastosuj zmiany.  3. Zmierz tę samą scenę jeszcze raz - tutaj pojawi się porównanie: FPS, 1% low, płynność, zacięcia i obraz.",
                            "1. Measure a game on the FPS page (the same scene, a minute or longer).  2. Apply the changes.  3. Measure the same scene again - the comparison shows here: FPS, 1% low, smoothness, hitches and picture.",
                        ))
                        .color(muted()),
                    );
                }
            }

            // Programy w tle i wnioski z pomiarów - tylko informacja.
            if !background.is_empty() {
                ui.add_space(12.0);
                ui.label(RichText::new(tr("Programy w tle znane z powodowania zacięć (działają teraz)", "Background programs known to cause hitches (running now)")).strong().color(accent()));
                let mut groups: Vec<crate::hitch_apps::Group> = background.iter().map(|(_, g)| *g).collect();
                groups.sort();
                groups.dedup();
                for g in groups {
                    let names: Vec<&str> = background.iter().filter(|(_, x)| *x == g).map(|(p, _)| p.as_str()).collect();
                    ui.label(RichText::new(format!("{}: {}", g.label(), names.join(", ")))).on_hover_text(g.hint());
                }
                ui.label(
                    RichText::new(tr(
                        "Program niczego nie zamyka sam. Zamknij te, których nie potrzebujesz w trakcie gry, albo wyłącz ich autostart (Menedżer zadań > Aplikacje autostartu). Najedź na wiersz, żeby zobaczyć, czym grożą.",
                        "The program closes nothing by itself. Close the ones you don't need while playing or turn off their autostart (Task Manager > Startup apps). Hover a line to see what they risk.",
                    ))
                    .small()
                    .color(muted()),
                );
            }
            let findings = fps_findings(history);
            if !findings.is_empty() {
                ui.add_space(12.0);
                ui.label(RichText::new(tr("Z Twoich pomiarów FPS", "From your FPS measurements")).strong().color(accent()));
                for (game, notes) in findings {
                    ui.label(RichText::new(format!("{game}: {}", notes.join("; "))));
                }
            }
            if !done.is_empty() {
                ui.add_space(12.0);
                egui::CollapsingHeader::new(crate::trf!("Już ustawione ({})", "Already set ({})", done.len())).id_salt("auto_tune_done").show(ui, |ui| {
                    for name in &done {
                        ui.label(RichText::new(format!("✓ {name}")).color(muted()));
                    }
                });
            }
            ui.add_space(10.0);
        });
        action
    }
}

/// Wiersz zalecenia: pole wyboru, nazwa, stan, efekt i koszt.
fn rec_row(ui: &mut egui::Ui, r: &Rec, selected: &mut HashSet<String>, busy: bool) {
    theme::card(8, 10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let mut on = selected.contains(&r.key);
            if ui.add_enabled(!busy, egui::Checkbox::new(&mut on, RichText::new(&r.name).strong())).on_hover_text(&r.desc).changed() {
                if on {
                    selected.insert(r.key.clone());
                } else {
                    selected.remove(&r.key);
                }
            }
            ui.label(RichText::new(crate::trf!("teraz: {}", "now: {}", r.current)).small().color(muted()));
            if r.restart {
                ui.label(RichText::new(tr("restart", "restart")).small().color(warn()));
            }
        });
        ui.label(RichText::new(crate::trf!("Efekt: {}", "Effect: {}", r.effect)).size(12.5).color(ok()));
        ui.label(RichText::new(crate::trf!("Koszt: {}", "Cost: {}", r.cost)).size(12.5).color(muted()));
        if let Some(w) = &r.warning {
            ui.label(RichText::new(w).size(12.5).color(warn()));
        }
    });
    ui.add_space(4.0);
}

/// Tabela porównania dwóch pomiarów tej samej gry.
pub(crate) fn comparison_ui(ui: &mut egui::Ui, c: &Comparison, id: &str) {
    let (b, a) = (&c.before, &c.after);
    ui.label(crate::trf!("{}: pomiar z {} wobec pomiaru z {}", "{}: run from {} against the run from {}", c.game, a.when, b.when));
    // (nazwa, przed, po, jednostka, więcej = lepiej)
    let direct = |r: &Run| r.display.filter(|m| m.total() > 0).map(|m| m.independent as f32 * 100.0 / m.total() as f32);
    let rows: Vec<(&str, f32, f32, &str, bool)> = [
        Some((tr("Średni FPS", "Average FPS"), b.stats.avg, a.stats.avg, "", true)),
        Some(("1% low", b.stats.low1, a.stats.low1, "", true)),
        Some(("0.1% low", b.stats.low01, a.stats.low01, "", true)),
        (b.stats.jitter_ms > 0.0 && a.stats.jitter_ms > 0.0).then_some((tr("Płynność", "Smoothness"), b.stats.jitter_ms, a.stats.jitter_ms, " ms", false)),
        Some((tr("Zacięcia na minutę", "Hitches per minute"), hitches_per_min(b), hitches_per_min(a), "", false)),
        direct(b).zip(direct(a)).map(|(x, y)| (tr("Obraz bezpośrednio", "Picture directly"), x, y, " %", true)),
        latency_pair(b, a).map(|(name, x, y)| (name, x, y, " ms", false)),
    ]
    .into_iter()
    .flatten()
    .collect();
    egui::Grid::new(id).num_columns(4).spacing([18.0, 4.0]).striped(true).show(ui, |ui| {
        for h in ["", tr("Przed", "Before"), tr("Po", "After"), tr("Zmiana", "Change")] {
            ui.label(RichText::new(h).strong().color(accent()));
        }
        ui.end_row();
        for (name, before, after, unit, higher_better) in rows {
            let fmt = |v: f32| if unit == " ms" { format!("{v:.2}{unit}") } else if v >= 100.0 { format!("{v:.0}{unit}") } else { format!("{v:.1}{unit}") };
            ui.label(name);
            ui.label(fmt(before));
            ui.label(RichText::new(fmt(after)).strong());
            let change = if unit == " %" { Some(after - before) } else { pct(before, after) };
            match change {
                Some(d) => {
                    let better = if higher_better { d } else { -d };
                    let color = if better >= 2.0 {
                        ok()
                    } else if better <= -2.0 {
                        warn()
                    } else {
                        muted()
                    };
                    let text = if unit == " %" { format!("{d:+.0} pkt") } else { format!("{d:+.1} %") };
                    ui.label(RichText::new(text).color(color));
                }
                None => {
                    ui.label(RichText::new("-").color(muted()));
                }
            }
            ui.end_row();
        }
    });
    ui.label(
        RichText::new(tr(
            "Zielony = lepiej, pomarańczowy = gorzej. Różnice do około 2 % mieszczą się w rozrzucie między przebiegami - mierz to samo miejsce w grze przez minutę lub dłużej.",
            "Green = better, orange = worse. Differences up to about 2 % are within run-to-run variation - measure the same place in the game for a minute or longer.",
        ))
        .small()
        .color(muted()),
    );
}
