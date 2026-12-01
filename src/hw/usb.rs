// Copyright 2024 Aleksa Savic <savicaleksa83@gmail.com> (Linux asus_rog_ryujin driver)
// Copyright (C) 2026 Atimaniac
//
// The ASUS ROG Ryujin commands and report offsets in this file are taken from
// the Linux kernel driver drivers/hwmon/asus_rog_ryujin.c (GPL-2.0-or-later),
// used here under the GNU General Public License, version 3 or later.
// The Lian Li hub commands are in src/rgb/lianli.rs.
//
// SPDX-License-Identifier: GPL-3.0-or-later

//! Chłodzenie podłączone przez USB, którego nie widzi układ Super I/O płyty:
//! huby wentylatorów Lian Li UNI FAN (obroty i sterowanie czterema grupami)
//! oraz chłodzenia wodne ASUS ROG Ryujin II / III (temperatura cieczy, obroty
//! pompy i wentylatora bloku - tylko odczyt). Nietestowane na sprzęcie.
//!
//! Ryujin: raport wyjściowy 0xEC 0x99, odpowiedź wejściowa 0xEC 0x19 z
//! temperaturą cieczy (stopnie i dziesiąte w dwóch bajtach) i obrotami (u16
//! little-endian); położenie pól zależy od generacji.
//!
//! Zasady jak dla wentylatorów płyty: grupa huba, której program nie ustawił,
//! nie dostaje żadnego polecenia; grupa ustawiona wraca pod sterowanie złącza
//! płyty głównej przy trybie Auto, zamknięciu programu i po awarii.

use crate::bridge::Fan;
use crate::rgb::hid::{Hid, HidDevice};
use crate::rgb::lianli::{self, Model, GROUPS};

use super::Readings;

/// Typ podzespołu w odczytach (zakładki nie mają dla niego osobnego kafelka).
pub const KIND: &str = "Cooler";
const ASUS_VID: u16 = 0x0B05;
const RYUJIN_PREFIX: u8 = 0xEC;
const RYUJIN_GET_STATUS: u8 = 0x99;
const RYUJIN_STATUS: u8 = 0x19;
const RYUJIN_REPORT: usize = 65;
const RYUJIN_WAIT_MS: i32 = 150;
/// Po tylu nieudanych odczytach z rzędu urządzenie jest pytane rzadziej.
const FAILS_BEFORE_BACKOFF: u8 = 3;
const BACKOFF_CYCLES: u32 = 30;
/// Ponowne wyszukanie urządzeń, gdy przy starcie żadnego nie było (system
/// mógł jeszcze nie wystawić interfejsów USB).
const RESCANS: u8 = 2;
const RESCAN_CYCLES: u32 = 30;

#[derive(Clone, Copy)]
struct Layout {
    temp: usize,
    pump: usize,
    fan: usize,
}

const RYUJIN_II: Layout = Layout { temp: 3, pump: 5, fan: 7 };
const RYUJIN_III: Layout = Layout { temp: 5, pump: 7, fan: 10 };

const RYUJINS: [(u16, &str, Layout); 5] = [
    (0x1988, "ASUS ROG Ryujin II", RYUJIN_II),
    (0x1AA2, "ASUS ROG Ryujin III", RYUJIN_III),
    (0x1ADA, "ASUS ROG Ryujin III White", RYUJIN_III),
    (0x1ADE, "ASUS ROG Ryujin III EVA", RYUJIN_III),
    (0x1BCB, "ASUS ROG Ryujin III Extreme", RYUJIN_III),
];

#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct RyujinStatus {
    coolant: Option<f32>,
    pump_rpm: Option<f32>,
    fan_rpm: Option<f32>,
}

/// Odpowiedź 0xEC 0x19 (`data[0]` = numer raportu).
fn parse_ryujin(data: &[u8], l: Layout) -> Option<RyujinStatus> {
    if data.len() <= l.fan + 1 || data[0] != RYUJIN_PREFIX || data[1] != RYUJIN_STATUS {
        return None;
    }
    let rpm = |at: usize| Some(u16::from_le_bytes([data[at], data[at + 1]]) as f32);
    Some(RyujinStatus {
        coolant: super::valid_temp(data[l.temp] as f32 + data[l.temp + 1] as f32 / 10.0),
        pump_rpm: rpm(l.pump),
        fan_rpm: rpm(l.fan),
    })
}

