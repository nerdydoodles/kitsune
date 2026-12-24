use std::sync::mpsc::{Receiver, Sender};

use ksni::menu::{CheckmarkItem, MenuItem, StandardItem, SubMenu};
use ksni::blocking::TrayMethods;
use rust_i18n::t;

use crate::theme;
use crate::tailscale::AUTO_EXIT_NODE;
use crate::widgets::logo;

pub enum TrayCommand {
    ToggleConnection,
    SetExitNode(Option<String>),
    SwitchProfile(String),
    SetPref(&'static str, bool),
    Copy(String),
    SendFile(String),
    Show(Destination),
    OpenAdminConsole,
    Quit,
}

pub enum Destination {
    Main,
    ExitNodes,
    Peers,
    Operator,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Phase {
    #[default]
    Loading,
    Unavailable,
    NeedsLogin,
    Disconnected,
    Connecting,
    Connected,
}

#[derive(Clone, Default, PartialEq)]
pub struct TrayAccount {
    pub id: String,
    pub label: String,
    pub selected: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct TrayDevice {
    pub name: String,
    pub ip: String,
    pub dns_name: String,
    pub file_target: Option<String>,
    pub online: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct TrayPrefs {
    pub accept_dns: bool,
    pub accept_routes: bool,
    pub shields_up: bool,
    pub ssh: bool,
    pub advertise_exit_node: bool,
    pub allow_lan: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct TrayState {
    pub phase: Phase,
    pub busy: bool,
    pub operator_needed: bool,
    pub this_device: Option<(String, String)>,
    pub exit_node: Option<String>,
    pub auto_exit_node: bool,
    pub last_exit_node: Option<String>,
    pub has_exit_nodes: bool,
    pub own_exit_nodes: Vec<String>,
    pub recent_location_exit_nodes: Vec<String>,
    pub devices: Vec<TrayDevice>,
    pub prefs: Option<TrayPrefs>,
    pub admin_console: bool,
    pub accounts: Vec<TrayAccount>,
}

impl TrayState {
    fn connected(&self) -> bool {
        self.phase == Phase::Connected
    }

    fn exit_node_active(&self) -> bool {
        self.exit_node.is_some() || self.auto_exit_node
    }
}

pub struct AppTray {
    restore_tx: Sender<()>,
    command_tx: Sender<TrayCommand>,
    ctx: egui::Context,
    pub state: TrayState,
}

impl AppTray {
    fn send(&self, command: TrayCommand) {
        let _ = self.command_tx.send(command);
        self.ctx.request_repaint();
    }
}

// ! dbusmenu reads a single `_` as a mnemonic marker and drops it from the
// label, so a hostname like `my_host` showed up as "myhost". Every label
// built from tailnet data has to go through this.
pub fn escape(label: &str) -> String {
    label.replace('_', "__")
}

fn item(label: String, enabled: bool, command: impl Fn() -> TrayCommand + Send + 'static) -> MenuItem<AppTray> {
    StandardItem {
        label,
        enabled,
        activate: Box::new(move |tray: &mut AppTray| tray.send(command())),
        ..Default::default()
    }
    .into()
}

fn info(label: String) -> MenuItem<AppTray> {
    StandardItem { label, enabled: false, ..Default::default() }.into()
}

fn checkmark(label: String, checked: bool, enabled: bool, command: impl Fn() -> TrayCommand + Send + 'static) -> MenuItem<AppTray> {
    MenuItem::Checkmark(CheckmarkItem {
        label,
        checked,
        enabled,
        activate: Box::new(move |tray: &mut AppTray| tray.send(command())),
        ..Default::default()
    })
}

fn submenu(label: String, enabled: bool, submenu: Vec<MenuItem<AppTray>>) -> MenuItem<AppTray> {
    SubMenu { label, enabled, submenu, ..Default::default() }.into()
}

pub fn status_line(state: &TrayState) -> String {
    match state.phase {
        Phase::Loading => t!("tray.status_loading").into_owned(),
        Phase::Unavailable => t!("tray.status_unavailable").into_owned(),
        Phase::NeedsLogin => t!("tray.status_needs_login").into_owned(),
        Phase::Disconnected => t!("tray.status_disconnected").into_owned(),
        Phase::Connecting => t!("tray.status_connecting").into_owned(),
        Phase::Connected => match (&state.exit_node, state.auto_exit_node) {
            (Some(name), _) => t!("tray.status_connected_exit", name = name).into_owned(),
            (None, true) => t!("tray.status_connected_exit", name = t!("exit_node.auto_title")).into_owned(),
            (None, false) => t!("tray.status_connected").into_owned(),
        },
    }
}

fn exit_node_label(state: &TrayState) -> String {
    if !state.connected() {
        return t!("tray.exit_nodes").into_owned();
    }
    match (&state.exit_node, state.auto_exit_node) {
        (Some(name), _) => t!("tray.exit_node_named", name = escape(name)).into_owned(),
        (None, true) => t!("tray.exit_node_named", name = t!("exit_node.auto_title")).into_owned(),
        (None, false) => t!("tray.exit_node_off").into_owned(),
    }
}

fn exit_node_menu(state: &TrayState, enabled: bool) -> Vec<MenuItem<AppTray>> {
    let none_checked = !state.exit_node_active();
    let mut menu = vec![
        checkmark(t!("exit_node.none_title").into_owned(), none_checked, enabled, || TrayCommand::SetExitNode(None)),
        checkmark(t!("exit_node.auto_title").into_owned(), state.auto_exit_node, enabled, || {
            TrayCommand::SetExitNode(Some(AUTO_EXIT_NODE.to_owned()))
        }),
        MenuItem::Separator,
    ];
    menu.extend(state.own_exit_nodes.iter().chain(&state.recent_location_exit_nodes).map(|name| {
        let checked = !state.auto_exit_node && state.exit_node.as_deref() == Some(name.as_str());
        let name = name.clone();
        checkmark(escape(&name), checked, enabled, move || TrayCommand::SetExitNode(Some(name.clone())))
    }));
    let allow_lan = state.prefs.as_ref().is_some_and(|p| p.allow_lan);
    menu.extend([
        MenuItem::Separator,
        checkmark(t!("tray.allow_lan").into_owned(), allow_lan, enabled && state.prefs.is_some(), move || {
            TrayCommand::SetPref("exit-node-allow-lan-access", !allow_lan)
        }),
        MenuItem::Separator,
        item(t!("tray.more_exit_nodes").into_owned(), true, || TrayCommand::Show(Destination::ExitNodes)),
    ]);
    menu
}

fn exit_node_toggle(state: &TrayState, enabled: bool) -> MenuItem<AppTray> {
    if state.exit_node_active() {
        return item(t!("tray.turn_off_exit_node").into_owned(), enabled, || TrayCommand::SetExitNode(None));
    }
    match state.last_exit_node.clone() {
        Some(last) => item(t!("tray.use_last_exit_node", name = escape(&last)).into_owned(), enabled, move || {
            TrayCommand::SetExitNode(Some(last.clone()))
        }),
        None => item(t!("tray.turn_off_exit_node").into_owned(), false, || TrayCommand::SetExitNode(None)),
    }
}

fn device_menu(device: &TrayDevice) -> MenuItem<AppTray> {
    let label = if device.online {
        escape(&device.name)
    } else {
        t!("tray.device_offline", name = escape(&device.name)).into_owned()
    };
    let ip = device.ip.clone();
    let dns = device.dns_name.clone();
    let target = device.file_target.clone();
    let mut menu = vec![
        item(t!("tray.copy_ip", ip = escape(&ip)).into_owned(), !ip.is_empty(), move || TrayCommand::Copy(ip.clone())),
        item(t!("tray.copy_dns_name").into_owned(), !dns.is_empty(), move || TrayCommand::Copy(dns.clone())),
    ];
    let can_send = target.is_some();
    menu.push(item(t!("tray.send_file").into_owned(), can_send, move || {
        TrayCommand::SendFile(target.clone().unwrap_or_default())
    }));
    submenu(label, true, menu)
}

fn devices_menu(state: &TrayState) -> Vec<MenuItem<AppTray>> {
    let mut menu: Vec<MenuItem<AppTray>> = if state.devices.is_empty() {
        vec![info(t!("tray.no_pinned_devices").into_owned())]
    } else {
        state.devices.iter().map(device_menu).collect()
    };
    menu.extend([MenuItem::Separator, item(t!("tray.all_devices").into_owned(), true, || TrayCommand::Show(Destination::Peers))]);
    menu
}

fn settings_menu(state: &TrayState, enabled: bool) -> Vec<MenuItem<AppTray>> {
    let prefs = state.prefs.clone().unwrap_or_default();
    let enabled = enabled && state.prefs.is_some();
    vec![
        checkmark(t!("preferences.accept_dns_title").into_owned(), prefs.accept_dns, enabled, move || {
            TrayCommand::SetPref("accept-dns", !prefs.accept_dns)
        }),
        checkmark(t!("preferences.accept_routes_title").into_owned(), prefs.accept_routes, enabled, move || {
            TrayCommand::SetPref("accept-routes", !prefs.accept_routes)
        }),
        checkmark(t!("tray.allow_incoming").into_owned(), !prefs.shields_up, enabled, move || {
            TrayCommand::SetPref("shields-up", !prefs.shields_up)
        }),
        checkmark(t!("preferences.ssh_title").into_owned(), prefs.ssh, enabled, move || TrayCommand::SetPref("ssh", !prefs.ssh)),
        MenuItem::Separator,
        checkmark(t!("preferences.advertise_exit_node_title").into_owned(), prefs.advertise_exit_node, enabled, move || {
            TrayCommand::SetPref("advertise-exit-node", !prefs.advertise_exit_node)
        }),
    ]
}

impl ksni::Tray for AppTray {
    fn id(&self) -> String {
        "kitsune".into()
    }

    fn title(&self) -> String {
        "Kitsune".into()
    }

    // ! Waybar hides `Passive` items by default; staying `Active` keeps the
    // icon visible while disconnected too.
    fn status(&self) -> ksni::Status {
        ksni::Status::Active
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let connected = self.state.connected();
        let pattern = if connected { logo::Pattern::Signature } else { logo::Pattern::Muted };
        let color = if connected && self.state.exit_node_active() { theme::ACCENT_RGB } else { TRAY_ICON_RGB };
        vec![kitsune_icon(22, pattern, color), kitsune_icon(44, pattern, color)]
    }

    // ! Hands off to `App::update` via `restore_tx` instead of calling
    // `ctx.send_viewport_cmd` directly here: this runs on ksni's own thread,
    // and a direct cross-thread viewport command is unreliable in practice.
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.restore_tx.send(());
        self.ctx.request_repaint();
    }

    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        if matches!(self.state.phase, Phase::Connected | Phase::Disconnected) && !self.state.busy {
            self.send(TrayCommand::ToggleConnection);
        }
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: "Kitsune".to_owned(), description: status_line(&self.state), ..Default::default() }
    }

