//! Opóźnienia dysków z podsumowań, które Windows sam zapisuje mniej więcej co
//! godzinę (dziennik Storport, wpis 505): ile operacji zmieściło się w
//! każdym przedziale czasu i jak długo trwała najwolniejsza. Dysk, który co
//! pewien czas staje na setki milisekund (pełna pamięć podręczna, TRIM,
//! oszczędzanie energii), daje pojedyncze zacięcia, których nie widać w
//! średnich wynikach testów dysku.

/// Operacja dłuższa niż tyle (ms) jest odczuwalna w grze. To granica jednego z
/// przedziałów w podsumowaniu Windows.
pub const SLOW_MS: u32 = 128;

/// Najwolniejsza operacja.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    ReadWrite,
    Flush,
    Trim,
}

/// Dysk w ostatniej dobie.
#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    pub name: String,
    pub total: u64,
    /// Operacje dłuższe niż `SLOW_MS`.
    pub slow: u64,
    pub longest_ms: f32,
    pub kind: Kind,
}

/// Dysk z jednego wpisu.
pub fn parse(xml: &str) -> Option<Disk> {
    let field = |name: &str| crate::hitch_events::field(xml, name);
    let number = |name: &str| field(name).and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
    let labels = field("IoLatencyBuckets")?;
    let limit = format!("{SLOW_MS}ms");
    let buckets: Vec<&str> = labels.split(',').map(str::trim).collect();
    let edge = buckets.iter().position(|b| *b == limit)?;
    let slow = (edge + 1..buckets.len()).map(|i| number(&format!("BucketIoSuccess{}", i + 1)) + number(&format!("BucketIoFailed{}", i + 1))).sum();
    let (longest, kind) = [("MaxReadWriteLatency_100ns", Kind::ReadWrite), ("MaxFlushLatency_100ns", Kind::Flush), ("MaxUnmapLatency_100ns", Kind::Trim)]
        .into_iter()
        .map(|(name, kind)| (number(name), kind))
        .fold((0, Kind::ReadWrite), |best, x| if x.0 > best.0 { x } else { best });
    let name = field("ProductId").map(|n| n.trim().to_owned()).filter(|n| !n.is_empty())?;
    Some(Disk { name, total: number("TotalIoCount"), slow, longest_ms: longest as f32 / 10_000.0, kind })
}

/// Łączy wpisy tych samych dysków.
pub fn merge(list: impl Iterator<Item = Disk>) -> Vec<Disk> {
    let mut out: Vec<Disk> = Vec::new();
    for d in list {
        match out.iter_mut().find(|o| o.name == d.name) {
            Some(o) => {
                o.total += d.total;
                o.slow += d.slow;
                if d.longest_ms > o.longest_ms {
                    (o.longest_ms, o.kind) = (d.longest_ms, d.kind);
                }
            }
            None => out.push(d),
        }
    }
    out.sort_by(|a, b| b.slow.cmp(&a.slow).then(a.name.cmp(&b.name)));
    out
}

/// Dyski z ostatniej doby (czyta dziennik - poza wątkiem okna).
pub fn last_day() -> Vec<Disk> {
    let mut found = Vec::new();
    let _ = crate::whea::query_xml(
        "Microsoft-Windows-Storage-Storport/Operational",
        "*[System[EventID=505 and TimeCreated[timediff(@SystemTime) <= 86400000]]]",
        200,
        &mut |xml| {
            found.extend(parse(xml));
            true
        },
    );
    merge(found.into_iter())
}

/// Jeden wiersz o dyskach z długimi operacjami; pusty, gdy ich nie było.
pub fn line(disks: &[Disk]) -> String {
    let slow: Vec<String> = disks
        .iter()
        .filter(|d| d.slow > 0)
        .map(|d| crate::trf!("{}: {} operacji ponad {} ms, najdłuższa {:.0} ms ({})", "{}: {} operations over {} ms, the longest {:.0} ms ({})", d.name, d.slow, SLOW_MS, d.longest_ms, kind_name(d.kind)))
        .collect();
    slow.join("  ·  ")
}

fn kind_name(kind: Kind) -> &'static str {
    use crate::i18n::tr;
    match kind {
        Kind::ReadWrite => tr("odczyt lub zapis", "read or write"),
        Kind::Flush => tr("opróżnianie bufora", "cache flush"),
        Kind::Trim => "TRIM",
    }
}

pub fn hint(disks: &[Disk]) -> String {
    let mut text = crate::i18n::tr(
        "Windows sam zapisuje opóźnienia dysku mniej więcej co godzinę; to suma z ostatniej doby, z grą i bez niej. Kilka takich operacji wśród setek tysięcy to nic niezwykłego i wyjaśnia najwyżej pojedyncze zacięcia. Gdy jest ich dużo, sprawdź wolne miejsce na dysku, jego temperaturę, firmware i stan (SMART).",
        "Windows itself records disk latency about once an hour; this is the sum of the last day, with and without a game. A few such operations among hundreds of thousands are nothing unusual and explain single hitches at most. When there are many, check the drive's free space, temperature, firmware and health (SMART).",
    )
    .to_owned();
    for d in disks {
        text += "\n";
        text += &crate::trf!("{}: {} z {} operacji", "{}: {} of {} operations", d.name, d.slow, d.total);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, b8: u64, b9: u64, b10: u64, unmap: u64) -> String {
        format!(
            "<EventData><Data Name='ProductId'>{name} </Data><Data Name='TotalIoCount'>1000</Data>\
             <Data Name='MaxReadWriteLatency_100ns'>461276</Data><Data Name='MaxFlushLatency_100ns'>176980</Data><Data Name='MaxUnmapLatency_100ns'>{unmap}</Data>\
             <Data Name='IoLatencyBuckets'>128us, 256us, 512us, 1ms, 4ms, 16ms, 64ms, 128ms, 256ms, 512ms, 10000+ms</Data>\
             <Data Name='BucketIoSuccess1'>900</Data><Data Name='BucketIoSuccess8'>{b8}</Data><Data Name='BucketIoSuccess9'>{b9}</Data><Data Name='BucketIoSuccess10'>{b10}</Data></EventData>"
        )
    }

    #[test]
    fn slow_operations() {
        let d = parse(&entry("SSD", 50, 4, 1, 1_954_855)).unwrap();
        // Przedział "128ms" to operacje do 128 ms - jeszcze nie długie.
        assert_eq!((d.name.as_str(), d.total, d.slow, d.kind), ("SSD", 1000, 5, Kind::Trim));
        assert!((d.longest_ms - 195.5).abs() < 0.1);
        assert_eq!(parse("<EventData><Data Name='ProductId'>SSD</Data></EventData>"), None);
    }

    #[test]
    fn hours_are_added() {
        let all = [entry("A", 0, 1, 0, 0), entry("B", 9, 0, 0, 0), entry("A", 0, 2, 0, 3_000_000)];
        let m = merge(all.iter().filter_map(|x| parse(x)));
        assert_eq!((m[0].name.as_str(), m[0].slow, m[0].total, m[0].longest_ms), ("A", 3, 2000, 300.0));
        assert!(line(&m).contains("A:") && !line(&m).contains("B:"));
        assert!(line(&m[1..]).is_empty());
    }

    /// Dyski tego komputera: `cargo test disk_latency_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn disk_latency_live() {
        let d = last_day();
        println!("{d:?}\n{}", line(&d));
        assert!(!d.is_empty());
    }
}
