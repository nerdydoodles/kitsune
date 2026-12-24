use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rust_i18n::t;

use crate::taildrop::{self, Pick};
use crate::tailscale::{
    self, Availability, DnsQueryResult, DnsStatus, DriveShare, FileReceiver, Interactive, IpnWatcher, LockStatus, LogLine,
    NetcheckReport, NetfilterMode, PeerStatus, PolicySetting, Prefs, Refresh, ServeEntry, ServeProtocol, ServeRequest, Service,
    Status, SwitchProfile,
};
use crate::theme::{self, Palette, Theme};
use crate::widgets::logo;
use crate::network::{self, Network, RuleAction};
use crate::{autostart, notify, official_tray, tray};

const STORAGE_THEME_KEY: &str = "theme";
const STORAGE_MINIMIZE_TO_TRAY_KEY: &str = "minimize_to_tray_on_close";
const STORAGE_LOCALE_KEY: &str = "locale";
const STORAGE_LAST_EXIT_NODE_KEY: &str = "last_exit_node";
const STORAGE_RECENT_LOCATION_EXIT_NODES_KEY: &str = "recent_location_exit_nodes";
const RECENT_LOCATION_EXIT_NODES_CAP: usize = 5;
const STORAGE_SHOW_OFFLINE_KEY: &str = "show_offline_peers";
const STORAGE_RECEIVE_FILES_KEY: &str = "taildrop_receive_files";
const STORAGE_RECEIVE_FOLDER_KEY: &str = "taildrop_receive_folder";
const STORAGE_OFFICIAL_TRAY_DISMISSED_KEY: &str = "official_tray_notice_dismissed";
const STORAGE_PINNED_PEERS_KEY: &str = "pinned_peers";
const TRAY_MAX_DEVICES: usize = 10;
pub const ADMIN_CONSOLE_URL: &str = "https://login.tailscale.com/admin/machines";
const STORAGE_CONFIRM_DISCONNECT_KEY: &str = "confirm_disconnect";
const STORAGE_DISCONNECT_ON_QUIT_KEY: &str = "disconnect_on_quit";
const FILE_RECEIVER_RETRY: Duration = Duration::from_secs(30);
const TERMINAL_LOG_CAP: usize = 300;
const NOTIFY_QUIET_AFTER_ACTION: Duration = Duration::from_secs(5);

pub const SUPPORTED_LOCALES: [(&str, &str); 2] = [("en", "English"), ("pt-BR", "Português")];

fn push_recent(recent: &mut Vec<String>, name: &str, cap: usize) {
    recent.retain(|n| n != name);
    recent.insert(0, name.to_owned());
    recent.truncate(cap);
}

fn detect_locale() -> String {
    let env_locale = std::env::var("LC_ALL").or_else(|_| std::env::var("LANG")).unwrap_or_default();
    locale_for_env_value(&env_locale)
}

fn locale_for_env_value(env_locale: &str) -> String {
    if env_locale.to_lowercase().starts_with("pt") {
        "pt-BR".to_owned()
    } else {
        "en".to_owned()
    }
}

// ! eframe always shows the window after first paint regardless of the
// initial visibility setting; this counts down a few frames before hiding it
// again so `--start-minimized` actually starts hidden.
const START_MINIMIZED_HIDE_AFTER_FRAMES: u8 = 3;

fn friendly_action_label(label: &str) -> String {
    match label {
        "up" => t!("errors.couldnt_connect"),
        "down" => t!("errors.couldnt_disconnect"),
        "logout" => t!("errors.couldnt_log_out"),
        "switch" => t!("errors.couldnt_switch_accounts"),
        "remove-account" => t!("errors.couldnt_remove_account"),
        "add-account" => t!("errors.couldnt_add_account"),
        "reauth" => t!("errors.couldnt_reauthenticate"),
        "exit-node" | "exit-node-off" => t!("errors.couldnt_set_exit_node"),
        "pref" => t!("errors.couldnt_update_preference"),
        "operator" => t!("errors.couldnt_grant_permission"),
        "start-daemon" => t!("errors.couldnt_start_daemon"),
        "update" => t!("errors.couldnt_update_tailscale"),
        "ip-forwarding" => t!("errors.couldnt_enable_ip_forwarding"),
        "ping" => t!("errors.ping_failed"),
        "netcheck" => t!("errors.netcheck_failed"),
        "dns-status" => t!("errors.couldnt_read_dns"),
        "dns-query" => t!("errors.dns_lookup_failed"),
        "lock-status" => t!("errors.couldnt_read_lock_status"),
        "services" => t!("errors.couldnt_list_services"),
        "syspolicy" => t!("errors.couldnt_read_policies"),
        "send-files" => t!("errors.couldnt_send_files"),
        "bugreport" => t!("errors.couldnt_create_bug_report"),
        "hostname" => t!("errors.couldnt_rename_device"),
        "nickname" => t!("errors.couldnt_rename_account"),
        "serve" | "funnel" => t!("errors.couldnt_share_port"),
        "serve-off" => t!("errors.couldnt_stop_sharing_port"),
        "drive-share" => t!("errors.couldnt_share_folder"),
        "drive-unshare" => t!("errors.couldnt_unshare_folder"),
        _ => t!("errors.something_went_wrong"),
    }
    .into_owned()
}

fn success_message(label: &str) -> String {
    match label {
        "up" => t!("success.connected"),
        "down" => t!("success.disconnected"),
        "logout" => t!("success.logged_out"),
        "switch" => t!("success.switched_account"),
        "remove-account" => t!("success.account_removed"),
        "add-account" => t!("success.account_added"),
        "reauth" => t!("success.reauthenticated"),
        "exit-node" => t!("success.exit_node_set"),
        "exit-node-off" => t!("success.exit_node_off"),
        "operator" => t!("success.permission_granted"),
        "start-daemon" => t!("success.daemon_started"),
        "update" => t!("success.tailscale_updated"),
        "ip-forwarding" => t!("success.ip_forwarding_enabled"),
        "send-files" => t!("success.files_sent"),
        "bugreport" => t!("success.bug_report_copied"),
        "hostname" => t!("success.device_renamed"),
        "nickname" => t!("success.account_renamed"),
        "serve" => t!("success.port_shared"),
        "funnel" => t!("success.port_shared_public"),
        "serve-off" => t!("success.port_sharing_stopped"),
        "drive-share" => t!("success.folder_shared"),
        "drive-unshare" => t!("success.folder_unshared"),
        _ => t!("success.done"),
    }
    .into_owned()
}

fn pref_success_message(flag: &str, value: bool) -> String {
    let name = match flag {
        "accept-dns" => t!("preferences.accept_dns_title"),
        "accept-routes" => t!("preferences.accept_routes_title"),
        "shields-up" => t!("preferences.shields_up_title"),
        "ssh" => t!("preferences.ssh_title"),
        "webclient" => t!("preferences.webclient_title"),
        "exit-node-allow-lan-access" => t!("exit_node.allow_lan_title"),
        "stateful-filtering" => t!("preferences.stateful_filtering_title"),
        "snat-subnet-routes" => t!("preferences.snat_subnet_routes_title"),
        "sync" => t!("preferences.sync_title"),
        "advertise-exit-node" => t!("preferences.advertise_exit_node_title"),
        "report-posture" => t!("preferences.report_posture_title"),
        "auto-update" => t!("preferences.auto_update_title"),
        _ => return t!("success.done").into_owned(),
    };
    if value {
        t!("success.pref_on", name = name).into_owned()
    } else {
        t!("success.pref_off", name = name).into_owned()
    }
}

pub fn netfilter_mode_label(flag_value: &str) -> String {
    match NetfilterMode::from_flag_value(flag_value) {
        Some(NetfilterMode::On) => t!("preferences.netfilter_on"),
        Some(NetfilterMode::NoDivert) => t!("preferences.netfilter_nodivert"),
        Some(NetfilterMode::Off) => t!("preferences.netfilter_off"),
        None => flag_value.into(),
    }
    .into_owned()
}

fn pref_value_success_message(flag: &str, value: &str) -> String {
    match (flag, value) {
        ("advertise-routes", "") => t!("success.routes_cleared"),
        ("advertise-routes", routes) => t!("success.routes_set", routes = routes.replace(',', ", ")),
        ("netfilter-mode", mode) => t!("success.netfilter_mode_set", mode = netfilter_mode_label(mode)),
        ("relay-server-port", "") => t!("success.relay_server_off"),
        ("relay-server-port", port) => t!("success.relay_server_port_set", port = port),
        _ => t!("success.done"),
    }
    .into_owned()
}

const SUCCESS_MESSAGE_DURATION: Duration = Duration::from_secs(4);

