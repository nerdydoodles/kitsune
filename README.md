<p align="center">
  <img src="assets/logo.svg" width="96" alt="Kitsune logo">
</p>

<h1 align="center">Kitsune</h1>

<p align="center"><strong>A light, beautiful GUI client for the Tailscale CLI, built with ❤️.</strong></p>

<p align="center">
  <a href="LICENSE"><img alt="License: GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-blue.svg"></a>
  <a href="https://github.com/nerdydoodles/kitsune/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/nerdydoodles/kitsune"></a>
  <a href="https://github.com/sponsors/cesardonascimento"><img alt="Sponsor" src="https://img.shields.io/badge/Sponsor-%E2%9D%A4-ea4aaa?logo=githubsponsors&logoColor=white"></a>
</p>

<p align="center">🇧🇷 <a href="README.pt-BR.md">Português</a></p>

<br>

<p align="center">
  <a href="https://www.producthunt.com/products/kitsune-2?embed=true&utm_source=badge-featured&utm_medium=badge&utm_campaign=badge-kitsune-2" target="_blank" rel="noopener noreferrer">
    <img src="https://api.producthunt.com/widgets/embed-image/v1/featured.svg?post_id=1348594&theme=dark" alt="Kitsune - A light, beautiful Linux GUI client for the Tailscale CLI | Product Hunt" width="250" height="54">
  </a>
</p>

## About

Kitsune takes its name from the fox of Japanese folklore — the older and more
powerful it becomes, the more tails it grows.

Kitsune exists to make using Tailscale simple: until an official graphical
client ships, this app gives you a clean, native window around the
`tailscale` CLI already installed on your machine. Everything you can do from
the command line — connecting, switching accounts, setting an exit node,
adjusting preferences, and more — you can do here, simply and beautifully.

## Support

