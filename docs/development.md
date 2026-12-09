# Developing Orbit

## Building and testing

```sh
cargo build --release
cargo test
./install.sh            # installs into ~/.local
sudo ./install.sh /usr  # or system wide
```

Rust 1.93 or newer is needed, as libcosmic asks.

Among the tests, `src/app/smoke.rs` and `src/settings/smoke.rs` build and
draw every view with no display, in the software renderer the panel runs the
applet with: each card (and the moves of its demo), page, layout, tile style,
the panel's button, the desktop's stacks and their editor, every page of the
settings window. A view that an update of libcosmic or iced breaks panics
there. To look at what they draw, keep the pictures:

```sh
ORBIT_SHOTS=/tmp/orbit-shots cargo test smoke
```

A test is a preview (see Screenshots below): what it shows is made up, the
settings are the defaults, and nothing of yours is read, started or saved.

## Where things are

| File | What it does |
|------|--------------|
| `src/app.rs` | the applet: its state and messages, the panel button, popup layouts, tiles |
| `src/app/cards.rs` | the popup's cards |
| `src/app/desktop_widgets.rs` | desktop widget stack surfaces, GPU `StackBoard` layout editor and layer reconciliation |
| `src/app/pages.rs` | the pages behind the tiles' arrows, the password prompt |
| `src/app/search.rs` | popup search, accented folding, and settings hits |
| `src/settings.rs` | the settings window: its pages, categorized card picker, profiles, desktop widgets, scenes and export/import |
| `src/profiles.rs` | built-in starter layouts and saved Popup/Desktop profiles |
| `src/recent_files.rs` | strictly offline recent user files scanner (XDG user dirs and `recently-used.xbel`) |
| `src/widgets.rs` | `--widgets` desktop daemon entrypoint, D-Bus IPC, COSMIC panel/dock safe insets and edge snapping |
| `src/calc.rs` | inline calculator, base conversion, and unit converter in popup search |
| `src/autoscene.rs` | automatic scene trigger evaluation (time, camera, meetings, battery, Wi-Fi) |
| `src/alarms.rs` | named timers, daily/weekday alarms, and next-ring calculation |
| `src/checklist.rs` | note checklist parsing, completion counts, and toggling |
| `src/script.rs` | custom script card command execution and JSON/text parsing |
| `src/capture.rs` | screen recording (`gpu-screen-recorder`) and color picker |
| `src/phone.rs` | KDE Connect phone status, battery, ringing, and notifications |
| `src/air.rs` | Open-Meteo air quality and pollen readings and alerts |
| `src/weather_alerts.rs` | upcoming precipitation, hail, and ice weather alerts |
| `src/moon.rs` | moon phase calculation and illumination |
| `src/sky.rs`, `src/tilefx.rs`, `src/flourish.rs` | animated card backdrops, tile ripple effects, and visual flourishes |
| `src/shift.rs`, `src/shortcut.rs` | layout-preserving slide animation widget; `--toggle` IPC |
| `src/sys.rs` | NetworkManager (incl. DNS, details, hotspot), BlueZ, UPower, power profiles, brightness, drives, the user, change signals |
| `src/agent.rs` | NetworkManager secret agent and keyring access |
| `src/audio.rs` | volume, outputs, microphone and camera use |
| `src/media.rs` | MPRIS player, cover art, seeking |
| `src/calendar.rs` | Evolution Data Server events, adding events |
| `src/tasks.rs` | Evolution Data Server to-dos |
| `src/weather.rs` | Open-Meteo weather and place search |
| `src/notifications.rs` | the notification center's feed and history |
| `src/system.rs` | processor, memory and network use |
| `src/ddc.rs` | external monitors' brightness over DDC/CI |
| `src/displays.rs` | displays through cosmic-randr |
| `src/usage.rs` | the AI coding assistants' usage limits (Claude Code, Codex, Antigravity), their forecast and history |
| `src/frost.rs` | the popup's blur asked for behind its surfaces only |
| `src/dev.rs` | SSH hosts, listening ports, the busiest processes, libvirt's machines |
| `src/services.rs` | systemd's services through systemctl, and their journal |
| `src/docker.rs` | Docker's Compose stacks and containers, their logs and shells |
| `src/keyboard.rs` | the keyboard layouts set, and their names |
| `src/workspaces.rs` | tiling and the keyboard layout in use, from the compositor |
| `src/desktop.rs` | accessibility, touchpad, keep awake, tiling, Game Mode, notifications sent |
| `src/pomodoro.rs` | the pomodoro timer |
| `src/updates.rs` | counting updates |
| `src/config.rs` | saved preferences, your tiles and note, COSMIC settings |
| `src/check.rs` | `--check`: what Orbit finds on this system |
| `src/headless.rs` | tests only: a view drawn with no display, and its picture |
| `src/i18n.rs` | loading translations, date formats |
| `src/icons.rs`, `src/style.rs` | drawn icons and QR codes; tile and button styles |
| `src/swipe.rs` | lets sideways swipes reach sideways lists inside the popup |
| `src/host.rs`, `src/bus.rs` | host programs and files (from a Flatpak too); shared D-Bus connections |
| `i18n/<language>/cosmic_ext_applet_orbit.ftl` | the words, one file per language |

