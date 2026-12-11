// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use cosmic::{
    Application, Element, Task, app,
    iced::{self, Alignment, Color, Length, Limits, Subscription, Vector, window},
    surface,
    theme,
    widget::{self, button, container, icon, text},
};
use jiff::{ZonedDateTime, civil};
use zbus::OwnedObjectPath;

use crate::{
    agent, balance,
    audio::{self, Audio},
    calendar::{self, Event},
    capture,
    config::{BarLabel, DARK, DND, Detail, Entrance, HourStyle, Layout, Measure, PanelIcons, Prefs, Section, WidgetLayer},
    icons,
    desktop,
    style,
    ddc, dev, displays, docker, flourish, frost, keyboard, phone, script, services, tailscale, usage, shift::{moved, room, shift}, swipe::{swipe, wheel}, system, tasks, widgets, workspaces,
    i18n::{self, T},
    media::{self, Media},
    notifications::{self, Notification},
    pomodoro,
    sky, tilefx,
    updates,
    weather::{self, Weather},
    weather_alerts,
    sys::{self, AccessPoint, BatteryState, Bluetooth, Network, Profiles, Source},
};

#[derive(Debug, Clone, Copy, Default)]
pub enum Flags {
    #[default]
    Applet,
    Widgets { open_edit: bool },
}


mod cards;
mod demo;
mod desktop_widgets;
mod pages;
#[cfg(test)]
mod smoke;
mod search;

/// Normal 2-slot column width.
const WIDTH: f32 = 380.0;
/// Fixed width of one item slot inside a column (2 * 174 + 8 + 24 = 380).
const ITEM_WIDTH: f32 = 174.0;
const ITEM_GAP: f32 = 8.0;
const CARD_PAD_X: f32 = 24.0;

/// Pixel width of a column with `slots` (1..=5) fixed-size items per row.
/// `slots = 2` is 380 px (the original normal column width).
pub(crate) fn column_width(slots: u8) -> f32 {
    let s = slots.clamp(1, 5) as f32;
    CARD_PAD_X + s * ITEM_WIDTH + (s - 1.0) * ITEM_GAP
}

/// How many item slots a card `width` wide has room for: `column_width`, backwards.
pub(crate) fn slots_for(width: f32) -> usize {
    (((width - CARD_PAD_X + ITEM_GAP) / (ITEM_WIDTH + ITEM_GAP)) as usize).clamp(1, 5)
}

/// How many of the columns, each as wide as its `slots` make it, fit side
/// by side in `room`: one at the least.
fn columns_that_fit(slots: impl Iterator<Item = u8>, room: f32, gap: f32) -> usize {
    let mut used = -gap;
    slots
        .take_while(|slots| {
            used += column_width(*slots) + gap;
            used <= room
        })
        .count()
        .max(1)
}

/// Scales configured per-column widths proportionally only if their total
/// exceeds `max_total`, so the popup never overflows the screen.
fn fit_column_widths(slots: &[u8], max_total: f32, gap: f32) -> Vec<f32> {
    if slots.is_empty() {
        return Vec::new();
    }
    let raw: Vec<f32> = slots.iter().map(|&s| column_width(s)).collect();
    let gaps = gap * slots.len().saturating_sub(1) as f32;
    let sum: f32 = raw.iter().sum();
    let avail = (max_total - gaps).max(column_width(1));
    if sum <= avail {
        raw
    } else {
        let scale = avail / sum;
        raw.into_iter().map(|w| (w * scale).floor().max(160.0)).collect()
    }
}
/// Right of the islands, for the scrollbar: its 8 and 4 of air, so it isn't
/// drawn over the cards. One surface has the room in its own padding.
const GUTTER: f32 = 12.0;
/// The popup's content: Tab moves the focus within it, not onto the panel's button.
const POPUP: &str = "orbit-popup";
/// Focused when the popup opens from the keyboard shortcut.
const FIRST_TILE: &str = "orbit-first-tile";
/// Between the popup's columns.
const GAP: f32 = 24.0;
/// The panel button's name, for `frost::anchor`.
const PANEL_BUTTON: &str = "panel-button";
const SLIDE: Duration = Duration::from_millis(220);
/// ponytail: how long a Wi-Fi scan is shown as running, about what one takes;
/// NetworkManager's LastScan changing would say when it really ends.
const SCAN: Duration = Duration::from_secs(5);
/// How long the cards move after the popup opens: then they stand still,
/// costing nothing. Drawn in software (the panel's applets can't reach the
/// graphics card), each frame costs CPU time.
const MOTION: Duration = Duration::from_secs(8);
/// What comes in or folds: faster than the screen, so each of its frames
/// (the compositor's frame callbacks pace the drawing) has a new picture.
/// At 16 ms a 100 to 165 Hz panel showed each for one refresh, then two,
/// and the cards juddered in.
const FAST: Duration = Duration::from_millis(8);
/// What drifts, the weather and the equalizer: 60 fps, in software too. All
/// the cards' drift costs about 300 ms of a core a second while it runs
/// (156 at 22 fps), which `MOTION` keeps to its first seconds.
const SLOW: Duration = Duration::from_millis(16);
/// How long what comes in with the popup takes, with some to spare.
const INTRO: Duration = Duration::from_millis(1100);
/// How long a card takes to come into its place as the popup opens, seconds.
const ENTER: f32 = 0.6;
/// How long a card takes to fold open or shut (`openness`), and a frame more.
const FOLD: Duration = Duration::from_millis(320);
/// How long what opening read stays fresh: the icon clicked over and over
/// doesn't start every read (processes, D-Bus, a Wi-Fi scan) each time.
const REREAD: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tile {
    Wifi,
    /// The cable's connection.
    Wired,
    Bluetooth,
    Vpn,
    Power,
    Dnd,
    Dark,
    Airplane,
    Mic,
    KeepAwake,
    Tiling,
    Magnifier,
    InvertColors,
    ScreenReader,
    HighContrast,
    Screenshot,
    Workspaces,
    Touchpad,
    Hotspot,
    Pomodoro,
    Keyboard,
    Dns,
    GameMode,
    Displays,
    Drives,
    Record,
    ColorPicker,
    Ocr,
    /// The user's own, by its id.
    Custom(u32),
    /// A scene of `Prefs::scenes`, by its id.
    Scene(u32),
}

impl Tile {
    pub const ALL: [Tile; 28] = [
        Tile::Wifi,
        Tile::Wired,
        Tile::Bluetooth,
        Tile::Vpn,
        Tile::Power,
        Tile::Dnd,
        Tile::Dark,
        Tile::Airplane,
        Tile::Mic,
        Tile::KeepAwake,
        Tile::Tiling,
        Tile::Magnifier,
        Tile::InvertColors,
        Tile::ScreenReader,
        Tile::HighContrast,
        Tile::Screenshot,
        Tile::Workspaces,
        Tile::Touchpad,
        Tile::Hotspot,
        Tile::Pomodoro,
        Tile::Keyboard,
        Tile::Dns,
        Tile::GameMode,
        Tile::Displays,
        Tile::Drives,
        Tile::Record,
        Tile::ColorPicker,
        Tile::Ocr,
    ];

    /// Shown at first, and after a reset.
    pub const DEFAULT: [Tile; 8] = [
        Tile::Wifi,
        Tile::Bluetooth,
        Tile::Vpn,
        Tile::Power,
        Tile::Dnd,
        Tile::Dark,
        Tile::Airplane,
        Tile::Mic,
    ];

    /// The tile's icon as it stands, for the settings window's grid.
    pub(crate) fn glyph(self) -> icon::Handle {
        match self {
            Tile::Wifi => named("network-wireless-signal-excellent-symbolic"),
            Tile::Wired => named("network-wired-symbolic"),
            Tile::Bluetooth => named("bluetooth-active-symbolic"),
            Tile::Vpn => named("network-vpn-symbolic"),
            Tile::Power => icons::power_profile("balanced"),
            Tile::Dnd => named("notification-disabled-symbolic"),
            Tile::Dark => icons::dark_style(),
            Tile::Airplane => named("airplane-mode-symbolic"),
            Tile::Mic => named("audio-input-microphone-symbolic"),
            Tile::KeepAwake => icons::keep_awake(),
            Tile::Tiling => named("view-grid-symbolic"),
            Tile::Magnifier => named("zoom-in-symbolic"),
            Tile::InvertColors => named("preferences-color-symbolic"),
            Tile::ScreenReader => named("preferences-desktop-accessibility-symbolic"),
            Tile::HighContrast => named("color-select-symbolic"),
            Tile::Screenshot => named("accessories-screenshot-symbolic"),
            Tile::Workspaces => named("view-app-grid-symbolic"),
            Tile::Pomodoro => named("alarm-symbolic"),
            Tile::Hotspot => named("network-wireless-hotspot-symbolic"),
            Tile::Dns => named("network-server-symbolic"),
            Tile::Displays => named("video-display-symbolic"),
            Tile::Drives => named("drive-removable-media-symbolic"),
            Tile::GameMode => named("input-gaming-symbolic"),
            Tile::Record => named("media-record-symbolic"),
            Tile::ColorPicker => named("color-select-symbolic"),
            Tile::Ocr => named("scanner-symbolic"),
            Tile::Keyboard => named("input-keyboard-symbolic"),
            Tile::Touchpad => named("input-touchpad-symbolic"),
            Tile::Custom(_) => named("application-x-executable-symbolic"),
            Tile::Scene(_) => named(crate::config::SCENE_ICONS[0]),
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Tile::Wifi => T.wifi,
            Tile::Wired => T.wired,
            Tile::Bluetooth => T.bluetooth,
            Tile::Vpn => T.vpn,
            Tile::Power => T.power,
            Tile::Dnd => T.dnd,
            Tile::Dark => T.dark,
            Tile::Airplane => T.airplane,
            Tile::Mic => T.mic,
            Tile::KeepAwake => T.keep_awake,
            Tile::Tiling => T.tiling,
            Tile::Magnifier => T.magnifier,
            Tile::InvertColors => T.invert_colors,
            Tile::ScreenReader => T.screen_reader,
            Tile::HighContrast => T.high_contrast,
            Tile::Screenshot => T.screenshot,
            Tile::Workspaces => T.workspaces,
            Tile::Touchpad => T.touchpad,
            Tile::Hotspot => T.hotspot,
            Tile::Pomodoro => T.pomodoro,
            Tile::Keyboard => T.keyboard,
            Tile::Dns => "DNS",
            Tile::GameMode => T.game_mode,
            Tile::Record => T.screen_recording,
            Tile::ColorPicker => T.color_picker,
            Tile::Ocr => T.ocr,
            Tile::Displays => T.displays,
            Tile::Drives => T.drives,
            Tile::Custom(_) | Tile::Scene(_) => "",
        }
    }

    /// Already on the panel as status icons, so not again as tiles.
    fn has_status_icon(self) -> bool {
        matches!(self, Tile::Wifi | Tile::Bluetooth | Tile::Vpn | Tile::Mic)
    }
}

/// Lays tiles out in rows of four columns: wide tiles take two, small ones
/// one. Each tile keeps its index in `tiles`, for dragging.
pub(crate) fn rows(tiles: &[Tile], small: &[Tile]) -> Vec<Vec<(usize, Tile)>> {
    rows_with_cap(tiles, small, 4)
}

