use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use rust_i18n::t;
use serde::{Deserialize, Deserializer};

const BIN: &str = "tailscale";

// ! Under Flatpak, `tailscale`/`pkexec` live on the host, outside the
// sandbox -- `flatpak-spawn --host` reaches them instead of calling them
// directly, which would just fail with "No such file or directory".
pub fn host_command(bin: &str) -> Command {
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

fn read_pipe_in_background<R: Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut buffer);
        }
        buffer
    })
}

pub fn is_installed() -> bool {
    host_command(BIN)
        .arg("version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

fn run(args: &[&str]) -> Result<String> {
    run_with_timeout(args, DEFAULT_TIMEOUT)
}

pub struct TimedOut;

impl std::fmt::Display for TimedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&t!("errors.daemon_not_responding"))
    }
}

// ! A hung `tailscaled` makes every CLI call block forever, and every call
// goes through the one serial worker -- without a deadline a single stuck
// call freezes every later action and refresh. The child is killed instead.
fn run_with_timeout(args: &[&str], timeout: Duration) -> Result<String> {
    let command = format!("tailscale {}", args.join(" "));
    let mut child = host_command(BIN)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("failed to execute `{command}`"))?;

    let stdout_reader = read_pipe_in_background(child.stdout.take());
    let stderr_reader = read_pipe_in_background(child.stderr.take());
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let message = TimedOut.to_string();
            log_command(command, false, message.clone());
            bail!("{message}");
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let output = std::process::Output {
        status,
        stdout: stdout_reader.join().unwrap_or_default(),
        stderr: stderr_reader.join().unwrap_or_default(),
    };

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
    #[serde(rename = "PublicKey", default)]
    pub public_key: String,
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
    #[serde(rename = "KeyExpiry", default)]
    pub key_expiry: Option<String>,
    #[serde(rename = "Expired", default)]
    pub expired: bool,
    #[serde(rename = "TaildropTarget", default)]
    pub taildrop_target: i64,
    #[serde(rename = "NoFileSharingReason", default, deserialize_with = "null_as_default")]
    pub no_file_sharing_reason: String,
}

// ! `ipnstate.TaildropTargetStatus` values. `tailscale file cp` itself refuses
// every value except Available (and Offline, which it tries anyway); the
// daemon never fills `NoFileSharingReason`, so the reason comes from here.
const TAILDROP_TARGET_AVAILABLE: i64 = 1;

