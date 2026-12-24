# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

Kitsune is a native Linux desktop GUI (Rust, `egui`/`eframe`) that wraps the
`tailscale` CLI already installed on the system. It does not reimplement the
Tailscale protocol or run a background service of its own — every action
(connect, disconnect, switch accounts, set an exit node, toggle a pref, ...)
shells out to the real `tailscale` binary and renders whatever it reports
back. The `tailscale` CLI (with `tailscaled` running) is the only external
dependency, on Linux with X11 or Wayland.

## Commands

```sh
cargo build --release        # release build, ./target/release/kitsune
cargo run                     # debug build + launch
cargo clippy                  # lint (no clippy.toml / custom lints configured)
cargo build                   # debug build, faster iteration
cargo test                    # run the unit test suite
```

Unit tests cover pure, UI-independent logic only — `tailscale.rs`'s response
parsing/sorting/filtering (`Status::peers_sorted`, `exit_node_candidates`,
`active_exit_node`, `PeerStatus::display_name`, `is_operator_permission_error`,
...), `health.rs`'s warning table (one test per literal upstream message),
the pure decision/diff functions in `notify.rs` and `network.rs`, and
`app.rs`'s locale-detection fallback. `main.rs` also has a test that scans
every `t!("...")` key in `src/` and fails if any locale lacks it. There's no meaningful way to
unit-test the immediate-mode rendering code in `ui/`/`widgets/` — verifying a
rendering change still means building and actually looking at the app (see
"Verifying a change" below). `.github/workflows/ci.yml` runs `cargo build`,
`cargo clippy`, and `cargo test` on every push to `main` and every pull
request.

---

## Architecture

### Action/Event worker thread (`app.rs`)

Every `tailscale` CLI invocation is a blocking subprocess call, so they're all
funneled through **one** background thread instead of being called from the
UI thread:

- The UI sends an `Action` (`RefreshStatus`, `SwitchProfile(id)`,
  `SetExitNode(..)`, ...) over an mpsc channel.
- `spawn_worker` runs each `Action` serially against `tailscale.rs` and sends
  back an `Event` (`Status(Result<..>)`, `ActionDone(label, Result<(), _>)`, ...).
- `KitsuneApp::tick()` (called once per frame) drains events, updates state,
  and — for any `ActionDone` — calls `refresh_all()` and turns an `Err` into
  a `last_message` banner via `friendly_action_label()`.

Serializing through one worker thread avoids firing overlapping/contradictory
`tailscale` calls (e.g. two `set` calls racing) and keeps the UI thread from
ever blocking on a subprocess.

The one exception is interactive login (`tailscale login` for "Add account",
and `tailscale up` when the current profile needs login): those block until
the user finishes signing in in the browser, possibly forever, so they run
as a killable child process (`tailscale::Interactive`) on their own thread,
tracked as `KitsuneApp::login`, and report back via `Event::LoginDone`. The
auth URL is opened once it shows up in the polled status.

The same "supervised child on its own thread" shape is used for the other
commands that never return: `tailscale::FileReceiver` (`file get --wait
--loop`, Taildrop receive) and `tailscale::IpnWatcher` (`debug watch-ipn`).
Each is started only while it's wanted, retried with a backoff if it exits,
and killed in `on_exit`. `file cp` (sending files) also runs off the worker,
since a transfer can take minutes and would stall every status poll behind it.

**Refresh model.** `IpnWatcher` streams the daemon's IPN bus notifications;
relevant ones (state, prefs, peers, health, ...) trigger an immediate,
debounced `RefreshStatus` (plus prefs/profiles when state or prefs changed).
While the watcher is healthy the timer poll slows to 20 s as a safety net;
when it isn't (unsupported CLI, daemon restart, `KITSUNE_NO_WATCH=1`) the app
falls back to polling every 2 s. Heavier reads (DNS, netcheck, Serve/Drive,
Tailnet Lock/Services/policies) load on tab open and on Refresh, never on the
poll.

`KitsuneApp` (`app.rs`) is the single source of truth threaded through as
`&mut`; there's no separate view-model layer.

### `tailscale.rs`

Thin wrapper around `tailscale <subcommand> --json` invocations, deserialized
with `serde`. This is the only module that shells out to `tailscale`. Every
call goes through `host_command` (which adds `flatpak-spawn --host` inside
Flatpak) and `run_with_timeout`; `pkexec(..)` is the one path for commands
that need root (operator grant, `update`, IP forwarding, starting
`tailscaled`).

### Other modules

