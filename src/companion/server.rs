//! Serwer danych dla drugiego ekranu (tablet, telefon, przeglądarka): mały
//! serwer HTTP. Udostępnia katalog odczytów, które program ma w tej chwili,
//! ich wartości i strumień wartości na żywo (Server-Sent Events). Serwer
//! tylko podaje odczyty; niczego nie zmienia w komputerze.
//!
//! Dostęp: zawsze z tego komputera (127.0.0.1, także tablet po USB przez
//! `adb reverse`). W trybie sieci lokalnej (Wi-Fi) serwer słucha na
//! wszystkich adresach, a urządzenia z sieci muszą podać kod dostępu:
//! parametr `key=` albo nagłówek `X-Tune-Key`. Tablet znajduje komputer
//! rozgłoszeniem UDP: datagram `TUNECENTER_DISCOVER` na port serwera,
//! odpowiedź JSON `{"app","name","port","version","api"}`.
//!
//! API (wersja 1, wszystko w JSON, UTF-8):
//! - `GET /api/v1/info` - program, wersja, wersja API, język, nazwa
//!   komputera i `auth` (czy zapytanie ma dostęp do odczytów); bez kodu;
//! - `GET /api/v1/metrics` - katalog: `{"metrics":[{id,label,group,unit,kind,decimals}]}`;
//! - `GET /api/v1/values?ids=a,b` - jedna próbka: `{"t":ms,"v":{"a":1.5,"b":null}}`
//!   (bez `ids` - wszystkie odczyty);
//! - `GET /api/v1/stream?ids=a,b&hz=4` - strumień SSE: zdarzenie `metrics`
//!   (katalog) na początku i po każdej jego zmianie, potem `values` (jak
//!   wyżej) `hz` razy na sekundę (1-10);
//! - `GET /` - prosta strona podglądu w przeglądarce.
//!
//! Plik nie zależy od reszty programu (tylko `serde` i `serde_json`).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{json, Value};

/// Wersja API (zmienia się tylko przy zmianach niezgodnych wstecz).
pub const API_VERSION: u32 = 1;

/// Najwięcej jednoczesnych połączeń (strumieni i zapytań).
const MAX_CONNECTIONS: usize = 8;

/// Rodzaj wartości odczytu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Number,
    Text,
}

/// Opis jednego odczytu w katalogu.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Metric {
    /// Stały identyfikator (małe litery ASCII, cyfry, `.` i `_`), np. "gpu.temp".
    pub id: String,
    /// Nazwa do pokazania, w języku programu.
    pub label: String,
    /// Grupa, np. "GPU", "CPU", "FPS".
    pub group: String,
    /// Jednostka, np. "°C", "W", "%"; pusto - bez jednostki.
    pub unit: String,
    pub kind: Kind,
    /// Sugerowana liczba miejsc po przecinku.
    pub decimals: u8,
}

impl Metric {
    pub fn number(id: &str, label: &str, group: &str, unit: &str, decimals: u8) -> Self {
        Self { id: id.to_owned(), label: label.to_owned(), group: group.to_owned(), unit: unit.to_owned(), kind: Kind::Number, decimals }
    }

    pub fn text(id: &str, label: &str, group: &str) -> Self {
        Self { id: id.to_owned(), label: label.to_owned(), group: group.to_owned(), unit: String::new(), kind: Kind::Text, decimals: 0 }
    }
}

/// Identyfikator z dowolnego tekstu: małe litery ASCII i cyfry, reszta jako
/// `_` (bez powtórzeń i bez `_` na końcach); polskie litery bez ogonków.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'ą' => 'a',
            'ć' => 'c',
            'ę' => 'e',
            'ł' => 'l',
            'ń' => 'n',
            'ó' => 'o',
            'ś' => 's',
            'ź' | 'ż' => 'z',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

/// Bieżące odczyty: katalog i wartości, wspólne dla programu i serwera.
#[derive(Default)]
struct State {
    metrics: Vec<Metric>,
    values: HashMap<String, Value>,
    /// Zmienia się przy każdej zmianie listy odczytów (nie wartości).
    catalog: u64,
    /// Ostatnie zapytanie z zewnątrz (do pomiarów tylko na czas połączenia).
    asked: Option<Instant>,
}

/// Tablica odczytów: program ją wypełnia, serwer z niej czyta.
#[derive(Clone, Default)]
pub struct Board {
    state: Arc<Mutex<State>>,
    streams: Arc<AtomicUsize>,
}