/// Same as `rows`, with a custom row capacity (`slots * 2`: 2 for narrow,
/// 4 for normal, up to 10 for 5-wide columns).
pub(crate) fn rows_with_cap(tiles: &[Tile], small: &[Tile], cap: u16) -> Vec<Vec<(usize, Tile)>> {
    let cap = cap.max(2);
    let mut rows: Vec<Vec<(usize, Tile)>> = vec![Vec::new()];
    let mut used = 0;
    for (i, tile) in tiles.iter().enumerate() {
        let width = if small.contains(tile) { 1 } else { 2 };
        if used + width > cap {
            rows.push(Vec::new());
            used = 0;
        }
        rows.last_mut().expect("a row").push((i, *tile));
        used += width;
    }
    rows.retain(|r| !r.is_empty());
    rows
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slider {
    Volume,
    Brightness,
    Mic,
    KeyboardLight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Main,
    Wifi,
    Bluetooth,
    Vpn,
    Power,
    Sound,
    Hotspot,
    Pomodoro,
    Keyboard,
    Dns,
    KeepAwake,
    /// The connection in use: addresses, sharing.
    Network,
    Displays,
    Drives,
    /// The desktop's tiling: each workspace's, new ones', the window hint, gaps.
    Tiling,
    /// Asking before running one of the user's tiles.
    Confirm(u32),
    Password,
}

/// A change on the tiling page.
#[derive(Debug, Clone, Copy)]
pub enum Windowing {
    /// The active workspace tiling or not.
    Current(bool),
    /// A workspace, by its id.
    Space(u32, bool),
    /// New workspaces tiling (COSMIC's "autotile"), the empty ones now too.
    New(bool),
    /// The outline round the active window.
    Hint(bool),
    HintSize(u32),
    Gap(u32),
    FocusFollowsCursor(bool),
    CursorFollowsFocus(bool),
}

pub struct App {
    core: app::Core,
    prefs: Prefs,
    popup: Option<window::Id>,
    /// The popup last closed, and when: still drawn as it was until it's
    /// gone, not emptied (it'd shrink to nothing for a frame on the way out).
    closing: Option<(window::Id, Instant)>,
    /// Opened from the keyboard shortcut: the first tile takes the focus.
    keyed: bool,
    opened: Instant,
    /// When opening last read what the cards show.
    read_on_open: Option<Instant>,
    page: Page,
    /// Typed on the main page: what's shown is what matches.
    query: String,
    /// Bumped when the theme changes, so the popup's blur is asked for again.
    frost_epoch: u64,
    net: Network,
    bt: Bluetooth,
    battery: Option<BatteryState>,
    peripherals: Vec<sys::Peripheral>,
    profiles: Profiles,
    brightness: Option<f32>,
    audio: Audio,
    media: Option<Media>,
    /// The player picked to show, by bus name, when several are on.
    chosen_player: Option<String>,
    /// When the wheel last turned the players.
    player_wheeled: Option<Instant>,
    dnd: bool,
    dark: bool,
    now: ZonedDateTime,
    /// The panel clock's second time zone, looked up as the settings change.
    zone: Option<jiff::tz::TimeZone>,
    /// The day picked in the calendar, and the month shown.
    selected: civil::Date,
    visible: civil::Date,
    /// The shown month's events by day; None: no calendar service.
    events: Option<HashMap<civil::Date, Vec<Event>>>,
    /// Today's events, for the calendar's closed line.
    today: Option<Vec<Event>>,
    /// The agenda's week of events by day, and the day it starts on and
    /// when it was read.
    agenda: Option<HashMap<civil::Date, Vec<Event>>>,
    agenda_read: Option<(civil::Date, Instant)>,
    /// The week whose events show under the month in place of the picked
    /// day's, by the day its row starts on.
    week_shown: Option<civil::Date>,
    /// Apps using a camera.
    camera: Vec<String>,
    camera_checking: bool,
    a11y: Option<desktop::A11ySender>,
    magnifier: Option<bool>,
    /// Inverted colors, and the color filter kept as it is.
    screen_filter: Option<(bool, Option<desktop::ColorFilter>)>,
    screen_reader: Option<bool>,
    reader: Option<tokio::sync::mpsc::UnboundedSender<desktop::ReaderRequest>>,
    /// Keeping awake: the inhibition's cookie.
    inhibit: Option<u32>,
    inhibiting: bool,
    /// The connection in use, and its Wi-Fi password, for its page.
    details: Option<sys::Details>,
    show_qr: bool,
    /// The QR codes to join, made when their passwords come.
    /// The share code of the network named, while shown.
    wifi_qr: Option<(String, icon::Handle)>,
    /// A network whose password couldn't be read: not shared.
    wifi_unshared: Option<String>,
    hotspot_qr: Option<icon::Handle>,
    displays: Vec<displays::Display>,
    user: Option<sys::User>,
    /// The note card's text; changed since it was saved.
    note: iced::widget::text_editor::Content,
    note_changed: Option<Instant>,
    /// Cached checklist lines & (done, total) counts refreshed on note edits.
    note_checklist: Vec<(usize, bool, String)>,
    note_counts: (usize, usize),
    /// Docker's stacks (None: no Docker to ask), and the ones opened.
    docker: Option<Vec<docker::Stack>>,
    docker_open: Vec<String>,
    /// Tailscale VPN status (None: not installed or daemon unreachable).
    tailscale: Option<tailscale::Status>,
    tailscale_open: bool,
    tailscale_busy: bool,
    tailscale_error: Option<String>,
    /// Local clipboard history & filter query.
    clipboard_history: Vec<crate::clipboard::Entry>,
    /// Changed here and not saved yet: at the next second (see `Tick`).
    clipboard_dirty: bool,
    /// When the saved history, habits, and alarms were written, as last read.
    clipboard_seen: Option<std::time::SystemTime>,
    habits_seen: Option<std::time::SystemTime>,
    alarms_seen: Option<std::time::SystemTime>,
    /// The copied images' pictures, by file; None: asked for, or not to be read.
    clipboard_thumbs: std::collections::HashMap<String, Option<iced::widget::image::Handle>>,
    /// A code Orbit copied from a notification: not for the history.
    unkept: Option<String>,
    clipboard_query: String,
    clipboard_open: bool,
    /// Local Git repositories status.
    git_repos: Vec<crate::git::Repo>,
    /// Server / endpoint uptime results.
    uptime_statuses: Vec<crate::uptime::Status>,
    /// Local backup & snapshot sources.
    backups: Vec<crate::backups::Source>,
    /// Offline Recent Files card items, thumbnail cache, in-flight guard, and last scan time.
    recent_files: Vec<crate::recent_files::RecentFile>,
    recent_file_thumbs: std::collections::HashMap<String, (i64, Option<iced::widget::image::Handle>)>,
    recent_files_scanning: bool,
    recent_files_at: Option<Instant>,
    /// Local Home Assistant entities & last error.
    ha_entities: Vec<crate::homeassistant::Entity>,
    ha_error: Option<String>,
    /// Daily habits & new-habit input.
    habits: Vec<crate::habits::Habit>,
    habit_input: String,
    /// 20-20-20 eye-care break timer.
    eye_care: pomodoro::EyeCare,
    /// A sound output a scene asked for that wasn't there yet (a headset
    /// just connecting), by a part of its name, and since when.
    output_wanted: Option<(String, Instant)>,
    /// Whether `tesseract` is available for the Screen OCR tile.
    ocr_ready: bool,
    /// Currently open desktop windows (from COSMIC toplevel protocol).
    open_windows: Vec<workspaces::OpenWindow>,
    /// Captured RGBA thumbnails keyed by window id.
    window_thumbs: std::collections::HashMap<String, iced::widget::image::Handle>,
    /// Installed launchable desktop applications (for Start Menu search & window icons).
    installed_apps: Vec<crate::apps::DesktopApp>,
    /// O(1) lowercase app_id / wm_class -> icon name lookup built when `installed_apps` loads.
    app_icons: HashMap<String, String>,
    /// In-flight guards for background polling.
    traffic_reading: bool,
    apps_polling: bool,
    /// Index of the keyboard-selected search result.
    search_selected: usize,
    /// The AI assistants signed in to, with their limits; when last read,
    /// and whether a read runs.
    usage: Vec<usage::Provider>,
    usage_at: Option<Instant>,
    /// When the cards that ask the network or walk folders were last read.
    slow_at: Option<Instant>,
    /// When the installed apps were last listed.
    apps_at: Option<Instant>,
    /// The windows told to be nearly used up, till they start over.
    usage_told: Vec<(&'static str, usage::Window)>,
    usage_reading: bool,
    /// Their last day as read (None: not loaded yet), and as each one's
    /// curve is drawn.
    usage_history: Option<usage::History>,
    usage_curves: Vec<(&'static str, Vec<f32>)>,
    /// SSH: the config's hosts, and a destination being typed.
    ssh_hosts: Vec<dev::SshHost>,
    ssh_input: String,
    /// Listening ports; the busiest processes (by memory, or processor),
    /// when last read; a process about to be ended, asked first.
    ports: Vec<dev::Port>,
    ports_query: String,
    processes: Vec<dev::Process>,
    processes_by_memory: bool,
    processes_at: Option<Instant>,
    /// An action asked about before it happens: "stop:system:x.service"…
    confirming: Option<String>,
    /// libvirt's machines (None: no libvirt), and those being acted on.
    vms: Option<Vec<dev::Vm>>,
    vms_busy: Vec<String>,
    /// KDE Connect's devices in reach (None: not running).
    phone: Option<Vec<phone::Device>>,
    /// systemd's services: the user's (or the system's), searched, being
    /// acted on, and what last went wrong.
    services_user: bool,
    services: Option<Vec<services::Unit>>,
    services_query: String,
    services_busy: Vec<String>,
    services_error: Option<String>,
    /// Containers (by id) and stacks ("stack:name") a command runs for.
    docker_busy: Vec<String>,
    /// The track's position being dragged to, in seconds.
    seek_drag: Option<f32>,
    /// Removable drives, mounted.
    drives: Vec<sys::Drive>,
    /// External monitors' brightness, when last asked, and writes: one at a
    /// time a monitor, the latest level waiting.
    monitors: Vec<ddc::Monitor>,
    /// When to look for monitors that take DDC/CI: soon after the outputs
    /// change (a monitor plugged in or out), never on opening: ddcutil asks
    /// every display bus, for seconds, and the whole screen (the pointer
    /// too) stutters meanwhile.
    ddc_due: Option<Instant>,
    /// The outputs seen, to tell a new one.
    ddc_outputs: HashSet<String>,
    ddc_writing: Vec<u8>,
    ddc_waiting: Vec<(u8, u16)>,
    /// Keep awake turned off while being asked for.
    awake_cancelled: bool,
    /// Keep awake ends then, after the minutes chosen; None: when turned off.
    awake_until: Option<(ZonedDateTime, u32)>,
    /// Do not disturb turned on for a pomodoro focus, to turn off after.
    dnd_for_focus: bool,
    workspaces: Option<cosmic::cctk::sctk::reexports::calloop::channel::Sender<workspaces::Command>>,
    /// The keyboard layouts set, and which is in use.
    layouts: Vec<keyboard::Layout>,
    layout: usize,
    /// Whether the active workspace tiles.
    tiling: Option<bool>,
    /// The workspaces on this output, as the tiling page lists them.
    spaces: Vec<workspaces::Space>,
    /// COSMIC's window settings the tiling page shows: read as it opens.
    windowing: desktop::Windowing,
    touchpad: Option<bool>,
    /// Reads on their way, and those with news since they began.
    pending: HashSet<Source>,
    dirty: HashSet<Source>,
    /// Per slider: the value waiting to be set, and whether a set runs.
    waiting: [Option<f32>; 4],
    writing: [bool; 4],
    audio_pending: bool,
    audio_dirty: bool,
    /// The month the events were read for, and when.
    events_read: Option<(civil::Date, Instant)>,
    /// Today's meetings told of as they started: start and title.
    meetings_told: HashSet<(civil::Time, String)>,
    /// Today's timed meetings currently in progress: start and title.
    meetings_active: HashSet<(civil::Time, String)>,
    /// Orbit's own notifications with buttons, by id: what they do, and
    /// when sent. Forgotten as they close, or after a day.
    noted: HashMap<u32, (Followup, Instant)>,
    /// Scenes' triggers: what has fired, while running.
    scene_watch: crate::autoscene::Watch,
    /// A slider being dragged: refreshes don't move it meanwhile.
    adjusting: Option<Instant>,
    /// When the battery was last plugged in: its panel icon flashes.
    plugged: Option<Instant>,
    /// What was copied last, and when: its button shows a check mark.
    copied: Option<(String, Instant)>,
    /// When the volume last came to 100%: the speaker bumps.
    full: Option<Instant>,
    /// A touchpad's scrolling, short of a whole notch.
    wheel: f32,
    password: Option<(agent::Request, String)>,
    remember: bool,
    screen: (u32, u32),
    /// The menu open under the header, the account's or the power button's,
    /// and its own popup over this one.
    header_menu: Option<(HeaderMenu, window::Id)>,
    /// What panels at the screen's far edge take (a dock under a top
    /// panel), read as the popup opens.
    far_panels: f32,
    /// The hotspot's password, read when its page opens.
    hotspot_password: Option<String>,
    /// Updates waiting.
    updates: usize,
    /// Orbit itself is newer than when it last ran: the line that says so,
    /// on top of the popup until it's dismissed.
    updated: Option<String>,
    /// An app's volume slider being dragged: its index and level.
    stream_drag: Option<(u32, f32)>,
    /// Changes to the seek bar or an app's volume, counted.
    drag_moved: u64,
    /// The sound card's device list open: inputs (true) or outputs.
    picking: Option<bool>,
    /// The outputs listed under what plays, to switch between.
    island_outputs: bool,
    /// The last read of the machine's load, what it showed, and the
    /// processor's recent past (0..1, oldest first).
    sample: Option<system::Sample>,
    load: system::Load,
    cpu_history: std::collections::VecDeque<f32>,
    /// Bytes a second, down and up together, the same way.
    net_history: std::collections::VecDeque<f64>,
    /// For the panel's network speed: the counters' last read, and the
    /// bytes a second, down and up, since the one before.
    traffic: Option<system::Traffic>,
    speed: (f64, f64),
    /// Temperatures and the graphics card's load; the disks' space.
    sensors: system::Sensors,
    disks: Vec<system::Disk>,
    /// The laptop battery's wear and today's charge, read as its page opens.
    battery_health: Option<sys::BatteryHealth>,
    sampling: bool,
    /// The open to-dos; None: no task service.
    tasks: Option<Vec<tasks::Task>>,
    /// The UIDs of to-dos being ticked off.
    completing: Vec<String>,
    /// A to-do, and an event for the picked day, being typed.
    task_input: String,
    event_input: String,
    /// Why the last to-do, event or eject didn't go through.
    task_error: Option<String>,
    event_error: Option<String>,
    eject_error: Option<String>,
    /// An eject runs: no second one meanwhile.
    ejecting: bool,
    /// Running timers: when each ends, how long it was, and its name.
    timers: Vec<(Instant, Duration, String)>,
    /// The last tick, on both clocks: time spent suspended between.
    ticked: (Instant, jiff::Timestamp),
    /// A timer's own length being typed, in minutes, maybe with a name.
    timer_input: String,
    /// Alarms set, kept across restarts; one being typed.
    alarms: Vec<crate::alarms::Alarm>,
    alarm_input: String,
    /// Headsets that switch between music and calls, while their page shows.
    bt_cards: Vec<audio::BtCard>,
    /// The connection's name servers: ours, or (None) its own or unknown.
    dns: Option<sys::Dns>,
    /// The battery's charge limit, where it has one: its path, on, and where it stops.
    charge_limit: Option<(zbus::OwnedObjectPath, bool, u8)>,
    /// Whether "charged, you can unplug" was told for this charge.
    charge_alert: sys::ChargeAlert,
    /// The keyboard's backlight: name, level, most.
    keyboard_light: Option<(String, u32, u32)>,
    /// Game Mode: None, not installed; and whether we hold it on.
    gamemode: Option<bool>,
    gamemode_held: bool,
    /// gpu-screen-recorder is there; a recording: since when, and its stop.
    recorder: bool,
    recording: Option<(Instant, tokio::sync::oneshot::Sender<()>)>,
    /// Why the last recording ended by itself, and when, shown a moment.
    record_error: Option<(String, Instant)>,
    /// When Wi-Fi last dropped, while that's shown; and whether it was up.
    wifi_lost: Option<Instant>,
    wifi_was_up: bool,
    /// The user's tiles whose status says on; when last asked.
    custom_on: Vec<u32>,
    custom_asked: Option<Instant>,
    custom_polling: bool,
    /// The user's script cards' output, by id.
    scripts: HashMap<u32, script::State>,
    pomodoro: pomodoro::Pomodoro,
    /// Minutes focused by day.
    focus_days: pomodoro::Days,
    weather: Option<Weather>,
    /// When the weather was last asked for, and which ask is the latest.
    weather_read: Option<Instant>,
    weather_asked: u64,
    /// The weather alerts given whose spell goes on.
    weather_alerted: Vec<weather_alerts::Kind>,
    /// The pollen told of, and on which of the place's days.
    pollen_alerted: Vec<(crate::air::Pollen, civil::Date)>,
    /// When the forecast last came into view, for its bars to grow in.
    weather_shown: Instant,
    /// The place on the card: 0 the main one, then `weather_places`'. Back
    /// to the main one at each opening.
    weather_index: usize,
    /// The other places' weather, by `weather::key`, and when it was read.
    weather_others: HashMap<(i64, i64), (Instant, Weather)>,
    /// The other places being read now: a spinner on the card meanwhile.
    weather_reading: HashSet<(i64, i64)>,
    /// The place shown before one not read yet: its card's size is kept.
    weather_before: usize,
    /// The card last wheeled to another place: once a turn (see MonthWheel).
    weather_turned: Option<Instant>,
    /// The card last opened or closed, and when: it folds over a moment.
    toggled: Option<(&'static str, Instant)>,
    /// The refresh button last clicked, and when: it turns once.
    spun: Option<(&'static str, Instant)>,
    /// When the Wi-Fi was last asked to look for networks.
    scanned: Option<Instant>,
    /// The Bluetooth device being paired, and what went wrong with the last.
    bt_pairing: Option<OwnedObjectPath>,
    bt_error: Option<String>,
    /// Whether we asked BlueZ to look for devices.
    bt_looking: bool,
    /// The notification that just came, and when: it slides in, and the bell
    /// on the panel rings.
    notified: Option<(u64, Instant)>,
    /// Notifications up to this key were in view as the popup closed:
    /// read, so they wait under "More" with the rest.
    seen: u64,
    /// The last key as the popup closed: `seen` once it opens again, as
    /// closing it may still draw it a frame or two.
    shown: u64,
    /// The header's bell pressed: the notifications above "More", read or not.
    bell: bool,
    /// The calendar's month last turned: forward or back, and when.
    month_turned: Option<(bool, Instant)>,
    /// When the page shown was gone to: it slides in.
    paged: Instant,
    /// The tile last clicked, and when: its icon wobbles for a moment.
    tapped: Option<(Tile, Instant)>,
    /// A focus just done: when the confetti from the pomodoro's ring
    /// started; and when one was owed, the ring out of sight.
    confetti: Option<Instant>,
    confetti_owed: Option<Instant>,
    /// The tiles a scene just changed, in grid order, and when: they light
    /// up one after another.
    waved: Option<(Vec<Tile>, Instant)>,
    /// Newest first.
    notifications: Vec<Notification>,
    /// Put off for later: out of sight, kept with the rest.
    snoozed: Vec<Notification>,
    /// Apps whose notifications are shown all, not only the newest.
    groups_open: HashSet<String>,
    /// The app whose group was last opened or closed: it folds.
    group_toggled: Option<String>,
    /// The last notification key given.
    keys: u64,
    /// Running as the standalone `--widgets` layer-shell daemon.
    mode_widgets: bool,
    /// Active desktop widget stack layer-shell surfaces mapped to `DesktopStack::id`.
    widget_surfaces: HashMap<window::Id, u32>,
    /// Last Wayland layer-shell properties applied to each stack surface.
    widget_applied: HashMap<window::Id, desktop_widgets::AppliedSurface>,
    /// Fullscreen desktop layout editor overlay surface, when open.
    grid_overlay: Option<window::Id>,
    /// Selected stack inside the desktop layout editor.
    selected_stack: Option<u32>,
    /// Selected card inside the desktop layout editor.
    selected_card: Option<Section>,
    /// Open the grid editor once initialization finishes.
    pending_edit: bool,
    /// Widget gallery drawer open inside the grid editor.
    grid_drawer_open: bool,
    /// True once `screen` has been measured from the compositor overlay bounds.
    desktop_bounds_measured: bool,
    /// Safe insets reserved by enabled non-autohide COSMIC panels and docks.
    panel_insets: widgets::SafeInsets,
    /// Whether the applet's panel popup is currently open (yields Top/Overlay stacks to Bottom).
    applet_popup_open: bool,
    /// Connected Wayland outputs reported by the compositor (`--widgets` & applet).
    desktop_outputs: Vec<desktop_widgets::OutputEntry>,
    /// Selected monitor connector in the Layout Editor (`None` = Active/Auto).
    editor_output: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Toggle,
    Close,
    /// Esc: back to the main page, or the popup closed.
    Escape,
    /// `--toggle`, from the keyboard shortcut.
    Shortcut,
    /// Tab (true with Shift: backwards).
    Tab(bool),
    /// A popup got the keyboard.
    PopupFocused(window::Id),
    /// Typed on the popup with no field taking it: the search, longer.
    SearchType(String),
    /// Backspace: the search a letter shorter.
    SearchBack,
    /// Enter: the selected thing found.
    SearchGo,
    /// Arrow up/down: move selection through search results.
    SearchMove(isize),
    SearchClear,
    /// The wheel over a window: on the panel's, the volume.
    Wheel(window::Id, iced::mouse::ScrollDelta),
    /// A middle click on a window: on the panel's, mute.
    Middle(window::Id),
    /// The wheel over the calendar: up a month or down one.
    MonthWheel(iced::mouse::ScrollDelta),
    Closed(window::Id),
    Page(Page),
    /// One of COSMIC's tiling and window settings changed on its page.
    Windowing(Windowing),
    Screen(
        String,
        Option<(u32, u32)>,
        (i32, i32),
        desktop_widgets::WlOutput,
    ),
    OutputGone(desktop_widgets::WlOutput),
    Tick,
    /// Where the popup's surfaces are drawn: the frost goes behind them only.
    Frost(u64, Vec<frost::Pane>),
    KeepAwake(Option<u32>),
    Details(Option<sys::Details>),
    /// The network's name and its password, if it could be read.
    WifiPassword(String, Option<String>),
    Copy(String),
    ShowQr(bool),
    Monitors(Vec<ddc::Monitor>),
    Displays(Vec<displays::Display>),
    DisplayOn(String, bool),
    DisplayScale(String, f32),
    /// The first shows what the second does.
    Mirror(String, String),
    Drives(Vec<sys::Drive>),
    User(Option<sys::User>),
    SeekDrag(f32),
    Docker(Option<Vec<docker::Stack>>),
    DockerRefresh,
    /// A stack opened or closed, by name.
    DockerStack(String),
    /// A container's log, or a shell in it, by id.
    DockerLogs(String),
    DockerShell(String),
    /// "start", "stop" or "restart": a container by id, a stack by name.
    DockerContainer(&'static str, String),
    DockerStackAction(&'static str, String),
    /// One is done (its key), and the stacks as they are now.
    DockerDone(String, Option<Vec<docker::Stack>>),
    /// A terminal in a stack's folder.
    DockerFolder(String),
    Usage(Vec<usage::Provider>),
    /// A surface (the panel's tooltip) to make or remove.
    Surface(cosmic::surface::Action<Message>),
    UsageRefresh,
    SshHosts(Vec<dev::SshHost>),
    SshInput(String),
    /// Connect: to a config host, or a destination typed.
    Ssh(String),
    Ports(Vec<dev::Port>),
    PortsRefresh,
    PortsQuery(String),
    /// Read by memory (or processor).
    Processes(bool, Vec<dev::Process>),
    ProcessesBy(bool),
    End(u32),
    Vms(Option<Vec<dev::Vm>>),
    /// "start" or "shutdown", by name.
    VmAction(&'static str, String),
    /// An action about to happen, asked first (by its key); None: not after all.
    Confirm(Option<String>),
    VmDone(String),
    Phone(Option<Vec<phone::Device>>),
    PhoneChanged,
    /// To a device by its id: a plugin's method ("findmyphone", "ring").
    PhoneSend(String, &'static str, &'static str),
    /// The clipboard read, to send to the device as text.
    PhoneClipboard(String),
    PhoneShareText(String, Option<String>),
    /// Files to pick and send to the device.
    PhoneSendFiles(String),
    /// A phone notification, by its object.
    PhoneDismiss(String),
    Tailscale(Option<tailscale::Status>),
    TailscaleRefresh,
    TailscaleToggle(bool),
    TailscalePeersToggle,
    TailscaleExitNode(Option<String>),
    TailscaleSsh(String),
    TailscaleDone(Result<(), String>, Option<tailscale::Status>),
    /// Text or image just copied somewhere.
    ClipboardRead(crate::clipboard::Captured),
    ClipboardThumbs(Vec<(String, image::RgbaImage)>),
    CopyCode(String),
    ClipboardCopyImage(String),
    ClipboardQuery(String),
    ClipboardToggle,
    ClipboardPin(u64),
    ClipboardDelete(u64),
    ClipboardClear,
    GitRepos(Vec<crate::git::Repo>),
    GitRefresh,
    GitOpenTerminal(String),
    UptimeStatuses(Vec<crate::uptime::Status>),
    UptimeRefresh,
    Backups(Vec<crate::backups::Source>),
    BackupsRefresh,
    RecentFiles(Vec<crate::recent_files::RecentFile>),
    RecentFileThumbs(Vec<((String, i64), image::RgbaImage)>),
    RecentFilesToggle,
    RecentFilesRefresh,
    RecentFileOpen(String),
    RecentFileFolder(String),
    EnableRecentFiles,
    HaEntities(Result<Vec<crate::homeassistant::Entity>, String>),
    HaRefresh,
    HaToggle(String),
    HabitInput(String),
    HabitAdd,
    HabitQuickAdd(String),
    HabitToggle(u32),
    HabitDelete(u32),
    OcrReady(bool),
    OcrDone(Result<Option<String>, String>),
    QuickTask(String),
    QuickNote(String),
    EyeCareToggle(bool),
    AppPoll,
    /// The processes running; None: not read this time.
    AppsRunning(Option<Vec<String>>),
    InstalledApps(Vec<crate::apps::DesktopApp>),
    WindowsCapture,
    WindowActivate(String),
    WindowClose(String),
    LaunchApp(String),
    Ended(Vec<dev::Port>, bool, Vec<dev::Process>),
    Console(String),
    /// The services of the system (false) or the user.
    Services(bool, Option<Vec<services::Unit>>),
    ServicesScope(bool),
    ServicesQuery(String),
    /// "start", "stop" or "restart", by the unit's name.
    ServiceAction(&'static str, String),
    ServiceDone(String, Result<(), String>),
    ServiceLogs(String),
    PinService(String),
    Note(iced::widget::text_editor::Action),
    /// A to-do line of the note ticked or unticked, by its line number.
    NoteCheck(usize),
    /// Completed to-do lines removed from the note.
    NoteClearDone,
    Seek,
    Eject(sys::Drive),
    Ejected(Result<(), String>, Vec<sys::Drive>),
    OpenPath(String),
    /// A monitor's brightness, 0..1.
    MonitorLevel(u8, f32),
    MonitorWritten(u8),
    FocusDnd(bool),
    Frame,
    Changed(Source),
    AudioChanged,
    FlagsChanged,
    Network(Option<Network>),
    Bluetooth(Option<Bluetooth>),
    Battery(Option<BatteryState>, Vec<sys::Peripheral>),
    Profiles(Option<Profiles>),
    Brightness(Option<f32>),
    Audio(Audio),
    Media(Option<Media>),
    /// Show this player (a bus name) of several.
    MediaPlayer(String),
    /// The wheel over the player: the next or the one before.
    MediaWheel(iced::mouse::ScrollDelta),
    Events(civil::Date, Option<HashMap<civil::Date, Vec<Event>>>),
    /// Today's events read again, for the next meeting.
    ReadToday,
    TodayEvents(civil::Date, Option<Vec<Event>>),
    /// The agenda's week from a day.
    Agenda(civil::Date, Option<HashMap<civil::Date, Vec<Event>>>),
    /// The calendar open on the agenda (true) or the month.
    CalendarAgenda(bool),
    /// The event to count the days down to; none: no more.
    Countdown(Option<calendar::Countdown>),
    CheckCamera,
    A11y(desktop::A11y),
    Reader(desktop::ReaderResponse),
    Workspaces(workspaces::Event),
    /// Switch to the keyboard layout at this place in the list.
    KeyboardLayout(usize),
    Inhibited(Option<u32>),
    ToggleCalendar,
    Camera(Vec<String>),
    TileClick(Tile),
    Volume(f32),
    MicVolume(f32),
    /// The sound card's outputs (false) or inputs list, opened or closed.
    Picking(bool),
    /// The outputs under what plays, opened or closed.
    IslandOutputs,
    SetBrightness(f32),
    Written(Slider),
    Released,
    Mute,
    Output(String),
    Join(AccessPoint),
    Connect(OwnedObjectPath),
    Disconnect(OwnedObjectPath),
    SetWifi(bool),
    SetBluetooth(bool),
    SetHotspot(bool),
    HotspotPassword(Option<String>),
    CheckUpdates,
    Input(String),
    OpenUrl(String),
    /// The line about Orbit's update put away; true: its release notes opened.
    WhatsNew(bool),
    PomodoroToggle,
    PomodoroSkip,
    PomodoroReset,
    PomodoroPanel(bool),
    PomodoroPreset(u16, u16, u16),
    ChargeAlert(bool),
    StreamVolume(u32, f32),
    StreamRelease,
    /// A seek or an app's volume, unchanged for a moment: done (arrows and
    /// Ctrl+wheel move a slider with no release after).
    DragSettled(u64),
    StreamMute(u32),
    ToggleMixer,
    Updates(usize),
    BtConnect(OwnedObjectPath, bool),
    BtPair(OwnedObjectPath),
    BtPaired(Result<(), String>),
    Profile(String),
    MediaControl(&'static str),
    Day(jiff::civil::Date),
    /// A week's number clicked, by the day its row starts on.
    Week(jiff::civil::Date),
    PrevMonth,
    Today,
    NextMonth,
    Secret(agent::Event),
    PasswordInput(String),
    Remember(bool),
    PasswordSubmit,
    PasswordCancel,
    /// The settings window, opened (or brought up), optionally on a card's page.
    OpenSettings(Option<&'static str>),
    /// The same, on a card's page (from the search).
    OpenCardSettings(Option<Section>),
    /// Orbit's settings saved: read again.
    PrefsChanged,
    CheckWeather,
    Weather(u64, Option<Weather>),
    ToggleWeather,
    /// The card's place: 0 the main one.
    WeatherPlace(usize),
    WeatherWheel(iced::mouse::ScrollDelta),
    OtherWeather((i64, i64), Option<Weather>),
    Notification(notifications::Event),
    NotificationOpen(u64),
    /// One of its app's own actions, by key.
    NotificationAction(u64, String),
    NotificationDismiss(u64),
    NotificationsClear,
    NotificationSnooze(u64),
    /// Its app's notifications kept no more, nor these.
    NotificationMute(String),
    NotificationsDismissApp(String),
    NotificationGroup(String),
    NotificationsLoaded(Vec<Notification>),
    ToggleNotifications,
    /// What's under "More" shown, or put away.
    More,
    /// The notifications above "More", or back under it.
    Bell,
    System(Option<system::Sample>),
    Traffic(Option<system::Traffic>),
    Sensors(system::Sensors),
    Disks(Vec<system::Disk>),
    BatteryHealth(Option<sys::BatteryHealth>),
    Tasks(Option<Vec<tasks::Task>>),
    /// By its UID: the list may have been read again meanwhile.
    CompleteTask(String),
    TaskDone(String, Option<Vec<tasks::Task>>),
    TaskInput(String),
    AddTask,
    EventInput(String),
    AddEvent,
    /// What was typed, and whether it was added.
    EventAdded(String, Result<(), String>),
    TaskAdded(String, Result<(), String>, Option<Vec<tasks::Task>>),
    /// A timer this long, and its name (or none).
    StartTimer(Duration, String),
    /// An alarm added directly from popup search.
    QuickAlarm(civil::Time, String),
    /// By when it ends: others may have ended meanwhile.
    StopTimer(Instant),
    TimerInput(String),
    AlarmInput(String),
    /// The alarm typed, set.
    AddAlarm,
    RemoveAlarm(u32),
    AlarmRepeat(u32),
    SnoozeAlarm(String),
    /// The connected headsets that switch between music and calls.
    BtCards(Vec<audio::BtCard>),
    /// A card set to a profile.
    BtProfile(String, String),
    /// The extras read when the popup opens.
    Extras(Option<sys::Dns>, Option<(zbus::OwnedObjectPath, bool, u8)>, Option<(String, u32, u32)>, Option<bool>),
    SetDns(sys::Dns),
    SetChargeLimit(bool),
    KeyboardLight(f32),
    GameModeHeld(bool),
    Recorder(bool),
    /// A recording ended (by when it began): saved, or why not.
    Recorded(Instant, Result<String, String>),
    /// One of Orbit's notifications sent (its id), and what its buttons do.
    Noted(Option<u32>, Followup),
    NoteAnswer(desktop::Answer),
    /// A color picked, "#rrggbb"; None: cancelled.
    Picked(Result<Option<String>, String>),
    RunCustom(u32),
    CustomOn(Vec<u32>),
    /// A script card's output, by its id; run it again now; a command of
    /// its rows or buttons, then it again.
    Script(u32, Result<script::Output, String>),
    ScriptRun(u32),
    ScriptCommand(u32, String),
    Spawn(&'static str, &'static [&'static str]),
    HeaderMenu(Option<HeaderMenu>),
    /// The header's menu drawn at a new size: its blur asked for again.
    MenuFrost(window::Id, iced::Size),
    OpenDesktopGrid,
    WidgetIpc(widgets::Command),
    GridClose,
    StackSelect {
        stack: Option<u32>,
        card: Option<Section>,
    },
    StackPin(Section),
    StackUnpin(Option<u32>, Section),
    StackMove {
        id: u32,
        x: i32,
        y: i32,
        screen: (u32, u32),
    },
    StackResize {
        id: u32,
        width: u32,
        screen: (u32, u32),
    },
    StackMoveCard {
        source_stack: u32,
        section: Section,
        target_stack: Option<u32>,
        index: Option<usize>,
        drop_pos: (i32, i32),
        screen: (u32, u32),
    },
    StackSetLayer(u32, Option<WidgetLayer>),
    StackSetDefaultLayer(WidgetLayer),
    StackToggleClickThrough(u32),
    StackTogglePopup(Section),
    StackTogglePanelInfo(Section),
    StackSetGap(i16),
    StackSnapEdge(u32, bool),
    StackSetOutput(u32, Option<String>),
    EditorSelectOutput(Option<String>),
    GridToggleDrawer,
    DesktopBounds(u32, u32),
    WindowResized(window::Id, iced::Size),
    None,
}

/// The header's two menus: what acts on the user (locking, logging out)
/// under their name, what acts on the machine under the power button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderMenu {
    Account,
    Power,
}

impl HeaderMenu {
    /// Its button's name, for `frost::anchor`.
    fn anchor(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::Power => "power",
        }
    }
}

/// The header's menus' width.
const MENU_WIDTH: f32 = 220.0;

fn run(future: impl Future<Output = Message> + Send + 'static) -> app::Task<Message> {
    Task::future(async move { cosmic::action::app(future.await) })
}

fn fire(future: impl Future<Output = ()> + Send + 'static) -> app::Task<Message> {
    run(async move {
        future.await;
        Message::None
    })
}

/// What a button on one of Orbit's own notifications does.
#[derive(Clone, Debug)]
pub enum Followup {
    /// A meeting's link.
    Join(String),
    /// A recording's file.
    Recording(String),
    Weather,
    /// Snooze a rung alarm for 5 minutes.
    SnoozeAlarm { name: String },
}

/// A notification with buttons (key, label); remembered by its id.
fn notify_with(summary: String, body: String, actions: Vec<(&'static str, String)>, followup: Followup) -> app::Task<Message> {
    run(async move { Message::Noted(desktop::notify_with(summary, body, actions).await, followup) })
}

/// What a notification's button (or a click on it, "default") asks for.
fn follow(followup: &Followup, key: &str, popup_open: bool) -> Option<Message> {
    match (followup, key) {
        (Followup::Join(link), "default" | "join") => Some(Message::OpenUrl(link.clone())),
        (Followup::Recording(path), "default") => Some(Message::OpenPath(path.clone())),
        (Followup::Recording(path), "folder") => {
            std::path::Path::new(path).parent().map(|dir| Message::OpenPath(dir.to_string_lossy().into_owned()))
        }
        (Followup::Weather, "default") if !popup_open => Some(Message::Toggle),
        (Followup::SnoozeAlarm { name }, "snooze") => Some(Message::SnoozeAlarm(name.clone())),
        _ => None,
    }
}

fn log<T>(what: &str, result: zbus::Result<T>) {
    if let Err(err) = result {
        tracing::warn!("{what}: {err}");
    }
}

pub(crate) fn profile_name(profile: &str) -> &'static str {
    match profile {
        "performance" => T.performance,
        "power-saver" => T.power_saver,
        _ => T.balanced,
    }
}

/// What a power profile does, under its name.
fn profile_hint(profile: &str) -> &'static str {
    match profile {
        "performance" => T.performance_hint,
        "power-saver" => T.power_saver_hint,
        _ => T.balanced_hint,
    }
}

fn wifi_icon(strength: u8) -> &'static str {
    match strength {
        0..=24 => "network-wireless-signal-weak-symbolic",
        25..=49 => "network-wireless-signal-ok-symbolic",
        50..=74 => "network-wireless-signal-good-symbolic",
        _ => "network-wireless-signal-excellent-symbolic",
    }
}

/// A tile as shown: icon, subtitle, lit, and the page with more of it.
struct TileView {
    icon: icon::Handle,
    title: String,
    subtitle: String,
    on: bool,
    page: Option<Page>,
}

impl App {
    fn refresh(&mut self, source: Source) -> app::Task<Message> {
        if !self.pending.insert(source) {
            // News during a read: read again once this one is in.
            self.dirty.insert(source);
            return Task::none();
        }
        // Signals come in bursts: wait for the burst to pass.
        let wait = || tokio::time::sleep(Duration::from_millis(250));
        match source {
            Source::Network => run(async move {
                wait().await;
                Message::Network(sys::network().await.inspect_err(|e| tracing::warn!("network: {e}")).ok())
            }),
            Source::Bluetooth => run(async move {
                wait().await;
                Message::Bluetooth(sys::bluetooth().await.ok())
            }),
            Source::Battery => run(async move {
                wait().await;
                let (battery, peripherals) = tokio::join!(sys::battery(), sys::peripherals());
                Message::Battery(battery.ok().flatten(), peripherals.unwrap_or_default())
            }),
            Source::Profiles => run(async move {
                wait().await;
                Message::Profiles(sys::profiles().await.ok())
            }),
            Source::Brightness => run(async move {
                wait().await;
                Message::Brightness(sys::brightness().await.ok().flatten())
            }),
            Source::Media => {
                let chosen = self.chosen_player.clone();
                run(async move {
                    wait().await;
                    Message::Media(media::read(chosen).await)
                })
            }
        }
    }

    /// Sets a slider's value: one write at a time each, always the latest
    /// value, so a drag's steps can't land out of order. `None`: a write is
    /// done, start the next if one waits.
    fn write(&mut self, slider: Slider, level: Option<f32>) -> app::Task<Message> {
        let index = slider as usize;
        match level {
            Some(level) => self.waiting[index] = Some(level),
            None => self.writing[index] = false,
        }
        if self.writing[index] {
            return Task::none();
        }
        let Some(level) = self.waiting[index].take() else { return Task::none() };
        self.writing[index] = true;
        let light = self.keyboard_light.clone();
        run(async move {
            match slider {
                Slider::Volume => audio::set_volume(level).await,
                Slider::Brightness => log("brightness", sys::set_brightness(level).await),
                Slider::Mic => audio::set_mic_volume(level).await,
                Slider::KeyboardLight => {
                    if let Some((name, _, max)) = light {
                        log("keyboard light", sys::set_keyboard_light(name, (level * max as f32).round() as u32).await);
                    }
                }
            }
            Message::Written(slider)
        })
    }

    /// A read is in: another, if news came meanwhile.
    fn settled(&mut self, source: Source) -> app::Task<Message> {
        self.pending.remove(&source);
        if self.dirty.remove(&source) { self.refresh(source) } else { Task::none() }
    }

    /// The shown month's events, and the agenda's when it's shown, unless
    /// read in the last few minutes.
    fn load_events(&mut self) -> app::Task<Message> {
        let agenda = self.load_agenda();
        let first = self.visible;
        if self.events_read.is_some_and(|(month, at)| month == first && at.elapsed() < Duration::from_secs(300)) {
            return agenda;
        }
        self.events_read = Some((first, Instant::now()));
        Task::batch([agenda, run(async move { Message::Events(first, calendar::month(first).await) })])
    }

    /// The week ahead's events, for the agenda: read only while it's the
    /// calendar's view.
    fn load_agenda(&mut self) -> app::Task<Message> {
        let from = self.now.date();
        if !self.prefs.calendar_agenda
            || self.agenda_read.is_some_and(|(day, at)| day == from && at.elapsed() < Duration::from_secs(300))
        {
            return Task::none();
        }
        self.agenda_read = Some((from, Instant::now()));
        let days = self.prefs.agenda_days();
        run(async move { Message::Agenda(from, calendar::range(from, days).await) })
    }

    /// The countdown let go once its day has passed.
    fn expire_countdown(&mut self) {
        if self.prefs.countdown.as_ref().is_some_and(|to| to.days_left(self.now.date()).is_none()) {
            self.pref(|p| p.countdown = None);
        }
    }

    /// A seek or an app's volume set if it stays as it is for a moment.
    fn settle(&mut self) -> app::Task<Message> {
        self.drag_moved += 1;
        let moved = self.drag_moved;
        run(async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            Message::DragSettled(moved)
        })
    }

    /// Whole wheel notches: a mouse's each, a touchpad's every 40 pixels.
    fn notches(&mut self, delta: iced::mouse::ScrollDelta) -> f32 {
        match delta {
            iced::mouse::ScrollDelta::Lines { y, .. } if y == 0.0 => 0.0,
            iced::mouse::ScrollDelta::Lines { y, .. } => y.signum(),
            iced::mouse::ScrollDelta::Pixels { y, .. } => {
                self.wheel += y / 40.0;
                let steps = self.wheel.trunc();
                self.wheel -= steps;
                steps
            }
        }
    }

    fn adjusting(&self) -> bool {
        self.adjusting.is_some_and(|at| at.elapsed() < Duration::from_secs(1))
    }

    fn vpn_on(&self) -> bool {
        self.net.vpns.iter().any(|v| v.active.is_some())
    }

    fn airplane(&self) -> bool {
        !self.net.wifi_enabled && !self.bt.powered
    }

    fn tile(&self, tile: Tile) -> TileView {
        let on_off = |on: bool| if on { T.on } else { T.off }.to_string();
        let (icon, on, subtitle, page) = match tile {
            // Without Wi-Fi, its tile is the cable's.
            Tile::Wifi if self.net.wifi_device.is_none() => return self.tile(Tile::Wired),
            Tile::Wired => {
                let wired = self.net.primary.as_ref().filter(|p| p.wired);
                return TileView {
                    icon: named("network-wired-symbolic"),
                    title: T.wired.into(),
                    subtitle: wired.map_or(T.not_connected.into(), |p| p.name.clone()),
                    on: wired.is_some(),
                    page: wired.is_some().then_some(Page::Network),
                };
            }
            Tile::Wifi => {
                let ap = self.net.access_points.iter().find(|ap| ap.active);
                let subtitle = match ap {
                    Some(ap) => ap.ssid.clone(),
                    None if self.net.wifi_enabled => T.not_connected.into(),
                    None => T.off.into(),
                };
                let icon = match ap {
                    Some(ap) => wifi_icon(ap.strength),
                    None if self.net.wifi_enabled => "network-wireless-disconnected-symbolic",
                    None => "network-wireless-disabled-symbolic",
                };
                (named(icon), self.net.wifi_enabled, subtitle, Some(Page::Wifi))
            }
            Tile::Bluetooth => {
                let names: Vec<_> =
                    self.bt.devices.iter().filter(|d| d.connected).map(|d| d.name.as_str()).collect();
                let subtitle = if self.bt.powered && !names.is_empty() {
                    names.join(", ")
                } else {
                    on_off(self.bt.powered)
                };
                let icon = if self.bt.powered { "bluetooth-active-symbolic" } else { "bluetooth-disabled-symbolic" };
                (named(icon), self.bt.powered, subtitle, Some(Page::Bluetooth))
            }
            Tile::Vpn => {
                let active = self.net.vpns.iter().find(|v| v.active.is_some());
                let subtitle = match active {
                    Some(v) if v.active.as_ref().is_some_and(|a| a.1) => v.name.clone(),
                    Some(_) => T.connecting.into(),
                    None => T.off.into(),
                };
                (named("network-vpn-symbolic"), active.is_some(), subtitle, Some(Page::Vpn))
            }
            Tile::Power => {
                let active = &self.profiles.active;
                (
                    icons::power_profile(active),
                    !active.is_empty() && active != "balanced",
                    profile_name(active).into(),
                    Some(Page::Power),
                )
            }
            Tile::Dnd => (named("notification-disabled-symbolic"), self.dnd, on_off(self.dnd), None),
            Tile::Dark => (icons::dark_style(), self.dark, on_off(self.dark), None),
            Tile::Airplane => (named("airplane-mode-symbolic"), self.airplane(), on_off(self.airplane()), None),
            Tile::Mic => {
                let muted = self.audio.mic_muted;
                let icon = if muted { "microphone-sensitivity-muted-symbolic" } else { "audio-input-microphone-symbolic" };
                let subtitle = if muted { T.muted } else { T.on };
                (named(icon), muted, subtitle.into(), None)
            }
            Tile::KeepAwake => {
                let on = self.inhibit.is_some();
                let subtitle = match &self.awake_until {
                    Some((until, _)) if on => format!("→ {}", i18n::clock(until.time())),
                    _ => on_off(on),
                };
                (icons::keep_awake(), on, subtitle, Some(Page::KeepAwake))
            }
            Tile::Tiling => {
                let on = self.tiling.unwrap_or(false);
                (named("view-grid-symbolic"), on, on_off(on), Some(Page::Tiling))
            }
            Tile::Magnifier => {
                let on = self.magnifier.unwrap_or(false);
                (named("zoom-in-symbolic"), on, on_off(on), None)
            }
            Tile::InvertColors => {
                let on = self.screen_filter.is_some_and(|f| f.0);
                (named("preferences-color-symbolic"), on, on_off(on), None)
            }
            Tile::ScreenReader => {
                let on = self.screen_reader.unwrap_or(false);
                (named("preferences-desktop-accessibility-symbolic"), on, on_off(on), None)
            }
            Tile::HighContrast => {
                let on = self.core.system_theme().cosmic().is_high_contrast;
                (named("color-select-symbolic"), on, on_off(on), None)
            }
            // Shortcuts: never lit.
            Tile::Screenshot => (named("accessories-screenshot-symbolic"), false, String::new(), None),
            Tile::Workspaces => (named("view-app-grid-symbolic"), false, String::new(), None),
            Tile::Pomodoro => {
                let timer = &self.pomodoro;
                let subtitle = if timer.started() {
                    format!("{} · {}", self.phase_name(), pomodoro::clock(timer.remaining(Instant::now())))
                } else {
                    on_off(false)
                };
                (named("alarm-symbolic"), timer.running(), subtitle, Some(Page::Pomodoro))
            }
            Tile::Hotspot => {
                let hotspot = self.net.hotspot.as_ref();
                let on = hotspot.is_some_and(|h| h.active.is_some());
                let subtitle = match hotspot {
                    Some(h) if on => h.ssid.clone(),
                    _ => on_off(false),
                };
                (named("network-wireless-hotspot-symbolic"), on, subtitle, Some(Page::Hotspot))
            }
            Tile::Dns => {
                let name = match self.dns {
                    Some(choice) => choice.name().unwrap_or(T.automatic).to_string(),
                    None => String::new(),
                };
                let on = self.dns.is_some_and(|d| d != sys::Dns::Automatic);
                (named("network-server-symbolic"), on, name, Some(Page::Dns))
            }
            Tile::Displays => {
                let on: Vec<&str> = self.displays.iter().filter(|d| d.enabled).map(|d| d.name.as_str()).collect();
                (named("video-display-symbolic"), on.len() > 1, on.join(", "), Some(Page::Displays))
            }
            Tile::Drives => {
                let names: Vec<&str> = self.drives.iter().map(|d| d.name.as_str()).collect();
                (named("drive-removable-media-symbolic"), !names.is_empty(), names.join(", "), Some(Page::Drives))
            }
            Tile::GameMode => {
                let on = self.gamemode == Some(true);
                (named("input-gaming-symbolic"), on, on_off(on), None)
            }
            Tile::Record => {
                let subtitle = match (&self.recording, &self.record_error) {
                    (Some((since, _)), _) => pomodoro::clock(since.elapsed()),
                    (None, Some((err, at))) if at.elapsed() < Duration::from_secs(10) => err.clone(),
                    _ => String::new(),
                };
                (named("media-record-symbolic"), self.recording.is_some(), subtitle, None)
            }
            Tile::ColorPicker => (named("color-select-symbolic"), false, String::new(), None),
            Tile::Ocr => (named("scanner-symbolic"), false, String::new(), None),
            Tile::Custom(id) => {
                let custom = self.prefs.custom.iter().find(|c| c.id == id);
                let icon = custom.map_or("", |c| c.icon.as_str());
                let on = self.custom_on.contains(&id);
                let stateful = custom.is_some_and(|c| !c.status.trim().is_empty());
                let icon = named(if icon.trim().is_empty() { "application-x-executable-symbolic" } else { icon.trim() });
                (icon, on, if stateful { on_off(on) } else { String::new() }, None)
            }
            Tile::Scene(id) => {
                let scene = self.prefs.scenes.iter().find(|s| s.id == id);
                // Worked out each time, not kept: what it sets changes elsewhere too.
                let on = scene.is_some_and(|s| s.matches(&self.scene_now()));
                let icon = scene.map(|s| s.icon.trim()).filter(|i| !i.is_empty()).unwrap_or(crate::config::SCENE_ICONS[0]);
                (named(icon), on, on_off(on), None)
            }
            Tile::Keyboard => {
                let name = self.layouts.get(self.layout).map_or(String::new(), |l| l.name.clone());
                (named("input-keyboard-symbolic"), false, name, Some(Page::Keyboard))
            }
            Tile::Touchpad => {
                let on = self.touchpad.unwrap_or(false);
                let icon = if on { "input-touchpad-symbolic" } else { "touchpad-disabled-symbolic" };
                (named(icon), on, on_off(on), None)
            }
        };
        TileView { icon, title: self.tile_name(tile), subtitle, on, page }
    }

    fn click(&mut self, tile: Tile) -> app::Task<Message> {
        match tile {
            Tile::Wired => Task::none(),
            Tile::Wifi if self.net.wifi_device.is_none() => Task::none(),
            Tile::Wifi => {
                let on = !self.net.wifi_enabled;
                fire(async move { log("wifi", sys::set_wifi(on).await) })
            }
            Tile::Bluetooth => self.update(Message::SetBluetooth(!self.bt.powered)),
            Tile::Vpn => {
                let active: Vec<_> = self.net.vpns.iter().filter_map(|v| v.active.clone()).collect();
                if !active.is_empty() {
                    return Task::batch(active.into_iter().map(|(path, _)| self.update(Message::Disconnect(path))));
                }
                match self.net.vpns.first() {
                    // The one used last.
                    Some(vpn) => self.update(Message::Connect(vpn.path.clone())),
                    None => self.update(Message::Spawn("cosmic-settings", &["vpn"])),
                }
            }
            Tile::Power => {
                let list = &self.profiles.available;
                let at = list.iter().position(|p| *p == self.profiles.active).unwrap_or(0);
                match list.get((at + 1) % list.len().max(1)) {
                    Some(next) => self.update(Message::Profile(next.clone())),
                    None => Task::none(),
                }
            }
            Tile::Dnd => {
                self.dnd = !self.dnd;
                DND.set(self.dnd);
                Task::none()
            }
            Tile::Dark => {
                self.dark = !self.dark;
                DARK.set(self.dark);
                Task::none()
            }
            Tile::Airplane => {
                let on = self.airplane();
                let adapter = self.bt.adapter.clone();
                fire(async move {
                    log("wifi", sys::set_wifi(on).await);
                    if let Some(adapter) = adapter {
                        log("bluetooth", sys::set_bluetooth(adapter, on).await);
                    }
                })
            }
            Tile::Mic => fire(audio::toggle_mute(true)),
            // One request at a time: a double click would leave an
            // inhibition no one releases.
            Tile::KeepAwake if self.inhibiting => Task::none(),
            Tile::KeepAwake => self.update(Message::KeepAwake(if self.inhibit.is_some() { None } else { Some(0) })),
            Tile::Tiling => self.update(Message::Windowing(Windowing::Current(!self.tiling.unwrap_or(false)))),
            Tile::Magnifier => {
                if let (Some(tx), Some(on)) = (&self.a11y, self.magnifier) {
                    _ = tx.send(desktop::AccessibilityRequest::Magnifier(!on));
                }
                Task::none()
            }
            Tile::InvertColors => {
                if let (Some(tx), Some((inverted, filter))) = (&self.a11y, self.screen_filter) {
                    _ = tx.send(desktop::AccessibilityRequest::ScreenFilter { inverted: !inverted, filter });
                }
                Task::none()
            }
            Tile::ScreenReader => {
                if let (Some(tx), Some(on)) = (&self.reader, self.screen_reader) {
                    _ = tx.send(desktop::ReaderRequest::ScreenReader(!on));
                    self.screen_reader = Some(!on);
                }
                Task::none()
            }
            Tile::HighContrast => {
                desktop::set_high_contrast(!self.core.system_theme().cosmic().is_high_contrast);
                Task::none()
            }
            Tile::Screenshot => self.update(Message::Spawn("cosmic-screenshot", &[])),
            Tile::Workspaces => self.update(Message::Spawn("cosmic-workspaces", &[])),
            Tile::Pomodoro => self.update(Message::PomodoroToggle),
            Tile::Dns => self.update(Message::Page(Page::Dns)),
            Tile::Displays => self.update(Message::Page(Page::Displays)),
            Tile::Drives => self.update(Message::Page(Page::Drives)),
            Tile::Custom(id) => match self.prefs.custom.iter().find(|c| c.id == id) {
                Some(c) if c.confirm => self.update(Message::Page(Page::Confirm(id))),
                Some(_) => self.update(Message::RunCustom(id)),
                None => Task::none(),
            },
            Tile::Scene(id) => match self.prefs.scenes.iter().find(|s| s.id == id).cloned() {
                Some(scene) => self.apply_scene(scene),
                None => Task::none(),
            },
            Tile::GameMode => {
                let hold = !self.gamemode_held;
                self.gamemode = Some(hold);
                run(async move {
                    let done = desktop::hold_gamemode(hold).await;
                    Message::GameModeHeld(if done { hold } else { !hold })
                })
            }
            Tile::Record => match self.recording.take() {
                Some((_, stop)) => {
                    _ = stop.send(());
                    Task::none()
                }
                None => {
                    let (stop, stopped) = tokio::sync::oneshot::channel();
                    let since = Instant::now();
                    self.recording = Some((since, stop));
                    self.record_error = None;
                    let name = format!("{} {}.mp4", T.recording_file, self.now.strftime("%Y-%m-%d %H-%M-%S"));
                    // Closed: the portal asks which screen; the panel shows the time.
                    let record = run(async move { Message::Recorded(since, capture::record(name, stopped).await) });
                    Task::batch([self.close(), record])
                }
            },
            // The popup's out of the way first.
            Tile::ColorPicker => self.close().chain(run(async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                Message::Picked(capture::pick_color().await)
            })),
            Tile::Ocr => self.close().chain(run(async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                Message::OcrDone(capture::ocr_screen().await)
            })),
            // On to the next layout; with one, its page.
            Tile::Keyboard if self.layouts.len() > 1 => {
                self.update(Message::KeyboardLayout((self.layout + 1) % self.layouts.len()))
            }
            Tile::Keyboard => self.update(Message::Page(Page::Keyboard)),
            Tile::Hotspot => self.update(Message::SetHotspot(!self.net.hotspot.as_ref().is_some_and(|h| h.active.is_some()))),
            Tile::Touchpad => {
                let on = !self.touchpad.unwrap_or(false);
                desktop::set_touchpad(on);
                self.touchpad = Some(on);
                Task::none()
            }
        }
    }

    fn open(&mut self) -> app::Task<Message> {
        // Not kept as left: every card starts folded (here, not at the
        // closing: the setting may have changed since, or Orbit started anew).
        let p = &self.prefs;
        if preview().is_none() && !p.remember_open && (p.calendar_open || p.weather_open || p.mixer_open || p.notifications_open || p.recent_files_open) {
            self.pref(|p| {
                p.calendar_open = false;
                p.weather_open = false;
                p.mixer_open = false;
                p.notifications_open = false;
                p.recent_files_open = false;
            });
        }
        self.show()
    }

    /// The popup put up, its cards as they are.
    fn show(&mut self) -> app::Task<Message> {
        let Some(parent) = self.core.main_window_id() else {
            return Task::none();
        };
        let id = window::Id::unique();
        self.popup = Some(id);
        let notify_widgets = (!self.mode_widgets && !self.prefs.desktop_stacks.is_empty())
            .then(|| fire(widgets::send_popup_open(true)));
        // What the last showed is read: under "More" again, bell or not.
        self.seen = self.shown;
        self.bell = false;
        // It comes in every time, opened again right after closing too: a
        // frame is some 4 ms of drawing, well inside a 60 Hz screen's 16.
        self.opened = Instant::now();
        self.far_panels = self.read_far_panels();
        // A new surface: its blur asked for afresh, whatever the last one had.
        self.frost_epoch += 1;
        self.header_menu = None;
        // The icon's tooltip goes: libcosmic leaves it under the popup.
        let untip = cosmic::task::message(cosmic::Action::Surface(surface::Action::DestroyTooltipPopup));
        if self.page != Page::Password {
            self.page = Page::Main;
        }
        // Nothing armed, no error from before, nothing typed.
        self.confirming = None;
        self.eject_error = None;
        self.task_error = None;
        self.event_error = None;
        self.clear_search();
        self.island_outputs = false;
        // The load from now: not averaged over the time closed.
        self.sample = None;
        self.cpu_history.clear();
        self.net_history.clear();
        self.cheer();
        self.weather_index = 0;
        // The calendar opens on today, whatever month was left shown.
        let today = self.now.date();
        let mut tasks = vec![untip];
        if let Some(t) = notify_widgets {
            tasks.push(t);
        }
        if self.visible != today.first_of_month() {
            self.selected = today;
            self.visible = today.first_of_month();
            self.week_shown = None;
            tasks.push(self.load_events());
        }
        if self.read_on_open.is_none_or(|at| at.elapsed() > REREAD) {
            self.read_on_open = Some(Instant::now());
            tasks.extend(self.read_shown());
            // Waiting updates counted again: they may have been installed
            // since (the hourly count would show them for up to an hour).
            if self.updates > 0 {
                tasks.push(self.update(Message::CheckUpdates));
            }
        }
        tasks.push(cosmic::surface::surface_task(surface::action::app_popup(
            // Orbit asks for the blur itself, behind its surfaces only (see
            // frost.rs). Full screen, the whole of it is frosted as before.
            |app: &Self| surface::action::LiveSettings {
                blur: (app.prefs.layout != Layout::Fullscreen).then_some(false),
                ..Default::default()
            },
            move |app: &mut Self| {
                let applet = &app.core.applet;
                let mut settings = applet.get_popup_settings(parent, id, None, None, None);
                // COSMIC's anchor is one icon wide, at the button's start.
                // Orbit's button holds many, so the popup would sit under the
                // first. Under the whole button it's centred on all of them,
                // and slides to the screen's edge when that runs past it.
                if let Some(at) = frost::anchored(PANEL_BUTTON).filter(|r| r.width >= 1.0 && r.height >= 1.0) {
                    settings.positioner.anchor_rect = iced::Rectangle {
                        x: at.x.round() as i32,
                        y: at.y.round() as i32,
                        width: at.width.round() as i32,
                        height: at.height.round() as i32,
                    };
                }
                let (w, h) = app.screen;
                // What the panel takes, and a little air.
                let panel = app.panel_room() as u32;
                // And a dock at the far edge too, but full screen covers it.
                let docked = (app.panel_room() + app.far_panels) as u32;
                let p = &mut settings.positioner;
                let width = app.main_width();
                match app.prefs.layout {
                    Layout::Dropdown => {
                        p.size_limits = Limits::NONE
                            .min_width(width.min(WIDTH))
                            .max_width(width)
                            .min_height(1.0)
                            .max_height(h.saturating_sub(docked) as f32);
                    }
                    Layout::Side | Layout::SideLeft => {
                        let size = (width as u32 + 40, h.saturating_sub(docked));
                        // Far to its side: the compositor slides it back to the edge.
                        p.offset.0 = if app.prefs.layout == Layout::Side { w as i32 } else { -(w as i32) };
                        p.size = Some(size);
                        p.size_limits = Limits::NONE.width(size.0 as f32).height(size.1 as f32);
                    }
                    Layout::Fullscreen => {
                        let size = (w, h.saturating_sub(panel));
                        p.size = Some(size);
                        p.size_limits = Limits::NONE.width(size.0 as f32).height(size.1 as f32);
                    }
                }
                // Slide and resize to stay on screen.
                p.constraint_adjustment = 1 | 2 | 16 | 32;
                settings
            },
            None,
        )));
        Task::batch(tasks)
    }

    /// What the cards and tiles shown need, read as the popup opens. Only
    /// those: the others cost nothing.
    /// The cards that ask the network or walk folders, those of them
    /// `shows` says are in sight: read, and when noted. In a preview
    /// nothing of the user's is asked: what comes back is made up anyway.
    fn read_slow(&mut self, shows: impl Fn(Section) -> bool) -> Vec<app::Task<Message>> {
        self.slow_at = Some(Instant::now());
        let read = [
            (Section::Tailscale, self.read_tailscale()),
            (Section::Git, self.read_git()),
            (Section::Uptime, self.read_uptime()),
            (Section::Backups, self.read_backups()),
            (Section::HomeAssistant, self.read_ha(None)),
        ];
        read.into_iter().filter(|(section, _)| shows(*section)).map(|(_, task)| task).collect()
    }

    fn read_tailscale(&self) -> app::Task<Message> {
        run(async { Message::Tailscale(if private() { None } else { tailscale::status().await }) })
    }

    fn read_git(&self) -> app::Task<Message> {
        let roots = if private() { Vec::new() } else { self.prefs.git_roots.clone() };
        run(async move { Message::GitRepos(crate::git::scan(roots).await) })
    }

    fn read_uptime(&self) -> app::Task<Message> {
        let endpoints = if private() { Vec::new() } else { self.prefs.uptime_endpoints.clone() };
        run(async move { Message::UptimeStatuses(crate::uptime::check_all(endpoints).await) })
    }

    fn read_backups(&self) -> app::Task<Message> {
        let command = self.prefs.backup_custom_cmd.clone();
        run(async move { Message::Backups(if private() { Vec::new() } else { crate::backups::scan(command).await }) })
    }

    fn read_recent_files(&mut self) -> app::Task<Message> {
        if private() {
            return run(async { Message::RecentFiles(crate::recent_files::preview()) });
        }
        if self.recent_files_scanning {
            return Task::none();
        }
        self.recent_files_scanning = true;
        self.recent_files_at = Some(Instant::now());
        let prefs = self.prefs.recent_files.clone();
        run(async move { Message::RecentFiles(crate::recent_files::scan(prefs).await) })
    }

    fn read_recent_file_thumbs(&mut self) -> app::Task<Message> {
        self.recent_file_thumbs.retain(|path, (ts, _)| {
            self.recent_files.iter().any(|f| f.path == *path && f.timestamp == *ts)
        });
        if self.prefs.recent_files.view != crate::recent_files::RecentFilesView::Grid {
            return Task::none();
        }
        if private() {
            for ((path, ts), thumb) in crate::recent_files::sample_thumbs_for(&self.recent_files) {
                self.recent_file_thumbs.insert(path, (ts, Some(picture(thumb))));
            }
            return Task::none();
        }
        let missing: Vec<(String, i64)> = self
            .recent_files
            .iter()
            .filter(|f| self.recent_file_thumbs.get(f.path.as_str()).is_none_or(|(ts, _)| *ts != f.timestamp))
            .map(|f| (f.path.clone(), f.timestamp))
            .collect();
        if missing.is_empty() {
            return Task::none();
        }
        for (path, ts) in &missing {
            self.recent_file_thumbs.insert(path.clone(), (*ts, None));
        }
        run(async move { Message::RecentFileThumbs(crate::recent_files::load_thumbs(missing).await) })
    }

    fn read_shown(&mut self) -> Vec<app::Task<Message>> {
        let (sections, tiles) = (self.prefs.sections.clone(), self.prefs.tiles.clone());
        let desktop_stacks = self.prefs.desktop_stacks.clone();
        let popup_also = self.prefs.desktop_popup_also.clone();
        let mode_widgets = self.mode_widgets;
        let shows = |s: Section| {
            let pinned = desktop_stacks.iter().any(|st| st.cards.contains(&s));
            if mode_widgets {
                pinned
            } else {
                sections.contains(&s) && (!pinned || popup_also.contains(&s))
            }
        };
        let tiled = |t: Tile| shows(Section::Controls) && tiles.contains(&t);
        let mut tasks = Vec::new();
        // Today's events: the calendar's, and the island's meeting about to start.
        if shows(Section::Calendar) || shows(Section::Island) {
            tasks.push(self.load_events());
        }
        if shows(Section::Island) {
            tasks.push(self.refresh(Source::Media));
        }
        // DNS, the charge limit, the keyboard's light and Game Mode: tiles and a slider.
        if shows(Section::Controls) {
            tasks.push(run(extras()));
        }
        if tiled(Tile::Displays) {
            tasks.push(run(async { Message::Displays(displays::list().await) }));
        }
        if shows(Section::System) {
            tasks.push(run(async { Message::Disks(system::disks().await) }));
        }
        if tiled(Tile::Drives) {
            tasks.push(run(async { Message::Drives(sys::drives().await.unwrap_or_default()) }));
        }
        if tiled(Tile::Record) {
            tasks.push(run(async { Message::Recorder(capture::recorder().await) }));
        }
        if tiled(Tile::Ocr) {
            tasks.push(run(async { Message::OcrReady(capture::ocr_available().await) }));
        }
        if shows(Section::Usage) && self.usage_at.is_none_or(|at| at.elapsed() > Duration::from_secs(60)) {
            tasks.push(self.read_usage());
        }
        if shows(Section::Ssh) {
            tasks.push(run(async { Message::SshHosts(dev::ssh_hosts().await) }));
        }
        if shows(Section::Ports) {
            tasks.push(run(async { Message::Ports(dev::ports().await) }));
        }
        if shows(Section::Vms) {
            tasks.push(run(async { Message::Vms(dev::vms().await) }));
        }
        if shows(Section::Phone) {
            tasks.push(run(async { Message::Phone(phone::devices().await) }));
        }
        if shows(Section::Services) {
            let user = self.services_user;
            tasks.push(run(async move { Message::Services(user, services::list(user).await) }));
        }
        if shows(Section::Docker) {
            tasks.push(run(async { Message::Docker(docker::stacks().await) }));
        }
        // Those that ask the network or walk folders: not at every opening.
        if self.slow_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(60)) {
            tasks.extend(self.read_slow(shows));
        }
        if shows(Section::Clipboard) {
            tasks.push(self.read_clipboard_thumbs());
        }
        if shows(Section::Windows) {
            self.capture_windows(false);
        }
        if shows(Section::RecentFiles) {
            tasks.push(self.read_recent_files());
        }
        // Not in a preview: its search finds none of the user's apps. Again
        // now and then: one installed since is found without a restart.
        if !private() && self.apps_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(300)) {
            self.apps_at = Some(Instant::now());
            tasks.push(run(async {
                let apps = tokio::task::spawn_blocking(crate::apps::scan).await.unwrap_or_default();
                Message::InstalledApps(apps)
            }));
        }
        if shows(Section::Tasks) {
            tasks.push(run(async { Message::Tasks(tasks::open().await) }));
        }
        let scripts: Vec<u32> = self
            .prefs
            .scripts
            .iter()
            .map(|c| Section::Script(c.id))
            .filter(|s| shows(*s))
            .filter_map(|s| match s {
                Section::Script(id) => Some(id),
                _ => None,
            })
            .collect();
        for id in scripts {
            tasks.push(self.run_script(id));
        }
        if self.weather_wanted() && self.weather_read.is_none_or(|at| at.elapsed() > Duration::from_secs(30 * 60)) {
            tasks.push(self.update(Message::CheckWeather));
        }
        // Networks looked for, for the Wi-Fi tile's page.
        if let Some(device) = self.net.wifi_device.clone().filter(|_| tiled(Tile::Wifi)) {
            self.scanned = Some(Instant::now());
            tasks.push(fire(async move { _ = sys::scan_wifi(device).await }));
        }
        tasks
    }

    /// A script card's command run, unless it runs already (or the card is
    /// gone). Not in a preview: what it prints is the user's.
    fn run_script(&mut self, id: u32) -> app::Task<Message> {
        let Some(card) = self.prefs.scripts.iter().find(|c| c.id == id) else { return Task::none() };
        let state = self.scripts.entry(id).or_default();
        if state.busy || private() {
            return Task::none();
        }
        state.busy = true;
        state.at = Some(Instant::now());
        let command = card.command.clone();
        run(async move { Message::Script(id, script::run(command).await) })
    }

    /// The headsets' music/calls profiles, read only while their page shows.
    fn read_bt_cards(&self) -> app::Task<Message> {
        if self.popup.is_none() || self.page != Page::Bluetooth || !self.bt.devices.iter().any(|d| d.connected) {
            return Task::none();
        }
        run(async { Message::BtCards(audio::bt_cards().await) })
    }

    /// Looking for Bluetooth devices started, or (if it runs) stopped.
    fn discover(&mut self, on: bool) -> Option<app::Task<Message>> {
        let adapter = self.bt.adapter.clone()?;
        if on == self.bt_looking {
            return None;
        }
        self.bt_looking = on;
        Some(fire(async move { log("bluetooth", sys::bt_discover(adapter, on).await) }))
    }

    fn close(&mut self) -> app::Task<Message> {
        if let Some(stop) = self.discover(false) {
            return Task::batch([stop, self.close()]);
        }
        self.save_note();
        self.keyed = false;
        self.wifi_qr = None;
        self.hotspot_password = None;
        self.hotspot_qr = None;
        // What came is read, the popup having shown it.
        self.shown = self.keys;
        // The menu's popup first: one under another can't go first.
        let menu = self.close_menu();
        // What it shows is left as it is: it's drawn a frame or two more on
        // the way out. `open` starts the next one afresh.
        let Some(id) = self.popup.take() else { return menu };
        self.closing = Some((id, Instant::now()));
        let destroy = menu.chain(cosmic::surface::surface_task(surface::action::destroy_popup(id)));
        if !self.mode_widgets && !self.prefs.desktop_stacks.is_empty() {
            Task::batch([destroy, fire(widgets::send_popup_open(false))])
        } else {
            destroy
        }
    }

    /// The header's menu closed, if open.
    fn close_menu(&mut self) -> app::Task<Message> {
        match self.header_menu.take() {
            Some((_, id)) => cosmic::surface::surface_task(surface::action::destroy_popup(id)),
            None => Task::none(),
        }
    }

    /// The header's menu opened as a popup of its own over this one, under
    /// its button: there the compositor can frost what of this one it covers.
    fn open_menu(&mut self, which: HeaderMenu) -> app::Task<Message> {
        use cosmic::cctk::sctk::reexports::protocols::xdg::shell::client::xdg_positioner::{Anchor, Gravity};
        use cosmic::iced::runtime::platform_specific::wayland::popup::{SctkPopupSettings, SctkPositioner};
        let Some(parent) = self.popup else { return Task::none() };
        let id = window::Id::unique();
        self.header_menu = Some((which, id));
        let at = frost::anchored(which.anchor()).unwrap_or_default();
        // Lined up with the button's near edge: the name's left, the power
        // button's right.
        let (anchor, gravity) = match which {
            HeaderMenu::Account => (Anchor::BottomLeft, Gravity::BottomRight),
            HeaderMenu::Power => (Anchor::BottomRight, Gravity::BottomLeft),
        };
        cosmic::surface::surface_task(surface::action::app_popup(
            // Its blur is asked for by Orbit, rounded like the menu.
            |_: &Self| surface::action::LiveSettings { blur: Some(false), ..Default::default() },
            move |_: &mut Self| SctkPopupSettings {
                parent,
                id,
                positioner: SctkPositioner {
                    size: None,
                    size_limits: Limits::NONE.width(MENU_WIDTH).min_height(1.0).max_height(600.0),
                    anchor_rect: iced::Rectangle {
                        x: at.x.round() as i32,
                        y: at.y.round() as i32,
                        width: (at.width.round() as i32).max(1),
                        height: (at.height.round() as i32).max(1),
                    },
                    anchor,
                    gravity,
                    // Slide or flip to stay on screen.
                    constraint_adjustment: 15,
                    offset: (0, 4),
                    reactive: true,
                },
                parent_size: None,
                grab: true,
                close_with_children: false,
                input_zone: None,
            },
            None,
        ))
    }

    // ------------------------------------------------------------ views

    fn header(&self) -> Element<'_, Message> {
        let action = |name: &'static str, message: Message| {
            button::icon(icon::from_name(name)).class(style::card_button()).padding(8).on_press(message)
        };
        let open = |which: HeaderMenu| self.header_menu.is_some_and(|(menu, _)| menu == which);
        let toggle = |which: HeaderMenu| Message::HeaderMenu((!open(which)).then_some(which));

        // The battery, and mice, headsets, phones… (named on hover), on one
        // small line.
        let mut charge = widget::Row::new().spacing(8).align_y(Alignment::Center);
        if let Some(b) = &self.battery {
            // "82% (3:20)": the time left until empty, or full.
            let left = b.left.map_or(String::new(), |d| format!(" ({})", hours_minutes(d)));
            // Charging: filling up to where it is, again and again. Low: fading in and out.
            let (fill, opacity) = match self.moving() {
                // Not once it can't go further: full, or at the charge limit.
                Some(t) if b.filling && b.percent < f64::from(self.charged_at()) => {
                    (b.percent * (0.25 + 0.75 * (t * 0.6).fract() as f64).min(1.0), 1.0)
                }
                Some(t) if b.percent <= 20.0 => (b.percent, 0.55 + 0.45 * (t * 3.0).sin().abs()),
                _ => (b.percent, 1.0),
            };
            charge = charge.push(
                widget::Row::new()
                    .spacing(4)
                    .align_y(Alignment::Center)
                    .push(icon::icon(icons::battery(fill, b.charging, self.charge_limited())).size(14).opacity(opacity))
                    .push(text::caption(format!("{:.0}%{left}", b.percent * self.intro() as f64))),
            );
        }
        for p in self.peripherals.iter().take(3) {
            let chip = widget::Row::new()
                .spacing(2)
                .align_y(Alignment::Center)
                .push(icon::from_name(p.icon).size(14))
                .push(text::caption(format!("{:.0}%", p.percent)));
            charge = charge.push(widget::tooltip(chip, text::caption(p.name.clone()), widget::tooltip::Position::Bottom));
        }
        let has_charge = self.battery.is_some() || !self.peripherals.is_empty();

        // Who's logged in: their picture, and their whole name (which part is
        // the given one differs by language) under the time of day's
        // greeting (with the language's comma), with the charge under it.
        // Pressed, it opens their account's menu: locking, logging out, their
        // settings. Without them (a preview), the greeting alone.
        let greeting = i18n::greeting(self.now.hour());
        let mut row = widget::Row::new().spacing(2).align_y(Alignment::Center);
        match &self.user {
            Some(user) => {
                let picture: Element<'_, Message> = match &user.picture {
                    Some(picture) => widget::image(picture.clone()).width(36).height(36).into(),
                    None => icon::from_name("avatar-default-symbolic").size(32).into(),
                };
                let mut lines = widget::Column::new()
                    .push(text::caption(format!("{greeting}{}", i18n::T.greeting_comma)))
                    .push(text::heading(user.name.clone()).wrapping(iced::widget::text::Wrapping::None));
                if has_charge {
                    lines = lines.push(container(charge).padding([2, 0, 0, 0]));
                }
                let card = widget::Row::new().spacing(10).align_y(Alignment::Center).push(picture).push(lines);
                let card = button::custom(card)
                    .class(if open(HeaderMenu::Account) { style::picked() } else { style::card_button() })
                    .padding([4, 8, 4, 4])
                    .on_press(toggle(HeaderMenu::Account));
                row = row.push(frost::anchor(card, HeaderMenu::Account.anchor()));
            }
            None => {
                let mut lines = widget::Column::new().spacing(2).push(text::heading(greeting));
                if has_charge {
                    lines = lines.push(charge);
                }
                row = row.push(container(lines).padding([0, 4]));
            }
        }
        row = row.push(widget::space().width(Length::Fill));
        if self.updates > 0 {
            let badge = widget::Row::new()
                .spacing(4)
                .align_y(Alignment::Center)
                .push(icon::from_name("software-update-available-symbolic").size(16))
                .push(text::caption(self.updates.to_string()));
            row = row.push(widget::tooltip(
                button::custom(badge).class(style::card_button()).padding(8).on_press(Message::Spawn("cosmic-store", &[])),
                text::caption(T.updates),
                widget::tooltip::Position::Bottom,
            ));
        }
        // The notifications, when they wait under "More": a press brings
        // them up; the bell marked while there's a new one.
        if self.tucking() && self.prefs.sections.contains(&Section::Notifications) && self.prefs.tucked(Section::Notifications) {
            let name = if self.unread() { "notification-new-symbolic" } else { "notification-symbolic" };
            row = row.push(widget::tooltip(
                button::icon(icon::from_name(name))
                    .class(if self.raised(Section::Notifications) { style::picked() } else { style::card_button() })
                    .padding(8)
                    .on_press(Message::Bell),
                text::caption(T.notifications),
                widget::tooltip::Position::Bottom,
            ));
        }
        let power = button::icon(icon::from_name("system-shutdown-symbolic"))
            .class(if open(HeaderMenu::Power) { style::picked() } else { style::card_button() })
            .padding(8)
            .on_press(toggle(HeaderMenu::Power));
        let grid_btn = (!self.mode_widgets).then(|| {
            widget::tooltip(
                action("view-grid-symbolic", Message::OpenDesktopGrid),
                text::caption("Desktop widgets"),
                widget::tooltip::Position::Bottom,
            )
        });
        // Orbit's own settings: Orbit's sign with a pencil, so it's not taken
        // for COSMIC's gear beside it.
        let orbit = button::icon(icons::orbit_settings()).class(style::card_button()).padding(8).on_press(Message::OpenSettings(None));
        row.push_maybe(grid_btn)
            .push(widget::tooltip(orbit, text::caption(crate::settings::window_title()), widget::tooltip::Position::Bottom))
            .push(action("emblem-system-symbolic", Message::Spawn("cosmic-settings", &[])))
            .push(frost::anchor(power, HeaderMenu::Power.anchor()))
            .into()
    }

    /// A header menu's popup: what acts on the user (locking, logging out)
    /// under their name, what acts on the machine under the power button.
    /// COSMIC's own dialog counts down before logging out, restarting or
    /// shutting down, so a slip can still be taken back.
    fn menu_view(&self, which: HeaderMenu, id: window::Id) -> Element<'_, Message> {
        type Entry = (&'static str, &'static str, Message);
        let lock: Entry = ("system-lock-screen-symbolic", T.lock, Message::Spawn("loginctl", &["lock-session"]));
        let log_out: Entry = ("system-log-out-symbolic", T.log_out, Message::Spawn("cosmic-osd", &["log-out"]));
        let account: Entry = ("system-users-symbolic", T.account_settings, Message::Spawn("cosmic-settings", &["users"]));
        let suspend: Entry = ("system-suspend-symbolic", T.suspend, Message::Spawn("systemctl", &["suspend"]));
        let restart: Entry = ("system-reboot-symbolic", T.restart, Message::Spawn("cosmic-osd", &["restart"]));
        let shut_down: Entry = ("system-shutdown-symbolic", T.shut_down, Message::Spawn("cosmic-osd", &["shutdown"]));
        let entries = match which {
            HeaderMenu::Account => vec![lock, log_out, account],
            // No name to open the account's menu from: locking and logging
            // out lead the power menu instead.
            HeaderMenu::Power if self.user.is_none() => vec![lock, log_out, suspend, restart, shut_down],
            HeaderMenu::Power => vec![suspend, restart, shut_down],
        };
        let mut menu = widget::Column::new();
        for (name, label, message) in entries {
            menu = menu.push(self.item(named(name), label, None, false, Some(message)));
        }
        let body = frost::measured(panel(menu.into(), MENU_WIDTH).padding([8, 0]), id);
        cosmic::widget::autosize::autosize(body, widget::Id::new("orbit-menu-autosize"))
            .limits(Limits::NONE.width(MENU_WIDTH).min_height(1.0).max_height(600.0))
            .into()
    }

    fn sliders(&self) -> Element<'_, Message> {
        let has_arrow = !self.prefs.sections.contains(&Section::Audio);
        let line = |name: &'static str, mute: Option<Message>, slider: Element<'static, Message>, level: f32, page: Option<Page>| {
            let mut row = widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push({
                    // COSMIC's own icon for the level, a little bigger for a
                    // moment as the volume comes to 100%, like a spring.
                    let bump = match self.full {
                        Some(at) if self.prefs.animate && name.starts_with("audio-volume") => flourish::bump(at.elapsed()),
                        _ => 1.0,
                    };
                    let glyph = icon::from_name(name).icon().width(Length::Fixed(16.0 * bump)).height(Length::Fixed(16.0 * bump));
                    button::custom(container(glyph).center(Length::Fixed(16.0)))
                        .class(style::card_button())
                        .padding(6)
                        .on_press_maybe(mute)
                })
                .push(slider)
                .push(percent(level));
            if let Some(page) = page {
                row = row.push(button::icon(icon::from_name("go-next-symbolic")).class(style::card_button()).padding(6).on_press(Message::Page(page)));
            } else if has_arrow {
                row = row.push(widget::space().width(Length::Fixed(28.0)));
            }
            row
        };
        let volume_icon = volume_icon(self.audio.muted, self.audio.volume);
        let volume = widget::slider(0.0..=1.0, self.audio.volume, Message::Volume).step(0.01_f32).on_release(Message::Released);
        let volume = wheeled(volume.into(), self.audio.volume, 0.0, 0.05, Message::Volume);
        let mut column = widget::Column::new().spacing(4);
        // The sound card has its own.
        if !self.prefs.sections.contains(&Section::Audio) {
            column = column.push(line(volume_icon, Some(Message::Mute), volume, self.audio.volume, Some(Page::Sound)));
        }
        if let Some(level) = self.brightness {
            let slider = widget::slider(0.05..=1.0, level, Message::SetBrightness).step(0.01_f32).on_release(Message::Released);
            // Screens finer than sound: 2% a notch.
            let slider = wheeled(slider.into(), level, 0.05, 0.02, Message::SetBrightness);
            column = column.push(line(brightness_icon(level), None, slider, level, None));
        }
        for m in &self.monitors {
            let level = m.level as f32 / m.max as f32;
            let display = m.bus;
            let slider = widget::slider(0.0..=1.0, level, move |v| Message::MonitorLevel(display, v)).step(0.01_f32).on_release(Message::Released);
            let slider = wheeled(slider.into(), level, 0.0, 0.02, move |v| Message::MonitorLevel(display, v));
            let row = line("video-display-symbolic", None, slider, level, None);
            column = column.push(widget::tooltip(row, text::caption(m.name.clone()), widget::tooltip::Position::Top));
        }
        if let Some((_, level, max)) = &self.keyboard_light {
            let step = 1.0 / *max as f32;
            let slider = widget::slider(0.0..=1.0, *level as f32 / *max as f32, Message::KeyboardLight).step(step).on_release(Message::Released);
            // A keyboard has a few levels: one a notch.
            let slider = wheeled(slider.into(), *level as f32 / *max as f32, 0.0, step.max(0.05), Message::KeyboardLight);
            column = column.push(line("keyboard-brightness-symbolic", None, slider, *level as f32 / *max as f32, None));
        }
        column.into()
    }

    /// What's typed let go, and where the keys stood among what it found.
    fn clear_search(&mut self) {
        self.query.clear();
        self.search_selected = 0;
    }

    /// A tile; `picked` lights it as the search result the keys stand on.
    fn tile_view(&self, tile: Tile, first: bool, picked: bool) -> Element<'_, Message> {
        let view = self.tile(tile);
        let small = self.prefs.small.contains(&tile);
        let style = self.prefs.tile_style;
        let lit = view.on && style == crate::config::TileStyle::High;
        // Medium and low: the icon on a square of its own, lit at medium.
        // Just clicked: the icon wobbles and swells, then settles.
        let turn = match self.tapped {
            Some((t, at)) if t == tile && self.prefs.animate && at.elapsed() < Duration::from_millis(500) => {
                let p = at.elapsed().as_secs_f32() / 0.5;
                (p * std::f32::consts::PI * 4.0).sin() * 0.45 * (1.0 - p)
            }
            _ => 0.0,
        };
        // Some tiles' icons answer in a drawing of their own instead, once.
        let since = self.tapped.filter(|(t, _)| *t == tile && self.prefs.animate).map(|(_, at)| at.elapsed().as_secs_f32());
        let motion = since.and_then(|s| {
            let (motion, length) = match tile {
                Tile::Dark => (tilefx::Motion::Dark { dark: view.on }, tilefx::DARK),
                Tile::Airplane => (tilefx::Motion::Plane, tilefx::PLANE),
                Tile::Dnd if view.on => (tilefx::Motion::Doze, tilefx::DOZE),
                _ => return None,
            };
            (s < length).then_some((motion, s / length))
        });
        let on_accent = view.on && style != crate::config::TileStyle::Low;
        let turned = move |handle: icon::Handle, size: u16| -> Element<'_, Message> {
            match motion {
                Some((motion, t)) => iced::widget::canvas(sky::Kept(tilefx::TileFx { motion, t, lit: on_accent }))
                    .width(Length::Fixed(size as f32))
                    .height(Length::Fixed(size as f32))
                    .into(),
                None => icon::icon(handle).size(size).rotation(iced::Rotation::Floating(iced::Radians(turn))).into(),
            }
        };
        let glyph = |handle: icon::Handle| -> Element<'_, Message> {
            if style == crate::config::TileStyle::High {
                turned(handle, 20)
            } else {
                container(turned(handle, 18))
                    .padding(7)
                    .class(style::icon_box(view.on && style == crate::config::TileStyle::Medium))
                    .into()
            }
        };
        let content: Element<'_, Message> = if small {
            widget::container(glyph(view.icon.clone())).center(Length::Fill).into()
        } else {
            let mut label = widget::Column::new().push(
                text::body(view.title.clone()).font(cosmic::font::bold()).wrapping(iced::widget::text::Wrapping::None),
            );
            if !view.subtitle.is_empty() {
                label = label.push(text::caption(view.subtitle).wrapping(iced::widget::text::Wrapping::None));
            }
            let mut row = widget::Row::new()
                .spacing(10)
                .align_y(Alignment::Center)
                .push(glyph(view.icon.clone()))
                .push(widget::container(label).width(Length::Fill).clip(true));
            if let Some(page) = view.page {
                row = row.push(
                    button::icon(icon::from_name("go-next-symbolic"))
                        .class(style::on_tile(lit))
                        .padding(4)
                        .on_press(Message::Page(page)),
                );
            }
            // In the tile's middle whatever its height: a name alone is
            // shorter than a name over its state.
            widget::container(row).width(Length::Fill).center_y(Length::Fill).into()
        };
        // A scene's wave passing over it.
        let glow = match &self.waved {
            Some((tiles, at)) if self.prefs.animate => tiles.iter().position(|t| *t == tile).map_or(0.0, |rank| tilefx::wave(at.elapsed().as_secs_f32(), rank)),
            _ => 0.0,
        };
        let glow = if picked { 1.0 } else { glow };
        let button = button::custom(content)
            .class(if glow > 0.0 { style::tile_glow(lit, glow) } else { style::tile(lit) })
            .padding([if self.prefs.dense { 5 } else { 10 }, if small { 0 } else { 12 }])
            .width(Length::Fill)
            .height(Length::Fixed(if self.prefs.dense { 50.0 } else { 60.0 }))
            .on_press(Message::TileClick(tile));
        let button = if first { button.id(widget::Id::new(FIRST_TILE)) } else { button };
        let tip: Element<'_, Message> = button.into();
        if small {
            widget::tooltip(tip, text::caption(view.title), widget::tooltip::Position::Top).into()
        } else {
            tip
        }
    }

    fn tiles(&self) -> Element<'_, Message> {
        let shown: Vec<Tile> = self.prefs.tiles.iter().copied().filter(|t| self.available(*t)).collect();
        self.tiles_of(&shown, None)
    }

    /// Configured item-slots per row (1..=5) for the column holding `section`.
    pub(super) fn section_slots(&self, section: Section) -> usize {
        let col = self.prefs.column(section).min(self.columns().saturating_sub(1));
        self.prefs.column_slots(col) as usize
    }

    /// Rendered width of the column holding `section` (for charts/bars inside cards).
    pub(super) fn section_width(&self, section: Section) -> f32 {
        let col = self.prefs.column(section).min(self.columns().saturating_sub(1));
        self.column_widths().get(col).copied().unwrap_or(WIDTH)
    }

    fn tiles_of(&self, shown: &[Tile], picked: Option<Tile>) -> Element<'_, Message> {
        let slots = self.section_slots(Section::Controls);
        let cap = (slots as u16 * 2).max(2);
        let mut column = widget::Column::new().spacing(8);
        for row in rows_with_cap(shown, &self.prefs.small, cap) {
            let mut line = widget::Row::new().spacing(8);
            let mut used = 0u16;
            for (i, tile) in row {
                let width = if self.prefs.small.contains(&tile) { 1 } else { 2 };
                used += width;
                line = line.push(widget::container(self.tile_view(tile, i == 0, picked == Some(tile))).width(Length::FillPortion(width)));
            }
            if used < cap {
                line = line.push(widget::space().width(Length::FillPortion(cap - used)));
            }
            column = column.push(line);
        }
        column.into()
    }

    /// A section as shown: padded, flush to its edges (its head lights
    /// edge to edge on hover), or padded less (the island).
    fn section(&self, section: Section) -> Option<(Element<'_, Message>, Look)> {
        Some(match section {
            Section::Status => (self.header(), Look::Padded),
            Section::Controls => (
                widget::Column::new().spacing(if self.prefs.dense { 8 } else { 14 }).push(self.sliders()).push(self.tiles()).into(),
                Look::Padded,
            ),
            Section::Calendar => (self.calendar_view(), Look::Flush),
            Section::Weather => (self.weather_view(), Look::Flush),
            Section::Notifications => (self.notifications_view(), Look::Flush),
            Section::Island => self.island()?,
            Section::Audio => (self.sound_card(), Look::Padded),
            Section::System => (self.system_view(), Look::Padded),
            Section::Tasks => (self.tasks_view(), Look::Padded),
            Section::Clocks => (self.clocks_view(), Look::Padded),
            Section::Docker => (self.docker_view(), Look::Padded),
            Section::Services => (self.services_view(), Look::Padded),
            Section::Usage => (self.usage_view(), Look::Padded),
            Section::Ssh => (self.ssh_view(), Look::Padded),
            Section::Ports => (self.ports_view(), Look::Padded),
            Section::Vms => (self.vms_view(), Look::Padded),
            Section::Phone => (self.phone_view(), Look::Padded),
            Section::Tailscale => (self.tailscale_view(), Look::Flush),
            Section::Clipboard => (self.clipboard_view(self.section_slots(Section::Clipboard)), Look::Flush),
            Section::Git => (self.git_view(), Look::Padded),
            Section::Uptime => (self.uptime_view(), Look::Padded),
            Section::Backups => (self.backups_view(), Look::Padded),
            Section::HomeAssistant => (self.homeassistant_view(), Look::Padded),
            Section::Habits => (self.habits_view(), Look::Padded),
            Section::Windows => (self.windows_view(self.section_slots(Section::Windows)), Look::Padded),
            Section::RecentFiles => (self.recent_files_view(self.section_slots(Section::RecentFiles)), Look::Flush),
            Section::Script(id) => (self.script_view(id)?, Look::Padded),
            Section::Notes => (self.note_view(), Look::Padded),
        })
    }

    /// How far in a card is `t` seconds after it set off, 0 to 1; with the
    /// spring, past 1 on the way.
    fn entered(&self, t: f32) -> f32 {
        if self.prefs.spring { sky::spring(t, ENTER) } else { sky::ease(t, ENTER) }
    }

    /// Room between the cards and the popup's edges: none for islands, the
    /// padding of the one surface otherwise.
    fn edge_room(&self) -> f32 {
        match (self.prefs.islands, self.prefs.dense) {
            (true, _) => 0.0,
            (false, true) => 9.0,
            (false, false) => 14.0,
        }
    }

    /// Cheap O(1) check of whether `self.section(section)` would produce a card,
    /// used to skip building tucked "More" sections while collapsed.
    fn section_has_content(&self, section: Section) -> bool {
        match section {
            Section::Island => {
                self.media.is_some()
                    || self.meeting().is_some()
                    || self.pomodoro.started()
                    || !self.camera.is_empty()
                    || !self.audio.recording.is_empty()
            }
            Section::Script(id) => self.prefs.scripts.iter().any(|c| c.id == id),
            _ => true,
        }
    }

    /// O(1) icon lookup for a Wayland window `app_id` using the prebuilt `app_icons` index.
    pub(super) fn app_icon_for(&self, app_id: &str) -> Option<&str> {
        let needle = app_id.trim();
        if needle.is_empty() {
            return None;
        }
        let lower = needle.to_ascii_lowercase();
        if let Some(icon) = self.app_icons.get(&lower) {
            return Some(icon.as_str());
        }
        if let Some((_, last)) = lower.rsplit_once('.')
            && let Some(icon) = self.app_icons.get(last)
        {
            return Some(icon.as_str());
        }
        None
    }

    fn rebuild_app_icons(&mut self) {
        self.app_icons.clear();
        for app in &self.installed_apps {
            if app.icon.is_empty() {
                continue;
            }
            self.app_icons.entry(app.id.to_ascii_lowercase()).or_insert_with(|| app.icon.clone());
            if !app.wm_class.is_empty() {
                self.app_icons.entry(app.wm_class.to_ascii_lowercase()).or_insert_with(|| app.icon.clone());
            }
            if let Some((_, last)) = app.id.rsplit_once('.') {
                self.app_icons.entry(last.to_ascii_lowercase()).or_insert_with(|| app.icon.clone());
            }
        }
    }

    fn refresh_note_checklist(&mut self) {
        let text = self.note.text();
        self.note_checklist = crate::checklist::items(&text)
            .into_iter()
            .map(|(line, done, what)| (line, done, what.to_string()))
            .collect();
        let done = self.note_checklist.iter().filter(|(_, d, _)| *d).count();
        self.note_counts = (done, self.note_checklist.len());
    }

    /// The popup's parts, in the user's order and columns: on one surface,
    /// or each an island of its own.
    fn main_page(&self) -> Element<'_, Message> {
        let (islands, dense) = (self.prefs.islands, self.prefs.dense);
        let col_widths = self.column_widths();
        let fit = col_widths.len();
        // When one column is wider than the others (e.g. 2 | 5 | 2 in fullscreen),
        // the launcher search bar and results live in that widest column; ties pick column 0.
        let search_col = (0..fit)
            .rev()
            .max_by_key(|&c| self.prefs.column_slots(c))
            .unwrap_or(0);
        let search_w = col_widths[search_col];
        let search_slots = self.prefs.column_slots(search_col) as usize;
        let mut columns: Vec<Vec<Element<'_, Message>>> = (0..fit).map(|_| Vec::new()).collect();
        // Each column's cards with where they're drawn, whether that's past
        // their place (a bounce) and whether they wait their turn: put in
        // once all are known, which is last in its column.
        let mut placed: Vec<Vec<_>> = (0..fit).map(|_| Vec::new()).collect();
        // The cards rise into place as the popup opens, one after another.
        // Disabled while searching so typing never jitters or re-runs entrance offsets.
        let searching = !self.query.is_empty();
        let since = (!searching && self.prefs.animate).then(|| self.opened.elapsed().as_secs_f32());
        let tucking = self.tucking();
        let more_shown = if tucking { self.more_shown() } else { 0.0 };
        let mut found = false;
        let mut tucked_names: Vec<Section> = Vec::new();
        let mut tucked_parts: Vec<(Element<'_, Message>, Look)> = Vec::new();
        // Compute all search results once per frame instead of 2–3× across widgets.
        let mut snapshot = searching.then(|| self.search_snapshot());
        let selected = snapshot.as_ref().and_then(|s| s.selected);
        let picked = selected.and_then(|hit| if let search::SelectedHit::Tile(tile) = hit { Some(tile) } else { None });
        // On a 1-character search, skip rendering full heavy cards (only match tiles,
        // open windows, installed apps, quick commands, and settings) so keystroke #1 is instant.
        let query_len = self.query.trim().chars().count();
        for &s in &self.prefs.sections {
            if !searching && self.prefs.hidden_in_popup(s) {
                continue;
            }
            if !searching && tucking && self.prefs.tucked(s) && !self.raised(s) && more_shown <= 0.0 {
                if self.section_has_content(s) {
                    tucked_names.push(s);
                }
                continue;
            }
            let part = if let Some(snap) = snapshot.as_ref() {
                if query_len < 2 && s != Section::Controls {
                    None
                } else {
                    self.found_with(s, &snap.folded_query, &snap.tiles, picked)
                }
            } else {
                self.section(s)
            };
            if let Some(part) = part {
                found = true;
                if tucking && self.prefs.tucked(s) && !self.raised(s) {
                    tucked_names.push(s);
                    tucked_parts.push(part);
                    continue;
                }
                // A column past the screen's edge: into the last that fits.
                let at = self.prefs.column(s).min(fit - 1);
                let col_w = col_widths[at];
                let column = &mut placed[at];
                let part = shape(part, col_w, islands, dense);
                // How far from its place it still is, 1 to 0, each a little after the one above
                // (or the column before). A side panel slides in first: under it nothing of
                // this showed. All in place by the end of `INTRO`, when the frames may stop:
                // the cards past the sixth come with it.
                let wait = if self.prefs.layout.side().is_some() { 0.15 } else { 0.0 };
                let turn = if self.prefs.entrance == Entrance::Columns { at as f32 * 0.12 } else { column.len() as f32 * 0.07 };
                let start = wait + turn.min(INTRO.as_secs_f32() - ENTER - 0.05 - wait);
                let away = since.map_or(0.0, |t| 1.0 - self.entered(t - start));
                // From the edge a side panel is at; the right, for the rest.
                let side = self.prefs.layout.side().unwrap_or(1.0);
                let by = match self.prefs.entrance {
                    Entrance::Rise | Entrance::Columns => Vector::new(0.0, away * 24.0),
                    Entrance::Panel => {
                        use cosmic::applet::cosmic_panel_config::PanelAnchor;
                        match self.core.applet.anchor {
                            PanelAnchor::Top => Vector::new(0.0, -away * 24.0),
                            PanelAnchor::Bottom => Vector::new(0.0, away * 24.0),
                            PanelAnchor::Left => Vector::new(-away * 24.0, 0.0),
                            PanelAnchor::Right => Vector::new(away * 24.0, 0.0),
                        }
                    }
                    // Not far from the side: a card is as wide as its column, and
                    // what's past the popup's edge is cut off.
                    Entrance::Side => Vector::new(away * 24.0 * side, 0.0),
                    Entrance::Zipper => Vector::new(away * 24.0 * if column.len().is_multiple_of(2) { -1.0 } else { 1.0 }, 0.0),
                    Entrance::Diagonal => Vector::new(away * 24.0 * side, away * 16.0),
                    Entrance::Whole | Entrance::None => Vector::ZERO,
                };
                // Not drawn before its turn, its room kept: drawn from the
                // first frame, all of them stood there before moving, the
                // one after the other unseen. (No fading in: the renderer
                // has no opacity for a whole card.)
                let waiting = since.is_some_and(|t| t < start) && !matches!(self.prefs.entrance, Entrance::Whole | Entrance::None);
                column.push((part, by, away < 0.0, waiting));
            }
        }
        // A bounce (`spring`) goes past the place, away from where it came:
        // at the popup's edge, no further than the room there, or that much
        // of the card is cut off. Islands reach the edges, but for the
        // scrollbar's gutter on the right; one surface has its padding.
        let pad = self.edge_room();
        let right = if islands { GUTTER } else { pad };
        for (at, cards) in placed.into_iter().enumerate() {
            let last = cards.len().saturating_sub(1);
            for (i, (part, mut by, past, waiting)) in cards.into_iter().enumerate() {
                if past {
                    if i == 0 {
                        by.y = by.y.max(-pad);
                    }
                    if i == last {
                        by.y = by.y.min(pad);
                    }
                    if at == 0 {
                        by.x = by.x.max(-pad);
                    }
                    if at == fit - 1 {
                        by.x = by.x.min(right);
                    }
                }
                // Moved where drawn only: the popup keeps its size meanwhile.
                columns[at].push(if waiting {
                    room(part).into()
                } else if by.x.abs() + by.y.abs() > 0.1 {
                    moved(part, by).into()
                } else {
                    part
                });
            }
        }
        // Orbit was updated: said once, above everything.
        if let Some(line) = self.updated.as_deref().filter(|_| !searching) {
            columns[0].insert(0, shape((self.whats_new(line), Look::Padded), col_widths[0], islands, dense));
        }
        // Searching: Start Menu / Launcher results on top of the search column.
        if let Some(snap) = snapshot.take() {
            let mut insert_at = 0;
            columns[search_col].insert(insert_at, shape(self.search_line(), search_w, islands, dense));
            insert_at += 1;
            if let Some(quick) = self.quick_line_from(snap.quick, selected) {
                columns[search_col].insert(insert_at, shape(quick, search_w, islands, dense));
                insert_at += 1;
                found = true;
            } else if let Some(sum) = self.sum_line_from(snap.sum, selected) {
                columns[search_col].insert(insert_at, shape(sum, search_w, islands, dense));
                insert_at += 1;
                found = true;
            }
            if let Some(wins) = self.windows_search_card_from(&snap.windows, search_slots, selected) {
                columns[search_col].insert(insert_at, shape(wins, search_w, islands, dense));
                insert_at += 1;
                found = true;
            }
            if let Some(apps) = self.apps_search_card_from(&snap.apps, search_slots, selected) {
                if search_slots <= 2 && fit > 1 && columns[1].is_empty() && search_col == 0 {
                    columns[1].insert(0, shape(apps, col_widths[1], islands, dense));
                } else {
                    columns[search_col].insert(insert_at, shape(apps, search_w, islands, dense));
                }
                found = true;
            }
            columns[search_col].extend(self.search_end_from(&snap.settings, found, selected).map(|end| shape(end, search_w, islands, dense)));
        } else if self.prefs.layout == Layout::Fullscreen {
            columns[search_col].insert(0, shape(self.search_prompt_line(), search_w, islands, dense));
        }
        // The rest under "More": a line naming them, they unfolding under it.
        if !tucked_names.is_empty() {
            let col0_w = col_widths[0];
            columns[0].push(shape(self.more_line(&tucked_names, more_shown), col0_w, islands, dense));
            if more_shown > 0.0 && !tucked_parts.is_empty() {
                // Apart as `stack` sets its parts.
                let gap = match (islands, dense) {
                    (true, false) => 8,
                    (true, true) => 4,
                    (false, false) => 14,
                    (false, true) => 8,
                };
                let rest = tucked_parts.into_iter().fold(widget::Column::new().spacing(gap), |c, part| c.push(shape(part, col0_w, islands, dense)));
                columns[0].push(cards::fold(rest.into(), more_shown, self.screen.1 as f32));
            }
        }
        columns
            .into_iter()
            .zip(col_widths)
            .fold(widget::Row::new().spacing(GAP), |row, (parts, w)| {
                row.push(container(stack(parts, islands, dense)).width(Length::Fixed(w)))
            })
            .padding(iced::Padding { right: if islands { GUTTER } else { 0.0 }, ..iced::Padding::ZERO })
            .into()
    }

    /// "Orbit was updated to 1.5.0", its release notes a click away, and
    /// the cross that puts it away.
    fn whats_new<'a>(&self, line: &'a str) -> Element<'a, Message> {
        widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(text::body(line).width(Length::Fill))
            .push(button::standard(T.whats_new).on_press(Message::WhatsNew(true)))
            .push(button::icon(icon::from_name("window-close-symbolic")).class(style::card_button()).padding(4).on_press(Message::WhatsNew(false)))
            .into()
    }

    /// Whether the cards not pinned wait under "More": asked for, in one
    /// column, and not while searching, which looks through them all.
    fn tucking(&self) -> bool {
        self.prefs.compact && self.columns() == 1 && self.query.is_empty()
    }

    /// A notification came since the popup last showed them.
    fn unread(&self) -> bool {
        self.notifications.iter().any(|n| n.key > self.seen && !n.restored)
    }

    /// A card under "More" that's above it for now: the notifications, with
    /// one new or the bell pressed.
    fn raised(&self, section: Section) -> bool {
        section == Section::Notifications && (self.bell || self.unread())
    }

    /// The battery's charge limit is on: it stops short of full.
    fn charge_limited(&self) -> bool {
        self.charge_limit.as_ref().is_some_and(|(_, on, _)| *on)
    }

    /// Where "charged, you can unplug" is told: the charge limit, or full.
    fn charged_at(&self) -> u8 {
        match self.charge_limit {
            Some((_, true, end)) => end,
            _ => 100,
        }
    }

    /// A focus phase over: its minutes kept for the week's chart.
    fn log_focus(&mut self, focused: Duration) {
        if pomodoro::log(&mut self.focus_days, self.now.date(), focused) && !private() {
            crate::config::save_focus(&self.focus_days);
        }
    }

    /// How much the panels at the opposite edge take on this screen: the
    /// dock under a top panel, say. Worked out from their settings the way
    /// cosmic-panel sizes them (its padding each side of its tallest applet,
    /// and its gap from the edge). Ones that hide aren't counted, nor any
    /// for a panel at the side, where the popup's height doesn't meet them.
    fn read_far_panels(&self) -> f32 {
        use cosmic::applet::cosmic_panel_config::{CosmicPanelContainerConfig, PanelAnchor};
        let applet = &self.core.applet;
        let far = match applet.anchor {
            PanelAnchor::Top => PanelAnchor::Bottom,
            PanelAnchor::Bottom => PanelAnchor::Top,
            PanelAnchor::Left | PanelAnchor::Right => return 0.0,
        };
        let panels = CosmicPanelContainerConfig::load().unwrap_or_else(|(_, partial)| partial);
        panels
            .configs_for_output(&applet.output_name)
            .into_iter()
            .filter(|p| p.anchor == far && !p.autohide_enabled())
            .map(|p| (2 * p.padding_override.unwrap_or(4) + p.size.get_applet_icon_size_with_padding(false) + p.get_effective_anchor_gap()) as f32)
            .sum()
    }

    /// What the panel takes of the screen's height, and a little air.
    fn panel_room(&self) -> f32 {
        let applet = &self.core.applet;
        (applet.suggested_size(true).1 + 2 * applet.suggested_padding(true).0) as f32 + 16.0
    }

    fn tile_name(&self, tile: Tile) -> String {
        match tile {
            Tile::Custom(id) => self.prefs.custom.iter().find(|c| c.id == id).map_or(String::new(), |c| c.name.clone()),
            Tile::Scene(id) => self.prefs.scenes.iter().find(|s| s.id == id).map_or(String::new(), |s| s.name.clone()),
            _ => tile.name().to_string(),
        }
    }

    /// What a scene can set, as it stands now; None where unknown.
    fn scene_now(&self) -> crate::config::Scene {
        crate::config::Scene {
            dnd: Some(self.dnd),
            dark: Some(self.dark),
            volume: Some(self.audio.volume),
            mic_muted: Some(self.audio.mic_muted),
            brightness: self.brightness,
            power: Some(self.profiles.active.clone()).filter(|p| !p.is_empty()),
            game_mode: self.gamemode,
            keep_awake: Some(self.inhibit.is_some()),
            airplane: Some(self.airplane()),
            ..Default::default()
        }
    }

    /// A scene set: each thing it sets as its own tile or slider does,
    /// and only where it isn't so already.
    fn apply_scene(&mut self, scene: crate::config::Scene) -> app::Task<Message> {
        let now = self.scene_now();
        let differs = |want: Option<bool>, now: Option<bool>| want.is_some_and(|w| now != Some(w));
        let mut changed = Vec::new();
        if differs(scene.dnd, now.dnd) {
            changed.push(Tile::Dnd);
        }
        if differs(scene.dark, now.dark) {
            changed.push(Tile::Dark);
        }
        if differs(scene.mic_muted, now.mic_muted) {
            changed.push(Tile::Mic);
        }
        if differs(scene.airplane, now.airplane) {
            changed.push(Tile::Airplane);
        }
        if differs(scene.keep_awake, now.keep_awake) {
            changed.push(Tile::KeepAwake);
        }
        // Ours to hold or let go: one held elsewhere isn't.
        if self.gamemode.is_some() && differs(scene.game_mode, Some(self.gamemode_held)) {
            changed.push(Tile::GameMode);
        }
        let mut tasks: Vec<_> = changed.iter().map(|t| self.click(*t)).collect();
        if let Some(level) = scene.volume {
            tasks.push(self.update(Message::Volume(level)));
        }
        if let (Some(level), Some(_)) = (scene.brightness, self.brightness) {
            tasks.push(self.update(Message::SetBrightness(level)));
        }
        if let Some(profile) = scene.power.filter(|p| *p != self.profiles.active && self.profiles.available.contains(p)) {
            changed.push(Tile::Power);
            tasks.push(self.update(Message::Profile(profile)));
        }
        if let Some(level) = scene.ddc_brightness {
            let buses: Vec<u8> = self.monitors.iter().map(|m| m.bus).collect();
            for bus in buses {
                tasks.push(self.update(Message::MonitorLevel(bus, level)));
            }
        }
        if let Some(part) = scene.audio_sink.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            tasks.push(self.want_output(part.to_string()));
        }
        if let Some(cmd) = scene.command.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            crate::host::spawn("sh", &["-c", cmd]);
        }
        if let Some(name) = scene.widget_profile.as_deref() {
            let bare = self.prefs.desktop_stacks.is_empty();
            let scripts = self.prefs.scripts.clone();
            if self.prefs.apply_widget_profile(name, &scripts) {
                self.prefs.save_later();
                // The first cards on the desktop: its process started here,
                // as `PrefsChanged` will find these settings already so.
                if bare && !self.prefs.desktop_stacks.is_empty() {
                    widgets::ensure_running(false);
                }
            }
        }
        // Turned on, not toggled: a scene sets things, and may come twice.
        if let Some(entity) = scene.ha_entity.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            tasks.push(self.read_ha(Some((entity.to_string(), true))));
        }
        // The changed tiles light up in turn, as the grid has them.
        changed.retain(|t| self.prefs.tiles.contains(t));
        changed.sort_by_key(|t| self.prefs.tiles.iter().position(|s| s == t));
        if self.prefs.animate && !changed.is_empty() {
            self.waved = Some((changed, Instant::now()));
        }
        Task::batch(tasks)
    }

    /// The sound output with `part` in its name made the default one. One
    /// not there yet (a headset just connecting, which is what brought the
    /// scene) is waited for a while: see `Message::Audio`.
    fn want_output(&mut self, part: String) -> app::Task<Message> {
        let lower = part.to_ascii_lowercase();
        let named = |d: &&audio::Output| d.description.to_ascii_lowercase().contains(&lower) || d.name.to_ascii_lowercase().contains(&lower);
        match self.audio.outputs.iter().find(named).map(|d| d.name.clone()) {
            Some(name) => {
                self.output_wanted = None;
                self.update(Message::Output(name))
            }
            None => {
                self.output_wanted.get_or_insert((part, Instant::now()));
                Task::none()
            }
        }
    }

    /// Home Assistant's entities read, after one is switched: toggled by
    /// its card, turned `on` by a scene. Nothing where it isn't set up.
    fn read_ha(&self, switch: Option<(String, bool)>) -> app::Task<Message> {
        if private() {
            return run(async { Message::HaEntities(Ok(Vec::new())) });
        }
        let (url, token, ids) = (self.prefs.ha_url.clone(), self.prefs.ha_token.clone(), self.prefs.ha_entities.clone());
        run(async move {
            if let Some((entity, on)) = switch
                && let Err(err) = crate::homeassistant::switch_entity(url.clone(), token.clone(), entity, on).await
            {
                return Message::HaEntities(Err(err));
            }
            Message::HaEntities(crate::homeassistant::fetch_states(url, token, ids).await)
        })
    }

    /// The clipboard's history changed, and kept if `change` says it did:
    /// on what is saved now, as the applet and the desktop widgets (another
    /// process) each keep it. A preview's is made up, and stays so.
    /// Saved at the next second, not at each change (see `Tick`): things can
    /// be copied many times a second, and a save is synced to disk. An
    /// image's file goes with its entry.
    fn clipboard_change(&mut self, change: impl FnOnce(&mut Vec<crate::clipboard::Entry>) -> bool) {
        self.clipboard_fresh();
        let images = |list: &[crate::clipboard::Entry]| list.iter().filter_map(|e| e.image.clone()).collect::<Vec<_>>();
        let had = images(&self.clipboard_history);
        if change(&mut self.clipboard_history) && !private() {
            self.clipboard_dirty = true;
            let left = images(&self.clipboard_history);
            for gone in had.iter().filter(|file| !left.contains(file)) {
                self.clipboard_thumbs.remove(gone);
                crate::clipboard::remove_image(gone);
            }
        }
    }

    /// The clipboard's history as saved, if the other process saved it
    /// since it was read here (and nothing here waits to be saved).
    fn clipboard_fresh(&mut self) {
        if !private() && !self.clipboard_dirty && crate::config::newer("clipboard.json", &mut self.clipboard_seen) {
            self.clipboard_history = crate::clipboard::load();
            let history = &self.clipboard_history;
            self.clipboard_thumbs.retain(|file, _| history.iter().any(|e| e.image.as_ref() == Some(file)));
        }
    }

    /// The pictures of the copied images that have none yet, read and made
    /// small off the thread that draws; each asked for once, capped to the
    /// newest visible slice and pruned as entries leave history.
    fn read_clipboard_thumbs(&mut self) -> app::Task<Message> {
        let live: HashSet<&str> = self.clipboard_history.iter().filter_map(|e| e.image.as_deref()).collect();
        self.clipboard_thumbs.retain(|file, _| live.contains(file.as_str()));
        const MAX_PRELOAD_THUMBS: usize = 24;
        let files: Vec<String> = self
            .clipboard_history
            .iter()
            .filter_map(|e| e.image.clone())
            .take(MAX_PRELOAD_THUMBS)
            .filter(|file| !self.clipboard_thumbs.contains_key(file))
            .collect();
        if files.is_empty() || private() {
            return Task::none();
        }
        self.clipboard_thumbs.extend(files.iter().map(|file| (file.clone(), None)));
        run(async move { Message::ClipboardThumbs(tokio::task::spawn_blocking(move || crate::clipboard::load_thumbs(&files)).await.unwrap_or_default()) })
    }

    /// The habits changed, and kept if `change` says so: on what is saved
    /// now, as `clipboard_change`, but saved at once (a click's worth).
    fn habits_change(&mut self, change: impl FnOnce(&mut Vec<crate::habits::Habit>) -> bool) {
        if !private() && crate::config::newer("habits.json", &mut self.habits_seen) {
            self.habits = crate::habits::load();
        }
        if change(&mut self.habits) && !private() {
            crate::habits::save(&self.habits);
            // Our own save is no news.
            crate::config::newer("habits.json", &mut self.habits_seen);
        }
    }

    /// One of the sound theme's sounds, if they're on; none in a preview.
    fn sound(&self, id: &'static str) {
        if self.prefs.sounds && preview().is_none() {
            desktop::sound(id);
        }
    }

    /// The note kept, if it changed.
    fn save_note(&mut self) {
        if self.note_changed.take().is_some() {
            // Written and synced to disk: not on the thread that draws.
            let (text, at) = (self.note.text(), Instant::now());
            std::thread::spawn(move || crate::config::save_note(&text, at));
        }
    }

    /// A monitor's waiting level set, unless a set for it runs already.
    fn ddc_write(&mut self, display: u8) -> app::Task<Message> {
        if self.ddc_writing.contains(&display) {
            return Task::none();
        }
        let Some(i) = self.ddc_waiting.iter().position(|(d, _)| *d == display) else { return Task::none() };
        let (_, level) = self.ddc_waiting.remove(i);
        self.ddc_writing.push(display);
        run(async move {
            ddc::set(display, level).await;
            Message::MonitorWritten(display)
        })
    }

    /// Every assistant's windows, a line each, for the panel's tooltip:
    /// "Claude Team · Session 27% ↻ 11:39".
    fn usage_summary(&self) -> String {
        let mut lines = Vec::new();
        for p in self.usage_shown() {
            lines.push(p.name.to_string());
            for l in &p.limits {
                let out = self.runs_out(l, jiff::Timestamp::now()).map_or(String::new(), |out| format!(" · {out}"));
                lines.push(format!("  {}: {:.0}%{}{out}", window_name(&l.window), self.share(l.percent), self.resets(l)));
            }
        }
        lines.join("\n")
    }

    /// The weather's units: Fahrenheit (with miles and inches), and the
    /// wind in metres a second.
    fn units(&self) -> (bool, bool) {
        (self.prefs.fahrenheit(), self.prefs.wind_ms)
    }

    /// The clock as COSMIC's Date & Time settings have it: 12 or 24 hours,
    /// and the week's first day, unless Orbit's own settings name one.
    fn apply_clock(&self) {
        let (military, first) = crate::config::cosmic_clock();
        i18n::set_hours(military);
        i18n::set_week_start(self.prefs.week_start.or(first));
    }

    /// The panel clock's second time zone: one of the world clocks still
    /// there, and known here. Looked up now, not as the panel is drawn.
    fn find_zone(&mut self) {
        let p = &self.prefs;
        self.zone = p.clock_zone.as_ref().filter(|zone| p.clocks.contains(zone)).and_then(|zone| jiff::tz::TimeZone::get(zone).ok());
    }

    /// The assistants read, without those turned off in the settings.
    fn usage_shown(&self) -> impl Iterator<Item = &usage::Provider> {
        self.usage.iter().filter(|p| !self.prefs.usage_hidden.iter().any(|hidden| hidden == p.name))
    }

    /// A window's share as shown: what's used of it, or (so set) what's left.
    fn share(&self, used: f32) -> f32 {
        if self.prefs.usage_left { 100.0 - used } else { used }
    }

    /// "  ↻ 11:39" today, "  ↻ K 00:59" another day; nothing unknown.
    fn resets(&self, limit: &usage::Limit) -> String {
        limit.resets.map_or(String::new(), |at| format!("  ↻ {}", self.day_clock(at)))
    }

    /// "11:39" today, "K 00:59" another day.
    fn day_clock(&self, at: jiff::Timestamp) -> String {
        let at = at.to_zoned_datetime(jiff::tz::TimeZone::system());
        let day = if at.date() == self.now.date() { String::new() } else { format!("{} ", i18n::weekday_short(at.date())) };
        format!("{day}{}", i18n::clock(at.time()))
    }

    /// "Runs out 14:20": a window used faster than its time passes, so
    /// set to be told.
    fn runs_out(&self, limit: &usage::Limit, now: jiff::Timestamp) -> Option<String> {
        let at = limit.runs_out(now).filter(|_| self.prefs.usage_forecast)?;
        Some(i18n::runs_out(&self.day_clock(at)))
    }

    /// An assistant's last 24 hours as its curve's levels, so set to be
    /// shown and with enough read to draw.
    fn usage_curve(&self, name: &str) -> Option<&Vec<f32>> {
        let (_, levels) = self.usage_curves.iter().find(|(n, _)| *n == name).filter(|_| self.prefs.usage_history)?;
        (levels.len() > 1).then_some(levels)
    }

    /// What was just read, added to the last day's history and its
    /// curves (kept only while they're shown).
    fn track_usage(&mut self) {
        if !self.prefs.usage_history {
            return;
        }
        if preview().is_some() {
            // Its screenshots go public: made-up curves, nothing kept.
            self.usage_curves = self.usage.iter().map(|p| (p.name, usage::sample_curve(p.headline().map_or(0.0, |l| l.percent)))).collect();
            return;
        }
        let now = jiff::Timestamp::now();
        let history = self.usage_history.get_or_insert_with(usage::load_history);
        if usage::record(history, &self.usage, now) {
            usage::save_history(history);
        }
        self.usage_curves = self.usage.iter().filter_map(|p| Some((p.name, usage::curve(history.get(p.name)?, now)))).collect();
    }

    /// The weather shown somewhere: on its card, as a desktop widget, or on the panel.
    fn weather_wanted(&self) -> bool {
        self.prefs.sections.contains(&Section::Weather)
            || (self.mode_widgets && self.prefs.is_pinned(Section::Weather))
            || self.prefs.weather_panel
    }

    /// The air quality read with the weather: for its card, or the pollen alerts.
    fn air_wanted(&self) -> bool {
        let p = &self.prefs;
        p.pollen_alerts
            || ((p.sections.contains(&Section::Weather) || (self.mode_widgets && p.is_pinned(Section::Weather)))
                && (p.weather_air || p.weather_pollen))
    }

    /// The AI assistants' limits read again, unless a read runs.
    fn read_usage(&mut self) -> app::Task<Message> {
        if self.usage_reading {
            return Task::none();
        }
        self.usage_reading = true;
        if preview().is_some() {
            // Its screenshots go public: made-up numbers.
            return run(async { Message::Usage(usage::preview()) });
        }
        run(async { Message::Usage(usage::read().await) })
    }

    /// Whether the usage limits are shown: on its card or as a desktop widget.
    /// A tiling page change, set where COSMIC keeps it and shown at once.
    fn windowing_changed(&mut self, change: Windowing) {
        let send = |command| self.workspaces.as_ref().map(|tx| tx.send(command).is_ok()).unwrap_or(false);
        let w = &mut self.windowing;
        match change {
            Windowing::Current(on) => {
                // No workspace protocol (another compositor): new workspaces, at least.
                if !send(workspaces::Command::Tiling(on)) {
                    desktop::set_autotile(on);
                }
                self.tiling = Some(on);
            }
            Windowing::Space(id, on) => {
                send(workspaces::Command::SpaceTiling(id, on));
                if let Some(space) = self.spaces.iter_mut().find(|s| s.id == id) {
                    space.tiling = on;
                }
            }
            Windowing::New(on) => {
                desktop::set_autotile(on);
                send(workspaces::Command::EmptyTiling(on));
                w.new_tiled = on;
            }
            Windowing::Hint(on) => {
                desktop::ACTIVE_HINT.set(on);
                w.hint = on;
            }
            Windowing::HintSize(size) => {
                w.hint_size = size;
                w.gap = w.gap.max(size);
                desktop::set_hint_and_gap(w.hint_size, w.gap);
            }
            Windowing::Gap(gap) => {
                w.gap = gap.max(w.hint_size);
                desktop::set_hint_and_gap(w.hint_size, w.gap);
            }
            Windowing::FocusFollowsCursor(on) => {
                desktop::FOCUS_FOLLOWS_CURSOR.set(on);
                w.focus_follows_cursor = on;
            }
            Windowing::CursorFollowsFocus(on) => {
                desktop::CURSOR_FOLLOWS_FOCUS.set(on);
                w.cursor_follows_focus = on;
            }
        }
    }

    fn usage_wanted(&self) -> bool {
        let p = &self.prefs;
        // A card only on the desktop: the widgets' to read; the applet's too
        // while its meter is left on the panel.
        p.sections.contains(&Section::Usage)
            || (p.is_pinned(Section::Usage)
                && (self.mode_widgets || (p.usage_panel && !p.hidden_on_panel(Section::Usage))))
    }

    /// Changes a setting and keeps it (saved on a background thread so card
    /// fold/open animations never hitch on frame 0).
    fn pref(&mut self, change: impl FnOnce(&mut Prefs)) {
        change(&mut self.prefs);
        self.prefs.save_later();
    }

    /// Whether a tile has something to work with here.
    fn available(&self, tile: Tile) -> bool {
        match tile {
            Tile::GameMode => self.gamemode.is_some(),
            // Kept while one runs, so it can be stopped.
            Tile::Record => self.recorder || self.recording.is_some(),
            Tile::Ocr => self.ocr_ready,
            // Shown with something plugged in.
            Tile::Drives => !self.drives.is_empty(),
            Tile::Custom(id) => self.prefs.custom.iter().any(|c| c.id == id),
            Tile::Scene(id) => self.prefs.scenes.iter().any(|s| s.id == id),
            _ => true,
        }
    }

    /// Do not disturb on while a focus runs (if asked), and off again after,
    /// unless the user had it on anyway.
    fn focus_dnd(&mut self) {
        let want = self.prefs.focus_dnd && self.pomodoro.running() && self.pomodoro.phase == pomodoro::Phase::Focus;
        if want && !self.dnd {
            DND.set(true);
            self.dnd = true;
            self.dnd_for_focus = true;
        } else if !want && self.dnd_for_focus {
            DND.set(false);
            self.dnd = false;
            self.dnd_for_focus = false;
        }
    }

    /// The confetti owed for a focus done, once the pomodoro's ring is in
    /// sight; not after ten minutes.
    fn cheer(&mut self) {
        if self.popup.is_none() || self.page != Page::Main {
            return;
        }
        if self.confetti_owed.take().is_some_and(|at| at.elapsed() < Duration::from_secs(600)) {
            self.confetti = Some(Instant::now());
        }
    }

    /// How often to redraw for what's moving, if anything is: a timer, not
    /// the window's frames, since those stop coming once nothing asks for a
    /// redraw and what moved then fell back to the slow rate halfway.
    ///
    /// Only time ends it, or a message (each followed by a fresh look at the
    /// subscriptions), so while this is Some another `Message::Frame` is on
    /// its way: the popup's blur rides on those (see `frost::collect`).
    fn frame_rate(&self) -> Option<Duration> {
        if self.grid_overlay.is_some() {
            return None;
        }
        let shown = self.popup.is_some();
        let animate = self.prefs.animate;
        let recent = |at: Instant| at.elapsed() < INTRO;
        let fast = (shown && self.prefs.layout.side().is_some() && self.opened.elapsed() < SLIDE)
            // The bell on the panel ringing at a new notification, the
            // battery's zap as it's plugged in; a page sliding in.
            || (animate
                && ((!self.mode_widgets
                    && (self.notified.is_some_and(|(_, at)| recent(at))
                        || self.plugged.is_some_and(|at| at.elapsed() < flourish::ZAP)))
                    || (shown && recent(self.paged))))
            // What comes in on the main page (cards rising, bars growing,
            // cards folding).
            || (shown
                && animate
                && self.page == Page::Main
                && (recent(self.opened)
                    || recent(self.weather_shown)
                    || self.toggled.is_some_and(|(_, at)| recent(at))
                    || self.tapped.is_some_and(|(_, at)| recent(at))
                    || self.waved.as_ref().is_some_and(|(tiles, at)| at.elapsed().as_secs_f32() < tilefx::wave_length(tiles.len()))
                    || self.spun.is_some_and(|(_, at)| recent(at))
                    || self.month_turned.is_some_and(|(_, at)| recent(at))
                    || self.full.is_some_and(|at| at.elapsed() < flourish::BUMP)
                    || self.confetti.is_some_and(|at| at.elapsed().as_secs_f32() < sky::CONFETTI)
                    || (self.usage_reading && self.prefs.sections.contains(&Section::Usage))));
        let slow = shown
            && animate
            && match self.page {
                // The waves while Bluetooth or Wi-Fi look for devices.
                Page::Bluetooth => self.bt.discovering,
                Page::Wifi => self.scanned.is_some_and(|at| at.elapsed() < SCAN),
                // What drifts after opening, for a while; with motion reduced, nothing does.
                Page::Main => !self.prefs.calm && self.opened.elapsed() < MOTION,
                _ => false,
            };
        // The equalizer, while the music plays, at the drift's rate.
        let music = shown
            && animate
            && !self.prefs.calm
            && self.page == Page::Main
            && self.prefs.sections.contains(&Section::Island)
            && self.media.as_ref().is_some_and(|m| m.playing);
        // The weather's sky and icons, as long as the popup's open: the
        // user's choice, knowing it costs about a quarter of a core (280 ms
        // a second against 56 standing still, software, in the panel).
        let weather = shown
            && animate
            && !self.prefs.calm
            && self.page == Page::Main
            && self.prefs.sections.contains(&Section::Weather)
            && self.weather.is_some();
        if fast {
            Some(FAST)
        } else {
            (slow || music || weather).then_some(SLOW)
        }
    }

    /// Whether a card is folding open or shut (or a notification into its
    /// list), so the popup's height is on its way somewhere.
    fn folding(&self) -> bool {
        let within = |at: Instant, d: Duration| at.elapsed() < d;
        self.prefs.animate
            && (self.toggled.is_some_and(|(_, at)| within(at, FOLD)) || self.notified.is_some_and(|(_, at)| within(at, FOLD + Duration::from_millis(50))))
    }

    /// Each second: the pomodoro's phase, keep awake's end, and a new day.
    fn tick(&mut self) -> app::Task<Message> {
        if self.awake_until.as_ref().is_some_and(|(until, _)| self.now >= *until) {
            return self.update(Message::KeepAwake(None));
        }
        let at = Instant::now();
        // The applet's alone to tell: the desktop widgets' process ticks too.
        self.eye_care.set_enabled(self.prefs.eye_care && !self.mode_widgets, at);
        let eye_task = if self.eye_care.tick(at) && !self.dnd {
            fire(desktop::remind(T.eye_care.to_string(), T.eye_care_notify.to_string()))
        } else {
            Task::none()
        };
        let focused = self.pomodoro.focused(at);
        if let Some(phase) = self.pomodoro.tick(at) {
            // Quiet under the user's do not disturb; not under the one a
            // focus phase put on itself, which this chime ends.
            if !self.dnd || self.dnd_for_focus {
                self.sound("complete");
            }
            if phase != pomodoro::Phase::Focus {
                self.log_focus(focused);
                if self.prefs.animate {
                    self.confetti_owed = Some(at);
                    self.cheer();
                }
            }
            self.focus_dnd();
            let (summary, body) = match phase {
                pomodoro::Phase::Focus => (T.pomodoro_focus_again, T.focus),
                _ => (T.pomodoro_break_time, self.phase_name()),
            };
            return Task::batch([eye_task, fire(desktop::notify(summary.to_string(), body.to_string()))]);
        }
        let now = ZonedDateTime::now();
        // A new day, maybe after a night suspended (Instants stood still):
        // today's events and the forecast read anew.
        if now.date() != self.now.date() {
            self.selected = now.date();
            self.visible = now.date().first_of_month();
            self.week_shown = None;
            self.now = now;
            self.events_read = None;
            self.weather_read = None;
            self.meetings_told.clear();
            self.meetings_active.clear();
            self.expire_countdown();
            let weather = if self.weather_wanted() { self.update(Message::CheckWeather) } else { Task::none() };
            return Task::batch([eye_task, self.load_events(), weather]);
        }
        self.now = now;
        Task::batch([eye_task, self.meeting_started()])
    }

    /// The next meeting wanted, on the panel or as it starts or ends.
    fn meeting_wanted(&self) -> bool {
        self.prefs.meeting_panel
            || self.prefs.meeting_notify
            || self.scene_wants(&crate::config::Trigger::MeetingStarts)
            || self.scene_wants(&crate::config::Trigger::MeetingEnds)
    }

    fn scene_wants(&self, trigger: &crate::config::Trigger) -> bool {
        self.prefs.scenes.iter().any(|s| s.triggers.contains(trigger))
    }

    /// The open windows pictured for their card (`new`: only those without
    /// a picture yet), where it is in sight: the compositor reads each
    /// window back for it, which no one should pay for a card not shown.
    fn capture_windows(&self, new: bool) {
        let shown = if self.mode_widgets {
            self.prefs.is_pinned(Section::Windows)
        } else {
            self.popup.is_some() && self.prefs.sections.contains(&Section::Windows) && !self.prefs.hidden_in_popup(Section::Windows)
        };
        let ids: Vec<String> =
            self.open_windows.iter().filter(|w| !new || !self.window_thumbs.contains_key(&w.id)).map(|w| w.id.clone()).collect();
        if shown
            && !ids.is_empty()
            && let Some(tx) = &self.workspaces
        {
            _ = tx.send(workspaces::Command::CaptureWindows(ids));
        }
    }

    /// Scenes whose time or battery level just came.
    fn scenes_by_time(&mut self) -> app::Task<Message> {
        let battery = self.battery.as_ref().map(|b| (b.percent, b.charging));
        let on = self.scene_watch.tick(&self.prefs.scenes, ZonedDateTime::now().datetime(), battery);
        self.scenes_on(on)
    }

    /// Scenes switched on by themselves: set as by a click, with a word on
    /// why things changed. Not in a preview: it'd change the user's system.
    /// Nor by the desktop widgets' process, which sees the same triggers:
    /// the applet sets them, once (a command run, a light turned on).
    fn scenes_on(&mut self, ids: Vec<u32>) -> app::Task<Message> {
        if preview().is_some() || self.mode_widgets {
            return Task::none();
        }
        let scenes: Vec<_> = ids.iter().filter_map(|id| self.prefs.scenes.iter().find(|s| s.id == *id).cloned()).collect();
        let tasks: Vec<_> = scenes
            .into_iter()
            .flat_map(|s| {
                let told = fire(desktop::notify(T.scene_on.to_string(), s.name.clone()));
                [self.apply_scene(s), told]
            })
            .collect();
        Task::batch(tasks)
    }

    /// Today's meeting starting soon or just begun, and its minutes to go
    /// (0: begun). A made-up one in a preview.
    fn next_meeting(&self) -> Option<(Event, i64)> {
        let now = self.now.time();
        let ahead = self.prefs.meeting_ahead as i64;
        if private() {
            let start = now.saturating_add(jiff::Span::new().minutes(5));
            let fake = Event::timed(T.meeting_sample, start, start.saturating_add(jiff::Span::new().minutes(30)));
            return fake.coming(now, ahead).map(|m| (fake, m));
        }
        calendar::next_meeting(self.today.as_deref()?, now, ahead).map(|(e, m)| (e.clone(), m))
    }

    /// A notification for each meeting just begun, once; the scenes a
    /// meeting switches on when starting or ending.
    fn meeting_started(&mut self) -> app::Task<Message> {
        let want_start = self.prefs.meeting_notify || self.scene_wants(&crate::config::Trigger::MeetingStarts);
        let want_end = self.scene_wants(&crate::config::Trigger::MeetingEnds);
        if (!want_start && !want_end) || private() {
            return Task::none();
        }
        let now = self.now.time();
        let mut on = Vec::new();
        if want_end {
            if let Some(events) = &self.today {
                for e in events {
                    if let (Some(start), Some(end)) = (e.start, e.end)
                        && end > start
                        && start <= now
                        && now < end
                    {
                        self.meetings_active.insert((start, e.summary.clone()));
                    }
                }
                let mut ended = false;
                self.meetings_active.retain(|(start, summary)| {
                    let done = events.iter().any(|e| {
                        e.start == Some(*start)
                            && e.summary == *summary
                            && e.end.is_some_and(|end| end > *start && end <= now)
                    });
                    if done {
                        ended = true;
                    }
                    !done
                });
                if ended {
                    on.extend(crate::autoscene::with(&self.prefs.scenes, &crate::config::Trigger::MeetingEnds));
                }
            }
        }
        let told = &mut self.meetings_told;
        let begun: Vec<_> = if want_start {
            (self.today.iter().flatten())
                .filter(|e| e.coming(now, 0) == Some(0) && told.insert((e.start.unwrap_or_default(), e.summary.clone())))
                .collect()
        } else {
            Vec::new()
        };
        if !begun.is_empty() {
            on.extend(crate::autoscene::with(&self.prefs.scenes, &crate::config::Trigger::MeetingStarts));
        }
        let notes: Vec<_> = (begun.into_iter().filter(|_| self.prefs.meeting_notify))
            .map(|e| {
                let mut body = meeting_details(e);
                // Where it is, to know which call it is.
                if let Some(host) = e.link.as_deref().and_then(|l| url::Url::parse(l).ok()?.host_str().map(String::from)) {
                    body = format!("{body} · {}: {host}", T.video_meeting);
                }
                match e.link.clone() {
                    // A click on it joins too.
                    Some(link) => notify_with(
                        e.summary.clone(),
                        body,
                        vec![("default", String::new()), ("join", T.join.to_string())],
                        Followup::Join(link),
                    ),
                    None => fire(desktop::notify(e.summary.clone(), body)),
                }
            })
            .collect();
        let scenes = self.scenes_on(on);
        Task::batch(notes.into_iter().chain([scenes]))
    }

    /// The columns set, as many as the screen has room for (and a side
    /// panel's margin).
    fn columns(&self) -> usize {
        // Each at its own width: one that doesn't fit gives its cards to the
        // last that does, rather than all of them squeezed.
        columns_that_fit((0..self.prefs.columns()).map(|c| self.prefs.column_slots(c)), self.screen.0 as f32 - 40.0, GAP)
    }

    /// Effective pixel width of each visible column, honoring per-column 1..=5 slot counts.
    fn column_widths(&self) -> Vec<f32> {
        let n = self.columns();
        let slots: Vec<u8> = (0..n).map(|c| self.prefs.column_slots(c)).collect();
        let extra = if self.prefs.islands { GUTTER } else { 0.0 };
        let max_total = (self.screen.0 as f32 - 40.0 - extra).max(column_width(1));
        fit_column_widths(&slots, max_total, GAP)
    }

    /// The main page's width: its columns side by side.
    fn main_width(&self) -> f32 {
        let widths = self.column_widths();
        let sum: f32 = widths.iter().sum();
        let gaps = GAP * widths.len().saturating_sub(1) as f32;
        // A demo's card at its own width, the frame and the air beside it more.
        let demo = if demo::card().is_some() { GUTTER + 8.0 } else { 0.0 };
        sum + gaps + if self.prefs.islands { GUTTER } else { 0.0 } + demo
    }

    /// The snoozed notifications saved: the others go with the session,
    /// as COSMIC's do.
    fn keep_notifications(&self) {
        notifications::save(&self.snoozed);
    }

    /// Takes away an app's notifications (`None`: all), and lets the daemon
    /// know of those still its.
    fn drop_notifications(&mut self, app: Option<&str>) -> app::Task<Message> {
        let gone = |n: &Notification| app.is_none_or(|a| n.app == a);
        let live = self.notifications.iter().filter(|n| gone(n) && !n.restored).map(|n| n.id).collect();
        self.notifications.retain(|n| !gone(n));
        self.keep_notifications();
        fire(notifications::dismiss(live))
    }

    fn next_key(&mut self) -> u64 {
        self.keys += 1;
        self.keys
    }

    /// Today's next video meeting, from ten minutes before it starts until
    /// it ends.
    fn meeting(&self) -> Option<&Event> {
        let now = self.now.time();
        let soon = now.saturating_add(jiff::Span::new().minutes(10));
        self.today.as_ref()?.iter().find(|e| {
            e.link.is_some()
                && e.start.is_some_and(|start| start <= soon)
                && e.end.or(e.start).is_some_and(|end| end >= now)
        })
    }

    fn join_button(&self, event: &Event) -> Option<Element<'_, Message>> {
        let link = event.link.clone()?;
        Some(
            button::custom(
                widget::Row::new()
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .push(icon::from_name("camera-video-symbolic").size(14))
                    .push(text::caption(T.join)),
            )
            .class(style::picked())
            .padding([4, 10])
            .on_press(Message::OpenUrl(link))
            .into(),
        )
    }

    fn phase_name(&self) -> &'static str {
        match self.pomodoro.phase {
            pomodoro::Phase::Focus => T.focus,
            pomodoro::Phase::Break => T.short_break,
            pomodoro::Phase::LongBreak => T.long_break,
        }
    }

    /// The pomodoro's controls: start or pause, skip, reset.
    fn pomodoro_controls(&self) -> Element<'_, Message> {
        let play = if self.pomodoro.running() { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" };
        widget::Row::new()
            .spacing(4)
            .push(button::icon(icon::from_name(play)).class(style::card_button()).padding(6).on_press(Message::PomodoroToggle))
            .push(button::icon(icon::from_name("media-skip-forward-symbolic")).class(style::card_button()).padding(6).on_press(Message::PomodoroSkip))
            .push(button::icon(icon::from_name("view-refresh-symbolic")).class(style::card_button()).padding(6).on_press(Message::PomodoroReset))
            .into()
    }

}