    // ! The top level keeps the same items in every state (disabled rather
    // than hidden): a structural change makes ksni re-export the whole layout
    // with new ids, which GNOME's AppIndicator handles badly (submenus that
    // won't open). Only the Accounts submenu and the operator line come and
    // go, and both change rarely.
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let state = &self.state;
        let connected = state.connected();
        let can_act = !state.busy && !state.operator_needed;
        let mut items = vec![info(status_line(state))];
        if state.operator_needed {
            items.push(item(t!("tray.operator_needed").into_owned(), true, || TrayCommand::Show(Destination::Operator)));
        }
        items.push(MenuItem::Separator);
        items.push(item(t!("tray.open").into_owned(), true, || TrayCommand::Show(Destination::Main)));
        items.push(match state.this_device.clone().filter(|_| connected) {
            Some((name, ip)) => item(t!("tray.this_device", name = escape(&name), ip = escape(&ip)).into_owned(), true, move || {
                TrayCommand::Copy(ip.clone())
            }),
            None => info(t!("tray.this_device_offline").into_owned()),
        });
        items.push(MenuItem::Separator);

        let (connection_label, connection_enabled) = match state.phase {
            Phase::Connected => (t!("tray.disconnect"), !state.busy),
            Phase::NeedsLogin => (t!("tray.log_in"), !state.busy),
            Phase::Disconnected => (t!("tray.connect"), !state.busy),
            Phase::Connecting | Phase::Loading | Phase::Unavailable => (t!("tray.connect"), false),
        };
        items.push(item(connection_label.into_owned(), connection_enabled, || TrayCommand::ToggleConnection));

