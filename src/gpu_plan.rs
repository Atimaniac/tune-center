//! Plan zasilania karty graficznej dla gier.
//!
//! NVIDIA: globalne ustawienie sterownika "Tryb zarządzania energią"
//! (PREFERRED_PSTATE w profilu bazowym, jak w Panelu sterowania NVIDIA).
//! Sterownik czyta je, gdy gra uruchamia grafikę: w pomiarze (RTX 5070, Tune
//! Mark z limitem 30 FPS) wpis sprzed startu gry podniósł zegar z 2397 do
//! 2542 MHz, a wpis zrobiony 3 s po starcie nic już nie zmienił. Dlatego
//! `power_plan` przy włączonym planie karty szuka nowej gry co 0,2 s.
//!
//! Plan Eco (tylko po grze) to domyślny tryb sterownika i dodatkowo blokada
//! niskich zegarów poza grą - patrz `gpu::eco`.
//!
//! AMD: gotowe ustawienia strojenia z AMD Software (ADLX, interfejs
//! `IADLXGPUPresetTuning`: Power Saver ... Rage). Własne strojenie użytkownika
//! i gotowe ustawienie wykluczają się, więc przy własnym strojeniu program
//! niczego nie zmienia. Nie było sprawdzone na karcie AMD.

use crate::i18n::tr;

/// Plan Eco karty NVIDIA (numer poza wartościami sterownika).
pub const ECO: u32 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Nvidia,
    Amd,
}

/// Producent karty do gier, jeśli jej planem da się sterować.
pub fn maker() -> Option<Maker> {
    match crate::shaders::vendor()? {
        crate::shaders::Vendor::Nvidia => Some(Maker::Nvidia),
        crate::shaders::Vendor::Amd => Some(Maker::Amd),
        _ => None,
    }
}

/// Plany karty: (wartość, nazwa). NVIDIA - wartości PREFERRED_PSTATE,
/// AMD - numer gotowego ustawienia w kolejności metod ADLX.
pub fn plans(maker: Maker) -> Vec<(u32, &'static str)> {
    match maker {
        Maker::Nvidia => vec![
            (1, tr("Maksymalna wydajność", "Prefer maximum performance")),
            (3, tr("Stała wydajność", "Prefer consistent performance")),
            (0, tr("Normalny (adaptacyjny)", "Normal (adaptive)")),
            (5, tr("Optymalne zużycie energii (domyślny)", "Optimal power (default)")),
        ],
        Maker::Amd => vec![(4, "Rage"), (3, "Turbo"), (2, "Balanced"), (1, "Quiet"), (0, "Power Saver")],
    }
}

/// Plany do wyboru na czas po grze: jak w grze i plan Eco.
pub fn idle_plans(maker: Maker) -> Vec<(u32, &'static str)> {
    let mut out = plans(maker);
    if maker == Maker::Nvidia {
        out.push((ECO, tr("Eco (niskie zegary)", "Eco (low clocks)")));
    }
    out
}

pub fn name(maker: Maker, plan: u32) -> &'static str {
    idle_plans(maker).into_iter().find(|p| p.0 == plan).map_or("?", |p| p.1)
}

/// Plan na czas gry: wybrany albo domyślny. Rage podkręca kartę, więc nie
/// jest domyślny.
pub fn game_plan(maker: Maker, chosen: Option<u32>) -> u32 {
    chosen.filter(|c| plans(maker).iter().any(|p| p.0 == *c)).unwrap_or(match maker {
        Maker::Nvidia => 1,
        Maker::Amd => 3,
    })
}

/// Plan po grze: wybrany, a bez wyboru obecny (gdy nie jest planem gry) albo
/// domyślny sterownika.
pub fn idle_plan(maker: Maker, chosen: Option<u32>, current: Option<u32>, game: u32) -> u32 {
    let known = |c: &u32| idle_plans(maker).iter().any(|p| p.0 == *c);
    chosen.filter(known).or(current.filter(known).filter(|c| *c != game)).unwrap_or(match maker {
        Maker::Nvidia => 5,
        Maker::Amd => 2,
    })
}

/// Dostęp do planów karty; biblioteka sterownika zostaje wczytana, żeby
/// przełączenie przy starcie gry było szybkie.
pub struct Control {
    maker: Maker,
    nvapi: Option<std::sync::Arc<crate::nvcp::api::Api>>,
}

impl Control {
    pub fn open() -> Result<Self, String> {
        let maker = maker().ok_or_else(|| tr("Sterownik tej karty nie udostępnia planów zasilania.", "This card's driver has no power plans to switch.").to_owned())?;
        let nvapi = match maker {
            Maker::Nvidia => Some(std::sync::Arc::new(crate::nvcp::api::Api::load()?)),
            Maker::Amd => None,
        };
        Ok(Self { maker, nvapi })
    }

    pub fn maker(&self) -> Maker {
        self.maker
    }

    /// Obecny plan; `None` - własne strojenie użytkownika (AMD).
    pub fn active(&self) -> Result<Option<u32>, String> {
        match &self.nvapi {
            Some(api) => {
                use crate::nvcp::{catalog::PREFERRED_PSTATE, drs};
                let drs = drs::Drs::open(api.clone())?;
                let read = drs.read_any(&drs::Target::Global, PREFERRED_PSTATE)?.and_then(|r| r.value);
                Ok(read.or_else(|| drs.defaults(PREFERRED_PSTATE).map(|d| d.0)))
            }
            None => amd::with_preset(|p| Ok(amd::current(p))),
        }
    }

