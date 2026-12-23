//! Odczyt sparowanego gniazdka na żywo: stałe połączenie TCP z bramką (albo
//! gniazdkiem Wi-Fi), nasłuch zgłoszeń, zapytanie co 15 s i sygnał
//! podtrzymania co 10 s. Gniazdka Zigbee wysyłają moc tylko przy większej
//! zmianie, a bramka na zapytanie podaje ostatnią zapamiętaną wartość - stąd
//! "zgłoszone X s temu". Program niczego nie przełącza, tylko czyta.
//! Licznik energii gniazdka trafia do licznika kWh (`energy_log`).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::protocol::{self, Reader, HEARTBEAT, QUERY, STATUS};
use super::store::{self, Paired};

/// Okno wykresu zgłoszonych wartości.
pub const WINDOW: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub connected: bool,
    pub error: Option<String>,
    pub power_w: Option<f32>,
    pub voltage_v: Option<f32>,
    pub current_a: Option<f32>,
    /// Licznik gniazdka (kWh od początku jego pracy).
    pub meter_kwh: Option<f64>,
    /// Kiedy przyszła ostatnia nowa wartość mocy.
    pub changed: Option<Instant>,
    /// Zgłoszone wartości mocy z ostatnich 30 minut.
    pub history: Vec<(Instant, f32)>,
    /// Przyrosty licznika zauważone na żywo: (kiedy, kWh) z ostatnich 30 min.
    pub meter_steps: Vec<(Instant, f64)>,
}

impl Reading {
    fn power_now(&self) -> Option<f32> {
        self.power_w.filter(|_| self.connected)
    }

    /// Moc średnia z licznika energii i czas, z którego policzona: między
    /// pierwszym a ostatnim przyrostem z ostatnich 30 minut (licznik rośnie co
    /// 10 Wh i jest zgłaszany niezawodnie, w przeciwieństwie do mocy).
    pub fn meter_avg(&self) -> Option<(f32, Duration)> {
        let (first, last) = (self.meter_steps.first()?, self.meter_steps.last()?);
        let span = last.0.duration_since(first.0);
        if span < Duration::from_secs(30) {
            return None;
        }
        Some((((last.1 - first.1) * 1000.0 / (span.as_secs_f64() / 3600.0)) as f32, span))
    }
}

pub struct Live {
    reading: Arc<Mutex<Reading>>,
    paired: Arc<Mutex<Option<Paired>>>,
    reload: Arc<AtomicBool>,
}

fn scaled(v: &serde_json::Value, scale: i32) -> Option<f64> {
    Some(v.as_f64()? / 10f64.powi(scale))
}

impl Live {
    pub fn start(repaint: impl Fn() + Send + 'static) -> Self {
        let live = Self { reading: Arc::default(), paired: Arc::new(Mutex::new(store::load())), reload: Arc::default() };
        let (reading, paired, reload) = (live.reading.clone(), live.paired.clone(), live.reload.clone());
        crate::spawn("tuya", move || run(&reading, &paired, &reload, &repaint));
        live
    }

    pub fn reading(&self) -> Reading {
        self.reading.lock().map(|r| r.clone()).unwrap_or_default()
    }

    /// Moc z gniazdka (W), dopóki jest z nim połączenie; po jego utracie
    /// `None`, żeby inne ekrany nie pokazywały starej wartości jako bieżącej.
    pub fn power_w(&self) -> Option<f32> {
        self.reading.lock().ok().and_then(|r| r.power_now())
    }

    pub fn paired(&self) -> Option<Paired> {
        self.paired.lock().ok().and_then(|p| p.clone())
    }

    /// Nowe parowanie (zapisane w pliku) albo odłączenie (`None`).
    pub fn set(&self, p: Option<Paired>) -> Result<(), String> {
        match &p {
            Some(p) => store::save(p)?,
            None => store::remove(),
        }
        if let Ok(mut slot) = self.paired.lock() {
            *slot = p;
        }
        if let Ok(mut r) = self.reading.lock() {
            *r = Reading::default();
        }
        self.reload.store(true, Ordering::Relaxed);
        Ok(())
    }
}