impl Board {
    /// Nowe odczyty. Identyfikatory powtarzające się dostają końcówkę "_2",
    /// "_3"... (np. dwa dyski o tej samej nazwie).
    pub fn publish(&self, readings: Vec<(Metric, Value)>) {
        let mut metrics = Vec::with_capacity(readings.len());
        let mut values = HashMap::with_capacity(readings.len());
        for (mut m, v) in readings {
            if values.contains_key(&m.id) {
                let base = m.id.clone();
                let mut n = 2;
                while values.contains_key(&format!("{base}_{n}")) {
                    n += 1;
                }
                m.id = format!("{base}_{n}");
            }
            values.insert(m.id.clone(), v);
            metrics.push(m);
        }
        if let Ok(mut s) = self.state.lock() {
            if s.metrics != metrics {
                s.metrics = metrics;
                s.catalog += 1;
            }
            s.values = values;
        }
    }

    /// Ktoś czyta odczyty: jest otwarty strumień albo było zapytanie w
    /// ostatnich 10 s.
    pub fn active(&self) -> bool {
        self.streams.load(Ordering::Relaxed) > 0
            || self.state.lock().ok().and_then(|s| s.asked).is_some_and(|t| t.elapsed() < Duration::from_secs(10))
    }

    /// Liczba otwartych strumieni (podłączonych ekranów).
    pub fn streams(&self) -> usize {
        self.streams.load(Ordering::Relaxed)
    }

    fn touch(&self) {
        if let Ok(mut s) = self.state.lock() {
            s.asked = Some(Instant::now());
        }
    }

    fn catalog(&self) -> (u64, Value) {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (s.catalog, json!({ "metrics": s.metrics }))
    }

    /// Wartości wybranych odczytów (`None` - wszystkich); nieznany albo
    /// chwilowo niedostępny odczyt to `null`.
    fn values(&self, ids: Option<&[String]>) -> Value {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut v = serde_json::Map::new();
        match ids {
            Some(ids) => {
                for id in ids {
                    v.insert(id.clone(), s.values.get(id).cloned().unwrap_or(Value::Null));
                }
            }
            None => {
                for m in &s.metrics {
                    v.insert(m.id.clone(), s.values.get(&m.id).cloned().unwrap_or(Value::Null));
                }
            }
        }
        json!({ "t": now_ms(), "v": v })
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Datagram wyszukiwania serwerów w sieci lokalnej.
pub const DISCOVER: &[u8] = b"TUNECENTER_DISCOVER";

/// Dane stałe przekazywane do `/api/v1/info` i odpowiedzi na wyszukiwanie.
#[derive(Clone, Debug)]
pub struct Info {
    pub version: String,
    pub lang: fn() -> &'static str,
    /// Nazwa komputera (pokazywana na liście w aplikacji).
    pub name: String,
}

/// Kto ma dostęp.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// Serwer słucha w sieci lokalnej (nie tylko na 127.0.0.1).
    pub lan: bool,
    /// Kod dostępu dla urządzeń z sieci.
    pub key: String,
}

/// Nowy kod dostępu: 6 cyfr z losowego ziarna systemu.
pub fn new_key() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    format!("{:06}", h.finish() % 1_000_000)
}

/// Adres tego komputera w sieci lokalnej (ten, przez który idzie ruch na
/// zewnątrz); nic nie jest wysyłane.
pub fn lan_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// Licznik zmniejszany także wtedy, gdy wątek połączenia zakończy się błędem.
struct Counted(Arc<AtomicUsize>);

