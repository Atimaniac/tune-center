//! Protokół lokalny Tuya 3.3 (TCP 6668): ramki, szyfrowanie wiadomości
//! kluczem lokalnym urządzenia i odczyt odpowiedzi; rozgłoszenia UDP 6667
//! (adres i wersja urządzeń w sieci).
//!
//! Ramka: 0x000055AA, numer, polecenie, długość (dane + 8), dane, CRC-32
//! wszystkiego przed nią, 0x0000AA55. Dane to JSON zaszyfrowany AES-128-ECB;
//! poza zapytaniami (9, 10, 18) poprzedza go nagłówek "3.3" + 12 zer.
//! Odpowiedzi mają zwykle 4 bajty kodu powrotu przed danymi.

use super::crypto;

pub const HEARTBEAT: u32 = 9;
pub const QUERY: u32 = 10;
pub const STATUS: u32 = 8;
const PREFIX: u32 = 0x0000_55AA;
const SUFFIX: u32 = 0x0000_AA55;

/// Wiadomość od urządzenia.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub cmd: u32,
    /// Odszyfrowany JSON (albo pusty).
    pub json: String,
}

pub fn frame(seq: u32, cmd: u32, json: &str, key: &[u8]) -> Result<Vec<u8>, String> {
    let mut payload = Vec::new();
    if !matches!(cmd, HEARTBEAT | QUERY | 18 | 64) {
        payload.extend_from_slice(b"3.3");
        payload.extend_from_slice(&[0u8; 12]);
    }
    payload.extend(crypto::aes_encrypt(key, json.as_bytes())?);
    let mut f = Vec::with_capacity(payload.len() + 24);
    for v in [PREFIX, seq, cmd, payload.len() as u32 + 8] {
        f.extend_from_slice(&v.to_be_bytes());
    }
    f.extend(payload);
    let crc = crypto::crc32(&f);
    f.extend_from_slice(&crc.to_be_bytes());
    f.extend_from_slice(&SUFFIX.to_be_bytes());
    Ok(f)
}

/// Dane ramki na tekst: bez kodu powrotu i nagłówka wersji, odszyfrowane.
pub fn decode(payload: &[u8], key: &[u8]) -> String {
    for skip in [0usize, 4] {
        let Some(mut p) = payload.get(skip..) else { continue };
        if p.len() >= 15 && p.starts_with(b"3.") {
            p = &p[15..];
        }
        if p.is_empty() {
            return String::new();
        }
        if p[0] == b'{' {
            return String::from_utf8_lossy(p).into_owned();
        }
        if p.len() % 16 == 0 {
            if let Ok(plain) = crypto::aes_decrypt(key, p) {
                if plain.first() == Some(&b'{') {
                    return String::from_utf8_lossy(&plain).into_owned();
                }
            }
        }
    }
    String::new()
}

/// Bufor strumienia: wyjmuje pełne ramki, pomija śmieci przed prefiksem.
#[derive(Default)]
pub struct Reader {
    buf: Vec<u8>,
}

impl Reader {
    pub fn push(&mut self, data: &[u8], key: &[u8]) -> Vec<Message> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            let Some(start) = self.buf.windows(4).position(|w| w == PREFIX.to_be_bytes()) else {
                // Zostaw ewentualny początek prefiksu.
                let keep = self.buf.len().min(3);
                self.buf.drain(..self.buf.len() - keep);
                break;
            };
            self.buf.drain(..start);
            if self.buf.len() < 16 {
                break;
            }
            let be = |o: usize| u32::from_be_bytes([self.buf[o], self.buf[o + 1], self.buf[o + 2], self.buf[o + 3]]);
            let (cmd, len) = (be(8), be(12) as usize);
            if !(8..=65_536).contains(&len) {
                self.buf.drain(..4);
                continue;
            }
            if self.buf.len() < 16 + len {
                break;
            }
            let payload = self.buf[16..16 + len - 8].to_vec();
            self.buf.drain(..16 + len);
            out.push(Message { cmd, json: decode(&payload, key) });
        }
        out
    }
}

