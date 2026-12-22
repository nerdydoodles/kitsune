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

#[cfg(test)]
mod tests {
    fn used_keys(dir: &std::path::Path, keys: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                used_keys(&path, keys);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let source = std::fs::read_to_string(&path).unwrap();
                for chunk in source.split("t!(\"").skip(1) {
                    let key = chunk.split('"').next().unwrap();
                    if key.contains('.') && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') {
                        keys.push(key.to_owned());
                    }
                }
            }
        }
    }

    // ! Queries the backend directly instead of `t!`, which silently falls
    // back to English and would hide a key missing from another locale.
    #[test]
    fn every_translated_key_exists_in_every_locale() {
        let mut keys = Vec::new();
        used_keys(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut keys);
        assert!(keys.len() > 100, "found only {} t! keys", keys.len());
        let missing: Vec<String> = crate::app::SUPPORTED_LOCALES
            .iter()
            .flat_map(|(locale, _)| {
                keys.iter()
                    .filter(|key| crate::_RUST_I18N_BACKEND.translate(locale, key).is_none())
                    .map(move |key| format!("{locale}: {key}"))
            })
            .collect();
        assert!(missing.is_empty(), "missing translations: {missing:#?}");
    }
}
