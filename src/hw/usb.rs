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
//! pompy - tylko odczyt; wentylator bloku - odczyt i sterowanie).
//! Nietestowane na sprzęcie.
//!
//! Ryujin, raporty z numerem 0xEC:
//! - 0x99 → odpowiedź 0x19: temperatura cieczy (stopnie i dziesiąte w dwóch
//!   bajtach) i obroty (u16 little-endian); położenie pól zależy od generacji,
//! - 0x9A → odpowiedź 0x1A: źródło sterowania pompą (bajt 3: 0 = złącze
//!   płyty, 1 = USB), wysterowanie pompy i wentylatora bloku w procentach
//!   (bajty 4 i 5),
//! - 0x1A [źródło pompy, pompa %, wentylator %]: ustawienie obu naraz.
//!
//! Pompy program nie rusza: zmiana wentylatora bloku odsyła źródło i
//! wysterowanie pompy dokładnie takie, jakie podało urządzenie. Odczytu, w
//! którym oba wysterowania są zerowe, nie da się odróżnić od potwierdzenia
//! cudzego zapisu - wtedy niczego nie ustawiamy.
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
const RYUJIN_GET_DUTY: u8 = 0x9A;
/// Nagłówek odpowiedzi z wysterowaniem i numer polecenia jego ustawienia.
const RYUJIN_DUTY: u8 = 0x1A;
const RYUJIN_SOURCE_USB: u8 = 1;
/// Numer wentylatora bloku w identyfikatorze (`.../control/1`).
const RYUJIN_FAN: usize = 1;
/// Dopisek nazwy podzespołu dla pompy - po nim interfejs poznaje odczyt bez
/// sterowania (`bridge::read_only_cooler`).
pub const PUMP_SUFFIX: &str = " Pump";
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
    /// Ryujin III: bajt kanału polecenia wybiera źródło sterowania pompą.
    pump_source: bool,
}

const RYUJIN_II: Layout = Layout { temp: 3, pump: 5, fan: 7, pump_source: false };
const RYUJIN_III: Layout = Layout { temp: 5, pump: 7, fan: 10, pump_source: true };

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

/// Wysterowanie z odpowiedzi 0xEC 0x1A: źródło pompy, pompa %, wentylator %.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RyujinDuty {
    source: u8,
    pump: u8,
    fan: u8,
}

/// `None`: inny raport, wartości spoza zakresu albo odczyt nie do odróżnienia
/// od potwierdzenia zapisu (oba wysterowania zerowe).
fn parse_ryujin_duty(data: &[u8], l: Layout) -> Option<RyujinDuty> {
    if data.len() < 6 || data[0] != RYUJIN_PREFIX || data[1] != RYUJIN_DUTY {
        return None;
    }
    let d = RyujinDuty { source: data[3], pump: data[4], fan: data[5] };
    let plausible = d.pump <= 100 && d.fan <= 100 && (d.pump, d.fan) != (0, 0);
    let source_ok = !l.pump_source || d.source <= RYUJIN_SOURCE_USB;
    (plausible && source_ok).then_some(d)
}

/// Polecenie ustawienia wentylatora bloku; pompa dostaje z powrotem to, co
/// podało urządzenie.
fn ryujin_set_fan(current: RyujinDuty, fan: u8, l: Layout) -> [u8; RYUJIN_REPORT] {
    let mut b = [0u8; RYUJIN_REPORT];
    b[0] = RYUJIN_PREFIX;
    b[1] = RYUJIN_DUTY;
    b[2] = if l.pump_source { current.source } else { 0 };
    b[3] = current.pump;
    b[4] = fan.min(100);
    b
}

struct Ryujin {
    dev: HidDevice,
    name: &'static str,
    index: usize,
    layout: Layout,
    last: RyujinStatus,
    fails: u8,
    skip: u32,
    /// Wysterowanie wentylatora bloku ustawione przez program.
    fan_set: Option<f32>,
    /// Wysterowanie wentylatora bloku sprzed pierwszej zmiany.
    fan_saved: Option<u8>,
}

impl Ryujin {
    fn prefix(&self) -> String {
        format!("/usb/ryujin/{}", self.index)
    }

    /// Bieżące wysterowanie; raporty czekające w kolejce są najpierw
    /// odrzucane, żeby stara odpowiedź nie udawała tej.
    fn duty(&self) -> Result<RyujinDuty, String> {
        let fail = || format!("{}: {}", self.name, crate::i18n::tr("nie udało się odczytać wysterowania", "could not read the duty"));
        for _ in 0..2 {
            let mut reply = [0u8; RYUJIN_REPORT];
            while self.dev.read_timeout(&mut reply, 0).is_ok_and(|n| n > 0) {}
            let mut request = [0u8; RYUJIN_REPORT];
            request[0] = RYUJIN_PREFIX;
            request[1] = RYUJIN_GET_DUTY;
            self.dev.write(&request)?;
            for _ in 0..4 {
                let n = self.dev.read_timeout(&mut reply, RYUJIN_WAIT_MS)?;
                if n == 0 {
                    break;
                }
                if let Some(d) = parse_ryujin_duty(&reply[..n], self.layout) {
                    return Ok(d);
                }
            }
        }
        Err(fail())
    }

