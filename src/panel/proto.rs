//! Protokół panelu na biurku: linie JSON po porcie szeregowym (115200, 8N1).
//!
//! Panel → PC: `hello` po starcie i dopóki nie ma danych, `profile` i `fan`
//! po dotknięciu ekranu. PC → panel: `layout` (co pokazać) po `hello` i po
//! każdej zmianie, `data` (wartości) co sekundę.

use serde_json::{json, Value};

/// Pola na odczyty: dwa duże i cztery małe.
pub const SLOTS: usize = 6;
pub const FANS: usize = 3;
pub const PROFILES: usize = 3;
/// Najdłuższa linia od panelu; dłuższa to śmieci.
pub const MAX_LINE: usize = 512;

/// Pole na ekranie.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub label: String,
    pub unit: String,
    pub decimals: u8,
    /// Od tej wartości liczba jest bursztynowa.
    pub warn: Option<f32>,
    /// Góra wykresu; `None` - według jednostki.
    pub max: Option<f32>,
    /// Numer wentylatora pokazywanego przy dużym polu.
    pub fan: Option<usize>,
}

/// Wentylator na ekranie.
#[derive(Clone, Debug, PartialEq)]
pub struct FanSlot {
    pub name: String,
    pub min: u32,
}

/// Wartości do pokazania.
#[derive(Clone, Debug, Default)]
pub struct Data {
    pub values: [Option<f32>; SLOTS],
    pub load: [Option<f32>; 2],
    /// Wysterowanie w procentach i obroty.
    pub fans: [(f32, f32); FANS],
    /// Numer aktywnego profilu; `None` - działa inny niż trzy na ekranie.
    pub profile: Option<usize>,
    pub manual: bool,
    /// Podzespół, który przekroczył próg temperatury: cały ekran robi się
    /// czerwony. Starszy firmware pomija to pole.
    pub alarm: Option<String>,
}

/// Wiadomość od panelu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Message {
    Hello,
    Profile(usize),
    Fan(usize, u32),
}

/// Zakres wykresu dla jednostki.
fn range(unit: &str) -> (f32, f32) {
    match unit {
        "°C" => (30.0, 95.0),
        "W" => (0.0, 400.0),
        "RPM" => (0.0, 3000.0),
        "MHz" => (0.0, 6000.0),
        _ => (0.0, 100.0),
    }
}

pub fn layout(slots: &[Slot; SLOTS], fans: &[FanSlot; FANS], profiles: &[String; PROFILES]) -> String {
    let slots: Vec<Value> = slots
        .iter()
        .map(|s| {
            let (min, max) = range(&s.unit);
            let max = s.max.unwrap_or(max);
            json!({
                "label": s.label, "unit": s.unit, "dec": s.decimals, "warn": s.warn,
                "fan": s.fan.map_or(-1, |f| f as i64), "min": min, "max": max,
            })
        })
        .collect();
    let fans: Vec<Value> = fans.iter().enumerate().map(|(i, f)| json!({"id": i.to_string(), "name": f.name, "min": f.min})).collect();
    let profiles: Vec<Value> = profiles.iter().enumerate().map(|(i, n)| json!({"id": i.to_string(), "name": n})).collect();
    json!({"t": "layout", "slots": slots, "fans": fans, "profiles": profiles}).to_string()
}

pub fn data(d: &Data) -> String {
    // Dwa miejsca po przecinku wystarczą, a linia jest krótsza.
    let num = |v: &Option<f32>| match v {
        Some(v) if v.is_finite() => json!((*v as f64 * 100.0).round() / 100.0),
        _ => Value::Null,
    };
    let whole = |v: f32| if v.is_finite() { v.round() as i64 } else { 0 };
    json!({
        "t": "data",
        "v": d.values.iter().map(num).collect::<Vec<_>>(),
        "load": d.load.iter().map(num).collect::<Vec<_>>(),
        "fans": d.fans.iter().map(|(p, r)| json!([whole(*p), whole(*r)])).collect::<Vec<_>>(),
        "profile": d.profile.map(|p| p.to_string()).unwrap_or_default(),
        "manual": d.manual,
        "alarm": d.alarm.as_deref().unwrap_or_default(),
    })
    .to_string()
}

/// Wiadomość z jednej linii; `None` - linia nie jest poprawną wiadomością.
pub fn parse(line: &str) -> Option<Message> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    if v["t"] == "hello" {
        return Some(Message::Hello);
    }
    let id: usize = v["id"].as_str()?.parse().ok()?;
    match v["cmd"].as_str()? {
        "profile" if id < PROFILES => Some(Message::Profile(id)),
        "fan" if id < FANS => Some(Message::Fan(id, u32::try_from(v["pct"].as_u64()?).ok().filter(|p| *p <= 100)?)),
        _ => None,
    }
}

/// Skleja linie z kawałków odczytanych z portu.
#[derive(Default)]
pub struct Lines {
    buf: Vec<u8>,
    /// Trwa pomijanie zbyt długiej linii.
    skip: bool,
}

impl Lines {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        for &b in bytes {
            if b == b'\n' || b == b'\r' {
                if !self.skip && !self.buf.is_empty() {
                    out.push(String::from_utf8_lossy(&self.buf).into_owned());
                }
                self.buf.clear();
                self.skip = false;
            } else if self.buf.len() < MAX_LINE {
                self.buf.push(b);
            } else {
                self.skip = true;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_valid_messages() {
        assert_eq!(parse(r#"{"t":"hello","fw":"1.0","w":800,"h":480}"#), Some(Message::Hello));
        assert_eq!(parse(r#"{"cmd":"profile","id":"2"}"#), Some(Message::Profile(2)));
        assert_eq!(parse(r#"{"cmd":"fan","id":"0","pct":45}"#), Some(Message::Fan(0, 45)));
        for bad in [
            "", "# plytka V1.0", "{", "[]", "5", r#"{"cmd":"profile","id":"3"}"#, r#"{"cmd":"profile","id":"cichy"}"#,
            r#"{"cmd":"fan","id":"0"}"#, r#"{"cmd":"fan","id":"0","pct":101}"#, r#"{"cmd":"fan","id":"0","pct":-5}"#,
            r#"{"cmd":"fan","id":"9","pct":50}"#, r#"{"cmd":"format","id":"0"}"#,
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn joins_lines_and_drops_too_long_ones() {
        let mut l = Lines::default();
        assert!(l.push(b"{\"t\":").is_empty());
        assert_eq!(l.push(b"\"hello\"}\r\nabc\n\n"), vec![r#"{"t":"hello"}"#, "abc"]);
        assert!(l.push(&[b'x'; MAX_LINE + 50]).is_empty());
        assert_eq!(l.push(b"yyy\nok\n"), vec!["ok"]);
    }

    #[test]
    fn data_has_no_invalid_numbers() {
        let d = Data { values: [Some(56.123), Some(f32::NAN), None, None, None, None], fans: [(30.4, 598.7), (f32::NAN, 0.0), (0.0, 0.0)], ..Default::default() };
        let v: Value = serde_json::from_str(&data(&d)).unwrap();
        assert_eq!(v["v"], json!([56.12, null, null, null, null, null]));
        assert_eq!(v["fans"], json!([[30, 599], [0, 0], [0, 0]]));
        assert_eq!(v["profile"], "");
        assert_eq!(v["alarm"], "");
        let v: Value = serde_json::from_str(&data(&Data { alarm: Some("GPU".into()), ..Default::default() })).unwrap();
        assert_eq!(v["alarm"], "GPU");
    }
}
