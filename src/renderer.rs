//! Rysowanie okna: OpenGL, a gdy go brakuje - DirectX 12.
//!
//! Bez działającego OpenGL sterownika Windows podstawia własny OpenGL 1.1
//! i egui nie rusza ("egui_glow requires opengl 2.0+"). Wtedy okno otwiera się
//! przez DirectX na karcie, a gdy i to się nie uda - przez DirectX liczony
//! procesorem (WARP; działa bez sterownika karty, ale mocno obciąża procesor).
//! `--renderer opengl|directx|directx-software` wymusza jeden sposób.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use eframe::{egui_wgpu, wgpu, NativeOptions};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    OpenGl,
    DirectX,
    /// DirectX liczony procesorem (WARP).
    DirectXSoftware,
}

impl Kind {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "opengl" => Self::OpenGl,
            "directx" => Self::DirectX,
            "directx-software" => Self::DirectXSoftware,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::OpenGl => "OpenGL",
            Self::DirectX => "DirectX 12",
            Self::DirectXSoftware => "DirectX 12 (WARP)",
        }
    }
}

/// Kolejne sposoby rysowania dla argumentów programu.
fn order(args: &[String]) -> Vec<Kind> {
    let forced = args.iter().position(|a| a == "--renderer").and_then(|i| args.get(i + 1)).and_then(|s| Kind::parse(s));
    match forced {
        Some(k) => vec![k],
        None => vec![Kind::OpenGl, Kind::DirectX, Kind::DirectXSoftware],
    }
}

static USED: Mutex<Option<String>> = Mutex::new(None);

/// Czym rysowane jest okno (do raportu diagnostyki); `None` - bez okna.
pub fn used() -> Option<String> {
    USED.lock().ok().and_then(|u| u.clone())
}

/// Karta do rysowania: programowa (WARP) albo pierwsza sprzętowa.
fn pick(adapters: &[wgpu::Adapter], software: bool) -> Result<wgpu::Adapter, String> {
    adapters
        .iter()
        .find(|a| (a.get_info().device_type == wgpu::DeviceType::Cpu) == software)
        .cloned()
        .ok_or_else(|| "no DirectX 12 adapter".to_owned())
}

fn options(mut o: NativeOptions, kind: Kind) -> NativeOptions {
    if kind == Kind::OpenGl {
        o.renderer = eframe::Renderer::Glow;
        return o;
    }
    o.renderer = eframe::Renderer::Wgpu;
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let software = kind == Kind::DirectXSoftware;
    setup.native_adapter_selector = Some(Arc::new(move |list, _| pick(list, software)));
    // Tylko tyle, ile ma karta - domyślne limity odrzucają starsze modele.
    setup.device_descriptor = Arc::new(|adapter| wgpu::DeviceDescriptor {
        label: Some("Tune Center"),
        required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
        ..Default::default()
    });
    o.wgpu_options.wgpu_setup = setup.into();
    o
}

/// Otwiera okno pierwszym działającym sposobem. Błąd po utworzeniu programu
/// nie uruchamia go drugi raz.
pub fn run<A: eframe::App + 'static>(
    title: &str,
    args: &[String],
    native: impl Fn() -> NativeOptions,
    app: impl Fn(&eframe::CreationContext<'_>) -> A,
) -> eframe::Result<()> {
    let mut failed: Vec<String> = Vec::new();
    for kind in order(args) {
        let created = AtomicBool::new(false);
        let result = eframe::run_native(
            title,
            options(native(), kind),
            Box::new(|cc| {
                created.store(true, Relaxed);
                if let Some(state) = &cc.wgpu_render_state {
                    restart_when_lost(&state.device);
                }
                if let Ok(mut u) = USED.lock() {
                    let card = cc.wgpu_render_state.as_ref().map(|s| s.adapter.get_info().name);
                    *u = Some(describe(kind, card.as_deref(), &failed));
                }
                Ok(Box::new(app(cc)))
            }),
        );
        match result {
            Err(e) if !created.load(Relaxed) => {
                let line = format!("{}: {e}", kind.name());
                eprintln!("okno: {line}");
                failed.push(line);
            }
            r => return r,
        }
    }
    // Błąd jest już pokazany - następny start nie zgłasza go jako awarii.
    crate::crash::watch_end();
    crate::crash::message_box(crate::i18n::tr("Tune Center - błąd grafiki", "Tune Center - graphics error"), &no_window_text(&failed));
    std::process::exit(1);
}