/// The popup's own surface, for the layouts that draw it themselves.
fn panel<'a>(body: Element<'a, Message>, width: f32) -> widget::Container<'a, Message, cosmic::Theme> {
    container(body)
        .width(Length::Fixed(width))
        .class(theme::Container::custom(|theme| {
            let cosmic = theme.cosmic();
            let bg = cosmic.background(theme.transparent);
            container::Style {
                background: Some(Color::from(bg.base).into()),
                text_color: Some(bg.on.into()),
                icon_color: Some(bg.on.into()),
                border: iced::Border {
                    radius: cosmic.corner_radii.radius_m.into(),
                    width: 1.0,
                    color: bg.divider.into(),
                },
                ..Default::default()
            }
        }))
}

/// The mark of a day with events: the accent, or what reads on it.
fn dot<'a>(on_accent: bool) -> Element<'a, Message> {
    container(widget::space())
        .width(5)
        .height(5)
        .class(theme::Container::custom(move |theme| {
            let cosmic = theme.cosmic();
            let color = if on_accent { cosmic.accent_button.on } else { cosmic.accent_color() };
            container::Style {
                background: Some(Color::from(color).into()),
                border: iced::Border { radius: 3.0.into(), ..Default::default() },
                ..Default::default()
            }
        }))
        .into()
}

