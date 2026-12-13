//! Sieć jako przyczyna zacięć gier online.
//!
//! Gra, która czeka na dane z serwera, potrafi stanąć w miejscu, choć
//! komputer pracuje normalnie: karta, procesor i dysk są wtedy bezczynne, a
//! klatki bywają nawet płynne. Dwa źródła, oba bez dotykania gry:
//!
//! - **router**: w trakcie pomiaru program co 250 ms pyta bramę sieci
//!   lokalnej (zwykłe echo ICMP, jak `ping`; nic nie wychodzi do internetu).
//!   Co najmniej dwa kolejne pytania bez odpowiedzi to przerwa,
//! - **ponowne wysyłki TCP** procesu gry (dostawca Kernel-Network, zdarzenia
//!   14 i 30) - pakiet zginął po drodze, także dalej niż router.

use serde::{Deserialize, Serialize};

/// Odstęp między pytaniami i czas na odpowiedź (ms).
const EVERY_MS: u64 = 250;
const TIMEOUT_MS: u32 = 400;
/// Tyle odpowiedzi musi przyjść, zanim brak następnych coś znaczy (niektóre
/// routery nie odpowiadają na ping wcale).
const PROVEN: u32 = 8;
/// Gra nadrabia zaległości jeszcze przez tyle po przerwie (ms).
const AFTER_MS: f64 = 1500.0;

/// Zdarzenia sieci z pomiaru (czasy w tikach licznika).
#[derive(Default)]
pub struct Net {
    answered: u32,
    lost: u32,
    /// Trwająca seria bez odpowiedzi: początek i liczba pytań.
    open: Option<(i64, u32)>,
    outages: Vec<(i64, i64)>,
    /// Ponowne wysyłki: chwila i proces.
    resent: Vec<(i64, u32)>,
}

/// Podsumowanie do pokazania i zapisu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// Pytania do routera i te bez odpowiedzi.
    pub asked: u32,
    pub lost: u32,
    /// Przerwy (co najmniej dwa kolejne pytania): ile, łącznie i najdłuższa.
    pub outages: u32,
    pub outage_ms: f32,
    pub longest_ms: f32,
    /// Pakiety TCP gry wysłane ponownie.
    pub resent: u32,
}

impl Net {
    /// Wynik jednego pytania do routera wysłanego w chwili `sent`.
    pub fn ping(&mut self, sent: i64, now: i64, ok: bool) {
        if ok {
            self.answered += 1;
            if let Some((from, n)) = self.open.take() {
                if n >= 2 && self.outages.len() < 10_000 {
                    self.outages.push((from, now));
                }
            }
        } else if self.answered >= PROVEN {
            self.lost += 1;
            let open = self.open.get_or_insert((sent, 0));
            open.1 += 1;
        }
    }

    pub fn resent(&mut self, at: i64, pid: u32) {
        crate::stutter::push_recent(&mut self.resent, (at, pid), 200_000);
    }

    /// Czy zacięcie gry `pid` w oknie `start..=end` przypada na przerwę w
    /// sieci albo tuż po niej.
    pub fn explains(&self, pid: u32, start: i64, end: i64, ticks_per_ms: f64) -> bool {
        let after = (AFTER_MS * ticks_per_ms) as i64;
        let open = self.open.filter(|o| o.1 >= 2).map(|o| (o.0, i64::MAX - after));
        if self.outages.iter().copied().chain(open).any(|(from, to)| from <= end && start <= to + after) {
            return true;
        }
        // Dwie ponowne wysyłki w ciągu sekundy: pojedyncza zdarza się zdrowej sieci.
        let before = start - (1000.0 * ticks_per_ms) as i64;
        self.resent.iter().filter(|r| r.1 == pid && r.0 >= before && r.0 <= end).count() >= 2
    }

    pub fn summary(&self, pid: u32, ms_per_tick: f64) -> Option<Summary> {
        let resent = self.resent.iter().filter(|r| r.1 == pid).count() as u32;
        if self.answered < PROVEN && resent == 0 {
            return None;
        }
        let ms = |o: &(i64, i64)| ((o.1 - o.0) as f64 * ms_per_tick) as f32;
        Some(Summary {
            asked: if self.answered >= PROVEN { self.answered + self.lost } else { 0 },
            lost: self.lost,
            outages: self.outages.len() as u32,
            outage_ms: self.outages.iter().map(ms).fold(0.0, |a, b| a + b),
            longest_ms: self.outages.iter().map(ms).fold(0.0, f32::max),
            resent,
        })
    }
}