        let exit_enabled = connected && can_act;
        items.push(submenu(exit_node_label(state), connected && state.has_exit_nodes, exit_node_menu(state, exit_enabled)));
        items.push(exit_node_toggle(state, exit_enabled));
        items.push(submenu(t!("tray.devices").into_owned(), connected, devices_menu(state)));
        if state.accounts.len() >= 2 {
            let accounts = state
                .accounts
                .iter()
                .map(|account| {
                    let id = account.id.clone();
                    checkmark(escape(&account.label), account.selected, !state.busy, move || TrayCommand::SwitchProfile(id.clone()))
                })
                .collect();
            items.push(submenu(t!("tray.accounts").into_owned(), true, accounts));
        }
        items.push(submenu(t!("nav.preferences").into_owned(), state.prefs.is_some(), settings_menu(state, can_act)));
        items.push(MenuItem::Separator);
        items.push(item(t!("tray.admin_console").into_owned(), state.admin_console, || TrayCommand::OpenAdminConsole));
        items.push(MenuItem::Separator);
        items.push(item(t!("tray.quit").into_owned(), true, || TrayCommand::Quit));
        items
    }
}

const TRAY_ICON_RGB: (u8, u8, u8) = (0xE9, 0xE7, 0xF2);

fn kitsune_icon(size: u32, pattern: logo::Pattern, color: (u8, u8, u8)) -> ksni::Icon {
    let rgba = logo::rgba(size, color, pattern);
    let mut data = Vec::with_capacity(rgba.len());
    for &[r, g, b, a] in rgba.as_chunks::<4>().0 {
        data.extend_from_slice(&[a, r, g, b]);
    }
    ksni::Icon { width: size as i32, height: size as i32, data }
}

pub fn spawn(
    ctx: egui::Context,
) -> (Option<ksni::blocking::Handle<AppTray>>, Receiver<()>, Receiver<TrayCommand>) {
    let (restore_tx, restore_rx) = std::sync::mpsc::channel();
    let (command_tx, command_rx) = std::sync::mpsc::channel();
    let tray = AppTray {
        restore_tx,
        command_tx,
        ctx,
        state: TrayState::default(),
    };
    // ! Flatpak's sandbox won't let the tray own its usual well-known D-Bus
    // name -- this still registers the tray, just via the connection's own
    // unique name instead, which the StatusNotifierItem spec also allows.
    let in_flatpak = std::env::var_os("FLATPAK_ID").is_some();
    match tray.disable_dbus_name(in_flatpak).spawn() {
        Ok(handle) => (Some(handle), restore_rx, command_rx),
        Err(err) => {
            eprintln!(
                "warning: system tray unavailable ({err}); \"minimize to tray\" will stay disabled"
            );
            (None, restore_rx, command_rx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_doubles_underscores_so_dbusmenu_keeps_them() {
        assert_eq!(escape("my_host_1"), "my__host__1");
        assert_eq!(escape("plain"), "plain");
    }

    #[test]
    fn status_line_names_the_exit_node_only_while_connected() {
        let mut state = TrayState { phase: Phase::Connected, exit_node: Some("home-router".into()), ..Default::default() };
        assert!(status_line(&state).contains("home-router"));
        state.phase = Phase::Disconnected;
        assert!(!status_line(&state).contains("home-router"));
    }

    #[test]
    fn top_level_keeps_its_shape_across_connection_states() {
        let len = |phase| {
            let (tx, _) = std::sync::mpsc::channel();
            let (ctx_tx, _) = std::sync::mpsc::channel();
            let tray = AppTray {
                restore_tx: tx,
                command_tx: ctx_tx,
                ctx: egui::Context::default(),
                state: TrayState { phase, last_exit_node: Some("a".into()), ..Default::default() },
            };
            ksni::Tray::menu(&tray).len()
        };
        assert_eq!(len(Phase::Connected), len(Phase::Disconnected));
        assert_eq!(len(Phase::Connected), len(Phase::NeedsLogin));
    }
}
