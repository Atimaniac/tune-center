// Copyright (c) 2026 sgtaziz (lian-li-linux)
// Copyright (c) 2023 Cameron Halter (uni-sync)
// Copyright (C) 2026 Atimaniac
//
// The command numbers, report layouts and lighting mode numbers in this file
// are taken from lian-li-linux (https://github.com/sgtaziz/lian-li-linux,
// crates/lianli-devices/src/ene6k77) and uni-sync
// (https://github.com/EightB1ts/uni-sync), both used under the MIT License;
// its text is in licenses/lian-li-linux-MIT.txt and licenses/uni-sync-MIT.txt.

//! Huby wentylatorów Lian Li UNI FAN (SL, AL, SL Infinity, SL V2, AL V2) na
//! USB (0CF2:A100-A106): obroty czterech grup, sterowanie ich prędkością i
//! podświetlenie (tylko AL V2). Nietestowane na sprzęcie.
//!
//! Raporty funkcyjne z numerem raportu 0xE0:
//! - 0xE0 0x50 0x00 → potem raport wejściowy 0xE0: obroty grup (4 × u16
//!   big-endian; w modelach V2 po jednym bajcie nagłówka),
//! - 0xE0 0x10 <sync> <maska>: kto steruje grupą - bit 4+g wybiera grupę,
//!   bit g = 1 oddaje ją złączu wentylatora płyty głównej (PWM), 0 = hub,
//! - 0xE0 (0x20 | g) 0x00 <procent>: prędkość grupy 0-100 %,
//! - 0xE0 (0x10 | port) <tryb> <szybkość> <kierunek> <jasność>: efekt portu,
//! - raport wyjściowy 0xE0 (0x30 | port) + R, B, G każdej diody: kolory,
//! - 0xE0 0x60 0x00 0x01: zatwierdzenie klatki (AL V2).
//!
//! AL V2 ma dwa porty na grupę: 2g = pierścień wewnętrzny (8 diod na
//! wentylator), 2g + 1 = zewnętrzny (12 diod), do 6 wentylatorów w grupie.
//! Liczby wentylatorów w grupach nie zmieniamy (zostaje ustawiona w hubie).

use std::sync::Mutex;
use std::thread::sleep;
use std::time::Duration;

use super::hid::{self, Hid, HidDevice, Iface};

pub const VID: u16 = 0x0CF2;
const REPORT: u8 = 0xE0;
const DELAY: Duration = Duration::from_millis(20);
pub const GROUPS: usize = 4;
/// Odczyt większy niż ten to śmieci, nie obroty.
const RPM_MAX: u16 = 10_000;
const PID_AL_V2: u16 = 0xA104;
const FANS_PER_GROUP: usize = 6;

/// Jedna wymiana z hubem naraz: wątek czujników czyta obroty, a wątek RGB
/// wysyła kolory przez osobne uchwyty tego samego urządzenia.
pub static BUS: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy)]
pub struct Model {
    pub pid: u16,
    pub name: &'static str,
    /// Modele V2: obroty przesunięte o bajt nagłówka.
    v2: bool,
    /// Podpolecenie wyboru sterowania grupą.
    sync: u8,
}

pub const MODELS: [Model; 7] = [
    Model { pid: 0xA100, name: "Lian Li UNI FAN SL", v2: false, sync: 0x31 },
    Model { pid: 0xA101, name: "Lian Li UNI FAN AL", v2: false, sync: 0x42 },
    Model { pid: 0xA102, name: "Lian Li UNI FAN SL Infinity", v2: false, sync: 0x62 },
    Model { pid: 0xA103, name: "Lian Li UNI FAN SL V2", v2: true, sync: 0x62 },
    Model { pid: PID_AL_V2, name: "Lian Li UNI FAN AL V2", v2: true, sync: 0x62 },
    Model { pid: 0xA105, name: "Lian Li UNI FAN SL V2", v2: true, sync: 0x62 },
    Model { pid: 0xA106, name: "Lian Li UNI FAN SL", v2: false, sync: 0x31 },
];

/// Interfejsy hubów: przy kilku interfejsach urządzenia ten ze strony
/// producenta (0xFFxx).
pub fn interfaces(hid: &Hid) -> Vec<(Iface, Model)> {
    let list = hid.list(VID);
    let vendor = list.iter().any(|i| i.usage_page >= 0xFF00);
    list.into_iter()
        .filter(|i| !vendor || i.usage_page >= 0xFF00)
        .filter_map(|i| MODELS.iter().find(|m| m.pid == i.pid).map(|m| (i, *m)))
        .collect()
}

fn feature(dev: &HidDevice, data: &[u8]) -> Result<(), String> {
    dev.send_feature_report(data)?;
    sleep(DELAY);
    Ok(())
}

/// Obroty grup z odpowiedzi huba (`report[0]` = numer raportu).
fn parse_rpms(report: &[u8], v2: bool) -> Option<[Option<f32>; GROUPS]> {
    let at = if v2 { 2 } else { 1 };
    let data = report.get(at..at + 2 * GROUPS)?;
    let mut out = [None; GROUPS];
    for (g, o) in out.iter_mut().enumerate() {
        let rpm = u16::from_be_bytes([data[2 * g], data[2 * g + 1]]);
        *o = (rpm <= RPM_MAX).then_some(rpm as f32);
    }
    Some(out)
}

/// Obroty czterech grup (`None` - odczyt poza zakresem).
pub fn read_rpms(dev: &HidDevice, model: Model) -> Result<[Option<f32>; GROUPS], String> {
    let _bus = BUS.lock().unwrap_or_else(|e| e.into_inner());
    feature(dev, &[REPORT, 0x50, 0x00])?;
    let report = dev.input_report(REPORT)?;
    parse_rpms(&report, model.v2).ok_or_else(|| format!("{}: krótka odpowiedź / short reply", model.name))
}