If Kitsune has been useful to you, consider supporting its development on
[GitHub Sponsors](https://github.com/sponsors/cesardonascimento). Every bit
helps keep the project going. Thank you! 💜

## Installation

Kitsune needs the `tailscale` CLI installed and `tailscaled` running:

```sh
curl -fsSL https://tailscale.com/install.sh | sh
sudo systemctl enable --now tailscaled
```

Then grab the right package for your distro from the
[Releases](https://github.com/nerdydoodles/kitsune/releases/latest) page
and install it:

**Fedora / RPM-based:**

```sh
sudo dnf install ./kitsune-*.rpm
```

**Debian / Ubuntu:**

```sh
sudo apt install ./kitsune_*.deb
```

**Any other distro (AppImage):**

```sh
chmod +x ./kitsune-x86_64.AppImage
./kitsune-x86_64.AppImage
```

**Flatpak:**

```sh
flatpak install ./kitsune.flatpak
```

## Features

Kitsune's sidebar is always on screen: your device name and a big switch to
connect or disconnect, a sun/moon button to switch between dark and light
themes, and navigation to every screen below. A slim **Terminal** bar at the
bottom of the window expands into a panel showing every `tailscale` command
Kitsune has run and its raw output — handy if you want to see exactly what's
happening under the hood.

### Status

<img src="assets/screenshots/status.png" alt="Status screen" width="700">

- Connection state, current tailnet, and this device's Tailscale IPs at a
  glance, with one-click copy
- The active exit node, if you're using one
- **Rename** this device, and see when its key expires, with a
  **Reauthenticate** button before it does
- **Log out** and a shortcut to your tailnet's **Admin console**
- Health warnings from Tailscale surfaced automatically, most with a
  one-click fix (accept routes, start the daemon, enable IP forwarding, ...)
- A ready-to-open authentication link, also as a QR code, if this device
  still needs to log in
- Tells you when `tailscaled` isn't running or isn't responding, and offers
  to start it

### Peers

<img src="assets/screenshots/peers.png" alt="Peers screen" width="700">

- Every machine on your tailnet, with live online/offline status
- IP address and operating system for each peer
- One-click **Ping**, jumping straight to Tools with the result
- Copy a peer's IP, MagicDNS name or SSH command; search, hide offline
  peers, and pin favorites to the top
- Whether each peer is reached directly or through a relay
- **Send files** with Taildrop; received files land in a folder you pick
- Peers that can act as an exit node are tagged

### Exit node

<img src="assets/screenshots/exit-node.png" alt="Exit node screen" width="700">

- Route all of this device's internet traffic through any peer that offers to
  be an exit node
- Pick **None** for a direct connection, or **Automatic** to let Tailscale
  choose the best one; the last one you used is one click away
- Mullvad exit nodes grouped by country and city, with search
- **Allow LAN access** keeps your local network reachable while an exit node
  is active
- Step-by-step guidance, with the exact command, when no peer currently
  offers to be an exit node

### Preferences

<img src="assets/screenshots/preferences.png" alt="Preferences screen" width="700">

- Accept DNS settings and subnet routes pushed from the admin console
- **Shields Up** to block unsolicited incoming connections
- Toggle the SSH server and the Tailscale web client
- Advertise this device as an exit node or subnet router
- Advanced preferences (auto-update, posture reporting, ...)
- A "?" next to anything that needs a quick explanation
- Shows the configured operator user, if any

### Accounts

<img src="assets/screenshots/accounts.png" alt="Accounts screen" width="700">

- Every account/tailnet you've logged into on this device, in one list
- **Switch** (or **Log in**) to reconnect with any other account, with a
  confirmation step first
- **Remove** forgets an account on this device entirely, also confirmed since
  it can't be undone from inside the app
- **Add account**, including on a custom control server (Headscale)
- Give accounts a nickname
- The active account is clearly marked

### Tools

<img src="assets/screenshots/tools.png" alt="Tools screen" width="700">

- **Ping** any hostname or IP on your tailnet
- **Run netcheck** to check connectivity to Tailscale's own network
- **DNS** diagnostics and lookups
- **Copy a bug report ID** for Tailscale support
- Raw output shown right below each command

### Sharing

- **Serve / Funnel**: see what this device shares on the tailnet or the
  internet, and share a local port or folder
- **Taildrive**: share folders with your tailnet

### Tailnet

- **Tailnet Lock** status, **Tailscale Services**, and the system policies
  in effect on this device

### Settings

<img src="assets/screenshots/settings.png" alt="Settings screen" width="700">

- **Start at login**, launching Kitsune minimized to the tray
- **Close button minimizes to tray** instead of quitting, where a system
  tray is available
- **Network rules** (needs NetworkManager): on untrusted Wi-Fi, connect and
  use an exit node automatically; on trusted Wi-Fi and wired networks, go
  direct. Rules only fire when the network changes, so manual changes stick
- **Notifications** for connection changes, exit node loss, expiring keys,
  health warnings, peers coming online and received files, each with its own
  toggle
- Confirm before disconnecting, and optionally disconnect when Kitsune quits
- An update notice, with one-click update where your install allows it
- Language selector (English / Português)
- An **About** card with the installed Kitsune and Tailscale versions
- A **Sponsor this project** button

### System tray

- A status line that says whether you're connected and through which exit
  node
- **This device** copies your Tailscale IP with one click
- Switch or turn off the exit node, reuse the last one, and allow LAN access
- Your pinned devices, with copy IP / MagicDNS name and send file
- Switch accounts, toggle the main preferences, open the admin console
- Middle-click connects or disconnects

## Known issues

- The system tray icon and menu (including the exit node switcher) have
  only been tested on GNOME, with the AppIndicator/KStatusNotifierItem
  extension installed. Behavior on other desktop environments and window
  managers hasn't been verified yet.
- On the Flatpak build, "minimize to tray" doesn't work: it falls back to
  Wayland, which doesn't support hiding/showing the window the way the
  other packages do over X11. The tray icon and menu themselves still work.

- Tailscale 1.88+ ships its own tray (`tailscale systray`). Running it next
  to Kitsune gives you two icons doing the same thing; Kitsune points this
  out once. To stop the official one from starting at login, run
  `systemctl --user disable --now tailscale-systray` (if it was set up with
  `tailscale configure systray --enable-startup=systemd`) or delete
  `~/.config/autostart/tailscale-systray.desktop` (`--enable-startup=freedesktop`).

## Next releases

- Localization for more languages
- Native packages for more distros
- Keyboard shortcuts for common actions (connect/disconnect, switching tabs,
  switching exit node)