struct Ryujin {
    dev: HidDevice,
    name: &'static str,
    index: usize,
    layout: Layout,
    last: RyujinStatus,
    fails: u8,
    skip: u32,
}

impl Ryujin {
    fn query(&self) -> Option<RyujinStatus> {
        let mut request = [0u8; RYUJIN_REPORT];
        request[0] = RYUJIN_PREFIX;
        request[1] = RYUJIN_GET_STATUS;
        self.dev.write(&request).ok()?;
        // Urządzenie wysyła też raporty innym programom - bierzemy pierwszy
        // o właściwym nagłówku.
        let mut reply = [0u8; RYUJIN_REPORT];
        for _ in 0..4 {
            let n = self.dev.read_timeout(&mut reply, RYUJIN_WAIT_MS).ok()?;
            if n == 0 {
                return None;
            }
            if let Some(status) = parse_ryujin(&reply[..n], self.layout) {
                return Some(status);
            }
        }
        None
    }

    fn read(&mut self, r: &mut Readings) {
        if self.skip > 0 {
            self.skip -= 1;
        } else {
            match self.query() {
                Some(status) => {
                    self.last = status;
                    self.fails = 0;
                }
                None => {
                    self.fails = self.fails.saturating_add(1);
                    if self.fails >= FAILS_BEFORE_BACKOFF {
                        self.last = RyujinStatus::default();
                        self.skip = BACKOFF_CYCLES;
                    }
                }
            }
        }
        let base = format!("/usb/ryujin/{}", self.index);
        r.temps.push(crate::bridge::Temp {
            id: format!("{base}/temperature/0"),
            name: crate::i18n::tr("Ciecz", "Coolant").into(),
            hw: self.name.into(),
            kind: KIND.into(),
            value: self.last.coolant,
        });
        for (n, name, rpm) in [
            (0, crate::i18n::tr("Pompa", "Pump"), self.last.pump_rpm),
            (1, crate::i18n::tr("Wentylator bloku", "Block fan"), self.last.fan_rpm),
        ] {
            r.fans.push(Fan {
                id: format!("{base}/fan/{n}"),
                name: name.into(),
                hw: self.name.into(),
                kind: KIND.into(),
                rpm,
                percent: None,
            });
        }
    }
}

struct Hub {
    dev: HidDevice,
    model: Model,
    index: usize,
    rpm: [Option<f32>; GROUPS],
    /// Prędkość ustawiona przez program (`None` - grupy nie ruszaliśmy).
    set: [Option<f32>; GROUPS],
    fails: u8,
    skip: u32,
}

impl Hub {
    fn prefix(&self) -> String {
        format!("/usb/lianli/{}", self.index)
    }

    fn read(&mut self, r: &mut Readings) {
        if self.skip > 0 {
            self.skip -= 1;
        } else {
            match lianli::read_rpms(&self.dev, self.model) {
                Ok(rpm) => {
                    self.rpm = rpm;
                    self.fails = 0;
                }
                Err(_) => {
                    self.fails = self.fails.saturating_add(1);
                    if self.fails >= FAILS_BEFORE_BACKOFF {
                        self.rpm = [None; GROUPS];
                        self.skip = BACKOFF_CYCLES;
                    }
                }
            }
        }
        for g in 0..GROUPS {
            r.fans.push(Fan {
                id: format!("{}/control/{g}", self.prefix()),
                name: crate::trf!("Grupa {}", "Group {}", g + 1),
                hw: self.model.name.into(),
                kind: KIND.into(),
                rpm: self.rpm[g],
                percent: self.set[g],
            });
        }
    }

