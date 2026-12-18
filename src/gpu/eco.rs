//! Plan Eco karty NVIDIA: poza grą najwyżej 900 MHz rdzenia i niski tryb
//! pamięci (np. 810 MHz) przez blokadę zegarów NVML.
//!
//! Zmierzone na RTX 5070 (1440p 280 Hz): przewijanie strony 16,3 -> 8,5 W,
//! film 4K60 z YouTube 14,1 -> 9,5 W, ta sama płynność i bez zgubionych
//! klatek. Sam limit rdzenia dawał przy filmie ok. 1 W - resztę daje pamięć,
//! która bez limitu wchodzi na pełny zegar przy byle ruchu na ekranie.
//! Podkręcenie pamięci nie ginie: dotyczy najwyższego trybu karty i wraca
//! razem z nim po zdjęciu blokady.
//!
//! Blokada przeżywa zakończenie procesu (do restartu komputera), więc:
//! - znacznik w kopii ustawień pozwala zdjąć ją przy następnym starcie,
//! - program zdejmuje ją przy zamykaniu i przy awarii,
//! - przy dużym obciążeniu karty (gra spoza bibliotek, render) zdejmuje się sama.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use super::nvml::Nvml;

/// Najwyższy zegar rdzenia w planie Eco (MHz).
const CORE_MHZ: u32 = 900;
/// Zakres zegara pamięci uznawany za niski tryb wystarczający dla pulpitu i
/// filmów; niższy (405 MHz) sterownik i tak wybiera sam w spoczynku.
const MEMORY_MHZ: std::ops::RangeInclusive<u32> = 700..=1000;
/// Obciążenie karty (%), przy którym Eco się wstrzymuje, i przy którym wraca.
const BUSY: u32 = 60;
const CALM: u32 = 15;
/// Ile spokojnych obiegów (po ok. 2 s) do powrotu i najdłuższe czekanie.
const WAIT: u32 = 15;
const WAIT_MAX: u32 = 300;
/// Znacznik w kopii ustawień: blokada zegarów jest założona.
const MARK: &str = "gpu_eco_active";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Off,
    On,
    /// Wstrzymane: karta jest obciążona.
    Busy,
}

/// Stan blokady wspólny dla planu Eco i limitu zegara z zakładki karty.
struct Locks {
    on: bool,
    /// Limit zegara ustawiony przez użytkownika na pierwszej karcie.
    user: Option<u32>,
    /// Cichy tryb karty: dolne granice zegarów rdzenia i pamięci (bez
    /// piszczenia cewek przy niskich zegarach w spoczynku).
    quiet: bool,
}

static LOCKS: Mutex<Locks> = Mutex::new(Locks { on: false, user: None, quiet: false });
static HOLDS: AtomicU32 = AtomicU32::new(0);

/// Dopóki istnieje, plan Eco jest zdjęty (pomiary karty w zakładce NVIDIA).
pub struct Hold;

impl Hold {
    pub fn new() -> Self {
        HOLDS.fetch_add(1, Ordering::SeqCst);
        release();
        // Pomiary karty potrzebują wolnych zegarów: cichy tryb ustępuje.
        if quiet_on() {
            if let Some(n) = Nvml::load() {
                let user = LOCKS.lock().map(|l| l.user).unwrap_or(None);
                let _ = n.lock_core(user);
                let _ = n.lock_memory(None);
            }
        }
        Hold
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        HOLDS.fetch_sub(1, Ordering::SeqCst);
        if !held() {
            keep_quiet();
        }
    }
}

pub fn held() -> bool {
    HOLDS.load(Ordering::SeqCst) > 0
}

/// Zakres zegara pamięci dla Eco z listy zegarów karty; `None` - karta nie
/// ma odpowiedniego trybu i ograniczany jest tylko rdzeń.
fn memory_range(clocks: &[u32]) -> Option<(u32, u32)> {
    let top = clocks.iter().copied().filter(|c| MEMORY_MHZ.contains(c)).max()?;
    Some((clocks.iter().copied().min()?, top))
}