    pub fn set(&self, plan: u32) -> Result<(), String> {
        // Eco: w sterowniku zostaje tryb domyślny, zegary blokuje `gpu::eco`.
        let plan = if plan == ECO { 5 } else { plan };
        if !plans(self.maker).iter().any(|p| p.0 == plan) {
            return Err(format!("plan {plan}?"));
        }
        match &self.nvapi {
            Some(api) => {
                use crate::nvcp::{catalog::PREFERRED_PSTATE, drs};
                let mut drs = drs::Drs::open(api.clone())?;
                // Przełączenie przy każdej grze: kopia bazy tylko, gdy nie ma żadnej.
                drs.keep_old_backup();
                drs.set_many(&drs::Target::Global, &[(PREFERRED_PSTATE, plan)])
            }
            None => amd::with_preset(|p| amd::set(p, plan)),
        }
    }
}

mod amd {
    use crate::i18n::tr;
    use crate::radeon::adlx::{gpu, list, preset, system, tuning, Adlx, Obj};

    /// Wykonuje `f` na gotowych ustawieniach pierwszej karty, która je ma.
    pub fn with_preset<R>(f: impl FnOnce(&Obj) -> Result<R, String>) -> Result<R, String> {
        let fail = |what: &str, e: i32| format!("ADLX {what}: {e}");
        let adlx = Adlx::shared()?;
        let _g = Adlx::lock();
        let gpus = adlx.system().get(system::GET_GPUS).map_err(|e| fail("GetGPUs", e))?;
        let services = adlx.system().get(system::GET_GPU_TUNING_SERVICES).map_err(|e| fail("GetGPUTuningServices", e))?;
        for i in 0..gpus.count(list::SIZE) {
            let Ok(card) = gpus.at(list::AT_TYPED, i) else { continue };
            if card.int(gpu::TYPE) == Ok(gpu::TYPE_INTEGRATED) || services.flag_for(tuning::IS_SUPPORTED_PRESET, &card) != Ok(true) {
                continue;
            }
            let base = services.get_for(tuning::GET_PRESET, &card).map_err(|e| fail("GetPresetTuning", e))?;
            if let Some(p) = base.query(preset::IID) {
                return f(&p);
            }
        }
        Err(tr("Ta karta AMD nie ma gotowych ustawień strojenia w AMD Software.", "This AMD card has no tuning presets in AMD Software.").to_owned())
    }

    pub fn current(p: &Obj) -> Option<u32> {
        (0..preset::COUNT).find(|i| p.flag(preset::IS_CURRENT + *i as usize) == Ok(true))
    }

    pub fn set(p: &Obj, plan: u32) -> Result<(), String> {
        if current(p).is_none() {
            return Err(tr(
                "W AMD Software działa własne strojenie karty - gotowy plan by je skasował, więc nic nie zmieniono.",
                "AMD Software has custom tuning active - a preset would erase it, so nothing was changed.",
            )
            .to_owned());
        }
        if p.flag(preset::IS_SUPPORTED + plan as usize) != Ok(true) {
            return Err(tr("Ta karta nie ma wybranego planu.", "This card does not have the chosen plan.").to_owned());
        }
        p.call(preset::SET + plan as usize).map_err(|e| format!("ADLX Set: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_choice() {
        use Maker::*;
        assert_eq!(game_plan(Nvidia, None), 1);
        assert_eq!(game_plan(Nvidia, Some(3)), 3);
        // Wartość z innej karty (4 = Rage) nie istnieje u NVIDII.
        assert_eq!(game_plan(Nvidia, Some(4)), 1);
        // Po grze: wybrany, obecny, a gdy obecny jest planem gry - domyślny.
        assert_eq!(idle_plan(Nvidia, Some(3), Some(0), 1), 3);
        assert_eq!(idle_plan(Nvidia, None, Some(0), 1), 0);
        assert_eq!(idle_plan(Nvidia, None, Some(1), 1), 5);
        assert_eq!(idle_plan(Amd, None, None, 3), 2);
        // Eco tylko po grze i tylko na karcie NVIDIA.
        assert_eq!(idle_plan(Nvidia, Some(ECO), None, 1), ECO);
        assert_eq!(game_plan(Nvidia, Some(ECO)), 1);
        assert_eq!(idle_plan(Amd, Some(ECO), None, 3), 2);
        for maker in [Nvidia, Amd] {
            assert!(plans(maker).iter().any(|p| p.0 == game_plan(maker, None)));
        }
    }

    /// Przełączenie i powrót na karcie tego komputera:
    /// `cargo test gpu_plan_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn gpu_plan_live() {
        let c = Control::open().unwrap();
        let before = c.active().unwrap().unwrap();
        let t = std::time::Instant::now();
        c.set(if before == 1 { 0 } else { 1 }).unwrap();
        let took = t.elapsed();
        let t = std::time::Instant::now();
        let now = c.active().unwrap();
        println!("przed {before}, po {now:?}, zapis {took:?}, odczyt {:?}", t.elapsed());
        c.set(before).unwrap();
        assert_eq!(c.active().unwrap(), Some(before));
        assert_ne!(now, Some(before));
    }
}