/// A preview's popup on a solid background, in a magenta frame that marks
/// it out in a screenshot of the whole screen. `tall`: that high whatever
/// is in it, for a demo, whose card grows and folds while recorded: the
/// frame stays, and the recording is cut once, to the card, which has the
/// background all around it (to its right an island has already).
fn preview_frame(body: Element<'_, Message>, tall: Option<f32>) -> Element<'_, Message> {
    let air = if tall.is_some() { GUTTER } else { 0.0 };
    let solid = container(body)
        .padding(iced::Padding { top: air, left: air, ..iced::Padding::ZERO })
        .height(tall.map_or(Length::Shrink, Length::Fixed))
        .class(theme::Container::custom(|theme| container::Style {
        background: Some(Color::from(theme.cosmic().background(false).base).into()),
        ..Default::default()
    }));
    container(solid)
        .padding(4)
        .class(theme::Container::custom(|_| container::Style {
            background: Some(Color::from_rgb(1.0, 0.0, 1.0).into()),
            ..Default::default()
        }))
        .into()
}

/// In a preview without `user`: its screenshots go public, so nothing of
/// the user's own (what plays, notifications, to-dos, the note, events'
/// names, processes, where they live).
fn private() -> bool {
    preview().is_some_and(|p| !p.split(',').any(|o| o == "user"))
}

/// "09:00–09:30 · Room 4": a meeting's time and place.
fn meeting_details(event: &Event) -> String {
    let mut details = event.start.map(i18n::clock).unwrap_or_default();
    if let Some(end) = event.end {
        details = format!("{details}–{}", i18n::clock(end));
    }
    if !event.location.is_empty() {
        details = format!("{details} · {}", event.location);
    }
    details
}

/// ORBIT_PREVIEW's options, when set (cached once per process).
fn preview() -> Option<&'static str> {
    // A test is a preview: nothing of the user's read, shown or saved.
    if cfg!(test) {
        return Some("test");
    }
    static PREVIEW: std::sync::LazyLock<Option<String>> =
        std::sync::LazyLock::new(|| std::env::var("ORBIT_PREVIEW").ok().filter(|v| !v.is_empty()));
    PREVIEW.as_deref()
}