/// Limit użytkownika z zakładki karty. `true` - wywołujący ma go zapisać do
/// karty; `false` - działa Eco i limit czeka na jego zdjęcie.
pub fn user_limit(first_card: bool, max_mhz: Option<u32>) -> bool {
    if !first_card {
        return true;
    }
    let mut l = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    l.user = max_mhz;
    !l.on
}

/// Zakłada blokadę zegarów.
pub fn engage(n: &Nvml) -> Result<(), String> {
    let mut l = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    if l.on || held() {
        return Ok(());
    }
    crate::tune::remember(MARK, true.into());
    let core = l.user.map_or(CORE_MHZ, |u| u.min(CORE_MHZ));
    if let Err(e) = n.lock_core(Some(core)) {
        crate::tune::forget(MARK);
        return Err(e);
    }
    l.on = true;
    if let Some(range) = memory_range(&n.memory_clocks()) {
        // Starsze karty nie mają blokady pamięci - zostaje limit rdzenia.
        let _ = n.lock_memory(Some(range));
    }
    Ok(())
}

/// Zdejmuje blokadę i przywraca limit zegara użytkownika (oraz cichy tryb).
pub fn disengage(n: &Nvml) {
    let mut l = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    if l.on {
        unlock(n, l.user);
        l.on = false;
        if l.quiet && !held() {
            let _ = base(n, &l);
        }
    }
}

fn unlock(n: &Nvml, user: Option<u32>) {
    let _ = n.lock_memory(None);
    if n.lock_core(user).is_ok() {
        crate::tune::forget(MARK);
    }
}

/// Dolna granica rdzenia w cichym trybie (MHz): przy niższych zegarach cewki
/// karty piszczą przy każdym przerysowaniu ekranu (RTX 5070: 180-340 MHz w P8).
const QUIET_CORE_MHZ: u32 = 1000;
/// Górna granica rdzenia, gdy użytkownik nie ustawił limitu (powyżej
/// możliwości karty - sterownik i tak nie przekroczy krzywej).
const QUIET_MAX_MHZ: u32 = 3500;
/// Dolna granica pamięci: najniższy tryb od tej wartości w górę (np. 7001 MHz).
/// Sama granica rdzenia nie wystarcza - przy wideo pamięć skacze między
/// trybami i cewki znów słychać.
const QUIET_MEMORY_FROM: u32 = 5000;

/// Zakres pamięci cichego trybu z listy zegarów karty.
fn quiet_memory(clocks: &[u32]) -> Option<(u32, u32)> {
    let min = clocks.iter().copied().filter(|c| *c >= QUIET_MEMORY_FROM).min()?;
    Some((min, clocks.iter().copied().max()?))
}

/// Blokady poza planem Eco: cichy tryb (dolne granice) albo sam limit
/// użytkownika; bez obu - zegary bez blokady.
fn base(n: &Nvml, l: &Locks) -> Result<(), String> {
    if l.quiet {
        n.lock_core_range(QUIET_CORE_MHZ, l.user.unwrap_or(QUIET_MAX_MHZ).max(QUIET_CORE_MHZ))?;
        if let Some(range) = quiet_memory(&n.memory_clocks()) {
            let _ = n.lock_memory(Some(range));
        }
    } else {
        n.lock_core(l.user)?;
        let _ = n.lock_memory(None);
    }
    Ok(())
}

/// Zapisuje limit użytkownika do karty razem z cichym trybem (gdy Eco nie
/// działa i karta nie jest mierzona).
pub fn reapply(n: &Nvml) -> Result<(), String> {
    let l = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    if l.on {
        return Ok(());
    }
    // Pomiar karty: sam limit użytkownika, bez dolnych granic cichego trybu.
    if held() {
        return n.lock_core(l.user);
    }
    base(n, &l)
}