fn taildrop_target_reason(target: i64) -> String {
    match target {
        TAILDROP_TARGET_AVAILABLE => "".into(),
        2 => t!("peers.send_reason_no_netmap"),
        3 => t!("peers.send_reason_not_running"),
        4 => t!("peers.send_reason_missing_cap"),
        5 => t!("peers.send_reason_offline"),
        6 => t!("peers.send_reason_no_peer_info"),
        7 => t!("peers.send_reason_unsupported_os"),
        8 => t!("peers.send_reason_no_peer_api"),
        9 => t!("peers.send_reason_other_user"),
        _ => t!("peers.send_reason_unknown"),
    }
    .into_owned()
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

// ! Only needs the date and time of the RFC 3339 timestamps `status --json`
// emits (`2027-06-19T15:42:15Z`, optionally with fractional seconds or an
// offset); a whole date-time crate for this one field isn't worth it.
fn parse_rfc3339_unix(value: &str) -> Option<i64> {
    let (date, rest) = value.split_once('T')?;
    let mut date = date.split('-').map(|p| p.parse::<i64>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let time_end = rest.find(['Z', '+', '-', '.']).unwrap_or(rest.len());
    let mut time = rest[..time_end].split(':').map(|p| p.parse::<i64>().ok());
    let (hour, minute, second) = (time.next()??, time.next()??, time.next()??);
    let offset = match rest.rfind(['+', '-']).filter(|&i| i >= time_end) {
        Some(i) => {
            let sign = if rest.as_bytes()[i] == b'-' { -1 } else { 1 };
            let (h, m) = rest[i + 1..].split_once(':')?;
            sign * (h.parse::<i64>().ok()? * 3600 + m.parse::<i64>().ok()? * 60)
        }
        None => 0,
    };
    let (y, m) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hour * 3600 + minute * 60 + second - offset)
}

impl PeerStatus {
    pub fn can_receive_files(&self) -> bool {
        self.taildrop_target == TAILDROP_TARGET_AVAILABLE
    }

    pub fn no_file_sharing_reason(&self) -> Option<String> {
        if self.can_receive_files() {
            None
        } else if !self.no_file_sharing_reason.is_empty() {
            Some(self.no_file_sharing_reason.clone())
        } else {
            Some(taildrop_target_reason(self.taildrop_target))
        }
    }

    pub fn file_target(&self) -> &str {
        match self.primary_ip() {
            "" => self.display_name(),
            ip => ip,
        }
    }

    pub fn key_expires_in_days(&self, now_unix: i64) -> Option<i64> {
        let expiry = parse_rfc3339_unix(self.key_expiry.as_deref()?)?;
        let left = expiry - now_unix;
        Some(if left <= 0 { -1 } else { (left + 86399) / 86400 })
    }

    pub fn magic_dns_name(&self) -> &str {
        self.dns_name.trim_end_matches('.')
    }

    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || [self.display_name(), self.magic_dns_name(), self.os.as_str()]
                .into_iter()
                .chain(self.tailscale_ips.iter().map(String::as_str))
                .any(|field| field.to_lowercase().contains(&query))
    }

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

// ! Field names are `tailscale get --json`'s (the same names as `tailscale
// set` flags, stable CLI since 1.102.1); the aliases are the older
// `tailscale debug prefs` names, kept for daemons without `get`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Prefs {
    #[serde(rename = "exit-node-allow-lan-access", alias = "ExitNodeAllowLANAccess", default)]
    pub exit_node_allow_lan_access: bool,
    #[serde(rename = "accept-dns", alias = "CorpDNS", default)]
    pub accept_dns: bool,
    #[serde(rename = "accept-routes", alias = "RouteAll", default)]
    pub accept_routes: bool,
    #[serde(rename = "ssh", alias = "RunSSH", default)]
    pub run_ssh: bool,
    #[serde(rename = "webclient", alias = "RunWebClient", default)]
    pub run_webclient: bool,
    #[serde(rename = "shields-up", alias = "ShieldsUp", default)]
    pub shields_up: bool,
    #[serde(rename = "operator", alias = "OperatorUser", default, deserialize_with = "null_as_default")]
    pub operator_user: String,
    #[serde(rename = "login-server", alias = "ControlURL", default, deserialize_with = "null_as_default")]
    pub control_url: String,
    #[serde(rename = "exit-node", default, deserialize_with = "null_as_default")]
    pub exit_node: String,
}

pub const AUTO_EXIT_NODE: &str = "auto:any";

const TAILSCALE_CONTROL_URLS: [&str; 2] = ["https://controlplane.tailscale.com", "https://login.tailscale.com"];

impl Prefs {
    pub fn uses_auto_exit_node(&self) -> bool {
        self.exit_node.starts_with("auto:")
    }

    pub fn uses_custom_control_server(&self) -> bool {
        let url = self.control_url.trim_end_matches('/');
        !url.is_empty() && !TAILSCALE_CONTROL_URLS.contains(&url)
    }

    pub fn custom_control_server_host(&self) -> Option<&str> {
        self.uses_custom_control_server().then(|| control_url_host(&self.control_url))
    }

    // ! A bare `tailscale up` keeps the profile's control server, but any
    // `up` with flags resets it to Tailscale's unless `--login-server` is
    // repeated, failing on Headscale accounts with "can't change
    // --login-server without --force-reauth".
    pub fn login_server_arg(&self) -> Option<String> {
        self.uses_custom_control_server().then(|| format!("--login-server={}", self.control_url))
    }
}

fn control_url_host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/').next().unwrap_or(rest)
}

