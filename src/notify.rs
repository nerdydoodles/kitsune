use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::OnceLock;

use rust_i18n::t;

use crate::health::{self, Remedy};
use crate::tailscale::Status;

const KEY_EXPIRY_WARNING_DAYS: i64 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Connection,
    ExitNodeLost,
    KeyExpiring,
    HealthWarning,
    PeerOnline,
    FileReceived,
    NetworkRule,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::Connection,
        Category::ExitNodeLost,
        Category::KeyExpiring,
        Category::HealthWarning,
        Category::PeerOnline,
        Category::FileReceived,
        Category::NetworkRule,
    ];

    pub fn storage_key(self) -> &'static str {
        match self {
            Category::Connection => "notify_connection",
            Category::ExitNodeLost => "notify_exit_node_lost",
            Category::KeyExpiring => "notify_key_expiring",
            Category::HealthWarning => "notify_health_warning",
            Category::PeerOnline => "notify_peer_online",
            Category::FileReceived => "notify_file_received",
            Category::NetworkRule => "notify_network_rule",
        }
    }

    pub const fn default_enabled(self) -> bool {
        !matches!(self, Category::PeerOnline)
    }

    fn flag(self) -> &'static AtomicBool {
        &ENABLED[self as usize]
    }
}

static ENABLED: [AtomicBool; Category::ALL.len()] = [
    AtomicBool::new(Category::ALL[0].default_enabled()),
    AtomicBool::new(Category::ALL[1].default_enabled()),
    AtomicBool::new(Category::ALL[2].default_enabled()),
    AtomicBool::new(Category::ALL[3].default_enabled()),
    AtomicBool::new(Category::ALL[4].default_enabled()),
    AtomicBool::new(Category::ALL[5].default_enabled()),
    AtomicBool::new(Category::ALL[6].default_enabled()),
];

pub fn is_enabled(category: Category) -> bool {
    category.flag().load(Ordering::Relaxed)
}

pub fn set_enabled(category: Category, enabled: bool) {
    category.flag().store(enabled, Ordering::Relaxed);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub category: Category,
    pub title: String,
    pub body: String,
}

impl Notification {
    fn new(category: Category, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self { category, title: title.into(), body: body.into() }
    }
}

pub fn send(category: Category, title: &str, body: &str) {
    if is_enabled(category) {
        deliver(title, body);
    }
}

pub fn copied(text: &str) {
    deliver(&t!("success.copied"), text);
}

fn deliver(title: &str, body: &str) {
    static SENDER: OnceLock<Sender<(String, String)>> = OnceLock::new();
    let sender = SENDER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<(String, String)>();
        std::thread::spawn(move || {
            let mut connection = None;
            for (title, body) in rx {
                if connection.is_none() {
                    connection = zbus::blocking::Connection::session().ok();
                }
                if let Some(conn) = &connection {
                    if notify(conn, &title, &body).is_err() {
                        connection = None;
                    }
                }
            }
        });
        tx
    });
    let _ = sender.send((title.to_owned(), body.to_owned()));
}

pub fn file_received(file_name: &str, folder: &str) {
    send(
        Category::FileReceived,
        &t!("notifications.file_received_title"),
        &t!("notifications.file_received_body", file = file_name, folder = folder),
    );
}

fn notify(conn: &zbus::blocking::Connection, title: &str, body: &str) -> zbus::Result<()> {
    // ! Inside Flatpak the icon (and desktop file) are installed under the app
    // id, not the plain `kitsune` name the native packages use.
    let icon = std::env::var("FLATPAK_ID").unwrap_or_else(|_| "kitsune".to_owned());
    let mut hints: HashMap<&str, zbus::zvariant::Value> = HashMap::new();
    hints.insert("desktop-entry", icon.as_str().into());
    conn.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &("Kitsune", 0u32, icon.as_str(), title, body, Vec::<&str>::new(), hints, -1i32),
    )?;
    Ok(())
}