pub fn quiet_on() -> bool {
    LOCKS.lock().map(|l| l.quiet).unwrap_or(false)
}

/// Włącza albo wyłącza cichy tryb karty.
pub fn set_quiet(on: bool) -> Result<(), String> {
    let was = {
        let mut l = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::replace(&mut l.quiet, on)
    };
    if !on && !was {
        return Ok(());
    }
    let n = Nvml::load().ok_or_else(|| crate::i18n::tr("brak biblioteki NVML (nvml.dll)", "NVML (nvml.dll) not available").to_owned())?;
    reapply(&n)
}

/// Ponowne założenie cichego trybu - blokada znika po resecie sterownika
/// (aktualizacja, odzyskanie po błędzie karty). Wołane co kilkadziesiąt sekund.
pub fn keep_quiet() {
    if quiet_on() && !held() {
        if let Some(n) = Nvml::load() {
            let _ = reapply(&n);
        }
    }
}

/// Zdjęcie blokady bez gotowego połączenia z NVML (zamykanie programu, awaria).
pub fn release() {
    // Awaria mogła nastąpić w trakcie zmiany blokady: wtedy nie czekamy -
    // zdejmie ją następny start programu.
    let Ok(mut l) = LOCKS.try_lock() else { return };
    if l.on {
        if let Some(n) = Nvml::load() {
            unlock(&n, l.user);
            l.on = false;
            // Cichy tryb zostaje także po zamknięciu programu (do restartu).
            if l.quiet {
                let _ = base(&n, &l);
            }
        }
    }
}

/// Blokada została po poprzednim uruchomieniu (awaria, zabity proces).
pub fn recover() {
    if crate::tune::original(MARK).is_some() {
        if let Some(n) = Nvml::load() {
            unlock(&n, None);
        }
    }
}

/// Kiedy Eco ma działać. Jeden krok na obieg wątku planów (ok. 2 s).
#[derive(Debug)]
struct Logic {
    stage: Stage,
    /// Kolejne obiegi z dużym / małym obciążeniem i obiegi od założenia.
    busy: u32,
    calm: u32,
    age: u32,
    wait: u32,
}

impl Logic {
    fn new() -> Self {
        Self { stage: Stage::Off, busy: 0, calm: 0, age: 0, wait: WAIT }
    }

    /// `want` - plan wybrany i żadna gra nie działa; `load` - obciążenie karty.
    fn step(&mut self, want: bool, load: Option<u32>) -> Stage {
        let load = load.unwrap_or(0);
        self.age = self.age.saturating_add(1);
        match self.stage {
            _ if !want => *self = Self::new(),
            Stage::Off => {
                self.stage = Stage::On;
                self.age = 0;
            }
            Stage::On => {
                self.busy = if load >= BUSY { self.busy + 1 } else { 0 };
                if self.busy >= 2 {
                    // Wstrzymanie zaraz po powrocie: czekamy coraz dłużej, żeby
                    // zegary nie skakały w kółko.
                    self.wait = if self.age < 30 { (self.wait * 2).min(WAIT_MAX) } else { WAIT };
                    (self.stage, self.busy, self.calm) = (Stage::Busy, 0, 0);
                }
            }
            Stage::Busy => {
                self.calm = if load < CALM { self.calm + 1 } else { 0 };
                if self.calm >= self.wait {
                    self.stage = Stage::On;
                    self.age = 0;
                }
            }
        }
        self.stage
    }
}

/// Sterowanie planem Eco z wątku planów zasilania.
pub struct Control {
    nvml: Option<Nvml>,
    logic: Logic,
}

impl Control {
    pub fn new() -> Self {
        Self { nvml: None, logic: Logic::new() }
    }

