//! Profile ustawień procesora Intel (zakładka CPU): nazwane zestawy limitów
//! mocy, offsetów napięcia, Core IccMax i mnożników turbo, zapisywane
//! w pliku `cpu-intel.json` obok programu. Jeden profil może być stosowany
//! przy każdym uruchomieniu programu (przy starcie Windows razem
//! z "Uruchamiaj z Windows" w OPTIONS), z zabezpieczeniem przed
//! zawieszaniem się przy każdym starcie jak Curve Optimizer Ryzena.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Najdłuższa nazwa profilu (w znakach).
pub const NAME_MAX: usize = 40;

const FILE: &str = "cpu-intel.json";
const PENDING: &str = "cpu-intel-autoapply.pending";

/// Ile sekund program musi przepracować po automatycznym zastosowaniu
/// profilu, żeby uznać ustawienia za stabilne.
pub const GRACE_SECS: u64 = 60;

/// Limity mocy w profilu.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub pl1_w: f64,
    pub pl2_w: f64,
    pub tau_s: f64,
}

/// Jeden profil. Sekcje, których procesor nie pozwolił odczytać przy
/// zapisie profilu, są puste i przy stosowaniu zostają bez zmian.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Profile {
    /// Nazwa procesora, na którym zapisano profil. Mnożniki i domeny
    /// napięcia zależą od modelu, więc profil innego procesora nie jest
    /// stosowany.
    #[serde(default)]
    pub cpu: String,
    #[serde(default)]
    pub limits: Option<Limits>,
    /// Limit mocy szczytowej PL4 (brak w profilach sprzed tej opcji).
    #[serde(default)]
    pub pl4_w: Option<f64>,
    /// Offsety napięcia: (numer domeny skrzynki OC, mV).
    #[serde(default)]
    pub offsets_mv: Vec<(u8, i32)>,
    #[serde(default)]
    pub iccmax_a: Option<f32>,
    #[serde(default)]
    pub p_ratios: Option<[u8; 8]>,
    #[serde(default)]
    pub e_ratios: Option<[u8; 8]>,
}

impl Profile {
    /// Krótki opis zawartości do wyświetlenia pod listą profili.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(l) = &self.limits {
            parts.push(format!(
                "PL1 {:.0} W, PL2 {:.0} W, {:.1} s",
                l.pl1_w, l.pl2_w, l.tau_s
            ));
        }
        if let Some(w) = self.pl4_w {
            parts.push(format!("PL4 {w:.0} W"));
        }
        if !self.offsets_mv.is_empty() {
            let offsets: Vec<String> = self
                .offsets_mv
                .iter()
                .map(|(id, mv)| {
                    let name = crate::cpu::intel::DOMAINS
                        .iter()
                        .find(|d| d.id == *id)
                        .map(|d| d.label())
                        .unwrap_or("?");
                    format!("{name} {mv} mV")
                })
                .collect();
            parts.push(offsets.join(", "));
        }
        if let Some(a) = self.iccmax_a {
            parts.push(format!("IccMax {a:.2} A"));
        }
        let ratios = |r: &[u8; 8]| {
            r.iter()
                .filter(|x| **x != 0)
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join("/")
        };
        if let Some(r) = &self.p_ratios {
            parts.push(format!("P {}x", ratios(r)));
        }
        if let Some(r) = &self.e_ratios {
            parts.push(format!("E {}x", ratios(r)));
        }
        if parts.is_empty() {
            crate::i18n::tr("pusty", "empty").to_owned()
        } else {
            parts.join(" · ")
        }
    }
}

/// Zawartość `cpu-intel.json`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Settings {
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
    /// Profil stosowany przy każdym uruchomieniu programu.
    #[serde(default)]
    pub startup: Option<String>,
}

/// Błąd operacji na profilach (gotowy komunikat dla użytkownika).
pub type Error = String;

