//! Tabela blokad zegara i napięcia sterownika NVIDIA (NVAPI 0xE440B867):
//! sufit i podłoga zegara rdzenia oraz blokada napięcia punktu krzywej,
//! założone przez dowolny program (Tune Center, plan Eco, Afterburner,
//! nvidia-smi, inne narzędzia). Tylko odczyt.
//!
//! Układ (wersja 1, 0x30C bajtów): słowo wersji, flagi, liczba wpisów (do
//! 32), potem 32 wpisy po 24 bajty {indeks, -, tryb, -, wartość, -}. Wpis 0 to
//! sufit zegara (kHz), 1 - podłoga (kHz), 6 - blokada napięcia (µV); tryb 2 to
//! zegar, 3 - napięcie. Opis za projektem green-curve (licencja MIT),
//! sprawdzony przez jego autora na RTX 5070 ze sterownikiem 621.24. Każdy inny
//! wpis albo nieprawdopodobna wartość daje wynik „nieznany” zamiast zgadywania.

pub const ID_GET_CLIENT_LOCKS: u32 = 0xE440_B867;
pub const SIZE: usize = 0x30C;
pub const VERSION_WORD: u32 = (1 << 16) | SIZE as u32;
const COUNT_AT: usize = 8;
const ENTRIES_AT: usize = 12;
const STRIDE: usize = 24;
const MAX_ENTRIES: u32 = 32;
const MODE_NONE: u32 = 0;
const MODE_FREQUENCY: u32 = 2;
const MODE_VOLTAGE: u32 = 3;
const ENTRY_MAX: u32 = 0;
const ENTRY_MIN: u32 = 1;
const ENTRY_VOLTAGE: u32 = 6;

/// Bufor wywołania (pierwsze słowo - wersja).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Raw {
    pub bytes: [u8; SIZE],
}

impl Raw {
    pub fn new() -> Self {
        let mut bytes = [0u8; SIZE];
        bytes[..4].copy_from_slice(&VERSION_WORD.to_le_bytes());
        Self { bytes }
    }
}

/// Blokady założone w sterowniku (przez dowolny program).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Locks {
    /// Sufit i podłoga zegara rdzenia (MHz).
    pub max_mhz: Option<u32>,
    pub min_mhz: Option<u32>,
    /// Blokada napięcia punktu krzywej (mV).
    pub voltage_mv: Option<u32>,
}

impl Locks {
    pub fn any(&self) -> bool {
        self.max_mhz.is_some() || self.min_mhz.is_some() || self.voltage_mv.is_some()
    }
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Odczytane blokady; `None`, gdy tabela ma niesprawdzony układ albo wartości.
pub fn decode(b: &[u8]) -> Option<Locks> {
    if b.len() < SIZE || u32_at(b, 0) != VERSION_WORD {
        return None;
    }
    let count = u32_at(b, COUNT_AT);
    if count > MAX_ENTRIES {
        return None;
    }
    let mut out = Locks::default();
    for i in 0..count {
        let at = ENTRIES_AT + i as usize * STRIDE;
        let (index, mode, value) = (u32_at(b, at), u32_at(b, at + 8), u32_at(b, at + 16));
        if index != i {
            return None;
        }
        match (i, mode) {
            (_, MODE_NONE) => {}
            (ENTRY_MAX | ENTRY_MIN, MODE_FREQUENCY) => {
                // Wpis zegara bez wartości: brak tej granicy (np. bez podłogi).
                if value == 0 {
                    continue;
                }
                if !(1_000..=10_000_000).contains(&value) {
                    return None;
                }
                if i == ENTRY_MAX {
                    out.max_mhz = Some(value / 1000);
                } else {
                    out.min_mhz = Some(value / 1000);
                }
            }
            (ENTRY_VOLTAGE, MODE_VOLTAGE) => {
                if !(200_000..=2_000_000).contains(&value) {
                    return None;
                }
                out.voltage_mv = Some(value / 1000);
            }
            _ => return None,
        }
    }
    // Podłoga bez sufitu albo wyżej niż sufit - nigdy nie widziana, nie zgadujemy.
    if out.min_mhz.is_some_and(|min| out.max_mhz.is_none_or(|max| min > max)) {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(entries: &[(u32, u32, u32)]) -> Vec<u8> {
        let mut b = Raw::new().bytes.to_vec();
        b[COUNT_AT..COUNT_AT + 4].copy_from_slice(&MAX_ENTRIES.to_le_bytes());
        for i in 0..MAX_ENTRIES {
            let at = ENTRIES_AT + i as usize * STRIDE;
            b[at..at + 4].copy_from_slice(&i.to_le_bytes());
        }
        for (i, mode, value) in entries {
            let at = ENTRIES_AT + *i as usize * STRIDE;
            b[at + 8..at + 12].copy_from_slice(&mode.to_le_bytes());
            b[at + 16..at + 20].copy_from_slice(&value.to_le_bytes());
        }
        b
    }

    #[test]
    fn empty_table_has_no_locks() {
        assert_eq!(decode(&table(&[])), Some(Locks::default()));
        assert!(!decode(&table(&[])).unwrap().any());
    }

    #[test]
    fn locks_observed_on_rtx_5070() {
        // NVML 1500/1500: sufit i podłoga.
        let both = decode(&table(&[(0, 2, 1_500_000), (1, 2, 1_500_000)])).unwrap();
        assert_eq!((both.max_mhz, both.min_mhz), (Some(1500), Some(1500)));
        // NVML 0/1500: sam sufit (podłoga z wartością 0).
        let cap = decode(&table(&[(0, 2, 1_500_000), (1, 2, 0)])).unwrap();
        assert_eq!((cap.max_mhz, cap.min_mhz), (Some(1500), None));
        // Blokada punktu krzywej 925 mV.
        assert_eq!(decode(&table(&[(6, 3, 925_000)])).unwrap().voltage_mv, Some(925));
    }

    #[test]
    fn unknown_layout_is_not_guessed() {
        assert_eq!(decode(&table(&[(3, 2, 1_500_000)])), None);
        assert_eq!(decode(&table(&[(6, 2, 925_000)])), None);
        assert_eq!(decode(&table(&[(0, 2, 99)])), None);
        assert_eq!(decode(&table(&[(1, 2, 1_500_000)])), None);
        let mut bad = table(&[]);
        bad[0] = 0;
        assert_eq!(decode(&bad), None);
        assert_eq!(decode(&[0u8; 16]), None);
    }
}