Orbit listens to NetworkManager, BlueZ, UPower, power-profiles-daemon,
PipeWire, the compositor and COSMIC's own settings, so changes made anywhere
else show up at once.

Connections whose password is stored "for this user only" (agent-owned) can
only connect while a NetworkManager secret agent answers for them. COSMIC
Settings is one, but only while it's open. Orbit registers as a secret agent
itself: it looks the password up in the keyring (Secret Service), unlocking it
with the keyring's own dialog if needed, and otherwise asks in the popup. Only
NetworkManager itself may ask Orbit for secrets; other callers are refused.

## Flatpak

```sh
flatpak install --user flathub org.flatpak.Builder org.freedesktop.Sdk//25.08 \
    org.freedesktop.Sdk.Extension.rust-stable//25.08 com.system76.Cosmic.BaseApp//stable
flatpak run org.flatpak.Builder --user --install --force-clean \
    flatpak/build flatpak/local.json
```

`flatpak/local.json` builds the working tree, fetching crates as it builds.
`flatpak/io.github.danielhanzs.CosmicExtAppletOrbit.json` is the manifest
for the COSMIC Flatpak repository: it builds the release tag offline, from
`flatpak/cargo-sources.json`, which `flatpak/generate-sources.sh` makes from
`Cargo.lock`.

In the sandbox Orbit runs `wpctl`, `pactl`, `curl`, `cosmic-randr`,
`ddcutil`, `cosmic-settings`… on the host through `flatpak-spawn --host`,
as COSMIC applets in Flatpak do.

## Debug logging

Set `RUST_LOG=cosmic_ext_applet_orbit=debug` in the environment the panel
starts with, then follow the log:

```sh
journalctl --user -f | grep CosmicExtAppletOrbit
```

## Screenshots

`ORBIT_PREVIEW` starts Orbit with its popup open by itself, set for that run
only (nothing is saved), framed in magenta to cut it out of a screenshot:

```sh
LC_ALL=en_GB.UTF-8 ORBIT_PREVIEW=dropdown,islands,calendar,weather ./target/release/cosmic-ext-applet-orbit
```