    fn set(&mut self, group: usize, percent: Option<f32>) -> Result<(), String> {
        if group >= GROUPS {
            return Err("zły identyfikator / bad id".into());
        }
        match percent {
            Some(p) => {
                lianli::set_speed(&self.dev, self.model, group, p.clamp(0.0, 100.0).round() as u8)?;
                self.set[group] = Some(p);
            }
            // Grupa, której nie ustawialiśmy, nie dostaje polecenia.
            None if self.set[group].is_some() => {
                lianli::follow_board(&self.dev, self.model, group)?;
                self.set[group] = None;
            }
            None => {}
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Usb {
    hubs: Vec<Hub>,
    coolers: Vec<Ryujin>,
    rescans: u8,
    rescan_in: u32,
}

impl Usb {
    pub fn open() -> Self {
        let mut usb = Usb { rescans: RESCANS, rescan_in: RESCAN_CYCLES, ..Default::default() };
        usb.scan();
        usb
    }

    fn scan(&mut self) {
        let Ok(hid) = Hid::new() else { return };
        for (iface, model) in lianli::interfaces(&hid) {
            if let Ok(dev) = hid.open(&iface) {
                let index = self.hubs.len();
                self.hubs.push(Hub { dev, model, index, rpm: [None; GROUPS], set: [None; GROUPS], fails: 0, skip: 0 });
            }
        }
        let asus = hid.list(ASUS_VID);
        for (pid, name, layout) in RYUJINS {
            let all: Vec<_> = asus.iter().filter(|i| i.pid == pid).collect();
            let vendor = all.iter().any(|i| i.usage_page >= 0xFF00);
            for iface in all.into_iter().filter(|i| !vendor || i.usage_page >= 0xFF00) {
                if let Ok(dev) = hid.open(iface) {
                    let index = self.coolers.len();
                    self.coolers.push(Ryujin { dev, name, index, layout, last: Default::default(), fails: 0, skip: 0 });
                }
            }
        }
    }

    pub fn read(&mut self, r: &mut Readings) {
        if self.hubs.is_empty() && self.coolers.is_empty() && self.rescans > 0 {
            self.rescan_in = self.rescan_in.saturating_sub(1);
            if self.rescan_in == 0 {
                self.rescan_in = RESCAN_CYCLES;
                self.rescans -= 1;
                self.scan();
            }
        }
        for hub in &mut self.hubs {
            hub.read(r);
        }
        for cooler in &mut self.coolers {
            cooler.read(r);
        }
    }

    /// Ustawia grupę huba; `None`, gdy identyfikator nie należy do urządzeń USB.
    pub fn set(&mut self, id: &str, percent: Option<f32>) -> Option<Result<(), String>> {
        let (prefix, group) = id.rsplit_once("/control/")?;
        let hub = self.hubs.iter_mut().find(|h| h.prefix() == prefix)?;
        Some(group.parse().map_err(|_| "zły identyfikator / bad id".to_string()).and_then(|g| hub.set(g, percent)))
    }

    /// Oddaje złączom płyty wszystkie grupy ustawione przez program.
    pub fn restore_all(&mut self) {
        for hub in &mut self.hubs {
            for g in 0..GROUPS {
                let _ = hub.set(g, None);
            }
        }
    }

    /// Opis znalezionych urządzeń (test na żywo).
    #[cfg(test)]
    pub fn describe(&self) -> Vec<String> {
        self.hubs.iter().map(|h| h.model.name.to_owned()).chain(self.coolers.iter().map(|c| c.name.to_owned())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ryujin_iii_status_fields() {
        let mut data = [0u8; 65];
        data[0] = RYUJIN_PREFIX;
        data[1] = RYUJIN_STATUS;
        data[5] = 31;
        data[6] = 4;
        data[7..9].copy_from_slice(&2100u16.to_le_bytes());
        data[10..12].copy_from_slice(&1340u16.to_le_bytes());
        let s = parse_ryujin(&data, RYUJIN_III).unwrap();
        assert_eq!(s.coolant, Some(31.4));
        assert_eq!((s.pump_rpm, s.fan_rpm), (Some(2100.0), Some(1340.0)));
    }

    #[test]
    fn ryujin_ii_uses_earlier_offsets() {
        let mut data = [0u8; 65];
        data[0] = RYUJIN_PREFIX;
        data[1] = RYUJIN_STATUS;
        data[3] = 28;
        data[5..7].copy_from_slice(&1800u16.to_le_bytes());
        data[7..9].copy_from_slice(&900u16.to_le_bytes());
        let s = parse_ryujin(&data, RYUJIN_II).unwrap();
        assert_eq!((s.coolant, s.pump_rpm, s.fan_rpm), (Some(28.0), Some(1800.0), Some(900.0)));
    }

    #[test]
    fn other_reports_are_ignored() {
        let mut data = [0u8; 65];
        data[0] = RYUJIN_PREFIX;
        data[1] = 0x1A;
        assert_eq!(parse_ryujin(&data, RYUJIN_III), None);
        assert_eq!(parse_ryujin(&[RYUJIN_PREFIX, RYUJIN_STATUS, 0], RYUJIN_III), None);
    }
}