/// Wartości punktów danych (DP) z wiadomości; `cid` - tylko dla tego
/// podurządzenia bramki (wiadomość z innym `cid` jest pomijana).
pub fn dps(json: &str, cid: Option<&str>) -> Vec<(String, serde_json::Value)> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    let body = if v.get("dps").is_some() { &v } else { v.get("data").unwrap_or(&v) };
    let from = body.get("cid").or_else(|| v.get("cid")).and_then(|c| c.as_str());
    if let (Some(want), Some(from)) = (cid, from) {
        if want != from {
            return Vec::new();
        }
    }
    body.get("dps")
        .and_then(|d| d.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

/// Klucz rozgłoszeń UDP (wspólny dla wszystkich urządzeń 3.3).
fn udp_key() -> Vec<u8> {
    crypto::md5(b"yGAdlopoPVldABfn")
}

/// Rozgłoszenie urządzenia: (id, adres IP, wersja protokołu).
pub fn parse_broadcast(data: &[u8]) -> Option<(String, String, String)> {
    if data.len() < 28 || data[..4] != PREFIX.to_be_bytes() {
        return None;
    }
    let len = u32::from_be_bytes([data[12], data[13], data[14], data[15]]) as usize;
    let payload = data.get(16..16 + len.checked_sub(8)?)?;
    let text = decode(payload, &udp_key());
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some((v["gwId"].as_str()?.to_owned(), v["ip"].as_str()?.to_owned(), v["version"].as_str().unwrap_or("3.3").to_owned()))
}

/// Nasłuch rozgłoszeń przez `secs` sekund: urządzenia Tuya w sieci.
pub fn discover(secs: u64) -> Vec<(String, String, String)> {
    let mut found: Vec<(String, String, String)> = Vec::new();
    let Ok(sock) = std::net::UdpSocket::bind(("0.0.0.0", 6667)) else { return found };
    let _ = sock.set_read_timeout(Some(std::time::Duration::from_millis(500)));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    let mut buf = [0u8; 2048];
    while std::time::Instant::now() < end {
        if let Ok((n, _)) = sock.recv_from(&mut buf) {
            if let Some(d) = parse_broadcast(&buf[..n]) {
                if !found.iter().any(|f| f.0 == d.0) {
                    found.push(d);
                }
            }
        }
    }
    found
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn frame_round_trip() {
        let key = b"0123456789abcdef";
        let f = frame(7, QUERY, r#"{"cid":"x","t":1}"#, key).unwrap();
        assert_eq!(&f[..4], &PREFIX.to_be_bytes());
        assert_eq!(&f[f.len() - 4..], &SUFFIX.to_be_bytes());
        assert_eq!(crypto::crc32(&f[..f.len() - 8]).to_be_bytes(), f[f.len() - 8..f.len() - 4]);
        // Odpowiedź jak z bramki: śmieci, kod powrotu, potem ramka w dwóch kawałkach.
        let mut payload = vec![0, 0, 0, 0];
        payload.extend(b"3.3");
        payload.extend([0u8; 12]);
        payload.extend(crypto::aes_encrypt(key, br#"{"dps":{"19":800},"cid":"x"}"#).unwrap());
        let mut resp = vec![1, 2, 3];
        for v in [PREFIX, 1, STATUS, payload.len() as u32 + 8] {
            resp.extend(v.to_be_bytes());
        }
        resp.extend(&payload);
        let crc = crypto::crc32(&resp[3..]);
        resp.extend(crc.to_be_bytes());
        resp.extend(SUFFIX.to_be_bytes());
        let mut r = Reader::default();
        assert!(r.push(&resp[..20], key).is_empty());
        let msgs = r.push(&resp[20..], key);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].cmd, STATUS);
        assert_eq!(dps(&msgs[0].json, Some("x")), vec![("19".to_owned(), serde_json::json!(800))]);
        assert!(dps(&msgs[0].json, Some("other")).is_empty());
    }

    #[test]
    fn nested_dps_and_broadcast() {
        let j = r#"{"data":{"dps":{"17":1848590},"cid":"a1"},"t":5}"#;
        assert_eq!(dps(j, Some("a1")).len(), 1);
        let body = br#"{"ip":"192.168.1.14","gwId":"bf20","active":2,"version":"3.3"}"#;
        let mut payload = vec![0, 0, 0, 0];
        payload.extend(crypto::aes_encrypt(&udp_key(), body).unwrap());
        let mut f = Vec::new();
        for v in [PREFIX, 0, 0x13, payload.len() as u32 + 8] {
            f.extend(v.to_be_bytes());
        }
        f.extend(&payload);
        f.extend([0u8; 8]);
        assert_eq!(parse_broadcast(&f), Some(("bf20".into(), "192.168.1.14".into(), "3.3".into())));
    }
}
