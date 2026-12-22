use std::time::Duration;

use crate::tailscale::{self, AUTO_EXIT_NODE};

const STORAGE_ENABLED_KEY: &str = "network_rules_enabled";
const STORAGE_TRUSTED_KEY: &str = "network_rules_trusted_ssids";
const STORAGE_CONNECT_UNTRUSTED_KEY: &str = "network_rules_connect_untrusted";
const STORAGE_UNTRUSTED_EXIT_KEY: &str = "network_rules_untrusted_exit_node";
const STORAGE_DISCONNECT_TRUSTED_KEY: &str = "network_rules_disconnect_trusted";
const POLL_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Network {
    Wifi(String),
    Wired,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExitChoice {
    Off,
    Auto,
    Node(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleAction {
    Connect,
    Disconnect,
    SetExitNode(Option<String>),
}

#[derive(Debug, Clone)]
pub struct Rules {
    pub enabled: bool,
    pub trusted: Vec<String>,
    pub connect_untrusted: bool,
    pub untrusted_exit: ExitChoice,
    pub disconnect_trusted: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            enabled: false,
            trusted: Vec::new(),
            connect_untrusted: true,
            untrusted_exit: ExitChoice::Auto,
            disconnect_trusted: false,
        }
    }
}

impl Rules {
    pub fn load(storage: Option<&dyn eframe::Storage>) -> Self {
        let get = |key: &str| storage.and_then(|s| s.get_string(key));
        let defaults = Self::default();
        Self {
            enabled: get(STORAGE_ENABLED_KEY).map_or(defaults.enabled, |v| v == "true"),
            trusted: get(STORAGE_TRUSTED_KEY)
                .and_then(|v| serde_json::from_str(&v).ok())
                .unwrap_or_default(),
            connect_untrusted: get(STORAGE_CONNECT_UNTRUSTED_KEY).map_or(defaults.connect_untrusted, |v| v == "true"),
            untrusted_exit: get(STORAGE_UNTRUSTED_EXIT_KEY).map_or(defaults.untrusted_exit, |v| match v.as_str() {
                "" => ExitChoice::Off,
                AUTO_EXIT_NODE => ExitChoice::Auto,
                name => ExitChoice::Node(name.to_owned()),
            }),
            disconnect_trusted: get(STORAGE_DISCONNECT_TRUSTED_KEY).map_or(defaults.disconnect_trusted, |v| v == "true"),
        }
    }

    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        storage.set_string(STORAGE_ENABLED_KEY, self.enabled.to_string());
        storage.set_string(STORAGE_TRUSTED_KEY, serde_json::to_string(&self.trusted).unwrap_or_default());
        storage.set_string(STORAGE_CONNECT_UNTRUSTED_KEY, self.connect_untrusted.to_string());
        let exit = match &self.untrusted_exit {
            ExitChoice::Off => "",
            ExitChoice::Auto => AUTO_EXIT_NODE,
            ExitChoice::Node(name) => name,
        };
        storage.set_string(STORAGE_UNTRUSTED_EXIT_KEY, exit.to_owned());
        storage.set_string(STORAGE_DISCONNECT_TRUSTED_KEY, self.disconnect_trusted.to_string());
    }

    pub fn is_trusted(&self, network: &Network) -> bool {
        match network {
            Network::Wifi(ssid) => self.trusted.contains(ssid),
            Network::Wired => true,
            Network::Offline => false,
        }
    }

    pub fn trust(&mut self, ssid: &str) {
        if !self.trusted.iter().any(|s| s == ssid) {
            self.trusted.push(ssid.to_owned());
        }
    }
}

// ! Rules only fire on a *change* of network, never on every poll, so the user
// can still override the exit node or connection by hand afterwards. Going
// offline isn't a change on its own: the caller keeps comparing against the
// last network that was actually up, so a brief drop or a suspend/resume on
// the same Wi-Fi doesn't undo a manual override.
pub fn decide(previous: Option<&Network>, current: &Network, rules: &Rules) -> Vec<RuleAction> {
    if !rules.enabled || *current == Network::Offline || previous == Some(current) {
        return Vec::new();
    }
    let mut actions = Vec::new();
    if rules.is_trusted(current) {
        actions.push(RuleAction::SetExitNode(None));
        if rules.disconnect_trusted {
            actions.push(RuleAction::Disconnect);
        }
    } else {
        if rules.connect_untrusted {
            actions.push(RuleAction::Connect);
        }
        match &rules.untrusted_exit {
            ExitChoice::Off => actions.push(RuleAction::SetExitNode(None)),
            ExitChoice::Auto => actions.push(RuleAction::SetExitNode(Some(AUTO_EXIT_NODE.to_owned()))),
            ExitChoice::Node(name) => actions.push(RuleAction::SetExitNode(Some(name.clone()))),
        }
    }
    actions
}

fn split_terse(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => fields.last_mut().unwrap().extend(chars.next()),
            ':' => fields.push(String::new()),
            c => fields.last_mut().unwrap().push(c),
        }
    }
    fields
}

// ! Ethernet wins over Wi-Fi when both are up: NetworkManager's default route
// metrics (100 for ethernet, 600 for Wi-Fi) send traffic over the cable then.
fn classify(devices: &str) -> (bool, bool) {
    let mut wifi = false;
    let mut wired = false;
    for fields in devices.lines().map(split_terse) {
        if fields.get(1).map(String::as_str) != Some("connected") {
            continue;
        }
        match fields[0].as_str() {
            "wifi" => wifi = true,
            "ethernet" => wired = true,
            _ => {}
        }
    }
    (wifi, wired)
}

