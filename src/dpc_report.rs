//! Zapis pomiaru DPC do pliku: tekst do przeczytania i wklejenia na forum oraz
//! JSON do porównań w innych programach.
//!
//! `tunecenter.exe --dpc-report <plik> [--secs N]` mierzy bez okna i zapisuje
//! wynik (JSON, gdy plik kończy się na `.json`, inaczej tekst).

use std::path::{Path, PathBuf};

use crate::dpc::{Report, Times, Verdict, SLOW_US};
use crate::i18n::tr;

pub const ARG: &str = "--dpc-report";
/// Domyślny czas pomiaru bez okna i jego granice (s).
const SECS: u64 = 30;
const SECS_MAX: u64 = 3600;

/// Warunki pomiaru, bez których wyników nie da się porównać.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Context {
    pub when: String,
    pub plan: Option<String>,
    pub system: String,
}

impl Context {
    pub fn now() -> Self {
        Self { when: crate::bench::now_text(), plan: crate::power_plan::active_name(), system: crate::system_stamp::full() }
    }
}

fn verdict(r: &Report) -> &'static str {
    match r.verdict() {
        Verdict::Good => "good",
        Verdict::Fair => "fair",
        Verdict::Bad => "bad",
    }
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn times(t: &Times) -> serde_json::Value {
    serde_json::json!({
        "count": t.count,
        "avg_us": round(t.avg_us()),
        "p99_us": round(t.percentile(0.99)),
        "p999_us": round(t.percentile(0.999)),
        "max_us": round(t.max_us),
        "total_us": round(t.total_us),
        "at_least_us": SLOW_US.iter().zip(t.slow).map(|(l, n)| serde_json::json!({ "limit": l, "count": n })).collect::<Vec<_>>(),
    })
}

pub fn json(r: &Report, c: &Context) -> String {
    let v = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "when": c.when,
        "power_plan": c.plan,
        "system": c.system,
        "secs": round(r.secs),
        "verdict": verdict(r),
        "lost_events": r.lost,
        "over_1ms": r.over_1ms,
        "hard_faults": r.hard_faults,
        "busy_pct": r.busy_pct,
        "wake": times(&r.wake),
        "dpc": times(&r.dpc),
        "isr": times(&r.isr),
        "per_cpu_pct": r.per_cpu.iter().map(|(cpu, pct)| serde_json::json!({ "cpu": cpu, "pct": pct })).collect::<Vec<_>>(),
        "drivers": r.rows.iter().map(|x| serde_json::json!({ "driver": x.driver, "dpc": times(&x.dpc), "isr": times(&x.isr) })).collect::<Vec<_>>(),
    });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

pub fn text(r: &Report, c: &Context) -> String {
    let mut out = format!("Tune Center {} - DPC / ISR\n{}\n", env!("CARGO_PKG_VERSION"), c.when);
    let mut line = |s: String| {
        out.push_str(&s);
        out.push('\n');
    };
    line(crate::trf!("Plan zasilania: {}", "Power plan: {}", c.plan.as_deref().unwrap_or("-")));
    line(crate::trf!("System: {}", "System: {}", c.system));
    line(crate::trf!("Czas pomiaru: {:.1} s, ocena: {}", "Measured for {:.1} s, verdict: {}", r.secs, verdict(r)));
    if r.lost > 0 {
        line(crate::trf!("Zgubione zdarzenia: {} - wynik może być zaniżony.", "Lost events: {} - the result may read too low.", r.lost));
    }
    line(String::new());
    line(format!("{:<28} {:>9} {:>9} {:>9} {:>9} {:>9}", "µs", tr("liczba", "count"), tr("średnio", "average"), "99%", "99.9%", tr("maks.", "max")));
    let row = |name: &str, t: &Times| format!("{name:<28} {:>9} {:>9.1} {:>9.1} {:>9.1} {:>9.1}", t.count, t.avg_us(), t.percentile(0.99), t.percentile(0.999), t.max_us);
    line(row(tr("Wybudzenie wątku", "Thread wake-up"), &r.wake));
    line(row("DPC", &r.dpc));
    line(row("ISR", &r.isr));
    line(String::new());
    for x in &r.rows {
        for (kind, t) in [("DPC", &x.dpc), ("ISR", &x.isr)] {
            if t.count > 0 {
                line(row(&format!("{} {kind}", x.driver), t));
            }
        }
    }
    line(String::new());
    line(crate::trf!("DPC/ISR od 1 ms: {}, twarde błędy stron: {}, czas w DPC i ISR: {:.3} %", "DPC/ISR of 1 ms or more: {}, hard page faults: {}, time in DPC and ISR: {:.3} %", r.over_1ms, r.hard_faults, r.busy_pct));
    line(crate::dpc::per_cpu_text(&r.per_cpu, 8));
    out
}

pub fn write(path: &Path, r: &Report, c: &Context) -> Result<(), String> {
    let is_json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
    std::fs::write(path, if is_json { json(r, c) } else { text(r, c) }).map_err(|e| format!("{}: {e}", path.display()))
}