fn run(reading: &Mutex<Reading>, paired: &Mutex<Option<Paired>>, reload: &AtomicBool, repaint: &dyn Fn()) {
    loop {
        reload.store(false, Ordering::Relaxed);
        let Some(p) = paired.lock().ok().and_then(|p| p.clone()) else {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        let result = session(&p, reading, reload, repaint);
        if reload.load(Ordering::Relaxed) {
            continue;
        }
        if let Ok(mut r) = reading.lock() {
            r.connected = false;
            r.error = result.err();
        }
        repaint();
        // Adres bramki mógł się zmienić (DHCP): szukamy jej rozgłoszeń.
        if let Some((_, ip, version)) = protocol::discover(8).into_iter().find(|d| d.0 == p.host_id) {
            if ip != p.host_ip {
                let mut np = p.clone();
                np.host_ip = ip;
                np.version = version;
                let _ = store::save(&np);
                if let Ok(mut slot) = paired.lock() {
                    *slot = Some(np);
                }
                continue;
            }
        }
        for _ in 0..20 {
            if reload.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

fn session(p: &Paired, reading: &Mutex<Reading>, reload: &AtomicBool, repaint: &dyn Fn()) -> Result<(), String> {
    let key = p.local_key()?.into_bytes();
    let addr: SocketAddr = format!("{}:6668", p.host_ip).parse().map_err(|_| crate::i18n::tr("zły adres bramki", "bad gateway address").to_owned())?;
    let mut sock = TcpStream::connect_timeout(&addr, Duration::from_secs(4))
        .map_err(|e| crate::trf!("bramka {} nie odpowiada ({e})", "gateway {} does not answer ({e})", p.host_ip))?;
    sock.set_read_timeout(Some(Duration::from_millis(500))).map_err(|e| e.to_string())?;
    let _ = sock.set_nodelay(true);
    let mut seq = 1u32;
    let mut send = |sock: &mut TcpStream, cmd: u32, json: String| -> Result<(), String> {
        let f = protocol::frame(seq, cmd, &json, &key)?;
        seq = seq.wrapping_add(1);
        sock.write_all(&f).map_err(|e| e.to_string())
    };
    let now_s = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let query = || match &p.cid {
        Some(cid) => format!(r#"{{"cid":"{cid}","t":{}}}"#, now_s()),
        None => format!(r#"{{"gwId":"{0}","devId":"{0}","uid":"{0}","t":"{1}"}}"#, p.host_id, now_s()),
    };
    let beat = format!(r#"{{"gwId":"{0}","devId":"{0}"}}"#, p.host_id);
    send(&mut sock, QUERY, query())?;
    let (mut last_query, mut last_beat, mut last_msg) = (Instant::now(), Instant::now(), Instant::now());
    let mut reader = Reader::default();
    let mut buf = [0u8; 4096];
    loop {
        if reload.load(Ordering::Relaxed) {
            return Ok(());
        }
        match sock.read(&mut buf) {
            Ok(0) => return Err(crate::i18n::tr("bramka zamknęła połączenie", "the gateway closed the connection").into()),
            Ok(n) => {
                for m in reader.push(&buf[..n], &key) {
                    last_msg = Instant::now();
                    if apply(p, &m, reading) {
                        repaint();
                    }
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.to_string()),
        }
        if last_beat.elapsed() >= Duration::from_secs(10) {
            last_beat = Instant::now();
            send(&mut sock, HEARTBEAT, beat.clone())?;
        }
        if last_query.elapsed() >= Duration::from_secs(15) {
            last_query = Instant::now();
            send(&mut sock, QUERY, query())?;
        }
        if last_msg.elapsed() >= Duration::from_secs(45) {
            return Err(crate::i18n::tr("bramka przestała odpowiadać", "the gateway stopped answering").into());
        }
    }
}

/// Wartości z wiadomości do odczytu; `true`, gdy coś się zmieniło.
fn apply(p: &Paired, m: &protocol::Message, reading: &Mutex<Reading>) -> bool {
    let values = protocol::dps(&m.json, p.cid.as_deref());
    let Ok(mut r) = reading.lock() else { return false };
    let first = !r.connected;
    r.connected = true;
    r.error = None;
    let mut changed = first;
    let get = |slot: Option<(u32, i32)>| slot.and_then(|(dp, scale)| values.iter().find(|(k, _)| k == &dp.to_string()).and_then(|(_, v)| scaled(v, scale)));
    if let Some(w) = get(p.dps.power) {
        let w = w as f32;
        if r.power_w != Some(w) || m.cmd == STATUS {
            // Pierwsza wartość po połączeniu to zapamiętany stan bramki o
            // nieznanym wieku - nie jest „zgłoszeniem”.
            if r.power_w.is_some() || m.cmd == STATUS {
                r.changed = Some(Instant::now());
            }
            r.power_w = Some(w);
            r.history.push((Instant::now(), w));
            r.history.retain(|(t, _)| t.elapsed() <= WINDOW);
            changed = true;
        }
    }
    if let Some(v) = get(p.dps.voltage) {
        changed |= r.voltage_v.replace(v as f32) != Some(v as f32);
    }
    if let Some(a) = get(p.dps.current) {
        changed |= r.current_a.replace(a as f32) != Some(a as f32);
    }
    if let Some(kwh) = get(p.dps.energy) {
        // Stary, zapamiętany stan z bramki po nowszym zgłoszeniu (mały spadek)
        // nie cofa licznika - inaczej ten sam przyrost liczyłby się drugi raz.
        let stale = r.meter_kwh.is_some_and(|old| kwh < old && old - kwh < 1.0);
        if !stale {
            // Przyrost zauważony na żywo (nie pierwsza wartość po połączeniu).
            if r.meter_kwh.is_some_and(|old| kwh > old) {
                r.meter_steps.push((Instant::now(), kwh));
                r.meter_steps.retain(|(t, _)| t.elapsed() <= WINDOW);
            }
            changed |= r.meter_kwh.replace(kwh) != Some(kwh);
        }
        crate::energy_log::plug_meter(&p.plug_id, kwh);
    }
    changed
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn values_are_scaled_and_filtered_by_cid() {
        let p = Paired { cid: Some("c1".into()), dps: store::Dps::default_plug(), ..Default::default() };
        let r = Mutex::new(Reading::default());
        let m = protocol::Message { cmd: QUERY, json: r#"{"dps":{"18":476,"19":800,"20":2360},"cid":"c1"}"#.into() };
        assert!(apply(&p, &m, &r));
        let got = r.lock().unwrap().clone();
        assert_eq!(got.power_w, Some(80.0));
        assert_eq!(got.voltage_v, Some(236.0));
        assert!((got.current_a.unwrap() - 0.476).abs() < 1e-6);
        assert_eq!(got.history.len(), 1);
        // Ta sama moc z zapytania nie jest nowym zgłoszeniem.
        assert!(!apply(&p, &m, &r));
        assert_eq!(r.lock().unwrap().history.len(), 1);
        let other = protocol::Message { cmd: STATUS, json: r#"{"dps":{"19":1110},"cid":"c2"}"#.into() };
        assert!(!apply(&p, &other, &r));
        assert_eq!(r.lock().unwrap().power_w, Some(80.0));
    }

    #[test]
    fn power_is_current_only_while_connected() {
        let mut r = Reading { power_w: Some(312.0), connected: true, ..Default::default() };
        assert_eq!(r.power_now(), Some(312.0));
        r.connected = false;
        assert_eq!(r.power_now(), None);
    }

    #[test]
    fn average_from_meter_steps() {
        let now = Instant::now();
        let mut r = Reading::default();
        assert!(r.meter_avg().is_none());
        // 10 Wh w 6 minut = 100 W.
        r.meter_steps = vec![(now - Duration::from_secs(360), 1848.60), (now, 1848.61)];
        let (w, span) = r.meter_avg().unwrap();
        assert!((w - 100.0).abs() < 0.5, "{w}");
        assert_eq!(span.as_secs(), 360);
        // Pierwsza wartość po połączeniu nie jest przyrostem.
        let p = Paired { cid: Some("c1".into()), dps: store::Dps::default_plug(), ..Default::default() };
        let rr = Mutex::new(Reading::default());
        let m = |kwh: u64| protocol::Message { cmd: STATUS, json: format!(r#"{{"dps":{{"17":{kwh}}},"cid":"c1"}}"#) };
        apply(&p, &m(1848600), &rr);
        assert!(rr.lock().unwrap().meter_steps.is_empty());
        apply(&p, &m(1848610), &rr);
        assert_eq!(rr.lock().unwrap().meter_steps.len(), 1);
        // Stary stan z bramki, potem znów nowy: bez drugiego przyrostu.
        apply(&p, &m(1848600), &rr);
        apply(&p, &m(1848610), &rr);
        assert_eq!(rr.lock().unwrap().meter_steps.len(), 1);
        assert_eq!(rr.lock().unwrap().meter_kwh, Some(1848.61));
    }
}