impl Summary {
    /// Sieć przeszkadzała: były przerwy albo częste ponowne wysyłki.
    pub fn bad(&self) -> bool {
        self.outages > 0 || self.resent >= 10
    }

    pub fn text(&self) -> String {
        let mut parts = Vec::new();
        if self.outages > 0 {
            parts.push(crate::trf!(
                "router nie odpowiadał {} razy, łącznie {:.1} s, najdłużej {:.1} s",
                "the router did not answer {} times, {:.1} s in total, {:.1} s at most",
                self.outages,
                self.outage_ms / 1000.0,
                self.longest_ms / 1000.0
            ));
        } else if self.asked > 0 {
            parts.push(crate::i18n::tr("router odpowiadał bez przerw", "the router answered without gaps").to_owned());
        }
        if self.resent > 0 {
            parts.push(crate::trf!("pakiety gry wysłane ponownie: {}", "game packets sent again: {}", self.resent));
        }
        parts.join(", ")
    }

    pub fn hint(&self) -> String {
        let mut text = crate::i18n::tr(
            "W trakcie pomiaru program co 250 ms pyta Twój router, czy odpowiada (zwykły ping w sieci domowej, nic nie wychodzi do internetu), i liczy pakiety, które gra musiała wysłać ponownie. Gra online bez danych z serwera potrafi stanąć w miejscu, nawet gdy klatki są płynne - wtedy nie widać tego w FPS. Przerwa w odpowiedziach routera to kłopot z routerem, kablem albo Wi-Fi, nie z komputerem: uruchom router ponownie, zmień gniazdo lub kabel, sprawdź, czy inny komputer nie obciąża sieci. Same ponowne wysyłki bez przerw routera wskazują dalej: na dostawcę internetu albo serwer gry.",
            "During the measurement the program asks your router every 250 ms whether it answers (an ordinary ping inside the home network, nothing goes to the internet) and counts the packets the game had to send again. An online game without data from its server can freeze even when frames are smooth - FPS does not show it. A gap in the router's answers means trouble with the router, the cable or Wi-Fi, not with the computer: restart the router, change the port or cable, check whether another computer is loading the network. Packets sent again without router gaps point further away: to the internet provider or the game's server.",
        )
        .to_owned();
        if self.asked > 0 {
            text += "\n\n";
            text += &crate::trf!("Pytania do routera: {}, bez odpowiedzi: {}.", "Router asked: {}, no answer: {}.", self.asked, self.lost);
        }
        text
    }
}

/// Pyta router w osobnym wątku, aż `stop` będzie prawdą. `result` dostaje
/// chwilę wysłania, chwilę odpowiedzi i czy odpowiedź przyszła.
#[cfg(windows)]
pub fn watch(stop: std::sync::Arc<std::sync::atomic::AtomicBool>, now: fn() -> i64, result: impl Fn(i64, i64, bool) + Send + 'static) {
    crate::spawn("net-watch", move || {
        let Some(mut router) = sys::Router::open() else { return };
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            let start = std::time::Instant::now();
            let sent = now();
            let ok = router.ask(TIMEOUT_MS);
            result(sent, now(), ok);
            std::thread::sleep(std::time::Duration::from_millis(EVERY_MS).saturating_sub(start.elapsed()));
        }
    });
}