pub fn is_valid_control_url(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    rest.is_some_and(|rest| !control_url_host(rest).is_empty() && !rest.contains(char::is_whitespace))
}

// ! `tailscale get` doesn't report the control server, so this one field
// still comes from `debug prefs`; failing to read it just means "assume
// Tailscale's own servers".
fn control_url_from_debug_prefs() -> Option<String> {
    #[derive(Deserialize)]
    struct ControlOnly {
        #[serde(rename = "ControlURL", default)]
        control_url: String,
    }
    let out = run(&["debug", "prefs"]).ok()?;
    serde_json::from_str::<ControlOnly>(&out).ok().map(|p| p.control_url)
}

pub fn get_prefs() -> Result<Prefs> {
    match run(&["get", "--json"]) {
        Ok(out) => {
            let mut prefs: Prefs = serde_json::from_str(&out).context("failed to parse `tailscale get --json`")?;
            if prefs.control_url.is_empty() {
                prefs.control_url = control_url_from_debug_prefs().unwrap_or_default();
            }
            Ok(prefs)
        }
        Err(e) if e.to_string().contains("unknown subcommand") => {
            let out = run(&["debug", "prefs"])?;
            serde_json::from_str(&out).context("failed to parse `tailscale debug prefs`")
        }
        Err(e) => Err(e),
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SwitchProfile {
    pub id: String,
    pub tailnet: String,
    pub account: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub nickname: String,
    #[serde(default)]
    pub selected: bool,
}

impl SwitchProfile {
    pub fn display_name(&self) -> &str {
        if self.nickname.is_empty() { &self.account } else { &self.nickname }
    }

    pub fn has_nickname(&self) -> bool {
        !self.nickname.is_empty() && self.nickname != self.account
    }
}

pub fn list_profiles() -> Result<Vec<SwitchProfile>> {
    let out = run(&["switch", "--list", "--json"])?;
    serde_json::from_str(&out).context("failed to parse `tailscale switch --list --json`")
}

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(30);

pub fn switch_to(id: &str) -> Result<()> {
    run_with_timeout(&["switch", id], CONNECTION_TIMEOUT)?;
    Ok(())
}

pub fn remove_profile(id: &str) -> Result<()> {
    run(&["switch", "remove", id])?;
    Ok(())
}

pub fn up() -> Result<()> {
    run_with_timeout(&["up"], CONNECTION_TIMEOUT)?;
    Ok(())
}

pub fn down() -> Result<()> {
    run_with_timeout(&["down"], CONNECTION_TIMEOUT)?;
    Ok(())
}

pub fn logout() -> Result<()> {
    run_with_timeout(&["logout"], CONNECTION_TIMEOUT)?;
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

const SEND_FILES_TIMEOUT: Duration = Duration::from_secs(10 * 60);

pub fn send_files(target: &str, files: &[PathBuf]) -> Result<()> {
    let files: Vec<String> = files.iter().map(|f| f.to_string_lossy().into_owned()).collect();
    let destination = format!("{target}:");
    let mut args = vec!["file", "cp"];
    args.extend(files.iter().map(String::as_str));
    args.push(&destination);
    run_with_timeout(&args, SEND_FILES_TIMEOUT)?;
    Ok(())
}

// ! `tailscale file get --wait --loop` never returns: it runs as its own
// supervised child, like `Interactive`, so it can't occupy the serial worker.
// `--verbose` is what makes it print one line per file it saves.
pub struct FileReceiver {
    folder: PathBuf,
    child: Mutex<Child>,
    exited: Arc<AtomicBool>,
    stopping: Arc<AtomicBool>,
}

impl FileReceiver {
    pub fn spawn(folder: &Path, on_file: impl Fn(String) + Send + 'static) -> Result<Self> {
        let folder_arg = folder.to_string_lossy().into_owned();
        let args = ["file", "get", "--wait", "--loop", "--verbose", "--conflict=rename", folder_arg.as_str()];
        let command = format!("tailscale {}", args.join(" "));
        let spawned = std::fs::create_dir_all(folder)
            .with_context(|| format!("failed to create {folder_arg}"))
            .and_then(|()| {
                host_command(BIN)
                    .args(args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .with_context(|| format!("failed to execute `{command}`"))
            });
        let mut child = spawned.inspect_err(|e| log_command(command.clone(), false, e.to_string()))?;

        let stdout = child.stdout.take();
        let stderr_reader = read_pipe_in_background(child.stderr.take());
        let child = Mutex::new(child);
        let exited = Arc::new(AtomicBool::new(false));
        let stopping = Arc::new(AtomicBool::new(false));
        let receiver = Self { folder: folder.to_owned(), child, exited: exited.clone(), stopping: stopping.clone() };

        std::thread::spawn(move || {
            let mut output = String::new();
            if let Some(stdout) = stdout {
                for line in BufReader::new(stdout).lines().map_while(std::result::Result::ok) {
                    match parse_received_file(&line) {
                        Some(name) => on_file(name),
                        None if !line.trim().trim_start_matches("waiting for file...").is_empty() => {
                            output.push_str(&line);
                            output.push('\n');
                        }
                        None => {}
                    }
                }
            }
            let stderr = String::from_utf8_lossy(&stderr_reader.join().unwrap_or_default()).into_owned();
            exited.store(true, Ordering::SeqCst);
            if !stopping.load(Ordering::SeqCst) {
                log_command(command, false, format!("{output}{stderr}"));
            }
        });
        Ok(receiver)
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::SeqCst)
    }

    pub fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        let mut child = self.child.lock().unwrap();
        let _ = child.kill();
        let _ = child.wait();
    }
}

// ! Matches `tailscale file get --verbose`'s `wrote <name> as <path> (<n>
// bytes)`. `waiting for file...` has no trailing newline, so it can prefix
// the same line. Returns the saved file's name, which `--conflict=rename`
// may have changed from the sender's (`photo (1).jpg`).
fn parse_received_file(line: &str) -> Option<String> {
    let mut line = line.trim();
    while let Some(rest) = line.strip_prefix("waiting for file...") {
        line = rest;
    }
    let rest = line.strip_prefix("wrote ")?;
    let rest = rest.strip_suffix(" bytes)")?;
    let (rest, _size) = rest.rsplit_once(" (")?;
    let (sent_name, written_path) = match rest.rsplit_once(" as /") {
        Some((name, path)) => (name, format!("/{path}")),
        None => rest.rsplit_once(" as ").map(|(name, path)| (name, path.to_owned()))?,
    };
    let written_name = Path::new(&written_path).file_name().map(|n| n.to_string_lossy().into_owned());
    Some(written_name.unwrap_or_else(|| sent_name.to_owned()))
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

pub fn is_valid_hostname(name: &str) -> bool {
    !name.is_empty() && name.len() <= 63 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub fn set_hostname(name: &str) -> Result<()> {
    let arg = format!("--hostname={name}");
    run(&["set", &arg])?;
    Ok(())
}

pub fn set_nickname(nickname: &str) -> Result<()> {
    let arg = format!("--nickname={nickname}");
    run(&["set", &arg])?;
    Ok(())
}

pub fn suggest_exit_node() -> Result<Option<String>> {
    let out = run(&["exit-node", "suggest"])?;
    Ok(parse_exit_node_suggestion(&out))
}

fn parse_exit_node_suggestion(out: &str) -> Option<String> {
    let name = out.lines().find_map(|line| line.strip_prefix("Suggested exit node:"))?.trim();
    let name = name.split('.').next().unwrap_or(name);
    (!name.is_empty()).then(|| name.to_owned())
}

pub fn ping(host: &str) -> Result<String> {
    run_with_timeout(&["ping", "--c", "4", host], Duration::from_secs(30))
}

pub fn netcheck() -> Result<String> {
    run_with_timeout(&["netcheck"], Duration::from_secs(30))
}

pub fn bugreport() -> Result<String> {
    let out = run_with_timeout(&["bugreport"], Duration::from_secs(60))?;
    parse_bugreport_id(&out).context("`tailscale bugreport` printed no ID")
}

fn parse_bugreport_id(out: &str) -> Option<String> {
    out.trim().lines().map(str::trim).rfind(|line| !line.is_empty()).map(str::to_owned)
}

pub fn is_daemon_unreachable(message: &str) -> bool {
    let message = message.to_lowercase();
    message.contains("failed to connect to local tailscale daemon") || message.contains("failed to connect to local tailscaled")
}

fn pkexec(args: &[&str]) -> Result<()> {
    let command = format!("pkexec {}", args.join(" "));
    let output = host_command("pkexec").args(args).output().with_context(|| format!("failed to execute `{command}`"))?;
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    log_command(command.clone(), output.status.success(), stderr.clone());
    if output.status.success() {
        Ok(())
    } else {
        bail!("{command}: {stderr}");
    }
}

pub fn update() -> Result<()> {
    pkexec(&[BIN, "update", "--yes"])
}

// ! Same file and keys Tailscale's own subnet-router docs use
// (https://tailscale.com/kb/1019/subnets), so it persists across reboots.
pub fn enable_ip_forwarding() -> Result<()> {
    pkexec(&[
        "sh",
        "-c",
        "printf 'net.ipv4.ip_forward = 1\nnet.ipv6.conf.all.forwarding = 1\n' > /etc/sysctl.d/99-tailscale.conf && sysctl -p /etc/sysctl.d/99-tailscale.conf",
    ])
}

pub fn start_daemon() -> Result<()> {
    pkexec(&["systemctl", "start", "tailscaled"])
}

pub fn is_operator_permission_error(message: &str) -> bool {
    message.contains("Access denied") && message.contains("prefs write access denied")
}

pub fn current_user() -> Option<String> {
    std::env::var("USER").ok().filter(|u| !u.is_empty())
}

pub fn grant_operator_permission() -> Result<()> {
    let user = current_user().context("$USER is not set")?;
    pkexec(&[BIN, "set", &format!("--operator={user}")])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(host_name: &str, dns_name: &str, ips: &[&str], online: bool, exit_option: bool, exit_active: bool) -> PeerStatus {
        PeerStatus {
            id: host_name.to_owned(),
            host_name: host_name.to_owned(),
            dns_name: dns_name.to_owned(),
            public_key: String::new(),
            os: "linux".to_owned(),
            tailscale_ips: ips.iter().map(|s| s.to_string()).collect(),
            online,
            exit_node: exit_active,
            exit_node_option: exit_option,
            key_expiry: None,
            expired: false,
            taildrop_target: 0,
            no_file_sharing_reason: String::new(),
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
    fn is_daemon_unreachable_matches_both_cli_wordings() {
        assert!(is_daemon_unreachable(
            "Failed to connect to local Tailscale daemon for /localapi/v0/prefs; not running? Error: dial unix /run/tailscale/tailscaled.sock: connect: no such file or directory"
        ));
        assert!(is_daemon_unreachable("failed to connect to local tailscaled; it doesn't appear to be running"));
        assert!(!is_daemon_unreachable("Access denied: prefs write access denied"));
    }

    #[test]
    fn peer_search_matches_name_dns_ip_and_os() {
        let p = peer("Laptop", "laptop.tail1234.ts.net.", &["100.64.0.7"], true, false, false);
        assert!(p.matches(""));
        assert!(p.matches("LAP"));
        assert!(p.matches("tail1234"));
        assert!(p.matches("100.64.0"));
        assert!(p.matches("linux"));
        assert!(!p.matches("phone"));
        assert_eq!(p.magic_dns_name(), "laptop.tail1234.ts.net");
    }

    #[test]
    fn rfc3339_timestamps_parse_to_unix_seconds() {
        assert_eq!(parse_rfc3339_unix("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339_unix("2027-06-19T15:42:15Z"), Some(1_813_419_735));
        assert_eq!(parse_rfc3339_unix("2027-06-19T15:42:15.123456789Z"), Some(1_813_419_735));
        assert_eq!(parse_rfc3339_unix("2027-06-19T12:42:15-03:00"), Some(1_813_419_735));
        assert_eq!(parse_rfc3339_unix("not a date"), None);
    }

    #[test]
    fn key_expiry_counts_whole_days_left() {
        let mut me = peer("me", "me.ts.net.", &[], true, false, false);
        assert_eq!(me.key_expires_in_days(0), None);
        me.key_expiry = Some("1970-01-11T12:00:00Z".to_owned());
        assert_eq!(me.key_expires_in_days(0), Some(11));
        assert_eq!(me.key_expires_in_days(10 * 86400 + 43_199), Some(1));
        assert_eq!(me.key_expires_in_days(11 * 86400), Some(-1));
    }

    #[test]
    fn exit_node_suggestion_is_parsed_to_its_short_name() {
        assert_eq!(
            parse_exit_node_suggestion("Suggested exit node: router.example.ts.net.\nTo accept this suggestion, use `tailscale set --exit-node=router.example.ts.net.`.\n"),
            Some("router".to_owned())
        );
        assert_eq!(parse_exit_node_suggestion("No exit node suggestion is available.\n"), None);
    }

    #[test]
    fn bugreport_id_is_the_last_non_empty_line() {
        assert_eq!(parse_bugreport_id("BUG-abc-20261222T000000Z-def\n"), Some("BUG-abc-20261222T000000Z-def".to_owned()));
        assert_eq!(parse_bugreport_id("warning: something\n\n  BUG-xyz  \n\n"), Some("BUG-xyz".to_owned()));
        assert_eq!(parse_bugreport_id(" \n\n"), None);
    }

    #[test]
    fn hostnames_are_validated_as_dns_labels() {
        assert!(is_valid_hostname("my-laptop-2"));
        assert!(is_valid_hostname(&"a".repeat(63)));
        assert!(!is_valid_hostname(""));
        assert!(!is_valid_hostname(&"a".repeat(64)));
        assert!(!is_valid_hostname("my laptop"));
        assert!(!is_valid_hostname("laptop.local"));
        assert!(!is_valid_hostname("notebook_1"));
        assert!(!is_valid_hostname("café"));
    }

    #[test]
    fn profiles_show_their_nickname_and_fall_back_to_the_account() {
        let profiles: Vec<SwitchProfile> = serde_json::from_str(
            r#"[
                {"id": "1", "nickname": "Work", "tailnet": "corp.com", "account": "me@corp.com", "selected": true},
                {"id": "2", "nickname": "me@home.com", "tailnet": "home", "account": "me@home.com"},
                {"id": "3", "tailnet": "old", "account": "me@old.com"}
            ]"#,
        )
        .unwrap();
        assert_eq!(profiles[0].display_name(), "Work");
        assert!(profiles[0].has_nickname());
        assert_eq!(profiles[1].display_name(), "me@home.com");
        assert!(!profiles[1].has_nickname());
        assert_eq!(profiles[2].display_name(), "me@old.com");
        assert!(!profiles[2].has_nickname());
    }

    #[test]
    fn custom_control_servers_get_their_login_server_repeated() {
        let saas = Prefs { control_url: "https://controlplane.tailscale.com".into(), ..Default::default() };
        assert!(!saas.uses_custom_control_server());
        assert_eq!(saas.login_server_arg(), None);

        let unknown = Prefs::default();
        assert!(!unknown.uses_custom_control_server());

        let headscale = Prefs { control_url: "https://hs.example.com".into(), ..Default::default() };
        assert!(headscale.uses_custom_control_server());
        assert_eq!(headscale.login_server_arg().as_deref(), Some("--login-server=https://hs.example.com"));
    }

    #[test]
    fn control_urls_must_be_http_or_https_with_a_host() {
        assert!(is_valid_control_url("https://hs.example.com"));
        assert!(is_valid_control_url("http://10.0.0.5:8080/"));
        assert!(!is_valid_control_url(""));
        assert!(!is_valid_control_url("hs.example.com"));
        assert!(!is_valid_control_url("https://"));
        assert!(!is_valid_control_url("ftp://hs.example.com"));
        assert!(!is_valid_control_url("https://hs.example .com"));
    }

    #[test]
    fn custom_control_server_host_is_only_shown_for_custom_servers() {
        let headscale = Prefs { control_url: "https://hs.example.com:8443/path".into(), ..Default::default() };
        assert_eq!(headscale.custom_control_server_host(), Some("hs.example.com:8443"));
        let saas = Prefs { control_url: "https://controlplane.tailscale.com".into(), ..Default::default() };
        assert_eq!(saas.custom_control_server_host(), None);
    }

    #[test]
    fn prefs_parse_both_get_json_and_debug_prefs() {
        let from_get: Prefs = serde_json::from_str(r#"{"accept-dns": true, "accept-routes": true, "ssh": false, "operator": "cesar"}"#).unwrap();
        assert!(from_get.accept_dns && from_get.accept_routes && !from_get.run_ssh);
        assert_eq!(from_get.operator_user, "cesar");

        let from_debug: Prefs = serde_json::from_str(r#"{"CorpDNS": false, "RouteAll": true, "OperatorUser": "cesar"}"#).unwrap();
        assert!(!from_debug.accept_dns && from_debug.accept_routes);
        assert_eq!(from_debug.operator_user, "cesar");
    }

    #[test]
    fn is_operator_permission_error_requires_both_substrings() {
        assert!(is_operator_permission_error(
            "Access denied: some/path: prefs write access denied"
        ));
        assert!(!is_operator_permission_error("Access denied: some other error"));
        assert!(!is_operator_permission_error("prefs write access denied, but no access line"));
    }

    #[test]
    fn received_file_lines_parse_to_the_saved_name() {
        assert_eq!(parse_received_file("wrote photo.jpg as /home/me/Downloads/photo.jpg (2048 bytes)"), Some("photo.jpg".to_owned()));
        assert_eq!(
            parse_received_file("waiting for file...waiting for file...wrote photo.jpg as /home/me/Downloads/photo (1).jpg (2048 bytes)"),
            Some("photo (1).jpg".to_owned())
        );
        assert_eq!(
            parse_received_file("wrote notes as of today.txt as /tmp/in/notes as of today.txt (5 bytes)"),
            Some("notes as of today.txt".to_owned())
        );
        assert_eq!(parse_received_file("waiting for file..."), None);
        assert_eq!(parse_received_file("moved 1/1 files"), None);
    }

    #[test]
    fn only_available_taildrop_targets_can_receive_files() {
        let mut p = peer("phone", "phone.ts.net.", &["100.64.0.3"], true, false, false);
        assert!(!p.can_receive_files());
        assert!(p.no_file_sharing_reason().is_some());

        p.taildrop_target = TAILDROP_TARGET_AVAILABLE;
        assert!(p.can_receive_files());
        assert_eq!(p.no_file_sharing_reason(), None);

        for target in [2, 3, 4, 5, 6, 7, 8, 9, 42] {
            p.taildrop_target = target;
            assert!(!p.can_receive_files());
            assert!(!p.no_file_sharing_reason().unwrap_or_default().is_empty());
        }

        p.no_file_sharing_reason = "custom".to_owned();
        assert_eq!(p.no_file_sharing_reason().as_deref(), Some("custom"));
    }

    #[test]
    fn taildrop_fields_parse_from_status_json() {
        let json = r#"{"ID": "n1", "HostName": "a", "DNSName": "", "OS": "linux", "TaildropTarget": 1, "NoFileSharingReason": null}"#;
        let p: PeerStatus = serde_json::from_str(json).unwrap();
        assert!(p.can_receive_files());
        assert_eq!(p.file_target(), "a");
    }
}
