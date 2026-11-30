#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Tune Cache: pamięć RAM jako pamięć podręczna odczytów z dysku.
//!
//! Program obserwuje, które fragmenty plików są czytane z wybranych dysków,
//! i najczęściej używane trzyma w pamięci RAM - także po ponownym
//! uruchomieniu komputera. Opis działania jest w `engine.rs`.

mod autostart;
mod engine;
#[cfg(windows)]
mod etw;
mod heat;
mod settings;
mod sys;
mod ui;

// Moduły wspólne z Tune Center.
#[allow(dead_code)]
#[path = "../../src/elevation.rs"]
mod elevation;
#[allow(dead_code)]
#[path = "../../src/i18n.rs"]
mod i18n;
#[allow(dead_code, unused_imports)]
#[path = "../../src/tray.rs"]
mod tray;

use std::time::Duration;

use eframe::egui;

/// Nazwa programu: tytuł okna, ikona w zasobniku, blokada jednej kopii.
pub const APP_TITLE: &str = "Tune Cache";

const WINDOW_SIZE: [f32; 2] = [980.0, 760.0];

/// Wątek z nazwą (widoczną w narzędziach diagnostycznych).
pub fn spawn<F, T>(name: &str, f: F) -> std::thread::JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    std::thread::Builder::new().name(name.into()).spawn(f).expect("nie udało się uruchomić wątku")
}

/// Ikona okna i zasobnika: 128x128 pikseli, surowe RGBA.
fn window_icon() -> egui::IconData {
    egui::IconData { rgba: include_bytes!("../../assets/icon-128.rgba").to_vec(), width: 128, height: 128 }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    // Start z systemem: okno od razu zminimalizowane, pierwsze wczytanie po
    // opóźnieniu z ustawień.
    let minimized = has("--minimized");
    // Jedna kopia programu: ponowne uruchomienie pokazuje okno już działającej.
    #[cfg(windows)]
    if tray::activate_other_instance(!minimized, has("--restart")) {
        return Ok(());
    }
    let demo = has("--demo");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_TITLE)
            .with_icon(window_icon())
            .with_inner_size(WINDOW_SIZE)
            .with_min_inner_size([860.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(APP_TITLE, options, Box::new(move |cc| Ok(Box::new(ui::App::new(cc, minimized, demo)))))
}

/// Opóźnienie pierwszego wczytania: po starcie z systemem z ustawień (żeby
/// nie spowalniać uruchamiania Windows), po ręcznym - krótkie.
pub fn first_load_delay(minimized: bool, cfg: &settings::Config) -> Duration {
    if minimized {
        Duration::from_secs(cfg.delay_s as u64)
    } else {
        Duration::from_secs(3)
    }
}
