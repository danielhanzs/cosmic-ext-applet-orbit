<div align="center">
  <img src="data/icons/scalable/apps/io.github.danielhanzs.CosmicExtAppletOrbit.svg" width="96" alt="">
  <h1>Orbit</h1>
  <p>
    <a href="https://orbit.dhanzs.dev/">Website</a> ·
    <a href="#install">Install</a> ·
    <a href="#whats-in-it">What's in it</a> ·
    <a href="#troubleshooting">Troubleshooting</a> ·
    <a href="#translating">Translating</a> ·
    <a href="#support">Support</a>
  </p>
  <p>
    <a href="https://github.com/sponsors/danielhanzs"><img src="https://img.shields.io/badge/Sponsor_on_GitHub-ea4aaa?style=for-the-badge&logo=githubsponsors&logoColor=white" alt="Sponsor on GitHub"></a>
    <a href="https://ko-fi.com/danielhanzs"><img src="https://img.shields.io/badge/Buy_me_a_coffee_on_Ko--fi-ff5e5b?style=for-the-badge&logo=kofi&logoColor=white" alt="Buy me a coffee on Ko-fi"></a>
  </p>
</div>

Orbit is a quick settings and control center applet for the COSMIC™ desktop.
It puts quick toggles, sliders, your calendar, the weather, notifications and
what's playing in one popup on your panel. It follows your COSMIC theme.

This is an unofficial community project. It isn't made or endorsed by System76.

## Screenshots

<div align="center">
<table>
<tr>
<td align="center">
<img src="data/screenshots/dropdown.png" height="360" alt="Orbit's popup: a greeting, tiles and sliders, the calendar in December's snow, and the weather with air quality and the time to sunset">
<br><sub>The popup</sub>
</td>
<td align="center">
<img src="data/screenshots/islands.png" height="360" alt="Orbit's cards as separate islands: quick settings, the calendar, the AI usage, world clocks, timers and alarms">
<br><sub>Cards as separate islands</sub>
</td>
</tr>
<tr>
<td align="center">
<img src="data/screenshots/settings.png" height="320" alt="Orbit's Popup settings: columns, islands, live drag-and-drop card layout preview and categorized card picker">
<br><sub>Popup settings &amp; card picker</sub>
</td>
<td align="center">
<img src="data/screenshots/desktop-settings.png" height="320" alt="Orbit's Desktop settings: interactive layout editor, Background/Top/Overlay layers, spacing and categorized card pinning">
<br><sub>Desktop widget stacks</sub>
</td>
</tr>
<tr>
<td align="center" colspan="2">
<img src="data/screenshots/profiles-settings.png" height="320" alt="Orbit's Profiles page: built-in Minimal, Everyday, Focus and Dashboard starter layouts plus saved Popup and Desktop profiles">
<br><sub>Starter layouts &amp; saved profiles</sub>
</td>
</tr>
</table>
<img src="data/screenshots/columns.png" width="760" alt="Orbit in three columns: the calendar, the weather, clocks with timers and alarms, tasks, a note, the system card with temperatures, GPU and disk, and AI usage">
<br><sub>Three columns of cards</sub>
</div>

<!-- DEMOS:START -->
### The cards at work

Each card on its own, doing what a click on it does.

<div align="center">
<table>
<tr>
<td align="center" valign="top" width="50%">
<img src="data/demos/calendar.gif" width="380" alt="Calendar: Unfolding to the month, turning months, a day&#x27;s events.">
<br><b>Calendar</b><br><sub>Unfolding to the month, turning months, a day&#x27;s events.</sub><br><br>
<img src="data/demos/tasks.gif" width="380" alt="Tasks: A to-do added, two ticked off.">
<br><b>Tasks</b><br><sub>A to-do added, two ticked off.</sub><br><br>
</td>
<td align="center" valign="top" width="50%">
<img src="data/demos/weather.gif" width="380" alt="Weather &amp; air quality: Unfolding to hours and days, and on to other places.">
<br><b>Weather &amp; air quality</b><br><sub>Unfolding to hours and days, and on to other places.</sub><br><br>
<img src="data/demos/notifications.gif" width="380" alt="Notifications: Arriving, grouped by app, a group opened, an app&#x27;s dismissed.">
<br><b>Notifications</b><br><sub>Arriving, grouped by app, a group opened, an app&#x27;s dismissed.</sub><br><br>
</td>
</tr>
</table>
<details>
<summary><b>21 more cards at work</b></summary>
<br>