#[cfg(windows)]
pub(crate) use sys::Router;

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;

    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetBestRoute(destination: u32, source: u32, row: *mut [u32; 14]) -> u32;
        fn IcmpCreateFile() -> isize;
        fn IcmpCloseHandle(handle: isize) -> i32;
        fn IcmpSendEcho(handle: isize, destination: u32, data: *const c_void, size: u16, options: *const c_void, reply: *mut c_void, reply_size: u32, timeout: u32) -> u32;
    }

    pub struct Router {
        handle: isize,
        address: u32,
    }

    impl Router {
        /// Brama, przez którą idzie ruch do internetu (odczyt tabeli tras,
        /// nic nie jest wysyłane).
        pub fn open() -> Option<Self> {
            let mut row = [0u32; 14];
            // SAFETY: MIB_IPFORWARDROW to 14 pól po 4 bajty; pole 3 - następny skok.
            if unsafe { GetBestRoute(u32::from_ne_bytes([1, 1, 1, 1]), 0, &mut row) } != 0 || row[3] == 0 {
                return None;
            }
            Self::with(row[3])
        }

        /// Dowolny adres IPv4.
        pub fn to(address: [u8; 4]) -> Option<Self> {
            Self::with(u32::from_ne_bytes(address))
        }

        fn with(address: u32) -> Option<Self> {
            // SAFETY: bez argumentów.
            let handle = unsafe { IcmpCreateFile() };
            (handle != 0 && handle != -1).then_some(Self { handle, address })
        }

        pub fn ask(&mut self, timeout_ms: u32) -> bool {
            let data = [0u8; 8];
            // ICMP_ECHO_REPLY (40 bajtów) + dane + 8; wyrównanie do wskaźnika.
            let mut reply = [0u64; 16];
            // SAFETY: bufory lokalne z podanymi rozmiarami.
            let n = unsafe {
                IcmpSendEcho(self.handle, self.address, data.as_ptr().cast(), data.len() as u16, std::ptr::null(), reply.as_mut_ptr().cast(), size_of_val(&reply) as u32, timeout_ms)
            };
            // Pole Status (bajty 4-7): 0 - odpowiedź.
            n > 0 && (reply[0] >> 32) as u32 == 0
        }
    }

    impl Drop for Router {
        fn drop(&mut self) {
            // SAFETY: uchwyt z IcmpCreateFile.
            unsafe { IcmpCloseHandle(self.handle) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 tik = 1 ms; odpowiedzi co 250 ms, bez nich między 5 a 9 s.
    fn net() -> Net {
        let mut n = Net::default();
        for t in (0..20_000).step_by(250) {
            n.ping(t, t + 5, !(5_000..9_000).contains(&t));
        }
        n
    }

    #[test]
    fn outage() {
        let n = net();
        let s = n.summary(7, 1.0).unwrap();
        assert_eq!((s.asked, s.lost, s.outages, s.outage_ms), (80, 16, 1, 4005.0));
        assert!(s.bad());
        assert!(n.explains(7, 6_000, 6_100, 1.0));
        // Gra nadrabia tuż po przerwie; później to już nie sieć.
        assert!(n.explains(7, 9_800, 9_900, 1.0));
        assert!(!n.explains(7, 12_000, 12_100, 1.0));
        assert!(!n.explains(7, 4_000, 4_100, 1.0));
    }

    #[test]
    fn single_loss_and_silent_router() {
        let mut n = Net::default();
        for t in 0..20 {
            n.ping(t * 250, t * 250 + 5, t != 12);
        }
        let s = n.summary(7, 1.0).unwrap();
        assert_eq!((s.lost, s.outages), (1, 0));
        assert!(!s.bad() && !n.explains(7, 3_000, 3_050, 1.0));
        // Router, który nigdy nie odpowiada na ping, nic nie mówi o sieci.
        let mut n = Net::default();
        (0..50).for_each(|t| n.ping(t * 250, t * 250 + 400, false));
        assert_eq!(n.summary(7, 1.0), None);
        assert!(!n.explains(7, 5_000, 5_100, 1.0));
    }

    #[test]
    fn game_packets_sent_again() {
        let mut n = Net::default();
        n.resent(1_000, 7);
        n.resent(1_200, 8);
        assert!(!n.explains(7, 1_300, 1_400, 1.0));
        n.resent(1_250, 7);
        assert!(n.explains(7, 1_300, 1_400, 1.0));
        assert_eq!(n.summary(7, 1.0).unwrap().resent, 2);
        assert_eq!(n.summary(9, 1.0), None);
    }

    /// Router tej sieci: `cargo test router_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn router_live() {
        let mut r = sys::Router::open().expect("brama");
        let times: Vec<(bool, std::time::Duration)> = (0..10)
            .map(|_| {
                let s = std::time::Instant::now();
                (r.ask(TIMEOUT_MS), s.elapsed())
            })
            .collect();
        println!("{times:?}");
        assert!(times.iter().any(|t| t.0));
    }
}
