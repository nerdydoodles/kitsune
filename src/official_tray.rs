use std::path::Path;
use std::time::Duration;

const RECHECK_INTERVAL: Duration = Duration::from_secs(30);

fn is_official_systray(argv: &[&str]) -> bool {
    let Some((bin, args)) = argv.split_first() else { return false };
    Path::new(bin).file_name().is_some_and(|name| name == "tailscale")
        && args.contains(&"systray")
        && !args.contains(&"configure")
}

fn is_running() -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else { return false };
    entries.flatten().any(|entry| {
        let Ok(cmdline) = std::fs::read(entry.path().join("cmdline")) else { return false };
        let cmdline = String::from_utf8_lossy(&cmdline);
        let argv: Vec<&str> = cmdline.split('\0').filter(|a| !a.is_empty()).collect();
        is_official_systray(&argv)
    })
}

// ! Inside Flatpak `/proc` only shows the sandbox's own processes, so the
// check would always come back empty; it's skipped there instead. Outside it,
// it keeps checking until found, since the official tray's own autostart can
// come up after Kitsune's at login.
pub fn spawn_detector(on_found: impl FnOnce() + Send + 'static) {
    if std::env::var_os("FLATPAK_ID").is_some() {
        return;
    }
    std::thread::spawn(move || loop {
        if is_running() {
            on_found();
            return;
        }
        std::thread::sleep(RECHECK_INTERVAL);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_official_systray_command() {
        assert!(is_official_systray(&["/usr/bin/tailscale", "systray"]));
        assert!(is_official_systray(&["tailscale", "systray", "--theme", "light"]));
    }

    #[test]
    fn ignores_other_tailscale_commands_and_binaries() {
        assert!(!is_official_systray(&["tailscale", "status"]));
        assert!(!is_official_systray(&["tailscale", "configure", "systray"]));
        assert!(!is_official_systray(&["/usr/bin/kitsune", "systray"]));
        assert!(!is_official_systray(&["tailscaled", "systray"]));
        assert!(!is_official_systray(&[]));
    }
}