    pub fn step(&mut self, want: bool) -> Result<Stage, String> {
        let want = want && !held();
        if !want && self.logic.stage == Stage::Off {
            self.nvml = None;
            return Ok(Stage::Off);
        }
        if self.nvml.is_none() {
            self.nvml = Nvml::load();
        }
        let Some(n) = &self.nvml else {
            return Err(crate::i18n::tr("brak biblioteki NVML (nvml.dll) - plan Eco niedostępny", "NVML (nvml.dll) not available - the Eco plan is unavailable").to_owned());
        };
        match self.logic.step(want, n.load_pct()) {
            Stage::On => {
                if let Err(e) = engage(n) {
                    self.logic = Logic::new();
                    return Err(e);
                }
            }
            _ => disengage(n),
        }
        Ok(self.logic.stage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_mode() {
        // RTX 5070, RTX 30 i karta bez niskiego trybu.
        assert_eq!(memory_range(&[14001, 13801, 7001, 810, 405]), Some((405, 810)));
        assert_eq!(memory_range(&[9501, 9251, 5001, 810, 405]), Some((405, 810)));
        assert_eq!(memory_range(&[7000, 405]), None);
        assert_eq!(memory_range(&[]), None);
    }

    #[test]
    fn heavy_load_pauses_eco() {
        let mut l = Logic::new();
        assert_eq!(l.step(false, Some(0)), Stage::Off);
        assert_eq!(l.step(true, Some(0)), Stage::On);
        // Film i przewijanie (do 20 %) oraz pojedynczy skok nic nie zmieniają.
        for load in [17, 8, 90, 20, 90, 5] {
            assert_eq!(l.step(true, Some(load)), Stage::On);
        }
        assert_eq!(l.step(true, Some(95)), Stage::On);
        assert_eq!(l.step(true, Some(95)), Stage::Busy);
        // Gra z limitem klatek (30 %) nie przywraca Eco.
        for _ in 0..100 {
            assert_eq!(l.step(true, Some(30)), Stage::Busy);
        }
        // Spokój: powrót, tu po podwójnym czasie (wstrzymanie zaraz po starcie).
        for _ in 0..2 * WAIT - 1 {
            assert_eq!(l.step(true, Some(3)), Stage::Busy);
        }
        assert_eq!(l.step(true, Some(3)), Stage::On);
        // Gra z biblioteki zdejmuje Eco od razu.
        assert_eq!(l.step(false, Some(3)), Stage::Off);
        assert_eq!(l.wait, WAIT);
    }

    /// Założenie i zdjęcie blokady na karcie tego komputera:
    /// `cargo test gpu_eco_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn gpu_eco_live() {
        let n = Nvml::load().expect("nvml");
        println!("pamięć {:?} -> {:?}", n.memory_clocks(), memory_range(&n.memory_clocks()));
        let mut c = Control::new();
        assert_eq!(c.step(true), Ok(Stage::On));
        assert!(crate::tune::original(MARK).is_some());
        // Limit użytkownika ustawiony w trakcie Eco czeka, pomiar zdejmuje Eco.
        assert!(!user_limit(true, Some(2000)));
        let hold = Hold::new();
        assert!(crate::tune::original(MARK).is_none());
        assert!(user_limit(true, None));
        let _ = n.lock_core(None);
        assert_eq!(c.step(true), Ok(Stage::Off));
        drop(hold);
        assert_eq!(c.step(true), Ok(Stage::On));
        assert_eq!(c.step(false), Ok(Stage::Off));
        assert!(crate::tune::original(MARK).is_none());
    }
}

#[cfg(test)]
mod quiet_tests {
    #[test]
    fn quiet_memory_range() {
        // RTX 5070: 14001, 13801, 7001, 810, 405 MHz.
        assert_eq!(super::quiet_memory(&[14001, 13801, 7001, 810, 405]), Some((7001, 14001)));
        // Karta bez średniego trybu pamięci: bez blokady pamięci.
        assert_eq!(super::quiet_memory(&[810, 405]), None);
        assert_eq!(super::quiet_memory(&[]), None);
    }
}