Nothing of your own shows in a preview (its screenshots go public) unless
`user` is among the options: not your name and picture, what plays, your
notifications, to-dos, note, events' names, the apps using the camera or
microphone, or processes (a few made up instead), nor where you live (the
weather is Vienna's); the AI usage, the to-dos, the services, the SSH hosts
and the apps in the mixer are made up too.

Options:
- layout: `dropdown`, `side`, `fullscreen`; `islands`, `single`; `1`, `2`,
  `3` (columns); `medium`, `low` (tile styles); `compact` (the cards not
  pinned under "More"), `more` (that, with what's under it shown)
- cards open or added: `calendar`, `weather`, `audio`, `system`, `tasks`,
  `clocks`, `notes`, `docker` (its first stack open), `services`, `ssh`,
  `ports`, `vms`, `usage`;
  `find:<text>` searches the services card for that
- `weeks`: the calendar's week of the year and week numbers; `weekends`:
  its Saturdays and Sundays in red; `left`: the AI usage card showing what's
  left; `history`: its last 24 hours as curves; `dense`: tight spacing; `calm`: reduced animations;
  `panel`, `zipper`, `diagonal`, `columns`: how the cards come in; `spring`: with a bounce
- a page: `displays`, `network`, `bluetooth-page`, `keepawake`
- `demo:<card>` (`demo:tasks`, `demo:calendar`, …): that card alone, in a
  frame as tall as the screen allows, and a hand's moves played on it once
  the popup is open (see below)

`ORBIT_MONTH=1`…`12` shows that month's picture behind the calendar's head
(snow in January, hearts in February, … shooting stars in August), whatever
the date.

The settings window is its own: `cosmic-ext-applet-orbit --settings [page]`,
where the page is `tiles` or a card's name (`weather`, `clocks`, `usage`,
`controls`).
With `ORBIT_PREVIEW` set (to anything), it shows its page alone, without the
side bar, in a magenta line to cut it out by; click it first, so no other
window covers part of it.
- `user`: your name and picture in the header

### Animated card demos

The `.gif` (GitHub `README.md`) and `.webp` (`site/index.html`) of each card
show it alone and at work: `ORBIT_PREVIEW=…,demo:<card>` opens the popup with
that card only and plays on it what a hand would do (a note typed and ticked,
months turned, a stack opened), from made-up data. The moves are in
`src/app/demo.rs`, as the card's own messages, so a clip shows what a click
does; only ones that stay in the applet or that the next move undoes (do not
disturb, keeping awake): nothing of yours is started, stopped, sent or
written.

```sh
cargo build --release
./scripts/record-demos.sh capture            # every card; or: capture notes calendar
```

`capture` needs no recorder: it takes `cosmic-screenshot`s of each demo
fifteen times a second, cuts them to the card (found by the magenta frame,
then by what isn't background) and writes `data/demos/*.{gif,webp}`. It uses
`ffmpeg`, or the one in Kooha's Flatpak (`io.github.seadve.Kooha`). Leave the
mouse and keyboard alone meanwhile: a click closes a popup. About a minute a
card.

For what isn't a card's demo (the desktop widgets), record with Kooha:

```sh
./scripts/record-demos.sh record                  # plays each card while Kooha records WebM
./scripts/record-demos.sh build ~/Videos/*.webm   # auto-crops & generates data/demos/*.{gif,webp}
./scripts/record-demos.sh convert ~/Videos/stack.webm desktop_stacks --no-crop --start 1 --duration 6
```

Each of these syncs the demo galleries in `README.md` and `site/index.html`.

## Releasing

```sh
./release.sh 0.8.0 "What changed, in a sentence or two."
./release.sh --dry-run 0.8.0 "..."   # shows what it would do, changes nothing
FLATPAK_BRANCH=cosmic-ext-applet-orbit-v0.7.0 ./release.sh 0.8.0 "..."   # updates that open pull request
```

Bumps the version (Cargo, AppStream metainfo with the notes, the Flatpak
manifest), regenerates `flatpak/cargo-sources.json`, runs the tests, commits,
tags and pushes, then updates the cosmic-flatpak fork in `../cosmic-flatpak`
(a new update branch, or the one named), where you write that commit's
message, and prints the links for the GitHub release and the pull request.

## Translations

The words live in [Fluent](https://projectfluent.org) files,
`i18n/<language>/cosmic_ext_applet_orbit.ftl`, one `id = text` per line, as
in COSMIC's own applets. `cargo test` checks that every file has every id and
loads. Dates, month and day names, the first day of the week and the 12/24-hour
clock follow the region format (`LC_TIME`) through ICU, as COSMIC's own clock
does.