/// Zapis z okna: `tunecenter-dpc-<data>.txt` i `.json` obok programu, a gdy
/// się nie da - w folderze tymczasowym. Zwraca ścieżkę pliku tekstowego.
pub fn save(r: &Report, c: &Context) -> Result<PathBuf, String> {
    let stamp: String = c.when.chars().map(|ch| if ch.is_ascii_digit() { ch } else { '-' }).collect();
    let program = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let mut error = String::new();
    for dir in program.into_iter().chain([std::env::temp_dir()]) {
        let path = dir.join(format!("tunecenter-dpc-{stamp}.txt"));
        match write(&path, r, c).and_then(|()| write(&path.with_extension("json"), r, c)) {
            Ok(()) => return Ok(path),
            Err(e) => error = e,
        }
    }
    Err(error)
}

/// Ścieżka i czas z argumentów programu; `None`, gdy nie proszono o raport.
pub fn parse_args(args: &[String]) -> Option<Result<(PathBuf, u64), String>> {
    let i = args.iter().position(|a| a == ARG)?;
    let Some(path) = args.get(i + 1).filter(|p| !p.starts_with("--")) else {
        return Some(Err(format!("{ARG} <file.json|file.txt> [--secs N]")));
    };
    let secs = match args.iter().position(|a| a == "--secs") {
        None => SECS,
        Some(k) => match args.get(k + 1).and_then(|s| s.parse().ok()).filter(|s| (1..=SECS_MAX).contains(s)) {
            Some(s) => s,
            None => return Some(Err(format!("--secs: 1-{SECS_MAX}"))),
        },
    };
    Some(Ok((path.into(), secs)))
}

/// Pomiar bez okna. Kod wyjścia: 0 - zapisano, 1 - błąd.
#[cfg(windows)]
pub fn run(parsed: Result<(PathBuf, u64), String>) -> i32 {
    let result = parsed.and_then(|(path, secs)| {
        let c = Context::now();
        let r = crate::dpc::measure(secs, &std::sync::Arc::default(), &|_| {})?;
        write(&path, &r, &c)?;
        Ok(path)
    });
    match result {
        Ok(path) => {
            println!("{}", path.display());
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dpc::Row;

    fn sample() -> (Report, Context) {
        let mut t = Times::default();
        for _ in 0..999 {
            t.add(10.0);
        }
        t.add(1500.0);
        let r = Report { secs: 15.0, rows: vec![Row { driver: "nvlddmkm.sys".into(), dpc: t, ..Default::default() }], dpc: t, wake: t, over_1ms: 1, ..Default::default() };
        (r, Context { when: "2026-12-25 18:30".into(), plan: Some("Eco".into()), system: "29728".into() })
    }

    #[test]
    fn json_has_conditions_and_percentiles() {
        let (r, c) = sample();
        let v: serde_json::Value = serde_json::from_str(&json(&r, &c)).unwrap();
        assert_eq!((v["power_plan"].as_str(), v["over_1ms"].as_u64()), (Some("Eco"), Some(1)));
        assert_eq!(v["drivers"][0]["driver"], "nvlddmkm.sys");
        let dpc = &v["drivers"][0]["dpc"];
        assert_eq!((dpc["count"].as_u64(), dpc["max_us"].as_f64()), (Some(1000), Some(1500.0)));
        assert!(dpc["p99_us"].as_f64().unwrap() < 13.0);
    }

    #[test]
    fn files_by_extension() {
        let (r, c) = sample();
        let dir = std::env::temp_dir().join(format!("tc-dpc-report-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write(&dir.join("a.JSON"), &r, &c).unwrap();
        write(&dir.join("a.txt"), &r, &c).unwrap();
        assert!(std::fs::read_to_string(dir.join("a.JSON")).unwrap().starts_with('{'));
        let t = std::fs::read_to_string(dir.join("a.txt")).unwrap();
        assert!(t.contains("nvlddmkm.sys DPC") && t.contains("Eco"), "{t}");
        // Sterownik bez ISR nie ma pustego wiersza.
        assert!(!t.contains("nvlddmkm.sys ISR"));
        assert!(write(&dir.join("missing").join("a.txt"), &r, &c).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn arguments() {
        let a = |s: &str| parse_args(&s.split(' ').map(String::from).collect::<Vec<_>>());
        assert_eq!(a("tc --minimized"), None);
        assert_eq!(a("tc --dpc-report x.json"), Some(Ok(("x.json".into(), SECS))));
        assert_eq!(a("tc --secs 5 --dpc-report x.txt"), Some(Ok(("x.txt".into(), 5))));
        for bad in ["tc --dpc-report", "tc --dpc-report --secs 5", "tc --dpc-report x --secs", "tc --dpc-report x --secs 0", "tc --dpc-report x --secs 99999"] {
            assert!(matches!(a(bad), Some(Err(_))), "{bad}");
        }
    }
}