impl Counted {
    fn new(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count.clone())
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Częstość strumienia z parametru `hz`: 1-10 na sekundę, domyślnie 2
/// ("nan" i "inf" to też poprawne liczby dla `parse`).
fn stream_hz(query: &HashMap<String, String>) -> f32 {
    query.get("hz").and_then(|h| h.parse::<f32>().ok()).filter(|h| h.is_finite()).unwrap_or(2.0).clamp(1.0, 10.0)
}

/// Działający serwer; zatrzymuje się przy `drop`.
pub struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    lan: bool,
    /// Wątki trzymające port: `drop` czeka na nie, żeby następny serwer mógł
    /// od razu zająć ten sam port.
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Server {
    /// Uruchamia serwer na `port` (0 - dowolny wolny): tylko na 127.0.0.1
    /// albo, w trybie sieci lokalnej, na wszystkich adresach, razem z
    /// odpowiadaniem na wyszukiwanie. Błąd - np. port zajęty.
    pub fn start(port: u16, board: Board, info: Info, access: Access) -> std::io::Result<Self> {
        let ip = if access.lan { Ipv4Addr::UNSPECIFIED } else { Ipv4Addr::LOCALHOST };
        let listener = TcpListener::bind(SocketAddr::from((ip, port)))?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let lan = access.lan;
        let mut threads = Vec::new();
        if access.lan {
            let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))?;
            socket.set_read_timeout(Some(Duration::from_millis(500)))?;
            let (info, flag) = (info.clone(), stop.clone());
            threads.push(std::thread::Builder::new().name("companion-discovery".into()).spawn(move || answer_discovery(&socket, port, &info, &flag))?);
        }
        let access = Arc::new(access);
        let flag = stop.clone();
        let open = Arc::new(AtomicUsize::new(0));
        threads.push(std::thread::Builder::new().name("companion-server".into()).spawn(move || {
            for conn in listener.incoming() {
                if flag.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(conn) = conn else { continue };
                if open.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                    let _ = respond(&conn, 503, "text/plain", b"busy");
                    continue;
                }
                // Gdy wątek nie powstanie, licznik zmniejsza porzucone domknięcie.
                let counted = Counted::new(&open);
                let (board, info, flag, access) = (board.clone(), info.clone(), flag.clone(), access.clone());
                let _ = std::thread::Builder::new().name("companion-conn".into()).spawn(move || {
                    let _counted = counted;
                    let _ = handle(conn, port, &board, &info, &access, &flag);
                });
            }
        })?);
        Ok(Self { port, stop, lan, threads })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

/// Odpowiada na datagramy wyszukiwania, aż serwer się zatrzyma.
fn answer_discovery(socket: &UdpSocket, port: u16, info: &Info, stop: &AtomicBool) {
    let reply = json!({ "app": "Tune Center", "name": info.name, "port": port, "version": info.version, "api": API_VERSION }).to_string();
    let mut buf = [0u8; 64];
    while !stop.load(Ordering::Relaxed) {
        if let Ok((n, from)) = socket.recv_from(&mut buf) {
            if buf[..n].trim_ascii() == DISCOVER {
                let _ = socket.send_to(reply.as_bytes(), from);
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Połączenie budzi wątek czekający w `accept`.
        let woken = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)), Duration::from_millis(200)).is_ok();
        // Datagram budzi wątek wyszukiwania (inaczej do 0,5 s).
        if self.lan {
            let _ = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).and_then(|s| s.send_to(b"stop", (Ipv4Addr::LOCALHOST, self.port)));
        }
        if woken {
            for t in self.threads.drain(..) {
                let _ = t.join();
            }
        }
    }
}

/// Zapytanie HTTP: metoda, ścieżka, parametry i nagłówek Host.
#[derive(Debug, PartialEq)]
struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    host: Option<String>,
    /// Kod dostępu z nagłówka `X-Tune-Key`.
    key: Option<String>,
}

/// Czyta nagłówek zapytania (najwyżej 8 KB).
fn read_request(stream: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream.take(8192));
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    let mut host = None;
    let mut key = None;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).ok()? == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((name, value)) = h.split_once(':') {
            if name.trim().eq_ignore_ascii_case("host") {
                host = Some(value.trim().to_ascii_lowercase());
            } else if name.trim().eq_ignore_ascii_case("x-tune-key") {
                key = Some(value.trim().to_owned());
            }
        }
    }
    let (path, query) = parse_target(&target);
    Some(Request { method, path, query, host, key })
}

/// Ścieżka i parametry z adresu, np. "/api/v1/stream?ids=a,b&hz=4".
fn parse_target(target: &str) -> (String, HashMap<String, String>) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query = query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decode(k), decode(v))
        })
        .collect();
    (path.to_owned(), query)
}