// ! `user_initiated` covers changes the user just asked for (connect,
// disconnect, switching accounts or exit nodes): those already get an in-app
// banner, and notifying about them too would just be noise.
// `key_warned` holds the accounts already warned about key expiry this run.
pub fn status_changes(
    prev: &Status,
    next: &Status,
    user_initiated: bool,
    now_unix: i64,
    key_warned: &mut HashSet<String>,
) -> Vec<Notification> {
    let mut out = Vec::new();

    let account = &next.self_.id;
    if !account.is_empty() && !key_warned.contains(account) {
        if let Some(days) = next.self_.key_expires_in_days(now_unix).filter(|d| *d <= KEY_EXPIRY_WARNING_DAYS) {
            key_warned.insert(account.clone());
            let body = if days <= 0 {
                t!("notifications.key_expiring_today_body")
            } else {
                t!("notifications.key_expiring_body", days = days)
            };
            out.push(Notification::new(Category::KeyExpiring, t!("notifications.key_expiring_title"), body));
        }
    }

    let same_account = prev.self_.id.is_empty() || account.is_empty() || prev.self_.id == *account;
    if user_initiated || !same_account {
        return out;
    }

    match (prev.is_running(), next.is_running()) {
        (true, false) => out.push(Notification::new(
            Category::Connection,
            t!("notifications.disconnected_title"),
            t!("notifications.disconnected_body"),
        )),
        (false, true) => out.push(Notification::new(
            Category::Connection,
            t!("notifications.connected_title"),
            t!("notifications.connected_body"),
        )),
        _ => {}
    }

    for message in next.health.iter().filter(|m| !prev.health.contains(m)) {
        if matches!(health::remedy(message), Some(Remedy::Hide | Remedy::Connect)) {
            continue;
        }
        out.push(Notification::new(Category::HealthWarning, t!("notifications.health_title"), message.clone()));
    }

    if !(prev.is_running() && next.is_running()) {
        return out;
    }

    if let Some(lost) = prev.active_exit_node().filter(|p| p.online) {
        let still_usable = next.active_exit_node().is_some_and(|p| p.id == lost.id && p.online);
        if !still_usable {
            out.push(Notification::new(
                Category::ExitNodeLost,
                t!("notifications.exit_node_lost_title"),
                t!("notifications.exit_node_lost_body", name = lost.display_name()),
            ));
        }
    }

    let before: HashMap<&str, bool> =
        prev.peers_sorted().into_iter().map(|p| (p.id.as_str(), p.online)).collect();
    for peer in next.peers_sorted() {
        match before.get(peer.id.as_str()) {
            Some(false) if peer.online => out.push(Notification::new(
                Category::PeerOnline,
                t!("notifications.peer_online_title"),
                t!("notifications.peer_online_body", name = peer.display_name()),
            )),
            Some(true) if !peer.online => out.push(Notification::new(
                Category::PeerOnline,
                t!("notifications.peer_offline_title"),
                t!("notifications.peer_offline_body", name = peer.display_name()),
            )),
            _ => {}
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tailscale::PeerStatus;

    fn peer(id: &str, online: bool, exit_active: bool) -> PeerStatus {
        PeerStatus {
            id: id.to_owned(),
            host_name: id.to_owned(),
            dns_name: format!("{id}.example.ts.net."),
            online,
            exit_node: exit_active,
            exit_node_option: true,
            ..Default::default()
        }
    }

    fn status(state: &str, peers: &[PeerStatus]) -> Status {
        let mut s = Status { backend_state: state.to_owned(), ..Default::default() };
        s.self_.id = "me".to_owned();
        for p in peers {
            s.peer.insert(p.id.clone(), p.clone());
        }
        s
    }

    fn categories(prev: &Status, next: &Status, user_initiated: bool) -> Vec<Category> {
        status_changes(prev, next, user_initiated, 0, &mut HashSet::new()).into_iter().map(|n| n.category).collect()
    }

    #[test]
    fn identical_statuses_fire_nothing() {
        let s = status("Running", &[peer("a", true, false)]);
        assert!(categories(&s, &s.clone(), false).is_empty());
    }

    #[test]
    fn unexpected_disconnect_and_reconnect_fire_connection() {
        let up = status("Running", &[]);
        let down = status("Stopped", &[]);
        assert_eq!(categories(&up, &down, false), vec![Category::Connection]);
        assert_eq!(categories(&down, &up, false), vec![Category::Connection]);
    }

    #[test]
    fn user_initiated_changes_fire_nothing() {
        let up = status("Running", &[peer("exit", true, true)]);
        let mut down = status("Stopped", &[peer("exit", true, false)]);
        down.health.push("Some new warning".to_owned());
        assert!(categories(&up, &down, true).is_empty());
    }

    #[test]
    fn account_switch_fires_nothing() {
        let prev = status("Running", &[peer("a", true, false)]);
        let mut next = status("Stopped", &[peer("a", false, false)]);
        next.self_.id = "other".to_owned();
        assert!(categories(&prev, &next, false).is_empty());
    }

    #[test]
    fn exit_node_going_offline_or_away_fires_exit_node_lost() {
        let prev = status("Running", &[peer("exit", true, true)]);
        let offline = status("Running", &[peer("exit", false, true)]);
        let gone = status("Running", &[]);
        assert!(categories(&prev, &offline, false).contains(&Category::ExitNodeLost));
        assert_eq!(categories(&prev, &gone, false), vec![Category::ExitNodeLost]);
    }

    #[test]
    fn peer_online_changes_fire_peer_online() {
        let prev = status("Running", &[peer("a", true, false), peer("b", false, false)]);
        let next = status("Running", &[peer("a", false, false), peer("b", true, false)]);
        let fired = status_changes(&prev, &next, false, 0, &mut HashSet::new());
        assert_eq!(fired.len(), 2);
        assert!(fired.iter().all(|n| n.category == Category::PeerOnline));
    }

    #[test]
    fn only_new_actionable_health_messages_fire() {
        let mut prev = status("Running", &[]);
        prev.health.push("Old warning".to_owned());
        let mut next = prev.clone();
        next.health.push("Tailscale is starting. Please wait.".to_owned());
        next.health.push("Tailscale is stopped.".to_owned());
        next.health.push("System DNS config not ideal. /etc/resolv.conf overwritten.".to_owned());
        let fired = status_changes(&prev, &next, false, 0, &mut HashSet::new());
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].category, Category::HealthWarning);
        assert!(fired[0].body.starts_with("System DNS config"));
    }

    #[test]
    fn key_expiry_fires_once_per_account_within_seven_days() {
        let mut s = status("Running", &[]);
        s.self_.key_expiry = Some("1970-01-04T00:00:00Z".to_owned());
        let mut warned = HashSet::new();
        let fired = status_changes(&s, &s, false, 0, &mut warned);
        assert_eq!(fired.iter().map(|n| n.category).collect::<Vec<_>>(), vec![Category::KeyExpiring]);
        assert!(status_changes(&s, &s, false, 0, &mut warned).is_empty());

        let mut far = s.clone();
        far.self_.id = "far".to_owned();
        far.self_.key_expiry = Some("1970-02-01T00:00:00Z".to_owned());
        assert!(status_changes(&far, &far, false, 0, &mut warned).is_empty());
    }
}