fn active_ssid(wifi_list: &str) -> Option<String> {
    wifi_list
        .lines()
        .map(split_terse)
        .find(|f| f.first().map(String::as_str) == Some("yes"))
        .and_then(|f| f.get(1).cloned())
        .filter(|ssid| !ssid.is_empty())
}

// ! Run as `env LC_ALL=C nmcli ...` so the device states stay in English
// whatever the session's locale; `Command::env` wouldn't reach the host
// process through `flatpak-spawn --host`.
fn nmcli(args: &[&str]) -> Option<String> {
    let output = tailscale::host_command("env").arg("LC_ALL=C").arg("nmcli").args(args).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn detect() -> Option<Network> {
    let devices = nmcli(&["-t", "-f", "TYPE,STATE", "device"])?;
    match classify(&devices) {
        (_, true) => Some(Network::Wired),
        (false, false) => Some(Network::Offline),
        (true, false) => {
            let list = nmcli(&["-t", "-f", "ACTIVE,SSID", "device", "wifi", "list", "--rescan", "no"])?;
            Some(active_ssid(&list).map_or(Network::Offline, Network::Wifi))
        }
    }
}

pub fn spawn_watcher(on_change: impl Fn(Option<Network>) + Send + 'static) {
    std::thread::spawn(move || {
        let mut last = None;
        loop {
            let current = detect();
            if last.as_ref() != Some(&current) {
                on_change(current.clone());
                last = Some(current);
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wifi(ssid: &str) -> Network {
        Network::Wifi(ssid.to_owned())
    }

    fn rules() -> Rules {
        Rules { enabled: true, trusted: vec!["Home".to_owned()], ..Rules::default() }
    }

    fn auto() -> RuleAction {
        RuleAction::SetExitNode(Some(AUTO_EXIT_NODE.to_owned()))
    }

    #[test]
    fn disabled_rules_do_nothing() {
        let r = Rules { enabled: false, ..rules() };
        assert!(decide(None, &wifi("Cafe"), &r).is_empty());
    }

    #[test]
    fn no_change_does_nothing() {
        assert!(decide(Some(&wifi("Cafe")), &wifi("Cafe"), &rules()).is_empty());
        assert!(decide(Some(&Network::Wired), &Network::Wired, &rules()).is_empty());
    }

    #[test]
    fn going_offline_does_nothing() {
        assert!(decide(Some(&wifi("Cafe")), &Network::Offline, &rules()).is_empty());
    }

    #[test]
    fn untrusted_wifi_connects_and_sets_the_exit_node() {
        assert_eq!(decide(Some(&wifi("Home")), &wifi("Cafe"), &rules()), vec![RuleAction::Connect, auto()]);
        assert_eq!(decide(None, &wifi("Cafe"), &rules()), vec![RuleAction::Connect, auto()]);
    }

    #[test]
    fn untrusted_wifi_respects_the_chosen_exit_node_and_connect_setting() {
        let r = Rules { connect_untrusted: false, untrusted_exit: ExitChoice::Node("router".to_owned()), ..rules() };
        assert_eq!(
            decide(Some(&Network::Wired), &wifi("Cafe"), &r),
            vec![RuleAction::SetExitNode(Some("router".to_owned()))]
        );
        let r = Rules { untrusted_exit: ExitChoice::Off, ..rules() };
        assert_eq!(
            decide(Some(&Network::Wired), &wifi("Cafe"), &r),
            vec![RuleAction::Connect, RuleAction::SetExitNode(None)]
        );
    }

    #[test]
    fn trusted_wifi_and_wired_turn_the_exit_node_off() {
        let off = vec![RuleAction::SetExitNode(None)];
        assert_eq!(decide(Some(&wifi("Cafe")), &wifi("Home"), &rules()), off);
        assert_eq!(decide(Some(&wifi("Cafe")), &Network::Wired, &rules()), off);
    }

    #[test]
    fn trusted_networks_can_also_disconnect() {
        let r = Rules { disconnect_trusted: true, ..rules() };
        assert_eq!(
            decide(Some(&wifi("Cafe")), &wifi("Home"), &r),
            vec![RuleAction::SetExitNode(None), RuleAction::Disconnect]
        );
    }

    #[test]
    fn trust_does_not_duplicate() {
        let mut r = rules();
        r.trust("Home");
        r.trust("Office");
        assert_eq!(r.trusted, vec!["Home".to_owned(), "Office".to_owned()]);
    }

    #[test]
    fn classify_only_counts_fully_connected_wifi_and_ethernet() {
        let out = "wifi:connected\ntun:connected (externally)\nloopback:connected (externally)\nethernet:unavailable\n";
        assert_eq!(classify(out), (true, false));
        assert_eq!(classify("wifi:connected\nethernet:connected\n"), (true, true));
        assert_eq!(classify("wifi:disconnected\n"), (false, false));
    }

    #[test]
    fn active_ssid_unescapes_terse_output() {
        let out = "no:Neighbour\nyes:Cafe\\: Free\\\\Wifi\nno:Other\n";
        assert_eq!(active_ssid(out), Some("Cafe: Free\\Wifi".to_owned()));
        assert_eq!(active_ssid("no:Neighbour\n"), None);
    }
}