<table>
<tr>
<td align="center" valign="top" width="50%">
<img src="data/demos/clocks.gif" width="380" alt="Timers &amp; alarms: Two timers started from what&#x27;s typed.">
<br><b>Timers &amp; alarms</b><br><sub>Two timers started from what&#x27;s typed.</sub><br><br>
<img src="data/demos/audio.gif" width="380" alt="Sound &amp; mixer: Output, input and each app&#x27;s own volume.">
<br><b>Sound &amp; mixer</b><br><sub>Output, input and each app&#x27;s own volume.</sub><br><br>
<img src="data/demos/services.gif" width="380" alt="systemd services: One searched for and pinned beside the failed.">
<br><b>systemd services</b><br><sub>One searched for and pinned beside the failed.</sub><br><br>
<img src="data/demos/usage.gif" width="380" alt="AI assistant usage: Session and weekly limits, their pace and the last day.">
<br><b>AI assistant usage</b><br><sub>Session and weekly limits, their pace and the last day.</sub><br><br>
<img src="data/demos/ssh.gif" width="380" alt="SSH hosts: The config&#x27;s hosts, narrowed as typed.">
<br><b>SSH hosts</b><br><sub>The config&#x27;s hosts, narrowed as typed.</sub><br><br>
<img src="data/demos/phone.gif" width="380" alt="Phone (KDE Connect): Battery, ring, ping and sharing.">
<br><b>Phone (KDE Connect)</b><br><sub>Battery, ring, ping and sharing.</sub><br><br>
<img src="data/demos/clipboard.gif" width="380" alt="Clipboard history: Text and image previews in a grid, pinned and searchable as you type.">
<br><b>Clipboard history</b><br><sub>Text and image previews in a grid, pinned and searchable as you type.</sub><br><br>
<img src="data/demos/git.gif" width="380" alt="Git projects: Branches, dirty and ahead/behind counts across local repos.">
<br><b>Git projects</b><br><sub>Branches, dirty and ahead/behind counts across local repos.</sub><br><br>
<img src="data/demos/uptime.gif" width="380" alt="Uptime &amp; ping: HTTP status codes and latency for your servers and sites.">
<br><b>Uptime &amp; ping</b><br><sub>HTTP status codes and latency for your servers and sites.</sub><br><br>
<img src="data/demos/homeassistant.gif" width="380" alt="Home Assistant: Local lights, switches, scenes and sensors over LAN.">
<br><b>Home Assistant</b><br><sub>Local lights, switches, scenes and sensors over LAN.</sub><br><br>
<img src="data/demos/recentfiles.gif" width="380" alt="Recent files: Offline quick shelf for recent documents, downloads and screenshots.">
<br><b>Recent files</b><br><sub>Offline quick shelf for recent documents, downloads and screenshots.</sub><br><br>
</td>
<td align="center" valign="top" width="50%">
<img src="data/demos/notes.gif" width="380" alt="Quick note: A checklist typed, its lines ticked under the note.">
<br><b>Quick note</b><br><sub>A checklist typed, its lines ticked under the note.</sub><br><br>
<img src="data/demos/controls.gif" width="380" alt="Quick tiles &amp; sliders: Do not disturb and keep awake switched on and off.">
<br><b>Quick tiles &amp; sliders</b><br><sub>Do not disturb and keep awake switched on and off.</sub><br><br>
<img src="data/demos/docker.gif" width="380" alt="Docker Compose: Stacks opened to their containers and folded.">
<br><b>Docker Compose</b><br><sub>Stacks opened to their containers and folded.</sub><br><br>
<img src="data/demos/system.gif" width="380" alt="System monitor: Live processor and network curves, the busiest by CPU or RAM.">
<br><b>System monitor</b><br><sub>Live processor and network curves, the busiest by CPU or RAM.</sub><br><br>
<img src="data/demos/ports.gif" width="380" alt="Open ports: What listens, narrowed as typed.">
<br><b>Open ports</b><br><sub>What listens, narrowed as typed.</sub><br><br>
<img src="data/demos/island.gif" width="380" alt="Now playing: Paused, played, the next track.">
<br><b>Now playing</b><br><sub>Paused, played, the next track.</sub><br><br>
<img src="data/demos/windows.gif" width="380" alt="Open windows: Live window previews in 1–5 columns per row, switch or close.">
<br><b>Open windows</b><br><sub>Live window previews in 1–5 columns per row, switch or close.</sub><br><br>
<img src="data/demos/habits.gif" width="380" alt="Habits: Daily checkable routines, streaks, 7-day history and quick add.">
<br><b>Habits</b><br><sub>Daily checkable routines, streaks, 7-day history and quick add.</sub><br><br>
<img src="data/demos/backups.gif" width="380" alt="Backups &amp; snapshots: Timeshift, Snapper and systemd backup status at a glance.">
<br><b>Backups &amp; snapshots</b><br><sub>Timeshift, Snapper and systemd backup status at a glance.</sub><br><br>
<img src="data/demos/tailscale.gif" width="380" alt="Tailscale: Tailnet status, peers, exit nodes and one-click SSH.">
<br><b>Tailscale</b><br><sub>Tailnet status, peers, exit nodes and one-click SSH.</sub><br><br>
</td>
</tr>
</table>