- `health.rs` — maps the daemon's `Health` messages to a `Remedy` (the
  one-click fix button the Status tab shows) through one prefix table.
- `notify.rs` — desktop notifications over `org.freedesktop.Notifications`
  (the zbus `ksni` already pulls in), one toggle per `Category`, fired from
  diffs between consecutive statuses.
- `taildrop.rs` — XDG download dir and the zenity/kdialog file pickers.
- `network.rs` — NetworkManager (`nmcli`) watcher and the pure
  untrusted/trusted network rule decision.
- `official_tray.rs` — detects the official `tailscale systray` running
  alongside Kitsune's own tray.

### Rendering (`ui/`)

Immediate-mode, redrawn every frame, split by responsibility rather than one
large file:

- `ui/mod.rs` — `draw()` lays out the titlebar, sidebar, central content, any
  open confirmation modal, and the resize handles; `content()` renders the
  title/subtitle for whichever `Tab` is active and dispatches into
  `tabs::*::render`.
- `ui/chrome.rs` — window-level chrome that isn't tied to any tab: the
  custom titlebar, window control buttons, resize handles, and the
  Terminal/log panel.
- `ui/sidebar.rs` — the nav list, connection card, and theme toggle.
- `ui/modal.rs` — the confirm-switch/confirm-remove dialogs, built on one
  shared `confirm_scaffold` (scrim + centered card + Cancel/confirm button)
  that the two dialogs parameterize (title, body, confirm label, confirm
  color, and what `ModalResult` means for that dialog) instead of each
  duplicating the scrim/card/button layout.
- `ui/common.rs` — small presentational pieces reused by more than one tab:
  `banner`, `info_row`, `divider`, `empty_state`, and `toggle_row` (a labeled
  row with an optional help icon and a caller-drawn control on the right —
  Preferences' CLI-backed toggles and Settings' app-level toggles are both
  just a `toggle_row` call with a different closure), plus `card_title`,
  `section_label`, and `marker_row` (an `info_row` with a status dot before
  the value), shared by the Tools and Tailnet tabs' read-only cards, and
  `warning_alert` (a tinted, bordered callout with icon, title, body and one
  action button on the right — the shape for "something needs attention,
  here's the fix", instead of loose warning text and a button dropped into
  another card).
