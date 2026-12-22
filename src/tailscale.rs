use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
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
    #[serde(rename = "ClientVersion", default)]
    pub client_version: Option<ClientVersion>,
}

// ! Only filled in when the daemon checks for updates (`--update-check`),
// and on Linux only accurate from 1.106.3 onwards.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ClientVersion {
    #[serde(rename = "RunningLatest", default)]
    pub running_latest: bool,
    #[serde(rename = "LatestVersion", default, deserialize_with = "null_as_default")]
    pub latest_version: String,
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

    pub fn own_exit_nodes(&self) -> Vec<&PeerStatus> {
        self.exit_node_candidates().into_iter().filter(|p| !p.is_location_based()).collect()
    }

    pub fn location_exit_nodes(&self) -> Vec<&PeerStatus> {
        self.exit_node_candidates().into_iter().filter(|p| p.is_location_based()).collect()
    }

    pub fn available_update(&self) -> Option<&str> {
        let version = self.client_version.as_ref().filter(|v| !v.running_latest)?;
        (!version.latest_version.is_empty()).then_some(version.latest_version.as_str())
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
    #[serde(rename = "Location", default)]
    pub location: Option<Location>,
    #[serde(rename = "CurAddr", default, deserialize_with = "null_as_default")]
    pub cur_addr: String,
    #[serde(rename = "Relay", default, deserialize_with = "null_as_default")]
    pub relay: String,
    #[serde(rename = "PeerRelay", default, deserialize_with = "null_as_default")]
    pub peer_relay: String,
    #[serde(rename = "Active", default)]
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerConnection<'a> {
    Direct(&'a str),
    PeerRelay(&'a str),
    Derp(&'a str),
    Idle,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Location {
    #[serde(rename = "Country", default)]
    pub country: String,
    #[serde(rename = "City", default)]
    pub city: String,
    #[serde(rename = "CityCode", default)]
    pub city_code: String,
    #[serde(rename = "Priority", default)]
    pub priority: i64,
}

pub struct CityGroup<'a> {
    pub city: String,
    pub nodes: Vec<&'a PeerStatus>,
}

impl<'a> CityGroup<'a> {
    pub fn best(&self) -> &'a PeerStatus {
        self.nodes[0]
    }
}

pub struct CountryGroup<'a> {
    pub country: String,
    pub cities: Vec<CityGroup<'a>>,
}

impl CountryGroup<'_> {
    pub fn node_count(&self) -> usize {
        self.cities.iter().map(|c| c.nodes.len()).sum()
    }
}

// ! Within a city the first node is the one `tailscale` itself would pick for
// a location-based preference: highest `Priority`, online before offline.
pub fn group_by_location<'a>(peers: &[&'a PeerStatus], query: &str) -> Vec<CountryGroup<'a>> {
    let mut countries: Vec<CountryGroup<'a>> = Vec::new();
    for &peer in peers {
        let Some(location) = peer.location.as_ref().filter(|_| peer.matches_location(query)) else {
            continue;
        };
        let country_index = match countries.iter().position(|c| c.country == location.country) {
            Some(i) => i,
            None => {
                countries.push(CountryGroup { country: location.country.clone(), cities: Vec::new() });
                countries.len() - 1
            }
        };
        let cities = &mut countries[country_index].cities;
        let city_key = |l: &Location| if l.city_code.is_empty() { l.city.clone() } else { l.city_code.clone() };
        match cities.iter_mut().find(|c| c.nodes[0].location.as_ref().map(city_key) == Some(city_key(location))) {
            Some(city) => city.nodes.push(peer),
            None => cities.push(CityGroup { city: location.city.clone(), nodes: vec![peer] }),
        }
    }
    countries.sort_by_key(|c| c.country.to_lowercase());
    for country in &mut countries {
        country.cities.sort_by_key(|c| c.city.to_lowercase());
        for city in &mut country.cities {
            city.nodes.sort_by_key(|p| {
                (std::cmp::Reverse(p.location.as_ref().map_or(0, |l| l.priority)), !p.online, p.display_name().to_lowercase())
            });
        }
    }
    countries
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

    // ! `Relay` is the peer's home DERP region and is set even for idle
    // peers with no path at all, so it only means "relayed" when there's
    // recent traffic and no direct address (same rule `tailscale status`
    // uses for its "relay"/"direct" column).
    pub fn connection(&self) -> Option<PeerConnection<'_>> {
        if !self.online {
            None
        } else if !self.cur_addr.is_empty() {
            Some(PeerConnection::Direct(&self.cur_addr))
        } else if !self.peer_relay.is_empty() {
            Some(PeerConnection::PeerRelay(&self.peer_relay))
        } else if !self.active {
            Some(PeerConnection::Idle)
        } else if !self.relay.is_empty() {
            Some(PeerConnection::Derp(&self.relay))
        } else {
            None
        }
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

    pub fn is_location_based(&self) -> bool {
        self.location.is_some()
    }

    pub fn matches_location(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || [self.display_name(), self.location.as_ref().map_or("", |l| l.country.as_str()), self.location.as_ref().map_or("", |l| l.city.as_str())]
                .into_iter()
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
    #[serde(rename = "advertise-exit-node", default)]
    pub advertise_exit_node: bool,
    #[serde(rename = "advertise-routes", alias = "AdvertiseRoutes", default, deserialize_with = "routes_text_or_list")]
    pub advertise_routes: Vec<String>,
    #[serde(rename = "stateful-filtering", default)]
    pub stateful_filtering: bool,
    #[serde(rename = "NoStatefulFiltering", default)]
    no_stateful_filtering: Option<bool>,
    #[serde(rename = "netfilter-mode", alias = "NetfilterMode", default, deserialize_with = "netfilter_name_or_code")]
    pub netfilter_mode: NetfilterMode,
    #[serde(rename = "report-posture", alias = "PostureChecking", default)]
    pub report_posture: bool,
    #[serde(rename = "auto-update", alias = "AutoUpdate", default, deserialize_with = "auto_update_flag_or_object")]
    pub auto_update: bool,
    #[serde(rename = "relay-server-port", alias = "RelayServerPort", default, deserialize_with = "port_text_or_number")]
    pub relay_server_port: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NetfilterMode {
    #[default]
    On,
    NoDivert,
    Off,
}

impl NetfilterMode {
    pub const ALL: [NetfilterMode; 3] = [NetfilterMode::On, NetfilterMode::NoDivert, NetfilterMode::Off];

    pub fn flag_value(self) -> &'static str {
        match self {
            NetfilterMode::On => "on",
            NetfilterMode::NoDivert => "nodivert",
            NetfilterMode::Off => "off",
        }
    }

    pub fn from_flag_value(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.flag_value() == value)
    }
}

