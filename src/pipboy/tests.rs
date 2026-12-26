use super::*;
use std::cell::{Cell, RefCell};

fn metric(id: &str, label: &str, group: &str, unit: &str, decimals: u8, v: Value) -> (Metric, Value) {
    (Metric::number(id, label, group, unit, decimals), v)
}

fn sample() -> Vec<Reading> {
    list(
        vec![
            metric("fps.avg", "FPS", "Gra", "", 0, json!(143.6)),
            metric("fps.low1", "1% low", "Gra", "", 0, Value::Null),
            metric("gpu.usage", "Użycie", "GPU", "%", 0, json!(97)),
            metric("gpu.temp", "Temperatura", "GPU", "°C", 0, json!(71.2)),
            metric("gpu.mem_used", "Pamięć zajęta", "GPU", "GB", 1, json!(7.84)),
            metric("gpu.mem_total", "Pamięć", "GPU", "GB", 0, json!(12.0)),
            metric("gpu.core_clock", "Zegar rdzenia", "GPU", "MHz", 0, json!(2550.0)),
            metric("gpu.power", "Moc", "GPU", "W", 0, json!(182.4)),
            metric("cpu.temp", "Temperatura", "CPU", "°C", 0, Value::Null),
            metric("temp.x", "Dysk (Bardzo \"długa\" nazwa\u{2028}\n dysku NVMe)", "Temperatury", "°C", 0, json!(44)),
        ],
        Some(35.0),
        Some((13.25, 31.7)),
        Duration::from_secs(2 * 86400 + 3 * 3600 + 15 * 60),
    )
}

#[test]
fn data_fits_the_screen_and_is_ascii() {
    let mut s = Settings::default();
    s.system = vec!["ram.used".into(), "temp.x".into(), "sys.uptime".into(), "nie.ma".into()];
    let text = data(&s, &sample(), "18:05").to_string();
    assert!(text.bytes().all(|b| (b' '..=b'~').contains(&b)), "{text}");
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((&v["f"], &v["l"]), (&json!(144), &Value::Null));
    assert_eq!((&v["c"], &v["g"]), (&json!([null, 35]), &json!([71, 97])));
    assert_eq!(v["k"], json!([["VRAM", "7.8 / 12 GB"], ["MOC", "182 W"], ["ZEGAR RDZENIA", "2550 MHz"]]));
    assert_eq!(v["s"][0], json!(["RAM", "13.2 / 32 GB"]));
    assert_eq!(v["s"][2], json!(["CZAS PRACY", "2d 03:15"]));
    // Długi opis jest skrócony, a brakujący odczyt pominięty.
    assert_eq!(v["s"].as_array().unwrap().len(), 3);
    assert_eq!(v["b"], json!(["GPU 182 W", "VRAM 7.8 GB", "18:05"]));
    for row in v["k"].as_array().unwrap().iter().chain(v["s"].as_array().unwrap()) {
        assert!(row[0].as_str().unwrap().len() + row[1].as_str().unwrap().len() < ROW_CHARS, "{row}");
    }
}