/// Czy profil zapisany na procesorze `saved` pasuje do procesora `current`.
/// Ten sam procesor bywa opisany różnie: CPUID podaje "Intel(R) Core(TM)",
/// Windows często "Intel® Core™", a w próbkach inżynierskich nazwa zależy
/// od tego, czy w chwili startu programu Windows (albo zadanie użytkownika)
/// zdążył już wpisać właściwą nazwę do rejestru. Porównywany jest więc sam
/// model ("i7-13850HX"), bez znaków towarowych i generacji.
pub fn same_cpu(saved: &str, current: &str) -> bool {
    let (saved, current) = (saved.trim(), current.trim());
    if saved.is_empty() || saved == current {
        return true;
    }
    let model = |name: &str| crate::hw_names::cpu_model(name).to_ascii_lowercase();
    let (a, b) = (model(saved), model(current));
    !a.is_empty() && a == b
}

/// Sprawdza i porządkuje nazwę profilu.
pub fn clean_name(name: &str) -> Result<String, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(crate::i18n::tr("Wpisz nazwę profilu.", "Enter a profile name.").into());
    }
    if name.chars().count() > NAME_MAX {
        return Err(crate::trf!(
            "Nazwa profilu może mieć najwyżej {NAME_MAX} znaków.",
            "A profile name can have at most {NAME_MAX} characters."
        ));
    }
    Ok(name.to_owned())
}

impl Settings {
    fn path(name: &str) -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        Some(exe.parent()?.join(name))
    }

    pub fn load() -> Self {
        let mut s: Self = Self::path(FILE)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        s.repair();
        s
    }

    pub fn save(&self) -> Result<(), Error> {
        let path = Self::path(FILE).ok_or("brak katalogu programu / no program folder")?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    /// Profil startowy musi istnieć.
    fn repair(&mut self) {
        if self
            .startup
            .as_ref()
            .is_some_and(|n| !self.profiles.contains_key(n))
        {
            self.startup = None;
        }
    }

    /// Zapisuje profil pod nazwą (nadpisuje istniejący). Zwraca użytą nazwę.
    pub fn store(&mut self, name: &str, profile: Profile) -> Result<String, Error> {
        let name = clean_name(name)?;
        self.profiles.insert(name.clone(), profile);
        Ok(name)
    }

    /// Zmienia nazwę profilu; profil startowy przechodzi na nową nazwę.
    pub fn rename(&mut self, old: &str, new: &str) -> Result<String, Error> {
        let new = clean_name(new)?;
        if new == old {
            return Ok(new);
        }
        if self.profiles.contains_key(&new) {
            return Err(crate::trf!(
                "Profil „{new}” już istnieje.",
                "Profile “{new}” already exists."
            ));
        }
        let profile = self.profiles.remove(old).ok_or_else(|| {
            crate::trf!("Nie ma profilu „{old}”.", "There is no profile “{old}”.")
        })?;
        self.profiles.insert(new.clone(), profile);
        if self.startup.as_deref() == Some(old) {
            self.startup = Some(new.clone());
        }
        Ok(new)
    }

    /// Usuwa profil; jeśli był startowy, nic nie jest już stosowane przy starcie.
    pub fn delete(&mut self, name: &str) -> bool {
        let removed = self.profiles.remove(name).is_some();
        self.repair();
        removed
    }

    /// Ustawia profil startowy (`None`: żaden).
    pub fn set_startup(&mut self, name: Option<&str>) {
        self.startup = name
            .filter(|n| self.profiles.contains_key(*n))
            .map(str::to_owned);
    }

    /// Profil do zastosowania przy starcie programu.
    pub fn startup_profile(&self) -> Option<(&str, &Profile)> {
        let name = self.startup.as_deref()?;
        self.profiles.get(name).map(|p| (name, p))
    }
}

