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
    ShowExitNodes,
    Quit,
}

#[derive(Clone, Default, PartialEq)]
pub struct TrayAccount {
    pub id: String,
    pub label: String,
    pub selected: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct TrayState {
    pub connected: bool,
    pub busy: bool,
    pub exit_node: Option<String>,
    pub auto_exit_node: bool,
    pub last_exit_node: Option<String>,
    pub has_exit_nodes: bool,
    pub own_exit_nodes: Vec<String>,
    pub recent_location_exit_nodes: Vec<String>,
    pub accounts: Vec<TrayAccount>,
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

fn checkmark(label: String, checked: bool, command: impl Fn() -> TrayCommand + Send + 'static) -> MenuItem<AppTray> {
    MenuItem::Checkmark(CheckmarkItem {
        label,
        checked,
        activate: Box::new(move |tray: &mut AppTray| tray.send(command())),
        ..Default::default()
    })
}

impl ksni::Tray for AppTray {
    fn id(&self) -> String {
        "kitsune".into()
    }

    fn title(&self) -> String {
        "Kitsune".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let pattern = if self.state.connected { logo::Pattern::Signature } else { logo::Pattern::Muted };
        let color = if self.state.connected && self.state.exit_node.is_some() { theme::ACCENT_RGB } else { TRAY_ICON_RGB };
        vec![kitsune_icon(22, pattern, color), kitsune_icon(44, pattern, color)]
    }

    // ! Hands off to `App::update` via `restore_tx` instead of calling
    // `ctx.send_viewport_cmd` directly here: this runs on ksni's own thread,
    // and a direct cross-thread viewport command is unreliable in practice.
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.restore_tx.send(());
        self.ctx.request_repaint();
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let title = "Kitsune".to_owned();
        let description = match (&self.state.connected, &self.state.exit_node) {
            (true, Some(name)) => format!("{}: {name}", t!("status.exit_node")),
            (true, None) => t!("status.state_connected").into_owned(),
            (false, _) => t!("status.state_disconnected").into_owned(),
        };
        ksni::ToolTip { title, description, ..Default::default() }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let state = &self.state;
        let connection_label = if state.connected { t!("tray.disconnect") } else { t!("tray.connect") };
        let mut items = vec![
            StandardItem {
                label: t!("tray.open").into_owned(),
                activate: Box::new(|tray: &mut AppTray| {
                    let _ = tray.restore_tx.send(());
                    tray.ctx.request_repaint();
                }),
                ..Default::default()
            }
            .into(),
        ];
        if state.connected && state.has_exit_nodes {
            let none_checked = state.exit_node.is_none() && !state.auto_exit_node;
            let mut submenu = vec![
                checkmark(t!("exit_node.none_title").into_owned(), none_checked, || TrayCommand::SetExitNode(None)),
                checkmark(t!("exit_node.auto_title").into_owned(), state.auto_exit_node, || {
                    TrayCommand::SetExitNode(Some(AUTO_EXIT_NODE.to_owned()))
                }),
                MenuItem::Separator,
            ];
            submenu.extend(state.own_exit_nodes.iter().chain(&state.recent_location_exit_nodes).map(|name| {
                let checked = !state.auto_exit_node && state.exit_node.as_deref() == Some(name.as_str());
                let name = name.clone();
                checkmark(name.clone(), checked, move || TrayCommand::SetExitNode(Some(name.clone())))
            }));
            submenu.extend([
                MenuItem::Separator,
                StandardItem {
                    label: t!("tray.more_exit_nodes").into_owned(),
                    activate: Box::new(|tray: &mut AppTray| tray.send(TrayCommand::ShowExitNodes)),
                    ..Default::default()
                }
                .into(),
            ]);
            items.push(SubMenu { label: t!("tray.exit_nodes").into_owned(), submenu, ..Default::default() }.into());
            if let Some(last) = state.last_exit_node.clone().filter(|_| state.exit_node.is_none() && !state.auto_exit_node) {
                let label = t!("tray.use_last_exit_node", name = last).into_owned();
                items.push(
                    StandardItem {
                        label,
                        activate: Box::new(move |tray: &mut AppTray| tray.send(TrayCommand::SetExitNode(Some(last.clone())))),
                        ..Default::default()
                    }
                    .into(),
                );
            }
        }
        if state.accounts.len() >= 2 {
            let submenu = state
                .accounts
                .iter()
                .map(|account| {
                    let id = account.id.clone();
                    checkmark(account.label.clone(), account.selected, move || TrayCommand::SwitchProfile(id.clone()))
                })
                .collect();
            items.push(SubMenu { label: t!("tray.accounts").into_owned(), submenu, ..Default::default() }.into());
        }
        items.extend([
            StandardItem {
                label: connection_label.into_owned(),
                enabled: !state.busy,
                activate: Box::new(|tray: &mut AppTray| tray.send(TrayCommand::ToggleConnection)),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: t!("tray.quit").into_owned(),
                activate: Box::new(|tray: &mut AppTray| tray.send(TrayCommand::Quit)),
                ..Default::default()
            }
            .into(),
        ]);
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