// ! `debug prefs` reports these with their internal Go types: netfilter mode
// as `preftype.NetfilterMode` (0 off, 1 nodivert, 2 on), auto-update as
// `{"Check", "Apply"}`, the relay port as a `*uint16`, and stateful
// filtering inverted as `NoStatefulFiltering`.
fn netfilter_name_or_code<'de, D>(deserializer: D) -> std::result::Result<NetfilterMode, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Mode {
        Name(String),
        Code(u8),
    }
    Ok(match Option::<Mode>::deserialize(deserializer)? {
        Some(Mode::Name(name)) => NetfilterMode::from_flag_value(&name).unwrap_or_default(),
        Some(Mode::Code(0)) => NetfilterMode::Off,
        Some(Mode::Code(1)) => NetfilterMode::NoDivert,
        _ => NetfilterMode::On,
    })
}

fn auto_update_flag_or_object<'de, D>(deserializer: D) -> std::result::Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum AutoUpdate {
        Flag(bool),
        Object {
            #[serde(rename = "Apply", default)]
            apply: Option<bool>,
        },
    }
    Ok(match Option::<AutoUpdate>::deserialize(deserializer)? {
        Some(AutoUpdate::Flag(flag)) => flag,
        Some(AutoUpdate::Object { apply }) => apply.unwrap_or(false),
        None => false,
    })
}

fn port_text_or_number<'de, D>(deserializer: D) -> std::result::Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Port {
        Text(String),
        Number(u16),
    }
    Ok(match Option::<Port>::deserialize(deserializer)? {
        Some(Port::Text(text)) => text,
        Some(Port::Number(port)) => port.to_string(),
        None => String::new(),
    })
}

pub fn is_valid_relay_port(port: &str) -> bool {
    port.is_empty() || port.parse::<u16>().is_ok()
}

// ! `get --json` reports routes as one comma-separated string; `debug prefs`
// as a list (or `null`) that also carries the exit node's default routes.
fn routes_text_or_list<'de, D>(deserializer: D) -> std::result::Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Routes {
        Text(String),
        List(Vec<String>),
    }
    Ok(match Option::<Routes>::deserialize(deserializer)? {
        Some(Routes::Text(text)) => text.split(',').map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned).collect(),
        Some(Routes::List(list)) => list,
        None => Vec::new(),
    })
}

const EXIT_NODE_ROUTES: [&str; 2] = ["0.0.0.0/0", "::/0"];

