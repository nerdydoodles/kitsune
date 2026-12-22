use std::path::{Path, PathBuf};

use crate::tailscale::host_command;

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

fn user_dirs_file(home: &Path) -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("user-dirs.dirs"),
        None => home.join(".config/user-dirs.dirs"),
    }
}

pub fn default_download_dir() -> PathBuf {
    let home = home_dir();
    std::fs::read_to_string(user_dirs_file(&home))
        .ok()
        .and_then(|contents| download_dir_from_user_dirs(&contents, &home))
        .unwrap_or_else(|| home.join("Downloads"))
}

// ! `user-dirs.dirs` values are always either `"$HOME/<relative>"` or an
// absolute path (see `man user-dirs.dirs`); anything else is ignored.
fn download_dir_from_user_dirs(contents: &str, home: &Path) -> Option<PathBuf> {
    let value = contents.lines().find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?;
    let value = value.trim().trim_matches('"');
    if let Some(relative) = value.strip_prefix("$HOME") {
        let relative = relative.trim_start_matches('/');
        return Some(if relative.is_empty() { home.to_owned() } else { home.join(relative) });
    }
    value.starts_with('/').then(|| PathBuf::from(value))
}

pub enum Pick {
    Folder(PathBuf),
    Files,
}

// ! Runs zenity/kdialog through the same `host_command` as `tailscale`, so
// under Flatpak the dialog and the paths it returns are the host's -- the
// same filesystem the host's `tailscale` reads and writes. Returns `None`
// when neither picker is installed, and an empty list when cancelled.
pub fn pick(kind: &Pick) -> Option<Vec<PathBuf>> {
    let zenity_args: Vec<String> = match kind {
        Pick::Folder(start) => vec!["--file-selection".into(), "--directory".into(), format!("--filename={}/", start.display())],
        Pick::Files => vec!["--file-selection".into(), "--multiple".into(), "--separator=\n".into()],
    };
    let kdialog_args: Vec<String> = match kind {
        Pick::Folder(start) => vec!["--getexistingdirectory".into(), start.display().to_string()],
        Pick::Files => vec!["--getopenfilename".into(), "--multiple".into(), "--separate-output".into(), home_dir().display().to_string()],
    };
    for (bin, args) in [("zenity", zenity_args), ("kdialog", kdialog_args)] {
        match host_command(bin).args(&args).output() {
            Ok(output) if output.status.success() => return Some(parse_picker_output(&String::from_utf8_lossy(&output.stdout))),
            Ok(output) if output.status.code() == Some(1) => return Some(Vec::new()),
            _ => continue,
        }
    }
    None
}

fn parse_picker_output(stdout: &str) -> Vec<PathBuf> {
    stdout.lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_dir_resolves_home_relative_and_absolute_entries() {
        let home = Path::new("/home/me");
        let contents = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/Transferências\"\n";
        assert_eq!(download_dir_from_user_dirs(contents, home), Some(PathBuf::from("/home/me/Transferências")));
        assert_eq!(download_dir_from_user_dirs("XDG_DOWNLOAD_DIR=\"/data/dl\"", home), Some(PathBuf::from("/data/dl")));
        assert_eq!(download_dir_from_user_dirs("XDG_DOWNLOAD_DIR=\"$HOME/\"", home), Some(PathBuf::from("/home/me")));
    }

    #[test]
    fn download_dir_ignores_missing_or_relative_entries() {
        let home = Path::new("/home/me");
        assert_eq!(download_dir_from_user_dirs("XDG_DESKTOP_DIR=\"$HOME/Desktop\"", home), None);
        assert_eq!(download_dir_from_user_dirs("XDG_DOWNLOAD_DIR=\"Downloads\"", home), None);
        assert_eq!(download_dir_from_user_dirs("#XDG_DOWNLOAD_DIR=\"/x\"", home), None);
    }

    #[test]
    fn picker_output_splits_one_path_per_line() {
        assert_eq!(parse_picker_output("/a/b c.txt\n/d.png\n\n"), vec![PathBuf::from("/a/b c.txt"), PathBuf::from("/d.png")]);
        assert!(parse_picker_output("").is_empty());
    }
}