fn control_mask(group: usize, board: bool) -> u8 {
    (1u8 << (group + 4)) | (u8::from(board) << group)
}

/// Stała prędkość grupy w procentach (sterowanie przejmuje hub).
pub fn set_speed(dev: &HidDevice, model: Model, group: usize, percent: u8) -> Result<(), String> {
    let _bus = BUS.lock().unwrap_or_else(|e| e.into_inner());
    feature(dev, &[REPORT, 0x10, model.sync, control_mask(group, false), 0, 0])?;
    feature(dev, &[REPORT, 0x20 | group as u8, 0x00, percent.min(100)])
}

/// Oddaje grupę złączu wentylatora płyty głównej (sygnał PWM z płyty).
pub fn follow_board(dev: &HidDevice, model: Model, group: usize) -> Result<(), String> {
    let _bus = BUS.lock().unwrap_or_else(|e| e.into_inner());
    feature(dev, &[REPORT, 0x10, model.sync, control_mask(group, true), 0, 0])
}

// ------------------------------ podświetlenie ------------------------------

const EFFECTS: &[super::Effect] = &[
    super::Effect::Static,
    super::Effect::Breathing,
    super::Effect::ColorCycle,
    super::Effect::Rainbow,
];
const BRIGHT_FULL: u8 = 0;
const BRIGHT_OFF: u8 = 8;

/// Raport kolorów portu: każda dioda w kolejności R, B, G.
fn color_report(port: u8, leds: usize, [r, g, b]: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + 3 * leds);
    out.extend([REPORT, 0x30 | port]);
    for _ in 0..leds {
        out.extend([r, b, g]);
    }
    out
}

/// Tryby pierścienia wewnętrznego i zewnętrznego AL V2.
fn modes(effect: super::Effect, off: bool) -> (u8, u8) {
    use super::Effect;
    if off {
        return (0, 0);
    }
    match effect {
        Effect::Breathing => (2, 2),
        Effect::ColorCycle => (4, 4),
        Effect::Rainbow => (5, 43),
        Effect::Static | Effect::Flashing => (1, 1),
    }
}

struct Hub {
    dev: HidDevice,
    id: String,
    name: &'static str,
}

impl super::Device for Hub {
    fn info(&self) -> super::Info {
        super::Info {
            id: self.id.clone(),
            name: self.name.to_owned(),
            family: super::Family::LianLi,
            detail: crate::i18n::tr("4 grupy, pierścień wewnętrzny i zewnętrzny", "4 groups, inner and outer ring").to_owned(),
            restores: false,
            effects: EFFECTS.to_vec(),
        }
    }

    fn apply(&mut self, s: &super::Setting) -> Result<(), String> {
        let _bus = BUS.lock().unwrap_or_else(|e| e.into_inner());
        let off = s.mode != super::Mode::Color;
        let (inner, outer) = modes(s.effect_for(EFFECTS), off);
        // Szybkość huba: 2 najwolniej, 0 średnio, 254 najszybciej.
        let speed = [2u8, 0, 254][s.speed.level() as usize];
        let brightness = if off { BRIGHT_OFF } else { BRIGHT_FULL };
        let err = |e| hid::err(self.name, e);
        for group in 0..GROUPS as u8 {
            for (port, leds, mode) in [(group * 2, 8, inner), (group * 2 + 1, 12, outer)] {
                self.dev.write(&color_report(port, leds * FANS_PER_GROUP, s.rgb())).map_err(err)?;
                sleep(DELAY);
                feature(&self.dev, &[REPORT, 0x10 | port, mode, speed, 0, brightness]).map_err(err)?;
            }
        }
        feature(&self.dev, &[REPORT, 0x60, 0x00, 0x01]).map_err(err)
    }

    fn release(&mut self) -> Result<(), String> {
        Ok(())
    }
}

pub fn discover(hid: &Hid) -> Result<Vec<Box<dyn super::Device>>, String> {
    let mut out: Vec<Box<dyn super::Device>> = Vec::new();
    for (n, (iface, model)) in interfaces(hid).into_iter().filter(|(_, m)| m.pid == PID_AL_V2).enumerate() {
        let Ok(dev) = hid.open(&iface) else {
            continue;
        };
        out.push(Box::new(Hub { dev, id: hid::id("lianli", &iface, n), name: model.name }));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpms_v2_skip_header_byte() {
        let report = [REPORT, 0xAA, 0x03, 0xE8, 0x00, 0x00, 0x05, 0xDC, 0xFF, 0xFF, 0, 0];
        assert_eq!(parse_rpms(&report, true), Some([Some(1000.0), Some(0.0), Some(1500.0), None]));
        assert_eq!(parse_rpms(&report[..6], true), None);
    }

    #[test]
    fn rpms_v1_start_after_report_id() {
        let report = [REPORT, 0x03, 0xE8, 0x04, 0xB0, 0, 0, 0, 0];
        assert_eq!(parse_rpms(&report, false), Some([Some(1000.0), Some(1200.0), Some(0.0), Some(0.0)]));
    }

    #[test]
    fn control_mask_selects_group_and_owner() {
        assert_eq!(control_mask(0, false), 0x10);
        assert_eq!(control_mask(2, true), 0x44);
    }

    #[test]
    fn color_report_orders_red_blue_green() {
        assert_eq!(color_report(3, 2, [1, 2, 3]), vec![REPORT, 0x33, 1, 3, 2, 1, 3, 2]);
    }
}
