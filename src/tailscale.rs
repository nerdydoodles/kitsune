use std::collections::HashMap;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use rust_i18n::t;
use serde::{Deserialize, Deserializer};

const BIN: &str = "tailscale";

// ! Under Flatpak, `tailscale`/`pkexec` live on the host, outside the
// sandbox -- `flatpak-spawn --host` reaches them instead of calling them
// directly, which would just fail with "No such file or directory".
fn host_command(bin: &str) -> Command {
    if std::env::var_os("FLATPAK_ID").is_some() {
        let mut command = Command::new("flatpak-spawn");
        command.args(["--host", "--", bin]);
        command
    } else {
        Command::new(bin)
    }
}

#[derive(Clone)]
pub struct LogLine {
    pub command: String,
    pub success: bool,
    pub output: String,
}

static LOG_SENDER: OnceLock<Mutex<Option<Sender<LogLine>>>> = OnceLock::new();

pub fn set_log_sender(tx: Sender<LogLine>) {
    *LOG_SENDER.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(tx);
}

fn log_command(command: String, success: bool, output: String) {
    if let Some(tx) = LOG_SENDER.get().and_then(|m| m.lock().unwrap().clone()) {
        let _ = tx.send(LogLine { command, success, output });
    }
}

pub fn is_installed() -> bool {
    host_command(BIN)
        .arg("version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn run(args: &[&str]) -> Result<String> {
    let command = format!("tailscale {}", args.join(" "));
    let output = host_command(BIN)
        .args(args)
        .output()
        .with_context(|| format!("failed to execute `{command}`"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        log_command(command, true, stdout.clone());
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        let msg = if stderr.trim().is_empty() { stdout } else { stderr };
        log_command(command, false, msg.clone());
        bail!("{}", msg.trim());
    }
}

// ! `#[serde(default)]` only covers a missing key; tailscaled also sends
// explicit `null`s (e.g. a half-known peer's `"TailscaleIPs": null`), and a
// single one would otherwise fail the whole `status --json` parse.
fn null_as_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Status {
    #[serde(rename = "Version")]
    pub version: String,
    #[serde(rename = "BackendState")]
    pub backend_state: String,
    #[serde(rename = "AuthURL")]
    pub auth_url: String,
    #[serde(rename = "TailscaleIPs", default, deserialize_with = "null_as_default")]
    pub tailscale_ips: Vec<String>,
    #[serde(rename = "Self")]
    pub self_: PeerStatus,
    #[serde(rename = "Health", default, deserialize_with = "null_as_default")]
    pub health: Vec<String>,
    #[serde(rename = "CurrentTailnet")]
    pub current_tailnet: Option<Tailnet>,
    #[serde(rename = "Peer", default, deserialize_with = "null_as_default")]
    pub peer: HashMap<String, PeerStatus>,
}

impl Status {
    pub fn is_running(&self) -> bool {
        self.backend_state == "Running"
    }

    pub fn needs_login(&self) -> bool {
        self.backend_state == "NeedsLogin"
    }

    pub fn state_label(&self) -> String {
        match self.backend_state.as_str() {
            "Running" => t!("status.state_connected").into_owned(),
            "Stopped" => t!("status.state_disconnected").into_owned(),
            "Starting" => t!("status.state_starting").into_owned(),
            "NeedsLogin" => t!("status.state_needs_login").into_owned(),
            "NeedsMachineAuth" => t!("status.state_needs_approval").into_owned(),
            other => other.to_owned(),
        }
    }

    pub fn peers_sorted(&self) -> Vec<&PeerStatus> {
        let mut peers: Vec<&PeerStatus> = self.peer.values().filter(|p| !p.id.is_empty()).collect();
        peers.sort_by_key(|p| p.display_name().to_lowercase());
        peers
    }

    pub fn exit_node_candidates(&self) -> Vec<&PeerStatus> {
        self.peers_sorted()
            .into_iter()
            .filter(|p| p.exit_node_option)
            .collect()
    }

    pub fn active_exit_node(&self) -> Option<&PeerStatus> {
        self.peer.values().find(|p| p.exit_node)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Tailnet {
    #[serde(rename = "Name")]
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PeerStatus {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "HostName")]
    pub host_name: String,
    #[serde(rename = "DNSName")]
    pub dns_name: String,
    #[serde(rename = "OS")]
    pub os: String,
    #[serde(rename = "TailscaleIPs", default, deserialize_with = "null_as_default")]
    pub tailscale_ips: Vec<String>,
    #[serde(rename = "Online", default)]
    pub online: bool,
    #[serde(rename = "ExitNode", default)]
    pub exit_node: bool,
    #[serde(rename = "ExitNodeOption", default)]
    pub exit_node_option: bool,
}

impl PeerStatus {
    pub fn primary_ip(&self) -> &str {
        self.tailscale_ips.first().map(|s| s.as_str()).unwrap_or("")
    }

    pub fn display_name(&self) -> &str {
        match self.dns_name.split('.').next() {
            Some(label) if !label.is_empty() => label,
            _ => &self.host_name,
        }
    }
}

pub fn get_status() -> Result<Status> {
    let out = run(&["status", "--json"])?;
    serde_json::from_str(&out).context("failed to parse `tailscale status --json`")
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Prefs {
    #[serde(rename = "ExitNodeAllowLANAccess", default)]
    pub exit_node_allow_lan_access: bool,
    #[serde(rename = "CorpDNS", default)]
    pub accept_dns: bool,
    #[serde(rename = "RouteAll", default)]
    pub accept_routes: bool,
    #[serde(rename = "RunSSH", default)]
    pub run_ssh: bool,
    #[serde(rename = "RunWebClient", default)]
    pub run_webclient: bool,
    #[serde(rename = "ShieldsUp", default)]
    pub shields_up: bool,
    #[serde(rename = "OperatorUser", default)]
    pub operator_user: String,
}

pub fn get_prefs() -> Result<Prefs> {
    let out = run(&["debug", "prefs"])?;
    serde_json::from_str(&out).context("failed to parse `tailscale debug prefs`")
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SwitchProfile {
    pub id: String,
    pub tailnet: String,
    pub account: String,
    #[serde(default)]
    pub selected: bool,
}

pub fn list_profiles() -> Result<Vec<SwitchProfile>> {
    let out = run(&["switch", "--list", "--json"])?;
    serde_json::from_str(&out).context("failed to parse `tailscale switch --list --json`")
}

pub fn switch_to(id: &str) -> Result<()> {
    run(&["switch", id])?;
    Ok(())
}

pub fn remove_profile(id: &str) -> Result<()> {
    run(&["switch", "remove", id])?;
    Ok(())
}

pub fn up() -> Result<()> {
    run(&["up"])?;
    Ok(())
}

pub fn down() -> Result<()> {
    run(&["down"])?;
    Ok(())
}

pub fn logout() -> Result<()> {
    run(&["logout"])?;
    Ok(())
}

// ! `tailscale login` and `tailscale up` (when the profile needs login) block
// until the user finishes signing in in the browser -- possibly forever.
// They run as a child process outside the serial worker thread so they can't
// stall every other command, and stay killable so the user can back out.
pub struct Interactive {
    command: String,
    child: Mutex<Child>,
}

impl Interactive {
    pub fn spawn(args: &[&str]) -> Result<Self> {
        let command = format!("tailscale {}", args.join(" "));
        let child = host_command(BIN)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("failed to execute `{command}`"))?;
        Ok(Self { command, child: Mutex::new(child) })
    }

    pub fn cancel(&self) {
        let _ = self.child.lock().unwrap().kill();
    }

    pub fn wait(&self) -> Result<()> {
        let status = loop {
            if let Some(status) = self.child.lock().unwrap().try_wait()? {
                break status;
            }
            std::thread::sleep(Duration::from_millis(250));
        };
        let mut stderr = String::new();
        if let Some(mut pipe) = self.child.lock().unwrap().stderr.take() {
            let _ = pipe.read_to_string(&mut stderr);
        }
        log_command(self.command.clone(), status.success(), stderr.clone());
        if status.success() {
            Ok(())
        } else {
            let msg = stderr.trim();
            bail!("{}", if msg.is_empty() { status.to_string() } else { msg.to_owned() });
        }
    }
}

pub fn set_bool_pref(flag: &str, value: bool) -> Result<()> {
    let arg = format!("--{flag}={value}");
    run(&["set", &arg])?;
    Ok(())
}

pub fn set_exit_node(node: Option<&str>) -> Result<()> {
    let arg = format!("--exit-node={}", node.unwrap_or(""));
    run(&["set", &arg])?;
    Ok(())
}

pub fn ping(host: &str) -> Result<String> {
    run(&["ping", "--c", "4", host])
}

pub fn netcheck() -> Result<String> {
    run(&["netcheck"])
}

pub fn is_operator_permission_error(message: &str) -> bool {
    message.contains("Access denied") && message.contains("prefs write access denied")
}

pub fn current_user() -> Option<String> {
    std::env::var("USER").ok().filter(|u| !u.is_empty())
}

pub fn is_accept_routes_warning(message: &str) -> bool {
    message.contains("advertising routes") && message.contains("--accept-routes is false")
}

pub fn grant_operator_permission() -> Result<()> {
    let user = current_user().context("$USER is not set")?;
    let arg = format!("--operator={user}");
    let output = host_command("pkexec")
        .args([BIN, "set", &arg])
        .output()
        .context("failed to execute `pkexec tailscale set --operator=...`")?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        bail!("pkexec tailscale set --operator={user}: {}", stderr.trim());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(host_name: &str, dns_name: &str, ips: &[&str], online: bool, exit_option: bool, exit_active: bool) -> PeerStatus {
        PeerStatus {
            id: host_name.to_owned(),
            host_name: host_name.to_owned(),
            dns_name: dns_name.to_owned(),
            os: "linux".to_owned(),
            tailscale_ips: ips.iter().map(|s| s.to_string()).collect(),
            online,
            exit_node: exit_active,
            exit_node_option: exit_option,
        }
    }

    #[test]
    fn display_name_prefers_the_dns_name_label() {
        let p = peer("fallback", "workstation.example.ts.net.", &[], true, false, false);
        assert_eq!(p.display_name(), "workstation");
    }

    #[test]
    fn display_name_falls_back_to_host_name_when_dns_name_is_empty() {
        let p = peer("fallback", "", &[], true, false, false);
        assert_eq!(p.display_name(), "fallback");
    }

    #[test]
    fn primary_ip_returns_the_first_address_or_empty() {
        let with_ips = peer("a", "a.ts.net.", &["100.64.0.2", "fd7a::2"], true, false, false);
        assert_eq!(with_ips.primary_ip(), "100.64.0.2");

        let without_ips = peer("b", "b.ts.net.", &[], true, false, false);
        assert_eq!(without_ips.primary_ip(), "");
    }

    #[test]
    fn peers_sorted_orders_case_insensitively_by_display_name() {
        let mut status = Status::default();
        status.peer.insert("1".into(), peer("Zebra", "Zebra.ts.net.", &[], true, false, false));
        status.peer.insert("2".into(), peer("alpha", "alpha.ts.net.", &[], true, false, false));
        status.peer.insert("3".into(), peer("Beta", "Beta.ts.net.", &[], true, false, false));

        let names: Vec<&str> = status.peers_sorted().iter().map(|p| p.display_name()).collect();
        assert_eq!(names, vec!["alpha", "Beta", "Zebra"]);
    }

    #[test]
    fn exit_node_candidates_only_returns_peers_that_offer_to_be_one() {
        let mut status = Status::default();
        status.peer.insert("1".into(), peer("router", "router.ts.net.", &[], true, true, false));
        status.peer.insert("2".into(), peer("laptop", "laptop.ts.net.", &[], true, false, false));

        let names: Vec<&str> = status.exit_node_candidates().iter().map(|p| p.display_name()).collect();
        assert_eq!(names, vec!["router"]);
    }

    #[test]
    fn active_exit_node_finds_the_peer_currently_in_use() {
        let mut status = Status::default();
        status.peer.insert("1".into(), peer("router", "router.ts.net.", &[], true, true, true));
        status.peer.insert("2".into(), peer("laptop", "laptop.ts.net.", &[], true, false, false));

        assert_eq!(status.active_exit_node().map(|p| p.display_name()), Some("router"));
    }

    #[test]
    fn active_exit_node_is_none_when_nothing_is_active() {
        let mut status = Status::default();
        status.peer.insert("1".into(), peer("router", "router.ts.net.", &[], true, true, false));

        assert!(status.active_exit_node().is_none());
    }

    #[test]
    fn status_parses_null_lists_and_hides_peers_without_an_id() {
        let json = r#"{
            "Version": "1.0", "BackendState": "Running", "AuthURL": "",
            "TailscaleIPs": null, "Health": null, "CurrentTailnet": null,
            "Self": {"ID": "self", "HostName": "me", "DNSName": "", "OS": "linux", "TailscaleIPs": null},
            "Peer": {
                "nodekey:ghost": {"ID": "", "HostName": "", "DNSName": "", "OS": "", "TailscaleIPs": null},
                "nodekey:real": {"ID": "n1", "HostName": "real", "DNSName": "real.ts.net.", "OS": "linux", "TailscaleIPs": ["100.64.0.9"]}
            }
        }"#;
        let status: Status = serde_json::from_str(json).expect("null lists must not fail the parse");
        assert!(status.tailscale_ips.is_empty());
        let names: Vec<&str> = status.peers_sorted().iter().map(|p| p.display_name()).collect();
        assert_eq!(names, vec!["real"]);
    }

    #[test]
    fn is_running_and_needs_login_read_the_backend_state() {
        let running = Status { backend_state: "Running".to_owned(), ..Default::default() };
        assert!(running.is_running());
        assert!(!running.needs_login());

        let needs_login = Status { backend_state: "NeedsLogin".to_owned(), ..Default::default() };
        assert!(!needs_login.is_running());
        assert!(needs_login.needs_login());
    }

    #[test]
    fn is_accept_routes_warning_matches_the_daemon_health_message() {
        assert!(is_accept_routes_warning("Some peers are advertising routes but --accept-routes is false"));
        assert!(!is_accept_routes_warning("Tailscale is stopped."));
    }

    #[test]
    fn is_operator_permission_error_requires_both_substrings() {
        assert!(is_operator_permission_error(
            "Access denied: some/path: prefs write access denied"
        ));
        assert!(!is_operator_permission_error("Access denied: some other error"));
        assert!(!is_operator_permission_error("prefs write access denied, but no access line"));
    }
}