</details>
</div>
<!-- DEMOS:END -->

## Install

**1. Get it.** Open the **COSMIC Store**, search for **Orbit** and click
**Install**. It's listed under **Applets**.

<details>
<summary><b>Build from source</b></summary>

You'll need Rust 1.93 or newer from [rustup.rs](https://rustup.rs) and these
packages (Debian and Ubuntu names):

```sh
sudo apt install build-essential pkg-config libxkbcommon-dev libwayland-dev \
    pulseaudio-utils curl git
```

Then run:

```sh
git clone https://github.com/danielhanzs/cosmic-ext-applet-orbit.git
cd cosmic-ext-applet-orbit
./install.sh            # installs into ~/.local
```

If Orbit isn't in the applet list yet, log out and back in.

**Updating:** run `git pull` and `./install.sh` again, then log out and back in.

**Uninstalling:** remove Orbit from the panel, then run:

```sh
rm ~/.local/bin/cosmic-ext-applet-orbit \
   ~/.local/share/applications/io.github.danielhanzs.CosmicExtAppletOrbit.desktop \
   ~/.local/share/icons/hicolor/scalable/apps/io.github.danielhanzs.CosmicExtAppletOrbit*.svg
rm -r ~/.config/cosmic/io.github.danielhanzs.CosmicExtAppletOrbit \
      ~/.config/io.github.danielhanzs.CosmicExtAppletOrbit \
      ~/.cache/io.github.danielhanzs.CosmicExtAppletOrbit
```

