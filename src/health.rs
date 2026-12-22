#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Remedy {
    Hide,
    Connect,
    LogIn,
    Update,
    ExitNodeUnavailable,
    AcceptRoutes,
    DisableStatefulFiltering,
    EnableSnat,
    EnableSync,
    EnableIpForwarding,
    DnsHelp,
    CaptivePortal,
    LockedOut,
}

// ! `status --json`'s `Health` is plain English text with no stable codes
// (upstream marks the method producing it deprecated). Matching is by prefix
// because several messages embed versions, names or errors, and each prefix
// has a test with the literal upstream text so a reworded message fails CI
// instead of silently losing its button.
const PREFIXES: &[(&str, Remedy)] = &[
    ("Tailscale is starting. Please wait.", Remedy::Hide),
    ("Tailscale is stopped.", Remedy::Connect),
    ("You are logged out.", Remedy::LogIn),
    ("This device has been removed from the tailnet.", Remedy::LogIn),
    ("An update from version ", Remedy::Update),
    ("A security update from version ", Remedy::Update),
    ("The selected exit node ", Remedy::ExitNodeUnavailable),
    ("Some peers are advertising routes but --accept-routes is false", Remedy::AcceptRoutes),
    ("Stateful filtering is enabled and Docker was detected", Remedy::DisableStatefulFiltering),
    ("snat-subnet-routes is disabled while advertising as an exit node", Remedy::EnableSnat),
    ("Tailscale control plane syncing is disabled", Remedy::EnableSync),
    ("Subnet routing is enabled, but IP forwarding is disabled.", Remedy::EnableIpForwarding),
    ("System DNS config not ideal.", Remedy::DnsHelp),
    ("Tailscale can't reach the configured DNS servers.", Remedy::DnsHelp),
    ("This network requires you to log in using your web browser.", Remedy::CaptivePortal),
    ("this node is locked out;", Remedy::LockedOut),
];

pub fn remedy(message: &str) -> Option<Remedy> {
    PREFIXES.iter().find(|(prefix, _)| message.starts_with(prefix)).map(|(_, remedy)| *remedy)
}

pub fn link(message: &str) -> Option<&str> {
    let start = message.find("https://")?;
    let url = &message[start..];
    let end = url.find(|c: char| c.is_whitespace() || c == ')' || c == '"').unwrap_or(url.len());
    Some(url[..end].trim_end_matches(['.', ',', ';']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_every_literal_upstream_message() {
        let cases = [
            ("Tailscale is starting. Please wait.", Remedy::Hide),
            ("Tailscale is stopped.", Remedy::Connect),
            ("You are logged out.", Remedy::LogIn),
            ("You are logged out. The last login error was: register request: http 410: auth path not found", Remedy::LogIn),
            ("This device has been removed from the tailnet. Log in again to reconnect.", Remedy::LogIn),
            ("An update from version 1.102.5 to 1.104.0 is available.", Remedy::Update),
            (
                "A security update from version 1.102.5 to 1.102.6 is available. Run `tailscale update` or `tailscale set --auto-update` to update now.",
                Remedy::Update,
            ),
            ("The selected exit node \"router\" is not offering exit node service.", Remedy::ExitNodeUnavailable),
            ("The selected exit node is no longer available on your tailnet.", Remedy::ExitNodeUnavailable),
            (
                "The selected exit node \"router\" has not responded since 12:00. Internet connectivity may be affected.",
                Remedy::ExitNodeUnavailable,
            ),
            ("Some peers are advertising routes but --accept-routes is false", Remedy::AcceptRoutes),
            (
                "Stateful filtering is enabled and Docker was detected; this may prevent Docker containers on this host from resolving DNS and connecting to Tailscale nodes. See https://tailscale.com/s/stateful-docker",
                Remedy::DisableStatefulFiltering,
            ),
            (
                "snat-subnet-routes is disabled while advertising as an exit node; internet traffic through this exit node may not work as expected",
                Remedy::EnableSnat,
            ),
            ("Tailscale control plane syncing is disabled; run `tailscale set --sync` to restore", Remedy::EnableSync),
            (
                "Subnet routing is enabled, but IP forwarding is disabled. Check that IP forwarding is enabled on your machine.",
                Remedy::EnableIpForwarding,
            ),
            ("System DNS config not ideal. /etc/resolv.conf overwritten. See https://tailscale.com/s/dns-fight", Remedy::DnsHelp),
            ("Tailscale can't reach the configured DNS servers. Internet connectivity may be affected.", Remedy::DnsHelp),
            ("This network requires you to log in using your web browser.", Remedy::CaptivePortal),
            (
                "this node is locked out; it will not have connectivity until it is signed. For more info, see https://tailscale.com/s/locked-out",
                Remedy::LockedOut,
            ),
        ];
        for (message, expected) in cases {
            assert_eq!(remedy(message), Some(expected), "{message}");
        }
    }

    #[test]
    fn unknown_messages_have_no_remedy() {
        assert_eq!(remedy("Tailscale could not connect to any relay server. Check your Internet connection."), None);
        assert_eq!(remedy("SELinux is enabled; Tailscale SSH may not work. See https://tailscale.com/s/ssh-selinux"), None);
    }

    #[test]
    fn link_extracts_the_url_without_trailing_punctuation() {
        assert_eq!(
            link("SELinux is enabled; Tailscale SSH may not work. See https://tailscale.com/s/ssh-selinux"),
            Some("https://tailscale.com/s/ssh-selinux")
        );
        assert_eq!(link("Maintenance: Read more Label: https://example.com/notice."), Some("https://example.com/notice"));
        assert_eq!(link("Tailscale is stopped."), None);
    }
}