- `ui/tabs/*.rs` — one file per `Tab` variant, each exposing a `render(app,
  ui, palette)`. Anything used by only one tab (`peer_row`, `selectable_row`,
  `console`, `ip_rows`, the Settings tab's `sponsor_button`, ...) stays
  private to that tab's file rather than living in `common.rs` — a helper
  only earns a place in `common.rs` by actually being reused.

### Theming (`theme.rs`)

One `Palette` struct (semantic colors: `card_bg`, `text_secondary`, `success`,
`danger`, ...) computed per `Theme` (Dark/Light) and threaded through every
drawing function. `theme::apply()` also derives `egui::Visuals` from the same
`Palette` so built-in widgets (`egui::Button`, text fields) and the
hand-painted ones (`widgets/`) never drift apart.

### The component library (`widgets/`)

Every small, reusable, non-tab-specific piece of UI lives under `src/widgets/`
as one file per component — `avatar.rs`, `button.rs`, `card.rs`,
`copy_button.rs`, `help_icon.rs`, `icon.rs`, `input.rs`, `logo.rs`,
`status_dot.rs`, `switch.rs` — the same "small, single-responsibility file"
approach as the `ui/` split. `widgets/mod.rs` re-exports the simple,
single-item ones flat (`widgets::card(..)`, `widgets::toggle_switch(..)`,
`widgets::avatar(..)`, `widgets::status_dot(..)`, `widgets::help_icon(..)`,
`widgets::copy_button(..)`), while `icon`, `logo`, `button`, and `input` stay
as public submodules accessed by path (`widgets::icon::{Icon, paint}`,
`widgets::logo::{Pattern, rgba}`, `widgets::button::primary`,
`widgets::input::text`) since each has more than one export or reads better
with the module name attached as context.

- **`widgets::button::primary`** is the one deliberate exception to "just use
  `egui::Button`" — a solid-fill colored button for a screen's one
  primary/destructive action, used by `ui/modal.rs`'s confirm dialogs.
- **`widgets::input::text`** is a single-line `TextEdit` preset (hint/width/
  padding), currently used by the Tools tab's ping field.
- **`widgets/icon.rs`** glyphs come from the Phosphor icon font
  (`egui-phosphor`), registered under its own dedicated font family — see
  "The Phosphor font family must stay separate" under Known pitfalls. Each
  `Icon` variant maps to a glyph constant; `icon::paint` just draws it as
  centered text at the given size/color, no asset loaded at runtime. To add
  a new icon: find the right glyph name under `egui_phosphor::regular`
  (consistent "regular"/outline weight) and add an `Icon` match arm.
- **`widgets/logo.rs`** — the window icon, tray icon, and titlebar mark are
  all one function: `logo::rgba(size, color, pattern) -> Vec<u8>`, a
  straight-alpha RGBA8 buffer. It rasterizes one of two SVG files embedded at
  compile time via `include_str!` (`assets/kitsune-symbolic.svg` for
  `Pattern::Signature`, `assets/kitsune-offline-symbolic.svg` for
  `Pattern::Muted`, the dimmed "disconnected" tray state) using `resvg`, then
  recolors every pixel to the caller's `color` using only the rendered alpha
  channel as a coverage mask — callers want one arbitrary solid color (the
  purple accent, or tray-icon near-white), not whatever's baked into the
  SVG's own `fill`.
- **`avatar.rs`, `card.rs`, `copy_button.rs`, `help_icon.rs`, `status_dot.rs`,
  `switch.rs`** hand-paint their shapes with raw `egui::Painter` calls, since
  none of them are glyphs an icon font has.

### Internationalization (`locales/`)

UI copy is translated via `rust-i18n`, declared once with
`rust_i18n::i18n!("locales", fallback = "en")` in `main.rs`. Every
Kitsune-authored string goes through `rust_i18n::t!("namespace.key")`, which
pulls from `locales/en.yml` / `locales/pt-BR.yml` (one file per locale —
see "i18n file format" under Known pitfalls). Namespaces follow the
screen/module they belong to (`nav.*`, `status.*`, `settings.*`, `modal.*`,
`tray.*`, `errors.*`, ...).

The active locale is `rust_i18n`'s own global (`rust_i18n::locale()` /
`set_locale()`), backed by an `ArcSwap` — a real cross-thread atomic, which
matters because the system tray's menu runs on its own `ksni` thread and
needs to see locale changes made from the UI thread. It's persisted via
`eframe::Storage` the same way `theme` is, detected on first run from
`$LC_ALL`/`$LANG` (falls back to `en` unless the locale starts with "pt"),
and overridable from an `egui::ComboBox` in the Settings tab.

---

## Implementation patterns

Conventions to follow when extending the code, not just describing what's
already there.

**Code comments: keep them rare, and mark the ones that matter.** Default to
no comments at all — well-named identifiers should carry the "what". When a
comment is genuinely load-bearing (a hidden constraint, a workaround for a
specific upstream bug, behavior that would surprise a reader), prefix it with
`// !` (or `# !` in TOML/YAML) so it's grep-able and visually distinct from
an explanatory aside. Every comment currently in this codebase follows that
rule — if you're tempted to write a comment that doesn't start with `! `,
ask whether it should exist at all, or whether the thing it explains belongs
in this file instead.

**A struct field only needs to exist if something reads it.** `serde`
ignores JSON keys it has no field for, so there's no cost to leaving a
`tailscale.rs` response field out until a feature actually needs it. Don't
add fields "in case a future feature wants them" — `rustc`'s own dead-code
warnings will flag them, and they'll just get removed later anyway.

