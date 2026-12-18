//! Gniazdko z pomiarem Tuya (Wi-Fi albo Zigbee za bramką) w zakładce POWER:
//! moc, napięcie, prąd i licznik energii całego stanowiska.
//!
//! Parowanie raz przez chmurę Tuya (klucze projektu z iot.tuya.com), potem
//! odczyt tylko lokalnie przez protokół 3.3. Program niczego nie przełącza.

pub mod cloud;
pub mod crypto;
pub mod live;
pub mod protocol;
pub mod store;
pub mod ui;

pub use live::Live;

/// Stan integracji dla interfejsu: odczyt na żywo i okno parowania.
pub struct Tuya {
    pub live: Live,
    pub pairing: ui::Pairing,
}

impl Tuya {
    pub fn start(repaint: impl Fn() + Send + 'static) -> Self {
        Self { live: Live::start(repaint), pairing: ui::Pairing::default() }
    }

    /// Plakietka źródła na kafelkach podsumowania.
    pub fn badge(&self) -> Option<&'static str> {
        self.live.paired().map(|p| if p.zigbee { "TUYA · ZIGBEE" } else { "TUYA · WI-FI" })
    }
}