#[test]
fn settings_are_repaired_and_loaded_from_partial_json() {
    let mut s: Settings = serde_json::from_str(r#"{"enabled":true,"card":["gpu.fan"]}"#).unwrap();
    s.repair();
    assert!(s.enabled);
    assert_eq!((s.card.len(), s.system.len(), s.foot.len()), (ROWS, ROWS, 2));
    assert_eq!(s.card[0], "gpu.fan");
}

#[test]
fn screen_is_one_ascii_line() {
    let c = code();
    assert!(c.bytes().all(|b| (b' '..=b'~').contains(&b)));
    assert!(c.starts_with("(function (T) {"), "{}", &c[..40]);
    assert!(c.ends_with(r#""WYJSCIE DO MENU"])"#) || c.ends_with(r#""EXIT TO MENU"])"#));
    assert!(!c.contains("//"));
}

/// Udaje Pip-Boya; `closes_after` - po tylu odczytach ekran znika.
struct Fake {
    pip: bool,
    mute: bool,
    closes_after: usize,
    open: Cell<bool>,
    updates: Cell<usize>,
    input: RefCell<Vec<u8>>,
    output: RefCell<Vec<u8>>,
    log: RefCell<Vec<String>>,
    /// Linie wysłane przez Pip-Boya przed odpowiedzią i po niej.
    events: (&'static str, &'static str),
}

impl Fake {
    fn new(pip: bool, mute: bool, closes_after: usize) -> Self {
        Self { pip, mute, closes_after, open: Cell::new(false), updates: Cell::new(0), input: Default::default(), output: Default::default(), log: Default::default(), events: ("", "") }
    }
}

impl Wire for Fake {
    fn write(&self, data: &[u8]) -> Result<(), String> {
        let mut input = self.input.borrow_mut();
        input.extend_from_slice(data);
        while let Some(end) = input.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = input.drain(..=end).collect();
            let line = String::from_utf8(line).unwrap().trim_end().to_owned();
            let reply = if line == format!("\x10{PROBE}") {
                if self.pip { "TCP" } else { "TCX" }
            } else if line == format!("\x10{LOADED}") {
                if self.open.get() { "TCL" } else { "TCE" }
            } else if line.starts_with("\x10(function") {
                self.open.set(true);
                ""
            } else if line.starts_with("\x10print('TC'+(global.tc?(tc({") {
                self.updates.set(self.updates.get() + 1);
                self.open.set(self.open.get() && self.updates.get() <= self.closes_after);
                if self.open.get() { "TC1" } else { "TC0" }
            } else {
                ""
            };
            self.log.borrow_mut().push(line);
            if !reply.is_empty() && !self.mute {
                // Z echem polecenia, tak jak po niedokończonej linii.
                let echo = self.log.borrow().last().cloned().unwrap_or_default();
                self.output.borrow_mut().extend_from_slice(format!("{echo}\r\n{}{reply}\r\n>{}", self.events.0, self.events.1).as_bytes());
            }
        }
        Ok(())
    }
    fn read(&self, buf: &mut [u8]) -> Result<usize, String> {
        // Po bajcie: odpowiedź może przyjść w kawałkach.
        let mut out = self.output.borrow_mut();
        if out.is_empty() {
            std::thread::sleep(Duration::from_millis(1));
            return Ok(0);
        }
        buf[0] = out.remove(0);
        Ok(1)
    }
}

fn shared() -> Mutex<Shared> {
    Mutex::new(Shared { enabled: true, code: code(), data: data(&Settings::default(), &sample(), "18:05").to_string(), data_no: 1, link: Link::Off, events: Vec::new() })
}

fn fan(id: &str, name: &str, kind: &str, rpm: f32, percent: Option<f32>) -> Fan {
    Fan { id: id.into(), name: name.into(), hw: "NCT6796D".into(), kind: kind.into(), rpm: Some(rpm), percent }
}

#[test]
fn events_are_parsed_strictly() {
    assert_eq!(event("TC!P3"), Some(Event::Profile(3)));
    assert_eq!(event(">TC!F1,45\r"), Some(Event::Fan(1, 45)));
    assert_eq!(event("\u{1b}[JTC!B\r"), Some(Event::Play));
    for bad in ["TC1", "TC!", "TC!B0", "TC!P", "TC!P-1", "TC!P+1", "TC!F1", "TC!F1,101", "TC!F1,4x", "TC!X1", r#"print("TC!B");"#, "TC!\u{142}1"] {
        assert_eq!(event(bad), None, "{bad}");
    }
}

#[test]
fn events_arrive_before_and_after_the_reply() {
    let mut fake = Fake::new(true, false, 3);
    fake.events = ("TC!B\r\n", "TC!P1\r\n");
    let shared = shared();
    let woken = Cell::new(0);
    let set = |_: Link| shared.lock().unwrap().data_no += 1;
    assert_eq!(session(&fake, "COM9", &shared, SHORT, &|| true, &set, &|| woken.set(woken.get() + 1)), Ok(End::Closed));
    let events = shared.lock().unwrap().events.clone();
    assert!(events.contains(&Event::Play) && events.contains(&Event::Profile(1)), "{events:?}");
    assert_eq!(woken.get(), events.len());
}

#[test]
fn commands_respect_settings_limits_and_fan_order() {
    let mut p = PipBoy::new(false);
    let mut s = Settings { enabled: true, control: true, ..Default::default() };
    let gpu = fan("gpu0", "GPU", "GpuNvidia", 0.0, Some(0.0));
    let case = fan("case", "Fan #1", "SuperIO", 900.0, Some(45.0));
    p.add_fans(&[fan("empty", "Fan #2", "SuperIO", 0.0, None), gpu.clone()]);
    p.add_fans(&[case.clone(), gpu]);
    // Wentylator, który stanął, zostaje pod swoim numerem.
    p.add_fans(&[fan("case", "Fan #1", "SuperIO", 0.0, Some(20.0))]);
    p.profiles = vec!["Cichy".into(), "Turbo".into()];
    assert_eq!(p.fans.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["gpu0", "case"]);
    let send = |p: &PipBoy, e: &[Event]| p.shared.lock().unwrap().events.extend_from_slice(e);
    send(&p, &[Event::Profile(1), Event::Profile(9), Event::Fan(1, 0), Event::Fan(5, 50), Event::Play]);
    let min = crate::panel::fan_min(&case) as f32;
    assert_eq!(p.commands(&s), [Command::Profile("Turbo".into()), Command::Fan("case".into(), min), Command::Do(Action::Fps)]);
    // Bez zgody na sterowanie zdarzenia przepadają.
    s.control = false;
    send(&p, &[Event::Profile(0)]);
    assert!(p.commands(&s).is_empty());
    s.control = true;
    assert!(p.commands(&s).is_empty());
}

#[test]
fn control_rows_fit_and_show_the_set_speed() {
    let profiles = ["Domyślny".to_owned(), "Bardzo długa nazwa profilu wentylatorów".to_owned()];
    let rows = profile_rows(&profiles, "Domyślny");
    assert_eq!(rows[0], json!(["DOMYSLNY", 1]));
    assert!(rows[1][0].as_str().unwrap().len() + 7 < ROW_CHARS);
    let fans = [fan("case", "Fan #1", "SuperIO", 900.0, Some(45.2)), fan("x", "Fan #2", "SuperIO", 900.0, None)];
    let rows = fan_rows(&fans, &[("case".to_owned(), 60.0)].into());
    let min = crate::panel::fan_min(&fans[0]);
    assert_eq!(rows, json!([["FAN #1", 60, min], ["FAN #2", null, min]]));
}

#[test]
fn next_profile_wraps_around() {
    let mut c = crate::config::Config::default();
    let first = c.profiles.values().next().cloned().unwrap();
    c.profiles = ["A", "B", "C"].map(|n| (n.to_owned(), first.clone())).into();
    c.active = "C".into();
    assert_eq!((neighbour(&c, true).unwrap(), neighbour(&c, false).unwrap()), ("A".into(), "B".into()));
    c.profiles.retain(|n, _| n == "C");
    assert_eq!(neighbour(&c, true), None);
}

const SHORT: Duration = Duration::from_millis(60);

#[test]
fn closing_on_the_device_ends_the_session() {
    let (fake, shared) = (Fake::new(true, false, 1), shared());
    let links = RefCell::new(Vec::new());
    let set = |l: Link| {
        links.borrow_mut().push(l);
        shared.lock().unwrap().data_no += 1;
    };
    assert_eq!(session(&fake, "COM9", &shared, SHORT, &|| true, &set, &|| {}), Ok(End::Closed));
    assert_eq!(*links.borrow(), [Link::Connected("COM9".into())]);
    // Zamknięty ekran nie jest zamykany drugi raz.
    assert!(!fake.log.borrow().iter().any(|l| l.contains(CLOSE)));
}

#[test]
fn turning_off_closes_the_screen() {
    let (fake, shared) = (Fake::new(true, false, 99), shared());
    let on = Cell::new(true);
    let end = session(&fake, "COM9", &shared, SHORT, &|| on.get(), &|_| on.set(false), &|| {});
    assert_eq!(end, Ok(End::Disabled));
    assert_eq!(fake.log.borrow().last().unwrap(), &format!("\x10{CLOSE}"));
}

#[test]
fn other_or_silent_device_gets_no_screen() {
    for fake in [Fake::new(false, false, 9), Fake::new(true, true, 9)] {
        assert!(session(&fake, "COM9", &shared(), SHORT, &|| true, &|_| {}, &|| {}).is_err());
        assert!(!fake.log.borrow().iter().any(|l| l.contains("function (T)")));
    }
}

/// Prawdziwy Pip-Boy: czeka na port, a potem przez pięć minut (albo do
/// 40 s ciszy po ostatnim zdarzeniu) wypisuje przyciski i wybory z zakładki
/// STEROWANIE, na przykładowych danych (niczego nie zmienia w komputerze):
/// `cargo test pipboy_buttons_live -- --ignored --nocapture`.
#[test]
#[ignore]
fn pipboy_buttons_live() {
    let shared = Arc::new(shared());
    let stop = Arc::new(AtomicBool::new(false));
    let (s, st) = (shared.clone(), stop.clone());
    let worker = std::thread::spawn(move || run(&s, &st, || {}));
    let names = ["Balans", "Cichy", "Domyślny", "Turbo"].map(str::to_owned);
    let fans = [fan("a", "CPU Fan", "SuperIO", 900.0, Some(45.0)), fan("b", "System Fan", "SuperIO", 700.0, Some(39.0)), fan("c", "GPU", "GpuNvidia", 0.0, Some(0.0))];
    let (mut active, mut manual, mut note) = (0, std::collections::HashMap::new(), String::new());
    let start = Instant::now();
    let mut seen = 0;
    let mut connected: Option<Instant> = None;
    while start.elapsed() < Duration::from_secs(3600) && connected.is_none_or(|t| t.elapsed() < Duration::from_secs(if seen > 0 { 40 } else { 300 })) {
        let mut s = shared.lock().unwrap();
        if connected.is_none() && matches!(s.link, Link::Connected(_)) {
            connected = Some(Instant::now());
            println!("{:>5} ms połączono", start.elapsed().as_millis());
        }
        for e in std::mem::take(&mut s.events) {
            seen += 1;
            connected = Some(Instant::now());
            println!("{:>5} ms {e:?}", start.elapsed().as_millis());
            match e {
                Event::Profile(i) => active = i.min(3),
                Event::Fan(i, pct) => drop(manual.insert(fans[i].id.clone(), pct as f32)),
                Event::Play => {}
            }
            note = format!("{e:?}").to_uppercase();
        }
        let mut d = data(&Settings::default(), &sample(), "18:05");
        d["p"] = profile_rows(&names, &names[active]);
        d["w"] = fan_rows(&fans, &manual);
        if !note.is_empty() {
            d["m"] = json!(note);
        }
        s.data = d.to_string();
        s.data_no += 1;
        drop(s);
        std::thread::sleep(Duration::from_millis(300));
    }
    println!("{:?}, zdarzenia: {seen}", shared.lock().unwrap().link);
    stop.store(true, Ordering::Relaxed);
    worker.join().unwrap();
}

/// Prawdziwy Pip-Boy na USB, do 3 s po połączeniu, z przykładowymi danymi:
/// `cargo test pipboy_live -- --ignored --nocapture`.
#[test]
#[ignore]
fn pipboy_live() {
    let shared = Arc::new(shared());
    let stop = Arc::new(AtomicBool::new(false));
    let (s, st) = (shared.clone(), stop.clone());
    let worker = std::thread::spawn(move || run(&s, &st, || {}));
    let start = Instant::now();
    let mut last = Link::Off;
    let mut connected = None;
    while start.elapsed() < Duration::from_secs(20) && connected.is_none_or(|t: Instant| t.elapsed() < Duration::from_secs(3)) {
        let mut s = shared.lock().unwrap();
        s.data_no += 1;
        if s.link != last {
            last = s.link.clone();
            println!("{:>5} ms {last:?}", start.elapsed().as_millis());
            connected = matches!(last, Link::Connected(_)).then(Instant::now);
        }
        drop(s);
        std::thread::sleep(Duration::from_millis(100));
    }
    stop.store(true, Ordering::Relaxed);
    worker.join().unwrap();
    assert!(matches!(last, Link::Connected(_)), "{last:?}");
}