/// The Orbit running.
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Where a version's release notes are, its number after it.
const RELEASES: &str = "https://github.com/danielhanzs/cosmic-ext-applet-orbit/releases/tag/v";

/// A section on its own surface (islands), or as part of the one.
fn shape<'a>((element, look): (Element<'a, Message>, Look), width: f32, islands: bool, dense: bool) -> Element<'a, Message> {
    match (look, islands) {
        (Look::Padded, true) => frost::pane(panel(container(element).padding(if dense { 9 } else { 14 }).into(), width)).into(),
        (Look::Padded, false) => element,
        (Look::Slim, true) => frost::pane(panel(container(element).padding(if dense { [7, 9] } else { [10, 14] }).into(), width)).into(),
        (Look::Slim, false) => element,
        (Look::Flush, true) => frost::pane(panel(element, width).padding(0)).into(),
        (Look::Flush, false) => container(element).width(Length::Fill).class(theme::Container::Card).into(),
    }
}

/// Sections one under the other: apart as islands, or padded on the one surface.
fn stack<'a>(parts: Vec<Element<'a, Message>>, islands: bool, dense: bool) -> Element<'a, Message> {
    let gap = match (islands, dense) {
        (true, false) => 8,
        (true, true) => 4,
        (false, false) => 14,
        (false, true) => 8,
    };
    let column = parts.into_iter().fold(widget::Column::new().spacing(gap), |c, p| c.push(p));
    if islands { column.into() } else { container(column).padding(if dense { 9 } else { 14 }).into() }
}

/// The screen brightness icon COSMIC's battery applet shows at this level.
fn brightness_icon(level: f32) -> &'static str {
    match level {
        l if l < 0.011 => "cosmic-applet-battery-display-brightness-off-symbolic",
        l if l < 0.34 => "cosmic-applet-battery-display-brightness-low-symbolic",
        l if l < 0.67 => "cosmic-applet-battery-display-brightness-medium-symbolic",
        _ => "cosmic-applet-battery-display-brightness-high-symbolic",
    }
}

fn volume_icon(muted: bool, level: f32) -> &'static str {
    match (muted, level) {
        (true, _) => "audio-volume-muted-symbolic",
        (_, v) if v < 0.34 => "audio-volume-low-symbolic",
        (_, v) if v < 0.67 => "audio-volume-medium-symbolic",
        _ => "audio-volume-high-symbolic",
    }
}

/// What went wrong, in the theme's warning red.
fn error_text(err: &str) -> Element<'static, Message> {
    text::caption(err.lines().next().unwrap_or_default().to_string())
        .class(theme::Text::Custom(|theme| iced::widget::text::Style {
            color: Some(theme.cosmic().destructive_color().into()),
            ..Default::default()
        }))
        .into()
}

/// A QR code to scan, with room around it, as scanners need.
fn qr_view(qr: icon::Handle) -> Element<'static, Message> {
    container(icon::icon(qr).size(180)).center_x(Length::Fill).padding([8, 0]).into()
}

/// "3:07", "1:02:45"
fn minutes_seconds(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// "3:20"
fn hours_minutes(d: Duration) -> String {
    let minutes = d.as_secs() / 60;
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

/// What's read when the popup opens, all at once.
async fn extras() -> Message {
    let (dns, charge, light, gamemode) = tokio::join!(sys::dns(), sys::charge_limit(), sys::keyboard_light(), desktop::gamemode());
    Message::Extras(dns, charge, light, gamemode)
}


/// A launcher offered as a tile, when it's installed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Suggestion {
    pub name: &'static str,
    pub command: &'static str,
    pub icon: &'static str,
}

impl Suggestion {
    fn all() -> [Suggestion; 5] {
        let s = |name, command, icon| Suggestion { name, command, icon };
        [
            s(T.terminal, "cosmic-term", "utilities-terminal-symbolic"),
            s(T.files, "cosmic-files", "system-file-manager-symbolic"),
            s(T.text_editor, "cosmic-edit", "accessories-text-editor-symbolic"),
            s(T.system_monitor, "observatory", "utilities-system-monitor-symbolic"),
            s(T.app_store, "cosmic-store", "system-software-install-symbolic"),
        ]
    }

    /// The ones installed on the host.
    pub async fn installed() -> Vec<Suggestion> {
        let mut found = Vec::new();
        for s in Self::all() {
            let script = format!("command -v {}", s.command);
            if crate::host::output("sh", &["-c", &script], 5).await.is_ok() {
                found.push(s);
            }
        }
        found
    }
}

/// How far the wheel turned, by the way it turned more: a sideways wheel or
/// a swipe turns what the wheel does. Below 0 is down, or to the right (a
/// swipe to the left): the next month, place or player.
fn turn(delta: iced::mouse::ScrollDelta) -> f32 {
    let (iced::mouse::ScrollDelta::Lines { x, y } | iced::mouse::ScrollDelta::Pixels { x, y }) = delta;
    if x.abs() > y.abs() { x } else { y }
}

/// A slider's level beside it: "45%", in a fixed width so sliders line up.
/// A slider the wheel moves too: `step` a notch, a touchpad's by the pixel.
/// Not while the popup's page scrolls: the wheel is the page's then.
fn wheeled<'a>(slider: Element<'a, Message>, value: f32, low: f32, step: f32, set: impl Fn(f32) -> Message + 'a) -> Element<'a, Message> {
    wheel(slider, move |delta| {
        // A sideways wheel too, to the right for more (as up is): the
        // slider runs that way. `turn` has the right as down.
        let (iced::mouse::ScrollDelta::Lines { x, y } | iced::mouse::ScrollDelta::Pixels { x, y }) = delta;
        let by = if x.abs() > y.abs() { -x } else { y };
        let level = match delta {
            // On the steps: 47% up a notch is 50%.
            iced::mouse::ScrollDelta::Lines { .. } => ((value / step).round() + by) * step,
            iced::mouse::ScrollDelta::Pixels { .. } => value + by / 40.0 * step,
        };
        set(level.clamp(low, 1.0))
    })
    .into()
}

fn percent(level: f32) -> Element<'static, Message> {
    text::caption(format!("{:.0}%", level * 100.0))
        .width(Length::Fixed(34.0))
        .align_x(iced::alignment::Horizontal::Right)
        .into()
}

/// A choice among a few: the picked one lit.
fn choice(label: impl Into<std::borrow::Cow<'static, str>>, picked: bool, message: Message) -> button::TextButton<'static, Message> {
    button::text(label)
        .class(if picked { style::picked() } else { style::card_button() })
        .on_press(message)
}

/// A setting that's on or off, its name before it.
fn switch(label: &'static str, on: bool, message: fn(bool) -> Message) -> Element<'static, Message> {
    widget::Row::new()
        .align_y(Alignment::Center)
        .push(text::body(label).width(Length::Fill))
        .push(widget::toggler(on).on_toggle(message))
        .into()
}

/// How a section sits in the popup.
#[derive(Clone, Copy)]
enum Look {
    Padded,
    Flush,
    /// Padded less: the island, often a line high.
    Slim,
}

pub(crate) fn section_name(section: Section) -> &'static str {
    match section {
        Section::Status => T.section_status,
        Section::Controls => T.section_controls,
        Section::Calendar => T.calendar,
        Section::Weather => T.weather,
        Section::Notifications => T.notifications,
        Section::Island => T.section_island,
        Section::Audio => T.section_audio,
        Section::System => T.section_system,
        Section::Tasks => T.section_tasks,
        Section::Clocks => T.section_clocks,
        Section::Notes => T.section_notes,
        Section::Docker => "Docker",
        Section::Services => T.section_services,
        Section::Usage => T.section_usage,
        Section::Ssh => "SSH",
        Section::Ports => T.section_ports,
        Section::Vms => T.section_vms,
        Section::Phone => T.section_phone,
        Section::Tailscale => "Tailscale",
        Section::Clipboard => T.section_clipboard,
        Section::Git => T.section_git,
        Section::Uptime => T.section_uptime,
        Section::Backups => T.section_backups,
        Section::HomeAssistant => T.section_homeassistant,
        Section::Habits => T.section_habits,
        Section::Windows => T.section_windows,
        Section::RecentFiles => T.section_recent_files,
        // Its own name is in the user's list (see `settings`).
        Section::Script(_) => T.script_card,
    }
}

fn condition_name(condition: weather::Condition) -> &'static str {
    use weather::Condition::*;
    match condition {
        Clear => T.weather_clear,
        PartlyCloudy => T.weather_partly_cloudy,
        Cloudy => T.weather_cloudy,
        Fog => T.weather_fog,
        Drizzle => T.weather_drizzle,
        Rain => T.weather_rain,
        Snow => T.weather_snow,
        Storm => T.weather_storm,
    }
}

/// An icon from the icon theme.
/// Pixels as a picture to draw.
fn picture(pixels: image::RgbaImage) -> iced::widget::image::Handle {
    iced::widget::image::Handle::from_rgba(pixels.width(), pixels.height(), pixels.into_raw())
}

fn named(name: &str) -> icon::Handle {
    icons::named(name)
}

/// How a panel icon is drawn.
#[derive(Clone, Copy, PartialEq)]
enum Shade {
    /// The panel's own color.
    Plain,
    /// Faint: a function that's off.
    Faint,
    /// The theme's warning red: a low battery, a dropped Wi-Fi.
    Alert,
}

fn status_icon<'a>(handle: icon::Handle, size: u16, shade: Shade) -> Element<'a, Message> {
    icon::icon(handle)
        .size(size)
        .class(theme::Svg::Custom(std::rc::Rc::new(move |theme| iced::widget::svg::Style {
            color: Some(match shade {
                Shade::Alert => theme.cosmic().destructive_color().into(),
                _ => Color::from(theme.cosmic().background(theme.transparent).on).scale_alpha(if shade == Shade::Faint { 0.4 } else { 1.0 }),
            }),
        })))
        .into()
}

impl cosmic::Application for App {
    type Message = Message;
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = Flags;
    const APP_ID: &'static str = crate::APP_ID;