**i18n: do translate, don't translate.** Translate every string Kitsune
itself puts on screen — labels, titles, subtitles, help text, modal copy,
tray menu items. Do **not** translate dynamic tailnet data (account emails,
hostnames, IPs, tailnet names — they're identifiers, not ours to localize)
or raw error text returned by the `tailscale`/`tailscaled` binary itself.
`tailscale.rs`'s `is_operator_permission_error` pattern-matches the daemon's
actual English output, which must keep matching regardless of UI locale.
"Tailnet" itself stays an untranslated loanword even in the Portuguese file.

**Adding a new CLI-backed action:** add the CLI wrapper in `tailscale.rs`, a
new `Action` variant + its match arm in `spawn_worker` (`app.rs`), a
`friendly_action_label` entry for its failure banner, and a
`success_message` entry for its success banner — every user-triggered
action reports its outcome either way (success banners auto-dismiss after
a few seconds, errors stay until closed). Pref toggles go through
`Event::PrefDone` and `pref_success_message` instead, which names the pref
and its new state.

**Adding a new tab:** add a `Tab` variant in `app.rs`, a `tabs/<name>.rs`
with a `render` function, a `mod` line in `tabs/mod.rs`, a title/subtitle arm
in `ui/mod.rs`'s `content()`, and a `nav_item(...)` call in
`sidebar::render`.

**Adding a new color:** add a field to `Palette` and both `dark()`/`light()`
constructors in `theme.rs` — not a one-off `Color32::from_rgb(..)` at the
call site.

**Adding a new language:** add `locales/<code>.yml` with every existing key,
and add the `(code, display_name)` pair to `SUPPORTED_LOCALES` in `app.rs`.

**Adding a new string:** add the key to *every* locale file, not just
`en.yml` — a missing key renders as the raw key name, not a silent fallback.
Mind the nesting: a key indented under the wrong section is just as missing
(a merge once moved a block of `settings.*` keys under `notifications:`).
`main.rs`'s `every_translated_key_exists_in_every_locale` test catches both.

**Test fixtures and screenshots use example data only** (`example.com`,
`100.64.0.x`, `203.0.113.x`, `2001:db8::`, made-up hostnames) — never output
captured from a real machine. The repo is public; real public IPs, tailnet
names, hostnames, keys, emails or Wi-Fi names must not land in it, not even
in a commit that's later fixed.

**Adding a new widget:** decide between a flat re-export
(`widgets::thing(..)`) and a public submodule (`widgets::thing::Thing`)
by the same logic already used in `widgets/mod.rs` — a submodule earns its
own path when it has more than one export or reads better with the module
name attached as context. Don't copy whichever existing widget is closest
without checking which style actually fits.

---

## Interface patterns

This app has a deliberate, consistent visual language (dark/light Proton-ish
palette, purple accent, card-based layout, Inter typeface). Most UI rework in
this repo has come from either breaking that consistency or from introducing
a hand-painted shape that looked fine in code but wrong on screen. Keep these
in mind before touching anything under `ui/` or `widgets/`:

- **Status and capability markers are both a dot + label, never a bordered
  pill.** The app's one consistent way to show "this is the current/online/
  active one" — or a capability like "this peer can be an exit node" — is
  `widgets::status_dot` next to a plain text label (see peer rows in
  `ui/tabs/peers.rs`, and the Accounts tab's "Active" marker). Don't invent a
  new badge shape for a new tag; reuse this pattern. (A solid-fill pill badge
  for the "exit node" tag was tried and dropped — it was the only
  rounded-rect in the app not using the same 6–12 corner radius as every
  button/card/nav item, and read as a loud one-off button rather than a tag.)
- **`palette.accent` is spent carefully.** It's already load-bearing for the
  selected nav item, the Connect switch, and primary modal buttons. Don't
  reach for it for a new one-off badge/highlight next to an avatar or list
  row — it reads as noise, not as a distinct signal, when it's already doing
  that much work elsewhere on screen. A fixed brand color (like the pink used
  for the sponsor heart) is fine for something that's deliberately *not*
  supposed to look like the app's own accent.
- **Destructive actions get a confirmation modal with a danger-colored
  primary button** — call `ui/modal.rs`'s shared `confirm_scaffold` with
  `palette.danger` as the confirm color (see `confirm_remove_modal`) instead
  of writing a new scrim+card dialog. Reversible actions (switching an
  account) pass `palette.accent` instead (see `confirm_switch_modal`).
- **An element that must stay visible regardless of scroll position** goes
  *outside* the `egui::ScrollArea`, as its own
  `egui::TopBottomPanel::...::show_inside(ui, ...)` call in the parent panel
  — not inside the scrollable content with a hope that there's always room
  for it.
- **Reuse the real stock widget for the role something plays, don't
  hand-paint an approximation of it.** A secondary button (same role as
  "Log out", "Cancel", "Switch", "Admin console", "Sponsor this project")
  should be a real `egui::Button`/`ui.button` — it gets its look (fill,
  border, hover/press feedback, padding) for free from the `egui::Visuals`
  `theme::apply()` sets up, which a bespoke painted rect can only ever
  approximate. A screen's one primary/destructive action that genuinely
  needs a solid color (not the default theme look) is
  `widgets::button::primary(ui, palette, label, color)` — don't hand-roll
  another colored-button `LayoutJob`/`.fill(..)` construction next to it.
  If a label needs an icon mixed in, build an `egui::text::LayoutJob` with
  one section per color/font (icon glyph + `theme::family_phosphor()`,
  label text + its usual family) and pass that `impl Into<WidgetText>` to
  `egui::Button::new`; see `sponsor_button` in `ui/tabs/settings.rs`. Give
  an icon+label pairing like that an explicit gap via the text section's
  `leading_space` (`LayoutJob::append`'s second argument) — a literal
  leading space character in the label string is at the mercy of that
  font's own space-glyph width and isn't a reliable gap on its own.
  (A `ui.hyperlink`-style plain-text link, `palette.accent` + underline only
  on hover, is the right shape for something that's explicitly *not* meant
  to look like a boxed button — just don't reach for it as a substitute for
  a secondary button that's living somewhere a button actually fits.)
- **Need a new icon? Look for it in `egui_phosphor::regular` first** — don't
  hand-paint a new one. Hand-painting is still how the rest of `widgets/`
  draws its custom pieces (toggle switch, status dot, avatar, card frame,
  ...), and if you do add a new hand-painted shape there: build it from
  simple convex primitives (circles, triangles, rects), not a single stroked
  path with a sharp/near-zero-degree angle in it — a stroked closed path's
  line-join can spike badly at a sharp corner at icon scale.
- **A reference screenshot (from this app, another app, or a mockup) is
  inspiration, not a spec to replicate pixel-for-pixel.** When asked to match
  a screenshot's *idea* (e.g. "a pink heart sponsor button"), adapt it into
  this app's existing component vocabulary (card frame, icon/label spacing,
  palette) rather than copying its exact colors/shape/background. If it's
  genuinely unclear whether literal fidelity is wanted, ask.
- **No new runtime asset files.** The Inter font files are embedded via
  `include_bytes!` at compile time (`theme::install_fonts`), and the Phosphor
  icon glyphs are compiled into the `egui-phosphor` crate the same way.
  Adding an image/SVG asset that's loaded and decoded at runtime would be a
  new pattern for this codebase — avoid it; an icon belongs in
  `egui_phosphor::regular` or, failing that, hand-painted in `widgets/`.

---

## Known pitfalls

Non-obvious bugs and constraints that have already been hit once. Each one
has a `// !`-marked comment at its actual call site — this section is the
narrative version, for orientation before you go looking.

- **`tailscale status --json` sends explicit `null`s, not just missing
  keys.** A half-known peer (seen right after adding a new account) arrives
  with `"ID": ""` and `"TailscaleIPs": null`; `#[serde(default)]` alone
  doesn't cover `null`, and one such field failed the *whole* status parse,
  leaving the app stuck on "Loading status..." while actually connected.
  List/map fields use `deserialize_with = "null_as_default"`, and
  `peers_sorted` drops peers with an empty `ID`.
- **The operator permission is per account.** `OperatorUser` lives in each
  profile's prefs, so a freshly added account can't be driven without sudo
  until it's granted again. The Status tab shows an explanatory card
  (`KitsuneApp::operator_prompt_user`) whenever the active account lacks it,
  rather than waiting for the first action to fail with "Access denied".
- **The Phosphor font family must stay separate.** `widgets/icon.rs`'s
  glyphs are registered under their own dedicated family,
  `theme::family_phosphor()` — deliberately *not* merged as a fallback into
  `FontFamily::Proportional`, which is what `egui_phosphor::add_to_fonts`
  (the crate's own suggested setup) does. Two real bugs came from trying
  that the "normal" way, both only visible at runtime, not at compile time:
  Phosphor first in the fallback chain corrupted *all* text that fell back
  to Inter in that family (very different font metrics); Inter first (the
  crate's default order) silently rendered Inter's own unrelated glyphs for
  icons whose codepoints Inter's TTF happens to squat on in the Private Use
  Area. A dedicated family sidesteps both. Any inline icon usage (e.g. mixed
  into a button's label via a `LayoutJob`) must request
  `theme::family_phosphor()` explicitly, not `FontFamily::Proportional`.
- **`egui-phosphor` is pinned to `"0.7"`.** Later releases track egui 0.36+,
  which isn't source-compatible with the `egui = "0.29"` this app is on —
  bumping it means bumping `egui`/`eframe` too, not just the icon crate.
- **winit is forced onto X11, but only when `$DISPLAY` is actually set**
  (`main.rs`'s `event_loop_builder`). winit's native-Wayland backend doesn't
  implement `Window::set_visible`/`focus_window`, which breaks
  minimize-to-tray, so X11 (via XWayland, present on virtually every
  desktop) is preferred when available. Forcing it unconditionally crashes
  outright (`XOpenDisplayFailed`) on hosts with no X server at all --
  increasingly common on Wayland-only compositors, and hit in practice on a
  Flatpak install where the sandbox's X11 socket wasn't bridged to a
  working X server. The `$DISPLAY` check falls back to winit's own
  platform detection (Wayland) on those hosts, so the app still opens;
  minimize-to-tray just may not fully work there.
- **eframe always shows the window after first paint**, regardless of the
  initial visibility setting passed in. `app.rs` counts down a few frames
  after startup before hiding it again, so `--start-minimized` actually
  starts hidden.
- **The tray's restore signal can't call `ctx.send_viewport_cmd` directly.**
  `tray.rs` runs on its own `ksni` thread; it hands off to `App::update` via
  a channel (`restore_tx`) instead, because a direct cross-thread viewport
  command is unreliable in practice.
- **Tray labels built from tailnet data must go through `tray::escape`.**
  dbusmenu reads a single `_` as a mnemonic marker and drops it, so
  `my_host` rendered as "myhost". Hostnames, account names and exit nodes
  all need `_` doubled.
- **The tray menu keeps one shape; items are disabled, not hidden.** A
  structural change (items added or removed) makes `ksni` re-export the
  whole layout with new ids, and GNOME's AppIndicator then fails to open
  submenus. Only the Accounts submenu and the operator line come and go.
  The tray also stays `Status::Active` -- Waybar hides `Passive` items.
- **egui's drag/pointer state needs a manual reset after a window-manager
  drag or resize.** `ui/chrome.rs` does this right after handing a
  drag/resize off to the window manager — without it, the next click
  anywhere in the app is silently swallowed.
- **i18n file format: `_version: 1`, not `_version: 2`.** `locales/*.yml` is
  one file per locale holding every key for that locale. Don't confuse this
  with rust-i18n's `_version: 2` layout (a single file holding every locale
  per key) — the two are not interchangeable, and the parser silently
  misfiles strings if the header doesn't match the actual layout.
- **`cargo deb` run locally here always produces an empty `Depends:`
  field.** Its automatic shared-library dependency detection needs
  `dpkg-shlibdeps` (from `dpkg-dev`), which the CI runner's `ubuntu-latest`
  image has but this Fedora dev machine doesn't. Expected, not a bug to
  chase on this machine.
- **`cargo-deb`'s long description comes from `README.md` by default**,
  which pulls in raw Markdown/HTML (badges, headings) unsuitable for a
  `.deb` control file — overridden with an explicit `extended-description`
  in `[package.metadata.deb]` instead. `cargo generate-rpm` doesn't have
  this problem; it just uses `description` as-is.
- **AppImage must exclude the display stack from auto-bundling.**
  `cargo-appimage`'s `auto_link = true` would otherwise bundle whatever
  Mesa/Wayland version the *CI runner* has — usually older than the *user's*
  — and the bundled copy shadows the host's newer one (AppImage puts
  `$APPDIR/usr/lib` first on `LD_LIBRARY_PATH`), crashing with `undefined
  symbol: wl_fixes_interface` or similar on newer Wayland sessions.
  `auto_link_exclude_list` in `[package.metadata.appimage]` excludes
  Wayland, X11/xcb, EGL/GL, gbm, and drm. Every other desktop-GUI AppImage
  hits this same class of bug; the fix is always the same
  exclude-the-display-stack approach, nothing egui/eframe-specific.
- **AppImage's "AppStream upstream metadata is missing" annotation can't
  be fully silenced, and that's expected.** `cargo-appimage` always writes
  the AppDir's desktop file as the literal filename `cargo-appimage.desktop`
  (hardcoded in its own source, regardless of the app's real name), and
  `appimagetool`'s own *presence* check for metainfo looks for a file named
  to match that exact desktop-file basename
  (`usr/share/metainfo/cargo-appimage.appdata.xml`) — but `appstreamcli`'s
  actual *validation* of that file separately requires the component `<id>`
  to be reverse-DNS *and* the filename to match the `<id>` (not the literal
  "cargo-appimage" the first check wants). Those two requirements are
  mutually exclusive: `packaging/appimage/usr/share/metainfo/` is named
  `com.nerdydoodles.Kitsune.appdata.xml` to satisfy the validator (which
  actually blocks the build if it fails), at the cost of
  `appimagetool`'s naive presence check still printing its "metadata is
  missing" annotation even though the file is there and valid. Don't try to
  rename it back to satisfy that annotation -- it reintroduces the
  `cid-desktopapp-is-not-rdns` validation failure, which actually breaks
  the build.
- **Every CLI call has a deadline.** `run()` kills the child after 10 s (30 s
  for up/down/switch/logout/ping/netcheck) and fails with `TimedOut`. Without
  it a hung `tailscaled` froze the serial worker, and every later action and
  refresh queued behind it forever.
- **A stopped daemon is recognized by its error text**
  (`is_daemon_unreachable`: "failed to connect to local Tailscale daemon" /
  "failed to connect to local tailscaled"). The Status tab then offers to
  start it instead of showing a stale status.
- **Health warnings are plain English text, matched by literal prefix.**
  `health.rs` keeps the prefixes in one table with a test per message copied
  from upstream source, so a reworded message fails CI instead of silently
  losing its fix button. Like `is_operator_permission_error`, these must
  keep matching regardless of UI locale.
- **Prefs come from `tailscale get --json`, except the control server.**
  `get --json` (1.102.1+) uses the `set` flag names as keys; older daemons
  fall back to `debug prefs` via serde aliases. `get` doesn't report
  `ControlURL`, so that one field always comes from `debug prefs`.
- **A bare `tailscale up` keeps the profile's control server, but `up` with
  any flag resets it** and fails on Headscale accounts with "can't change
  --login-server without --force-reauth". Every flagged `up` must repeat
  `Prefs::login_server_arg()`.
- **`debug watch-ipn` prints pretty-printed JSON objects back to back**, not
  one per line, so it's read with `serde_json`'s streaming deserializer. It's
  an unstable `debug` subcommand — polling stays as the fallback.
- **Editing only a `locales/*.yml` file may not trigger a rebuild.** The
  strings are embedded at compile time; `touch src/main.rs` before
  `cargo test`/`cargo run` if a locale change doesn't show up.
- **Flatpak's sandbox doesn't fit "just shell out to the host's `tailscale`"
  for free.** See "Flatpak" under Release & packaging for how each piece
  (subprocess calls, the tray, autostart, opening URLs) was adapted.

---

## Release & packaging

### Local packaging commands

```sh
cargo install cargo-generate-rpm
cargo build --release
cargo generate-rpm             # reads [package.metadata.generate-rpm] in Cargo.toml

cargo install cargo-deb
cargo build --release
cargo deb                      # reads [package.metadata.deb] in Cargo.toml

cargo install cargo-appimage
cargo appimage --release       # reads [package.metadata.appimage] in Cargo.toml

flatpak-builder --user --install-deps-from=flathub --force-clean \
  --repo=flatpak-repo flatpak-build packaging/flatpak/com.nerdydoodles.Kitsune.yml
```

`.github/workflows/release.yml` builds a tarball, an RPM, a DEB, an AppImage,
and a Flatpak bundle, and publishes all five on every `v*.*.*` tag push. The
RPM/DEB/AppImage `[package.metadata.*]` asset lists in `Cargo.toml` are kept
in sync by hand (same files, same destinations) since each packaging tool
defines its own format and none of them reads another's.

CI needs `appimagetool` downloaded manually (not a cargo tool) and
`APPIMAGE_EXTRACT_AND_RUN=1` set, since GitHub's runner doesn't guarantee
FUSE is usable for AppImage's own self-mount step.

### Flatpak

The one format whose sandbox doesn't fit this app's "just shell out to the
host's `tailscale`" architecture for free. Implemented via
`flatpak-spawn --host` rather than a blanket `--filesystem=host` permission —
the narrower, Flathub-accepted pattern other "wraps a host tool" Flatpak
apps use:

- `tailscale.rs`'s `host_command(bin)` wraps every subprocess call (`run()`,
  `is_installed()`, and the one `pkexec` call site) in `flatpak-spawn --host
  --` when `$FLATPAK_ID` is set, and calls the binary directly otherwise.
- `tray.rs`'s `spawn()` calls `tray.disable_dbus_name(in_flatpak).spawn()` —
  `ksni`'s own builder method for sandboxed environments, since a Flatpak
  sandbox can't own the tray's usual well-known D-Bus name. Still needs
  `--talk-name=org.kde.StatusNotifierWatcher` in `finish-args` either way.
- "Start at login" (`autostart.rs`) needed no source change — it already
  reads `$XDG_CONFIG_HOME`/`$HOME` rather than a hardcoded path, and the
  manifest's `--filesystem=xdg-config/autostart:create` permission remaps
  that one subpath back to the real host location.
- Opening URLs (the `open` crate) needed no finish-arg or code change — its
  fallback chain reaches `gio open`, which is portal-aware and doesn't need
  a `--talk-name` the way a raw D-Bus name does.
- `build-options.build-args: [--share=network]` lets `cargo build` fetch
  crates.io dependencies during the sandboxed build. This is deliberately
  **not** Flathub-eligible (official submission requires a fully offline
  build via a vendored `cargo-sources.json`) but is fine for this project's
  actual distribution model: a self-distributed `.flatpak` bundle downloaded
  from GitHub Releases, same as the RPM/DEB/AppImage. Revisit with the
  vendored-sources approach if this ever gets submitted to Flathub.

### Versioning and releases

The version in `Cargo.toml` (`[package].version`) is the source of truth —
bump it before tagging a release. `.github/workflows/release.yml` triggers
on `v*.*.*` tag pushes, so the tag should match the bumped version
(`vX.Y.Z`).

### Commit and branch workflow

Starting at v1.0.0, changes land via feature branch + pull request + review,
not direct commits to `main`. (Everything before v1.0.0 was squashed into one
release commit, so the direct-to-`main` history before that point doesn't
reflect this policy — it predates it.)

### Backlog on the board

The backlog is the board built into the repo's Issues tab: each issue's
planning status (Backlog, Todo, In progress, In review, Done) is its column,
and every card is an issue. Cards are written in English (public repo).

- Every task, idea or fix the maintainer asks for goes on the board right
  away, even if it's about to be done. Labels `P0`–`P3` carry its priority.
- Starting a card moves it to **In progress**. Anything blocked on the
  maintainer gets the `waiting on you` label (the board has no column for
  that). When its PR is up, the PR says `Closes #n` and the card moves to
  **In review**, still open. Only the maintainer approves, after testing:
  merging the PR closes the issue and moves it to **Done**. Things with
  nothing to test (docs, cleanup) can be closed directly.
- Status changes go through the GraphQL `setIssueStatus` mutation
  (`gh api graphql`), with the ids from `repository.planningStatuses`.
- Read the board before proposing what to do next.
- **Cards carry their context**, following `.github/ISSUE_TEMPLATE/card.md`:
  *What to do* (what it is, where it shows up, what's decided, where it came
  from, with links, and for features the user pain and reports behind it),
  *What to review* (filled in when In review) and *What to unblock* (filled
  in with `waiting on you`). On top, a *TL;DR* only while In review or
  `waiting on you`: what the maintainer needs to do now, in up to three
  lines, removed once the card moves again. Keep it short enough to
  remember the subject months later; say what isn't known.
- Releases happen only after the maintainer approves what's in review.

---

## Verifying a change

There's no working click-automation for this app in this environment
(`xdotool` clicks don't reach the window), so a change that needs navigating to a specific tab
or triggering a specific state still needs the user to drive it and look.
But a *visual* check of whatever's already reachable (sidebar, the default
tab, anything a running instance already shows) doesn't need that: this
environment has a real X11 display, and the running window can be
screenshotted in isolation — without capturing the rest of the desktop —
like this:

```sh
cargo build --release && ./target/release/kitsune &   # launch
xprop -root _NET_CLIENT_LIST                           # list window ids
xprop -id <id> WM_CLASS                                # find the one named "kitsune"
import -window <id> /path/to/scratchpad/check.png       # screenshot just that window
```

To see a state your real tailnet doesn't have (daemon stopped, health
warnings, Mullvad nodes, a pending login, ...) without touching the real
daemon, put a fake `tailscale` script first on `PATH` that prints canned
example JSON for the subcommands the app calls, and point `XDG_DATA_HOME`/
`XDG_CONFIG_HOME` at a scratch folder so the app's saved settings stay
untouched. To screenshot a tab other than Status, temporarily make the app
start on it (the `tab:` field in `KitsuneApp::new`) and revert that before
committing.

The tray menu can't be screenshotted open, but it can be read and clicked
over D-Bus, which also works while the window is hidden. Find the tray's
bus name with `busctl --user list | grep StatusNotifierItem-<pid>`, then
`busctl --user --json=short call -- <name> /MenuBar com.canonical.dbusmenu
GetLayout iias 0 -1 0` dumps the menu (labels, `toggle-state`, `enabled`)
and `... com.canonical.dbusmenu Event isvu <id> clicked i 0 0` clicks an
item; `org.kde.StatusNotifierItem SecondaryActivate ii 0 0` on
`/StatusNotifierItem` is a middle click. With a fake `tailscale` that logs
its arguments, that verifies what each item actually runs.

Use this before reporting a visual change as done, not instead of launching
the app — font/rendering bugs in particular (wrong glyph, wrong font
fallback) are very easy to get backwards-compatible-looking in code review
and only show up on an actual render. When a change needs a tab or state the
default view doesn't show, say so explicitly and ask the user to glance at
it, rather than claiming a screenshot-based check covered it.