/// Dekodowanie %XX i `+` z adresu.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                match hex.ok_or(()) {
                    Ok(b) => {
                        out.push(b);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Lista identyfikatorów z parametru `ids` (oddzielone przecinkami).
fn ids_of(query: &HashMap<String, String>) -> Option<Vec<String>> {
    let ids: Vec<String> = query.get("ids")?.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
    (!ids.is_empty()).then_some(ids)
}

/// Host dozwolony: tylko adres lokalny (chroni przed stronami WWW, które
/// przez podmianę DNS chciałyby czytać serwer z przeglądarki na tym PC).
fn host_ok(host: Option<&str>, port: u16) -> bool {
    match host {
        // HTTP/1.0 bez nagłówka Host.
        None => true,
        Some(h) => [format!("127.0.0.1:{port}"), format!("localhost:{port}"), "127.0.0.1".to_owned(), "localhost".to_owned()].iter().any(|ok| ok == h),
    }
}

/// Porównanie kodów w stałym czasie.
fn same_key(given: &str, key: &str) -> bool {
    let (a, b) = (given.as_bytes(), key.as_bytes());
    !b.is_empty() && a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Czy zapytanie ma dostęp do odczytów. Z tego komputera - gdy nagłówek
/// Host jest lokalny (ochrona przed podmianą DNS w przeglądarce); z sieci -
/// tylko w trybie sieci lokalnej i z właściwym kodem.
fn allowed(local: bool, host_ok: bool, given: Option<&str>, access: &Access) -> bool {
    if local && host_ok {
        return true;
    }
    access.lan && given.is_some_and(|g| same_key(g, &access.key))
}

fn status_text(code: u16) -> &'static str {
    match code {
        200 => "OK",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

fn respond(mut stream: &TcpStream, code: u16, kind: &str, body: &[u8]) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {code} {}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status_text(code),
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn respond_json(stream: &TcpStream, value: &Value) -> std::io::Result<()> {
    respond(stream, 200, "application/json; charset=utf-8", value.to_string().as_bytes())
}

fn handle(stream: TcpStream, port: u16, board: &Board, info: &Info, access: &Access, stop: &AtomicBool) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let _ = stream.set_nodelay(true);
    let local = stream.peer_addr().map(|a| a.ip().is_loopback()).unwrap_or(false);
    let Some(req) = read_request(&stream) else { return Ok(()) };
    let host_ok = host_ok(req.host.as_deref(), port);
    if local && !host_ok && !access.lan {
        return respond(&stream, 403, "text/plain", b"forbidden");
    }
    if req.method != "GET" {
        return respond(&stream, 405, "text/plain", b"method not allowed");
    }
    let given = req.key.as_deref().or(req.query.get("key").map(String::as_str));
    let auth = allowed(local, host_ok, given, access);
    match req.path.as_str() {
        // Strona i opis serwera są dostępne bez kodu (nie ma w nich odczytów).
        "/" | "/index.html" => return respond(&stream, 200, "text/html; charset=utf-8", PAGE.as_bytes()),
        "/api/v1/info" => {
            return respond_json(
                &stream,
                &json!({ "app": "Tune Center", "version": info.version, "api": API_VERSION, "lang": (info.lang)(), "name": info.name, "auth": auth }),
            )
        }
        _ => {}
    }
    if !auth {
        // Zwłoka utrudnia zgadywanie kodu.
        std::thread::sleep(Duration::from_secs(1));
        return respond(&stream, 401, "text/plain", b"access code required");
    }
    match req.path.as_str() {
        "/api/v1/metrics" => {
            board.touch();
            respond_json(&stream, &board.catalog().1)
        }
        "/api/v1/values" => {
            board.touch();
            respond_json(&stream, &board.values(ids_of(&req.query).as_deref()))
        }
        "/api/v1/stream" => {
            let hz = stream_hz(&req.query);
            let counted = Counted::new(&board.streams);
            let result = stream_values(&stream, board, ids_of(&req.query), hz, stop);
            drop(counted);
            board.touch();
            result
        }
        _ => respond(&stream, 404, "text/plain", b"not found"),
    }
}

/// Strumień SSE do zamknięcia połączenia (błąd zapisu) albo zatrzymania serwera.
fn stream_values(mut stream: &TcpStream, board: &Board, ids: Option<Vec<String>>, hz: f32, stop: &AtomicBool) -> std::io::Result<()> {
    stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
    )?;
    // Przy ponownym połączeniu (np. po wyjęciu kabla) EventSource czeka 2 s.
    stream.write_all(b"retry: 2000\n\n")?;
    let period = Duration::from_secs_f32(1.0 / hz);
    let mut sent_catalog = None;
    while !stop.load(Ordering::Relaxed) {
        let (version, catalog) = board.catalog();
        if sent_catalog != Some(version) {
            sent_catalog = Some(version);
            stream.write_all(format!("event: metrics\ndata: {catalog}\n\n").as_bytes())?;
        }
        let values = board.values(ids.as_deref());
        stream.write_all(format!("event: values\ndata: {values}\n\n").as_bytes())?;
        stream.flush()?;
        std::thread::sleep(period);
    }
    Ok(())
}

/// Strona podglądu: wybór odczytów i wartości na żywo (zapamiętany wybór
/// zostaje w przeglądarce). Działa także w Chrome na Androidzie 7.
const PAGE: &str = r#"<!DOCTYPE html>
<html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Tune Center</title>
<style>
body{margin:0;background:#06101f;color:#e8f1ff;font-family:system-ui,sans-serif}
header{display:flex;justify-content:space-between;align-items:center;padding:10px 16px;background:#0a2a52}
button{background:#1f6fb2;color:#fff;border:0;border-radius:6px;padding:8px 14px;font-size:15px}
#tiles{display:flex;flex-wrap:wrap;gap:10px;padding:12px}
.t{flex:1 1 160px;background:#0d1f3a;border-radius:10px;padding:12px 14px}
.l{color:#78dc78;font-size:14px;text-transform:uppercase}.v{font-size:42px;font-weight:600}.u{font-size:18px;color:#9fb3cc;margin-left:4px}
.x .v{font-size:22px;padding-top:12px}
#pick{display:none;padding:12px 16px}#pick h3{color:#38b6ff;margin:14px 0 6px}#pick label{display:block;padding:6px 0;font-size:16px}
#st{color:#9fb3cc;font-size:13px}
</style></head><body>
<header><b>Tune Center</b><span id="st">...</span><button id="b">Wybierz / Choose</button></header>
<div id="tiles"></div><div id="pick"></div>
<script>
var cat=[],sel=JSON.parse(localStorage.getItem('tc.sel')||'null'),es=null;
function q(id){return document.getElementById(id)}
function fmt(m,v){if(v===null||v===undefined)return '--';return m.kind=='number'?Number(v).toFixed(m.decimals):String(v)}
function chosen(){return sel||cat.slice(0,8).map(function(m){return m.id})}
function draw(){var h='';chosen().forEach(function(id){var m=cat.filter(function(x){return x.id==id})[0];if(!m)return;
h+='<div class="t'+(m.kind=='text'?' x':'')+'"><div class="l">'+m.group+' &middot; '+m.label+'</div><div class="v"><span id="v_'+id.replace(/\W/g,'_')+'">--</span><span class="u">'+m.unit+'</span></div></div>'});q('tiles').innerHTML=h}
function pick(){var h='',g='';cat.forEach(function(m){if(m.group!=g){g=m.group;h+='<h3>'+g+'</h3>'}
h+='<label><input type="checkbox" value="'+m.id+'"'+(chosen().indexOf(m.id)>=0?' checked':'')+'> '+m.label+(m.unit?' ('+m.unit+')':'')+'</label>'});q('pick').innerHTML=h}
q('b').onclick=function(){var p=q('pick');if(p.style.display=='block'){sel=[].slice.call(p.querySelectorAll('input:checked')).map(function(i){return i.value});
localStorage.setItem('tc.sel',JSON.stringify(sel));p.style.display='none';draw()}else{pick();p.style.display='block'}};
var key=(location.search.match(/[?&]key=([^&]*)/)||[])[1]||'';
function connect(){es=new EventSource('/api/v1/stream?hz=2'+(key?'&key='+key:''));
es.addEventListener('metrics',function(e){cat=JSON.parse(e.data).metrics;draw()});
es.addEventListener('values',function(e){var d=JSON.parse(e.data);q('st').textContent=new Date(d.t).toLocaleTimeString();
cat.forEach(function(m){var el=q('v_'+m.id.replace(/\W/g,'_'));if(el)el.textContent=fmt(m,d.v[m.id])})});
es.onerror=function(){q('st').textContent='offline'}}
connect();
</script></body></html>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("Pamięć RAM|G.Skill Trident Z"), "pamiec_ram_g_skill_trident_z");
        assert_eq!(slug("  Karta graficzna | NVIDIA GeForce RTX 4070 "), "karta_graficzna_nvidia_geforce_rtx_4070");
        assert_eq!(slug("Łódź"), "lodz");
        assert_eq!(slug("--"), "");
    }

    #[test]
    fn targets() {
        let (path, q) = parse_target("/api/v1/stream?ids=gpu.temp,cpu.temp&hz=4");
        assert_eq!(path, "/api/v1/stream");
        assert_eq!(ids_of(&q).unwrap(), vec!["gpu.temp", "cpu.temp"]);
        assert_eq!(q.get("hz").map(String::as_str), Some("4"));
        let (path, q) = parse_target("/api/v1/values?ids=a%2Cb+c&x");
        assert_eq!(path, "/api/v1/values");
        assert_eq!(q.get("ids").map(String::as_str), Some("a,b c"));
        assert_eq!(q.get("x").map(String::as_str), Some(""));
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%4"), "%4");
        assert_eq!(decode("%zz"), "%zz");
        let (_, q) = parse_target("/api/v1/values?ids=");
        assert_eq!(ids_of(&q), None);
    }

    #[test]
    fn stream_rate() {
        let hz = |v: &str| stream_hz(&HashMap::from([("hz".to_owned(), v.to_owned())]));
        assert_eq!((hz("4"), hz("0"), hz("99"), hz("x")), (4.0, 1.0, 10.0, 2.0));
        assert_eq!((hz("nan"), hz("inf"), hz("-inf")), (2.0, 2.0, 2.0));
        assert_eq!(stream_hz(&HashMap::new()), 2.0);
    }

    #[test]
    fn restart_on_the_same_port() {
        let access = || Access { lan: true, key: "424242".into() };
        let mut server = Server::start(0, Board::default(), info(), access()).unwrap();
        let port = server.port();
        for _ in 0..3 {
            drop(server);
            server = Server::start(port, Board::default(), info(), access()).expect("port zajęty po zatrzymaniu");
        }
    }

    #[test]
    fn hosts() {
        assert!(host_ok(Some("127.0.0.1:47800"), 47800));
        assert!(host_ok(Some("localhost:47800"), 47800));
        assert!(host_ok(None, 47800));
        assert!(!host_ok(Some("evil.example:47800"), 47800));
        assert!(!host_ok(Some("localhost:1"), 47800));
    }

    #[test]
    fn board_duplicates_and_catalog() {
        let b = Board::default();
        b.publish(vec![
            (Metric::number("temp.dysk", "Dysk", "Dyski", "°C", 0), json!(40.0)),
            (Metric::number("temp.dysk", "Dysk", "Dyski", "°C", 0), json!(41.0)),
            (Metric::text("game.name", "Gra", "Gra"), Value::Null),
        ]);
        let (v1, cat) = b.catalog();
        let ids: Vec<&str> = cat["metrics"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["temp.dysk", "temp.dysk_2", "game.name"]);
        assert_eq!(cat["metrics"][2]["kind"], "text");
        let v = b.values(Some(&["temp.dysk_2".to_owned(), "nope".to_owned()]));
        assert_eq!(v["v"]["temp.dysk_2"], 41.0);
        assert!(v["v"]["nope"].is_null());
        // Te same odczyty z nowymi wartościami - katalog bez zmian.
        b.publish(vec![
            (Metric::number("temp.dysk", "Dysk", "Dyski", "°C", 0), json!(42.0)),
            (Metric::number("temp.dysk", "Dysk", "Dyski", "°C", 0), json!(43.0)),
            (Metric::text("game.name", "Gra", "Gra"), json!("Cyberpunk 2077")),
        ]);
        assert_eq!(b.catalog().0, v1);
        assert_eq!(b.values(None)["v"]["game.name"], "Cyberpunk 2077");
        b.publish(vec![]);
        assert_ne!(b.catalog().0, v1);
    }

    fn info() -> Info {
        Info { version: "0.0.0".into(), lang: || "pl", name: "PC-TEST".into() }
    }

    #[test]
    fn keys_and_access() {
        let k = new_key();
        assert_eq!(k.len(), 6);
        assert!(k.chars().all(|c| c.is_ascii_digit()));
        assert!(same_key("123456", "123456"));
        assert!(!same_key("123457", "123456"));
        assert!(!same_key("12345", "123456"));
        assert!(!same_key("", ""));
        let off = Access { lan: false, key: "123456".into() };
        let on = Access { lan: true, key: "123456".into() };
        // Z tego komputera bez kodu; z sieci tylko w trybie LAN i z kodem.
        assert!(allowed(true, true, None, &off));
        assert!(!allowed(true, false, None, &off));
        assert!(!allowed(false, true, Some("123456"), &off));
        assert!(allowed(false, false, Some("123456"), &on));
        assert!(!allowed(false, false, Some("000000"), &on));
        assert!(!allowed(false, false, None, &on));
        // Przeglądarka na tym PC z obcym Host (podmiana DNS) potrzebuje kodu.
        assert!(!allowed(true, false, None, &on));
    }

    #[test]
    fn lan_mode_discovery_and_key() {
        let board = Board::default();
        board.publish(vec![(Metric::number("cpu.temp", "Temperatura", "CPU", "°C", 0), json!(70))]);
        let server = Server::start(0, board, info(), Access { lan: true, key: "424242".into() }).unwrap();
        let port = server.port();

        // Wyszukiwanie: odpowiedź z nazwą komputera i portem.
        let udp = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        udp.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        udp.send_to(DISCOVER, ("127.0.0.1", port)).unwrap();
        let mut buf = [0u8; 512];
        let (n, _) = udp.recv_from(&mut buf).unwrap();
        let reply: Value = serde_json::from_slice(&buf[..n]).unwrap();
        assert_eq!(reply["name"], "PC-TEST");
        assert_eq!(reply["port"], port);
        udp.send_to(b"something else", ("127.0.0.1", port)).unwrap();
        assert!(udp.recv_from(&mut buf).is_err());

        // Z tego komputera nadal bez kodu.
        let host = format!("127.0.0.1:{port}");
        assert!(get(port, "/api/v1/values", &host).contains("\"cpu.temp\":70"));
        // Obcy Host: bez kodu 401, z kodem (parametr albo nagłówek) dostęp.
        let other = format!("192.168.1.20:{port}");
        assert!(get(port, "/api/v1/values", &other).starts_with("HTTP/1.1 401"));
        assert!(get(port, "/api/v1/info", &other).contains("\"auth\":false"));
        assert!(get(port, "/api/v1/values?key=424242", &other).contains("\"cpu.temp\":70"));
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "GET /api/v1/info HTTP/1.1\r\nHost: {other}\r\nX-Tune-Key: 424242\r\n\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        assert!(out.contains("\"auth\":true"), "{out}");

        // Prawdziwe połączenie z sieci, gdy komputer ma adres w sieci.
        if let Some(ip) = lan_address() {
            let lan = format!("{ip}:{port}");
            let mut s = TcpStream::connect((ip, port)).unwrap();
            write!(s, "GET /api/v1/values HTTP/1.1\r\nHost: {lan}\r\n\r\n").unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            assert!(out.starts_with("HTTP/1.1 401"), "{out}");
        }
    }

    fn get(port: u16, path: &str, host: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn server_end_to_end() {
        let board = Board::default();
        board.publish(vec![(Metric::number("gpu.temp", "Temperatura", "GPU", "°C", 0), json!(64.5))]);
        let server = Server::start(0, board.clone(), info(), Access::default()).unwrap();
        let port = server.port();
        let host = format!("127.0.0.1:{port}");

        let info = get(port, "/api/v1/info", &host);
        assert!(info.starts_with("HTTP/1.1 200"), "{info}");
        assert!(info.contains("\"api\":1"));
        let metrics = get(port, "/api/v1/metrics", &host);
        assert!(metrics.contains("\"id\":\"gpu.temp\""));
        assert!(metrics.contains("°C"));
        assert!(board.active());
        let values = get(port, "/api/v1/values?ids=gpu.temp", &host);
        assert!(values.contains("\"gpu.temp\":64.5"), "{values}");
        assert!(get(port, "/", &host).contains("EventSource"));
        assert!(get(port, "/nope", &host).starts_with("HTTP/1.1 404"));
        assert!(get(port, "/api/v1/info", &format!("evil.example:{port}")).starts_with("HTTP/1.1 403"));

        // Strumień: najpierw katalog, potem wartości.
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "GET /api/v1/stream?ids=gpu.temp&hz=10 HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut got = String::new();
        let mut buf = [0u8; 4096];
        while got.matches("event: values").count() < 2 {
            let n = s.read(&mut buf).unwrap();
            assert!(n > 0);
            got.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        assert!(got.contains("text/event-stream"));
        let metrics_at = got.find("event: metrics").unwrap();
        assert!(metrics_at < got.find("event: values").unwrap());
        assert_eq!(board.streams(), 1);
        drop(s);
        drop(server);
    }
}