fn parse_prefs(out: &str) -> serde_json::Result<Prefs> {
    let mut prefs: Prefs = serde_json::from_str(out)?;
    if prefs.advertise_routes.iter().any(|r| EXIT_NODE_ROUTES.contains(&r.as_str())) {
        prefs.advertise_exit_node = true;
        prefs.advertise_routes.retain(|r| !EXIT_NODE_ROUTES.contains(&r.as_str()));
    }
    if let Some(no_stateful_filtering) = prefs.no_stateful_filtering {
        prefs.stateful_filtering = !no_stateful_filtering;
    }
    Ok(prefs)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteError {
    Invalid(String),
    HostBitsSet(String, String),
    ExitNodeRoute(String),
}

pub fn parse_routes(input: &str) -> std::result::Result<Vec<String>, RouteError> {
    input.split(',').map(str::trim).filter(|r| !r.is_empty()).map(parse_route).collect()
}

fn parse_route(route: &str) -> std::result::Result<String, RouteError> {
    let invalid = || RouteError::Invalid(route.to_owned());
    let (addr, bits) = route.split_once('/').ok_or_else(invalid)?;
    let addr: IpAddr = addr.parse().map_err(|_| invalid())?;
    let bits: u8 = bits.parse().map_err(|_| invalid())?;
    let masked = match addr {
        IpAddr::V4(v4) if bits <= 32 => IpAddr::V4(Ipv4Addr::from(u32::from(v4) & u32::MAX.checked_shl(32 - u32::from(bits)).unwrap_or(0))),
        IpAddr::V6(v6) if bits <= 128 => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & u128::MAX.checked_shl(128 - u32::from(bits)).unwrap_or(0))),
        _ => return Err(invalid()),
    };
    let canonical = format!("{masked}/{bits}");
    if bits == 0 {
        Err(RouteError::ExitNodeRoute(route.to_owned()))
    } else if masked != addr {
        Err(RouteError::HostBitsSet(route.to_owned(), canonical))
    } else {
        Ok(canonical)
    }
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
            let mut prefs = parse_prefs(&out).context("failed to parse `tailscale get --json`")?;
            if prefs.control_url.is_empty() {
                prefs.control_url = control_url_from_debug_prefs().unwrap_or_default();
            }
            Ok(prefs)
        }
        Err(e) if e.to_string().contains("unknown subcommand") => {
            let out = run(&["debug", "prefs"])?;
            parse_prefs(&out).context("failed to parse `tailscale debug prefs`")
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

pub fn set_pref(flag: &str, value: &str) -> Result<()> {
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

pub fn try_direct(host: &str) -> Result<String> {
    run_with_timeout(&["ping", "--until-direct", "--c", "10", host], Duration::from_secs(60))
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct NetcheckReport {
    #[serde(rename = "UDP", default)]
    pub udp: bool,
    #[serde(rename = "IPv4", default)]
    pub ipv4: bool,
    #[serde(rename = "IPv6", default)]
    pub ipv6: bool,
    #[serde(rename = "GlobalV4", default, deserialize_with = "null_as_default")]
    pub global_v4: String,
    #[serde(rename = "GlobalV6", default, deserialize_with = "null_as_default")]
    pub global_v6: String,
    #[serde(rename = "MappingVariesByDestIP", default)]
    pub mapping_varies_by_dest_ip: Option<bool>,
    #[serde(rename = "UPnP", default)]
    pub upnp: Option<bool>,
    #[serde(rename = "PMP", default)]
    pub pmp: Option<bool>,
    #[serde(rename = "PCP", default)]
    pub pcp: Option<bool>,
    #[serde(rename = "CaptivePortal", default)]
    pub captive_portal: Option<bool>,
    #[serde(rename = "PreferredDERP", default)]
    pub preferred_derp: i64,
    #[serde(rename = "RegionLatency", default, deserialize_with = "null_as_default")]
    region_latency_ns: HashMap<String, u64>,
    #[serde(skip)]
    region_names: HashMap<String, String>,
    #[serde(skip)]
    pub raw: String,
}

pub struct DerpLatency {
    pub name: String,
    pub millis: f64,
}

impl NetcheckReport {
    fn region_name(&self, id: &str) -> String {
        self.region_names.get(id).cloned().unwrap_or_else(|| format!("#{id}"))
    }

    pub fn port_mapping_protocols(&self) -> Vec<&'static str> {
        [(self.upnp, "UPnP"), (self.pmp, "NAT-PMP"), (self.pcp, "PCP")]
            .into_iter()
            .filter_map(|(on, name)| (on == Some(true)).then_some(name))
            .collect()
    }

    pub fn derp_latencies(&self) -> Vec<DerpLatency> {
        let mut latencies: Vec<(&String, u64)> = self.region_latency_ns.iter().map(|(id, ns)| (id, *ns)).collect();
        latencies.sort_by_key(|(id, ns)| (*ns, id.parse::<i64>().unwrap_or(i64::MAX)));
        latencies
            .into_iter()
            .map(|(id, ns)| DerpLatency { name: self.region_name(id), millis: ns as f64 / 1_000_000.0 })
            .collect()
    }

    pub fn nearest_derp(&self) -> Option<DerpLatency> {
        let id = self.preferred_derp.to_string();
        let ns = *self.region_latency_ns.get(&id)?;
        Some(DerpLatency { name: self.region_name(&id), millis: ns as f64 / 1_000_000.0 })
    }
}

// ! `netcheck --format json` prefixes its output with a "# Warning: this
// JSON format is not yet considered a stable interface" line on some
// versions, so parsing starts at the first `{`.
fn parse_netcheck(out: &str) -> Result<NetcheckReport> {
    let start = out.find('{').context("`tailscale netcheck` printed no JSON")?;
    let mut report: NetcheckReport =
        serde_json::from_str(&out[start..]).context("failed to parse `tailscale netcheck --format json`")?;
    report.raw = out.trim().to_owned();
    Ok(report)
}

fn parse_derp_region_names(out: &str) -> HashMap<String, String> {
    #[derive(Deserialize)]
    struct Region {
        #[serde(rename = "RegionName", default)]
        name: String,
    }
    #[derive(Deserialize)]
    struct DerpMap {
        #[serde(rename = "Regions", default, deserialize_with = "null_as_default")]
        regions: HashMap<String, Region>,
    }
    serde_json::from_str::<DerpMap>(out)
        .map(|m| m.regions.into_iter().filter(|(_, r)| !r.name.is_empty()).map(|(id, r)| (id, r.name)).collect())
        .unwrap_or_default()
}

pub fn netcheck() -> Result<NetcheckReport> {
    let out = run_with_timeout(&["netcheck", "--format", "json"], Duration::from_secs(30))?;
    let mut report = parse_netcheck(&out)?;
    if let Ok(map) = run(&["debug", "derp-map"]) {
        report.region_names = parse_derp_region_names(&map);
    }
    Ok(report)
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct DnsResolver {
    #[serde(rename = "Addr", default)]
    pub addr: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct DnsTailnet {
    #[serde(rename = "MagicDNSEnabled", default)]
    pub magic_dns_enabled: bool,
    #[serde(rename = "MagicDNSSuffix", default)]
    pub magic_dns_suffix: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvConfOwner {
    Tailscale,
    SystemdResolved,
    NetworkManager,
    Resolvconf,
    Other,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct DnsStatus {
    #[serde(rename = "TailscaleDNS", default)]
    pub tailscale_dns: bool,
    #[serde(rename = "CurrentTailnet", default)]
    pub current_tailnet: Option<DnsTailnet>,
    #[serde(rename = "Resolvers", default, deserialize_with = "null_as_default")]
    pub resolvers: Vec<DnsResolver>,
    #[serde(rename = "SplitDNSRoutes", default, deserialize_with = "null_as_default")]
    pub split_dns_routes: BTreeMap<String, Vec<DnsResolver>>,
    #[serde(rename = "SearchDomains", default, deserialize_with = "null_as_default")]
    pub search_domains: Vec<String>,
    #[serde(skip)]
    pub resolv_conf: Option<ResolvConfOwner>,
}

// ! `dns status` doesn't say who owns /etc/resolv.conf, but each manager
// leaves its own header comment in it -- the same markers tailscaled's own
// Linux DNS-mode detection (`net/dns/manager_linux.go`) looks for.
fn resolv_conf_owner(contents: &str) -> ResolvConfOwner {
    let comments: String =
        contents.lines().filter(|l| l.trim_start().starts_with('#')).collect::<Vec<_>>().join("\n").to_lowercase();
    if comments.contains("generated by tailscale") {
        ResolvConfOwner::Tailscale
    } else if comments.contains("systemd-resolved") {
        ResolvConfOwner::SystemdResolved
    } else if comments.contains("networkmanager") {
        ResolvConfOwner::NetworkManager
    } else if comments.contains("resolvconf") {
        ResolvConfOwner::Resolvconf
    } else {
        ResolvConfOwner::Other
    }
}

pub fn dns_status() -> Result<DnsStatus> {
    let out = run(&["dns", "status", "--all", "--json"])?;
    let mut status: DnsStatus = serde_json::from_str(&out).context("failed to parse `tailscale dns status --json`")?;
    status.resolv_conf = std::fs::read_to_string("/etc/resolv.conf").ok().map(|c| resolv_conf_owner(&c));
    Ok(status)
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct DnsAnswer {
    #[serde(rename = "Type", default)]
    record_type: String,
    #[serde(rename = "Body", default)]
    pub body: String,
}

impl DnsAnswer {
    pub fn record_type(&self) -> &str {
        self.record_type.strip_prefix("Type").unwrap_or(&self.record_type)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct DnsQueryResult {
    #[serde(rename = "Resolvers", default, deserialize_with = "null_as_default")]
    pub resolvers: Vec<DnsResolver>,
    #[serde(rename = "ResponseCode", default)]
    response_code: String,
    #[serde(rename = "Answers", default, deserialize_with = "null_as_default")]
    pub answers: Vec<DnsAnswer>,
}

impl DnsQueryResult {
    pub fn response_code(&self) -> &str {
        self.response_code.strip_prefix("RCode").unwrap_or(&self.response_code)
    }

    pub fn succeeded(&self) -> bool {
        self.response_code() == "Success"
    }
}

pub fn is_valid_dns_query_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && !name.starts_with('-') && !name.contains(char::is_whitespace)
}

pub fn dns_query(name: &str) -> Result<DnsQueryResult> {
    let out = run(&["dns", "query", "--json", "--", name.trim()])?;
    serde_json::from_str(&out).context("failed to parse `tailscale dns query --json`")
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
            location: None,
            cur_addr: String::new(),
            relay: String::new(),
            peer_relay: String::new(),
            active: false,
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
    fn advertised_routes_parse_from_both_get_json_and_debug_prefs() {
        let from_get = parse_prefs(r#"{"advertise-exit-node": true, "advertise-routes": "10.0.0.0/8,192.168.1.0/24"}"#).unwrap();
        assert!(from_get.advertise_exit_node);
        assert_eq!(from_get.advertise_routes, ["10.0.0.0/8", "192.168.1.0/24"]);

        let none = parse_prefs(r#"{"advertise-exit-node": false, "advertise-routes": ""}"#).unwrap();
        assert!(!none.advertise_exit_node && none.advertise_routes.is_empty());

        let from_debug = parse_prefs(r#"{"AdvertiseRoutes": ["0.0.0.0/0", "::/0", "10.0.0.0/8"]}"#).unwrap();
        assert!(from_debug.advertise_exit_node);
        assert_eq!(from_debug.advertise_routes, ["10.0.0.0/8"]);

        let null_routes = parse_prefs(r#"{"AdvertiseRoutes": null}"#).unwrap();
        assert!(!null_routes.advertise_exit_node && null_routes.advertise_routes.is_empty());
    }

    #[test]
    fn client_version_reports_an_available_update() {
        let parse = |json: &str| serde_json::from_str::<Status>(json).unwrap();
        let base = r#""Version": "1.102.5", "BackendState": "Running", "AuthURL": "", "Self": {"ID": "self", "HostName": "me", "DNSName": "", "OS": "linux"}"#;

        let outdated = parse(&format!(r#"{{{base}, "ClientVersion": {{"LatestVersion": "1.106.3", "Notify": true}}}}"#));
        assert_eq!(outdated.available_update(), Some("1.106.3"));

        let latest = parse(&format!(r#"{{{base}, "ClientVersion": {{"RunningLatest": true}}}}"#));
        assert_eq!(latest.available_update(), None);

        assert_eq!(parse(&format!(r#"{{{base}, "ClientVersion": null}}"#)).available_update(), None);
        assert_eq!(parse(&format!("{{{base}}}")).available_update(), None);
        assert_eq!(parse(&format!(r#"{{{base}, "ClientVersion": {{}}}}"#)).available_update(), None);
    }

    #[test]
    fn advanced_prefs_parse_from_get_json() {
        let prefs = parse_prefs(
            r#"{"stateful-filtering": true, "netfilter-mode": "nodivert", "report-posture": true, "auto-update": true, "relay-server-port": "40000"}"#,
        )
        .unwrap();
        assert!(prefs.stateful_filtering && prefs.report_posture && prefs.auto_update);
        assert_eq!(prefs.netfilter_mode, NetfilterMode::NoDivert);
        assert_eq!(prefs.relay_server_port, "40000");

        let defaults = parse_prefs(r#"{"stateful-filtering": false, "netfilter-mode": "off", "auto-update": false, "relay-server-port": ""}"#).unwrap();
        assert!(!defaults.stateful_filtering && !defaults.auto_update);
        assert_eq!(defaults.netfilter_mode, NetfilterMode::Off);
        assert_eq!(defaults.relay_server_port, "");
    }

    #[test]
    fn advanced_prefs_parse_from_debug_prefs() {
        let prefs = parse_prefs(
            r#"{"NoStatefulFiltering": false, "NetfilterMode": 1, "PostureChecking": true, "AutoUpdate": {"Check": true, "Apply": true}, "RelayServerPort": 40000}"#,
        )
        .unwrap();
        assert!(prefs.stateful_filtering && prefs.report_posture && prefs.auto_update);
        assert_eq!(prefs.netfilter_mode, NetfilterMode::NoDivert);
        assert_eq!(prefs.relay_server_port, "40000");

        let unset = parse_prefs(r#"{"NoStatefulFiltering": true, "NetfilterMode": 2, "AutoUpdate": {"Check": true, "Apply": null}}"#).unwrap();
        assert!(!unset.stateful_filtering && !unset.auto_update);
        assert_eq!(unset.netfilter_mode, NetfilterMode::On);
        assert_eq!(unset.relay_server_port, "");

        assert_eq!(parse_prefs(r#"{"NetfilterMode": 0}"#).unwrap().netfilter_mode, NetfilterMode::Off);
    }

    #[test]
    fn relay_ports_are_empty_or_a_u16() {
        assert!(is_valid_relay_port(""));
        assert!(is_valid_relay_port("0"));
        assert!(is_valid_relay_port("65535"));
        assert!(!is_valid_relay_port("65536"));
        assert!(!is_valid_relay_port("-1"));
        assert!(!is_valid_relay_port("port"));
    }

    #[test]
    fn routes_are_validated_as_canonical_cidrs() {
        assert_eq!(parse_routes(""), Ok(vec![]));
        assert_eq!(parse_routes(" , "), Ok(vec![]));
        assert_eq!(
            parse_routes("10.0.0.0/8, 192.168.1.0/24,fd7a:115c::/48, 10.1.2.3/32"),
            Ok(vec!["10.0.0.0/8".into(), "192.168.1.0/24".into(), "fd7a:115c::/48".into(), "10.1.2.3/32".into()])
        );
        assert_eq!(parse_routes("10.0.0.0"), Err(RouteError::Invalid("10.0.0.0".into())));
        assert_eq!(parse_routes("10.0.0.0/33"), Err(RouteError::Invalid("10.0.0.0/33".into())));
        assert_eq!(parse_routes("fd00::/129"), Err(RouteError::Invalid("fd00::/129".into())));
        assert_eq!(parse_routes("example.com/24"), Err(RouteError::Invalid("example.com/24".into())));
        assert_eq!(parse_routes("10.0.0.0/8 192.168.0.0/16"), Err(RouteError::Invalid("10.0.0.0/8 192.168.0.0/16".into())));
        assert_eq!(
            parse_routes("192.168.1.10/24"),
            Err(RouteError::HostBitsSet("192.168.1.10/24".into(), "192.168.1.0/24".into()))
        );
        assert_eq!(parse_routes("fd00::1/64"), Err(RouteError::HostBitsSet("fd00::1/64".into(), "fd00::/64".into())));
        assert_eq!(parse_routes("0.0.0.0/0"), Err(RouteError::ExitNodeRoute("0.0.0.0/0".into())));
        assert_eq!(parse_routes("::/0"), Err(RouteError::ExitNodeRoute("::/0".into())));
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

    fn mullvad(name: &str, country: &str, city: &str, priority: i64, online: bool) -> PeerStatus {
        let mut p = peer(name, &format!("{name}.mullvad.ts.net."), &[], online, true, false);
        p.location = Some(Location {
            country: country.to_owned(),
            city: city.to_owned(),
            city_code: city.to_uppercase(),
            priority,
        });
        p
    }

    #[test]
    fn location_parses_from_status_json_and_null_means_none() {
        let json = r#"{"ID": "n1", "HostName": "a", "DNSName": "", "OS": "linux",
            "Location": {"Country": "Sweden", "CountryCode": "SE", "City": "Gothenburg", "CityCode": "GOT", "Priority": 100}}"#;
        let p: PeerStatus = serde_json::from_str(json).unwrap();
        let location = p.location.unwrap();
        assert_eq!((location.country.as_str(), location.city.as_str(), location.priority), ("Sweden", "Gothenburg", 100));

        let json = r#"{"ID": "n2", "HostName": "b", "DNSName": "", "OS": "linux", "Location": null}"#;
        assert!(serde_json::from_str::<PeerStatus>(json).unwrap().location.is_none());
    }

    #[test]
    fn own_and_location_exit_nodes_split_on_location() {
        let mut status = Status::default();
        status.peer.insert("1".into(), peer("home", "home.ts.net.", &[], true, true, false));
        status.peer.insert("2".into(), mullvad("se-got-wg-001", "Sweden", "Gothenburg", 0, true));
        let own: Vec<&str> = status.own_exit_nodes().iter().map(|p| p.display_name()).collect();
        let located: Vec<&str> = status.location_exit_nodes().iter().map(|p| p.display_name()).collect();
        assert_eq!(own, vec!["home"]);
        assert_eq!(located, vec!["se-got-wg-001"]);
    }

    #[test]
    fn group_by_location_sorts_countries_and_cities_alphabetically() {
        let peers = [
            mullvad("us-nyc-wg-001", "USA", "New York", 0, true),
            mullvad("de-ber-wg-001", "Germany", "Berlin", 0, true),
            mullvad("us-chi-wg-001", "USA", "Chicago", 0, true),
            mullvad("us-nyc-wg-002", "USA", "New York", 0, true),
            mullvad("br-sao-wg-001", "Brazil", "Sao Paulo", 0, true),
        ];
        let refs: Vec<&PeerStatus> = peers.iter().collect();
        let groups = group_by_location(&refs, "");
        let countries: Vec<&str> = groups.iter().map(|g| g.country.as_str()).collect();
        assert_eq!(countries, vec!["Brazil", "Germany", "USA"]);
        let usa = &groups[2];
        let cities: Vec<&str> = usa.cities.iter().map(|c| c.city.as_str()).collect();
        assert_eq!(cities, vec!["Chicago", "New York"]);
        assert_eq!(usa.node_count(), 3);
        assert_eq!(usa.cities[1].nodes.len(), 2);
    }

    #[test]
    fn group_by_location_skips_peers_without_a_location() {
        let home = peer("home", "home.ts.net.", &[], true, true, false);
        let se = mullvad("se-got-wg-001", "Sweden", "Gothenburg", 0, true);
        let groups = group_by_location(&[&home, &se], "");
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].node_count(), 1);
    }

    #[test]
    fn best_node_per_city_prefers_highest_priority_then_online() {
        let peers = [
            mullvad("us-nyc-wg-001", "USA", "New York", 10, true),
            mullvad("us-nyc-wg-002", "USA", "New York", 50, false),
            mullvad("us-nyc-wg-003", "USA", "New York", 50, true),
        ];
        let refs: Vec<&PeerStatus> = peers.iter().collect();
        let groups = group_by_location(&refs, "");
        let names: Vec<&str> = groups[0].cities[0].nodes.iter().map(|p| p.display_name()).collect();
        assert_eq!(names, vec!["us-nyc-wg-003", "us-nyc-wg-002", "us-nyc-wg-001"]);
        assert_eq!(groups[0].cities[0].best().display_name(), "us-nyc-wg-003");
    }

    #[test]
    fn group_by_location_filters_by_country_city_or_host() {
        let peers = [
            mullvad("us-nyc-wg-001", "USA", "New York", 0, true),
            mullvad("de-ber-wg-001", "Germany", "Berlin", 0, true),
            mullvad("de-fra-wg-001", "Germany", "Frankfurt", 0, true),
        ];
        let refs: Vec<&PeerStatus> = peers.iter().collect();
        let count = |query: &str| group_by_location(&refs, query).iter().map(|g| g.node_count()).sum::<usize>();
        assert_eq!(count("germ"), 2);
        assert_eq!(count(" BERLIN "), 1);
        assert_eq!(count("us-nyc"), 1);
        assert_eq!(count("tokyo"), 0);
        assert_eq!(count(""), 3);
    }

    #[test]
    fn peer_connection_is_direct_relayed_idle_or_unknown() {
        let json = r#"{"ID": "n1", "HostName": "a", "DNSName": "", "OS": "linux", "Online": true, "Active": true,
            "CurAddr": "198.51.100.23:1093", "Relay": "sao", "PeerRelay": ""}"#;
        let mut p: PeerStatus = serde_json::from_str(json).unwrap();
        assert_eq!(p.connection(), Some(PeerConnection::Direct("198.51.100.23:1093")));

        p.cur_addr.clear();
        assert_eq!(p.connection(), Some(PeerConnection::Derp("sao")));

        p.peer_relay = "100.64.0.7:41641:3".to_owned();
        assert_eq!(p.connection(), Some(PeerConnection::PeerRelay("100.64.0.7:41641:3")));

        p.peer_relay.clear();
        p.active = false;
        assert_eq!(p.connection(), Some(PeerConnection::Idle));

        p.online = false;
        assert_eq!(p.connection(), None);
    }

    #[test]
    fn peer_connection_fields_tolerate_missing_and_null() {
        let json = r#"{"ID": "n1", "HostName": "a", "DNSName": "", "OS": "linux", "Online": true, "CurAddr": null}"#;
        let p: PeerStatus = serde_json::from_str(json).unwrap();
        assert_eq!(p.connection(), Some(PeerConnection::Idle));
    }

    #[test]
    fn netcheck_json_parses_after_a_warning_line() {
        let out = "# Warning: this JSON format is not yet considered a stable interface\n{
            \"UDP\": true, \"IPv4\": true, \"IPv6\": false, \"MappingVariesByDestIP\": false,
            \"UPnP\": true, \"PMP\": false, \"PCP\": null, \"PreferredDERP\": 11,
            \"RegionLatency\": {\"1\": 172409857, \"11\": 80980855, \"2\": 206714209},
            \"GlobalV4\": \"203.0.113.7:45792\", \"GlobalV6\": \"\", \"CaptivePortal\": false}";
        let mut report = parse_netcheck(out).unwrap();
        assert!(report.udp && report.ipv4 && !report.ipv6);
        assert_eq!(report.global_v4, "203.0.113.7:45792");
        assert_eq!(report.mapping_varies_by_dest_ip, Some(false));
        assert_eq!(report.pcp, None);
        assert_eq!(report.captive_portal, Some(false));
        assert_eq!(report.port_mapping_protocols(), vec!["UPnP"]);
        assert!(report.raw.starts_with("# Warning"));

        report.region_names = parse_derp_region_names(
            r#"{"Regions": {"1": {"RegionName": "New York City"}, "11": {"RegionName": "São Paulo"}}}"#,
        );
        let names: Vec<String> = report.derp_latencies().into_iter().map(|l| l.name).collect();
        assert_eq!(names, vec!["São Paulo", "New York City", "#2"]);
        let nearest = report.nearest_derp().unwrap();
        assert_eq!(nearest.name, "São Paulo");
        assert!((nearest.millis - 80.98).abs() < 0.01);
    }

    #[test]
    fn netcheck_without_json_is_an_error() {
        assert!(parse_netcheck("netcheck: no UDP").is_err());
        assert!(parse_derp_region_names("not json").is_empty());
    }

    #[test]
    fn dns_status_parses_routes_and_a_disconnected_daemon() {
        let json = r#"{
            "TailscaleDNS": true,
            "CurrentTailnet": {"MagicDNSEnabled": true, "MagicDNSSuffix": "tail0000.ts.net", "SelfDNSName": "workstation.tail0000.ts.net."},
            "Resolvers": [{"Addr": "1.1.1.1"}, {"Addr": "https://dns.example/dns-query", "BootstrapResolution": ["9.9.9.9"]}],
            "SplitDNSRoutes": {"ts.net.": [{"Addr": "100.100.100.100"}], "corp.example": [{"Addr": "192.168.1.53"}]},
            "SearchDomains": ["tail0000.ts.net"],
            "SystemDNSError": "not supported on this platform"
        }"#;
        let status: DnsStatus = serde_json::from_str(json).unwrap();
        assert!(status.tailscale_dns);
        let tailnet = status.current_tailnet.unwrap();
        assert!(tailnet.magic_dns_enabled);
        assert_eq!(tailnet.magic_dns_suffix, "tail0000.ts.net");
        assert_eq!(status.resolvers.len(), 2);
        let domains: Vec<&String> = status.split_dns_routes.keys().collect();
        assert_eq!(domains, vec!["corp.example", "ts.net."]);
        assert_eq!(status.search_domains, vec!["tail0000.ts.net"]);

        let disconnected: DnsStatus = serde_json::from_str(r#"{"TailscaleDNS": false, "Resolvers": null}"#).unwrap();
        assert!(disconnected.current_tailnet.is_none() && disconnected.resolvers.is_empty());
    }

    #[test]
    fn resolv_conf_owner_is_read_from_its_header_comments() {
        assert_eq!(resolv_conf_owner("# resolv.conf(5) file generated by tailscale\nnameserver 100.100.100.100\n"), ResolvConfOwner::Tailscale);
        assert_eq!(
            resolv_conf_owner("# This is /run/systemd/resolve/stub-resolv.conf managed by man:systemd-resolved(8).\nnameserver 127.0.0.53\n"),
            ResolvConfOwner::SystemdResolved
        );
        assert_eq!(resolv_conf_owner("# Generated by NetworkManager\nnameserver 192.168.0.1\n"), ResolvConfOwner::NetworkManager);
        assert_eq!(resolv_conf_owner("nameserver 1.1.1.1\nsearch tailscale.example\n"), ResolvConfOwner::Other);
    }

    #[test]
    fn dns_query_parses_answers_and_failures() {
        let ok = r#"{"Name": "workstation.tail0000.ts.net", "QueryType": "A", "Resolvers": [{"Addr": "100.100.100.100"}],
            "ResponseCode": "RCodeSuccess",
            "Answers": [{"Name": "workstation.tail0000.ts.net.", "TTL": 5, "Class": "ClassINET", "Type": "TypeA", "Body": "100.64.0.1"}]}"#;
        let result: DnsQueryResult = serde_json::from_str(ok).unwrap();
        assert!(result.succeeded());
        assert_eq!(result.answers[0].record_type(), "A");
        assert_eq!(result.answers[0].body, "100.64.0.1");
        assert_eq!(result.resolvers[0].addr, "100.100.100.100");

        let missing: DnsQueryResult =
            serde_json::from_str(r#"{"Name": "nope.example", "QueryType": "A", "ResponseCode": "RCodeNameError"}"#).unwrap();
        assert!(!missing.succeeded());
        assert_eq!(missing.response_code(), "NameError");
        assert!(missing.answers.is_empty());
    }

    #[test]
    fn dns_query_names_must_not_look_like_flags() {
        assert!(is_valid_dns_query_name("example.com"));
        assert!(is_valid_dns_query_name("  host.tailnet.ts.net "));
        assert!(!is_valid_dns_query_name(""));
        assert!(!is_valid_dns_query_name("--json"));
        assert!(!is_valid_dns_query_name("two words"));
    }
}