    fn init(mut core: app::Core, flags: Flags) -> (Self, app::Task<Message>) {
        let mode_widgets = matches!(flags, Flags::Widgets { .. });
        let pending_edit = matches!(flags, Flags::Widgets { open_edit: true });
        // Tab is ours: libcosmic's moves the focus through every window, the panel's button too.
        core.set_keyboard_nav(false);
        let initial_note = if private() { String::new() } else { crate::config::load_note() };
        let initial_checklist: Vec<(usize, bool, String)> = crate::checklist::items(&initial_note)
            .into_iter()
            .map(|(line, done, what)| (line, done, what.to_string()))
            .collect();
        let initial_counts = (initial_checklist.iter().filter(|(_, d, _)| *d).count(), initial_checklist.len());
        let mut app = Self {
            core,
            prefs: Prefs::load(),
            popup: None,
            closing: None,
            keyed: false,
            opened: Instant::now(),
            read_on_open: None,
            page: Page::Main,
            query: String::new(),
            frost_epoch: 0,
            net: Network::default(),
            bt: Bluetooth::default(),
            battery: None,
            peripherals: Vec::new(),
            profiles: Profiles::default(),
            brightness: None,
            audio: Audio::default(),
            media: None,
            chosen_player: None,
            player_wheeled: None,
            dnd: DND.get(),
            dark: DARK.get(),
            now: ZonedDateTime::now(),
            zone: None,
            selected: ZonedDateTime::now().date(),
            visible: ZonedDateTime::now().date().first_of_month(),
            events: None,
            today: None,
            camera: Vec::new(),
            camera_checking: false,
            a11y: None,
            magnifier: None,
            screen_filter: None,
            screen_reader: None,
            reader: None,
            inhibit: None,
            inhibiting: false,
            awake_until: None,
            awake_cancelled: false,
            details: None,
            show_qr: false,
            wifi_qr: None,
            wifi_unshared: None,
            hotspot_qr: None,
            monitors: Vec::new(),
            displays: Vec::new(),
            user: None,
            seek_drag: None,
            docker: None,
            tailscale: None,
            tailscale_open: false,
            tailscale_busy: false,
            tailscale_error: None,
            // A preview's are made up: its screenshots go public.
            clipboard_history: if private() { crate::clipboard::sample() } else { crate::clipboard::load() },
            clipboard_dirty: false,
            clipboard_seen: None,
            habits_seen: None,
            alarms_seen: None,
            clipboard_thumbs: std::collections::HashMap::new(),
            unkept: None,
            clipboard_query: String::new(),
            clipboard_open: false,
            git_repos: Vec::new(),
            uptime_statuses: Vec::new(),
            backups: Vec::new(),
            recent_files: Vec::new(),
            recent_file_thumbs: std::collections::HashMap::new(),
            recent_files_scanning: false,
            recent_files_at: None,
            ha_entities: Vec::new(),
            ha_error: None,
            habits: if private() { crate::habits::sample(ZonedDateTime::now().date()) } else { crate::habits::load() },
            habit_input: String::new(),
            eye_care: pomodoro::EyeCare::default(),
            output_wanted: None,
            ocr_ready: true,
            open_windows: Vec::new(),
            window_thumbs: std::collections::HashMap::new(),
            installed_apps: Vec::new(),
            app_icons: HashMap::new(),
            traffic_reading: false,
            apps_polling: false,
            search_selected: 0,
            docker_open: Vec::new(),
            docker_busy: Vec::new(),
            usage: Vec::new(),
            usage_at: None,
            slow_at: None,
            apps_at: None,
            usage_told: Vec::new(),
            usage_reading: false,
            usage_history: None,
            usage_curves: Vec::new(),
            ssh_hosts: Vec::new(),
            ssh_input: String::new(),
            ports: Vec::new(),
            ports_query: String::new(),
            processes: Vec::new(),
            processes_by_memory: false,
            processes_at: None,
            confirming: None,
            vms: None,
            vms_busy: Vec::new(),
            phone: None,
            services_user: false,
            services: None,
            services_query: String::new(),
            services_busy: Vec::new(),
            services_error: None,
            note: iced::widget::text_editor::Content::with_text(&initial_note),
            note_changed: None,
            note_checklist: initial_checklist,
            note_counts: initial_counts,
            drives: Vec::new(),
            ddc_due: None,
            ddc_outputs: HashSet::new(),
            ddc_writing: Vec::new(),
            ddc_waiting: Vec::new(),
            dnd_for_focus: false,
            workspaces: None,
            layouts: keyboard::layouts(),
            layout: 0,
            tiling: Some(desktop::autotile()),
            spaces: Vec::new(),
            windowing: desktop::Windowing::default(),
            touchpad: desktop::touchpad(),
            pending: HashSet::new(),
            dirty: HashSet::new(),
            adjusting: None,
            plugged: None,
            copied: None,
            full: None,
            wheel: 0.0,
            waiting: [None; 4],
            writing: [false; 4],
            audio_pending: false,
            audio_dirty: false,
            events_read: None,
            agenda: None,
            agenda_read: None,
            week_shown: None,
            meetings_told: HashSet::new(),
            meetings_active: HashSet::new(),
            noted: HashMap::new(),
            scene_watch: Default::default(),
            password: None,
            remember: true,
            screen: (1920, 1080),
            header_menu: None,
            far_panels: 0.0,
            hotspot_password: None,
            updates: 0,
            updated: None,
            stream_drag: None,
            drag_moved: 0,
            picking: None,
            island_outputs: false,
            sample: None,
            load: system::Load::default(),
            cpu_history: std::collections::VecDeque::new(),
            net_history: std::collections::VecDeque::new(),
            traffic: None,
            speed: (0.0, 0.0),
            sensors: system::Sensors::default(),
            disks: Vec::new(),
            battery_health: None,
            sampling: false,
            tasks: None,
            completing: Vec::new(),
            task_input: String::new(),
            event_input: String::new(),
            task_error: None,
            event_error: None,
            eject_error: None,
            ejecting: false,
            timers: Vec::new(),
            ticked: (Instant::now(), jiff::Timestamp::now()),
            timer_input: String::new(),
            alarms: if private() { Vec::new() } else { crate::config::load_alarms() },
            alarm_input: String::new(),
            bt_cards: Vec::new(),
            dns: None,
            charge_limit: None,
            charge_alert: sys::ChargeAlert::default(),
            keyboard_light: None,
            gamemode: None,
            gamemode_held: false,
            recorder: false,
            recording: None,
            record_error: None,
            wifi_lost: None,
            wifi_was_up: false,
            custom_on: Vec::new(),
            custom_asked: None,
            custom_polling: false,
            scripts: HashMap::new(),
            pomodoro: pomodoro::Pomodoro::default(),
            focus_days: if private() { pomodoro::sample(ZonedDateTime::now().date()) } else { crate::config::load_focus() },
            weather: None,
            weather_read: None,
            weather_asked: 0,
            weather_alerted: Vec::new(),
            pollen_alerted: Vec::new(),
            weather_shown: Instant::now(),
            weather_index: 0,
            weather_others: HashMap::new(),
            weather_reading: HashSet::new(),
            weather_before: 0,
            weather_turned: None,
            toggled: None,
            spun: None,
            scanned: None,
            bt_pairing: None,
            bt_error: None,
            bt_looking: false,
            notified: None,
            seen: 0,
            shown: 0,
            bell: false,
            month_turned: None,
            paged: Instant::now(),
            tapped: None,
            confetti: None,
            confetti_owed: None,
            waved: None,
            notifications: Vec::new(),
            snoozed: Vec::new(),
            groups_open: HashSet::new(),
            group_toggled: None,
            keys: 0,
            mode_widgets,
            widget_surfaces: HashMap::new(),
            widget_applied: HashMap::new(),
            grid_overlay: None,
            selected_stack: None,
            selected_card: None,
            pending_edit,
            grid_drawer_open: false,
            desktop_bounds_measured: false,
            panel_insets: widgets::SafeInsets::default(),
            applet_popup_open: false,
            desktop_outputs: Vec::new(),
            editor_output: None,
        };
        app.panel_insets = widgets::read_panel_insets(&app.core.applet.output_name);
        app.pomodoro.configure(
            app.prefs.pomodoro_focus,
            app.prefs.pomodoro_break,
            app.prefs.pomodoro_long_break,
        );
        let mut tasks: Vec<_> = [
            Source::Network,
            Source::Bluetooth,
            Source::Battery,
            Source::Profiles,
            Source::Brightness,
            Source::Media,
        ]
        .into_iter()
        .map(|s| app.refresh(s))
        .collect();
        tasks.push(run(async { Message::Audio(audio::read().await) }));
        // The charge limit known before the popup opens, for its alert.
        if app.prefs.charge_alert {
            tasks.push(run(extras()));
        }
        // Not in a preview: its screenshots go public.
        if preview().is_none_or(|p| p.split(',').any(|o| o == "user")) {
            tasks.push(run(async { Message::User(sys::user().await) }));
        }
        // Kept notifications: their icons are looked up in the apps' entries, off this thread.
        tasks.push(run(async {
            Message::NotificationsLoaded(tokio::task::spawn_blocking(notifications::load).await.unwrap_or_default())
        }));
        // A newer Orbit than ran last says so once; a fresh install has
        // nothing new to tell. Never in a preview.
        if preview().is_none() {
            match crate::config::Seen::of(&app.prefs.seen_version, VERSION) {
                crate::config::Seen::Fresh => app.pref(|p| p.seen_version = VERSION.to_string()),
                crate::config::Seen::Updated => app.updated = Some(i18n::updated_to(VERSION)),
                crate::config::Seen::Same => {}
            }
        }
        // A countdown whose day passed while Orbit wasn't running.
        app.expire_countdown();
        // ORBIT_PREVIEW=fullscreen,islands,calendar,weather: opens by itself, set
        // so for this run only (nothing is saved), for screenshots.
        if let Some(preview) = preview() {
            // Not where the user lives: a capital's weather.
            if private() {
                let place = weather::Place { name: "Vienna".into(), region: "Austria".into(), latitude: 48.2085, longitude: 16.3721 };
                app.prefs.weather_place = Some(place);
                app.prefs.weather_places.clear();
                // Nor where they connect to, or what they run.
                app.prefs.recent_ssh.clear();
                app.prefs.pinned_services.clear();
                // Nor their folders, their servers, their home: those cards show made-up ones.
                app.prefs.git_roots.clear();
                app.prefs.uptime_endpoints.clear();
                app.prefs.backup_custom_cmd.clear();
                app.prefs.ha_url.clear();
                app.prefs.ha_token.clear();
            }
            // Folded but for what the options open, however the cards were left.
            app.prefs.calendar_open = false;
            app.prefs.weather_open = false;
            app.prefs.mixer_open = false;
            app.prefs.notifications_open = false;
            app.prefs.recent_files_open = false;
            app.prefs.more_open = false;
            for option in preview.split(',') {
                match option {
                    "dropdown" => app.prefs.layout = Layout::Dropdown,
                    "side" => app.prefs.layout = Layout::Side,
                    "side-left" => app.prefs.layout = Layout::SideLeft,
                    "fullscreen" => app.prefs.layout = Layout::Fullscreen,
                    "islands" => app.prefs.islands = true,
                    "single" => app.prefs.islands = false,
                    "1" | "2" | "3" => app.prefs.columns = option.parse().ok(),
                    // "find:docker": the services card searched for that.
                    _ if option.starts_with("find:") => app.services_query = option["find:".len()..].to_string(),
                    "medium" => app.prefs.tile_style = crate::config::TileStyle::Medium,
                    "low" => app.prefs.tile_style = crate::config::TileStyle::Low,
                    "calendar" => app.prefs.calendar_open = true,
                    // The week beside the date and before the month's rows.
                    "weeks" => {
                        app.prefs.calendar_week = true;
                        app.prefs.calendar_week_column = true;
                    }
                    "left" => app.prefs.usage_left = true,
                    "history" => app.prefs.usage_history = true,
                    "weekends" => app.prefs.calendar_weekends = true,
                    "dense" => app.prefs.dense = true,
                    "calm" => app.prefs.calm = true,
                    "spring" => app.prefs.spring = true,
                    "panel" => app.prefs.entrance = Entrance::Panel,
                    "zipper" => app.prefs.entrance = Entrance::Zipper,
                    "diagonal" => app.prefs.entrance = Entrance::Diagonal,
                    "columns" => app.prefs.entrance = Entrance::Columns,
                    "compact" => app.prefs.compact = true,
                    "more" => {
                        app.prefs.compact = true;
                        app.prefs.more_open = true;
                    }
                    "weather" => {
                        app.prefs.weather_open = true;
                        app.prefs.weather_hourly = true;
                    }
                    "displays" | "network" | "bluetooth-page" | "keepawake" => {
                        let page = match option {
                            "displays" => Page::Displays,
                            "network" => Page::Network,
                            "bluetooth-page" => Page::Bluetooth,
                            _ => Page::KeepAwake,
                        };
                        tasks.push(run(async move {
                            tokio::time::sleep(Duration::from_secs(6)).await;
                            Message::Page(page)
                        }));
                    }
                    // A card's name ("docker", "usage"): shown.
                    other => {
                        let Some(section) = Section::ALL.into_iter().find(|s| format!("{s:?}").eq_ignore_ascii_case(other)) else { continue };
                        if !app.prefs.sections.contains(&section) {
                            app.prefs.sections.push(section);
                        }
                        if section == Section::Clocks && app.prefs.clocks.is_empty() {
                            app.prefs.clocks = vec!["America/New_York".into(), "Asia/Tokyo".into()];
                        }
                        if section == Section::RecentFiles {
                            app.prefs.recent_files_open = true;
                        }
                    }
                }
            }
            // "demo:tasks": that card alone, and a hand's moves on it once open.
            if let Some(card) = demo::card() {
                app.stage(card);
                for (at, message) in app.script(card) {
                    tasks.push(run(async move {
                        tokio::time::sleep(Duration::from_secs_f32(5.0 + at)).await;
                        message
                    }));
                }
            }
            tasks.push(run(async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                Message::Toggle
            }));
        }
        if app.weather_wanted() {
            tasks.push(run(async {
                tokio::time::sleep(Duration::from_secs(3)).await;
                Message::CheckWeather
            }));
        }
        // Today's events for the next meeting, the popup not opened yet.
        if app.meeting_wanted() {
            tasks.push(run(async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                Message::ReadToday
            }));
        }
        // Not at once: the session is still starting.
        tasks.push(run(async {
            tokio::time::sleep(Duration::from_secs(60)).await;
            Message::CheckUpdates
        }));
        app.apply_clock();
        app.find_zone();
        // The applet keeps the clipboard: its leftover pictures are its to clear.
        if !app.mode_widgets && !private() {
            crate::clipboard::tidy(&app.clipboard_history);
        }
        if app.mode_widgets {
            tasks.extend(app.read_shown());
            tasks.push(app.reconcile_widgets());
            if app.pending_edit {
                app.pending_edit = false;
                tasks.push(app.open_grid_overlay());
            }
        } else if !app.prefs.desktop_stacks.is_empty() && preview().is_none() {
            widgets::ensure_running(false);
        }
        (app, Task::batch(tasks))
    }

    fn core(&self) -> &app::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut app::Core {
        &mut self.core
    }

    fn style(&self) -> Option<iced::theme::Style> {
        Some(cosmic::applet::style())
    }

    // libcosmic turns the popup's blur off as the theme changes (Orbit has
    // it off for libcosmic): the popup asks for its own again once redrawn.
    fn system_theme_update(&mut self, _keys: &[&'static str], _theme: &cosmic::cosmic_theme::Theme) -> app::Task<Message> {
        self.frost_epoch += 1;
        icons::clear_theme_cache();
        Task::none()
    }

    fn update(&mut self, message: Message) -> app::Task<Message> {
        match message {
            Message::Toggle => return if self.popup.is_some() { self.close() } else { self.open() },
            Message::Close => return self.close(),
            Message::Escape if self.grid_overlay.is_some() => {
                if self.grid_drawer_open {
                    self.grid_drawer_open = false;
                } else {
                    return self.close_grid_overlay();
                }
            }
            Message::Escape if self.popup.is_none() => {}
            // The search let go first.
            Message::Escape if !self.query.is_empty() => self.query.clear(),
            Message::Escape if self.page == Page::Main => return self.close(),
            // NetworkManager's question answered, not left hanging.
            Message::Escape if self.page == Page::Password => return self.update(Message::PasswordCancel),
            Message::Escape => return self.update(Message::Page(Page::Main)),
            Message::Shortcut => {
                self.keyed = self.popup.is_none();
                return self.update(Message::Toggle);
            }
            Message::Tab(back) if self.popup.is_some() && !self.query.is_empty() && self.page == Page::Main => {
                self.search_move(if back { -1 } else { 1 });
            }
            Message::Tab(back) if self.popup.is_some() => {
                use iced::advanced::widget::operation::{focusable, scoped};
                let action = if back {
                    iced::runtime::Action::widget(scoped(widget::Id::new(POPUP), focusable::focus_previous()))
                } else {
                    iced::runtime::Action::widget(scoped(widget::Id::new(POPUP), focusable::focus_next()))
                };
                return iced::runtime::task::effect(action);
            }
            Message::Tab(_) => {}
            // Not before: the popup's widgets are there once it has the keyboard.
            Message::PopupFocused(id) if self.keyed && self.popup == Some(id) => {
                self.keyed = false;
                return iced::widget::operation::focus(widget::Id::new(FIRST_TILE));
            }
            Message::PopupFocused(_) => {}
            // Not at first a space: that's not a search yet.
            Message::SearchType(text) if self.popup.is_some() && self.page == Page::Main && !(self.query.is_empty() && text.trim().is_empty()) => {
                let was_empty = self.query.is_empty();
                self.query.push_str(&text);
                self.search_selected = 0;
                // Only unfocus the popup once when entering search mode (not on every letter).
                if was_empty {
                    use iced::advanced::widget::operation::{focusable, scoped};
                    return iced::runtime::task::effect(iced::runtime::Action::widget(scoped(widget::Id::new(POPUP), focusable::unfocus())));
                }
            }
            Message::SearchType(_) => {}
            Message::SearchBack => {
                self.query.pop();
                self.search_selected = 0;
            }
            Message::SearchMove(delta) if self.popup.is_some() && self.page == Page::Main && !self.query.is_empty() => {
                self.search_move(delta);
            }
            Message::SearchMove(_) => {}
            Message::SearchGo if !self.query.is_empty() => {
                if let Some((_, hit)) = self.selected_hit() {
                    // A sum stays in sight, to show it was copied.
                    if !matches!(hit, Message::Copy(_)) {
                        self.clear_search();
                    }
                    return self.update(hit);
                }
            }
            Message::SearchGo => {}
            Message::SearchClear => self.query.clear(),
            Message::Wheel(id, delta) if Some(id) == self.core.main_window_id() => {
                let steps = self.notches(delta);
                if steps != 0.0 {
                    let level = (self.audio.volume + steps * 0.05).clamp(0.0, 1.0);
                    return self.update(Message::Volume(level));
                }
            }
            Message::Wheel(..) => {}
            Message::Middle(id) if Some(id) == self.core.main_window_id() => return self.update(Message::Mute),
            Message::Middle(_) => {}
            // A month a turn of the wheel or a swipe, not one per event
            // (a touchpad sends dozens; mouse_area also tells each twice).
            Message::MonthWheel(delta) => {
                if self.month_turned.is_some_and(|(_, at)| at.elapsed() < Duration::from_millis(250)) {
                    return Task::none();
                }
                let y = turn(delta);
                if y != 0.0 {
                    return self.update(if y > 0.0 { Message::PrevMonth } else { Message::NextMonth });
                }
            }
            // Clicked away: what close() does, the popup already gone.
            Message::Closed(id) => {
                if self.grid_overlay == Some(id) {
                    self.grid_overlay = None;
                    return self.reconcile_widgets();
                }
                if self.widget_surfaces.remove(&id).is_some() {
                    self.widget_applied.remove(&id);
                    return Task::none();
                }
                // The menu dismissed by a click elsewhere: gone already.
                if self.header_menu.is_some_and(|(_, menu)| menu == id) {
                    self.header_menu = None;
                }
                // Dismissed by a click elsewhere: gone already, the rest of
                // closing still to do.
                if self.popup == Some(id) {
                    self.popup = None;
                    let close = self.close();
                    self.closing = Some((id, Instant::now()));
                    // close() finds no popup and stops before telling the widgets.
                    if !self.mode_widgets && !self.prefs.desktop_stacks.is_empty() {
                        return Task::batch([close, fire(widgets::send_popup_open(false))]);
                    }
                    return close;
                }
            }
            Message::Page(page) => {
                // Looking for Bluetooth devices only while their page shows:
                // started or stopped, then the page gone to as ever.
                if let Some(looking) = self.discover(page == Page::Bluetooth && self.bt.powered) {
                    return Task::batch([looking, self.update(Message::Page(page))]);
                }
                self.bt_error = None;
                if page == Page::Tiling {
                    self.windowing = desktop::Windowing::read();
                }
                self.page = page;
                self.clear_search();
                self.paged = Instant::now();
                self.cheer();
                self.show_qr = false;
                self.confirming = None;
                // The QR and hotspot password stay only on their own page.
                self.wifi_qr = None;
                self.hotspot_password = None;
                self.hotspot_qr = None;
                if page == Page::Hotspot {
                    if let Some(path) = self.net.hotspot.as_ref().map(|h| h.path.clone()) {
                        return run(async move { Message::HotspotPassword(sys::wifi_password(path).await) });
                    }
                }
                if page == Page::Wifi {
                    // The address shown under the network in use.
                    let details = run(async { Message::Details(sys::details().await) });
                    if let Some(device) = self.net.wifi_device.clone() {
                        self.scanned = Some(Instant::now());
                        return Task::batch([fire(async move { _ = sys::scan_wifi(device).await }), details]);
                    }
                    return details;
                }
                // Read once as it opens: it changes slowly.
                if page == Page::Power && self.battery.is_some() {
                    return run(async { Message::BatteryHealth(sys::battery_health().await) });
                }
                if page == Page::Network {
                    self.details = None;
                    return run(async { Message::Details(sys::details().await) });
                }
                return self.read_bt_cards();
            }
            Message::OpenSettings(card) => {
                crate::settings::open(card);
                return self.close();
            }
            Message::OpenCardSettings(card) => {
                crate::settings::open(card.map(|c| format!("{c:?}")).as_deref());
                return self.close();
            }
            Message::PrefsChanged => {
                // Saved by the settings window (or by this applet: the same again).
                let mut fresh = Prefs::load_shared();
                // What's kept privately too (the user's own tiles, the
                // commands, Home Assistant's): saved by the window just before.
                crate::config::load_private(&mut fresh);
                // A script card changed: read anew (on the next tick, if open).
                self.scripts.retain(|id, _| {
                    let command = |p: &Prefs| p.scripts.iter().find(|c| c.id == *id).map(|c| c.command.clone());
                    command(&fresh).is_some() && command(&fresh) == command(&self.prefs)
                });
                fresh.recent_ssh = std::mem::take(&mut self.prefs.recent_ssh);
                let wanted = self.weather_wanted();
                let air_was = self.air_wanted();
                let usage_was = self.usage_wanted();
                let meeting_was = self.meeting_wanted();
                let old = std::mem::replace(&mut self.prefs, fresh);
                // What the slow cards ask about changed, or which of them show: asked again.
                let asked = |p: &Prefs| (p.sections.clone(), p.git_roots.clone(), p.uptime_endpoints.clone(), p.backup_custom_cmd.clone(), p.ha_url.clone(), p.ha_token.clone(), p.ha_entities.clone());
                if asked(&old) != asked(&self.prefs) {
                    self.slow_at = None;
                }
                if old.sections != self.prefs.sections || old.tiles != self.prefs.tiles {
                    self.read_on_open = None;
                }
                self.pomodoro.configure(
                    self.prefs.pomodoro_focus,
                    self.prefs.pomodoro_break,
                    self.prefs.pomodoro_long_break,
                );
                self.apply_clock();
                self.find_zone();
                // A tile deleted and a new one made get the same id: the old
                // one's "on" isn't the new one's.
                let kept = |c: &crate::config::Custom| old.custom.iter().any(|o| o.id == c.id && o.status == c.status);
                let prefs = &self.prefs;
                self.custom_on.retain(|id| prefs.custom.iter().any(|c| c.id == *id && kept(c)));
                let mut tasks = Vec::new();
                if !meeting_was && self.meeting_wanted() {
                    tasks.push(self.update(Message::ReadToday));
                }
                // A calendar turned on or off: the month and today read again.
                if old.hidden_calendars != self.prefs.hidden_calendars {
                    self.events_read = None;
                    self.agenda_read = None;
                    tasks.push(self.load_events());
                    tasks.push(self.update(Message::ReadToday));
                } else if !old.calendar_agenda || old.agenda_days != self.prefs.agenda_days {
                    // Turned to the agenda in the settings, or to more days of it.
                    self.agenda_read = None;
                    tasks.push(self.load_agenda());
                }
                if old.weather_place != self.prefs.weather_place || (old.fahrenheit(), old.wind_ms) != self.units() {
                    // The other places' too: read in the units as they were.
                    self.weather_others.clear();
                    self.weather = None;
                    tasks.push(self.update(Message::CheckWeather));
                    // Another place shown: it too, not left bare till turned to again.
                    if self.weather_index > 0 {
                        tasks.push(self.update(Message::WeatherPlace(self.weather_index)));
                    }
                } else if !wanted && self.weather_wanted() && self.weather.is_none() {
                    tasks.push(self.update(Message::CheckWeather));
                } else if !air_was && self.air_wanted() && self.weather_wanted() {
                    tasks.push(self.update(Message::CheckWeather));
                }
                let live_places: HashSet<(i64, i64)> = self.prefs.weather_places.iter().map(weather::key).collect();
                self.weather_others.retain(|k, _| live_places.contains(k));
                if !usage_was && self.usage_wanted() {
                    tasks.push(self.read_usage());
                }
                // The history just turned on: it starts with what's read now.
                if !old.usage_history && self.prefs.usage_history {
                    self.track_usage();
                }
                // Open: again, in its new shape.
                if self.popup.is_some()
                    && (old.layout != self.prefs.layout
                        || old.columns() != self.prefs.columns()
                        || old.column_slots != self.prefs.column_slots)
                {
                    let close = self.close();
                    tasks.push(Task::batch([close, self.show()]));
                }
                if old.recent_files != self.prefs.recent_files
                    && (self.prefs.sections.contains(&Section::RecentFiles) || self.prefs.is_pinned(Section::RecentFiles))
                {
                    let sources_changed = old.recent_files.recently_used != self.prefs.recent_files.recently_used
                        || old.recent_files.downloads != self.prefs.recent_files.downloads
                        || old.recent_files.pictures != self.prefs.recent_files.pictures
                        || old.recent_files.documents != self.prefs.recent_files.documents
                        || old.recent_files.desktop != self.prefs.recent_files.desktop
                        || old.recent_files.limit != self.prefs.recent_files.limit;
                    if sources_changed {
                        tasks.push(self.read_recent_files());
                    } else if old.recent_files.view != self.prefs.recent_files.view
                        && self.prefs.recent_files.view == crate::recent_files::RecentFilesView::Grid
                    {
                        tasks.push(self.read_recent_file_thumbs());
                    }
                }
                if self.mode_widgets {
                    if old.desktop_stacks != self.prefs.desktop_stacks
                        || old.desktop_gap != self.prefs.desktop_gap
                        || old.desktop_layer != self.prefs.desktop_layer
                    {
                        tasks.push(self.reconcile_widgets());
                    }
                    let newly_pinned = self
                        .prefs
                        .desktop_stacks
                        .iter()
                        .flat_map(|s| s.cards.iter())
                        .any(|c| !old.is_pinned(*c));
                    if newly_pinned {
                        tasks.extend(self.read_shown());
                    }
                } else if old.desktop_stacks.is_empty() && !self.prefs.desktop_stacks.is_empty() && preview().is_none() {
                    widgets::ensure_running(false);
                }
                return Task::batch(tasks);
            }
            Message::ShowQr(on) => {
                self.show_qr = on;
                let Some(ap) = self.net.access_points.iter().find(|ap| ap.active).cloned() else { return Task::none() };
                if !on || self.wifi_qr.as_ref().is_some_and(|(ssid, _)| *ssid == ap.ssid) {
                    return Task::none();
                }
                if !ap.secure {
                    self.wifi_qr = icons::qr(&sys::wifi_qr_text(&ap.ssid, None)).map(|qr| (ap.ssid, qr));
                } else if let Some(path) = ap.saved {
                    return run(async move { Message::WifiPassword(ap.ssid, sys::wifi_password(path).await) });
                }
            }
            Message::WifiPassword(ssid, password) => match password {
                Some(p) => self.wifi_qr = icons::qr(&sys::wifi_qr_text(&ssid, Some(&p))).map(|qr| (ssid, qr)),
                // Not to be read (a company login, a keyring): no share.
                None => {
                    self.show_qr = false;
                    self.wifi_unshared = Some(ssid);
                }
            },
            Message::Displays(displays) => self.displays = displays,
            Message::DisplayOn(name, on) => {
                return run(async move {
                    displays::set_enabled(name, on).await;
                    Message::Displays(displays::list().await)
                });
            }
            Message::DisplayScale(name, scale) => {
                if let Some(display) = self.displays.iter().find(|d| d.name == name).cloned() {
                    return run(async move {
                        displays::set_scale(display, scale).await;
                        Message::Displays(displays::list().await)
                    });
                }
            }
            Message::Mirror(name, from) => {
                return run(async move {
                    displays::mirror(name, from).await;
                    Message::Displays(displays::list().await)
                });
            }
            Message::Drives(drives) => self.drives = drives,
            Message::User(user) => self.user = user,
            Message::SeekDrag(at) => {
                self.seek_drag = Some(at);
                return self.settle();
            }
            Message::Docker(stacks) => {
                let stacks = if private() { Some(docker::preview()) } else { stacks };
                // A preview shows the first stack open.
                if preview().is_some() && self.docker_open.is_empty() {
                    self.docker_open.extend(stacks.iter().flatten().next().map(|s| s.name.clone()));
                }
                self.docker = stacks;
            }
            Message::DockerRefresh => {
                self.spun = Some(("docker", Instant::now()));
                return run(async { Message::Docker(docker::stacks().await) });
            }
            Message::DockerStack(name) => {
                if self.docker_open.contains(&name) {
                    self.docker_open.retain(|n| *n != name);
                } else {
                    self.docker_open.push(name);
                }
            }
            Message::DockerLogs(id) => {
                docker::logs(&id);
                return self.close();
            }
            Message::DockerContainer(action, id) => {
                self.docker_busy.push(id.clone());
                return run(async move {
                    docker::container(action, id.clone()).await;
                    Message::DockerDone(id, docker::stacks().await)
                });
            }
            Message::Confirm(key) => self.confirming = key,
            Message::DockerStackAction(action, name) => {
                self.confirming = None;
                let key = format!("stack:{name}");
                self.docker_busy.push(key.clone());
                return run(async move {
                    docker::stack(action, name).await;
                    Message::DockerDone(key, docker::stacks().await)
                });
            }
            Message::DockerDone(key, stacks) => {
                self.docker_busy.retain(|k| *k != key);
                self.docker = stacks;
            }
            Message::Tailscale(status) => {
                self.tailscale = if private() { Some(tailscale::preview()) } else { status };
            }
            Message::TailscaleRefresh => {
                self.spun = Some(("tailscale", Instant::now()));
                self.tailscale_error = None;
                return self.read_tailscale();
            }
            Message::TailscaleToggle(up) => {
                self.tailscale_busy = true;
                self.tailscale_error = None;
                return run(async move {
                    let result = tailscale::set_connected(up).await;
                    Message::TailscaleDone(result, tailscale::status().await)
                });
            }
            Message::TailscalePeersToggle => {
                self.tailscale_open = !self.tailscale_open;
                self.toggled = Some(("tailscale", Instant::now()));
            }
            Message::TailscaleExitNode(ip) => {
                self.tailscale_busy = true;
                self.tailscale_error = None;
                return run(async move {
                    let result = tailscale::set_exit_node(ip).await;
                    Message::TailscaleDone(result, tailscale::status().await)
                });
            }
            Message::TailscaleSsh(target) => {
                tailscale::ssh(&target);
                return self.close();
            }
            Message::TailscaleDone(result, status) => {
                self.tailscale_busy = false;
                self.tailscale_error = result.err();
                self.tailscale = if private() { Some(tailscale::preview()) } else { status };
            }
            Message::ClipboardRead(captured) => {
                let limit = self.prefs.clipboard_limit as usize;
                match captured {
                    // A one-time code Orbit itself copied isn't history.
                    crate::clipboard::Captured::Text(text) if self.unkept.as_ref() == Some(&text) => {}
                    crate::clipboard::Captured::Text(text) => self.clipboard_change(|list| crate::clipboard::push(list, text, limit)),
                    crate::clipboard::Captured::Image { filename, size, thumb } => {
                        self.clipboard_thumbs.insert(filename.clone(), Some(picture(thumb)));
                        self.clipboard_change(|list| crate::clipboard::push_image(list, filename, size, limit));
                    }
                }
            }
            Message::ClipboardThumbs(thumbs) => self.clipboard_thumbs.extend(thumbs.into_iter().map(|(file, thumb)| (file, Some(picture(thumb))))),
            Message::CopyCode(code) => {
                self.unkept = Some(code.clone());
                return self.update(Message::Copy(code));
            }
            Message::ClipboardCopyImage(filename) => {
                self.copied = Some((filename.clone(), Instant::now()));
                crate::clipboard::copy_image(filename);
            }
            Message::ClipboardQuery(q) => {
                if !q.trim().is_empty() {
                    self.clipboard_open = true;
                }
                self.clipboard_query = q;
            }
            Message::ClipboardToggle => {
                self.clipboard_open = !self.clipboard_open;
                self.toggled = Some(("clipboard", Instant::now()));
            }
            Message::ClipboardPin(id) => self.clipboard_change(|list| crate::clipboard::toggle_pin(list, id)),
            Message::ClipboardDelete(id) => self.clipboard_change(|list| crate::clipboard::remove(list, id)),
            Message::ClipboardClear => {
                self.confirming = None;
                self.clipboard_change(crate::clipboard::clear_unpinned);
            }
            // A preview's cards show made-up things: its screenshots go public.
            Message::GitRepos(repos) => self.git_repos = if private() { crate::git::preview() } else { repos },
            Message::GitRefresh => {
                self.spun = Some(("git", Instant::now()));
                return self.read_git();
            }
            Message::GitOpenTerminal(path) => {
                docker::terminal_in(&path);
                return self.close();
            }
            Message::UptimeStatuses(statuses) => self.uptime_statuses = if private() { crate::uptime::preview() } else { statuses },
            Message::UptimeRefresh => {
                self.spun = Some(("uptime", Instant::now()));
                return self.read_uptime();
            }
            Message::Backups(sources) => self.backups = if private() { crate::backups::preview() } else { sources },
            Message::BackupsRefresh => {
                self.spun = Some(("backups", Instant::now()));
                return self.read_backups();
            }
            Message::RecentFiles(items) => {
                self.recent_files_scanning = false;
                self.recent_files = if private() { crate::recent_files::preview() } else { items };
                return self.read_recent_file_thumbs();
            }
            Message::RecentFileThumbs(thumbs) => {
                for ((path, ts), thumb) in thumbs {
                    if self.recent_files.iter().any(|f| f.path == path && f.timestamp == ts) {
                        self.recent_file_thumbs.insert(path, (ts, Some(picture(thumb))));
                    }
                }
            }
            Message::RecentFilesToggle => {
                self.toggled = Some(("recent_files", Instant::now()));
                self.pref(|p| p.recent_files_open = !p.recent_files_open);
            }
            Message::RecentFilesRefresh => {
                self.spun = Some(("recent_files", Instant::now()));
                return self.read_recent_files();
            }
            Message::RecentFileOpen(path) => {
                if private() {
                    return Task::none();
                }
                if !crate::recent_files::open_file(&path) {
                    return self.read_recent_files();
                }
                return self.close();
            }
            Message::RecentFileFolder(path) => {
                if private() {
                    return Task::none();
                }
                if !crate::recent_files::open_folder(&path) {
                    return self.read_recent_files();
                }
                return self.close();
            }
            Message::EnableRecentFiles => {
                self.query.clear();
                self.search_selected = 0;
                if !self.prefs.sections.contains(&Section::RecentFiles) {
                    self.pref(|p| p.sections.push(Section::RecentFiles));
                }
                return self.read_recent_files();
            }
            Message::HaEntities(_) if private() => self.ha_entities = crate::homeassistant::preview(),
            Message::HaEntities(Ok(list)) => {
                self.ha_entities = list;
                self.ha_error = None;
            }
            Message::HaEntities(Err(err)) => {
                self.ha_error = Some(err);
            }
            Message::HaRefresh => {
                self.spun = Some(("ha", Instant::now()));
                return self.read_ha(None);
            }
            Message::HaToggle(entity) if private() => {
                if let Some(e) = self.ha_entities.iter_mut().find(|e| e.entity_id == entity) {
                    e.state = if e.is_on() { "off".into() } else { "on".into() };
                }
            }
            Message::HaToggle(entity) => return self.read_ha(Some((entity, false))),
            Message::HabitInput(s) => self.habit_input = s,
            Message::HabitAdd => {
                let name = std::mem::take(&mut self.habit_input);
                self.habits_change(|list| crate::habits::add(list, name));
            }
            Message::HabitQuickAdd(name) => {
                self.clear_search();
                self.habits_change(|list| crate::habits::add(list, name));
            }
            Message::HabitToggle(id) => {
                let today = self.now.date();
                self.habits_change(|list| crate::habits::toggle(list, id, today));
            }
            Message::HabitDelete(id) => {
                self.confirming = None;
                self.habits_change(|list| crate::habits::remove(list, id));
            }
            Message::OcrReady(ready) => self.ocr_ready = ready,
            // The popup's closed: told in a notification, as a picked colour is.
            Message::OcrDone(Ok(Some(text))) if !text.is_empty() => {
                let shown = crate::clipboard::one_line(&text, 80);
                return Task::batch([cosmic::iced::clipboard::write(text), fire(desktop::notify(T.ocr_copied.to_string(), shown))]);
            }
            Message::OcrDone(Ok(Some(_))) => return fire(desktop::notify(T.ocr.to_string(), T.ocr_empty.to_string())),
            // Cancelled: nothing to tell.
            Message::OcrDone(Ok(None)) => {}
            Message::OcrDone(Err(err)) => {
                return fire(desktop::notify(T.ocr.to_string(), err));
            }
            Message::QuickTask(summary) => {
                self.clear_search();
                self.task_input = summary;
                return self.update(Message::AddTask);
            }
            Message::QuickNote(line) => {
                self.clear_search();
                // The note as saved, unless an edit here waits to be: the
                // desktop's card may have written it since.
                let mut text = if self.note_changed.is_none() && !private() { crate::config::load_note() } else { self.note.text() };
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&line);
                self.note = iced::widget::text_editor::Content::with_text(&text);
                self.refresh_note_checklist();
                // Kept as an edit of the card is (see `save_note`).
                self.note_changed = Some(Instant::now());
            }
            Message::EyeCareToggle(on) => {
                self.pref(|p| p.eye_care = on);
                self.eye_care.set_enabled(on, Instant::now());
            }
            Message::AppPoll => {
                if !self.apps_polling {
                    self.apps_polling = true;
                    return run(async { Message::AppsRunning(crate::autoscene::running().await) });
                }
            }
            // Not read this time: no news, and nothing "starts" when the next read works.
            Message::AppsRunning(None) => self.apps_polling = false,
            Message::AppsRunning(Some(list)) => {
                self.apps_polling = false;
                let ids = self.scene_watch.apps(&self.prefs.scenes, &list);
                return self.scenes_on(ids);
            }
            Message::InstalledApps(apps) => {
                self.installed_apps = apps;
                self.rebuild_app_icons();
            }
            Message::WindowsCapture => {
                self.spun = Some(("windows", Instant::now()));
                self.capture_windows(false);
            }
            Message::WindowActivate(id) => {
                self.clear_search();
                if let Some(tx) = &self.workspaces {
                    _ = tx.send(workspaces::Command::ActivateWindow(id));
                }
                return self.close();
            }
            Message::WindowClose(id) if private() => {
                self.open_windows.retain(|w| w.id != id);
            }
            Message::WindowClose(id) => {
                if let Some(tx) = &self.workspaces {
                    _ = tx.send(workspaces::Command::CloseWindow(id));
                }
            }
            Message::LaunchApp(id) => {
                self.clear_search();
                if let Some(app) = self.installed_apps.iter().find(|a| a.id == id) {
                    crate::apps::launch(app);
                }
                return self.close();
            }
            Message::Usage(providers) => {
                self.usage_reading = false;
                self.usage_at = Some(Instant::now());
                // A limit nearly used up since the last read, or over; the
                // share as the card has it, used or left.
                let left = self.prefs.usage_left;
                let share = |used: f32| if left { 100.0 - used } else { used };
                let told: Vec<_> = usage::alerts(&self.usage, &providers, &mut self.usage_told)
                    .into_iter()
                    .filter(|(name, ..)| self.prefs.usage_alerts && !self.prefs.usage_hidden.iter().any(|hidden| hidden == name))
                    .map(|(name, window, alert)| {
                        let body = match alert {
                            usage::Alert::Near(percent) => format!("{} · {:.0}%", T.usage_near, share(percent)),
                            usage::Alert::Renewed => T.usage_renewed.to_string(),
                        };
                        fire(desktop::notify(format!("{name} · {}", window_name(&window)), body))
                    })
                    .collect();
                self.usage = providers;
                self.track_usage();
                return Task::batch(told);
            }
            Message::UsageRefresh => {
                self.spun = Some(("usage", Instant::now()));
                return self.read_usage();
            }
            // The panel icons' tooltips. One waits 100 ms after the pointer
            // comes, then is put up whatever happened meanwhile; and the
            // panel closes every grabbing popup when another popup is added.
            // So a click inside those 100 ms opened the popup and the tooltip
            // took it away. The wait is run here, for what it ends in to come
            // back through here, and no tooltip is put up over the popup.
            Message::Surface(surface::Action::Task(wait)) => return wait().map(|action| cosmic::Action::App(Message::Surface(action))),
            Message::Surface(surface::Action::Popup(..)) if self.popup.is_some() => {}
            Message::Surface(action) => return cosmic::task::message(cosmic::Action::Surface(action)),
            Message::SshHosts(hosts) => self.ssh_hosts = if private() { dev::preview_hosts() } else { hosts },
            Message::SshInput(input) => self.ssh_input = input,
            Message::Ssh(destination) => {
                let destination = destination.trim().to_string();
                if !dev::safe_word(&destination) {
                    return Task::none();
                }
                dev::ssh(&destination);
                self.ssh_input.clear();
                let recent = &mut self.prefs.recent_ssh;
                recent.retain(|d| *d != destination);
                recent.insert(0, destination);
                recent.truncate(6);
                crate::config::save_recent_ssh(recent);
                return self.close();
            }
            Message::Ports(ports) => self.ports = ports,
            Message::PortsRefresh => {
                self.spun = Some(("ports", Instant::now()));
                return run(async { Message::Ports(dev::ports().await) });
            }
            Message::PortsQuery(query) => self.ports_query = query.chars().filter(|c| !c.is_control()).take(32).collect(),
            // Only a list read the way it's now asked for.
            Message::Processes(memory, processes) => {
                if memory == self.processes_by_memory {
                    self.processes = processes;
                }
                if private() {
                    let made_up = |name: &str, cpu: f32, memory: u64| dev::Process { pid: 0, name: name.into(), cpu, memory, own: true };
                    self.processes = vec![made_up("firefox", 18.0, 812_000), made_up("cosmic-term", 4.0, 96_000), made_up("code", 3.0, 640_000)];
                }
            }
            Message::ProcessesBy(memory) => {
                self.processes_by_memory = memory;
                return run(async move { Message::Processes(memory, dev::processes(memory).await) });
            }
            Message::End(pid) => {
                self.confirming = None;
                let memory = self.processes_by_memory;
                return run(async move {
                    dev::end(pid).await;
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    let (ports, processes) = tokio::join!(dev::ports(), dev::processes(memory));
                    Message::Ended(ports, memory, processes)
                });
            }
            Message::Ended(ports, memory, processes) => {
                self.ports = ports;
                return self.update(Message::Processes(memory, processes));
            }
            // A preview's are made up: a machine's name is the user's own.
            Message::Vms(_) if private() => {
                self.vms = Some(vec![
                    dev::Vm { name: "ubuntu-24.04".into(), state: "running".into() },
                    dev::Vm { name: "windows-11".into(), state: "shut off".into() },
                ]);
            }
            Message::Vms(vms) => self.vms = vms,
            Message::VmAction(action, name) => {
                self.confirming = None;
                self.vms_busy.push(name.clone());
                return run(async move {
                    dev::vm(action, name.clone()).await;
                    Message::VmDone(name)
                });
            }
            Message::VmDone(name) => {
                self.vms_busy.retain(|n| *n != name);
                return run(async { Message::Vms(dev::vms().await) });
            }
            Message::Phone(_) if private() => self.phone = Some(phone::preview(T.section_phone)),
            Message::Phone(devices) => self.phone = devices,
            Message::PhoneChanged => return run(async { Message::Phone(phone::devices().await) }),
            Message::PhoneSend(id, plugin, method) => return fire(phone::send(id, plugin, method, None)),
            Message::PhoneClipboard(id) => {
                return cosmic::iced::clipboard::read().map(move |text| cosmic::action::app(Message::PhoneShareText(id.clone(), text)));
            }
            Message::PhoneShareText(id, Some(text)) if !text.is_empty() && !private() => {
                return fire(phone::send(id, "share", "shareText", Some(text)));
            }
            Message::PhoneShareText(..) => {}
            Message::PhoneSendFiles(_) if private() => {}
            // The popup's out of the way of the file chooser first.
            Message::PhoneSendFiles(id) => {
                return self.close().chain(fire(async move {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    if let Err(err) = phone::send_files(id, T.phone_send_files).await {
                        desktop::notify(T.phone_send_files.to_string(), err).await;
                    }
                }));
            }
            Message::PhoneDismiss(path) => {
                if let Some(devices) = self.phone.as_mut() {
                    devices.iter_mut().for_each(|d| d.notifications.retain(|n| n.path != path));
                }
                return fire(phone::dismiss(path));
            }
            Message::Console(name) => {
                dev::console(&name);
                return self.close();
            }
            Message::Services(user, units) => {
                if user == self.services_user {
                    self.services = if private() { Some(services::preview()) } else { units };
                }
            }
            Message::ServicesScope(user) => {
                self.spun = Some(("services", Instant::now()));
                self.services_user = user;
                self.services = None;
                self.services_error = None;
                return run(async move { Message::Services(user, services::list(user).await) });
            }
            Message::ServicesQuery(query) => self.services_query = query,
            Message::ServiceAction(action, unit) => {
                let user = self.services_user;
                self.confirming = None;
                let busy = format!("{}:{unit}", if user { "user" } else { "system" });
                self.services_busy.push(busy.clone());
                self.services_error = None;
                return run(async move {
                    let result = services::act(user, action, unit).await;
                    Message::ServiceDone(busy, result)
                });
            }
            Message::ServiceDone(unit, result) => {
                self.services_busy.retain(|u| *u != unit);
                if let Err(err) = result {
                    // A password asked for and not given is the user's choice, not news.
                    if !err.contains("Interactive authentication required") && !err.contains("dismissed") {
                        self.services_error = Some(err.lines().next().unwrap_or_default().to_string());
                    }
                }
                let user = self.services_user;
                return run(async move { Message::Services(user, services::list(user).await) });
            }
            Message::ServiceLogs(unit) => {
                services::logs(self.services_user, &unit);
                return self.close();
            }
            Message::PinService(key) => {
                self.pref(|p| {
                    if p.pinned_services.contains(&key) {
                        p.pinned_services.retain(|k| *k != key);
                    } else {
                        p.pinned_services.push(key);
                    }
                });
            }
            Message::DockerFolder(folder) => {
                docker::terminal_in(&folder);
                return self.close();
            }
            Message::DockerShell(id) => {
                docker::shell(&id);
                return self.close();
            }
            Message::Note(action) => {
                let edited = action.is_edit();
                if edited {
                    self.note_changed = Some(Instant::now());
                }
                self.note.perform(action);
                if edited {
                    self.refresh_note_checklist();
                }
            }
            Message::NoteCheck(line) => {
                if let Some(text) = crate::checklist::toggle(&self.note.text(), line) {
                    // The same length: the cursor stays where it was.
                    let cursor = self.note.cursor();
                    self.note = iced::widget::text_editor::Content::with_text(&text);
                    self.note.move_to(cursor);
                    self.refresh_note_checklist();
                    if !private() {
                        self.note_changed = Some(Instant::now());
                        self.save_note();
                    }
                }
            }
            Message::NoteClearDone => {
                if let Some(text) = crate::checklist::clear_done(&self.note.text()) {
                    self.note = iced::widget::text_editor::Content::with_text(&text);
                    self.refresh_note_checklist();
                    if !private() {
                        self.note_changed = Some(Instant::now());
                        self.save_note();
                    }
                }
            }
            Message::Seek => {
                if let (Some(at), Some(media)) = (self.seek_drag.take(), self.media.as_mut()) {
                    let to = Duration::from_secs_f32(at);
                    media.position = to;
                    media.read_at = Instant::now();
                    let media = media.clone();
                    return fire(media::seek(media, to));
                }
            }
            Message::Eject(drive) => {
                if std::mem::replace(&mut self.ejecting, true) {
                    return Task::none();
                }
                self.eject_error = None;
                return run(async move {
                    let ejected = sys::eject(drive).await.map_err(|e| e.to_string());
                    Message::Ejected(ejected, sys::drives().await.unwrap_or_default())
                });
            }
            Message::Ejected(ejected, drives) => {
                // "Target is busy": something still has a file open on it.
                self.eject_error = ejected.err();
                self.drives = drives;
                self.ejecting = false;
            }
            Message::OpenPath(path) => {
                crate::host::open_path(&path);
                return self.close();
            }
            Message::Monitors(monitors) => {
                if !self.adjusting() {
                    self.monitors = monitors;
                }
                // The monitors have settled (see `ddc_due`), at start all of
                // them, and their DDC is read: now the scenes of one that
                // came or went, which may set its brightness.
                let names: Vec<String> = self.desktop_outputs.iter().map(|o| o.name.clone()).collect();
                let ids = self.scene_watch.monitors(&self.prefs.scenes, &names);
                return self.scenes_on(ids);
            }
            Message::MonitorLevel(display, level) => {
                let Some(m) = self.monitors.iter_mut().find(|m| m.bus == display) else { return Task::none() };
                m.level = (level * m.max as f32).round() as u16;
                self.adjusting = Some(Instant::now());
                self.ddc_waiting.retain(|(d, _)| *d != display);
                self.ddc_waiting.push((display, m.level));
                return self.ddc_write(display);
            }
            Message::MonitorWritten(display) => {
                self.ddc_writing.retain(|d| *d != display);
                return self.ddc_write(display);
            }
            Message::Details(details) => self.details = details,
            Message::Copy(text) => {
                self.copied = Some((text.clone(), Instant::now()));
                // One frame later, to turn the check mark back.
                let back = run(async {
                    tokio::time::sleep(flourish::COPIED).await;
                    Message::Frame
                });
                return Task::batch([cosmic::iced::clipboard::write(text), back]);
            }
            Message::OutputGone(wl_output) => {
                self.ddc_outputs.clear();
                self.ddc_due = Some(Instant::now() + Duration::from_secs(3));
                self.desktop_outputs.retain(|o| o.wl_output != wl_output);
                if let Some(ref sel) = self.editor_output
                    && !self.desktop_outputs.iter().any(|o| &o.name == sel)
                {
                    self.editor_output = self.primary_output_name();
                }
                if self.mode_widgets {
                    return self.reconcile_widgets();
                }
            }
            Message::Screen(name, size, position, wl_output) => {
                // A monitor plugged in (or the first ones, at start): its DDC
                // looked for once they've settled.
                if !name.is_empty() && self.ddc_outputs.insert(name.clone()) {
                    self.ddc_due = Some(Instant::now() + Duration::from_secs(3));
                }
                if let Some(size) = size {
                    let prev_entry = self.desktop_outputs.iter().position(|o| {
                        o.wl_output == wl_output || (!name.is_empty() && o.name == name)
                    });
                    let mut outputs_changed = false;
                    if let Some(idx) = prev_entry {
                        let entry = &mut self.desktop_outputs[idx];
                        if entry.size != size
                            || entry.position != position
                            || entry.wl_output != wl_output
                            || entry.name != name
                        {
                            entry.name = name.clone();
                            entry.size = size;
                            entry.position = position;
                            entry.wl_output = wl_output;
                            outputs_changed = true;
                        }
                    } else if !name.is_empty() {
                        self.desktop_outputs.push(desktop_widgets::OutputEntry {
                            name: name.clone(),
                            size,
                            position,
                            insets: widgets::read_panel_insets(&name),
                            wl_output,
                        });
                        outputs_changed = true;
                    }
                    if outputs_changed {
                        self.desktop_outputs
                            .sort_by(|a, b| (a.position != (0, 0), a.position.0, a.position.1, a.name.clone())
                                .cmp(&(b.position != (0, 0), b.position.0, b.position.1, b.name.clone())));
                        if self.editor_output.is_none() {
                            self.editor_output = self.primary_output_name();
                        }
                    }

                    if !self.desktop_bounds_measured
                        && (self.mode_widgets || name == self.core.applet.output_name || self.core.applet.output_name.is_empty())
                    {
                        if self.screen != size {
                            self.screen = size;
                            outputs_changed = true;
                        }
                    }
                    if self.mode_widgets && outputs_changed {
                        return self.reconcile_widgets();
                    }
                }
            }
            Message::Frost(epoch, panes) => {
                if epoch != self.frost_epoch {
                    return Task::none();
                }
                let Some(id) = self.popup else { return Task::none() };
                let theme = cosmic::theme::active();
                // Frosted applets off: no blur at all.
                let region = theme.transparent.then(|| frost::region(&panes, theme.cosmic().corner_radii.radius_m[0]));
                return cosmic::iced::runtime::task::effect(cosmic::iced::runtime::Action::PlatformSpecific(
                    cosmic::iced::runtime::platform_specific::Action::Wayland(
                        cosmic::iced::runtime::platform_specific::wayland::Action::BlurSurface(id, region),
                    ),
                ));
            }
            Message::Tick => {
                let mut tasks = Vec::new();
                let now = Instant::now();
                // Instants stand still while suspended; a timer counts the
                // time asleep too (a pomodoro waits: no one was working).
                let wall = jiff::Timestamp::now();
                let (then, wall_then) = std::mem::replace(&mut self.ticked, (now, wall));
                let slept = Duration::try_from(wall.duration_since(wall_then)).unwrap_or_default().saturating_sub(now - then);
                if slept > Duration::from_secs(5) {
                    for (ends, _, _) in &mut self.timers {
                        *ends = ends.checked_sub(slept).unwrap_or(now);
                    }
                }
                // The widgets ask only with the sliders on the desktop: the
                // asking stutters the whole screen, and the editor opens into it.
                // Nor a preview: a slider coming three seconds in resizes the
                // popup in the middle of a recording.
                if self.ddc_due.is_some_and(|due| due <= now) && (!self.mode_widgets || self.prefs.is_pinned(Section::Controls)) && preview().is_none() {
                    self.ddc_due = None;
                    tasks.push(run(async { Message::Monitors(ddc::monitors().await) }));
                }
                // Snoozed ones whose hour is up: back as new, the bell ringing.
                if !self.snoozed.is_empty() {
                    let back = notifications::due(&mut self.snoozed, std::time::SystemTime::now());
                    if !back.is_empty() {
                        for mut n in back {
                            n.key = self.next_key();
                            self.notified = Some((n.key, now));
                            self.notifications.insert(0, n);
                        }
                        self.notifications.truncate(50);
                        self.keep_notifications();
                    }
                }
                // A chime with a timer done (not in Do not disturb), and with an
                // alarm (set to ring, so in it too); if sounds are on.
                let mut chime = !self.dnd && self.timers.iter().any(|(ends, _, _)| *ends <= now);
                for (_, length, name) in self.timers.iter().filter(|(ends, _, _)| *ends <= now) {
                    let title = if name.is_empty() { T.timer_done.to_string() } else { crate::alarms::title(name) };
                    tasks.push(fire(desktop::notify(title, pomodoro::clock(*length))));
                }
                self.timers.retain(|(ends, _, _)| *ends > now);
                // The desktop widgets' process shares the alarms: each reads what
                // the other saved, and only the applet rings them.
                // ponytail: a small file read a second; inotify on alarms.json if that costs.
                if std::mem::take(&mut self.clipboard_dirty) {
                    crate::clipboard::save_later(self.clipboard_history.clone());
                }
                if !self.prefs.desktop_stacks.is_empty() && !private() {
                    if crate::config::newer("alarms.json", &mut self.alarms_seen) {
                        self.alarms = crate::config::load_alarms();
                    }
                    // The habits and the clipboard's history too, where their
                    // cards are out there: read again when the other process saved them.
                    if self.prefs.is_pinned(Section::Habits) && crate::config::newer("habits.json", &mut self.habits_seen) {
                        self.habits = crate::habits::load();
                    }
                    if self.prefs.is_pinned(Section::Clipboard) {
                        self.clipboard_fresh();
                        tasks.push(self.read_clipboard_thumbs());
                    }
                }
                if self.confetti.is_some_and(|at| at.elapsed().as_secs_f32() >= sky::CONFETTI) {
                    self.confetti = None;
                }
                // Alarms go by the wall clock: right after a suspend too.
                if !self.mode_widgets && self.alarms.iter().any(|a| a.at <= wall.as_second()) {
                    let rung = crate::alarms::ring(&mut self.alarms, &ZonedDateTime::now());
                    crate::config::save_alarms(&self.alarms);
                    chime |= !rung.is_empty();
                    for a in rung {
                        let title = if a.name.is_empty() { T.alarm.to_string() } else { crate::alarms::title(&a.name) };
                        tasks.push(notify_with(
                            title,
                            i18n::clock(a.time()),
                            vec![("snooze", T.snooze_five.to_string())],
                            Followup::SnoozeAlarm { name: a.name },
                        ));
                    }
                }
                if chime {
                    self.sound("complete");
                }
                if self.note_changed.is_some_and(|at| at.elapsed() >= Duration::from_secs(1)) {
                    self.save_note();
                }
                if let (Some(at), Some(lasts)) = (self.wifi_lost, self.prefs.wifi_badge.lasts()) {
                    if at.elapsed() >= lasts {
                        self.wifi_lost = None;
                    }
                }
                // On the desktop no popup opens to read them again: every five minutes.
                if self.mode_widgets && self.slow_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(300)) {
                    let pinned: Vec<Section> = self.prefs.desktop_stacks.iter().flat_map(|stack| stack.cards.iter().copied()).collect();
                    tasks.extend(self.read_slow(|section| pinned.contains(&section)));
                }
                if self.mode_widgets
                    && self.prefs.is_pinned(Section::RecentFiles)
                    && self.recent_files_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(60))
                {
                    tasks.push(self.read_recent_files());
                }
                // The AI assistants' limits every five minutes, for the panel.
                if self.usage_wanted() && self.usage_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(300)) {
                    tasks.push(self.read_usage());
                }
                // The user's tiles' states: every few seconds while the popup
                // shows, now and then for the panel; one round at a time.
                let every = Duration::from_secs(if self.popup.is_some() { 3 } else { 30 });
                if !self.custom_polling && self.custom_asked.is_none_or(|t| t.elapsed() >= every) {
                    let checks: Vec<(u32, String)> = self
                        .prefs
                        .custom
                        .iter()
                        .filter(|c| !c.status.trim().is_empty() && self.prefs.tiles.contains(&Tile::Custom(c.id)))
                        .map(|c| (c.id, c.status.clone()))
                        .collect();
                    self.custom_asked = Some(Instant::now());
                    if !checks.is_empty() {
                        self.custom_polling = true;
                        tasks.push(run(async move {
                            let mut on = Vec::new();
                            for (id, status) in checks {
                                // One that hangs counts as off, and is ended.
                                let run = crate::host::command("sh").args(["-c", &status]).kill_on_drop(true).output();
                                let ok = tokio::time::timeout(Duration::from_secs(2), run)
                                    .await
                                    .is_ok_and(|out| out.is_ok_and(|o| o.status.success()));
                                if ok {
                                    on.push(id);
                                }
                            }
                            Message::CustomOn(on)
                        }));
                    }
                }
                // The script cards shown, each at its interval: only while in sight.
                if (self.popup.is_some() && self.page == Page::Main) || self.mode_widgets {
                    let due: Vec<u32> = self
                        .prefs
                        .scripts
                        .iter()
                        .filter(|c| {
                            let s = Section::Script(c.id);
                            (self.popup.is_some() && self.page == Page::Main && self.prefs.sections.contains(&s))
                                || (self.mode_widgets && self.prefs.is_pinned(s))
                        })
                        .filter(|c| self.scripts.get(&c.id).and_then(|s| s.at).is_none_or(|at| at.elapsed() >= c.every()))
                        .map(|c| c.id)
                        .collect();
                    for id in due {
                        tasks.push(self.run_script(id));
                    }
                }
                // The machine's load every two seconds, while it shows.
                // Its demo's before the popup opens: there from the first frame.
                let system_visible = (self.popup.is_some() && self.prefs.sections.contains(&Section::System))
                    || (self.mode_widgets && self.prefs.is_pinned(Section::System))
                    || demo::card() == Some(Section::System);
                if system_visible
                    && !self.sampling
                    && self.sample.is_none_or(|s| s.at.elapsed() >= Duration::from_millis(1900))
                {
                    self.sampling = true;
                    tasks.push(run(async { Message::System(system::sample().await) }));
                    // The busiest processes, every four seconds.
                    if self.processes_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(4)) {
                        self.processes_at = Some(Instant::now());
                        let memory = self.processes_by_memory;
                        tasks.push(run(async move { Message::Processes(memory, dev::processes(memory).await) }));
                        tasks.push(run(async { Message::Sensors(system::sensors().await) }));
                    }
                }
                // The panel's network speed every two seconds, the popup open
                // or not; while it's off, nothing is read.
                if !self.mode_widgets {
                    if !self.prefs.net_panel {
                        (self.traffic, self.speed, self.traffic_reading) = (None, (0.0, 0.0), false);
                    } else if !self.traffic_reading && self.traffic.is_none_or(|(at, _)| at.elapsed() >= Duration::from_millis(1900)) {
                        self.traffic_reading = true;
                        tasks.push(run(async { Message::Traffic(system::traffic().await) }));
                    }
                    tasks.push(self.scenes_by_time());
                }
                tasks.push(self.tick());
                return Task::batch(tasks);
            }
            // The blur's new shape from the frame just drawn, if it moved.
            Message::Frame => {
                if let Some(panes) = frost::take_moved(self.frost_epoch) {
                    return self.update(Message::Frost(self.frost_epoch, panes));
                }
            }
            Message::Changed(source) => return self.refresh(source),
            Message::AudioChanged => {
                // pactl reports in bursts (a slider drag sends dozens): read once.
                if self.audio_pending {
                    self.audio_dirty = true;
                } else {
                    self.audio_pending = true;
                    return run(async {
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        Message::Audio(audio::read().await)
                    });
                }
            }
            Message::FlagsChanged => {
                self.apply_clock();
                self.dnd = DND.get();
                self.dark = DARK.get();
                // cosmic-comp's: the keyboard layouts, the touchpad, autotile.
                self.layouts = keyboard::layouts();
                self.touchpad = desktop::touchpad();
                if self.workspaces.is_none() {
                    self.tiling = Some(desktop::autotile());
                }
            }
            Message::Network(net) => {
                if let Some(net) = net {
                    self.net = net;
                }
                // Wi-Fi was up and is gone, though not turned off: mark it a while.
                let up = self.net.access_points.iter().any(|a| a.active);
                if up {
                    self.wifi_lost = None;
                } else if self.wifi_was_up && self.net.wifi_enabled && self.prefs.wifi_badge != crate::config::WifiBadge::Off {
                    self.wifi_lost = Some(Instant::now());
                }
                self.wifi_was_up = up;
                let ssid = self.net.access_points.iter().find(|a| a.active).map(|a| a.ssid.as_str());
                let wifi_scenes = self.scene_watch.wifi(&self.prefs.scenes, ssid);
                let wifi_task = self.scenes_on(wifi_scenes);
                // The Wi-Fi page shows the address of the network in use:
                // fetched again once it changes, or while it has none yet.
                if self.page == Page::Wifi {
                    let stale = self.net.primary.as_ref().filter(|p| !p.wired).is_some_and(|p| {
                        self.details.as_ref().is_none_or(|d| d.name != p.name || d.ipv4.is_none())
                    });
                    if stale {
                        return Task::batch([self.settled(Source::Network), wifi_task, run(async { Message::Details(sys::details().await) })]);
                    }
                }
                // A hotspot made from its page: show its password once it's there.
                if self.page == Page::Hotspot && self.hotspot_password.is_none() {
                    if let Some(path) = self.net.hotspot.as_ref().map(|h| h.path.clone()) {
                        return Task::batch([
                            self.settled(Source::Network),
                            wifi_task,
                            run(async move { Message::HotspotPassword(sys::wifi_password(path).await) }),
                        ]);
                    }
                }
                return Task::batch([self.settled(Source::Network), wifi_task]);
            }
            Message::Bluetooth(bt) => {
                // BlueZ talks often (signal strength while looking): the
                // headsets' profiles read again only when one connects or goes.
                let connected = |bt: &Bluetooth| bt.devices.iter().filter(|d| d.connected).map(|d| d.path.clone()).collect::<Vec<_>>();
                let was = connected(&self.bt);
                let read = bt.is_some();
                self.bt = bt.unwrap_or_default();
                let cards = if connected(&self.bt) == was { Task::none() } else { self.read_bt_cards() };
                // Turned off: BlueZ stopped looking by itself. On, with its page open: look.
                if !self.bt.powered {
                    self.bt_looking = false;
                }
                let looking = self.discover(self.bt_looking || (self.page == Page::Bluetooth && self.popup.is_some() && self.bt.powered));
                // Not read: nothing "connects" when the next read works.
                let bt_names: Vec<String> = self.bt.devices.iter().filter(|d| d.connected).map(|d| d.name.clone()).collect();
                let bt_scenes = if read { self.scene_watch.bluetooth(&self.prefs.scenes, &bt_names) } else { Vec::new() };
                let bt_task = self.scenes_on(bt_scenes);
                let settled = Task::batch([self.settled(Source::Bluetooth), cards, bt_task]);
                return match looking {
                    Some(looking) => Task::batch([looking, settled]),
                    None => settled,
                };
            }
            Message::Battery(battery, peripherals) => {
                let was = self.battery.as_ref().map(|b| b.charging);
                if self.prefs.animate && was == Some(false) && battery.as_ref().is_some_and(|b| b.charging) {
                    self.plugged = Some(Instant::now());
                }
                self.battery = battery;
                self.peripherals = peripherals;
                let at = self.charged_at();
                if let Some(b) = self.battery.as_ref().filter(|_| self.prefs.charge_alert) {
                    if self.charge_alert.check(b.percent, b.charging, at) {
                        let told = fire(desktop::notify(T.charged_unplug.to_string(), format!("{at}%")));
                        return Task::batch([told, self.settled(Source::Battery)]);
                    }
                }
                return self.settled(Source::Battery);
            }
            Message::Profiles(profiles) => {
                self.profiles = profiles.unwrap_or_default();
                return self.settled(Source::Profiles);
            }
            Message::Brightness(level) => {
                if !self.adjusting() {
                    self.brightness = level;
                }
                return self.settled(Source::Brightness);
            }
            Message::Audio(audio) => {
                self.audio_pending = false;
                let (volume, mic_volume) = (self.audio.volume, self.audio.mic_volume);
                self.audio = audio;
                // A preview's: what plays is the user's; made-up apps instead.
                if private() {
                    let app = |index, app: &str, icon: &str, volume| audio::Stream { index, app: app.into(), icon: icon.into(), volume, muted: false };
                    self.audio.streams = vec![app(u32::MAX, "Firefox", "web-browser", 0.8), app(u32::MAX - 1, "Music", "audio-x-generic", 0.55)];
                }
                if self.adjusting() {
                    (self.audio.volume, self.audio.mic_volume) = (volume, mic_volume);
                }
                if std::mem::take(&mut self.audio_dirty) {
                    return self.update(Message::AudioChanged);
                }
                // The output a scene asked for, now that it may be there.
                let output = match self.output_wanted.clone() {
                    Some((part, since)) if since.elapsed() < Duration::from_secs(15) => self.want_output(part),
                    _ => {
                        self.output_wanted = None;
                        Task::none()
                    }
                };
                // A headset's profile changed elsewhere, or it came or went.
                return Task::batch([output, self.read_bt_cards()]);
            }
            // A preview's: only a made-up one (of no player), never what plays.
            Message::Media(media) if private() => {
                // Where it is counts from now, not from when the demo was written.
                if let Some(mut made_up) = media.filter(|m| m.bus.is_empty()) {
                    made_up.read_at = Instant::now();
                    self.media = Some(made_up);
                }
                return self.settled(Source::Media);
            }
            Message::Media(media) => {
                self.media = media;
                return self.settled(Source::Media);
            }
            Message::Events(first, events) => {
                // Today's line keeps today's events, whatever month is shown.
                let today = self.now.date();
                // A preview keeps the days' marks, not what's on them.
                let mut events: Option<HashMap<civil::Date, Vec<Event>>> =
                    if private() { events.map(|days| days.into_keys().map(|d| (d, Vec::new())).collect()) } else { events };
                // A calendar's demo picks a day with something on, made up.
                if let (Some(days), Some(Section::Calendar)) = (events.as_mut(), demo::card()) {
                    let (day, on) = demo::day(today);
                    if day.first_of_month() == first {
                        days.insert(day, on);
                    }
                }
                if first == today.first_of_month() {
                    self.today = events.as_ref().map(|days| days.get(&today).cloned().unwrap_or_default());
                }
                if first == self.visible {
                    self.events = events;
                }
            }
            Message::ReadToday => {
                let day = self.now.date();
                return run(async move { Message::TodayEvents(day, calendar::day(day).await) });
            }
            Message::TodayEvents(day, events) => {
                if day == self.now.date() {
                    self.today = if private() { events.map(|_| Vec::new()) } else { events };
                }
            }
            Message::Agenda(from, days) => {
                // A preview keeps no events: the agenda says there are none.
                if from == self.now.date() {
                    self.agenda = if private() { days.map(|_| HashMap::new()) } else { days };
                }
            }
            Message::CalendarAgenda(on) => {
                self.pref(|p| p.calendar_agenda = on);
                return self.load_agenda();
            }
            Message::Countdown(to) => self.pref(|p| p.countdown = to),
            Message::ToggleCalendar => {
                self.toggled = Some(("calendar", Instant::now()));
                self.pref(|p| p.calendar_open = !p.calendar_open);
            }
            Message::CheckCamera if self.camera_checking => {}
            Message::CheckCamera => {
                self.camera_checking = true;
                return run(async { Message::Camera(audio::camera().await) });
            }
            Message::Camera(_) if private() => self.camera_checking = false,
            Message::Camera(apps) => {
                self.camera_checking = false;
                self.camera = apps;
                let on = self.scene_watch.camera(&self.prefs.scenes, !self.camera.is_empty());
                return self.scenes_on(on);
            }
            Message::TileClick(tile) => {
                self.tapped = Some((tile, Instant::now()));
                self.sound("audio-volume-change");
                return self.click(tile);
            }
            Message::Volume(level) => {
                if self.prefs.animate && flourish::reached_full(self.audio.volume, level) {
                    self.full = Some(Instant::now());
                }
                self.audio.volume = level;
                self.adjusting = Some(Instant::now());
                return self.write(Slider::Volume, Some(level));
            }
            Message::MicVolume(level) => {
                self.audio.mic_volume = level;
                self.adjusting = Some(Instant::now());
                return self.write(Slider::Mic, Some(level));
            }
            Message::Picking(inputs) => {
                self.toggled = Some((if inputs { "inputs" } else { "outputs" }, Instant::now()));
                self.picking = if self.picking == Some(inputs) { None } else { Some(inputs) };
            }
            Message::SetBrightness(level) => {
                self.brightness = Some(level);
                self.adjusting = Some(Instant::now());
                return self.write(Slider::Brightness, Some(level));
            }
            Message::Written(slider) => return self.write(slider, None),
            Message::Released => self.adjusting = None,
            Message::Mute => return fire(audio::toggle_mute(false)),
            Message::IslandOutputs => {
                self.toggled = Some(("island-outputs", Instant::now()));
                self.island_outputs = !self.island_outputs;
            }
            Message::Output(name) => {
                // Picked under what plays: that list folds again.
                if std::mem::take(&mut self.island_outputs) {
                    self.toggled = Some(("island-outputs", Instant::now()));
                }
                return fire(audio::set_output(name));
            }
            Message::Join(ap) => {
                if let Some(device) = self.net.wifi_device.clone() {
                    return fire(async move { log("wifi", sys::join_wifi(device, ap).await) });
                }
            }
            Message::Connect(path) => return fire(async move { log("connect", sys::connect(path).await) }),
            Message::Disconnect(path) => return fire(async move { log("disconnect", sys::disconnect(path).await) }),
            Message::SetWifi(on) => return fire(async move { log("wifi", sys::set_wifi(on).await) }),
            Message::SetHotspot(on) => {
                let hotspot = self.net.hotspot.clone();
                if !on {
                    if let Some(active) = hotspot.and_then(|h| h.active) {
                        return self.update(Message::Disconnect(active));
                    }
                } else if let Some(device) = self.net.wifi_device.clone() {
                    let saved = hotspot.map(|h| h.path);
                    return fire(async move { log("hotspot", sys::start_hotspot(device, saved).await) });
                }
            }
            Message::HotspotPassword(password) => {
                // Its code made once, not at every redraw.
                let ssid = self.net.hotspot.as_ref().map(|h| h.ssid.clone()).unwrap_or_default();
                self.hotspot_qr = password.as_deref().and_then(|p| icons::qr(&sys::wifi_qr_text(&ssid, Some(p))));
                self.hotspot_password = password;
            }
            Message::Input(name) => return fire(audio::set_input(name)),
            Message::CheckWeather => {
                self.weather_read = Some(Instant::now());
                self.weather_asked += 1;
                let asked = self.weather_asked;
                let (place, language, fahrenheit) = (self.prefs.weather_place.clone(), i18n::language(), self.units());
                let air = self.air_wanted();
                return run(async move { Message::Weather(asked, weather::read(place, language, fahrenheit, air).await) });
            }
            Message::Weather(asked, weather) => {
                // Only the latest answer (an older one may be another place's);
                // a failed read keeps what was shown.
                // Failed (offline at login): read again at the next opening.
                if asked == self.weather_asked && weather.is_none() {
                    self.weather_read = None;
                }
                if asked == self.weather_asked && (weather.is_some() || self.weather.is_none()) {
                    if self.weather.is_none() {
                        self.weather_shown = Instant::now();
                    }
                    self.weather = weather;
                    // Not in a preview: its place isn't where the user is.
                    if let Some(w) = self.weather.as_ref().filter(|_| !private()) {
                        // Do not disturb is the notification server's, as for the timers.
                        let mut alerts = Vec::new();
                        if self.prefs.weather_alerts {
                            alerts.extend(weather_alerts::new(w, &mut self.weather_alerted).iter().map(|a| a.text()));
                        }
                        if let Some(air) = w.air.as_ref().filter(|_| self.prefs.pollen_alerts) {
                            alerts.extend(crate::air::alerts(air, self.prefs.pollen_alert_level, &mut self.pollen_alerted));
                        }
                        // A click on one shows the forecast.
                        let notes =
                            alerts.into_iter().map(|(s, b)| notify_with(s, b, vec![("default", String::new())], Followup::Weather));
                        return Task::batch(notes);
                    }
                }
            }
            Message::WeatherPlace(index) => {
                if self.weather_at(self.weather_index).is_some() {
                    self.weather_before = self.weather_index;
                }
                self.weather_index = index;
                self.weather_shown = Instant::now();
                let Some(place) = index.checked_sub(1).and_then(|i| self.prefs.weather_places.get(i)).cloned() else {
                    return Task::none();
                };
                // Read when first shown, then at most each half hour.
                let key = weather::key(&place);
                if self.weather_reading.contains(&key)
                    || self.weather_others.get(&key).is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(30 * 60))
                {
                    return Task::none();
                }
                self.weather_reading.insert(key);
                let (language, fahrenheit, air) = (i18n::language(), self.units(), self.air_wanted());
                return run(async move { Message::OtherWeather(key, weather::read(Some(place), language, fahrenheit, air).await) });
            }
            Message::OtherWeather(key, weather) => {
                self.weather_reading.remove(&key);
                // Not one asked for in the units as they were a moment ago.
                let (fahrenheit, ms) = self.units();
                if let Some(w) = weather.filter(|w| (w.fahrenheit, w.ms) == (fahrenheit, ms && !fahrenheit)) {
                    self.weather_others.insert(key, (Instant::now(), w));
                }
            }
            // A place a turn of the wheel or a swipe, as the calendar's months.
            Message::WeatherWheel(delta) => {
                if self.weather_turned.is_some_and(|at| at.elapsed() < Duration::from_millis(250)) {
                    return Task::none();
                }
                // Down, or a swipe to the left: the next.
                let v = turn(delta);
                let count = self.prefs.weather_places.len() + 1;
                if v != 0.0 && count > 1 {
                    self.weather_turned = Some(Instant::now());
                    let index = if v < 0.0 { self.weather_index + 1 } else { self.weather_index + count - 1 } % count;
                    return self.update(Message::WeatherPlace(index));
                }
            }
            Message::ToggleWeather => {
                self.weather_shown = Instant::now();
                self.toggled = Some(("weather", Instant::now()));
                self.pref(|p| p.weather_open = !p.weather_open);
            }
            // A preview's: none live either, like the kept ones.
            Message::Notification(event) if private() && !matches!(&event, notifications::Event::New(n) if n.id == demo::MADE_UP) => {}
            Message::Notification(event) => {
                match event {
                    // Muted: left to COSMIC's popups.
                    notifications::Event::New(n) if self.prefs.muted_apps.contains(&n.app) => return Task::none(),
                    notifications::Event::New(mut n) => {
                        // Only a live one with the id is replaced: kept ones' ids are old.
                        self.notifications.retain(|old| old.restored || old.id != n.id);
                        self.snoozed.retain(|old| old.restored || old.id != n.id);
                        n.key = self.next_key();
                        self.notified = Some((n.key, Instant::now()));
                        self.notifications.insert(0, n);
                        self.notifications.truncate(50);
                    }
                    notifications::Event::Closed(id) => {
                        self.notifications.retain(|n| n.restored || n.id != id);
                        self.snoozed.retain(|n| n.restored || n.id != id);
                    }
                }
                self.keep_notifications();
            }
            Message::NotificationOpen(key) => return self.update(Message::NotificationAction(key, "default".into())),
            Message::NotificationAction(key, action) => {
                let Some(n) = self.notifications.iter().find(|n| n.key == key).cloned() else { return Task::none() };
                self.notifications.retain(|n| n.key != key);
                self.keep_notifications();
                let close = self.close();
                // A kept one is the daemon's no more: nothing is sent for it.
                if n.restored {
                    return close;
                }
                if !n.actions.iter().any(|(key, _)| *key == action) {
                    return Task::batch([close, fire(notifications::dismiss(vec![n.id]))]);
                }
                return Task::batch([close, fire(notifications::invoke(n.id, action))]);
            }
            Message::NotificationDismiss(key) => {
                let live: Vec<u32> = self.notifications.iter().filter(|n| n.key == key && !n.restored).map(|n| n.id).collect();
                self.notifications.retain(|n| n.key != key);
                self.keep_notifications();
                return fire(notifications::dismiss(live));
            }
            Message::NotificationsClear => return self.drop_notifications(None),
            Message::NotificationsDismissApp(app) => return self.drop_notifications(Some(&app)),
            Message::NotificationSnooze(key) => {
                if let Some(i) = self.notifications.iter().position(|n| n.key == key) {
                    let mut n = self.notifications.remove(i);
                    n.snoozed_until = Some(std::time::SystemTime::now() + notifications::SNOOZE);
                    self.snoozed.push(n);
                    self.keep_notifications();
                }
            }
            Message::NotificationMute(app) => {
                if !self.prefs.muted_apps.contains(&app) {
                    self.pref(|p| p.muted_apps.push(app.clone()));
                }
                self.snoozed.retain(|n| n.app != app);
                return self.drop_notifications(Some(&app));
            }
            Message::NotificationGroup(app) => {
                if !self.groups_open.remove(&app) {
                    self.groups_open.insert(app.clone());
                }
                self.toggled = Some(("notification-group", Instant::now()));
                self.group_toggled = Some(app);
            }
            Message::NotificationsLoaded(_) if private() => {}
            Message::NotificationsLoaded(snoozed) => {
                self.snoozed.extend(snoozed.into_iter().filter(|n| !self.prefs.muted_apps.contains(&n.app)));
            }
            Message::ToggleNotifications => {
                self.toggled = Some(("notifications", Instant::now()));
                self.pref(|p| p.notifications_open = !p.notifications_open);
            }
            Message::More => {
                self.toggled = Some(("more", Instant::now()));
                self.pref(|p| p.more_open = !p.more_open);
            }
            // Up for something new: read now, and back under "More".
            Message::Bell if self.unread() => {
                self.seen = self.keys;
                self.bell = false;
            }
            Message::Bell => self.bell = !self.bell,
            Message::System(sample) => {
                self.sampling = false;
                if let Some(sample) = sample {
                    if let Some(before) = &self.sample {
                        self.load = sample.since(before);
                        self.cpu_history.push_back(self.load.cpu);
                        if self.cpu_history.len() > 40 {
                            self.cpu_history.pop_front();
                        }
                        self.net_history.push_back(self.load.down + self.load.up);
                        if self.net_history.len() > 40 {
                            self.net_history.pop_front();
                        }
                    }
                    self.sample = Some(sample);
                }
            }
            Message::Traffic(read) => {
                self.traffic_reading = false;
                if let (Some(now), Some(before)) = (read, self.traffic) {
                    self.speed = system::speed(before, now);
                }
                // One that failed: the next is counted from the last good one.
                self.traffic = read.or(self.traffic);
            }
            Message::Sensors(sensors) => self.sensors = sensors,
            Message::Disks(disks) => self.disks = disks,
            Message::BatteryHealth(health) => self.battery_health = health,
            // A preview's: made up, and its own list all that changes.
            Message::Tasks(_) if private() => {
                let today = self.now.date();
                self.tasks.get_or_insert_with(|| tasks::preview(today));
            }
            Message::CompleteTask(uid) if private() => {
                if let Some(list) = self.tasks.as_mut() {
                    list.retain(|t| t.uid != uid);
                }
            }
            Message::AddTask if private() => {
                let summary = std::mem::take(&mut self.task_input);
                if let (Some(list), false) = (self.tasks.as_mut(), summary.trim().is_empty()) {
                    list.push(tasks::made_up(summary.trim(), None));
                }
            }
            Message::Tasks(mut tasks) => {
                // Ones being ticked off stay off, whatever a read in between says.
                if let Some(tasks) = tasks.as_mut() {
                    tasks.retain(|t| !self.completing.contains(&t.uid));
                }
                self.tasks = tasks;
            }
            Message::CompleteTask(uid) => {
                let Some(list) = self.tasks.as_mut() else { return Task::none() };
                let Some(i) = list.iter().position(|t| t.uid == uid) else { return Task::none() };
                let task = list.remove(i);
                self.completing.push(uid.clone());
                return run(async move {
                    tasks::complete(task).await;
                    Message::TaskDone(uid, tasks::open().await)
                });
            }
            Message::TaskInput(input) => self.task_input = input,
            Message::AddTask => {
                let summary = std::mem::take(&mut self.task_input);
                self.task_error = None;
                if !summary.trim().is_empty() {
                    return run(async move {
                        let added = tasks::add(summary.clone()).await.map_err(|e| e.to_string());
                        Message::TaskAdded(summary, added, tasks::open().await)
                    });
                }
            }
            Message::EventInput(input) => self.event_input = input,
            Message::AddEvent => {
                let input = std::mem::take(&mut self.event_input);
                // The agenda's day is today.
                let day = if self.prefs.calendar_agenda { self.now.date() } else { self.selected };
                self.event_error = None;
                if !input.trim().is_empty() {
                    return run(async move {
                        let added = calendar::add_event(day, input.clone()).await.map_err(|e| e.to_string());
                        Message::EventAdded(input, added)
                    });
                }
            }
            Message::EventAdded(input, added) => {
                if let Err(err) = added {
                    // What was typed comes back, to try again.
                    if self.event_input.is_empty() {
                        self.event_input = input;
                    }
                    self.event_error = Some(err);
                    return Task::none();
                }
                // Read the month again now, not when it's due.
                self.events_read = None;
                self.agenda_read = None;
                return self.load_events();
            }
            Message::TaskAdded(summary, added, tasks) => {
                if let Err(err) = added {
                    if self.task_input.is_empty() {
                        self.task_input = summary;
                    }
                    self.task_error = Some(err);
                }
                return self.update(Message::Tasks(tasks));
            }
            Message::TaskDone(uid, tasks) => {
                self.completing.retain(|u| *u != uid);
                return self.update(Message::Tasks(tasks));
            }
            Message::Extras(dns, charge, light, gamemode) => {
                self.dns = dns;
                let at = self.charged_at();
                self.charge_limit = charge;
                // Another limit: whether it's reached is asked anew.
                if self.charged_at() != at {
                    self.charge_alert = sys::ChargeAlert::default();
                }
                if !self.adjusting() {
                    self.keyboard_light = light;
                }
                self.gamemode = gamemode;
            }
            Message::SetDns(choice) => {
                self.dns = Some(choice);
                return run(async move {
                    log("dns", sys::set_dns(choice).await);
                    extras().await
                });
            }
            Message::SetChargeLimit(on) => {
                if let Some((path, _, end)) = self.charge_limit.clone() {
                    self.charge_limit = Some((path.clone(), on, end));
                    self.charge_alert = sys::ChargeAlert::default();
                    return fire(async move { log("charge limit", sys::set_charge_limit(path, on).await) });
                }
            }
            Message::KeyboardLight(level) => {
                if let Some(light) = self.keyboard_light.as_mut() {
                    light.1 = (level * light.2 as f32).round() as u32;
                    self.adjusting = Some(Instant::now());
                    return self.write(Slider::KeyboardLight, Some(level));
                }
            }
            Message::GameModeHeld(held) => {
                self.gamemode_held = held;
                return run(extras());
            }
            Message::Recorder(found) => self.recorder = found,
            Message::Recorded(since, result) => {
                // A newer recording's state stays.
                if self.recording.as_ref().is_some_and(|(s, _)| *s == since) {
                    self.recording = None;
                }
                match result {
                    Ok(path) => {
                        let name = std::path::Path::new(&path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned());
                        // A click on it plays it.
                        let actions = vec![("default", String::new()), ("folder", T.open_folder.to_string())];
                        return notify_with(T.recording_saved.to_string(), name, actions, Followup::Recording(path));
                    }
                    Err(err) => self.record_error = Some((err, Instant::now())),
                }
            }
            Message::Noted(Some(id), followup) => {
                // A day on, it's long gone, its close maybe missed (the server restarted).
                self.noted.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(86_400));
                self.noted.insert(id, (followup, Instant::now()));
            }
            Message::Noted(None, _) => {}
            Message::NoteAnswer(desktop::Answer::Closed(id)) => _ = self.noted.remove(&id),
            Message::NoteAnswer(desktop::Answer::Invoked(id, key)) => {
                if let Some(message) = self.noted.get(&id).and_then(|(f, _)| follow(f, &key, self.popup.is_some())) {
                    return self.update(message);
                }
            }
            Message::Picked(Ok(Some(hex))) => {
                return Task::batch([
                    cosmic::iced::clipboard::write(hex.clone()),
                    fire(desktop::notify(T.color_copied.to_string(), hex)),
                ]);
            }
            Message::Picked(Ok(None)) => {}
            // The popup's closed: told in a notification.
            Message::Picked(Err(err)) => return fire(desktop::notify(T.color_picker.to_string(), err)),
            Message::RunCustom(id) => {
                if let Some(c) = self.prefs.custom.iter().find(|c| c.id == id) {
                    crate::host::spawn("sh", &["-c", c.command.as_str()]);
                    // Its state, soon after.
                    self.custom_asked = None;
                }
                return self.close();
            }
            Message::CustomOn(on) => {
                self.custom_polling = false;
                self.custom_on = on;
            }
            // Dropped when the card changed meanwhile: from its old command.
            Message::Script(id, out) => {
                if let Some(state) = self.scripts.get_mut(&id) {
                    state.busy = false;
                    state.out = Some(out);
                }
            }
            Message::ScriptRun(id) => {
                if self.popup.is_some() {
                    return self.run_script(id);
                }
            }
            Message::ScriptCommand(id, command) => {
                crate::host::spawn("sh", &["-c", command.as_str()]);
                return run(async move {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    Message::ScriptRun(id)
                });
            }
            Message::TimerInput(input) => {
                // Minutes and a name: "10 pasta".
                self.timer_input = input.chars().take(40).collect();
            }
            Message::StartTimer(length, name) => {
                self.timer_input.clear();
                self.clear_search();
                self.timers.push((Instant::now() + length, length, name));
            }
            Message::QuickAlarm(time, name) => {
                self.clear_search();
                let id = self.alarms.iter().map(|a| a.id + 1).max().unwrap_or(0);
                let at = crate::alarms::next(time, &ZonedDateTime::now()).as_second();
                self.alarms.push(crate::alarms::Alarm { id, hour: time.hour(), minute: time.minute(), name, daily: false, weekdays: false, at });
                self.alarms.sort_by_key(|a| a.at);
                crate::config::save_alarms(&self.alarms);
            }
            Message::StopTimer(ends) => self.timers.retain(|(e, _, _)| *e != ends),
            Message::AlarmInput(input) => self.alarm_input = input.chars().take(40).collect(),
            Message::AddAlarm => {
                if let Some((time, name)) = crate::alarms::alarm(&self.alarm_input) {
                    self.alarm_input.clear();
                    let id = self.alarms.iter().map(|a| a.id + 1).max().unwrap_or(0);
                    let at = crate::alarms::next(time, &ZonedDateTime::now()).as_second();
                    self.alarms.push(crate::alarms::Alarm { id, hour: time.hour(), minute: time.minute(), name, daily: false, weekdays: false, at });
                    self.alarms.sort_by_key(|a| a.at);
                    crate::config::save_alarms(&self.alarms);
                }
            }
            Message::RemoveAlarm(id) => {
                self.alarms.retain(|a| a.id != id);
                crate::config::save_alarms(&self.alarms);
            }
            Message::AlarmRepeat(id) => {
                if let Some(a) = self.alarms.iter_mut().find(|a| a.id == id) {
                    (a.daily, a.weekdays) = match (a.daily, a.weekdays) {
                        (false, false) => (true, false),
                        (true, false) => (false, true),
                        _ => (false, false),
                    };
                    a.at = crate::alarms::next_for(a.time(), a.weekdays, &ZonedDateTime::now()).as_second();
                    self.alarms.sort_by_key(|a| a.at);
                    crate::config::save_alarms(&self.alarms);
                }
            }
            Message::SnoozeAlarm(name) => {
                if let Ok(target) = ZonedDateTime::now().checked_add(jiff::Span::new().minutes(5)) {
                    let id = self.alarms.iter().map(|a| a.id + 1).max().unwrap_or(0);
                    self.alarms.push(crate::alarms::Alarm {
                        id,
                        hour: target.hour(),
                        minute: target.minute(),
                        name,
                        daily: false,
                        weekdays: false,
                        at: target.timestamp().as_second(),
                    });
                    self.alarms.sort_by_key(|a| a.at);
                    crate::config::save_alarms(&self.alarms);
                }
            }
            Message::BtCards(cards) => self.bt_cards = cards,
            Message::BtProfile(card, profile) => {
                // Shown switched at once; the card's change reads it back.
                if let Some(c) = self.bt_cards.iter_mut().find(|c| c.name == card) {
                    c.calling = profile == c.calls;
                }
                return run(async move {
                    audio::set_card_profile(card, profile).await;
                    Message::BtCards(audio::bt_cards().await)
                });
            }
            Message::OpenUrl(url) => {
                crate::host::open_url(&url);
                return self.close();
            }
            Message::WhatsNew(open) => {
                self.updated = None;
                self.pref(|p| p.seen_version = VERSION.to_string());
                if open {
                    return self.update(Message::OpenUrl(format!("{RELEASES}{VERSION}")));
                }
            }
            Message::PomodoroToggle => {
                let now = Instant::now();
                if self.pomodoro.running() { self.pomodoro.pause(now) } else { self.pomodoro.start(now) }
                self.focus_dnd();
            }
            Message::PomodoroSkip => {
                let now = Instant::now();
                let focused = self.pomodoro.focused(now);
                self.pomodoro.skip(now);
                self.log_focus(focused);
                self.focus_dnd();
            }
            Message::PomodoroReset => {
                let focused = self.pomodoro.focused(Instant::now());
                self.pomodoro.reset();
                self.log_focus(focused);
                self.focus_dnd();
            }
            Message::FocusDnd(on) => {
                self.pref(|p| p.focus_dnd = on);
                self.focus_dnd();
            }
            Message::PomodoroPanel(on) => self.pref(|p| p.pomodoro_panel = on),
            Message::PomodoroPreset(focus, short_break, long_break) => {
                self.pref(|p| {
                    p.pomodoro_focus = focus;
                    p.pomodoro_break = short_break;
                    p.pomodoro_long_break = long_break;
                });
                self.pomodoro.configure(
                    self.prefs.pomodoro_focus,
                    self.prefs.pomodoro_break,
                    self.prefs.pomodoro_long_break,
                );
            }
            Message::ChargeAlert(on) => {
                self.pref(|p| p.charge_alert = on);
                self.charge_alert = sys::ChargeAlert::default();
            }
            // A drag only moves the slider; the level is set once, on release.
            Message::StreamVolume(index, level) => {
                self.stream_drag = Some((index, level));
                return self.settle();
            }
            Message::DragSettled(moved) if moved == self.drag_moved => {
                return Task::batch([self.update(Message::Seek), self.update(Message::StreamRelease)]);
            }
            Message::DragSettled(_) => {}
            Message::StreamRelease => {
                if let Some((index, level)) = self.stream_drag {
                    if let Some(stream) = self.audio.streams.iter_mut().find(|s| s.index == index) {
                        stream.volume = level;
                    }
                    self.stream_drag = None;
                    return fire(audio::set_stream_volume(index, level));
                }
            }
            Message::StreamMute(index) => return fire(audio::toggle_stream_mute(index)),
            Message::ToggleMixer => {
                self.toggled = Some(("mixer", Instant::now()));
                self.pref(|p| p.mixer_open = !p.mixer_open);
            }
            Message::CheckUpdates => return run(async { Message::Updates(updates::count().await) }),
            Message::Updates(count) => self.updates = count,
            Message::SetBluetooth(on) => {
                if let Some(adapter) = self.bt.adapter.clone() {
                    return fire(async move { log("bluetooth", sys::set_bluetooth(adapter, on).await) });
                }
            }
            Message::BtPair(device) => {
                self.bt_error = None;
                self.bt_pairing = Some(device.clone());
                return run(async move { Message::BtPaired(sys::bt_pair(device).await.map_err(|e| e.to_string())) });
            }
            Message::BtPaired(result) => {
                self.bt_pairing = None;
                self.bt_error = result.err();
                return self.refresh(Source::Bluetooth);
            }
            Message::BtConnect(device, connect) => {
                // Off: on first, then the device.
                let adapter = self.bt.adapter.clone().filter(|_| connect && !self.bt.powered);
                return fire(async move {
                    if let Some(adapter) = adapter
                        && let Err(e) = sys::set_bluetooth(adapter, true).await
                    {
                        return log("bluetooth", Err::<(), _>(e));
                    }
                    log("bluetooth", sys::bt_connect(device, connect).await)
                });
            }
            Message::Profile(profile) => {
                self.profiles.active = profile.clone();
                return fire(async move { log("power profile", sys::set_profile(profile).await) });
            }
            Message::MediaPlayer(bus) => {
                self.chosen_player = Some(bus);
                return self.refresh(Source::Media);
            }
            // A player a turn, as the month's wheel: mouse_area tells each
            // event twice and a touchpad sends dozens.
            Message::MediaWheel(delta) => {
                if self.player_wheeled.is_some_and(|at| at.elapsed() < Duration::from_millis(250)) {
                    return Task::none();
                }
                let y = turn(delta);
                let Some(media) = &self.media else { return Task::none() };
                let count = media.players.len();
                if y == 0.0 || count < 2 {
                    return Task::none();
                }
                self.player_wheeled = Some(Instant::now());
                // From the one picked: the read showing it may not be in yet.
                let current = self.chosen_player.as_ref().filter(|c| media.players.contains(c)).unwrap_or(&media.bus);
                let at = media.players.iter().position(|b| b == current).unwrap_or(0);
                // Down (y below 0) is the next.
                let to = if y < 0.0 { (at + 1) % count } else { (at + count - 1) % count };
                return self.update(Message::MediaPlayer(media.players[to].clone()));
            }
            Message::MediaControl(method) => {
                if let Some(media) = &self.media {
                    return fire(media::control(media.bus.clone(), method));
                }
            }
            // Its events under the month; clicked again, the picked day's.
            Message::Week(start) => self.week_shown = (self.week_shown != Some(start)).then_some(start),
            Message::Day(date) => {
                self.selected = date;
                self.week_shown = None;
                // A day of the month before or after: that month.
                if date.first_of_month() != self.visible {
                    self.visible = date.first_of_month();
                    return self.load_events();
                }
            }
            Message::Today => return self.update(Message::Day(self.now.date())),
            Message::PrevMonth | Message::NextMonth => {
                self.month_turned = Some((matches!(message, Message::NextMonth), Instant::now()));
                let step = jiff::Span::new().months(if matches!(message, Message::PrevMonth) { -1 } else { 1 });
                self.visible = self.visible.saturating_add(step);
                self.week_shown = None;
                return self.load_events();
            }
            Message::Secret(agent::Event::Cancel(path)) => {
                if self.password.as_ref().is_some_and(|(r, _)| r.path == path) {
                    if let Some((request, _)) = self.password.take() {
                        request.answer(None);
                    }
                    if self.page == Page::Password {
                        self.page = Page::Main;
                    }
                }
            }
            Message::Secret(agent::Event::Ask(request)) => {
                if let Some((old, _)) = self.password.take() {
                    old.answer(None);
                }
                self.password = Some((request, String::new()));
                self.page = Page::Password;
                if self.popup.is_none() {
                    return self.open();
                }
            }
            Message::PasswordInput(value) => {
                if let Some((_, text)) = &mut self.password {
                    *text = value;
                }
            }
            Message::Remember(on) => self.remember = on,
            Message::PasswordSubmit | Message::PasswordCancel => {
                if let Some((request, value)) = self.password.take() {
                    let answer = matches!(message, Message::PasswordSubmit).then_some((value, self.remember));
                    request.answer(answer);
                }
                self.page = Page::Main;
            }
            Message::A11y(desktop::A11y::Ready(tx)) => self.a11y = Some(tx),
            Message::A11y(desktop::A11y::Event(event)) => match event {
                desktop::AccessibilityEvent::Magnifier(on) => self.magnifier = Some(on),
                desktop::AccessibilityEvent::ScreenFilter { inverted, filter } => {
                    self.screen_filter = Some((inverted, filter));
                }
                desktop::AccessibilityEvent::Closed => {
                    self.a11y = None;
                    self.magnifier = None;
                    self.screen_filter = None;
                }
                // Only changes are sent: until one, both are off.
                desktop::AccessibilityEvent::Bound(_) => {
                    self.magnifier.get_or_insert(false);
                    self.screen_filter.get_or_insert((false, None));
                }
            },
            Message::Reader(response) => match response {
                desktop::ReaderResponse::Init(on, tx) => {
                    self.screen_reader = Some(on);
                    self.reader = Some(tx);
                }
                desktop::ReaderResponse::ScreenReader(on) => self.screen_reader = Some(on),
                desktop::ReaderResponse::IsEnabled(_) => {}
                desktop::ReaderResponse::Error(err) => tracing::debug!("screen reader: {err}"),
            },
            // The windows come after it, and are pictured as they do.
            Message::Workspaces(workspaces::Event::Ready(tx)) => self.workspaces = Some(tx),
            Message::Workspaces(workspaces::Event::Tiling(on)) => self.tiling = Some(on),
            Message::Workspaces(workspaces::Event::Spaces(spaces)) => self.spaces = spaces,
            Message::Windowing(change) => self.windowing_changed(change),
            Message::Workspaces(workspaces::Event::Layout(i)) => self.layout = i,
            // A preview shows none of the user's windows.
            Message::Workspaces(workspaces::Event::Windows(_) | workspaces::Event::WindowThumb(_)) if private() => {}
            Message::Workspaces(workspaces::Event::Windows(windows)) => {
                let live_ids: std::collections::HashSet<&str> = windows.iter().map(|w| w.id.as_str()).collect();
                self.window_thumbs.retain(|k, _| live_ids.contains(k.as_str()));
                self.open_windows = windows;
                self.capture_windows(true);
            }
            Message::Workspaces(workspaces::Event::WindowThumb(thumb)) => {
                let handle = iced::widget::image::Handle::from_rgba(thumb.width, thumb.height, thumb.rgba);
                self.window_thumbs.insert(thumb.id, handle);
            }
            Message::KeyboardLayout(i) => {
                if let Some(tx) = &self.workspaces {
                    _ = tx.send(workspaces::Command::Layout(i as u32));
                }
            }
            Message::Inhibited(cookie) => {
                self.inhibiting = false;
                // Turned off while it was being asked for: let go at once.
                if std::mem::take(&mut self.awake_cancelled) {
                    if let Some(cookie) = cookie {
                        return fire(desktop::allow_idle(cookie));
                    }
                    return Task::none();
                }
                self.inhibit = cookie;
            }
            // Some(minutes, 0: until turned off); None: off.
            Message::KeepAwake(minutes) => {
                self.awake_until =
                    minutes.filter(|m| *m > 0).map(|m| (self.now.saturating_add(jiff::Span::new().minutes(m as i64)), m));
                self.awake_cancelled = minutes.is_none() && self.inhibiting;
                return match (minutes, self.inhibit) {
                    (None, Some(cookie)) => {
                        self.inhibit = None;
                        fire(desktop::allow_idle(cookie))
                    }
                    (Some(_), None) if !self.inhibiting => {
                        self.inhibiting = true;
                        run(async { Message::Inhibited(desktop::inhibit_idle(T.keep_awake).await) })
                    }
                    _ => Task::none(),
                };
            }
            Message::Spawn(program, args) => {
                crate::host::spawn(program, args);
                return self.close();
            }
            Message::HeaderMenu(menu) => {
                let close = self.close_menu();
                return match menu {
                    Some(which) => close.chain(self.open_menu(which)),
                    None => close,
                };
            }
            Message::MenuFrost(id, size) => {
                if self.header_menu.is_none_or(|(_, menu)| menu != id) {
                    return Task::none();
                }
                let theme = cosmic::theme::active();
                let bounds = iced::Rectangle::new(iced::Point::ORIGIN, size);
                let pane = frost::Pane { bounds, clip: bounds };
                let region = theme.transparent.then(|| frost::region(&[pane], theme.cosmic().corner_radii.radius_m[0]));
                return cosmic::iced::runtime::task::effect(cosmic::iced::runtime::Action::PlatformSpecific(
                    cosmic::iced::runtime::platform_specific::Action::Wayland(
                        cosmic::iced::runtime::platform_specific::wayland::Action::BlurSurface(id, region),
                    ),
                ));
            }
            Message::OpenDesktopGrid => {
                widgets::ensure_running(true);
                return self.close();
            }
            Message::WidgetIpc(cmd) => match cmd {
                widgets::Command::ToggleEdit => {
                    if self.grid_overlay.is_some() {
                        return self.close_grid_overlay();
                    } else {
                        return self.open_grid_overlay();
                    }
                }
                widgets::Command::Sync => {
                    return self.update(Message::PrefsChanged);
                }
                widgets::Command::PopupOpen(open) => {
                    self.applet_popup_open = open;
                    return self.reconcile_widgets();
                }
            },
            Message::GridClose => return self.close_grid_overlay(),
            Message::StackSelect { stack, card } => {
                self.selected_stack = stack;
                self.selected_card = card;
            }
            Message::StackPin(section) => {
                let target_output = self.editor_output.clone().or_else(|| self.primary_output_name());
                let (screen, insets) = self.geometry_or_screen(target_output.as_deref());
                let primary = self.primary_output_name();
                self.pref(|p| p.pin_card_on(section, target_output.clone(), primary.as_deref(), screen, insets));
                self.selected_stack = self
                    .prefs
                    .desktop_stacks
                    .iter()
                    .find(|s| s.output.as_deref().or(primary.as_deref()) == target_output.as_deref() && s.cards.contains(&section))
                    .map(|s| s.id);
                self.selected_card = Some(section);
                let mut tasks = self.read_shown();
                tasks.push(self.reconcile_widgets());
                return Task::batch(tasks);
            }
            Message::StackUnpin(stack_id, section) => {
                let ed_out = self.editor_output.clone();
                self.pref(|p| match stack_id {
                    Some(id) => p.unpin_card_from_stack(id, section),
                    None => p.unpin_card_on(section, ed_out.as_deref()),
                });
                if self.selected_card == Some(section)
                    && self
                        .selected_stack
                        .and_then(|sid| self.prefs.desktop_stacks.iter().find(|s| s.id == sid))
                        .is_none_or(|s| !s.cards.contains(&section))
                {
                    self.selected_card = None;
                }
                if self.selected_stack.is_some_and(|id| !self.prefs.desktop_stacks.iter().any(|s| s.id == id)) {
                    self.selected_stack = self
                        .prefs
                        .desktop_stacks
                        .iter()
                        .find(|s| self.stack_visible_in_editor(s))
                        .map(|s| s.id);
                }
                return self.reconcile_widgets();
            }
            Message::StackMove { id, x, y, screen } => {
                let stack_output = self.prefs.desktop_stacks.iter().find(|s| s.id == id).and_then(|s| s.output.clone());
                let (scr, insets) = self.stack_geometry(stack_output.as_deref(), screen);
                self.selected_stack = Some(id);
                self.pref(|p| p.move_stack(id, x, y, scr, insets));
                return self.reconcile_widgets();
            }
            Message::StackResize { id, width, screen } => {
                let stack_output = self.prefs.desktop_stacks.iter().find(|s| s.id == id).and_then(|s| s.output.clone());
                let (scr, insets) = self.stack_geometry(stack_output.as_deref(), screen);
                self.selected_stack = Some(id);
                self.pref(|p| p.resize_stack(id, width, scr, insets));
                return self.reconcile_widgets();
            }
            Message::StackMoveCard {
                source_stack,
                section,
                target_stack,
                index,
                drop_pos,
                screen,
            } => {
                let out_ref = target_stack
                    .and_then(|tid| self.prefs.desktop_stacks.iter().find(|s| s.id == tid))
                    .or_else(|| self.prefs.desktop_stacks.iter().find(|s| s.id == source_stack))
                    .and_then(|s| s.output.clone());
                let (scr, insets) = self.stack_geometry(out_ref.as_deref(), screen);
                self.pref(|p| {
                    p.move_card_from(Some(source_stack), section, target_stack, index, drop_pos, scr, insets);
                });
                self.selected_stack = target_stack
                    .filter(|tid| self.prefs.desktop_stacks.iter().any(|s| s.id == *tid))
                    .or_else(|| {
                        self.prefs
                            .desktop_stacks
                            .iter()
                            .rfind(|s| s.cards.contains(&section))
                            .map(|s| s.id)
                    });
                self.selected_card = Some(section);
                return self.reconcile_widgets();
            }
            Message::StackSetLayer(id, layer) => {
                self.pref(|p| {
                    if let Some(s) = p.desktop_stacks.iter_mut().find(|s| s.id == id) {
                        s.layer = layer;
                    }
                });
                return self.reconcile_widgets();
            }
            Message::StackSetDefaultLayer(layer) => {
                self.pref(|p| p.desktop_layer = layer);
                return self.reconcile_widgets();
            }
            Message::StackToggleClickThrough(id) => {
                self.pref(|p| {
                    if let Some(s) = p.desktop_stacks.iter_mut().find(|s| s.id == id) {
                        s.click_through = !s.click_through;
                    }
                });
                return self.reconcile_widgets();
            }
            Message::StackTogglePopup(section) => {
                self.pref(|p| p.toggle_popup_also(section));
            }
            Message::StackTogglePanelInfo(section) => {
                self.pref(|p| p.toggle_desktop_panel_info(section));
            }
            Message::StackSetGap(delta) => {
                let geometry: Vec<_> = self
                    .prefs
                    .desktop_stacks
                    .iter()
                    .map(|s| {
                        let (scr, insets) = self.geometry_or_screen(s.output.as_deref());
                        (s.id, scr, insets)
                    })
                    .collect();
                self.pref(|p| p.set_gap(p.desktop_gap as i32 + delta as i32, &geometry));
                return self.reconcile_widgets();
            }
            Message::StackSnapEdge(id, right) => {
                let stack_output = self.prefs.desktop_stacks.iter().find(|s| s.id == id).and_then(|s| s.output.clone());
                let (scr, insets) = self.geometry_or_screen(stack_output.as_deref());
                self.pref(|p| {
                    let gap = p.desktop_gap as i32;
                    if let Some(s) = p.desktop_stacks.iter_mut().find(|s| s.id == id) {
                        let min_x = insets.left + gap;
                        let x = if right {
                            (scr.0 as i32 - insets.right - s.width as i32 - gap).max(min_x)
                        } else {
                            min_x
                        };
                        s.x = x;
                    }
                });
                return self.reconcile_widgets();
            }
            Message::StackSetOutput(id, output) => {
                let (scr, insets) = self.geometry_or_screen(output.as_deref());
                self.pref(|p| p.set_stack_output(id, output.clone(), scr, insets));
                return self.reconcile_widgets();
            }
            Message::EditorSelectOutput(output) => {
                self.editor_output = output;
                self.selected_stack = self
                    .prefs
                    .desktop_stacks
                    .iter()
                    .find(|s| self.stack_visible_in_editor(s))
                    .map(|s| s.id);
                self.selected_card = self
                    .selected_stack
                    .and_then(|id| self.prefs.desktop_stacks.iter().find(|s| s.id == id))
                    .and_then(|s| s.cards.first().copied());
                return self.switch_editor_output();
            }
            Message::GridToggleDrawer => {
                self.grid_drawer_open = !self.grid_drawer_open;
            }
            Message::DesktopBounds(w, h) => {
                if self.editor_output.is_none()
                    && w >= 320
                    && h >= 240
                    && (self.screen != (w, h) || !self.desktop_bounds_measured)
                {
                    self.screen = (w, h);
                    self.desktop_bounds_measured = true;
                    self.panel_insets = widgets::read_panel_insets(&self.core.applet.output_name);
                    return self.reconcile_widgets();
                }
            }
            Message::WindowResized(id, size) => {
                if self.grid_overlay == Some(id) && self.editor_output.is_none() {
                    let next = (size.width.round() as u32, size.height.round() as u32);
                    if next.0 >= 320 && next.1 >= 240 && (self.screen != next || !self.desktop_bounds_measured) {
                        self.screen = next;
                        self.desktop_bounds_measured = true;
                        self.panel_insets = widgets::read_panel_insets(&self.core.applet.output_name);
                        return self.reconcile_widgets();
                    }
                }
            }
            Message::None => {}
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Message> {
        let pinned_audio = !self.mode_widgets
            || self.prefs.is_pinned(Section::Audio)
            || self.prefs.is_pinned(Section::Controls)
            || self.prefs.is_pinned(Section::Island);
        let pinned_controls = !self.mode_widgets || self.prefs.is_pinned(Section::Controls);
        let pinned_notifications = !self.mode_widgets || self.prefs.is_pinned(Section::Notifications);
        let mut subs = vec![
            sys::changes().map(Message::Changed),
            if pinned_audio { audio::changes().map(|()| Message::AudioChanged) } else { Subscription::none() },
            crate::config::changes().map(|()| Message::FlagsChanged),
            // A preview's settings are its own, never read again.
            if preview().is_some() { Subscription::none() } else { crate::config::prefs_changes().map(|()| Message::PrefsChanged) },
            // A preview leaves passwords to the Orbit on the panel.
            if self.mode_widgets || preview().is_some() { Subscription::none() } else { agent::subscription().map(Message::Secret) },
            if self.mode_widgets || preview().is_some() { Subscription::none() } else { crate::shortcut::subscription().map(|()| Message::Shortcut) },
            if self.mode_widgets { widgets::subscription().map(Message::WidgetIpc) } else { Subscription::none() },
            if pinned_controls { desktop::a11y().map(Message::A11y) } else { Subscription::none() },
            if pinned_controls { desktop::screen_reader().map(Message::Reader) } else { Subscription::none() },
            workspaces::subscription().map(Message::Workspaces),
            iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick),
            if !self.mode_widgets && preview().is_none() && (self.prefs.sections.contains(&Section::Clipboard) || self.prefs.is_pinned(Section::Clipboard)) {
                crate::clipboard::subscription().map(Message::ClipboardRead)
            } else {
                Subscription::none()
            },
            if !self.mode_widgets
                && preview().is_none()
                && self.prefs.scenes.iter().any(|s| s.triggers.iter().any(|t| matches!(t, crate::config::Trigger::AppRunning(_))))
            {
                iced::time::every(Duration::from_secs(5)).map(|_| Message::AppPoll)
            } else {
                Subscription::none()
            },
            // Seconds on the panel: wake every 200 ms but only emit Message::Frame
            // when the wall-clock second actually rolls over (1 redraw/s instead of 4).
            if !self.mode_widgets && self.prefs.clock && self.prefs.clock_seconds {
                Subscription::run_with("clock-seconds", |_| {
                    use cosmic::iced::stream;
                    use futures::SinkExt;
                    stream::channel(2, async |mut out| {
                        let mut last = ZonedDateTime::now().second();
                        loop {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                            let cur = ZonedDateTime::now().second();
                            if cur != last {
                                last = cur;
                                if out.send(Message::Frame).await.is_err() {
                                    break;
                                }
                            }
                        }
                    })
                })
            } else {
                Subscription::none()
            },
            iced::event::listen_with(|event, status, window| {
                use iced::event::wayland::{Event as Wayland, OutputEvent};
                match event {
                    iced::Event::PlatformSpecific(iced::event::PlatformSpecific::Wayland(Wayland::Output(
                        OutputEvent::Created(Some(info)) | OutputEvent::InfoUpdate(info),
                        wl_output,
                    ))) => Some(Message::Screen(
                        info.name.clone().unwrap_or_default(),
                        info.logical_size.map(|(w, h)| (w as u32, h as u32)),
                        info.logical_position.unwrap_or(info.location),
                        wl_output,
                    )),
                    iced::Event::PlatformSpecific(iced::event::PlatformSpecific::Wayland(Wayland::Output(
                        OutputEvent::Removed,
                        wl_output,
                    ))) => Some(Message::OutputGone(wl_output)),
                    iced::Event::Window(window::Event::Resized(size)) => Some(Message::WindowResized(window, size)),
                    // Over the panel's button (taken here: mouse_area finds no cursor there).
                    iced::Event::Mouse(iced::mouse::Event::WheelScrolled { delta }) if status == iced::event::Status::Ignored => {
                        Some(Message::Wheel(window, delta))
                    }
                    // A middle click on the panel's button mutes.
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Middle))
                        if status == iced::event::Status::Ignored =>
                    {
                        Some(Message::Middle(window))
                    }
                    // Not when a text field took it (it lets go of the focus).
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                        ..
                    }) if status == iced::event::Status::Ignored => Some(Message::Escape),
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Tab),
                        modifiers,
                        ..
                    }) if status == iced::event::Status::Ignored && !modifiers.control() => Some(Message::Tab(modifiers.shift())),
                    // The search's keys, when no field or button took them.
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowDown),
                        ..
                    }) if status == iced::event::Status::Ignored => Some(Message::SearchMove(1)),
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowUp),
                        ..
                    }) if status == iced::event::Status::Ignored => Some(Message::SearchMove(-1)),
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Character(ref c),
                        modifiers,
                        ..
                    }) if status == iced::event::Status::Ignored && modifiers.control() && (c.eq_ignore_ascii_case("n") || c.eq_ignore_ascii_case("j")) => {
                        Some(Message::SearchMove(1))
                    }
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Character(ref c),
                        modifiers,
                        ..
                    }) if status == iced::event::Status::Ignored && modifiers.control() && (c.eq_ignore_ascii_case("p") || c.eq_ignore_ascii_case("k")) => {
                        Some(Message::SearchMove(-1))
                    }
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Backspace),
                        ..
                    }) if status == iced::event::Status::Ignored => Some(Message::SearchBack),
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter),
                        ..
                    }) if status == iced::event::Status::Ignored => Some(Message::SearchGo),
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { text: Some(text), modifiers, .. })
                        if status == iced::event::Status::Ignored
                            && !(modifiers.control() || modifiers.alt() || modifiers.logo())
                            && !text.chars().any(char::is_control) =>
                    {
                        Some(Message::SearchType(text.to_string()))
                    }
                    iced::Event::PlatformSpecific(iced::event::PlatformSpecific::Wayland(Wayland::Popup(
                        iced::event::wayland::PopupEvent::Focused,
                        _,
                        id,
                    ))) => Some(Message::PopupFocused(id)),
                    _ => None,
                }
            }),
        ];
        if pinned_notifications {
            subs.push(notifications::subscription().map(Message::Notification));
        }
        // Our notifications' buttons heard only while one of them is out.
        if !self.noted.is_empty() {
            subs.push(desktop::answers().map(Message::NoteAnswer));
        }
        // KDE Connect's news, only while its card is in sight.
        if ((self.popup.is_some() && self.prefs.sections.contains(&Section::Phone))
            || (self.mode_widgets && self.prefs.is_pinned(Section::Phone)))
            && !private()
        {
            subs.push(phone::changes().map(|()| Message::PhoneChanged));
        }
        if self.weather_wanted() {
            // Alerts want rain seen coming: a quarter's forecast, every quarter.
            let minutes = if self.prefs.weather_alerts { 15 } else { 30 };
            subs.push(iced::time::every(Duration::from_secs(minutes * 60)).map(|_| Message::CheckWeather));
        }
        // Today's events kept fresh for the next meeting, where there's a
        // calendar service (None: none found).
        if self.meeting_wanted() && self.today.is_some() {
            subs.push(iced::time::every(Duration::from_secs(300)).map(|_| Message::ReadToday));
        }
        // Updates: hourly; the system's updater refreshes the package lists.
        if !self.mode_widgets || self.prefs.is_pinned(Section::Status) {
            subs.push(iced::time::every(Duration::from_secs(3600)).map(|_| Message::CheckUpdates));
        }
        // ponytail: polls /proc for cameras every 3 s; inotify on /dev/video* if that costs.
        if !self.mode_widgets || self.prefs.is_pinned(Section::Island) {
            subs.push(iced::time::every(Duration::from_secs(3)).map(|_| Message::CheckCamera));
        }
        if let Some(every) = self.frame_rate() {
            subs.push(iced::time::every(every).map(|_| Message::Frame));
        }
        if !self.mode_widgets && (self.popup.is_some() || self.header_menu.is_some()) {
            subs.push(frost::subscription().map(|u| match u {
                frost::Update::Panes(epoch, panes) => Message::Frost(epoch, panes),
                frost::Update::Measured(id, size) => Message::MenuFrost(id, size),
            }));
        }
        Subscription::batch(subs)
    }

    fn view<'a>(&'a self) -> Element<'a, Message> {
        if self.mode_widgets {
            return text::body("").into();
        }
        let applet = &self.core.applet;
        let size = applet.suggested_size(true).0;
        let horizontal = applet.is_horizontal();
        // Native: COSMIC's interface density (compact 8, standard 12, spacious 16).
        let gap = self.prefs.spacing.gap(cosmic::theme::spacing().space_xs);
        // Every icon tells what it stands for, on hover (not while the popup's open).
        let tip = |element: Element<'static, Message>, text: String| -> Element<'static, Message> {
            applet.applet_tooltip(element, text, self.popup.is_some(), Message::Surface, None).into()
        };
        let icon = |name: &str, shade: Shade| status_icon(named(name), size, shade);
        // What comes and goes first (the most fleeting at the very start), then
        // what's always there, in a fixed order with the clock last: the steady
        // ones keep their place, and the button its end, as something appears.
        let mut icons: Vec<Element<'_, Message>> = Vec::new();
        let mut steady: Vec<Element<'_, Message>> = Vec::new();
        // The last of the steady ones: the meters, the weather and the clock.
        let mut readouts: Vec<Element<'_, Message>> = Vec::new();
        // The clock, when it's to stand in the middle.
        let mut middle: Option<Element<'_, Message>> = None;
        // Do not disturb: no bell either; they still wait in the center.
        if !self.notifications.is_empty() && !self.dnd && !self.prefs.hidden_on_panel(Section::Notifications) {
            let text = format!("{}: {}", T.notifications, self.notifications.len());
            // Ringing for a moment when one comes.
            let ring = match self.notified {
                Some((_, at)) if self.prefs.animate && at.elapsed() < Duration::from_millis(900) => {
                    let p = at.elapsed().as_secs_f32() / 0.9;
                    (p * std::f32::consts::PI * 6.0).sin() * 0.45 * (1.0 - p)
                }
                _ => 0.0,
            };
            let bell: Element<'static, Message> = icon::icon(named("notification-new-symbolic"))
                .size(size)
                .rotation(iced::Rotation::Floating(iced::Radians(ring)))
                .class(theme::Svg::Custom(std::rc::Rc::new(|theme| iced::widget::svg::Style {
                    color: Some(theme.cosmic().background(theme.transparent).on.into()),
                })))
                .into();
            icons.push(tip(bell, text));
        }
        if let Some((event, minutes)) = (self.prefs.meeting_panel && !self.prefs.hidden_on_panel(Section::Calendar))
            .then(|| self.next_meeting())
            .flatten()
        {
            let glyph = status_icon(named("x-office-calendar-symbolic"), size, Shade::Plain);
            // Upright panels: the icon only, as there's no room for words.
            let shown: Element<'static, Message> = if horizontal {
                let label = calendar::meeting_label(&event, minutes, T.now);
                widget::Row::new().spacing(4).align_y(Alignment::Center).push(glyph).push(applet.text(label)).into()
            } else {
                glyph
            };
            icons.push(tip(shown, format!("{} · {}", event.summary, meeting_details(&event))));
        }
        if !self.camera.is_empty() {
            icons.push(tip(icon("camera-web-symbolic", Shade::Plain), i18n::using("filming", &self.camera)));
        }
        if !self.audio.recording.is_empty() {
            icons.push(tip(icon("audio-input-microphone-symbolic", Shade::Plain), i18n::using("recording", &self.audio.recording)));
        }
        // Always shown while recording: what's being filmed is no secret.
        if let Some((since, _)) = &self.recording {
            let time = pomodoro::clock(since.elapsed());
            let shown = widget::Row::new()
                .spacing(4)
                .align_y(Alignment::Center)
                .push(icon("media-record-symbolic", Shade::Alert))
                .push(applet.text(time.clone()));
            icons.push(tip(shown.into(), format!("{} · {time}", T.screen_recording)));
        }
        if self.prefs.pomodoro_panel && !self.prefs.hidden_on_panel(Section::Controls) && self.pomodoro.started() {
            let left = pomodoro::clock(self.pomodoro.remaining(Instant::now()));
            icons.push(tip(applet.text(left.clone()).into(), format!("{} · {left}", self.phase_name())));
        }
        if self.vpn_on() {
            let names: Vec<&str> = self.net.vpns.iter().filter(|v| v.active.is_some()).map(|v| v.name.as_str()).collect();
            icons.push(tip(icon("network-vpn-symbolic", Shade::Plain), format!("VPN: {}", names.join(", "))));
        }
        let connected: Vec<String> = self
            .bt
            .devices
            .iter()
            .filter(|d| d.connected)
            .map(|d| d.battery.map_or(d.name.clone(), |b| format!("{} {b}%", d.name)))
            .collect();
        // Headphones with a battery: their charge, in place of the Bluetooth icon.
        let headphones = self.bt.devices.iter().filter(|d| d.connected && d.headphones).find_map(|d| d.battery);
        match headphones.filter(|_| self.prefs.bt_battery_panel && !self.prefs.hidden_on_panel(Section::Status)) {
            Some(b) => {
                let shown = widget::Row::new()
                    .spacing(4)
                    .align_y(Alignment::Center)
                    .push(icon("audio-headphones-symbolic", if b <= 15 { Shade::Alert } else { Shade::Plain }))
                    .push(applet.text(format!("{b}%")));
                icons.push(tip(shown.into(), connected.join(", ")));
            }
            None if !connected.is_empty() => icons.push(tip(icon("bluetooth-active-symbolic", Shade::Plain), connected.join(", "))),
            None => {}
        }
        let ap = self.net.access_points.iter().find(|a| a.active);
        steady.push(match &self.net.primary {
            Some(p) if p.wired => tip(icon("network-wired-symbolic", Shade::Plain), format!("{}: {}", T.wired, p.name)),
            Some(p) => {
                let strength = ap.map_or(0, |a| a.strength);
                tip(icon(wifi_icon(strength), Shade::Plain), format!("{} · {strength}%", ap.map_or(p.name.as_str(), |a| a.ssid.as_str())))
            }
            None if self.wifi_lost.is_some() => tip(icon("network-wireless-disconnected-symbolic", Shade::Alert), T.wifi_dropped.to_string()),
            None if self.net.wifi_enabled => tip(icon("network-wireless-disconnected-symbolic", Shade::Plain), T.not_connected.to_string()),
            None => tip(icon("network-disconnected-symbolic", Shade::Plain), T.not_connected.to_string()),
        });
        // The network's speed: each figure in a box as wide as the widest
        // it may be, so nothing beside it moves as it changes.
        if self.prefs.net_panel && !self.prefs.hidden_on_panel(Section::System) {
            let figure = |arrow: &str, speed: f64| -> Element<'static, Message> {
                let widest = applet.text(format!("{arrow}000M")).class(theme::Text::Color(Color::TRANSPARENT));
                let shown = applet.text(format!("{arrow}{}", system::short_rate(speed))).wrapping(iced::widget::text::Wrapping::None);
                iced::widget::stack![widest, shown].into()
            };
            let (down, up) = self.speed;
            let shown: Element<'static, Message> = if horizontal {
                widget::Row::new().spacing(4).push(figure("↓", down)).push(figure("↑", up)).into()
            } else {
                widget::Column::new().push(figure("↓", down)).push(figure("↑", up)).into()
            };
            steady.push(tip(shown, format!("↓ {} · ↑ {}", system::rate(down), system::rate(up))));
        }
        let output = self.audio.outputs.iter().find(|o| o.default).map_or("", |o| o.description.as_str());
        let speaker = if self.audio.muted {
            tip(icon("audio-volume-muted-symbolic", Shade::Plain), format!("{output} · {}", T.muted))
        } else {
            tip(icon("audio-volume-high-symbolic", Shade::Plain), format!("{output} · {:.0}%", self.audio.volume * 100.0))
        };
        steady.push(speaker);
        // The tiles' own icons: the ones on, or all with the off ones faint.
        // All of them stay where they are; only the ones on come and go, so
        // they end the first group.
        let held = if self.prefs.panel_icons == PanelIcons::All { &mut steady } else { &mut icons };
        if !self.prefs.hidden_on_panel(Section::Controls) {
            for tile in self.prefs.tiles.iter().filter(|t| !t.has_status_icon() && self.available(**t)) {
                // A recording has its own dot.
                if *tile == Tile::Record {
                    continue;
                }
                let view = self.tile(*tile);
                let shortcut = matches!(tile, Tile::Screenshot | Tile::Workspaces | Tile::ColorPicker | Tile::Ocr);
                let shade = match self.prefs.panel_icons {
                    PanelIcons::Active if view.on => Shade::Plain,
                    PanelIcons::All if !shortcut => if view.on { Shade::Plain } else { Shade::Faint },
                    _ => continue,
                };
                let text = if view.subtitle.is_empty() { view.title.clone() } else { format!("{} · {}", view.title, view.subtitle) };
                held.push(tip(status_icon(view.icon, size, shade), text));
            }
        }
        if let Some(b) = &self.battery {
            // Just plugged in: the fill sweeps up to where it is, a bolt flashing over it.
            let zap = self.plugged.and_then(|at| flourish::zap(at.elapsed()));
            let fill = zap.map_or(b.percent, |(sweep, _)| b.percent * f64::from(sweep));
            let handle = icons::battery(fill, b.charging, self.charge_limited());
            let low = self.prefs.low_battery_badge && !b.charging && b.percent <= 20.0;
            let left = b.left.map_or(String::new(), |d| format!(" ({})", hours_minutes(d)));
            let mut shown = status_icon(handle, size, if low { Shade::Alert } else { Shade::Plain });
            if let Some((_, flash)) = zap {
                let bolt = icon::icon(icons::bolt()).size(size).opacity(flash).class(theme::Svg::Custom(std::rc::Rc::new(|theme| {
                    iced::widget::svg::Style { color: Some(theme.cosmic().accent_color().into()) }
                })));
                shown = iced::widget::stack![shown, bolt].into();
            }
            // The time left (or until full) beside it, while UPower knows it.
            if let Some(d) = b.left.filter(|_| self.prefs.battery_time_panel && !self.prefs.hidden_on_panel(Section::Status)) {
                let time = applet.text(hours_minutes(d));
                shown = if horizontal {
                    widget::Row::new().spacing(4).align_y(Alignment::Center).push(shown).push(time).into()
                } else {
                    widget::Column::new().align_x(Alignment::Center).push(shown).push(time).into()
                };
            }
            steady.push(tip(shown, format!("{:.0}%{left}", b.percent)));
        }
        // Each assistant's meter (its session and week) and the session's
        // share; every window and when it starts over, on hover.
        let mut read: Vec<&usage::Provider> = self.usage_shown().collect();
        let fullest = self.prefs.usage_panel_fullest;
        if fullest {
            // Only the assistant nearest a limit.
            read = read.into_iter().max_by(|a, b| a.fullest().total_cmp(&b.fullest())).into_iter().collect();
        }
        if self.usage_wanted() && self.prefs.usage_panel && !self.prefs.hidden_on_panel(Section::Usage) && !read.is_empty() {
            let meters = read.iter().fold(widget::Row::new().spacing(gap), |row, p| {
                let severe = p.limits.iter().any(|l| l.severe);
                let (first, second) = p.pair();
                let meter = icons::meter(self.share(first), self.share(second));
                let shown = self.share(if fullest { p.fullest() } else { p.headline().map_or(0.0, |l| l.percent) });
                row.push(
                    widget::Row::new()
                        .spacing(4)
                        .align_y(Alignment::Center)
                        .push(status_icon(meter, size, if severe { Shade::Alert } else { Shade::Plain }))
                        .push(applet.text(format!("{shown:.0}%"))),
                )
            });
            readouts.push(tip(meters.into(), self.usage_summary()));
        }
        if let Some(w) = self.weather.as_ref().filter(|_| self.prefs.weather_panel && !self.prefs.hidden_on_panel(Section::Weather)) {
            let shown = widget::Row::new()
                .spacing(4)
                .align_y(Alignment::Center)
                .push(status_icon(named(w.condition.icon(w.day)), size, Shade::Plain))
                .push(applet.text(format!("{:.0}°", w.temperature)));
            readouts.push(tip(shown.into(), format!("{} · {} · {}", w.place, condition_name(w.condition), format!("{:.0}°", w.temperature))));
        }
        if self.prefs.clock {
            let date = self.now.date();
            let seconds = self.prefs.clock_seconds;
            // With seconds, the time as it is at this draw (a preview's stands still).
            let now = if seconds && preview().is_none() { jiff::ZonedDateTime::now() } else { self.now.clone() };
            let clock = if horizontal {
                // "Dec 2, 14:30": the date and the time written together, as
                // COSMIC's clock writes them; or the time alone.
                let time = match (self.prefs.clock_date, seconds) {
                    (true, _) => i18n::short_date_time(now.datetime(), seconds),
                    (false, true) => i18n::clock_seconds(now.time()),
                    (false, false) => i18n::clock(now.time()),
                };
                // "Thu Dec 2, 14:30": the day of the week before, if set.
                let time = if self.prefs.clock_weekday { format!("{} {time}", i18n::weekday_short(date)) } else { time };
                // "14:30 · 08:30 EST": the second time zone's after ours (no
                // seconds again: they're the same).
                let time = match self.zone.as_ref().filter(|_| !self.prefs.hidden_on_panel(Section::Clocks)) {
                    Some(zone) => {
                        let there = self.now.with_time_zone(zone.clone());
                        format!("{time} · {} {}", i18n::clock(there.time()), there.strftime("%Z"))
                    }
                    None => time,
                };
                // "Week 49  Dec 2, 14:30": the week before, if set.
                let week = self.prefs.clock_week.then(|| i18n::week(date));
                week.into_iter().chain([time]).collect::<Vec<_>>().join("  ")
            } else {
                let hour = if i18n::twelve_hours() { "%I" } else { "%H" };
                now.strftime(&format!("{hour}\n%M{}", if seconds { "\n%S" } else { "" })).to_string()
            };
            let clock = tip(applet.text(clock).into(), i18n::long_date(date));
            if self.prefs.clock_middle { middle = Some(clock) } else { readouts.push(clock) }
        }
        // Three groups, with a wider gap between when asked for: what's come
        // up, the system's state, and the readouts with the clock. Twice the
        // gap, but never less than 6 more, so it shows even at Small; an
        // empty group leaves no gap.
        let between = if self.prefs.group_icons { gap + gap.max(6) } else { gap };
        fn line(children: Vec<Element<'_, Message>>, spacing: u16, horizontal: bool) -> Element<'_, Message> {
            if horizontal {
                widget::row::with_children(children).spacing(spacing).align_y(Alignment::Center).into()
            } else {
                widget::column::with_children(children).spacing(spacing).align_x(Alignment::Center).into()
            }
        }
        let group = |groups: Vec<Vec<Element<'a, Message>>>| -> Element<'a, Message> {
            line(groups.into_iter().filter(|g| !g.is_empty()).map(|g| line(g, gap, horizontal)).collect(), between, horizontal)
        };
        let content = match middle {
            // What's come up and the system's state before it, the readouts after.
            Some(clock) => balance::balanced(group(vec![icons, steady]), clock, group(vec![readouts]), between.into(), horizontal).into(),
            None => group(vec![icons, steady, readouts]),
        };
        let (major, minor) = applet.suggested_padding(true);
        let button = button::custom(content)
            .padding(if horizontal { [minor, major] } else { [major, minor] })
            .class(theme::Button::AppletIcon)
            .on_press_down(Message::Toggle);
        // Measured for the popup, which opens under the whole button.
        applet.autosize_window(frost::anchor(button, PANEL_BUTTON)).into()
    }

    fn view_window(&self, id: window::Id) -> Element<'_, Message> {
        if self.grid_overlay == Some(id) {
            return self.grid_overlay_view();
        }
        if let Some(&stack_id) = self.widget_surfaces.get(&id) {
            return self.desktop_stack_view(stack_id);
        }
        if let Some((which, menu)) = self.header_menu.filter(|(_, menu)| *menu == id) {
            return self.menu_view(which, menu);
        }
        if self.popup != Some(id) && self.closing.is_none_or(|(closing, _)| closing != id) {
            return text::body("").into();
        }
        let layout = self.prefs.layout;
        let main = self.page == Page::Main;
        let width = if main { self.main_width() } else { WIDTH };
        let content = if main {
            // All the cards rising as one; in a side panel they come in with it.
            let rise = match (self.prefs.entrance, layout.side()) {
                // Its bounce no higher than the room above it (see `edge_room`).
                (Entrance::Whole, None) if self.prefs.animate => ((1.0 - self.entered(self.opened.elapsed().as_secs_f32())) * 24.0).max(-self.edge_room()),
                _ => 0.0,
            };
            if rise.abs() > 0.1 { shift(self.main_page(), rise).into() } else { self.main_page() }
        } else {
            // Sliding in from the side it's gone to.
            let slide = if self.prefs.animate { (1.0 - sky::ease(self.paged.elapsed().as_secs_f32(), 0.25)) * 36.0 } else { 0.0 };
            container(self.sub_page(slide)).clip(true).into()
        };
        // No scrollbar while the popup opens: it grows to its size meanwhile,
        // shorter than what it shows for a moment.
        let scroll = |content| {
            let scrollable = widget::scrollable(content);
            let scrollable = if self.opened.elapsed() < INTRO {
                scrollable.direction(iced::widget::scrollable::Direction::Vertical(iced::widget::scrollable::Scrollbar::hidden()))
            } else {
                scrollable
            };
            frost::scrolled(scrollable)
        };
        let body: Element<'_, Message> = if self.prefs.islands && self.page == Page::Main {
            swipe(scroll(content)).into()
        } else {
            // One surface, outside the scrolling, so a side panel runs the
            // screen's full height.
            let surface = panel(swipe(scroll(content)).into(), width);
            frost::pane(if layout.side().is_some() { surface.height(Length::Fill) } else { surface }).into()
        };
        // Full screen keeps libcosmic's blur of the whole popup.
        let body: Element<'_, Message> =
            if layout == Layout::Fullscreen { body } else { frost::collect(body, self.frost_epoch, self.frame_rate().is_some()).into() };
        let body: Element<'_, Message> = if preview().is_some() {
            // A demo's: as tall as a dropdown may be, less the frame.
            let tall = demo::card().filter(|_| layout == Layout::Dropdown).map(|_| self.screen.1 as f32 - self.panel_room() - self.far_panels - 8.0);
            preview_frame(body, tall)
        } else {
            body
        };
        let body = container(body).id(widget::Id::new(POPUP));
        match layout {
            Layout::Dropdown => {
                let tallest = self.screen.1 as f32 - self.panel_room() - self.far_panels;
                let mut body = container(body).width(Length::Fixed(width));
                // While a card folds, the popup holds its tallest and the card
                // folds inside it, the rest see-through; then it's sized once.
                // Sized to every frame instead, it's resized every frame: a
                // round trip to the compositor each (the popup jumps when the
                // two disagree) and, in software, the whole drawn afresh.
                if self.folding() {
                    body = body.height(Length::Fixed(tallest));
                    // Grown up from a bottom panel: the cards stay by it.
                    if self.core.applet.anchor == cosmic::applet::cosmic_panel_config::PanelAnchor::Bottom {
                        body = body.align_y(iced::alignment::Vertical::Bottom);
                    }
                }
                cosmic::widget::autosize::autosize(body, widget::Id::new("orbit-autosize"))
                    // No taller than the popup may be, so what's more scrolls.
                    .limits(Limits::NONE.width(width).min_height(1.0).max_height(tallest))
                    .into()
            }
            Layout::Side | Layout::SideLeft => {
                let t = if self.prefs.entrance == Entrance::None { 1.0 } else { (self.opened.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).min(1.0) };
                let away = (1.0 - t).powi(3) * (width + 40.0);
                if layout == Layout::Side {
                    container(body)
                        .align_right(Length::Fill)
                        .padding(iced::Padding { left: 20.0 + away, right: 20.0 - away.min(20.0), top: 0.0, bottom: 0.0 })
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .into()
                } else {
                    // Padding only pushes right and down: to the left, moved where drawn.
                    let panel = container(body).align_left(Length::Fill).padding([0, 20]).width(Length::Fill).height(Length::Fill);
                    if away > 0.1 { moved(panel, Vector::new(-away, 0.0)).into() } else { panel.into() }
                }
            }
            Layout::Fullscreen => {
                let card = widget::mouse_area(container(body).max_height(self.screen.1 as f32 * 0.9)).on_press(Message::None);
                widget::mouse_area(
                    container(card)
                        .center(Length::Fill)
                        .class(theme::Container::custom(move |_| container::Style {
                            background: Some(Color::BLACK.scale_alpha(0.6).into()),
                            ..Default::default()
                        })),
                )
                .on_press(Message::Close)
                .into()
            }
        }
    }

    fn on_close_requested(&self, id: window::Id) -> Option<Message> {
        Some(Message::Closed(id))
    }
}