    /// Ustawia wentylator bloku albo (`None`) przywraca wysterowanie sprzed
    /// pierwszej zmiany. Bez wcześniejszej zmiany `None` niczego nie wysyła.
    fn set_fan(&mut self, percent: Option<f32>) -> Result<(), String> {
        let target = match percent {
            Some(p) => p.clamp(0.0, 100.0).round() as u8,
            None => match self.fan_saved {
                Some(saved) => saved,
                None => return Ok(()),
            },
        };
        let current = self.duty()?;
        if percent.is_some() && self.fan_saved.is_none() {
            self.fan_saved = Some(current.fan);
        }
        self.dev.write(&ryujin_set_fan(current, target, self.layout))?;
        // Potwierdzenie zapisu (raport z zerami) - nie zostawiamy go w kolejce.
        let mut reply = [0u8; RYUJIN_REPORT];
        let _ = self.dev.read_timeout(&mut reply, RYUJIN_WAIT_MS);
        self.fan_set = percent;
        if percent.is_none() {
            self.fan_saved = None;
        }
        Ok(())
    }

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
        let base = self.prefix();
        r.temps.push(crate::bridge::Temp {
            id: format!("{base}/temperature/0"),
            name: crate::i18n::tr("Ciecz", "Coolant").into(),
            hw: self.name.into(),
            kind: KIND.into(),
            value: self.last.coolant,
        });
        // Pompa: sam odczyt (osobna nazwa podzespołu, żeby interfejs nie
        // pokazał dla niej sterowania).
        r.fans.push(Fan {
            id: format!("{base}/pump/0"),
            name: crate::i18n::tr("Pompa", "Pump").into(),
            hw: format!("{}{PUMP_SUFFIX}", self.name),
            kind: KIND.into(),
            rpm: self.last.pump_rpm,
            percent: None,
        });
        r.fans.push(Fan {
            id: format!("{base}/control/{RYUJIN_FAN}"),
            name: crate::i18n::tr("Wentylator bloku", "Block fan").into(),
            hw: self.name.into(),
            kind: KIND.into(),
            rpm: self.last.fan_rpm,
            percent: self.fan_set,
        });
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
                    self.coolers.push(Ryujin {
                        dev,
                        name,
                        index,
                        layout,
                        last: Default::default(),
                        fails: 0,
                        skip: 0,
                        fan_set: None,
                        fan_saved: None,
                    });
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

    /// Ustawia grupę huba albo wentylator bloku; `None`, gdy identyfikator
    /// nie należy do urządzeń USB.
    pub fn set(&mut self, id: &str, percent: Option<f32>) -> Option<Result<(), String>> {
        let (prefix, n) = id.rsplit_once("/control/")?;
        let bad = || "zły identyfikator / bad id".to_string();
        if let Some(hub) = self.hubs.iter_mut().find(|h| h.prefix() == prefix) {
            return Some(n.parse().map_err(|_| bad()).and_then(|g| hub.set(g, percent)));
        }
        let cooler = self.coolers.iter_mut().find(|c| c.prefix() == prefix)?;
        Some(if n.parse() == Ok(RYUJIN_FAN) { cooler.set_fan(percent) } else { Err(bad()) })
    }

    /// Oddaje złączom płyty wszystkie grupy ustawione przez program i
    /// przywraca wentylatory bloków.
    pub fn restore_all(&mut self) {
        for hub in &mut self.hubs {
            for g in 0..GROUPS {
                let _ = hub.set(g, None);
            }
        }
        for cooler in &mut self.coolers {
            let _ = cooler.set_fan(None);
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

    fn duty_report(source: u8, pump: u8, fan: u8) -> [u8; 65] {
        let mut data = [0u8; 65];
        data[0] = RYUJIN_PREFIX;
        data[1] = RYUJIN_DUTY;
        data[3] = source;
        data[4] = pump;
        data[5] = fan;
        data
    }

    #[test]
    fn duty_report_gives_source_pump_and_fan() {
        assert_eq!(parse_ryujin_duty(&duty_report(0, 40, 35), RYUJIN_III), Some(RyujinDuty { source: 0, pump: 40, fan: 35 }));
        // Wentylator na zero przy pracującej pompie to prawdziwy odczyt.
        assert_eq!(parse_ryujin_duty(&duty_report(1, 70, 0), RYUJIN_III), Some(RyujinDuty { source: 1, pump: 70, fan: 0 }));
    }

    #[test]
    fn ambiguous_or_implausible_duty_is_rejected() {
        // Oba zera: potwierdzenie zapisu albo śmieci.
        assert_eq!(parse_ryujin_duty(&duty_report(0, 0, 0), RYUJIN_III), None);
        assert_eq!(parse_ryujin_duty(&duty_report(0, 140, 30), RYUJIN_III), None);
        assert_eq!(parse_ryujin_duty(&duty_report(7, 40, 30), RYUJIN_III), None);
        // Ryujin II nie ma bajtu źródła - jego wartość nie ma znaczenia.
        assert!(parse_ryujin_duty(&duty_report(7, 40, 30), RYUJIN_II).is_some());
    }

    #[test]
    fn fan_command_sends_pump_back_unchanged() {
        let current = RyujinDuty { source: 0, pump: 40, fan: 35 };
        let b = ryujin_set_fan(current, 60, RYUJIN_III);
        assert_eq!(&b[..5], &[RYUJIN_PREFIX, RYUJIN_DUTY, 0, 40, 60]);
        let usb = RyujinDuty { source: RYUJIN_SOURCE_USB, pump: 80, fan: 35 };
        assert_eq!(&ryujin_set_fan(usb, 250, RYUJIN_III)[..5], &[RYUJIN_PREFIX, RYUJIN_DUTY, 1, 80, 100]);
        assert_eq!(&ryujin_set_fan(usb, 50, RYUJIN_II)[..5], &[RYUJIN_PREFIX, RYUJIN_DUTY, 0, 80, 50]);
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