/// Znacznik "profil zastosowany przy starcie, czekamy, czy komputer to
/// wytrzyma". Usuwany po minucie pracy albo przy zwykłym zamknięciu programu.
pub fn pending_marker() -> Option<PathBuf> {
    Settings::path(PENDING)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(pl1: f64) -> Profile {
        Profile {
            cpu: "Intel Core i5-13600K".into(),
            limits: Some(Limits {
                pl1_w: pl1,
                pl2_w: 181.0,
                tau_s: 56.0,
            }),
            pl4_w: Some(300.0),
            offsets_mv: vec![(0, -50), (1, -30), (2, -40)],
            iccmax_a: Some(200.0),
            p_ratios: Some([53, 53, 51, 51, 51, 51, 0, 0]),
            e_ratios: None,
        }
    }

    #[test]
    fn store_rename_delete_keep_startup_consistent() {
        crate::i18n::set_english(false);
        let mut s = Settings::default();
        assert_eq!(s.store("  Cichy  ", profile(65.0)).unwrap(), "Cichy");
        s.store("Gry", profile(125.0)).unwrap();
        s.set_startup(Some("Cichy"));
        assert_eq!(s.startup_profile().unwrap().0, "Cichy");

        // Zmiana nazwy przenosi profil startowy, kolizja nazw jest błędem.
        assert!(s.rename("Cichy", "Gry").is_err());
        assert_eq!(s.rename("Cichy", "Cicho").unwrap(), "Cicho");
        assert_eq!(s.startup.as_deref(), Some("Cicho"));
        assert_eq!(s.profiles["Cicho"].limits.unwrap().pl1_w, 65.0);
        assert!(s.rename("Nie ma", "X").is_err());

        // Nadpisanie istniejącego profilu.
        s.store("Gry", profile(150.0)).unwrap();
        assert_eq!(s.profiles["Gry"].limits.unwrap().pl1_w, 150.0);

        // Usunięcie startowego wyłącza stosowanie przy starcie.
        assert!(s.delete("Cicho"));
        assert!(!s.delete("Cicho"));
        assert_eq!(s.startup, None);
        assert!(s.startup_profile().is_none());

        // Nieistniejący profil nie może zostać startowym.
        s.set_startup(Some("Brak"));
        assert_eq!(s.startup, None);
    }

    #[test]
    fn same_processor_under_different_names() {
        // Nazwa z rejestru (po nadpisaniu) i nazwa zastępcza próbki
        // inżynierskiej z CPUID - ten sam procesor.
        assert!(same_cpu("Intel® Core™ i7-13850HX", "Intel(R) Core(TM) i7-13850HX"));
        assert!(same_cpu("Intel(R) Core(TM) i7-13850HX", " Intel® Core™ i7-13850HX "));
        assert!(same_cpu("13th Gen Intel(R) Core(TM) i7-13700K", "Intel® Core™ i7-13700K"));
        assert!(same_cpu("Intel(R) Core(TM) Ultra 7 265K", "Intel® Core™ Ultra 7 265K"));
        // Profil bez nazwy procesora (starszy zapis) pasuje zawsze.
        assert!(same_cpu("", "Intel(R) Core(TM) i7-13850HX"));
        // Inny model to inny procesor.
        assert!(!same_cpu("Intel® Core™ i7-13850HX", "Intel(R) Core(TM) i7-13700HX"));
        assert!(!same_cpu("Intel(R) Core(TM) i9-14900K", "Intel(R) Core(TM) i9-14900KF"));
        assert!(!same_cpu("Intel(R) Core(TM) i7-13850HX", "Genuine Intel(R) 0000"));
    }

    #[test]
    fn names_are_checked() {
        assert!(clean_name("   ").is_err());
        assert!(clean_name(&"x".repeat(NAME_MAX + 1)).is_err());
        assert_eq!(clean_name(&"ż".repeat(NAME_MAX)).unwrap().chars().count(), NAME_MAX);
    }

    #[test]
    fn json_round_trip_and_repair() {
        let mut s = Settings::default();
        s.store("A", profile(95.0)).unwrap();
        s.set_startup(Some("A"));
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);

        // Plik z profilem startowym, którego nie ma, i z brakującymi polami.
        let mut odd: Settings =
            serde_json::from_str(r#"{"profiles": {"B": {}}, "startup": "A"}"#).unwrap();
        odd.repair();
        assert_eq!(odd.startup, None);
        assert_eq!(odd.profiles["B"], Profile::default());
    }
}
