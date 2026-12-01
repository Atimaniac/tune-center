// Copyright (C) OpenRGB contributors: Ed Kambulow (dredvard), Shady Nawara (ShadyNawara).
// Copyright (C) 2026 Atimaniac
//
// Packet layouts, command numbers and the zone table in this file follow OpenRGB
// (https://gitlab.com/CalcProgrammer1/OpenRGB, GPL-2.0-or-later): ASRockPolychromeUSBController.
// Used here under the GNU General Public License, version 3 or later.
//
// SPDX-License-Identifier: GPL-3.0-or-later

//! ASRock Polychrome na USB: kontroler podświetlenia płyt głównych ASRock
//! (26CE:01A2) i taśmy DeskMini (26CE:01A6). Nietestowane na sprzęcie.
//!
//! Zapis: raport 0 + 64 bajty, po każdym odpowiedź 64 bajty. Polecenia
//! (bajt 1 raportu):
//! - 0x14 [0, tablica]: odczyt tablicy - 0x02 liczby diod ośmiu stref (0x1E =
//!   strefy nie ma), 0x03 zamiana kanałów R/G (bit na strefę), 0x01 strefy
//!   dostępne (bit na strefę); dane od bajtu 4 odpowiedzi,
//! - 0x11 [0, strefa]: odczyt ustawień strefy (tryb, 3 bajty koloru, szybkość
//!   od bajtu 4 odpowiedzi),
//! - 0x10 [0, strefa, tryb, kolor (G, R, B albo R, G, B przy zamianie),
//!   szybkość, 0xFF]: ustawienie strefy.
//!
//! Strefy: 0-1 złącza RGB, 2-3 złącza ARGB, 4 PCH, 5 osłona I/O, 6 PCB,
//! 7 audio / trzecie złącze ARGB. Polecenia zapisu w pamięci kontrolera (0x12)
//! ani zmiany tablic (0x15) nie wysyłamy. Ustawienia stref sprzed pierwszej
//! zmiany są zapamiętane i przywracane przy oddaniu sterowania.

use super::hid::{self, Hid, HidDevice};

const VID: u16 = 0x26CE;
const PIDS: [(u16, &str); 2] = [(0x01A2, "ASRock Polychrome"), (0x01A6, "ASRock DeskMini LED")];
const LEN: usize = 65;
const ZONES: u8 = 8;
const NO_ZONE: u8 = 0x1E;
const CMD_SET_ZONE: u8 = 0x10;
const CMD_READ_ZONE: u8 = 0x11;
const CMD_READ_TABLE: u8 = 0x14;
const TABLE_AVAILABLE: u8 = 0x01;
const TABLE_LED_COUNT: u8 = 0x02;
const TABLE_RG_SWAP: u8 = 0x03;
const MODE_OFF: u8 = 0x00;
const MODE_STATIC: u8 = 0x01;
/// Tryby powyżej tego to sterowanie dioda po diodzie przez inny program.
const MODE_LAST_EFFECT: u8 = 0x0E;
const EFFECTS: &[super::Effect] = &super::Effect::ALL;
const READ_MS: i32 = 200;

/// Ustawienia strefy tak, jak leżą w raporcie: tryb, 3 bajty koloru, szybkość.
type Raw = [u8; 5];

struct Zone {
    index: u8,
    /// Kontroler ma dla tej strefy zamienione kanały R i G.
    swap: bool,
    saved: Option<Raw>,
}

struct Board {
    dev: HidDevice,
    id: String,
    name: String,
    zones: Vec<Zone>,
}

/// Strefy obecne na płycie: z liczbą diod inną niż "brak" i z bitem dostępności.
fn present(counts: &[u8], available: u8, swap: u8) -> Vec<(u8, bool)> {
    (0..ZONES)
        .filter(|&z| counts.get(z as usize).is_some_and(|&c| c != NO_ZONE) && (available >> z) & 1 == 1)
        .map(|z| (z, (swap >> z) & 1 == 1))
        .collect()
}

fn zone_report(zone: u8, [mode, c0, c1, c2, speed]: Raw) -> [u8; LEN] {
    let mut b = [0u8; LEN];
    b[1] = CMD_SET_ZONE;
    b[3] = zone;
    b[4] = mode;
    b[5] = c0;
    b[6] = c1;
    b[7] = c2;
    b[8] = speed;
    b[9] = 0xFF;
    b
}

/// Kolor w kolejności kontrolera: G, R, B, a przy zamianie kanałów R, G, B.
fn wire_color([r, g, b]: [u8; 3], swap: bool) -> [u8; 3] {
    if swap {
        [r, g, b]
    } else {
        [g, r, b]
    }
}

impl Board {
    /// Polecenie i odpowiedź (bez bajtu numeru raportu).
    fn exchange(dev: &HidDevice, name: &str, request: &[u8; LEN]) -> Result<[u8; 64], String> {
        // Odpowiedzi, na które nikt nie czekał, nie mogą udawać tej.
        let mut stale = [0u8; 64];
        while dev.read_timeout(&mut stale, 0).is_ok_and(|n| n > 0) {}
        dev.write(request).map_err(|e| hid::err(name, e))?;
        let mut reply = [0u8; 64];
        let n = dev.read_timeout(&mut reply, READ_MS).map_err(|e| hid::err(name, e))?;
        if n == 0 {
            return Err(hid::err(name, crate::i18n::tr("brak odpowiedzi", "no reply")));
        }
        Ok(reply)
    }

