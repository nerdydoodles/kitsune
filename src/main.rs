rust_i18n::i18n!("locales", fallback = "en");

mod app;
mod autostart;
mod health;
mod network;
mod notify;
mod official_tray;
mod taildrop;
mod tailscale;
mod theme;
mod tray;
mod ui;
mod widgets;

use app::KitsuneApp;
use widgets::logo;

fn main() -> eframe::Result<()> {
    if !tailscale::is_installed() {
        eprintln!(
            "error: the `tailscale` CLI was not found in PATH.\n\
             Install it from https://tailscale.com/download and make sure it's running\n\
             (tailscaled) before launching this app."
        );
        std::process::exit(1);
    }

    let start_minimized = std::env::args().any(|arg| arg == "--start-minimized");

    // ! Only force X11 when a real X server is reachable ($DISPLAY set) --
    // winit's native-Wayland backend doesn't implement
    // `Window::set_visible`/`focus_window`, which breaks minimize-to-tray,
    // so X11 (via XWayland, present on virtually every desktop) is
    // preferred when it's available. But forcing X11 unconditionally
    // crashes outright (`XOpenDisplayFailed`) on hosts with no X server at
    // all -- increasingly common on Wayland-only compositors, and on
    // Flatpak installs where the sandbox's X11 socket isn't bridged to a
    // working X server. On those, fall back to winit's own default
    // platform detection (Wayland) so the app still opens; minimize-to-tray
    // may not work there.
    let has_x11_display = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());

    let icon_rgba = logo::rgba(64, theme::ACCENT_RGB, logo::Pattern::Signature);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1024.0, 768.0])
            .with_min_inner_size([1024.0, 768.0])
            .with_resizable(true)
            .with_decorations(false)
            .with_title("Kitsune")
            .with_icon(egui::IconData {
                rgba: icon_rgba,
                width: 64,
                height: 64,
            }),
        persist_window: false,
        event_loop_builder: if has_x11_display {
            Some(Box::new(|builder| {
                use winit::platform::x11::EventLoopBuilderExtX11 as _;
                builder.with_x11();
            }))
        } else {
            None
        },
        ..Default::default()
    };

    eframe::run_native(
        "Kitsune",
        options,
        Box::new(move |cc| Ok(Box::new(KitsuneApp::new(cc, start_minimized)))),
    )
}