To build a Flatpak yourself, see [docs/development.md](docs/development.md#flatpak).

</details>

**2. Add it to the panel:** **COSMIC Settings → Desktop → Panel → Applets →
Add applet → Orbit**.

Orbit needs COSMIC 1.11 or newer. A few parts need extra packages:

<details>
<summary><b>Optional packages</b></summary>

- **Calendar and to-dos:** `evolution-data-server` and `gnome-online-accounts-gtk`.
  Add your Google, Microsoft or Nextcloud account there.
- **External monitor brightness:** `ddcutil`. Then run
  `sudo usermod -aG i2c "$USER"` and log out and back in.
- **Docker:** Docker with Compose, working without `sudo`.
- **Virtual machines:** libvirt and `virt-viewer`.
- **Game Mode:** `gamemode`.
- **Screen OCR:** `tesseract-ocr` (plus language packs like `tesseract-ocr-hun` if wanted).
- **Tailscale:** `tailscale`.

</details>

## What's in it

**On the panel:** network, Bluetooth, volume, battery and notification icons,
plus the clock. You can add the weather, the pomodoro timer, AI usage and
your next meeting ("Standup · 5 min"), the network's speed and the battery's
time left. The clock can show seconds, the week's number and a second time
zone. A red badge shows when the battery is low or Wi-Fi drops, and a red dot
with a timer while the screen is recorded. Icons that come and go sit before
the ones always there, so those keep their place.

**Tiles:** Wi-Fi, Bluetooth, VPN, power mode, Do not disturb, dark style,
airplane mode, microphone, keep awake, tiling, hotspot, pomodoro (with daily
focus stats and an optional 20-20-20 eye-break reminder), keyboard layout,
DNS, displays, drives, Game Mode, touchpad, accessibility, screen recording
(with gpu-screen-recorder), a color picker and Screen OCR (`tesseract`). Click
a tile to switch it. Its arrow opens more, like Wi-Fi networks, Bluetooth
devices or the battery's health and today's charge. You can also make tiles
that run your own commands, and **scenes**: one tile setting several things at
once, including Do not disturb, dark style, volume, screen & external DDC
brightness, audio output, power mode, custom commands, Home Assistant scenes
and desktop widget profiles. A scene can also switch on by itself: at a time of
day, when the camera comes on, when a meeting starts, when the battery runs
low, on charger or Wi-Fi changes, when a monitor or Bluetooth device connects,
or when an app starts.

**Sliders:** volume, screen brightness, external monitor brightness and
keyboard backlight. The mouse wheel moves them too.

**Mouse and keyboard:** scroll over Orbit's panel button to change the
volume, middle-click it to mute. Scroll over the calendar to change months.
Esc goes back a page or closes the popup; Tab, `↑`/`↓` (or `Ctrl+N`/`P`,
`Ctrl+J`/`K`) navigate results and Enter launches the highlighted item. Start
typing anywhere in the popup to search **open windows**, **installed
applications** (like a Start Menu / launcher), tiles, cards or settings, run
quick commands (`timer 10 tea`, `alarm 7:30`, `todo ...`, `note ...`, `ssh ...`,
`docker restart ...`, `habit ...`), or work out sums, unit conversions
("5 km mi") and time zones. To open Orbit from the keyboard, add a custom
shortcut in COSMIC Settings that runs `cosmic-ext-applet-orbit --toggle`
(Flatpak: `flatpak run io.github.danielhanzs.CosmicExtAppletOrbit --toggle`).

**Cards:**

- **Recent files** (opt-in, strictly offline): quick shelf of recently used
  and recently modified files from your user folders (Recently used, Downloads,
  Pictures & screenshots, Documents, Desktop) — click to open the file or its
  containing folder, with no extra Flatpak permissions
- **Open windows** with live preview thumbnails in **1–5 items per row**
  (following each column's configured width), click to focus or `×` to close
- **Clipboard history** (collapsible, search auto-expands) for both text and
  images — consecutive copied images pack 1–5 per row, with 1-click native
  Wayland copy-back, pinning, and automatic password-manager filtering
- **Calendar** with your synced events and **Join** buttons for video calls,
  as a month or the next 7, 14 or 30 days; choose which calendars show.
  Week numbers (click one for that week's events), holidays in red, and a
  countdown to an event you pick
- **Weather** for now, the next hours and the next days, with alerts before
  rain, snow, hail or freezing rain; air quality and pollen; several places
  to swipe through; in °C or °F, wind in km/h, mph or m/s
- **Notifications**, kept after their popups close until you dismiss them,
  grouped by app, with their apps' own buttons; mute an app or have one
  remind you again in an hour
- **Phone** through KDE Connect: battery, ringing it, notifications
- **Dynamic island** for what's playing (with a switch for the sound
  output), calls about to start and apps using your camera or microphone
- **Sound**, **System** (with temperatures, GPU and disks), **Tasks**,
  **Habits** (daily checkable routines with streaks and 7-day history),
  **Note** (with checklists) and **Clocks** (with alarms and named timers)
- **Home Assistant** over local LAN: lights, switches, scenes and sensors,
  also triggerable from Orbit scenes
- **Script cards**: cards drawn from what your own commands print
- **Git projects**, **Uptime & ping**, **Backups & snapshots** (Timeshift,
  Snapper, systemd timers), **Tailscale**, **Docker**, **Services**, **SSH**,
  **Open ports**, **Virtual machines** and **AI usage** for developers

The popup can open as a dropdown, a side panel or fullscreen, in **1 to 3
columns** where **each column's width is independently configurable from 1 to 5
items per row** (e.g. `2 | 5 | 2` in Fullscreen for a wide center launcher and
open-window overview flanked by normal cards), with tight spacing or as a
compact popup that keeps the rest under "More". Its cards come in rising, from
the panel, from the side or both sides, diagonally, a column at a time or all
together, with a bounce if you like. In its header, your name opens Lock, Log
out and Account settings, and the power button Suspend, Restart and Shut down.

**Desktop widgets:** Pin any built-in or script card directly onto your COSMIC
desktop under **Settings → Desktop** (or open the editor directly with
`cosmic-ext-applet-orbit --widgets --edit`). Cards form auto-height Masonry
stacks that never overlap your COSMIC panel or dock, with uniform screen-edge
and card spacing. Use the GPU-rendered drag-and-drop **Layout Editor** to snap
stacks to edges or neighbours, resize stack widths, reorder cards, or split a
card into a new stack. Save and switch named **Widget profiles** (e.g. "Work"
vs. "Home", also switchable automatically via Scenes). Each stack chooses its
overlap layer (**Background**, **Top**, or **Overlay** with optional
**Click-through**), and Orbit's panel popup always rises above every desktop
stack so settings stay reachable. Each pinned card can stay **Desktop only** or
appear in **Desktop + Popup**, and you can toggle globally or per card whether
Desktop-only cards keep their mini-indicators on the panel bar.

Click Orbit's icon with the pencil in the popup for its settings window:
a card-first **Popup** page with live drag-and-drop columns and a categorized,
filterable card picker (`Everyday`, `Focus`, `System & developer`, `All`), a
unified **Profiles** page with 4 built-in starter layouts (**Minimal**,
**Everyday**, **Focus**, **Dashboard**) plus saved Popup and/or Desktop
profiles with one-click restore, and clean subpages for appearance, script
cards and each card's own settings. You can search all settings by name, and
export them to a file to import on another computer (a file's commands are
shown before any of it is taken).

VPN and Wi-Fi passwords work without COSMIC Settings open. Orbit finds them in
your keyring or asks you.

<details>
<summary><b>Showing Claude Code usage</b></summary>

Orbit reads Codex limits by itself, and Antigravity's while Antigravity
runs (it asks Antigravity's own service on your computer, nothing online).
For Claude Code, the **AI usage** page
of Orbit's settings sets it up with a click (keeping a status line you
have), or add this to `~/.claude/settings.json` yourself:

```json
"statusLine": {
  "type": "command",
  "command": "umask 077; tee ~/.claude/orbit-status.json >/dev/null"
}
```

If you already have a status line, put the `tee` in front of it:

```sh
umask 077; tee ~/.claude/orbit-status.json | your-status-line-command
```

The numbers update each time Claude Code answers.

On the same page you can leave an assistant out, show what's left instead of
what's used, and turn off the pace mark: the line on each bar showing how
much of its time has passed. A limit used faster than its time passes says
when it would run out. There's also a curve of the last 24 hours, and a
notification when a limit is nearly used up.

</details>

<details>
<summary><b>Script cards</b></summary>

A script card shows what your own command prints, like waybar's custom
modules or Argos. Make one under **Popup → Script cards** in the settings window: a name,
a command (run with `sh -c`, on the host, 5 seconds at most) and how often
to run it (every 60 seconds by default, at least 5). It runs only while the
popup is open.

Plain text becomes one row per line (up to 12). JSON gets the full card, and
every field is optional:

```json
{
  "title": "Disk",
  "icon": "drive-harddisk-symbolic",
  "text": "42 GB free",
  "progress": 0.7,
  "lines": [
    { "icon": "folder-symbolic", "text": "/home", "detail": "120 GB", "command": "xdg-open ~" }
  ],
  "actions": [
    { "label": "Clean", "icon": "user-trash-symbolic", "command": "rm -rf ~/.cache/thumbnails" }
  ]
}
```

A row's or button's `command` runs when you click it, and then the card
reads its script again. If the script fails, the card shows its first error
line. For example, a disk usage card:

```sh
#!/bin/sh
# A dot for decimals, whatever the language.
export LC_ALL=C
df -P / | awk 'NR==2 { printf "{\"title\":\"Disk\",\"icon\":\"drive-harddisk-symbolic\",\"text\":\"%.0f GB free of %.0f GB\",\"progress\":%.2f}\n", $4/1048576, $2/1048576, $3/$2 }'
```

</details>

## Privacy

Only the weather goes online. [Open-Meteo](https://open-meteo.com) gets the
places you picked, for their forecast and air quality, with no account. Your
notifications, note, alarms and own tiles stay on your computer, readable only
by you.

## Troubleshooting

To see what Orbit finds on your system, run:

```sh
cosmic-ext-applet-orbit --check
flatpak run io.github.danielhanzs.CosmicExtAppletOrbit --check   # Flatpak
```

- **No calendar events or to-dos.** Install `evolution-data-server` and add an
  account in GNOME Online Accounts.
- **VPN asks for a password every time.** Turn on **Remember** in the prompt.
- **No brightness slider.** Your screen has no backlight COSMIC can control.
  For external monitors, see the optional packages under [Install](#install).
- **No Game Mode tile.** Install `gamemode`.
- **No Drives tile.** It only shows while a removable drive is plugged in.
- **Docker card can't reach Docker.** Check that `docker ps` works without
  `sudo`.

## Translating

Orbit is in the 76 languages COSMIC is translated into. Most started as
machine translations, so fixes from native speakers are very welcome. Each
language is one file in `i18n/`. Edit it, keep the ids and open a pull request.

## Support

Orbit is free and open source, made in spare time. If it's useful to you, you
can help keep it going:

<p>
  <a href="https://github.com/sponsors/danielhanzs"><img src="https://img.shields.io/badge/Sponsor_on_GitHub-ea4aaa?style=for-the-badge&logo=githubsponsors&logoColor=white" alt="Sponsor on GitHub"></a>
  <a href="https://ko-fi.com/danielhanzs"><img src="https://img.shields.io/badge/Buy_me_a_coffee_on_Ko--fi-ff5e5b?style=for-the-badge&logo=kofi&logoColor=white" alt="Buy me a coffee on Ko-fi"></a>
</p>

## Contributors

- [danielcwtts](https://github.com/danielcwtts) made the popup's pages look
  like COSMIC's own, the header's menus, the frost behind the islands only,
  the compact popup and much of the settings window's polish.

## Credits

- Inspired by DrakRosmann's
  [cosmic-ext-applet-quick-settings](https://github.com/DrakRosmann/cosmic-ext-applet-quick-settings).
- Several ideas come from jjnuthuagen's
  [cosmic-control-center-applet](https://github.com/jjnuthuagen/cosmic-control-center-applet).

---

For building, the code layout and releases, see
[docs/development.md](docs/development.md).

COSMIC™ is a trademark of System76, Inc.

[GPL-3.0-only](LICENSE)