    fn table(dev: &HidDevice, name: &str, table: u8) -> Result<[u8; 64], String> {
        let mut b = [0u8; LEN];
        b[1] = CMD_READ_TABLE;
        b[3] = table;
        Self::exchange(dev, name, &b)
    }

    fn read_zone(&self, zone: u8) -> Option<Raw> {
        let mut b = [0u8; LEN];
        b[1] = CMD_READ_ZONE;
        b[3] = zone;
        let r = Self::exchange(&self.dev, &self.name, &b).ok()?;
        Some([r[4], r[5], r[6], r[7], r[8]])
    }

    fn write_zone(&self, zone: u8, raw: Raw) -> Result<(), String> {
        Self::exchange(&self.dev, &self.name, &zone_report(zone, raw)).map(|_| ())
    }
}

impl super::Device for Board {
    fn info(&self) -> super::Info {
        super::Info {
            id: self.id.clone(),
            name: self.name.clone(),
            family: super::Family::AsrockPolychrome,
            detail: crate::trf!("strefy: {}", "zones: {}", self.zones.len()),
            restores: true,
            effects: EFFECTS.to_vec(),
        }
    }

    fn apply(&mut self, s: &super::Setting) -> Result<(), String> {
        use super::Effect;
        let effect = s.effect_for(EFFECTS);
        let mode = if s.mode != super::Mode::Color {
            MODE_OFF
        } else {
            match effect {
                Effect::Static => MODE_STATIC,
                Effect::Breathing => 0x02,
                Effect::Flashing => 0x03,
                Effect::ColorCycle => 0x04,
                Effect::Rainbow => 0x0E,
            }
        };
        // Szybkość kontrolera: 0xFF najwolniej, 0xE0 domyślnie, 0x00 najszybciej.
        let speed = [0xFFu8, 0xE0, 0xA0][s.speed.level() as usize];
        for i in 0..self.zones.len() {
            let (index, swap) = (self.zones[i].index, self.zones[i].swap);
            if self.zones[i].saved.is_none() {
                self.zones[i].saved = self.read_zone(index);
            }
            let [c0, c1, c2] = wire_color(s.rgb(), swap);
            self.write_zone(index, [mode, c0, c1, c2, speed])?;
        }
        Ok(())
    }

    fn release(&mut self) -> Result<(), String> {
        for i in 0..self.zones.len() {
            let index = self.zones[i].index;
            // Strefy sterowanej dioda po diodzie przez inny program nie da
            // się odtworzyć jednym poleceniem - zostaje bez zmian.
            if let Some(raw) = self.zones[i].saved.take().filter(|raw| raw[0] <= MODE_LAST_EFFECT) {
                self.write_zone(index, raw)?;
            }
        }
        Ok(())
    }
}

pub fn discover(hid: &Hid) -> Result<Vec<Box<dyn super::Device>>, String> {
    let mut out: Vec<Box<dyn super::Device>> = Vec::new();
    let list = hid.list(VID);
    for (pid, name) in PIDS {
        for (n, iface) in list.iter().filter(|i| i.pid == pid).enumerate() {
            let Ok(dev) = hid.open(iface) else {
                continue;
            };
            let (Ok(counts), Ok(swap), Ok(available)) = (
                Board::table(&dev, name, TABLE_LED_COUNT),
                Board::table(&dev, name, TABLE_RG_SWAP),
                Board::table(&dev, name, TABLE_AVAILABLE),
            ) else {
                continue;
            };
            let zones: Vec<Zone> = present(&counts[4..4 + ZONES as usize], available[4], swap[4])
                .into_iter()
                .map(|(index, swap)| Zone { index, swap, saved: None })
                .collect();
            if zones.is_empty() {
                continue;
            }
            out.push(Box::new(Board { dev, id: hid::id("polychrome", iface, n), name: name.to_owned(), zones }));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn present_zones_need_led_count_and_availability_bit() {
        let counts = [NO_ZONE, 1, 80, NO_ZONE, 1, 3, NO_ZONE, NO_ZONE];
        // Dostępne strefy 1, 2 i 5; zamiana R/G tylko w strefie 5.
        assert_eq!(present(&counts, 0b0010_0110, 0b0010_0000), vec![(1, false), (2, false), (5, true)]);
    }

    #[test]
    fn zone_report_layout() {
        let b = zone_report(4, [MODE_STATIC, 10, 20, 30, 0xE0]);
        assert_eq!(&b[..10], &[0, CMD_SET_ZONE, 0, 4, MODE_STATIC, 10, 20, 30, 0xE0, 0xFF]);
        assert!(b[10..].iter().all(|&x| x == 0));
    }

    #[test]
    fn color_order_follows_swap_bit() {
        assert_eq!(wire_color([1, 2, 3], false), [2, 1, 3]);
        assert_eq!(wire_color([1, 2, 3], true), [1, 2, 3]);
    }
}