pub enum Action {
    RefreshStatus,
    RefreshPrefs,
    RefreshProfiles,
    Up,
    Down,
    Logout,
    SwitchProfile(String),
    RemoveProfile(String),
    SetExitNode(Option<String>),
    SetBoolPref(&'static str, bool),
    SetPref(&'static str, String),
    SetHostname(String),
    SetNickname(String),
    Ping(String),
    TryDirect(String),
    Netcheck,
    DnsStatus,
    DnsQuery(String),
    TailnetLockStatus,
    ListServices,
    ListSysPolicies,
    BugReport,
    GrantOperatorPermission,
    SuggestExitNode,
    StartDaemon,
    UpdateTailscale,
    EnableIpForwarding,
    SendFiles(String, Vec<PathBuf>),
    RefreshServe(String),
    Serve(ServeRequest),
    StopServe(ServeEntry),
    RefreshDrive,
    DriveShare(String, PathBuf),
    DriveUnshare(String),
}

pub enum PickPurpose {
    ReceiveFolder,
    SendTo(String),
    DriveFolder,
}

pub enum Event {
    Status(Box<Result<Status, String>>),
    Prefs(Result<Prefs, String>),
    Profiles(Result<Vec<SwitchProfile>, String>),
    ActionDone(&'static str, Result<(), String>),
    PrefDone(&'static str, bool, Result<(), String>),
    PrefValueDone(&'static str, String, Result<(), String>),
    TextOutput(&'static str, Result<String, String>),
    Netcheck(Box<Result<NetcheckReport, String>>),
    DnsStatus(Box<Result<DnsStatus, String>>),
    DnsQuery(Box<Result<DnsQueryResult, String>>),
    TailnetLock(Box<Result<Availability<LockStatus>, String>>),
    Services(Result<Availability<Vec<Service>>, String>),
    SysPolicies(Result<Availability<Vec<PolicySetting>>, String>),
    ExitNodeSuggestion(Option<String>),
    LoginDone(&'static str, Arc<Interactive>, Result<(), String>),
    FileReceived(String),
    Picked(PickPurpose, Option<Vec<PathBuf>>),
    Network(Option<Network>),
    OfficialTrayRunning,
    Serve(Result<Vec<ServeEntry>, String>),
    Drive(Result<Vec<DriveShare>, String>),
}

pub struct LoginSession {
    process: Arc<Interactive>,
    return_to: Option<String>,
    url_opened: bool,
}

fn spawn_worker(action_rx: Receiver<Action>, event_tx: Sender<Event>) {
    std::thread::spawn(move || {
        for action in action_rx {
            let event = match action {
                // ! A transfer can take minutes; holding the serial worker
                // that long would stall every status poll behind it, and
                // `file cp` can't race the `set`/`up` calls the worker
                // serializes, so it gets its own thread.
                Action::SendFiles(target, files) => {
                    let event_tx = event_tx.clone();
                    std::thread::spawn(move || {
                        let result = tailscale::send_files(&target, &files).map_err(|e| e.to_string());
                        let _ = event_tx.send(Event::ActionDone("send-files", result));
                    });
                    continue;
                }
                Action::RefreshStatus => {
                    Event::Status(Box::new(tailscale::get_status().map_err(|e| e.to_string())))
                }
                Action::RefreshPrefs => {
                    Event::Prefs(tailscale::get_prefs().map_err(|e| e.to_string()))
                }
                Action::RefreshProfiles => {
                    Event::Profiles(tailscale::list_profiles().map_err(|e| e.to_string()))
                }
                Action::Up => Event::ActionDone("up", tailscale::up().map_err(|e| e.to_string())),
                Action::Down => {
                    Event::ActionDone("down", tailscale::down().map_err(|e| e.to_string()))
                }
                Action::Logout => {
                    Event::ActionDone("logout", tailscale::logout().map_err(|e| e.to_string()))
                }
                Action::SwitchProfile(id) => Event::ActionDone(
                    "switch",
                    tailscale::switch_to(&id).map_err(|e| e.to_string()),
                ),
                Action::RemoveProfile(id) => Event::ActionDone(
                    "remove-account",
                    tailscale::remove_profile(&id).map_err(|e| e.to_string()),
                ),
                Action::SetExitNode(node) => Event::ActionDone(
                    if node.is_some() { "exit-node" } else { "exit-node-off" },
                    tailscale::set_exit_node(node.as_deref()).map_err(|e| e.to_string()),
                ),
                Action::SetBoolPref(flag, value) => Event::PrefDone(
                    flag,
                    value,
                    tailscale::set_bool_pref(flag, value).map_err(|e| e.to_string()),
                ),
                Action::SetPref(flag, value) => {
                    let result = tailscale::set_pref(flag, &value).map_err(|e| e.to_string());
                    Event::PrefValueDone(flag, value, result)
                }
                Action::SetHostname(name) => Event::ActionDone(
                    "hostname",
                    tailscale::set_hostname(&name).map_err(|e| e.to_string()),
                ),
                Action::SetNickname(nickname) => Event::ActionDone(
                    "nickname",
                    tailscale::set_nickname(&nickname).map_err(|e| e.to_string()),
                ),
                Action::Ping(host) => {
                    Event::TextOutput("ping", tailscale::ping(&host).map_err(|e| e.to_string()))
                }
                Action::TryDirect(host) => {
                    Event::TextOutput("ping", tailscale::try_direct(&host).map_err(|e| e.to_string()))
                }
                Action::Netcheck => Event::Netcheck(Box::new(tailscale::netcheck().map_err(|e| e.to_string()))),
                Action::DnsStatus => Event::DnsStatus(Box::new(tailscale::dns_status().map_err(|e| e.to_string()))),
                Action::DnsQuery(name) => {
                    Event::DnsQuery(Box::new(tailscale::dns_query(&name).map_err(|e| e.to_string())))
                }
                Action::TailnetLockStatus => {
                    Event::TailnetLock(Box::new(tailscale::lock_status().map_err(|e| e.to_string())))
                }
                Action::ListServices => Event::Services(tailscale::list_services().map_err(|e| e.to_string())),
                Action::ListSysPolicies => Event::SysPolicies(tailscale::list_policies().map_err(|e| e.to_string())),
                Action::BugReport => Event::TextOutput(
                    "bugreport",
                    tailscale::bugreport().map_err(|e| e.to_string()),
                ),
                Action::GrantOperatorPermission => Event::ActionDone(
                    "operator",
                    tailscale::grant_operator_permission().map_err(|e| e.to_string()),
                ),
                Action::SuggestExitNode => {
                    Event::ExitNodeSuggestion(tailscale::suggest_exit_node().ok().flatten())
                }
                Action::StartDaemon => {
                    Event::ActionDone("start-daemon", tailscale::start_daemon().map_err(|e| e.to_string()))
                }
                Action::UpdateTailscale => {
                    Event::ActionDone("update", tailscale::update().map_err(|e| e.to_string()))
                }
                Action::EnableIpForwarding => Event::ActionDone(
                    "ip-forwarding",
                    tailscale::enable_ip_forwarding().map_err(|e| e.to_string()),
                ),
                Action::RefreshServe(self_dns) => {
                    Event::Serve(tailscale::serve_status(&self_dns).map_err(|e| e.to_string()))
                }
                Action::Serve(request) => Event::ActionDone(
                    if request.funnel { "funnel" } else { "serve" },
                    tailscale::serve(&request).map_err(|e| e.to_string()),
                ),
                Action::StopServe(entry) => {
                    Event::ActionDone("serve-off", tailscale::stop_serve(&entry).map_err(|e| e.to_string()))
                }
                Action::RefreshDrive => Event::Drive(tailscale::drive_list().map_err(|e| e.to_string())),
                Action::DriveShare(name, path) => Event::ActionDone(
                    "drive-share",
                    tailscale::drive_share(&name, &path).map_err(|e| e.to_string()),
                ),
                Action::DriveUnshare(name) => {
                    Event::ActionDone("drive-unshare", tailscale::drive_unshare(&name).map_err(|e| e.to_string()))
                }
            };
            if event_tx.send(event).is_err() {
                break;
            }
        }
    });
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum Tab {
    Status,
    Peers,
    ExitNode,
    Sharing,
    Preferences,
    Accounts,
    Tailnet,
    Tools,
    Settings,
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum ToolRun {
    None,
    Ping,
    Netcheck,
    DnsQuery,
    BugReport,
}

pub struct KitsuneApp {
    action_tx: Sender<Action>,
    event_tx: Sender<Event>,
    event_rx: Receiver<Event>,

    pub tab: Tab,
    pub theme: Theme,
    pub palette: Palette,
    pub logo_texture: egui::TextureHandle,
    pub status: Option<Status>,
    pub status_error: Option<String>,
    pub prefs: Option<Prefs>,
    pub profiles: Vec<SwitchProfile>,
    status_identity: Option<(String, String, String)>,
    pub login: Option<LoginSession>,
    operator_prompt_dismissed: HashSet<String>,
    pub operator_grant_failed: bool,

    pub busy: bool,
    pub connecting: bool,
    connection_target: Option<(bool, Instant)>,
    pub last_message: Option<(String, bool, Tab)>,
    last_message_at: Instant,
    last_poll: Instant,

    pub ping_target: String,
    pub ping_output: String,
    pub netcheck: Option<NetcheckReport>,
    pub netcheck_show_raw: bool,
    pub netcheck_show_all_derp: bool,
    pub dns_status: Option<DnsStatus>,
    pub dns_loading: bool,
    pub dns_query_name: String,
    pub dns_answer: Option<DnsQueryResult>,
    pub lock_status: Option<Result<Availability<LockStatus>, String>>,
    pub services: Option<Result<Availability<Vec<Service>>, String>>,
    pub policies: Option<Result<Availability<Vec<PolicySetting>>, String>>,
    tailnet_pending: u8,
    shown_tab: Option<Tab>,
    pub bug_report_id: Option<String>,
    clipboard: Option<String>,
    pub tool_run: ToolRun,

    pub confirm_switch: Option<SwitchProfile>,
    pub confirm_remove: Option<SwitchProfile>,
    pub confirm_disconnect: bool,
    pub confirm_disconnect_open: bool,
    pub hostname_draft: Option<String>,
    pub routes_draft: Option<String>,
    pub relay_port_draft: Option<String>,
    pub nickname_draft: Option<String>,
    pub use_custom_server: bool,
    pub custom_server: String,

    pub copied_ip: Option<(String, Instant)>,
    pub peer_filter: String,
    pub show_offline_peers: bool,
    pub expanded_peer: Option<String>,
    pinned_peers: HashSet<String>,

    pub receive_files: bool,
    pub receive_folder: PathBuf,
    pub receive_folder_draft: String,
    file_receiver: Option<FileReceiver>,
    file_receiver_retry_at: Option<Instant>,
    ipn_watcher: Option<IpnWatcher>,
    watch: WatchSupervisor,
    egui_ctx: egui::Context,
    pub picking: bool,
    pub picker_unavailable: bool,

    log_rx: Receiver<LogLine>,
    pub terminal_open: bool,
    pub terminal_log: VecDeque<LogLine>,

    pub start_on_boot: bool,
    pub minimize_to_tray_on_close: bool,
    pub disconnect_on_quit: bool,
    pub tray_available: bool,
    tray_handle: Option<ksni::blocking::Handle<tray::AppTray>>,
    tray_restore_rx: Receiver<()>,
    tray_command_rx: Receiver<tray::TrayCommand>,
    tray_synced: Option<tray::TrayState>,
    pub last_exit_node: Option<String>,
    pub recent_location_exit_nodes: Vec<String>,
    pub exit_node_filter: String,
    pub exit_node_suggestion: Option<String>,
    force_quit: bool,
    pending_hide_frames: u8,
    window_focused: bool,
    notify_quiet_until: Instant,
    key_expiry_warned: HashSet<String>,

    pub network_rules: network::Rules,
    pub network: Option<Network>,
    pub network_unavailable: bool,
    network_applied: Option<Network>,
    pub official_tray_running: bool,
    pub official_tray_notice_dismissed: bool,

    pub serve: Option<Result<Vec<ServeEntry>, String>>,
    pub serve_loading: bool,
    pub serve_protocol: ServeProtocol,
    pub serve_local_port: String,
    pub serve_port: String,
    pub serve_funnel: bool,
    pub confirm_stop_serve: Option<ServeEntry>,
    pub drive: Option<Result<Vec<DriveShare>, String>>,
    pub drive_loading: bool,
    pub drive_name: String,
    pub drive_path: String,
    pub confirm_unshare: Option<DriveShare>,
}

const POLL_INTERVAL: Duration = Duration::from_secs(2);
const WATCHED_POLL_INTERVAL: Duration = Duration::from_secs(20);
const WATCH_DEBOUNCE: Duration = Duration::from_millis(300);
const WATCH_RETRY: Duration = Duration::from_secs(60);
const WATCH_RETRY_MAX: Duration = Duration::from_secs(10 * 60);
const NO_WATCH_ENV: &str = "KITSUNE_NO_WATCH";

fn send_refresh(action_tx: &Sender<Action>, refresh: Refresh) {
    let _ = action_tx.send(Action::RefreshStatus);
    if refresh == Refresh::All {
        let _ = action_tx.send(Action::RefreshPrefs);
        let _ = action_tx.send(Action::RefreshProfiles);
    }
}

#[derive(Debug, PartialEq)]
enum Debounced {
    Send(Refresh),
    FlushIn(Duration),
    Wait,
}

// ! A burst of IPN notifications (a reconnect sends State, Prefs, peers,
// health... within milliseconds) collapses into one refresh right away plus
// at most one trailing refresh `WATCH_DEBOUNCE` later. The trailing flush
// runs on its own timer, not in `tick`: frames can be a second or more apart
// while the window is idle or hidden.
#[derive(Default)]
struct RefreshDebounce {
    last_sent: Option<Instant>,
    pending: Option<Refresh>,
    flush_scheduled: bool,
}

impl RefreshDebounce {
    fn request(&mut self, refresh: Refresh, now: Instant) -> Debounced {
        self.pending = self.pending.max(Some(refresh));
        match self.last_sent.map(|at| now.duration_since(at)) {
            Some(elapsed) if elapsed < WATCH_DEBOUNCE => {
                if self.flush_scheduled {
                    Debounced::Wait
                } else {
                    self.flush_scheduled = true;
                    Debounced::FlushIn(WATCH_DEBOUNCE - elapsed)
                }
            }
            _ => match self.flush(now) {
                Some(due) => Debounced::Send(due),
                None => Debounced::Wait,
            },
        }
    }

    fn flush(&mut self, now: Instant) -> Option<Refresh> {
        self.flush_scheduled = false;
        let due = self.pending.take()?;
        self.last_sent = Some(now);
        Some(due)
    }
}

#[derive(Debug, PartialEq)]
enum WatchPhase {
    Disabled,
    Waiting { retry_at: Instant },
    Running { connected: bool },
}

// ! The IPN watcher only ever slows the poll down while it's actually
// delivering notifications; until then, and whenever it dies (tailscaled
// restarting, or a CLI without `debug watch-ipn`), polling is back at
// `POLL_INTERVAL` and the watcher is retried. A watcher that never got as
// far as its first notification backs off further each time.
struct WatchSupervisor {
    phase: WatchPhase,
    retry_delay: Duration,
}

impl WatchSupervisor {
    fn new(enabled: bool, now: Instant) -> Self {
        let phase = if enabled { WatchPhase::Waiting { retry_at: now } } else { WatchPhase::Disabled };
        Self { phase, retry_delay: WATCH_RETRY }
    }

    fn poll_interval(&self, urgent: bool) -> Duration {
        if !urgent && self.phase == (WatchPhase::Running { connected: true }) {
            WATCHED_POLL_INTERVAL
        } else {
            POLL_INTERVAL
        }
    }

    fn due_to_spawn(&self, now: Instant) -> bool {
        matches!(self.phase, WatchPhase::Waiting { retry_at } if now >= retry_at)
    }

    fn spawned(&mut self) {
        self.phase = WatchPhase::Running { connected: false };
    }

    fn connected(&mut self) {
        if let WatchPhase::Running { connected } = &mut self.phase {
            *connected = true;
            self.retry_delay = WATCH_RETRY;
        }
    }

    fn stopped(&mut self, now: Instant) {
        if self.phase == WatchPhase::Disabled {
            return;
        }
        let was_connected = self.phase == (WatchPhase::Running { connected: true });
        self.phase = WatchPhase::Waiting { retry_at: now + self.retry_delay };
        if !was_connected {
            self.retry_delay = (self.retry_delay * 2).min(WATCH_RETRY_MAX);
        }
    }
}
const CONNECTION_SETTLE_TIMEOUT: Duration = Duration::from_secs(15);

impl KitsuneApp {
    pub fn new(cc: &eframe::CreationContext<'_>, start_minimized: bool) -> Self {
        theme::install_fonts(&cc.egui_ctx);

        let locale = cc
            .storage
            .and_then(|s| s.get_string(STORAGE_LOCALE_KEY))
            .unwrap_or_else(detect_locale);
        rust_i18n::set_locale(&locale);

        let theme = cc
            .storage
            .and_then(|s| s.get_string(STORAGE_THEME_KEY))
            .map(|s| Theme::from_label(&s))
            .unwrap_or(Theme::Dark);
        let palette = Palette::of(theme);
        theme::apply(&cc.egui_ctx, theme, &palette);

        let logo_size = 32u32;
        let logo_rgba = logo::rgba(logo_size, theme::ACCENT_RGB, logo::Pattern::Signature);
        let logo_image =
            egui::ColorImage::from_rgba_unmultiplied([logo_size as usize, logo_size as usize], &logo_rgba);
        let logo_texture =
            cc.egui_ctx.load_texture("kitsune-logo", logo_image, egui::TextureOptions::LINEAR);

        let (action_tx, action_rx) = std::sync::mpsc::channel();
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        spawn_worker(action_rx, event_tx.clone());

        let (log_tx, log_rx) = std::sync::mpsc::channel();
        tailscale::set_log_sender(log_tx);

        let (tray_handle, tray_restore_rx, tray_command_rx) = tray::spawn(cc.egui_ctx.clone());
        let tray_available = tray_handle.is_some();
        let minimize_to_tray_on_close = tray_available
            && cc
                .storage
                .and_then(|s| s.get_string(STORAGE_MINIMIZE_TO_TRAY_KEY))
                .is_some_and(|s| s == "true");

        for category in notify::Category::ALL {
            if let Some(value) = cc.storage.and_then(|s| s.get_string(category.storage_key())) {
                notify::set_enabled(category, value == "true");
            }
        }
        let receive_folder = cc
            .storage
            .and_then(|s| s.get_string(STORAGE_RECEIVE_FOLDER_KEY))
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(taildrop::default_download_dir);

        let app = Self {
            action_tx,
            event_tx,
            event_rx,
            tab: Tab::Status,
            theme,
            palette,
            logo_texture,
            status: None,
            status_error: None,
            prefs: None,
            profiles: Vec::new(),
            status_identity: None,
            login: None,
            operator_prompt_dismissed: HashSet::new(),
            operator_grant_failed: false,
            busy: false,
            connecting: false,
            connection_target: None,
            last_message: None,
            last_message_at: Instant::now(),
            last_poll: Instant::now() - POLL_INTERVAL,
            ping_target: String::new(),
            ping_output: String::new(),
            netcheck: None,
            netcheck_show_raw: false,
            netcheck_show_all_derp: false,
            dns_status: None,
            dns_loading: false,
            dns_query_name: String::new(),
            dns_answer: None,
            lock_status: None,
            services: None,
            policies: None,
            tailnet_pending: 0,
            shown_tab: None,
            bug_report_id: None,
            clipboard: None,
            tool_run: ToolRun::None,
            confirm_switch: None,
            confirm_remove: None,
            confirm_disconnect: cc.storage.and_then(|s| s.get_string(STORAGE_CONFIRM_DISCONNECT_KEY)).is_some_and(|v| v == "true"),
            confirm_disconnect_open: false,
            hostname_draft: None,
            routes_draft: None,
            relay_port_draft: None,
            nickname_draft: None,
            use_custom_server: false,
            custom_server: String::new(),
            copied_ip: None,
            peer_filter: String::new(),
            show_offline_peers: cc.storage.and_then(|s| s.get_string(STORAGE_SHOW_OFFLINE_KEY)).is_none_or(|v| v == "true"),
            expanded_peer: None,
            pinned_peers: cc
                .storage
                .and_then(|s| s.get_string(STORAGE_PINNED_PEERS_KEY))
                .map(|v| v.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect())
                .unwrap_or_default(),
            receive_files: cc.storage.and_then(|s| s.get_string(STORAGE_RECEIVE_FILES_KEY)).is_none_or(|v| v == "true"),
            receive_folder_draft: receive_folder.display().to_string(),
            receive_folder,
            file_receiver: None,
            file_receiver_retry_at: None,
            ipn_watcher: None,
            watch: WatchSupervisor::new(std::env::var_os(NO_WATCH_ENV).is_none_or(|v| v != "1"), Instant::now()),
            egui_ctx: cc.egui_ctx.clone(),
            picking: false,
            picker_unavailable: false,
            log_rx,
            terminal_open: false,
            terminal_log: VecDeque::new(),
            start_on_boot: autostart::is_enabled(),
            minimize_to_tray_on_close,
            disconnect_on_quit: cc.storage.and_then(|s| s.get_string(STORAGE_DISCONNECT_ON_QUIT_KEY)).is_some_and(|v| v == "true"),
            tray_available,
            tray_handle,
            tray_restore_rx,
            tray_command_rx,
            tray_synced: None,
            last_exit_node: cc.storage.and_then(|s| s.get_string(STORAGE_LAST_EXIT_NODE_KEY)).filter(|s| !s.is_empty()),
            recent_location_exit_nodes: cc
                .storage
                .and_then(|s| s.get_string(STORAGE_RECENT_LOCATION_EXIT_NODES_KEY))
                .map(|v| v.lines().filter(|l| !l.is_empty()).take(RECENT_LOCATION_EXIT_NODES_CAP).map(str::to_owned).collect())
                .unwrap_or_default(),
            exit_node_filter: String::new(),
            exit_node_suggestion: None,
            force_quit: false,
            pending_hide_frames: if start_minimized { START_MINIMIZED_HIDE_AFTER_FRAMES } else { 0 },
            window_focused: false,
            notify_quiet_until: Instant::now(),
            key_expiry_warned: HashSet::new(),
            network_rules: network::Rules::load(cc.storage),
            network: None,
            network_unavailable: false,
            network_applied: None,
            official_tray_running: false,
            official_tray_notice_dismissed: cc
                .storage
                .and_then(|s| s.get_string(STORAGE_OFFICIAL_TRAY_DISMISSED_KEY))
                .is_some_and(|v| v == "true"),
            serve: None,
            serve_loading: false,
            serve_protocol: ServeProtocol::Https,
            serve_local_port: String::new(),
            serve_port: String::new(),
            serve_funnel: false,
            confirm_stop_serve: None,
            drive: None,
            drive_loading: false,
            drive_name: String::new(),
            drive_path: String::new(),
            confirm_unshare: None,
        };
        let event_tx = app.event_tx.clone();
        network::spawn_watcher(move |network| {
            let _ = event_tx.send(Event::Network(network));
        });
        if !app.official_tray_notice_dismissed {
            let event_tx = app.event_tx.clone();
            official_tray::spawn_detector(move || {
                let _ = event_tx.send(Event::OfficialTrayRunning);
            });
        }
        app.send(Action::RefreshStatus);
        app.send(Action::RefreshPrefs);
        app.send(Action::RefreshProfiles);
        app
    }

    fn send(&self, action: Action) {
        let _ = self.action_tx.send(action);
    }

    pub fn dispatch(&mut self, action: Action) {
        if matches!(action, Action::SwitchProfile(_) | Action::Logout | Action::Down) {
            self.abandon_login();
        }
        self.busy = true;
        self.last_message = None;
        self.quiet_notifications();
        self.send(action);
    }

    pub fn dispatch_connection(&mut self, action: Action) {
        self.connecting = true;
        self.connection_target = Some((matches!(action, Action::Up), Instant::now()));
        self.dispatch(action);
    }

    // ! `tailscale up`/`down` return before the next status poll reports the
    // new state, so drawing the switch straight from `status` made it snap back
    // to the old position and only flip later. It holds the requested position
    // until a status read confirms it (or the request fails or times out).
    pub fn connection_switch_on(&self) -> bool {
        match self.connection_target {
            Some((target, _)) => target,
            None => self.status.as_ref().is_some_and(|s| s.is_running()),
        }
    }

    fn settle_connection(&mut self) {
        self.connecting = false;
        self.connection_target = None;
    }

    pub fn connect(&mut self) {
        if self.status.as_ref().is_some_and(|s| s.needs_login()) {
            self.start_login("up", &["up"], None);
            self.tab = Tab::Status;
        } else {
            self.dispatch_connection(Action::Up);
        }
    }

    pub fn disconnect(&mut self) {
        if self.confirm_disconnect {
            self.confirm_disconnect_open = true;
        } else {
            self.dispatch_connection(Action::Down);
        }
    }

    pub fn reauthenticate(&mut self) {
        let login_server = self.prefs.as_ref().and_then(|p| p.login_server_arg());
        let mut args = vec!["up", "--force-reauth"];
        args.extend(login_server.as_deref());
        self.start_login("reauth", &args, None);
        self.tab = Tab::Status;
    }

    pub fn custom_server_input(&self) -> Option<&str> {
        self.use_custom_server.then(|| self.custom_server.trim())
    }

    pub fn add_account(&mut self) {
        let return_to = self.profiles.iter().find(|p| p.selected).map(|p| p.id.clone());
        let login_server = self.custom_server_input().map(|url| format!("--login-server={url}"));
        let mut args = vec!["login"];
        args.extend(login_server.as_deref());
        self.start_login("add-account", &args, return_to);
        self.tab = Tab::Status;
    }

    pub fn cancel_login(&mut self) {
        if let Some(return_to) = self.login.as_ref().and_then(|l| l.return_to.clone()) {
            self.dispatch(Action::SwitchProfile(return_to));
        } else {
            self.abandon_login();
            self.refresh_all();
        }
    }

    fn abandon_login(&mut self) {
        if let Some(login) = self.login.take() {
            login.process.cancel();
        }
    }

    fn start_login(&mut self, label: &'static str, args: &[&str], return_to: Option<String>) {
        self.abandon_login();
        self.quiet_notifications();
        self.last_message = None;
        match Interactive::spawn(args) {
            Ok(process) => {
                let process = Arc::new(process);
                let event_tx = self.event_tx.clone();
                let waiting = process.clone();
                std::thread::spawn(move || {
                    let result = waiting.wait().map_err(|e| e.to_string());
                    let _ = event_tx.send(Event::LoginDone(label, waiting, result));
                });
                self.login = Some(LoginSession { process, return_to, url_opened: false });
                self.send(Action::RefreshStatus);
            }
            Err(e) => {
                self.show_message(format!("{}: {e}", friendly_action_label(label)), true);
            }
        }
    }

    fn open_login_url_once(&mut self) {
        let Some(login) = &mut self.login else { return };
        if login.url_opened {
            return;
        }
        if let Some(status) = self.status.as_ref().filter(|s| s.needs_login() && !s.auth_url.is_empty()) {
            let _ = open::that(&status.auth_url);
            login.url_opened = true;
        }
    }

    pub fn dispatch_ping(&mut self, host: String) {
        self.tool_run = ToolRun::Ping;
        self.dispatch(Action::Ping(host));
    }

    pub fn dispatch_try_direct(&mut self, host: String) {
        self.tool_run = ToolRun::Ping;
        self.dispatch(Action::TryDirect(host));
    }

    pub fn dispatch_netcheck(&mut self) {
        self.tool_run = ToolRun::Netcheck;
        self.dispatch(Action::Netcheck);
    }

    pub fn dispatch_dns_query(&mut self) {
        self.tool_run = ToolRun::DnsQuery;
        self.dispatch(Action::DnsQuery(self.dns_query_name.trim().to_owned()));
    }

    pub fn refresh_dns(&mut self) {
        if !self.dns_loading {
            self.dns_loading = true;
            self.send(Action::DnsStatus);
        }
    }

    pub fn tailnet_loading(&self) -> bool {
        self.tailnet_pending > 0
    }

    pub fn refresh_tailnet(&mut self) {
        if self.tailnet_loading() {
            return;
        }
        self.tailnet_pending = 3;
        self.send(Action::TailnetLockStatus);
        self.send(Action::ListServices);
        self.send(Action::ListSysPolicies);
    }

    fn tailnet_result<T>(&mut self, label: &str, result: Result<T, String>) -> Result<T, String> {
        self.tailnet_pending = self.tailnet_pending.saturating_sub(1);
        result.map_err(|e| format!("{}: {e}", friendly_action_label(label)))
    }

    fn finish_tool(&mut self, label: &str, error: Option<String>) {
        self.busy = false;
        self.tool_run = ToolRun::None;
        if let Some(e) = error {
            self.show_message(format!("{}: {e}", friendly_action_label(label)), true);
        }
    }

    pub fn pick_receive_folder(&mut self) {
        self.start_pick(PickPurpose::ReceiveFolder, Pick::Folder(self.receive_folder.clone()));
    }

    pub fn pick_files_to_send(&mut self, target: String) {
        self.start_pick(PickPurpose::SendTo(target), Pick::Files);
    }

    fn start_pick(&mut self, purpose: PickPurpose, kind: Pick) {
        self.picking = true;
        let event_tx = self.event_tx.clone();
        std::thread::spawn(move || {
            let _ = event_tx.send(Event::Picked(purpose, taildrop::pick(&kind)));
        });
    }

    pub fn pick_drive_folder(&mut self) {
        let start = Some(self.drive_path.trim()).filter(|p| !p.is_empty()).map(PathBuf::from);
        self.start_pick(PickPurpose::DriveFolder, Pick::Folder(start.unwrap_or_else(taildrop::home_dir)));
    }

    pub fn refresh_sharing(&mut self) {
        self.refresh_serve();
        self.refresh_drive();
    }

    // ! TCP entries' addresses need this device's MagicDNS name, so the
    // serve config waits for the first status read; `tick` retries it.
    fn refresh_serve(&mut self) {
        if let Some(status) = self.status.as_ref().filter(|_| !self.serve_loading) {
            self.serve_loading = true;
            self.send(Action::RefreshServe(status.self_.magic_dns_name().to_owned()));
        }
    }

    fn refresh_drive(&mut self) {
        if !self.drive_loading {
            self.drive_loading = true;
            self.send(Action::RefreshDrive);
        }
    }

    pub fn serve_request(&self) -> Option<ServeRequest> {
        let local_port = tailscale::parse_port(&self.serve_local_port)?;
        let serve_port = if self.serve_port.trim().is_empty() {
            self.serve_protocol.default_serve_port().unwrap_or(local_port)
        } else {
            tailscale::parse_port(&self.serve_port)?
        };
        let funnel = self.serve_funnel && self.serve_protocol.supports_funnel();
        Some(ServeRequest { protocol: self.serve_protocol, local_port, serve_port, funnel })
    }

    pub fn drive_share_request(&self) -> Option<(String, PathBuf)> {
        let name = tailscale::normalize_share_name(&self.drive_name)?;
        let path = self.drive_path.trim();
        path.starts_with('/').then(|| (name, PathBuf::from(path)))
    }

    pub fn send_files(&mut self, target: String, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        self.last_message = None;
        self.send(Action::SendFiles(target, files));
    }

    pub fn set_receive_folder(&mut self, folder: PathBuf) {
        self.receive_folder_draft = folder.display().to_string();
        if folder != self.receive_folder {
            self.receive_folder = folder;
            self.file_receiver_retry_at = None;
        }
    }

    // ! Supervises `tailscale file get`: it only runs while connected and
    // enabled, restarts when the folder changes, and is retried with a
    // backoff if it exits on its own (e.g. no operator permission yet, or
    // tailscaled restarting) rather than respawned every frame.
    fn sync_file_receiver(&mut self) {
        if self.file_receiver.as_ref().is_some_and(FileReceiver::has_exited) {
            self.file_receiver = None;
            self.file_receiver_retry_at = Some(Instant::now() + FILE_RECEIVER_RETRY);
        }
        let wanted = self.receive_files && self.status.as_ref().is_some_and(|s| s.is_running());
        if let Some(receiver) = &self.file_receiver {
            if !wanted || receiver.folder() != self.receive_folder {
                receiver.stop();
                self.file_receiver = None;
            }
        }
        if !wanted || self.file_receiver.is_some() || self.file_receiver_retry_at.is_some_and(|at| Instant::now() < at) {
            return;
        }
        let event_tx = self.event_tx.clone();
        match FileReceiver::spawn(&self.receive_folder, move |name| {
            let _ = event_tx.send(Event::FileReceived(name));
        }) {
            Ok(receiver) => {
                self.file_receiver = Some(receiver);
                self.file_receiver_retry_at = None;
            }
            Err(_) => self.file_receiver_retry_at = Some(Instant::now() + FILE_RECEIVER_RETRY),
        }
    }

    fn sync_ipn_watcher(&mut self) {
        let now = Instant::now();
        if let Some(watcher) = &self.ipn_watcher {
            if watcher.has_exited() {
                watcher.stop();
                self.ipn_watcher = None;
                self.watch.stopped(now);
            } else if watcher.is_connected() {
                self.watch.connected();
            }
        }
        if !self.watch.due_to_spawn(now) {
            return;
        }
        let action_tx = self.action_tx.clone();
        let ctx = self.egui_ctx.clone();
        let debounce = Arc::new(Mutex::new(RefreshDebounce::default()));
        match IpnWatcher::spawn(move |refresh| {
            let decision = debounce.lock().unwrap().request(refresh, Instant::now());
            match decision {
                Debounced::Send(due) => {
                    send_refresh(&action_tx, due);
                    ctx.request_repaint();
                }
                Debounced::FlushIn(delay) => {
                    let (debounce, action_tx, ctx) = (debounce.clone(), action_tx.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        std::thread::sleep(delay);
                        let due = debounce.lock().unwrap().flush(Instant::now());
                        if let Some(due) = due {
                            send_refresh(&action_tx, due);
                            ctx.request_repaint();
                        }
                    });
                }
                Debounced::Wait => {}
            }
        }) {
            Ok(watcher) => {
                self.ipn_watcher = Some(watcher);
                self.watch.spawned();
            }
            Err(_) => self.watch.stopped(now),
        }
    }

    pub fn dispatch_bug_report(&mut self) {
        self.tool_run = ToolRun::BugReport;
        self.dispatch(Action::BugReport);
    }

    pub fn set_bool_pref(&mut self, flag: &'static str, value: bool) {
        if let Some(prefs) = &mut self.prefs {
            match flag {
                "accept-dns" => prefs.accept_dns = value,
                "accept-routes" => prefs.accept_routes = value,
                "shields-up" => prefs.shields_up = value,
                "ssh" => prefs.run_ssh = value,
                "webclient" => prefs.run_webclient = value,
                "exit-node-allow-lan-access" => prefs.exit_node_allow_lan_access = value,
                "advertise-exit-node" => prefs.advertise_exit_node = value,
                "stateful-filtering" => prefs.stateful_filtering = value,
                "report-posture" => prefs.report_posture = value,
                "auto-update" => prefs.auto_update = value,
                _ => {}
            }
        }
        self.dispatch(Action::SetBoolPref(flag, value));
    }

    pub fn set_advertise_routes(&mut self, routes: Vec<String>) {
        self.routes_draft = None;
        let value = routes.join(",");
        if let Some(prefs) = &mut self.prefs {
            prefs.advertise_routes = routes;
        }
        self.dispatch(Action::SetPref("advertise-routes", value));
    }

    pub fn set_netfilter_mode(&mut self, mode: NetfilterMode) {
        if let Some(prefs) = &mut self.prefs {
            prefs.netfilter_mode = mode;
        }
        self.dispatch(Action::SetPref("netfilter-mode", mode.flag_value().to_owned()));
    }

    pub fn set_relay_server_port(&mut self, port: String) {
        self.relay_port_draft = None;
        if let Some(prefs) = &mut self.prefs {
            prefs.relay_server_port = port.clone();
        }
        self.dispatch(Action::SetPref("relay-server-port", port));
    }

    fn quiet_notifications(&mut self) {
        self.notify_quiet_until = Instant::now() + NOTIFY_QUIET_AFTER_ACTION;
    }

    fn notify_status_changes(&mut self, next: &Status) {
        let Some(prev) = &self.status else { return };
        let user_initiated =
            self.busy || self.connecting || self.login.is_some() || Instant::now() < self.notify_quiet_until;
        let changes =
            notify::status_changes(prev, next, user_initiated, tailscale::unix_now(), &mut self.key_expiry_warned);
        if self.window_focused {
            return;
        }
        for n in changes {
            notify::send(n.category, &n.title, &n.body);
        }
    }

    fn report(&mut self, label: &str, result: Result<(), String>) {
        match result {
            Ok(()) => self.show_message(success_message(label), false),
            Err(e) => self.show_message(format!("{}: {e}", friendly_action_label(label)), true),
        }
    }

    pub fn notify_success(&mut self, message: String) {
        self.show_message(message, false);
    }

    fn show_message(&mut self, message: String, is_error: bool) {
        self.last_message = Some((message, is_error, self.tab));
        self.last_message_at = Instant::now();
    }

    pub fn daemon_unreachable(&self) -> bool {
        self.status_error.as_deref().is_some_and(tailscale::is_daemon_unreachable)
    }

    pub fn needs_operator_fix(&self) -> bool {
        match &self.last_message {
            Some((msg, true, _)) => tailscale::is_operator_permission_error(msg),
            _ => false,
        }
    }

    // ! `OperatorUser` is a per-profile pref: every newly added account starts
    // without it, and every `tailscale set`/`up`/`down` then fails with
    // "Access denied" until it's granted again.
    pub fn operator_prompt_user(&self) -> Option<String> {
        let user = tailscale::current_user().filter(|u| u != "root")?;
        let prefs = self.prefs.as_ref()?;
        let status = self.status.as_ref()?;
        let account_known = !status.needs_login() && !status.self_.id.is_empty();
        let dismissed = self.operator_prompt_dismissed.contains(&status.self_.id);
        (account_known && !dismissed && self.login.is_none() && prefs.operator_user != user).then_some(user)
    }

    pub fn dismiss_operator_prompt(&mut self) {
        if let Some(status) = &self.status {
            self.operator_prompt_dismissed.insert(status.self_.id.clone());
        }
    }

    pub fn set_start_on_boot(&mut self, enabled: bool) {
        match autostart::set_enabled(enabled) {
            Ok(()) => self.start_on_boot = enabled,
            Err(e) => {
                self.show_message(t!("errors.couldnt_update_startup_setting", error = e.to_string()).into_owned(), true);
            }
        }
    }

    pub fn set_minimize_to_tray(&mut self, enabled: bool) {
        self.minimize_to_tray_on_close = enabled;
    }

    pub fn set_network_rules_enabled(&mut self, enabled: bool) {
        self.network_rules.enabled = enabled;
        if enabled {
            self.network_applied = None;
        }
    }

    pub fn dismiss_official_tray_notice(&mut self) {
        self.official_tray_notice_dismissed = true;
    }

    fn apply_network_rules(&mut self) {
        let Some(current) = self.network.clone().filter(|n| *n != Network::Offline) else { return };
        if self.status.is_none() {
            return;
        }
        let actions = network::decide(self.network_applied.as_ref(), &current, &self.network_rules);
        self.network_applied = Some(current.clone());
        let mut applied = false;
        for action in actions {
            applied |= self.run_rule_action(action);
        }
        if applied && !self.window_focused {
            let body = match (&current, self.network_rules.is_trusted(&current)) {
                (Network::Wifi(ssid), true) => t!("notifications.network_rule_trusted_body", name = ssid),
                (Network::Wifi(ssid), false) => t!("notifications.network_rule_untrusted_body", name = ssid),
                _ => t!("notifications.network_rule_wired_body"),
            };
            notify::send(notify::Category::NetworkRule, &t!("notifications.network_rule_title"), &body);
        }
    }

    // ! Each step is skipped when tailscale is already in the wanted state, so
    // a rule firing doesn't flash a banner (or run a `tailscale` command) for
    // a no-op, and an interactive login is never started on its own.
    fn run_rule_action(&mut self, action: RuleAction) -> bool {
        let Some(status) = &self.status else { return false };
        let running = status.is_running();
        match action {
            RuleAction::Connect => {
                if running || self.connecting || status.needs_login() {
                    return false;
                }
                self.connect();
            }
            RuleAction::Disconnect => {
                if !running || self.connecting {
                    return false;
                }
                self.dispatch_connection(Action::Down);
            }
            RuleAction::SetExitNode(target) => {
                let auto = self.prefs.as_ref().is_some_and(|p| p.uses_auto_exit_node());
                let active = status.active_exit_node().map(|p| p.display_name());
                let already = match target.as_deref() {
                    None => active.is_none() && !auto,
                    Some(tailscale::AUTO_EXIT_NODE) => auto,
                    Some(name) => !auto && active == Some(name),
                };
                if already {
                    return false;
                }
                self.dispatch(Action::SetExitNode(target));
            }
        }
        true
    }

    pub fn is_pinned(&self, peer_id: &str) -> bool {
        self.pinned_peers.contains(peer_id)
    }

    pub fn toggle_pin(&mut self, peer_id: &str) {
        if !self.pinned_peers.remove(peer_id) {
            self.pinned_peers.insert(peer_id.to_owned());
        }
    }

    pub fn pinned_first<'a>(&self, peers: Vec<&'a PeerStatus>) -> Vec<&'a PeerStatus> {
        tailscale::pinned_first(peers, &self.pinned_peers)
    }

    pub fn toggle_theme(&mut self, ctx: &egui::Context) {
        self.theme = self.theme.toggled();
        self.palette = Palette::of(self.theme);
        theme::apply(ctx, self.theme, &self.palette);
    }

    pub fn refresh_all(&self) {
        self.send(Action::RefreshStatus);
        self.send(Action::RefreshPrefs);
        self.send(Action::RefreshProfiles);
    }

    fn sync_tray(&mut self) {
        let status = self.status.as_ref();
        let phase = match status {
            _ if self.connecting => tray::Phase::Connecting,
            Some(s) if s.is_running() => tray::Phase::Connected,
            Some(s) if s.needs_login() => tray::Phase::NeedsLogin,
            Some(_) => tray::Phase::Disconnected,
            None if self.status_error.is_some() => tray::Phase::Unavailable,
            None => tray::Phase::Loading,
        };
        let state = tray::TrayState {
            phase,
            busy: self.connecting || self.busy,
            operator_needed: self.operator_prompt_user().is_some() || self.needs_operator_fix(),
            this_device: status
                .filter(|s| !s.self_.primary_ip().is_empty())
                .map(|s| (s.self_.display_name().to_owned(), s.self_.primary_ip().to_owned())),
            exit_node: status.and_then(|s| s.active_exit_node()).map(|p| p.display_name().to_owned()),
            auto_exit_node: self.prefs.as_ref().is_some_and(|p| p.uses_auto_exit_node()),
            last_exit_node: self.last_exit_node.clone(),
            has_exit_nodes: status.is_some_and(|s| !s.exit_node_candidates().is_empty()),
            own_exit_nodes: status
                .map(|s| self.pinned_first(s.own_exit_nodes()).iter().map(|p| p.display_name().to_owned()).collect())
                .unwrap_or_default(),
            recent_location_exit_nodes: status
                .map(|s| {
                    let available = s.location_exit_nodes();
                    self.recent_location_exit_nodes
                        .iter()
                        .filter(|name| available.iter().any(|p| p.display_name() == name.as_str()))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default(),
            devices: status
                .map(|s| {
                    s.peers_sorted()
                        .into_iter()
                        .filter(|p| self.is_pinned(&p.id) && !p.is_location_based())
                        .take(TRAY_MAX_DEVICES)
                        .map(|p| tray::TrayDevice {
                            name: p.display_name().to_owned(),
                            ip: p.primary_ip().to_owned(),
                            dns_name: p.magic_dns_name().to_owned(),
                            file_target: p.can_receive_files().then(|| p.file_target().to_owned()),
                            online: p.online,
                        })
                        .collect()
                })
                .unwrap_or_default(),
            prefs: self.prefs.as_ref().map(|p| tray::TrayPrefs {
                accept_dns: p.accept_dns,
                accept_routes: p.accept_routes,
                shields_up: p.shields_up,
                ssh: p.run_ssh,
                advertise_exit_node: p.advertise_exit_node,
                allow_lan: p.exit_node_allow_lan_access,
            }),
            admin_console: status.is_some_and(|s| !s.self_.id.is_empty())
                && !self.prefs.as_ref().is_some_and(|p| p.uses_custom_control_server()),
            accounts: self
                .profiles
                .iter()
                .map(|p| tray::TrayAccount { id: p.id.clone(), label: p.display_name().to_owned(), selected: p.selected })
                .collect(),
        };
        if self.tray_synced.as_ref() == Some(&state) {
            return;
        }
        if let Some(handle) = &self.tray_handle {
            let new_state = state.clone();
            handle.update(|tray| tray.state = new_state);
        }
        self.tray_synced = Some(state);
    }

    pub fn tick(&mut self) {
        while let Ok(event) = self.event_rx.try_recv() {
            match event {
                Event::Status(result) => match *result {
                    Ok(status) => {
                        let identity = (
                            status.self_.id.clone(),
                            status.current_tailnet.as_ref().map(|t| t.name.clone()).unwrap_or_default(),
                            status.backend_state.clone(),
                        );
                        if self.status_identity.as_ref() != Some(&identity) {
                            if self.status_identity.as_ref().is_some_and(|old| old.0 != identity.0) {
                                self.ping_output.clear();
                                self.netcheck = None;
                                self.dns_status = None;
                                self.dns_answer = None;
                                if self.tab == Tab::Tools {
                                    self.refresh_dns();
                                }
                                self.lock_status = None;
                                self.services = None;
                                self.policies = None;
                                if self.tab == Tab::Tailnet {
                                    self.refresh_tailnet();
                                }
                                self.serve = None;
                                self.drive = None;
                            }
                            self.status_identity = Some(identity);
                            self.send(Action::RefreshPrefs);
                            self.send(Action::RefreshProfiles);
                            self.exit_node_suggestion = None;
                            if !status.exit_node_candidates().is_empty() {
                                self.send(Action::SuggestExitNode);
                            }
                        }
                        if self.connection_target.is_some_and(|(target, _)| target == status.is_running()) {
                            self.settle_connection();
                        }
                        if let Some(active) = status.active_exit_node() {
                            self.last_exit_node = Some(active.display_name().to_owned());
                            if active.is_location_based() {
                                push_recent(&mut self.recent_location_exit_nodes, active.display_name(), RECENT_LOCATION_EXIT_NODES_CAP);
                            }
                        }
                        self.notify_status_changes(&status);
                        self.status = Some(status);
                        self.status_error = None;
                    }
                    Err(e) => {
                        if tailscale::is_daemon_unreachable(&e) || e == tailscale::TimedOut.to_string() {
                            self.status = None;
                            self.status_identity = None;
                        }
                        self.status_error = Some(e);
                    }
                },
                Event::Prefs(result) => {
                    if let Ok(prefs) = result {
                        self.prefs = Some(prefs);
                    }
                }
                Event::Profiles(result) => {
                    if let Ok(profiles) = result {
                        self.profiles = profiles;
                    }
                }
                Event::ActionDone(label, result) => {
                    self.busy = false;
                    self.quiet_notifications();
                    if label != "send-files" {
                        self.busy = false;
                    }
                    if (label == "up" || label == "down") && result.is_err() {
                        self.settle_connection();
                    }
                    if label == "operator" {
                        self.operator_grant_failed = result.is_err();
                    }
                    if matches!(label, "serve" | "funnel" | "serve-off" | "drive-share" | "drive-unshare") {
                        if result.is_ok() {
                            match label {
                                "serve" | "funnel" => {
                                    self.serve_local_port.clear();
                                    self.serve_port.clear();
                                }
                                "drive-share" => {
                                    self.drive_name.clear();
                                    self.drive_path.clear();
                                }
                                _ => {}
                            }
                        }
                        self.refresh_sharing();
                    }
                    self.report(label, result);
                    self.refresh_all();
                }
                Event::PrefDone(flag, value, result) => {
                    self.busy = false;
                    self.quiet_notifications();
                    match result {
                        Ok(()) => self.show_message(pref_success_message(flag, value), false),
                        Err(e) => self.show_message(format!("{}: {e}", friendly_action_label("pref")), true),
                    }
                    self.refresh_all();
                }
                Event::PrefValueDone(flag, value, result) => {
                    self.busy = false;
                    self.quiet_notifications();
                    match result {
                        Ok(()) => self.show_message(pref_value_success_message(flag, &value), false),
                        Err(e) => self.show_message(format!("{}: {e}", friendly_action_label("pref")), true),
                    }
                    self.refresh_all();
                }
                Event::LoginDone(label, process, result) => {
                    if self.login.as_ref().is_some_and(|l| Arc::ptr_eq(&l.process, &process)) {
                        self.login = None;
                        self.quiet_notifications();
                        self.report(label, result);
                        self.refresh_all();
                    }
                }
                Event::ExitNodeSuggestion(suggestion) => self.exit_node_suggestion = suggestion,
                Event::Network(network) => {
                    self.network_unavailable = network.is_none();
                    self.network = network;
                }
                Event::OfficialTrayRunning => {
                    self.official_tray_running = true;
                    if !self.official_tray_notice_dismissed {
                        self.show_message(t!("official_tray.banner").into_owned(), false);
                    }
                }
                Event::FileReceived(name) => {
                    notify::file_received(&name, &self.receive_folder.display().to_string());
                    self.show_message(t!("success.file_received", name = name).into_owned(), false);
                }
                Event::Picked(purpose, picked) => {
                    self.picking = false;
                    match (purpose, picked) {
                        (_, None) => {
                            self.picker_unavailable = true;
                            self.show_message(t!("errors.no_file_picker").into_owned(), true);
                        }
                        (PickPurpose::ReceiveFolder, Some(paths)) => {
                            if let Some(folder) = paths.into_iter().next() {
                                self.set_receive_folder(folder);
                            }
                        }
                        (PickPurpose::SendTo(target), Some(paths)) => self.send_files(target, paths),
                        (PickPurpose::DriveFolder, Some(paths)) => {
                            if let Some(folder) = paths.into_iter().next() {
                                let suggested = folder.file_name().and_then(|n| tailscale::normalize_share_name(&n.to_string_lossy()));
                                if let Some(name) = suggested.filter(|_| self.drive_name.trim().is_empty()) {
                                    self.drive_name = name;
                                }
                                self.drive_path = folder.display().to_string();
                            }
                        }
                    }
                }
                Event::TextOutput(label, result) => {
                    self.busy = false;
                    self.tool_run = ToolRun::None;
                    match result {
                        Ok(text) => match label {
                            "ping" => self.ping_output = text,
                            "bugreport" => {
                                self.clipboard = Some(text.clone());
                                self.bug_report_id = Some(text);
                                self.show_message(success_message(label), false);
                            }
                            _ => {}
                        },
                        Err(e) => {
                            self.last_message =
                                Some((format!("{}: {e}", friendly_action_label(label)), true, self.tab))
                        }
                    }
                }
                Event::Netcheck(result) => match *result {
                    Ok(report) => {
                        self.netcheck = Some(report);
                        self.finish_tool("netcheck", None);
                    }
                    Err(e) => self.finish_tool("netcheck", Some(e)),
                },
                Event::DnsQuery(result) => match *result {
                    Ok(answer) => {
                        self.dns_answer = Some(answer);
                        self.finish_tool("dns-query", None);
                    }
                    Err(e) => self.finish_tool("dns-query", Some(e)),
                },
                Event::TailnetLock(result) => self.lock_status = Some(self.tailnet_result("lock-status", *result)),
                Event::Services(result) => self.services = Some(self.tailnet_result("services", result)),
                Event::SysPolicies(result) => self.policies = Some(self.tailnet_result("syspolicy", result)),
                Event::Serve(result) => {
                    self.serve_loading = false;
                    self.serve = Some(result);
                }
                Event::Drive(result) => {
                    self.drive_loading = false;
                    self.drive = Some(result);
                }
                Event::DnsStatus(result) => {
                    self.dns_loading = false;
                    match *result {
                        Ok(status) => self.dns_status = Some(status),
                        Err(e) => self.show_message(format!("{}: {e}", friendly_action_label("dns-status")), true),
                    }
                }
            }
        }

        while let Ok(line) = self.log_rx.try_recv() {
            self.terminal_log.push_back(line);
            if self.terminal_log.len() > TERMINAL_LOG_CAP {
                self.terminal_log.pop_front();
            }
        }

        if matches!(self.last_message, Some((_, false, _)))
            && self.last_message_at.elapsed() >= SUCCESS_MESSAGE_DURATION
        {
            self.last_message = None;
        }

        if self.connection_target.is_some_and(|(_, at)| at.elapsed() >= CONNECTION_SETTLE_TIMEOUT) {
            self.settle_connection();
        }

        if self.shown_tab != Some(self.tab) {
            self.shown_tab = Some(self.tab);
            if self.tab == Tab::Tools {
                self.refresh_dns();
            }
            if self.tab == Tab::Tailnet {
                self.refresh_tailnet();
            }
            if self.tab == Tab::Sharing {
                self.refresh_sharing();
            }
        } else if self.tab == Tab::Sharing {
            if self.serve.is_none() {
                self.refresh_serve();
            }
            if self.drive.is_none() {
                self.refresh_drive();
            }
        }

        self.sync_ipn_watcher();
        let urgent = self.connecting || self.login.is_some();
        if self.last_poll.elapsed() >= self.watch.poll_interval(urgent) {
            self.last_poll = Instant::now();
            self.send(Action::RefreshStatus);
            if self.tab == Tab::Accounts {
                self.send(Action::RefreshProfiles);
            }
        }

        self.open_login_url_once();
        self.apply_network_rules();
        self.sync_file_receiver();
        self.sync_tray();
    }
}

impl eframe::App for KitsuneApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.window_focused = ctx.input(|i| i.viewport().focused.unwrap_or(false));
        self.tick();
        if let Some(text) = self.clipboard.take() {
            ctx.copy_text(text);
        }

        if self.pending_hide_frames > 0 {
            self.pending_hide_frames -= 1;
            if self.pending_hide_frames == 0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }

        while self.tray_restore_rx.try_recv().is_ok() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }

        while let Ok(cmd) = self.tray_command_rx.try_recv() {
            match cmd {
                tray::TrayCommand::ToggleConnection => {
                    if !self.connecting {
                        if self.status.as_ref().is_some_and(|s| s.is_running()) {
                            self.disconnect();
                            if self.confirm_disconnect_open {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                            }
                        } else {
                            let needs_login = self.status.as_ref().is_some_and(|s| s.needs_login());
                            self.connect();
                            if needs_login {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                            }
                        }
                    }
                }
                tray::TrayCommand::SetExitNode(name) => {
                    if !self.busy {
                        self.dispatch(Action::SetExitNode(name));
                    }
                }
                tray::TrayCommand::SwitchProfile(id) => {
                    if !self.busy {
                        self.dispatch(Action::SwitchProfile(id));
                    }
                }
                tray::TrayCommand::SetPref(flag, value) => {
                    if !self.busy {
                        self.set_bool_pref(flag, value);
                    }
                }
                tray::TrayCommand::Copy(text) => {
                    ctx.copy_text(text.clone());
                    notify::copied(&text);
                }
                tray::TrayCommand::SendFile(target) => {
                    if !self.picking {
                        self.pick_files_to_send(target);
                    }
                }
                tray::TrayCommand::OpenAdminConsole => {
                    let _ = open::that(ADMIN_CONSOLE_URL);
                }
                tray::TrayCommand::Show(destination) => {
                    match destination {
                        tray::Destination::Main => {}
                        tray::Destination::ExitNodes => self.tab = Tab::ExitNode,
                        tray::Destination::Peers => self.tab = Tab::Peers,
                        tray::Destination::Operator => self.tab = Tab::Status,
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                tray::TrayCommand::Quit => {
                    self.force_quit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        if self.minimize_to_tray_on_close && !self.force_quit && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        ctx.request_repaint_after(Duration::from_millis(300));
        crate::ui::draw(self, ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.abandon_login();
        if let Some(receiver) = self.file_receiver.take() {
            receiver.stop();
        }
        if let Some(watcher) = self.ipn_watcher.take() {
            watcher.stop();
        }
        // ! Runs on the UI thread, not the worker: the worker may be stuck
        // behind a slow call, and the process is about to end. Minimizing to
        // the tray cancels the close, so this only fires on a real quit.
        if self.disconnect_on_quit && self.status.as_ref().is_some_and(|s| s.is_running()) {
            let _ = tailscale::down_before_quit();
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(STORAGE_THEME_KEY, self.theme.label().to_owned());
        storage.set_string(STORAGE_MINIMIZE_TO_TRAY_KEY, self.minimize_to_tray_on_close.to_string());
        storage.set_string(STORAGE_LOCALE_KEY, rust_i18n::locale().to_string());
        storage.set_string(STORAGE_SHOW_OFFLINE_KEY, self.show_offline_peers.to_string());
        storage.set_string(STORAGE_RECEIVE_FILES_KEY, self.receive_files.to_string());
        storage.set_string(STORAGE_RECEIVE_FOLDER_KEY, self.receive_folder.display().to_string());
        storage.set_string(STORAGE_LAST_EXIT_NODE_KEY, self.last_exit_node.clone().unwrap_or_default());
        storage.set_string(STORAGE_RECENT_LOCATION_EXIT_NODES_KEY, self.recent_location_exit_nodes.join("\n"));
        for category in notify::Category::ALL {
            storage.set_string(category.storage_key(), notify::is_enabled(category).to_string());
        }
        self.network_rules.save(storage);
        storage.set_string(STORAGE_OFFICIAL_TRAY_DISMISSED_KEY, self.official_tray_notice_dismissed.to_string());
        storage.set_string(STORAGE_CONFIRM_DISCONNECT_KEY, self.confirm_disconnect.to_string());
        storage.set_string(STORAGE_DISCONNECT_ON_QUIT_KEY, self.disconnect_on_quit.to_string());
        let mut pinned: Vec<&str> = self.pinned_peers.iter().map(String::as_str).collect();
        pinned.sort_unstable();
        storage.set_string(STORAGE_PINNED_PEERS_KEY, pinned.join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounce_sends_the_first_refresh_at_once_and_coalesces_the_burst() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let mut debounce = RefreshDebounce::default();
        assert_eq!(debounce.request(Refresh::Status, start), Debounced::Send(Refresh::Status));
        assert_eq!(debounce.request(Refresh::Status, start + ms(50)), Debounced::FlushIn(WATCH_DEBOUNCE - ms(50)));
        assert_eq!(debounce.request(Refresh::All, start + ms(100)), Debounced::Wait);
        assert_eq!(debounce.request(Refresh::Status, start + ms(150)), Debounced::Wait);
        assert_eq!(debounce.flush(start + WATCH_DEBOUNCE), Some(Refresh::All));
        assert_eq!(
            debounce.request(Refresh::Status, start + WATCH_DEBOUNCE + ms(10)),
            Debounced::FlushIn(WATCH_DEBOUNCE - ms(10))
        );
    }

    #[test]
    fn debounce_sends_again_once_the_window_has_passed() {
        let start = Instant::now();
        let mut debounce = RefreshDebounce::default();
        assert_eq!(debounce.request(Refresh::Status, start), Debounced::Send(Refresh::Status));
        let later = start + WATCH_DEBOUNCE + Duration::from_millis(1);
        assert_eq!(debounce.request(Refresh::Status, later), Debounced::Send(Refresh::Status));
    }

    #[test]
    fn debounce_flush_with_nothing_pending_sends_nothing() {
        let start = Instant::now();
        let mut debounce = RefreshDebounce::default();
        assert_eq!(debounce.flush(start), None);
        assert_eq!(debounce.request(Refresh::Status, start), Debounced::Send(Refresh::Status));
    }

    #[test]
    fn supervisor_polls_fast_until_the_watcher_delivers() {
        let start = Instant::now();
        let mut watch = WatchSupervisor::new(true, start);
        assert!(watch.due_to_spawn(start));
        assert_eq!(watch.poll_interval(false), POLL_INTERVAL);
        watch.spawned();
        assert!(!watch.due_to_spawn(start));
        assert_eq!(watch.poll_interval(false), POLL_INTERVAL);
        watch.connected();
        assert_eq!(watch.poll_interval(false), WATCHED_POLL_INTERVAL);
        assert_eq!(watch.poll_interval(true), POLL_INTERVAL);
    }

    #[test]
    fn supervisor_falls_back_and_retries_after_the_watcher_dies() {
        let start = Instant::now();
        let mut watch = WatchSupervisor::new(true, start);
        watch.spawned();
        watch.connected();
        watch.stopped(start);
        assert_eq!(watch.poll_interval(false), POLL_INTERVAL);
        assert!(!watch.due_to_spawn(start + WATCH_RETRY - Duration::from_secs(1)));
        assert!(watch.due_to_spawn(start + WATCH_RETRY));
    }

    #[test]
    fn supervisor_backs_off_when_the_watcher_never_connects() {
        let mut now = Instant::now();
        let mut watch = WatchSupervisor::new(true, now);
        let mut delays = Vec::new();
        for _ in 0..6 {
            watch.spawned();
            watch.stopped(now);
            let WatchPhase::Waiting { retry_at } = watch.phase else { panic!("not waiting") };
            delays.push((retry_at - now).as_secs());
            now = retry_at;
        }
        assert_eq!(delays, [60, 120, 240, 480, 600, 600]);
        watch.spawned();
        watch.connected();
        watch.stopped(now);
        assert!(watch.due_to_spawn(now + WATCH_RETRY));
    }

    #[test]
    fn supervisor_disabled_never_spawns_and_keeps_polling() {
        let start = Instant::now();
        let mut watch = WatchSupervisor::new(false, start);
        assert!(!watch.due_to_spawn(start + WATCH_RETRY_MAX));
        watch.stopped(start);
        assert_eq!(watch.phase, WatchPhase::Disabled);
        assert_eq!(watch.poll_interval(false), POLL_INTERVAL);
    }

    #[test]
    fn locale_for_env_value_matches_any_pt_variant() {
        assert_eq!(locale_for_env_value("pt_BR.UTF-8"), "pt-BR");
        assert_eq!(locale_for_env_value("pt_PT"), "pt-BR");
        assert_eq!(locale_for_env_value("PT_BR"), "pt-BR");
    }

    #[test]
    fn locale_for_env_value_falls_back_to_english() {
        assert_eq!(locale_for_env_value("en_US.UTF-8"), "en");
        assert_eq!(locale_for_env_value("de_DE.UTF-8"), "en");
        assert_eq!(locale_for_env_value(""), "en");
    }

    #[test]
    fn push_recent_moves_to_front_dedupes_and_caps() {
        let mut recent = Vec::new();
        for name in ["a", "b", "c"] {
            push_recent(&mut recent, name, 3);
        }
        assert_eq!(recent, vec!["c", "b", "a"]);

        push_recent(&mut recent, "a", 3);
        assert_eq!(recent, vec!["a", "c", "b"]);

        push_recent(&mut recent, "a", 3);
        assert_eq!(recent, vec!["a", "c", "b"]);

        push_recent(&mut recent, "d", 3);
        assert_eq!(recent, vec!["d", "a", "c"]);
    }

    #[test]
    fn friendly_action_label_has_a_fallback_for_unknown_labels() {
        assert_eq!(friendly_action_label("not-a-real-action"), friendly_action_label("also-not-real"));
    }
}