/// "Session (5 h)", "Weekly", "Weekly · Opus".
pub(crate) fn window_name(window: &usage::Window) -> String {
    match window {
        usage::Window::Session => T.session_window.to_string(),
        usage::Window::Weekly => T.weekly.to_string(),
        usage::Window::Model(model) => format!("{} · {model}", T.weekly),
        usage::Window::Named(name) => name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sideways_wheel_turns_as_the_wheel_does() {
        let lines = |x, y| iced::mouse::ScrollDelta::Lines { x, y };
        assert_eq!(turn(lines(0.0, -1.0)), -1.0);
        // To the right (Wayland's positive, iced's negative): the next, as down.
        assert_eq!(turn(lines(-1.0, 0.0)), -1.0);
        assert_eq!(turn(iced::mouse::ScrollDelta::Pixels { x: 2.0, y: -9.0 }), -9.0);
    }

    #[test]
    fn notification_buttons() {
        let join = Followup::Join("https://meet.example/abc".into());
        assert!(matches!(follow(&join, "join", false), Some(Message::OpenUrl(u)) if u == "https://meet.example/abc"));
        assert!(matches!(follow(&join, "default", true), Some(Message::OpenUrl(_))));
        let rec = Followup::Recording("/home/u/Videos/a b.mp4".into());
        assert!(matches!(follow(&rec, "default", false), Some(Message::OpenPath(p)) if p == "/home/u/Videos/a b.mp4"));
        assert!(matches!(follow(&rec, "folder", false), Some(Message::OpenPath(p)) if p == "/home/u/Videos"));
        assert!(follow(&rec, "join", false).is_none());
        assert!(matches!(follow(&Followup::Weather, "default", false), Some(Message::Toggle)));
        // Open already: a click doesn't close it.
        assert!(follow(&Followup::Weather, "default", true).is_none());
        let snooze = Followup::SnoozeAlarm { name: "Wake up".into() };
        assert!(matches!(follow(&snooze, "snooze", false), Some(Message::SnoozeAlarm(n)) if n == "Wake up"));
        assert!(follow(&snooze, "default", false).is_none());
    }

    #[test]
    fn tile_rows_pack_four_columns() {
        assert!(rows(&[], &[]).is_empty());

        let tiles = [Tile::Wifi, Tile::Bluetooth, Tile::Vpn, Tile::Dnd, Tile::Dark];
        let small = [Tile::Bluetooth, Tile::Vpn, Tile::Dnd];
        // Wifi(2) + Bluetooth(1) + Vpn(1) = 4; then Dnd(1) + Dark(2) = 3.
        let packed = rows(&tiles, &small);
        assert_eq!(packed.len(), 2);
        assert_eq!(packed[0], vec![(0, Tile::Wifi), (1, Tile::Bluetooth), (2, Tile::Vpn)]);
        assert_eq!(packed[1], vec![(3, Tile::Dnd), (4, Tile::Dark)]);

        // Wide tile after 3 columns wraps to next row, preserving original indices.
        let wrap = [Tile::Bluetooth, Tile::Vpn, Tile::Dnd, Tile::Wifi];
        let packed_wrap = rows(&wrap, &small);
        assert_eq!(packed_wrap.len(), 2);
        assert_eq!(packed_wrap[0], vec![(0, Tile::Bluetooth), (1, Tile::Vpn), (2, Tile::Dnd)]);
        assert_eq!(packed_wrap[1], vec![(3, Tile::Wifi)]);

        // A one-slot column takes two halves a row, a five-slot one all of these.
        assert_eq!(rows_with_cap(&tiles, &small, 2).iter().map(Vec::len).collect::<Vec<_>>(), [1, 2, 1, 1]);
        assert_eq!(rows_with_cap(&tiles, &small, 10).len(), 1);
    }

    #[test]
    fn column_widths_scale_by_slot_count() {
        assert_eq!(column_width(1), 198.0);
        assert_eq!(column_width(2), WIDTH);
        assert_eq!(column_width(3), 562.0);
        assert_eq!(column_width(4), 744.0);
        assert_eq!(column_width(5), 926.0);
        assert!((1..=5).all(|n| slots_for(column_width(n)) == n as usize));
        assert_eq!((slots_for(100.0), slots_for(4000.0)), (1, 5));
        // Three of the usual fit a 1280 wide screen as before; a wide one in the middle leaves two.
        assert_eq!(columns_that_fit([2, 2, 2, 2].into_iter(), 1240.0, GAP), 3);
        assert_eq!(columns_that_fit([2, 5, 2].into_iter(), 1240.0, GAP), 1);
        assert_eq!(columns_that_fit([5, 5].into_iter(), 600.0, GAP), 1);
        // 2 | 5 | 2 fits unscaled on 1920px wide screen.
        assert_eq!(columns_that_fit([2, 5, 2].into_iter(), 1880.0, GAP), 3);
        let widths = fit_column_widths(&[2, 5, 2], 1880.0, GAP);
        assert_eq!(widths, vec![380.0, 926.0, 380.0]);
        // Narrower screen scales proportionally to fit within max_total.
        let shrunk = fit_column_widths(&[2, 5, 2], 1000.0, GAP);
        assert!(shrunk.iter().sum::<f32>() + 2.0 * GAP <= 1000.0 + 1.0);
        assert!(shrunk[1] > shrunk[0] * 2.0);
    }
}