/// Reset karty (TDR) unieważnia urządzenie DirectX, a egui nie tworzy nowego -
/// okno zamarłoby albo program zakończyłby się awarią. Program uruchamia się
/// wtedy ponownie; reset zaraz po starcie przełącza na rysowanie procesorem.
fn restart_when_lost(device: &wgpu::Device) {
    let started = std::time::Instant::now();
    device.set_device_lost_callback(move |reason, message| {
        if reason == wgpu::DeviceLostReason::Destroyed {
            return;
        }
        eprintln!("okno: DirectX przerwany ({message}), ponowne uruchomienie");
        let args: Vec<String> = std::env::args().skip(1).collect();
        let args = restart_args(&args, started.elapsed() < std::time::Duration::from_secs(20));
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).args(args).spawn();
        }
        crate::crash::watch_end();
        std::process::exit(0);
    });
    // Domyślnie każdy błąd wgpu kończy program (panic).
    device.on_uncaptured_error(Arc::new(|e: wgpu::Error| eprintln!("okno: {e}")));
}

fn restart_args(args: &[String], software: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--restart" => {}
            "--renderer" if software => {
                it.next();
            }
            _ => out.push(a.clone()),
        }
    }
    out.push("--restart".to_owned());
    if software {
        out.extend(["--renderer".to_owned(), "directx-software".to_owned()]);
    }
    out
}

fn describe(kind: Kind, card: Option<&str>, failed: &[String]) -> String {
    let mut text = kind.name().to_owned();
    if let Some(card) = card {
        text.push_str(&format!(" on {card}"));
    }
    if !failed.is_empty() {
        text.push_str(&format!(" (failed: {})", failed.join("; ")));
    }
    text
}

fn no_window_text(failed: &[String]) -> String {
    crate::trf!(
        "Nie udało się otworzyć okna programu.\n\nZainstaluj sterownik karty graficznej ze strony jej producenta (NVIDIA, AMD albo Intel) i uruchom komputer ponownie.\n\nSzczegóły:\n{}",
        "The program window could not be opened.\n\nInstall the graphics driver from the manufacturer's website (NVIDIA, AMD or Intel) and restart the computer.\n\nDetails:\n{}",
        failed.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn opengl_first_then_directx() {
        assert_eq!(order(&args(&["tc", "--minimized"])), [Kind::OpenGl, Kind::DirectX, Kind::DirectXSoftware]);
        // Nieznana albo brakująca wartość - jak bez argumentu.
        assert_eq!(order(&args(&["tc", "--renderer"])), [Kind::OpenGl, Kind::DirectX, Kind::DirectXSoftware]);
        assert_eq!(order(&args(&["tc", "--renderer", "x"])), [Kind::OpenGl, Kind::DirectX, Kind::DirectXSoftware]);
    }

    #[test]
    fn forced_renderer_has_no_fallback() {
        assert_eq!(order(&args(&["tc", "--renderer", "opengl"])), [Kind::OpenGl]);
        assert_eq!(order(&args(&["tc", "--demo", "--renderer", "directx"])), [Kind::DirectX]);
        assert_eq!(order(&args(&["tc", "--renderer", "directx-software"])), [Kind::DirectXSoftware]);
    }

    #[test]
    fn restart_keeps_arguments() {
        let a = args(&["--minimized", "--restart", "--renderer", "directx"]);
        assert_eq!(restart_args(&a, false), args(&["--minimized", "--renderer", "directx", "--restart"]));
        assert_eq!(restart_args(&a, true), args(&["--minimized", "--restart", "--renderer", "directx-software"]));
        assert_eq!(restart_args(&[], true), args(&["--restart", "--renderer", "directx-software"]));
    }

    #[test]
    fn report_says_why_directx_is_used() {
        assert_eq!(describe(Kind::OpenGl, None, &[]), "OpenGL");
        let failed = vec!["OpenGL: egui_glow requires opengl 2.0+. ".to_owned()];
        let text = describe(Kind::DirectX, Some("RTX"), &failed);
        assert!(text.starts_with("DirectX 12 on RTX (failed: OpenGL") && text.contains("requires opengl 2.0+"));
        assert!(no_window_text(&failed).contains(&failed[0]));
    }
}
