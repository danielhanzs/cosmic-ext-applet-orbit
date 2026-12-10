// SPDX-License-Identifier: GPL-3.0-only

//! Orbit's settings, in a window of their own (`--settings`), laid out as
//! COSMIC Settings is: pages down the side, rows of settings in sections.
//! It shares the settings with the applet through cosmic-config: each
//! change is written over what is saved there, and the applet takes it up.

use std::sync::Arc;

use cosmic::{
    Application, ApplicationExt, Element, Task, app,
    iced::{self, Alignment, Length, Size, Subscription},
    widget::{self, button, icon, nav_bar, settings, text},
};

use crate::{
    app::{Suggestion, Tile, section_name},
    flourish,
    config::{Custom, SCENE_ICONS, Scene, ScriptCard, Trigger, WidgetLayer},
    config::{BarLabel, Detail, Entrance, HourStyle, Layout, Measure, Palette, PanelIcons, Prefs, Section, Spacing, TileStyle, WifiBadge},
    i18n::{self, T},
    usage::{self, AntigravityStatus, ClaudeStatus, CodexStatus},
    weather, widgets,
};

const HOME: &str = "https://github.com/danielhanzs/cosmic-ext-applet-orbit";
/// Orbit's website (GitHub Pages, from site/).
const SITE: &str = "https://orbit.dhanzs.dev/";
/// Where Orbit can be supported, by name.
const SUPPORT: [(&str, &str); 2] = [("GitHub Sponsors", "https://github.com/sponsors/danielhanzs"), ("Ko-fi", "https://ko-fi.com/danielhanzs")];
/// The weather's places besides the main one, at most.
const MORE_PLACES: usize = 4;

/// Runs the window; or, with one open already, brings that one up (on the
/// card's page, if one is named).
pub fn run(card: Option<String>) -> iced::Result {
    let settings = app::Settings::default().size(Size::new(860.0, 720.0)).size_limits(iced::Limits::NONE.min_width(360.0).min_height(300.0));
    app::run_single_instance::<Settings>(settings, Flags { card })
}

#[derive(Debug, Clone, Default)]
pub struct Flags {
    /// A card's name ("weather"), to open on its page.
    card: Option<String>,
}

impl app::CosmicFlags for Flags {
    type SubCommand = String;
    type Args = Vec<String>;

    fn action(&self) -> Option<&String> {
        self.card.as_ref()
    }
}

/// The pages down the side, named for where what they set is seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Popup,
    Desktop,
    Profiles,
    Panel,
    About,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Popup => T.popup,
            Page::Desktop => T.desktop,
            Page::Profiles => T.profiles,
            Page::Panel => T.panel,
            Page::About => T.about,
        }
    }
}

/// A page under one of those, as COSMIC Settings has them: in its place,
/// with the way back above its title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sub {
    /// A card's own settings.
    Card(Section),
    /// Popup style, animations, sounds, and column widths.
    Appearance,
    /// User-defined script cards.
    Scripts,
    /// Under the weather card's: hourly/daily charts, colors, precision, animations.
    WeatherStyle,
    /// Under the controls card's: the tiles not on it, to put there.
    AddTiles,
    /// Under the controls card's: how its tiles show they're on.
    TileStyle,
    /// Under the controls card's: the user's own tiles.
    YourTiles,
    /// Under the controls card's: scenes.
    Scenes,
}

impl Sub {
    fn title(self) -> &'static str {
        match self {
            Sub::Card(section) => section_name(section),
            Sub::Appearance => T.popup_appearance,
            Sub::Scripts => T.script_cards,
            Sub::WeatherStyle => T.weather_charts,
            Sub::AddTiles => T.add_tiles,
            Sub::TileStyle => T.tile_style,
            Sub::YourTiles => T.your_tiles,
            Sub::Scenes => T.scenes,
        }
    }

    /// The page above: back goes to it, not to the side's.
    fn up(self) -> Option<Sub> {
        match self {
            Sub::WeatherStyle => Some(Sub::Card(Section::Weather)),
            Sub::AddTiles | Sub::TileStyle | Sub::YourTiles | Sub::Scenes => Some(Sub::Card(Section::Controls)),
            _ => None,
        }
    }
}

/// A change to the settings, as made on the saved ones.
#[derive(Clone)]
pub struct Change(Arc<dyn Fn(&mut Prefs) + Send + Sync>);

impl std::fmt::Debug for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Change")
    }
}

fn set(change: impl Fn(&mut Prefs) + Send + Sync + 'static) -> Message {
    Message::Set(Change(Arc::new(change)))
}

/// The lines of text kept as typed only when asked to (Enter, or Save):
/// not at each letter, half a command or an address isn't one to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    GitRoots,
    BackupCommand,
    HomeAssistant,
}

/// The settings as saved now, with what of them is kept privately: the
/// commands (a scene's, the backups'), Home Assistant's address and token.
fn saved() -> Prefs {
    let mut prefs = Prefs::load_shared();
    crate::config::load_own(&mut prefs);
    prefs
}

/// "a, b": the names in a line of them.
fn list(line: &str) -> Vec<String> {
    line.split(',').map(str::trim).filter(|name| !name.is_empty()).map(str::to_string).collect()
}

/// Where a place search is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CityStatus {
    Idle,
    /// Asked, not yet answered. Fast answers come before the spinner would.
    Asking,
    /// Asked a while ago: the spinner shows, the old matches can't be picked.
    Spinning,
    NoMatch,
    Offline,
}

#[derive(Debug, Clone)]
pub enum Message {
    Set(Change),
    /// Saved elsewhere (by the applet): read again.
    Reload,
    /// A page under the one chosen at the side; none: back to it.
    Sub(Option<Sub>),
    City(String),
    /// Which field's search (the more places' or the city's), and which search.
    SearchCity(bool, u64),
    /// A search still out a moment after it began: show it's working.
    CitySpinner(bool, u64),
    /// None: the service couldn't be reached.
    Places(bool, u64, Option<Vec<weather::Place>>),
    PickPlace(weather::Place),
    CitySubmit,
    MoreCity(String),
    AddPlace(weather::Place),
    MoreSubmit,
    ClockInput(String),
    AddClock(String),
    OpenUrl(String),
    /// The pointer over a card's grip, from the grip's top left: where the
    /// card is held, if it's taken.
    GripAt(iced::Point),
    /// A card in the layout taken by its grip, then moved over the preview
    /// (or out of it: none), then let go. With the preview's width, for
    /// where it'd land.
    DragStart(Section, f32),
    DragMove(Option<iced::Point>, f32),
    DragEnd,
    UsageProbe,
    /// Which look it was, and what it found.
    UsageProbed(u64, usage::Status),
    SetupClaude,
    ClaudeSetupDone(Result<(), String>),
    Copy(String),
    /// COSMIC Settings, on its keyboard page (the shortcuts are there).
    OpenShortcuts,
    /// Bind or unbind COSMIC's bare Super key to toggle Orbit.
    SuperKey(bool),
    SuperKeyRead,
    /// A tile in the grid taken, moved over another, let go (or clicked:
    /// wide to small and back).
    TileDragStart(usize),
    TileDragOver(usize),
    /// The pointer left that tile: let go now, nothing moves.
    TileDragOut(usize),
    TileDragEnd,
    ShowTile(Tile, bool),
    ResetTiles,
    /// The user's own tiles: one opened to change (none: a new one), its
    /// fields, kept or not.
    EditCustom(Option<u32>),
    CustomForm(CustomField, String),
    CustomConfirm(bool),
    SaveCustom,
    DeleteCustom,
    CancelCustom,
    Suggestions(Vec<Suggestion>),
    KdeConnect(bool),
    TailscalePrefs(Option<crate::tailscale::Prefs>),
    TailscaleSet(String),
    TailscaleDone(Result<(), String>, Option<crate::tailscale::Prefs>),
    /// A line being typed, into the draft it names; kept by `Keep`.
    Draft(fn(&mut Settings) -> &mut String, String),
    Keep(Kept),
    UptimeAdd,
    UptimeRemove(usize),
    WidgetProfileApply(String),
    WidgetProfileDelete(String),
    PopupStarterApply(crate::profiles::StarterKind),
    PopupLayoutSave,
    PopupLayoutApply(String),
    PopupLayoutDelete(String),
    PopupLayoutRestore,
    ProfileScopePopup(bool),
    ProfileScopeDesktop(bool),
    /// The calendars there are, for the calendar card's page.
    Calendars(Vec<crate::calendar::Listed>),
    /// A calendar shown on the card (true) or not, by its uid.
    ShowCalendar(String, bool),
    AddCalendar,
    AddSuggestion(Suggestion),
    /// Scenes: one opened to change (none: a new one), the form as
    /// changed, kept or not; a suggested one added as it is.
    EditScene(Option<u32>),
    SceneForm(Scene),
    SaveScene,
    DeleteScene,
    CancelScene,
    AddScene(Scene),
    /// The user's script cards: one opened to change (none: a new one),
    /// its fields, kept or not.
    EditScript(Option<u32>),
    ScriptForm(ScriptField, String),
    ScriptInterval(String),
    SaveScript,
    DeleteScript,
    CancelScript,
    /// All the settings written to a file the user picks, or read from
    /// one; then the file's name (none: cancelled), with what it held.
    Export,
    Exported(Result<Option<String>, String>),
    Import,
    Imported(Result<Option<(String, String)>, String>),
    /// A read file's commands seen: imported with them (true), or its
    /// settings only; or not at all.
    ImportConfirm(bool),
    ImportCancel,
    /// Which category tab and filter text are active in the Popup / Desktop card pickers.
    CardCategory(CardCategory),
    CardFilter(String),
    DesktopCardCategory(CardCategory),
    DesktopCardFilter(String),
    /// What's typed in the header's search field; a setting found picked,
    /// by its place in `INDEX`.
    Search(String),
    Found(usize),
    /// Orbit's icon on the About page clicked.
    Moon,
    /// Drawn again: the moon moved, a check mark went back.
    Frame,
    OpenDesktopGrid,
    PinDesktop(Section),
    SetPinTarget(Option<String>),
    Displays(Vec<crate::displays::Display>),
}

/// One of the custom tile form's fields.
pub type CustomField = fn(&mut Custom) -> &mut String;
pub type ScriptField = fn(&mut ScriptCard) -> &mut String;

/// A card being moved in the layout preview.
#[derive(Debug, Clone, Copy)]
struct CardDrag {
    card: Section,
    /// Where it's held, from its top left.
    grab: iced::Point,
    /// The pointer, from the preview's top left. None while it's outside:
    /// let go there, the card goes back.
    at: Option<iced::Point>,
    /// The preview's width.
    width: f32,
}

/// A card's height in the layout preview, and the preview's padding.
const CARD_H: f32 = 44.0;
const FRAME_PAD: f32 = 12.0;
/// An empty column's box in the layout preview.
const EMPTY_H: f32 = 96.0;
/// Where a card's grip is on it, and how tall: where it's held from.
const GRIP_X: f32 = 4.0;
const GRIP_H: f32 = 30.0;

/// Where the cards sit in the layout preview, at a width: equal columns of
/// equal cards.
struct Grid {
    columns: usize,
    /// One column's width.
    column: f32,
    gap_x: f32,
    gap_y: f32,
}

impl Grid {
    fn new(p: &Prefs, width: f32) -> Self {
        let columns = p.columns();
        let (gap_x, gap_y) = if p.islands { (12.0, 12.0) } else { (8.0, 6.0) };
        let inner = width - 2.0 * FRAME_PAD - gap_x * (columns - 1) as f32;
        Grid { columns, column: (inner / columns as f32).max(0.0), gap_x, gap_y }
    }

    fn x(&self, column: usize) -> f32 {
        FRAME_PAD + column as f32 * (self.column + self.gap_x)
    }

    fn y(&self, index: usize) -> f32 {
        FRAME_PAD + index as f32 * (CARD_H + self.gap_y)
    }

    /// A column's height, with so many cards in it (or the empty box).
    fn height(&self, cards: usize) -> f32 {
        if cards == 0 { EMPTY_H } else { cards as f32 * CARD_H + (cards - 1) as f32 * self.gap_y }
    }
}

/// A settings file read, waiting to be imported: what it's called, what
/// it holds, and what of it would run here (see `config::commands`).
struct Importing {
    file: String,
    prefs: Prefs,
    tiles: Vec<Custom>,
    scripts: Vec<ScriptCard>,
    commands: Vec<(String, String)>,
}

pub struct Settings {
    core: app::Core,
    nav: nav_bar::Model,
    prefs: Prefs,
    sub: Option<Sub>,
    scroll: widget::Id,
    drag: Option<CardDrag>,
    /// The pointer over a card's grip, for where the card is held.
    grip_at: iced::Point,
    city_input: String,
    /// The latest search: older ones' answers are dropped.
    city_search: u64,
    places: Vec<weather::Place>,
    /// Which field's search (the more places' or the city's), and where it is.
    city_status: (bool, CityStatus),
    /// The more places' field, and what its search found.
    more_input: String,
    more_places: Vec<weather::Place>,
    clock_input: String,
    clock_matches: Vec<String>,
    usage_status: Option<usage::Status>,
    usage_probing: bool,
    /// Looks started: only the latest one's answer counts (one from before
    /// a setup would undo it).
    usage_probes: u64,
    claude_setting_up: bool,
    claude_setup_error: Option<String>,
    tile_drag: Option<usize>,
    tile_over: Option<usize>,
    /// The user's own tiles: kept apart from the shared settings (see
    /// `Prefs::custom`), read and written here as the applet does.
    custom: Vec<Custom>,
    custom_form: Option<Custom>,
    /// Installed launchers, offered as tiles.
    suggestions: Vec<Suggestion>,
    /// KDE Connect there: the phone card offered.
    kdeconnect: bool,
    /// Tailscale daemon preferences for the Tailscale card settings page.
    tailscale_prefs: Option<crate::tailscale::Prefs>,
    tailscale_hostname: String,
    tailscale_busy: bool,
    tailscale_error: Option<String>,
    git_roots_input: String,
    uptime_name_input: String,
    uptime_target_input: String,
    backup_cmd_input: String,
    ha_url_input: String,
    ha_token_input: String,
    ha_entities_input: String,
    popup_layout_input: String,
    previous_popup_layout: Option<crate::profiles::PopupLayout>,
    profile_save_popup: bool,
    profile_save_desktop: bool,
    /// The calendars there are (read as the calendar's page opens).
    calendars: Vec<crate::calendar::Listed>,
    /// A scene being made or changed.
    scene_form: Option<Scene>,
    /// The user's script cards, kept as their tiles are; one being changed
    /// (id 0: a new one).
    scripts: Vec<ScriptCard>,
    script_form: Option<ScriptCard>,
    /// The settings' file last written or read, or what went wrong with it.
    transfer: Option<Result<String, String>>,
    /// A file read that has commands: nothing of it written until the
    /// user, shown them, says so.
    importing: Option<Importing>,
    /// What's searched for, and the settings found (their places in
    /// `INDEX`): listed in place of the page while there's something typed.
    search: String,
    search_id: widget::Id,
    found: Vec<usize>,
    /// Active category filter and query in the Popup and Desktop card pickers.
    card_category: CardCategory,
    card_filter: String,
    desktop_card_category: CardCategory,
    desktop_card_filter: String,
    /// What was copied last, and when: its button shows a check mark.
    copied: Option<(String, std::time::Instant)>,
    /// Whether COSMIC's bare Super key is bound to toggle Orbit (off by default).
    super_key: bool,
    /// The last try at COSMIC's shortcuts didn't go through.
    super_key_failed: bool,
    /// Clicks on the About page's icon; when its moon set off round it.
    taps: flourish::Taps,
    orbiting: Option<std::time::Instant>,
    /// Connected displays from `cosmic-randr` for multi-monitor desktop widget placement.
    displays: Vec<crate::displays::Display>,
    /// The panels' insets on each display, read with the displays (not while drawing).
    panel_insets: Vec<(String, widgets::SafeInsets)>,
    /// Target monitor chosen in "Pin Cards to Desktop" (`None` = Active/Auto).
    pin_target_output: Option<String>,
}

impl Settings {
    /// Made on what is saved now, not on what was read before: the applet
    /// saves too (a card opened or closed).
    fn change(&mut self, change: impl FnOnce(&mut Prefs)) {
        self.prefs = saved();
        change(&mut self.prefs);
        self.prefs.save();
    }

    /// A command of the settings' own changed (a scene's, the backups'):
    /// kept privately first, as `change_custom` keeps the tiles.
    fn change_commands(&mut self, change: impl FnOnce(&mut Prefs)) {
        self.prefs = saved();
        change(&mut self.prefs);
        crate::config::save_commands(&self.prefs);
        self.prefs.save();
    }

    /// The lines being typed, as what is saved has them.
    fn drafts(&mut self) {
        self.git_roots_input = self.prefs.git_roots.join(", ");
        self.backup_cmd_input = self.prefs.backup_custom_cmd.clone();
        self.ha_url_input = self.prefs.ha_url.clone();
        self.ha_token_input = self.prefs.ha_token.clone();
        self.ha_entities_input = self.prefs.ha_entities.join(", ");
    }

    /// A line of text with its Save, which is lit while `changed`.
    fn kept_line<'a>(&self, input: widget::TextInput<'a, Message>, draft: fn(&mut Settings) -> &mut String, kept: Kept, changed: bool) -> Element<'a, Message> {
        widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(input.on_input(move |text| Message::Draft(draft, text)).on_submit(move |_| Message::Keep(kept)))
            .push(button::standard(T.save).on_press_maybe(changed.then_some(Message::Keep(kept))))
            .into()
    }

    /// A display's size and the panels' insets on it (`None`: the primary one).
    fn monitor_info(&self, output: Option<&str>) -> ((u32, u32), widgets::SafeInsets) {
        let display = output
            .and_then(|name| self.displays.iter().find(|d| d.name == name && d.enabled))
            .or_else(|| crate::displays::primary(&self.displays));
        let name = output.or(display.map(|d| d.name.as_str())).unwrap_or_default();
        let insets = self.panel_insets.iter().find(|(n, _)| n == name).map(|(_, i)| *i).unwrap_or_default();
        (display.and_then(|d| d.logical_size()).unwrap_or((1920, 1080)), insets)
    }

    fn page(&self) -> Page {
        self.nav.active_data::<Page>().copied().unwrap_or(Page::Popup)
    }

    /// The user's own tiles changed, with the shared settings (the grid):
    /// both as saved now. Theirs first, so the applet finds them when the
    /// shared ones tell it to look.
    fn change_custom(&mut self, change: impl FnOnce(&mut Vec<Custom>, &mut Prefs)) {
        self.custom = crate::config::load_custom();
        self.prefs = saved();
        change(&mut self.custom, &mut self.prefs);
        crate::config::save_custom(&self.custom);
        self.prefs.save();
    }

    /// The user's script cards changed, with the cards shown: as `change_custom`.
    fn change_scripts(&mut self, change: impl FnOnce(&mut Vec<ScriptCard>, &mut Prefs)) {
        self.scripts = crate::config::load_scripts();
        self.prefs = saved();
        change(&mut self.scripts, &mut self.prefs);
        crate::config::save_scripts(&self.scripts);
        self.prefs.save();
    }

    /// A card's name: a script card's own, given by the user.
    fn card_name(&self, section: Section) -> String {
        match section {
            Section::Script(id) => self.scripts.iter().find(|c| c.id == id).map_or(String::new(), |c| c.name.clone()),
            _ => section_name(section).to_string(),
        }
    }

    fn scroll_top(&self) -> app::Task<Message> {
        iced::widget::scrollable::snap_to(
            self.scroll.clone(),
            iced::widget::scrollable::RelativeOffset::START.into(),
        )
    }

    fn probe_usage(&mut self) -> app::Task<Message> {
        if self.usage_probing {
            return Task::none();
        }
        self.usage_probing = true;
        self.usage_probes += 1;
        let probe = self.usage_probes;
        Task::perform(usage::probe(), move |s| cosmic::Action::App(Message::UsageProbed(probe, s)))
    }

    /// To a card's page, by its name ("weather").
    fn open_card(&mut self, name: &str) {
        if let Some(page) = ["desktop", "profiles", "panel"]
            .into_iter()
            .zip([Page::Desktop, Page::Profiles, Page::Panel])
            .find_map(|(k, p)| name.eq_ignore_ascii_case(k).then_some(p))
        {
            let found = self.nav.iter().find(|id| self.nav.data::<Page>(*id) == Some(&page));
            if let Some(id) = found {
                self.nav.activate(id);
            }
            self.sub = None;
            return;
        }
        // "tiles": the controls card's page, where they're edited.
        let name = if name.eq_ignore_ascii_case("tiles") { "controls" } else { name };
        let Some(section) = Section::ALL.into_iter().find(|s| format!("{s:?}").eq_ignore_ascii_case(name)) else { return };
        let popup = self.nav.iter().find(|id| self.nav.data::<Page>(*id) == Some(&Page::Popup));
        if let Some(id) = popup {
            self.nav.activate(id);
        }
        self.sub = has_settings(section).then_some(Sub::Card(section));
    }

    /// Card-centric Popup page: live active-card layout at the top, categorized
    /// filterable card picker right below, and links to Script cards and
    /// Appearance & behavior.
    fn popup(&self) -> Element<'_, Message> {
        let p = &self.prefs;
        let layout = settings::section()
            .title(T.cards)
            .add(settings::item::builder(T.columns).description(T.columns_hint).control(segments(
                vec![(1u8, "1"), (2, "2"), (3, "3")],
                p.columns() as u8,
                |p, v| p.columns = Some(v),
            )))
            .add(settings::item(T.islands, switch(p.islands, |p, on| p.islands = on)));
        let drag_hint = if p.columns() > 1 { T.cards_drag_hint } else { T.cards_drag_hint_one };

        let layout_name = match p.layout {
            Layout::Dropdown => T.dropdown,
            Layout::SideLeft => T.side_left,
            Layout::Side => T.side,
            Layout::Fullscreen => T.fullscreen,
        };
        let anim_name = match (p.animate, p.calm) {
            (false, _) => T.off,
            (true, true) => T.animations_calm,
            (true, false) => T.animations_full,
        };
        let appearance_summary = format!("{layout_name} · {anim_name}");

        let scripts_summary = if self.scripts.is_empty() {
            T.script_cards_hint.to_string()
        } else {
            let mut names: Vec<&str> = self.scripts.iter().take(3).map(|s| s.name.as_str()).collect();
            if self.scripts.len() > 3 {
                names.push("…");
            }
            names.join(", ")
        };

        let more = settings::section()
            .add(go_next(T.script_cards, Some(scripts_summary), "utilities-terminal-symbolic", Sub::Scripts))
            .add(go_next(T.popup_appearance, Some(appearance_summary), "preferences-appearance-symbolic", Sub::Appearance));

        settings::view_column(vec![
            layout.into(),
            text::caption(drag_hint).into(),
            self.layout_preview(),
            self.card_picker(),
            more.into(),
        ])
        .into()
    }

    /// Categorized, filterable picker for toggling cards directly in the Popup.
    fn card_picker(&self) -> Element<'_, Message> {
        let p = &self.prefs;
        let searching = !self.card_filter.trim().is_empty();
        let tabs: Vec<Element<'_, Message>> = [
            (CardCategory::Everyday, T.cards_everyday),
            (CardCategory::Focus, T.cards_focus),
            (CardCategory::System, T.cards_system),
            (CardCategory::All, T.cards_all),
        ]
        .into_iter()
        .map(|(cat, label)| {
            let active = !searching && self.card_category == cat;
            let btn = if active { button::suggested(label) } else { button::standard(label) };
            btn.on_press(Message::CardCategory(cat)).into()
        })
        .collect();
        let tabs = widget::flex_row(tabs).row_spacing(6).column_spacing(6);
        let filter = widget::search_input(T.cards_filter, self.card_filter.as_str())
            .width(Length::Fill)
            .on_input(Message::CardFilter)
            .on_clear(Message::CardFilter(String::new()));
        let controls = widget::Column::new().spacing(8).push(tabs).push(filter);

        let mut section = settings::section().title(T.cards_choose).add(controls);
        let cards = matching_cards(self.card_category, &self.card_filter, self.kdeconnect, &p.sections);
        let scripts: Vec<&ScriptCard> = self
            .scripts
            .iter()
            .filter(|sc| script_matches(sc, self.card_category, &self.card_filter))
            .collect();

        if cards.is_empty() && scripts.is_empty() {
            section = section.add(text::caption(T.no_matches));
            return section.into();
        }

        for card in cards {
            let shown = p.sections.contains(&card);
            let mut row_controls = widget::Row::new().spacing(8).align_y(Alignment::Center);
            if has_settings(card) {
                row_controls = row_controls.push(tip(
                    button::icon(icon::from_name("preferences-system-symbolic"))
                        .on_press(Message::Sub(Some(Sub::Card(card)))),
                    T.card_settings,
                    widget::tooltip::Position::Top,
                ));
            }
            row_controls = row_controls.push(widget::toggler(shown).on_toggle(move |on| show(card, on)));
            section = section.add(
                settings::item::builder(section_name(card))
                    .description(section_hint(card))
                    .icon(icon::icon(section_icon_handle(card)).size(20))
                    .control(row_controls),
            );
        }

        for sc in scripts {
            let id = sc.id;
            let shown = p.sections.contains(&Section::Script(id));
            let row_controls = widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(tip(
                    button::icon(icon::from_name("edit-symbolic")).on_press(Message::EditScript(Some(id))),
                    T.card_settings,
                    widget::tooltip::Position::Top,
                ))
                .push(widget::toggler(shown).on_toggle(move |on| show(Section::Script(id), on)));
            section = section.add(
                settings::item::builder(sc.name.as_str())
                    .description(sc.command.as_str())
                    .icon(icon::from_name("utilities-terminal-symbolic").size(20))
                    .control(row_controls),
            );
        }

        section.into()
    }

    /// Popup style, column widths, animations, entrance, sounds, and spacing.
    fn appearance(&self) -> Vec<Element<'_, Message>> {
        let p = &self.prefs;
        let opens = settings::section()
            .add(widget::Column::new().spacing(10).push(text::body(T.layout)).push(self.layout_cards()))
            .add(settings::item::builder(T.animations).description(T.animations_hint).flex_control(segments(
                vec![(0u8, T.off), (1, T.animations_calm), (2, T.animations_full)],
                match (p.animate, p.calm) {
                    (false, _) => 0,
                    (true, true) => 1,
                    (true, false) => 2,
                },
                |p, v| {
                    p.animate = v > 0;
                    p.calm = v == 1;
                },
            )))
            .add(widget::Column::new().spacing(10).push(text::body(T.entrance)).push(self.entrance_cards()))
            .add(settings::item(T.entrance_spring, switch(p.spring, |p, on| p.spring = on)))
            .add(settings::item::builder(T.sounds).description(T.sounds_hint).control(switch(p.sounds, |p, on| p.sounds = on)))
            .add(
                settings::item::builder(T.remember_open)
                    .description(T.remember_open_hint)
                    .control(switch(p.remember_open, |p, on| p.remember_open = on)),
            )
            .add(settings::item::builder(T.dense).description(T.dense_hint).control(switch(p.dense, |p, on| p.dense = on)));

        let mut sizing = settings::section().title(T.column_width);
        let col_count = p.columns();
        for c in 0..col_count {
            let title = if col_count == 1 {
                T.column_width.to_string()
            } else {
                format!("{} #{}", T.column_width, c + 1)
            };
            let mut item = settings::item::builder(title);
            if c == 0 {
                item = item.description(T.column_width_hint);
            }
            let setters: [fn(&mut Prefs, u8); 3] = [
                |p, v| p.set_column_slots(0, v),
                |p, v| p.set_column_slots(1, v),
                |p, v| p.set_column_slots(2, v),
            ];
            sizing = sizing.add(item.flex_control(segments(
                vec![(1u8, "1"), (2, "2"), (3, "3"), (4, "4"), (5, "5")],
                p.column_slots(c),
                setters[c],
            )));
        }
        if col_count == 1 {
            sizing = sizing.add(
                settings::item::builder(T.compact_popup)
                    .description(T.compact_popup_hint)
                    .control(switch(p.compact, |p, on| p.compact = on)),
            );
        }

        vec![text::caption(T.popup_appearance_hint).into(), opens.into(), sizing.into()]
    }

    /// The three ways the popup opens, each drawn on a little screen; what
    /// each does, on hover.
    fn layout_cards(&self) -> Element<'_, Message> {
        let current = self.prefs.layout;
        let mut row = widget::Row::new().spacing(10).width(Length::Fill);
        for (layout, name, hint) in [
            (Layout::Dropdown, T.dropdown, T.dropdown_hint),
            (Layout::SideLeft, T.side_left, T.side_hint),
            (Layout::Side, T.side, T.side_hint),
            (Layout::Fullscreen, T.fullscreen, T.fullscreen_hint),
        ] {
            let card = widget::Column::new()
                .spacing(8)
                .align_x(Alignment::Center)
                .width(Length::Fill)
                .push(screen_picture(layout))
                .push(text::body(name).font(cosmic::font::bold()).align_x(iced::alignment::Horizontal::Center));
            let card = button::custom(card)
                .class(crate::style::style_card(current == layout))
                .padding(10)
                .width(Length::Fill)
                .on_press(set(move |p| p.layout = layout));
            row = row.push(
                widget::container(tip(card, hint, widget::tooltip::Position::Bottom))
                    .width(Length::FillPortion(1)),
            );
        }
        row.into()
    }

    /// Unified Profiles page: built-in Popup starter layouts plus saved profiles
    /// that store Popup layout, Desktop widget stacks, or both.
    fn profiles(&self) -> Element<'_, Message> {
        use crate::profiles::{self, StarterKind};
        let p = &self.prefs;
        let starter_name = |kind: StarterKind| match kind {
            StarterKind::Minimal => T.popup_layout_minimal,
            StarterKind::Everyday => T.popup_layout_everyday,
            StarterKind::Focus => T.focus,
            StarterKind::Dashboard => T.popup_layout_dashboard,
        };
        let starter_cards: Vec<Element<'_, Message>> = StarterKind::ALL
            .into_iter()
            .map(|kind| {
                let preset = profiles::starter(kind);
                let active = profiles::matches(p, &preset);
                let visible_cards: Vec<&str> = preset
                    .sections
                    .iter()
                    .filter(|&&s| s != Section::Status)
                    .map(|&s| section_name(s))
                    .collect();
                let card_list = visible_cards.join(", ");
                let preview = if visible_cards.len() > 2 {
                    format!("{}, {} +{}", visible_cards[0], visible_cards[1], visible_cards.len() - 2)
                } else {
                    card_list.clone()
                };
                let body = widget::Column::new()
                    .spacing(4)
                    .align_x(Alignment::Center)
                    .width(Length::Fill)
                    .push(text::body(starter_name(kind)).font(cosmic::font::bold()).align_x(iced::alignment::Horizontal::Center))
                    .push(text::caption(preview).align_x(iced::alignment::Horizontal::Center));
                let card = button::custom(body)
                    .class(crate::style::style_card(active))
                    .padding(10)
                    .width(Length::Fixed(164.0))
                    .on_press(Message::PopupStarterApply(kind));
                tip(card, card_list, widget::tooltip::Position::Bottom)
            })
            .collect();
        let starter_row = widget::flex_row(starter_cards).row_spacing(10).column_spacing(10);

        let mut starters = settings::section()
            .title(T.popup_layouts)
            .add(
                widget::Column::new()
                    .spacing(8)
                    .push(text::caption(T.popup_layouts_hint))
                    .push(starter_row),
            );

        if self.previous_popup_layout.is_some() {
            starters = starters.add(
                widget::Row::new()
                    .align_y(Alignment::Center)
                    .push(widget::space().width(Length::Fill))
                    .push(
                        button::standard(T.popup_layout_restore)
                            .leading_icon(icon::from_name("edit-undo-symbolic"))
                            .on_press(Message::PopupLayoutRestore),
                    ),
            );
        }

        let mut saved_sec = settings::section().title(T.profiles_saved);
        if p.popup_layouts.is_empty() && p.widget_profiles.is_empty() {
            saved_sec = saved_sec.add(text::caption(T.profiles_empty));
        }
        for saved in &p.popup_layouts {
            let apply_name = saved.name.clone();
            let delete_name = saved.name.clone();
            let is_active = profiles::matches(p, saved);
            let apply_btn = if is_active {
                button::suggested(T.profile_active)
                    .leading_icon(icon::from_name("object-select-symbolic"))
                    .on_press_maybe(None)
            } else {
                button::standard(T.profile_apply).on_press(Message::PopupLayoutApply(apply_name))
            };
            let scope = match (saved.has_popup, saved.desktop_stacks.is_some()) {
                (true, true) => format!("{} + {}", T.popup, T.desktop),
                (true, false) => T.popup.to_string(),
                (false, true) => T.desktop.to_string(),
                (false, false) => String::new(),
            };
            let mut card_names: Vec<String> = Vec::new();
            if saved.has_popup {
                card_names.extend(saved.sections.iter().filter(|&&s| s != Section::Status).map(|&s| self.card_name(s)));
            }
            if let Some(stacks) = &saved.desktop_stacks {
                for card in stacks.iter().flat_map(|s| s.cards.iter()) {
                    let cname = self.card_name(*card);
                    if !card_names.contains(&cname) {
                        card_names.push(cname);
                    }
                }
            }
            let desc = if card_names.is_empty() {
                scope
            } else {
                format!("{scope} · {}", card_names.join(", "))
            };
            saved_sec = saved_sec.add(
                settings::item::builder(saved.name.as_str()).description(desc).control(
                    widget::Row::new()
                        .spacing(6)
                        .align_y(Alignment::Center)
                        .push(apply_btn)
                        .push(
                            button::icon(icon::from_name("edit-delete-symbolic"))
                                .on_press(Message::PopupLayoutDelete(delete_name)),
                        ),
                ),
            );
        }

        // Legacy Desktop-only widget_profiles remain visible, applicable, and deletable here.
        for prof in &p.widget_profiles {
            let pname = prof.name.clone();
            let pname_del = prof.name.clone();
            let is_active = prof.stacks == p.desktop_stacks;
            let apply_btn = if is_active {
                button::suggested(T.profile_active)
                    .leading_icon(icon::from_name("object-select-symbolic"))
                    .on_press_maybe(None)
            } else {
                button::standard(T.profile_apply).on_press(Message::WidgetProfileApply(pname))
            };
            let cards = prof.stacks.iter().flat_map(|s| s.cards.iter()).map(|card| self.card_name(*card)).collect::<Vec<_>>().join(", ");
            let desc = if cards.is_empty() {
                T.desktop.to_string()
            } else {
                format!("{} · {cards}", T.desktop)
            };
            saved_sec = saved_sec.add(
                settings::item::builder(prof.name.as_str()).description(desc).control(
                    widget::Row::new()
                        .spacing(6)
                        .align_y(Alignment::Center)
                        .push(apply_btn)
                        .push(
                            button::icon(icon::from_name("edit-delete-symbolic"))
                                .on_press(Message::WidgetProfileDelete(pname_del)),
                        ),
                ),
            );
        }

        let can_uncheck_popup = !self.profile_save_popup || self.profile_save_desktop;
        let can_uncheck_desktop = !self.profile_save_desktop || self.profile_save_popup;
        let scope_row = widget::Row::new()
            .spacing(16)
            .align_y(Alignment::Center)
            .push(
                widget::checkbox(self.profile_save_popup)
                    .label(T.popup)
                    .on_toggle_maybe(can_uncheck_popup.then_some(Message::ProfileScopePopup)),
            )
            .push(
                widget::checkbox(self.profile_save_desktop)
                    .label(T.desktop)
                    .on_toggle_maybe(can_uncheck_desktop.then_some(Message::ProfileScopeDesktop)),
            );
        let ready = !self.popup_layout_input.trim().is_empty();
        let save_row = widget::Row::new()
            .spacing(6)
            .align_y(Alignment::Center)
            .push(
                widget::text_input(T.widget_profile_name, self.popup_layout_input.as_str())
                    .width(Length::Fill)
                    .on_input(|text| Message::Draft(|s| &mut s.popup_layout_input, text))
                    .on_submit_maybe(ready.then_some(|_| Message::PopupLayoutSave)),
            )
            .push(button::suggested(T.widget_profile_save).on_press_maybe(ready.then_some(Message::PopupLayoutSave)));
        saved_sec = saved_sec.add(widget::Column::new().spacing(8).push(scope_row).push(save_row));

        settings::view_column(vec![starters.into(), saved_sec.into()]).into()
    }

    /// The ways the cards come in, each drawn: the cards, and arrows from
    /// where they come.
    fn entrance_cards(&self) -> Element<'_, Message> {
        let current = self.prefs.entrance;
        let all = [
            (Entrance::Rise, T.entrance_rise),
            (Entrance::Panel, T.entrance_panel),
            (Entrance::Side, T.entrance_side),
            (Entrance::Zipper, T.entrance_zipper),
            (Entrance::Diagonal, T.entrance_diagonal),
            (Entrance::Columns, T.entrance_columns),
            (Entrance::Whole, T.entrance_whole),
            (Entrance::None, T.off),
        ];
        let mut rows = widget::Column::new().spacing(10);
        for four in all.chunks(4) {
            let mut row = widget::Row::new().spacing(10).width(Length::Fill);
            for &(entrance, name) in four {
                let picture = iced::widget::canvas(crate::sky::Kept(EntrancePicture(entrance))).width(Length::Fill).height(Length::Fixed(60.0));
                let card = widget::Column::new()
                    .spacing(8)
                    .align_x(Alignment::Center)
                    .width(Length::Fill)
                    .push(picture)
                    .push(text::body(name).align_x(iced::alignment::Horizontal::Center));
                row = row.push(
                    button::custom(card)
                        .class(crate::style::style_card(current == entrance))
                        .padding(10)
                        .width(Length::FillPortion(1))
                        .on_press(set(move |p| p.entrance = entrance)),
                );
            }
            rows = rows.push(row);
        }
        rows.into()
    }

    /// Three side-by-side cards comparing each tile style with a fixed On/Off preview.
    fn tile_style_cards(&self) -> Element<'_, Message> {
        let current = self.prefs.tile_style;
        let styles = [
            (TileStyle::High, T.style_high, T.style_high_hint),
            (TileStyle::Medium, T.style_medium, T.style_medium_hint),
            (TileStyle::Low, T.style_low, T.style_low_hint),
        ];
        let mini = |style: TileStyle, title: &'static str, icon_name: &'static str, state: &'static str, on: bool| -> Element<'_, Message> {
            let glyph = icon::icon(icon::from_name(icon_name).handle());
            let glyph: Element<'_, Message> = if style == TileStyle::High {
                glyph.size(14).into()
            } else {
                widget::container(glyph.size(13))
                    .padding(4)
                    .class(crate::style::icon_box(on && style == TileStyle::Medium))
                    .into()
            };
            let label = widget::Column::new()
                .push(text::caption(title).font(cosmic::font::bold()))
                .push(text::caption(state));
            let content = widget::Row::new()
                .spacing(6)
                .align_y(Alignment::Center)
                .push(glyph)
                .push(widget::container(label).width(Length::Fill).clip(true));
            widget::container(content)
                .padding([6, 8])
                .width(Length::Fill)
                .class(crate::style::mini_tile(on && style == TileStyle::High))
                .into()
        };
        let mut row = widget::Row::new().spacing(10).width(Length::Fill);
        for (style, name, hint) in styles {
            let preview = widget::Column::new()
                .spacing(6)
                .width(Length::Fill)
                .push(mini(style, T.wifi, "network-wireless-signal-excellent-symbolic", T.on, true))
                .push(mini(style, T.bluetooth, "bluetooth-disabled-symbolic", T.off, false));
            let label = widget::Column::new()
                .spacing(2)
                .align_x(Alignment::Center)
                .push(text::body(name).font(cosmic::font::bold()).align_x(iced::alignment::Horizontal::Center))
                .push(text::caption(hint).align_x(iced::alignment::Horizontal::Center));
            let card = widget::Column::new()
                .spacing(8)
                .align_x(Alignment::Center)
                .width(Length::Fill)
                .push(preview)
                .push(label);
            row = row.push(
                button::custom(card)
                    .class(crate::style::style_card(current == style))
                    .padding(10)
                    .width(Length::FillPortion(1))
                    .on_press(set(move |p| p.tile_style = style)),
            );
        }
        row.into()
    }

    /// Desktop widget stacks, auto-height masonry spacing, overlap layer, and categorized card pinning.
    fn desktop(&self) -> Element<'_, Message> {
        let p = &self.prefs;

        let gap_step = |delta: i32| {
            let geometry: Vec<_> = p
                .desktop_stacks
                .iter()
                .map(|s| {
                    let (scr, insets) = self.monitor_info(s.output.as_deref());
                    (s.id, scr, insets)
                })
                .collect();
            set(move |p| p.set_gap(p.desktop_gap as i32 + delta, &geometry))
        };

        let overview = settings::section()
            .title(T.desktop_stacks)
            .add(
                settings::item::builder(T.desktop_editor)
                    .description(T.desktop_editor_hint)
                    .control(button::suggested(T.desktop_open_editor).on_press(Message::OpenDesktopGrid)),
            )
            .add(
                settings::item::builder(T.desktop_layer)
                    .description(T.desktop_layer_hint)
                    .flex_control(segments(
                        vec![
                            (WidgetLayer::Bottom, T.desktop_layer_bg),
                            (WidgetLayer::Top, T.desktop_layer_top),
                            (WidgetLayer::Overlay, T.desktop_layer_overlay),
                        ],
                        p.desktop_layer,
                        |p, v| p.desktop_layer = v,
                    )),
            )
            .add(
                settings::item::builder(T.desktop_spacing)
                    .description(T.desktop_spacing_hint)
                    .control(stepper(
                        format!("{} px", p.desktop_gap),
                        gap_step(-2),
                        gap_step(2),
                    )),
            );

        let mut sections: Vec<Element<'_, Message>> = vec![overview.into()];

        if p.desktop_stacks.is_empty() {
            sections.push(
                settings::section()
                    .title(T.desktop_pinned_stacks)
                    .add(
                        settings::item::builder(T.desktop_no_pinned)
                            .description(T.desktop_no_pinned_hint)
                            .control(widget::space()),
                    )
                    .into(),
            );
        } else {
            for s in &p.desktop_stacks {
                let sid = s.id;
                let width = s.width;
                let eff = p.stack_layer(s);
                let (cur_scr, cur_insets) = self.monitor_info(s.output.as_deref());
                let layer_choices: Vec<Option<WidgetLayer>> = vec![
                    None,
                    Some(WidgetLayer::Bottom),
                    Some(WidgetLayer::Top),
                    Some(WidgetLayer::Overlay),
                ];
                let layer_labels: Vec<&'static str> = vec![
                    T.desktop_layer_default,
                    T.desktop_layer_bg,
                    T.desktop_layer_top,
                    T.desktop_layer_overlay,
                ];
                let chosen_layer = layer_choices.iter().position(|c| *c == s.layer).unwrap_or(0);

                let primary_name = crate::displays::primary(&self.displays).map(|d| d.name.as_str());
                let resolved_mon = s.output.as_deref().or(primary_name);
                let mut monitor_choices: Vec<String> = Vec::new();
                let mut monitor_labels: Vec<String> = Vec::new();
                for d in self.displays.iter().filter(|d| d.enabled) {
                    monitor_choices.push(d.name.clone());
                    let label = if d.model.is_empty() {
                        d.name.clone()
                    } else {
                        format!("{} ({})", d.name, d.model)
                    };
                    monitor_labels.push(label);
                }
                if let Some(cur) = resolved_mon
                    && !monitor_choices.iter().any(|c| c == cur)
                {
                    monitor_choices.push(cur.to_string());
                    monitor_labels.push(format!("{cur} ({})", T.off));
                }
                let chosen_mon = resolved_mon
                    .and_then(|cur| monitor_choices.iter().position(|c| c == cur))
                    .unwrap_or(0);
                let monitor_geoms: Vec<((u32, u32), widgets::SafeInsets)> =
                    monitor_choices.iter().map(|c| self.monitor_info(Some(c.as_str()))).collect();

                let mut stack_sec = settings::section()
                    .title(format!("{} #{sid}", T.desktop_stack))
                    .add(
                        settings::item::builder(T.desktop_width).control(stepper(
                            format!("{width} px"),
                            set(move |p| p.resize_stack(sid, width.saturating_sub(20), cur_scr, cur_insets)),
                            set(move |p| p.resize_stack(sid, width + 20, cur_scr, cur_insets)),
                        )),
                    )
                    .add(
                        settings::item::builder(T.desktop_layer).control(widget::dropdown(layer_labels, Some(chosen_layer), move |idx| {
                            let chosen = layer_choices.get(idx).copied().flatten();
                            set(move |p| {
                                if let Some(item) = p.desktop_stacks.iter_mut().find(|x| x.id == sid) {
                                    item.layer = chosen;
                                }
                            })
                        })),
                    )
                    .add_maybe((eff != WidgetLayer::Bottom).then(|| {
                        settings::item::builder(T.desktop_click_through).control(widget::toggler(s.click_through).on_toggle(move |on| {
                            set(move |p| {
                                if let Some(item) = p.desktop_stacks.iter_mut().find(|x| x.id == sid) {
                                    item.click_through = on;
                                }
                            })
                        }))
                    }))
                    .add_maybe((!monitor_labels.is_empty()).then(|| {
                        settings::item::builder(T.desktop_monitor).control(widget::dropdown(monitor_labels, Some(chosen_mon), move |idx| {
                            let chosen = monitor_choices.get(idx).cloned();
                            let (scr, insets) = monitor_geoms.get(idx).copied().unwrap_or(((1920, 1080), widgets::SafeInsets::default()));
                            set(move |p| p.set_stack_output(sid, chosen.clone(), scr, insets))
                        }))
                    }));

                for &sec in &s.cards {
                    let title = match sec {
                        Section::Script(id) => self.scripts.iter().find(|sc| sc.id == id).map(|sc| sc.name.as_str()).unwrap_or(T.script_card),
                        other => section_name(other),
                    };
                    let mut controls = widget::Row::new().spacing(8).align_y(Alignment::Center);
                    if let Some(open) = card_opens(sec) {
                        controls = controls.push(tip(
                            button::icon(icon::from_name("preferences-system-symbolic")).on_press(open),
                            T.card_settings,
                            widget::tooltip::Position::Top,
                        ));
                    }
                    controls = controls
                        .push(tip(
                            widget::toggler(p.hidden_in_popup(sec))
                                .label(T.desktop_only.to_string())
                                .spacing(8)
                                .on_toggle(move |_| set(move |p| p.toggle_popup_also(sec))),
                            T.desktop_only_hint,
                            widget::tooltip::Position::Top,
                        ))
                        .push_maybe((p.hidden_in_popup(sec) && sec.has_panel_info()).then(|| {
                            widget::toggler(!p.hidden_on_panel(sec))
                                .label(T.desktop_panel_info.to_string())
                                .spacing(8)
                                .on_toggle(move |_| set(move |p| p.toggle_desktop_panel_info(sec)))
                        }))
                        .push(tip(
                            button::icon(icon::from_name("list-remove-symbolic"))
                                .on_press(set(move |p| p.unpin_card_from_stack(sid, sec))),
                            T.unpin,
                            widget::tooltip::Position::Top,
                        ));

                    stack_sec = stack_sec.add(
                        settings::item::builder(title)
                            .icon(icon::icon(section_icon_handle(sec)).size(20))
                            .flex_control(controls),
                    );
                }
                sections.push(stack_sec.into());
            }
        }

        let mut add_sec = settings::section().title(T.desktop_pin_cards);
        let primary_name = crate::displays::primary(&self.displays).map(|d| d.name.as_str());
        let enabled_displays: Vec<&crate::displays::Display> = self.displays.iter().filter(|d| d.enabled).collect();
        let target_out = self.pin_target_output.as_deref().or(primary_name);
        if enabled_displays.len() > 1 {
            let mut choices: Vec<String> = Vec::new();
            let mut labels: Vec<String> = Vec::new();
            for d in &enabled_displays {
                choices.push(d.name.clone());
                labels.push(if d.model.is_empty() {
                    d.name.clone()
                } else {
                    format!("{} ({})", d.name, d.model)
                });
            }
            let selected = target_out
                .and_then(|t| choices.iter().position(|c| c == t))
                .unwrap_or(0);
            add_sec = add_sec.add(
                settings::item::builder(T.desktop_pin_monitor).control(widget::dropdown(labels, Some(selected), move |idx| {
                    Message::SetPinTarget(choices.get(idx).cloned())
                })),
            );
        }

        let searching = !self.desktop_card_filter.trim().is_empty();
        let tabs: Vec<Element<'_, Message>> = [
            (CardCategory::Everyday, T.cards_everyday),
            (CardCategory::Focus, T.cards_focus),
            (CardCategory::System, T.cards_system),
            (CardCategory::All, T.cards_all),
        ]
        .into_iter()
        .map(|(cat, label)| {
            let active = !searching && self.desktop_card_category == cat;
            let btn = if active { button::suggested(label) } else { button::standard(label) };
            btn.on_press(Message::DesktopCardCategory(cat)).into()
        })
        .collect();
        let tabs = widget::flex_row(tabs).row_spacing(6).column_spacing(6);
        let filter = widget::search_input(T.cards_filter, self.desktop_card_filter.as_str())
            .width(Length::Fill)
            .on_input(Message::DesktopCardFilter)
            .on_clear(Message::DesktopCardFilter(String::new()));
        add_sec = add_sec.add(widget::Column::new().spacing(8).push(tabs).push(filter));

        let unpinned: Vec<Section> = matching_desktop_cards(self.desktop_card_category, &self.desktop_card_filter, self.kdeconnect, &p.sections)
            .into_iter()
            .filter(|s| !p.is_pinned_on_resolved(*s, target_out, primary_name))
            .collect();
        let unpinned_scripts: Vec<&ScriptCard> = self
            .scripts
            .iter()
            .filter(|sc| {
                script_matches(sc, self.desktop_card_category, &self.desktop_card_filter)
                    && !p.is_pinned_on_resolved(Section::Script(sc.id), target_out, primary_name)
            })
            .collect();

        if unpinned.is_empty() && unpinned_scripts.is_empty() {
            add_sec = add_sec.add(text::caption(if searching { T.no_matches } else { T.desktop_all_pinned }));
        } else {
            for sec in unpinned {
                let mut row_controls = widget::Row::new().spacing(8).align_y(Alignment::Center);
                if let Some(open) = card_opens(sec) {
                    row_controls = row_controls.push(tip(
                        button::icon(icon::from_name("preferences-system-symbolic")).on_press(open),
                        T.card_settings,
                        widget::tooltip::Position::Top,
                    ));
                }
                row_controls = row_controls.push(
                    button::standard(T.desktop_pin)
                        .leading_icon(icon::from_name("list-add-symbolic"))
                        .on_press(Message::PinDesktop(sec)),
                );
                add_sec = add_sec.add(
                    settings::item::builder(section_name(sec))
                        .icon(icon::icon(section_icon_handle(sec)).size(20))
                        .description(section_hint(sec))
                        .control(row_controls),
                );
            }
            for sc in unpinned_scripts {
                let sec = Section::Script(sc.id);
                let row_controls = widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(tip(
                        button::icon(icon::from_name("edit-symbolic")).on_press(Message::EditScript(Some(sc.id))),
                        T.card_settings,
                        widget::tooltip::Position::Top,
                    ))
                    .push(
                        button::standard(T.desktop_pin)
                            .leading_icon(icon::from_name("list-add-symbolic"))
                            .on_press(Message::PinDesktop(sec)),
                    );
                add_sec = add_sec.add(
                    settings::item::builder(sc.name.as_str())
                        .icon(icon::from_name("utilities-terminal-symbolic").size(20))
                        .description(sc.command.as_str())
                        .control(row_controls),
                );
            }
        }
        sections.push(add_sec.into());

        settings::view_column(sections).into()
    }

    /// What the panel shows: general layout, optional indicators, and alerts.
    fn panel(&self) -> Element<'_, Message> {
        let p = &self.prefs;
        // The weather's place is set on its card's page, wanted here too.
        let weather_controls = widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(tip(
                button::icon(icon::from_name("preferences-system-symbolic")).on_press(Message::Sub(Some(Sub::Card(Section::Weather)))),
                T.card_settings,
                widget::tooltip::Position::Top,
            ))
            .push(switch(p.weather_panel, |p, on| p.weather_panel = on));
        let usage_controls = widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(tip(
                button::icon(icon::from_name("preferences-system-symbolic")).on_press(Message::Sub(Some(Sub::Card(Section::Usage)))),
                T.card_settings,
                widget::tooltip::Position::Top,
            ))
            .push(switch((p.sections.contains(&Section::Usage) || p.is_pinned(Section::Usage)) && p.usage_panel, |p, on| {
                p.usage_panel = on;
                if on && !p.sections.contains(&Section::Usage) && !p.is_pinned(Section::Usage) {
                    p.sections.push(Section::Usage);
                }
            }));
        let meeting_controls = widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(tip(
                button::icon(icon::from_name("preferences-system-symbolic")).on_press(Message::Sub(Some(Sub::Card(Section::Calendar)))),
                T.card_settings,
                widget::tooltip::Position::Top,
            ))
            .push(switch(p.meeting_panel, |p, on| p.meeting_panel = on));
        let mut alerts = settings::section()
            .title(T.panel_alerts)
            .add(
                settings::item::builder(T.low_battery)
                    .description(T.low_battery_hint)
                    .control(switch(p.low_battery_badge, |p, on| p.low_battery_badge = on)),
            )
            .add(settings::item::builder(T.wifi_dropped).description(T.wifi_dropped_hint).control(switch(
                p.wifi_badge != WifiBadge::Off,
                |p, on| p.wifi_badge = if on { WifiBadge::Back } else { WifiBadge::Off },
            )));
        if p.wifi_badge != WifiBadge::Off {
            alerts = alerts.add(settings::item(
                T.shown_for,
                pick(
                    vec![
                        (WifiBadge::HalfMinute, "30 s"),
                        (WifiBadge::Minute, "1 min"),
                        (WifiBadge::FiveMinutes, "5 min"),
                        (WifiBadge::Back, T.until_back),
                    ],
                    p.wifi_badge,
                    |p, v| p.wifi_badge = v,
                ),
            ));
        }
        alerts = alerts.add(
            settings::item::builder(T.meeting_notify)
                .description(T.meeting_notify_hint)
                .control(switch(p.meeting_notify, |p, on| p.meeting_notify = on)),
        );
        let mut clock = settings::section()
            .title(T.clock)
            .add(settings::item(T.clock, switch(p.clock, |p, on| p.clock = on)));
        if p.clock {
            clock = clock
                .add(settings::item(T.clock_date, switch(p.clock_date, |p, on| p.clock_date = on)))
                .add(settings::item(T.clock_weekday, switch(p.clock_weekday, |p, on| p.clock_weekday = on)))
                .add(settings::item(T.clock_seconds, switch(p.clock_seconds, |p, on| p.clock_seconds = on)))
                .add(settings::item(T.calendar_week, switch(p.clock_week, |p, on| p.clock_week = on)))
                .add(settings::item(T.clock_middle, switch(p.clock_middle, |p, on| p.clock_middle = on)))
                .add(if p.clocks.is_empty() {
                    settings::item::builder(T.clock_zone).description(T.clock_zone_hint).control(tip(
                        button::icon(icon::from_name("preferences-system-symbolic"))
                            .on_press(Message::Sub(Some(Sub::Card(Section::Clocks)))),
                        T.card_settings,
                        widget::tooltip::Position::Top,
                    ))
                } else {
                    // Named by their city, as on the Clocks card.
                    let cities = p.clocks.iter().map(|zone| zone.rsplit('/').next().unwrap_or(zone).replace('_', " "));
                    let names: Vec<String> = std::iter::once(T.off.to_string()).chain(cities).collect();
                    let zones = p.clocks.clone();
                    let chosen = p.clock_zone.as_ref().and_then(|zone| zones.iter().position(|z| z == zone)).map_or(0, |i| i + 1);
                    settings::item::builder(T.clock_zone).control(widget::dropdown(names, Some(chosen), move |i| {
                        let zone = i.checked_sub(1).and_then(|i| zones.get(i).cloned());
                        set(move |p| p.clock_zone = zone.clone())
                    }))
                });
        }
        settings::view_column(vec![
            self.panel_preview(),
            settings::section()
                .title(T.show_on_panel)
                .add(settings::item(T.net_panel, switch(p.net_panel, |p, on| p.net_panel = on)))
                .add(settings::item(T.battery_time_panel, switch(p.battery_time_panel, |p, on| p.battery_time_panel = on)))
                .add(settings::item::builder(T.weather).description(T.weather_panel_hint).control(weather_controls))
                .add(
                    settings::item::builder(T.pomodoro)
                        .description(T.pomodoro_panel_hint)
                        .control(switch(p.pomodoro_panel, |p, on| p.pomodoro_panel = on)),
                )
                .add(
                    settings::item::builder(T.headphones_battery)
                        .description(T.headphones_battery_hint)
                        .control(switch(p.bt_battery_panel, |p, on| p.bt_battery_panel = on)),
                )
                .add(
                    settings::item::builder(T.section_usage)
                        .description(T.usage_panel_hint)
                        .control(usage_controls),
                )
                .add(
                    settings::item::builder(T.next_meeting)
                        .description(T.next_meeting_hint)
                        .control(meeting_controls),
                )
                .add_maybe(p.meeting_panel.then(|| {
                    settings::item(
                        T.meeting_ahead,
                        pick(vec![(5u8, "5 min"), (10, "10 min"), (15, "15 min")], p.meeting_ahead, |p, v| p.meeting_ahead = v),
                    )
                }))
                .add_maybe((!p.desktop_stacks.is_empty()).then(|| {
                    settings::item::builder(T.desktop_hide_panel_info)
                        .description(T.desktop_hide_panel_info_hint)
                        .control(switch(p.desktop_hide_panel_info, |p, on| p.set_desktop_hide_panel_info(on)))
                }))
                .into(),
            clock.into(),
            settings::section()
                .title(T.icons)
                .add(settings::item::builder(T.panel_icons).description(T.panel_icons_hint).flex_control(segments(
                    vec![(PanelIcons::None, T.icons_none), (PanelIcons::Active, T.icons_active), (PanelIcons::All, T.icons_all)],
                    p.panel_icons,
                    |p, v| p.panel_icons = v,
                )))
                // A dropdown, not segments: four of them don't fit beside the
                // label, and wrapped under it they sat left-aligned and spilled
                // out of narrow windows.
                .add(settings::item(
                    T.panel_spacing,
                    pick(
                        vec![(Spacing::Native, T.native), (Spacing::Small, T.small), (Spacing::Medium, T.medium), (Spacing::Large, T.large)],
                        p.spacing,
                        |p, v| p.spacing = v,
                    ),
                ))
                .add(
                    settings::item::builder(T.group_icons)
                        .description(T.group_icons_hint)
                        .control(switch(p.group_icons, |p, on| p.group_icons = on)),
                )
                .into(),
            alerts.into(),
            self.shortcut(),
        ])
        .into()
    }

    /// How to open the popup from the keyboard: COSMIC's custom shortcuts run a command.
    fn shortcut(&self) -> Element<'_, Message> {
        let command = crate::shortcut::toggle_command();
        settings::section()
            .title(T.keyboard_shortcut)
            .add(
                settings::item::builder(T.super_key_orbit)
                    .description(if self.super_key_failed { T.super_key_failed } else { T.super_key_orbit_hint })
                    .toggler(self.super_key, Message::SuperKey),
            )
            .add(
                settings::item::builder(T.shortcut_command)
                    .description(T.shortcut_hint)
                    .control(button::standard(T.open_shortcuts).on_press(Message::OpenShortcuts)),
            )
            .add(copyable(command, self.copied.as_ref()))
            .into()
    }

    /// The panel button as these settings draw it, on made-up readings: the
    /// indicators turned on, the tiles' icons, the spacing between them.
    fn panel_preview(&self) -> Element<'_, Message> {
        let p = &self.prefs;
        let glyph = |handle: icon::Handle, faint: bool| -> Element<'static, Message> {
            icon::icon(handle)
                .size(16)
                .class(cosmic::theme::Svg::Custom(std::rc::Rc::new(move |theme| iced::widget::svg::Style {
                    color: Some(iced::Color::from(theme.cosmic().background(theme.transparent).on).scale_alpha(if faint { 0.4 } else { 1.0 })),
                })))
                .into()
        };
        let named = |name: &str| icon::from_name(name.to_string()).symbolic(true).handle();
        let with_text = |handle: icon::Handle, label: String| -> Element<'static, Message> {
            widget::Row::new().spacing(4).align_y(Alignment::Center).push(glyph(handle, false)).push(text::body(label)).into()
        };
        // As on the panel: what comes and goes first, what's always there
        // after, the readouts and the clock last; each a group.
        let mut groups = Vec::new();
        // The clock, when it's to stand in the middle.
        let mut middle: Option<Element<'static, Message>> = None;
        let mut items = Vec::new();
        if p.meeting_panel && !p.hidden_on_panel(Section::Calendar) {
            items.push(with_text(named("x-office-calendar-symbolic"), format!("{} · 5 min", T.meeting_sample)));
        }
        if p.pomodoro_panel && !p.hidden_on_panel(Section::Controls) {
            items.push(text::body("24:13").into());
        }
        // A tile that's on (Do not disturb): with only those shown, it comes and goes.
        if !p.hidden_on_panel(Section::Controls) && p.panel_icons == PanelIcons::Active {
            items.push(glyph(named("notification-disabled-symbolic"), false));
        }
        groups.push(std::mem::take(&mut items));
        items.push(glyph(named("network-wireless-signal-excellent-symbolic"), false));
        if p.net_panel && !p.hidden_on_panel(Section::System) {
            items.push(text::body("↓1.2M ↑85K").into());
        }
        items.push(glyph(named("audio-volume-high-symbolic"), false));
        // All of them: the one that's on, and two that are off.
        if !p.hidden_on_panel(Section::Controls) && p.panel_icons == PanelIcons::All {
            items.push(glyph(named("notification-disabled-symbolic"), false));
            items.push(glyph(named("airplane-mode-symbolic"), true));
            items.push(glyph(crate::icons::dark_style(), true));
        }
        if p.battery_time_panel && !p.hidden_on_panel(Section::Status) {
            items.push(with_text(crate::icons::battery(64.0, false, false), "2:10".into()));
        } else {
            items.push(glyph(crate::icons::battery(64.0, false, false), false));
        }
        groups.push(std::mem::take(&mut items));
        if (p.sections.contains(&Section::Usage) || p.is_pinned(Section::Usage)) && p.usage_panel && !p.hidden_on_panel(Section::Usage) {
            items.push(with_text(crate::icons::meter(42.0, 18.0), "42%".into()));
        }
        if p.weather_panel && !p.hidden_on_panel(Section::Weather) {
            items.push(with_text(named("weather-few-clouds-symbolic"), "12°".into()));
        }
        if p.clock {
            let now = jiff::ZonedDateTime::now();
            let mut clock = match (p.clock_date, p.clock_seconds) {
                (true, _) => i18n::short_date_time(now.datetime(), p.clock_seconds),
                (false, true) => i18n::clock_seconds(now.time()),
                (false, false) => i18n::clock(now.time()),
            };
            if p.clock_weekday {
                clock = format!("{} {clock}", i18n::weekday_short(now.date()));
            }
            // The second time zone after it, as on the panel.
            if !p.hidden_on_panel(Section::Clocks)
                && let Some(there) = p.clock_zone.as_ref().filter(|zone| p.clocks.contains(zone)).and_then(|zone| now.in_tz(zone).ok())
            {
                clock = format!("{clock} · {} {}", i18n::clock(there.time()), there.strftime("%Z"));
            }
            if p.clock_week {
                clock = format!("{}  {clock}", i18n::week(now.date()));
            }
            if p.clock_middle {
                middle = Some(text::body(clock).into());
            } else {
                items.push(text::body(clock).into());
            }
        }
        groups.push(items);
        let gap = p.spacing.gap(cosmic::theme::spacing().space_xs);
        // With groups spaced out: twice the gap between them, at least 6 more.
        let row = |children: Vec<Element<'static, Message>>, spacing: u16| -> Element<'static, Message> {
            widget::row::with_children(children).spacing(spacing).align_y(Alignment::Center).into()
        };
        let between = if p.group_icons { gap + gap.max(6) } else { gap };
        let group = |groups: Vec<Vec<Element<'static, Message>>>| row(groups.into_iter().filter(|g| !g.is_empty()).map(|g| row(g, gap)).collect(), between);
        // The clock in the middle, as on the panel: the readouts after it.
        let content = match middle {
            Some(clock) => {
                let readouts = groups.pop().unwrap_or_default();
                crate::balance::balanced(group(groups), clock, group(vec![readouts]), between.into(), true).into()
            }
            None => group(groups),
        };
        let bar = widget::container(content)
            .padding([6, 12])
            .class(cosmic::theme::Container::custom(|theme| {
                let cosmic = theme.cosmic();
                let background = cosmic.background(theme.transparent);
                iced::widget::container::Style {
                    background: Some(iced::Background::Color(background.base.into())),
                    text_color: Some(background.on.into()),
                    border: iced::Border { color: cosmic.bg_divider().into(), width: 1.0, radius: cosmic.corner_radii.radius_s.into() },
                    ..Default::default()
                }
            }));
        widget::container(bar)
            .padding(16)
            .width(Length::Fill)
            .align_x(Alignment::End)
            .clip(true)
            .class(cosmic::theme::Container::custom(|theme| {
                let cosmic = theme.cosmic();
                iced::widget::container::Style {
                    background: Some(iced::Background::Color(cosmic.primary(theme.transparent).base.into())),
                    border: iced::Border { radius: cosmic.corner_radii.radius_m.into(), ..Default::default() },
                    ..Default::default()
                }
            }))
            .into()
    }

    /// The cards not on the popup, general and system ones apart, each with
    /// what it shows written out (no hovering to find out) and its Add.
    /// The user's script cards: each to change or (hidden) to add, a new
    /// one, and what their commands may print.
    fn script_cards(&self) -> Element<'_, Message> {
        let example = r#"{ "title": "Disk", "icon": "drive-harddisk-symbolic", "text": "42 GB free",
  "progress": 0.7,
  "lines": [ { "icon": "folder-symbolic", "text": "/home", "detail": "120 GB",
               "command": "xdg-open ~" } ],
  "actions": [ { "label": "Clean", "icon": "user-trash-symbolic",
                 "command": "rm -rf ~/.cache/thumbnails" } ] }"#;
        let mut section = settings::section()
            .title(T.script_cards)
            .add(text::caption(T.script_cards_hint));
        if let Some(form) = &self.script_form {
            let field = |label: &'static str, hint: &'static str, value: String, on_input: Box<dyn Fn(String) -> Message>| {
                widget::Column::new().spacing(4).push(text::body(label)).push(widget::text_input(hint, value).on_input(on_input))
            };
            let ready = !form.name.trim().is_empty() && !form.command.trim().is_empty();
            let mut buttons = widget::Row::new().spacing(8).push(widget::space().width(Length::Fill));
            if form.id != 0 {
                buttons = buttons.push(button::destructive(T.delete).on_press(Message::DeleteScript));
            }
            buttons = buttons
                .push(button::standard(T.cancel).on_press(Message::CancelScript))
                .push(button::suggested(T.save).on_press_maybe(ready.then_some(Message::SaveScript)));
            return section
                .add(field(T.name, "", form.name.clone(), Box::new(|v| Message::ScriptForm(|c| &mut c.name, v))))
                .add(field(T.command, "~/bin/disk-card.sh", form.command.clone(), Box::new(|v| Message::ScriptForm(|c| &mut c.command, v))))
                .add(field(T.script_interval, "60", form.interval_secs.to_string(), Box::new(Message::ScriptInterval)))
                .add(buttons)
                .add(text::caption(example).font(cosmic::font::mono()))
                .into();
        }
        for c in &self.scripts {
            let shown = self.prefs.sections.contains(&Section::Script(c.id));
            // The whole row lit on hover; Add (if not shown yet) inside it.
            section = section.add(
                widget::list::button(
                    widget::Row::new()
                        .spacing(10)
                        .align_y(Alignment::Center)
                        .push(icon::from_name("utilities-terminal-symbolic").size(18))
                        .push(
                            widget::Column::new()
                                .push(text::body(c.name.as_str()))
                                .push(text::caption(c.command.as_str()).wrapping(iced::widget::text::Wrapping::None))
                                .width(Length::Fill),
                        )
                        .push_maybe(
                            (!shown).then(|| button::standard(T.add).leading_icon(icon::from_name("list-add-symbolic")).on_press(show(Section::Script(c.id), true))),
                        )
                        .push(icon::from_name("edit-symbolic").size(16)),
                )
                .on_press(Message::EditScript(Some(c.id))),
            );
        }
        section
            .add(button::standard(T.new_script_card).leading_icon(icon::from_name("list-add-symbolic")).on_press(Message::EditScript(None)))
            .add(text::caption(example).font(cosmic::font::mono()))
            .into()
    }

    /// The popup's cards in their columns, roughly as tall as they are: on
    /// one surface, or each on its own (islands). Laid out at the width it
    /// has, so a card being moved can be drawn under the pointer.
    fn layout_preview(&self) -> Element<'_, Message> {
        iced::widget::responsive(move |size| self.layout_preview_at(size.width)).height(Length::Shrink).into()
    }

    fn layout_preview_at(&self, width: f32) -> Element<'_, Message> {
        let p = &self.prefs;
        let islands = p.islands;
        let grid = Grid::new(p, width);
        // Held over the preview: out of its place, with a gap where it'd land.
        let lifted = self.drag.filter(|d| d.at.is_some());
        let landing = lifted.and_then(|d| slot(p, &d));
        let mut row = widget::Row::new().spacing(grid.gap_x);
        let mut tallest: f32 = 0.0;
        for c in 0..grid.columns {
            let mut cards: Vec<Element<'_, Message>> = p
                .sections
                .iter()
                .copied()
                .filter(|s| p.column(*s) == c && lifted.is_none_or(|d| d.card != *s))
                .map(|s| self.preview_card(s, width))
                .collect();
            if let Some((column, index)) = landing
                && column == c
            {
                cards.insert(index.min(cards.len()), landing_gap());
            }
            tallest = tallest.max(grid.height(cards.len()));
            if cards.is_empty() {
                cards.push(empty_column());
            }
            row = row.push(widget::Column::with_children(cards).spacing(grid.gap_y).width(Length::Fill));
        }
        let frame = widget::container(row).padding(FRAME_PAD).width(Length::Fill).class(cosmic::theme::Container::custom(move |theme| {
            let cosmic = theme.cosmic();
            iced::widget::container::Style {
                background: (!islands).then(|| iced::Background::Color(cosmic.primary(theme.transparent).base.into())),
                border: iced::Border { color: cosmic.bg_divider().into(), width: 1.0, radius: cosmic.corner_radii.radius_m.into() },
                ..Default::default()
            }
        }));
        let Some(drag) = self.drag else { return frame.into() };
        // The card itself, under the pointer, over the others. Kept inside
        // the preview.
        let preview: Element<'_, Message> = match drag.at {
            Some(at) => {
                let x = (at.x - drag.grab.x).clamp(0.0, (width - grid.column).max(0.0));
                let y = (at.y - drag.grab.y).clamp(0.0, (tallest + 2.0 * FRAME_PAD - CARD_H).max(0.0));
                let held = widget::container(self.held_card(drag.card, grid.column))
                    .padding(iced::Padding { top: y, left: x, right: 0.0, bottom: 0.0 });
                iced::widget::stack![frame, held].width(Length::Fill).into()
            }
            None => frame.into(),
        };
        widget::mouse_area(preview)
            .interaction(iced::mouse::Interaction::Grabbing)
            .on_move(move |at| Message::DragMove(Some(at), width))
            .on_exit(Message::DragMove(None, width))
            .into()
    }

    fn preview_card(&self, section: Section, width: f32) -> Element<'_, Message> {
        let islands = self.prefs.islands;
        // Taken, but the pointer is outside the preview: faded in its place.
        let faded = self.drag.is_some_and(|d| d.card == section);
        // Taken by its grip only: the rest of the row opens the card's
        // settings, where it has some.
        let grip = widget::mouse_area(card_grip())
            .interaction(iced::mouse::Interaction::Grab)
            .on_move(Message::GripAt)
            .on_press(Message::DragStart(section, width));
        let open = card_opens(section);
        let label = card_label(section, self.card_name(section), open.is_some());
        let name: Element<'_, Message> = match open {
            Some(open) => tip(
                button::custom(label).class(cosmic::theme::Button::Text).padding([6, 8]).width(Length::Fill).on_press(open),
                T.card_settings,
                widget::tooltip::Position::Top,
            ),
            None => widget::container(label).padding([6, 8]).width(Length::Fill).into(),
        };
        let mut head = widget::Row::new().spacing(2).align_y(Alignment::Center).push(grip).push(name);
        // The status line holds the button back to here: always shown.
        if section != Section::Status {
            head = head.push(tip(
                button::icon(icon::from_name("window-close-symbolic")).padding(4).on_press(show(section, false)),
                T.hide_card,
                widget::tooltip::Position::Top,
            ));
        } else {
            head = head.push(always_shown());
        }
        card_frame(head, Length::Fill, islands, if faded { 0.5 } else { 1.0 }, false)
    }

    /// A card being moved: as in its place, raised, nothing on it to press.
    fn held_card(&self, section: Section, width: f32) -> Element<'_, Message> {
        let close: Element<'_, Message> = if section == Section::Status {
            always_shown()
        } else {
            widget::container(icon::from_name("window-close-symbolic").size(16)).padding(4).into()
        };
        let label = card_label(section, self.card_name(section), card_opens(section).is_some());
        let head = widget::Row::new()
            .spacing(2)
            .align_y(Alignment::Center)
            .push(card_grip())
            .push(widget::container(label).padding([6, 8]).width(Length::Fill))
            .push(close);
        card_frame(head, Length::Fixed(width), self.prefs.islands, 1.0, true)
    }

    /// A page under the chosen one: the way back to it, small, over the
    /// title, as COSMIC Settings has it.
    fn sub_page(&self, sub: Sub) -> Element<'_, Message> {
        let title = sub.title();
        let above = sub.up().map_or(self.page().title(), Sub::title);
        let back = button::custom(
            widget::Row::new()
                .spacing(4)
                .align_y(Alignment::Center)
                .push(icon::from_name("go-previous-symbolic").size(16))
                .push(text::body(above)),
        )
        .class(cosmic::theme::Button::Link)
        .padding(0)
        .on_press(Message::Sub(sub.up()));
        let header = widget::Column::new().spacing(6).push(back).push(text::title3(title));
        let mut column = vec![header.into()];
        match sub {
            Sub::Card(Section::Weather) => {
                column.push(text::caption(T.weather_hint).into());
                column.extend(self.weather());
            }
            Sub::WeatherStyle => {
                column.push(text::caption(T.weather_charts_hint).into());
                column.extend(self.weather_style());
            }
            Sub::Card(Section::Calendar) => {
                column.push(text::caption(T.card_calendar_hint).into());
                column.push(
                    settings::section()
                        .add(settings::item::builder(T.calendar_layout).flex_control(segments(
                            vec![(false, T.month_view), (true, T.agenda)],
                            self.prefs.calendar_agenda,
                            |p, v| p.calendar_agenda = v,
                        )))
                        .into(),
                );
                let view_opts = if self.prefs.calendar_agenda {
                    settings::section()
                        .title(T.agenda)
                        .add(settings::item::builder(T.agenda_days).flex_control(segments(
                            vec![(7u8, "7"), (14, "14"), (30, "30")],
                            self.prefs.agenda_days,
                            |p, v| p.agenda_days = v,
                        )))
                        .add(settings::item(T.calendar_week, switch(self.prefs.calendar_week, |p, on| p.calendar_week = on)))
                        .add(settings::item(T.calendar_year_day, switch(self.prefs.calendar_year_day, |p, on| p.calendar_year_day = on)))
                } else {
                    settings::section()
                        .title(T.month_view)
                        .add(settings::item(T.calendar_week, switch(self.prefs.calendar_week, |p, on| p.calendar_week = on)))
                        .add(settings::item(T.calendar_year_day, switch(self.prefs.calendar_year_day, |p, on| p.calendar_year_day = on)))
                        .add(settings::item(T.calendar_week_column, switch(self.prefs.calendar_week_column, |p, on| p.calendar_week_column = on)))
                        .add(settings::item(T.calendar_weekends, switch(self.prefs.calendar_weekends, |p, on| p.calendar_weekends = on)))
                        .add(settings::item(T.calendar_holidays, switch(self.prefs.calendar_holidays, |p, on| p.calendar_holidays = on)))
                        .add(settings::item::builder(T.week_start).flex_control(segments(week_starts(), self.prefs.week_start, |p, v| p.week_start = v)))
                };
                column.push(view_opts.into());
                column.push(self.calendar_list());
                column.push(scenery(self.prefs.calendar_scenery, |p, v| p.calendar_scenery = v));
            }
            Sub::Card(Section::Clocks) => {
                column.push(text::caption(T.clocks_hint).into());
                column.push(self.clocks());
            }
            Sub::Card(Section::Controls) => {
                column.push(text::caption(T.card_controls_hint).into());
                column.extend(self.tiles_page());
            }
            Sub::Card(Section::Notifications) => {
                column.push(text::caption(T.muted_apps_hint).into());
                column.push(self.muted_apps());
            }
            Sub::Card(Section::Usage) => {
                column.push(text::caption(T.usage_hint).into());
                column.extend(self.usage_settings());
            }
            Sub::Card(Section::Tailscale) => {
                column.push(text::caption(T.card_tailscale_hint).into());
                column.extend(self.tailscale_settings());
            }
            Sub::Card(Section::Clipboard) => {
                column.push(text::caption(T.card_clipboard_hint).into());
                let step = |by: i32| set(move |p| p.clipboard_limit = (p.clipboard_limit as i32 + by).clamp(5, 200) as u16);
                column.push(settings::section().add(settings::item(T.clipboard_limit, stepper(self.prefs.clipboard_limit, step(-5), step(5)))).into());
            }
            Sub::Card(Section::Git) => {
                column.push(text::caption(T.card_git_hint).into());
                let changed = list(&self.git_roots_input) != self.prefs.git_roots;
                let roots = widget::text_input("~/Projects, ~/src", self.git_roots_input.as_str());
                column.push(settings::section().title(T.git_roots).add(self.kept_line(roots, |s| &mut s.git_roots_input, Kept::GitRoots, changed)).into());
            }
            Sub::Card(Section::Uptime) => {
                column.push(text::caption(T.card_uptime_hint).into());
                let mut sec = settings::section().title(T.uptime_endpoints);
                for (i, ep) in self.prefs.uptime_endpoints.iter().enumerate() {
                    sec = sec.add(
                        settings::item::builder(if ep.name.is_empty() { ep.target.as_str() } else { ep.name.as_str() })
                            .description(ep.target.as_str())
                            .control(
                                button::icon(icon::from_name("edit-delete-symbolic"))
                                    .on_press(Message::UptimeRemove(i)),
                            ),
                    );
                }
                let add_row = widget::Row::new()
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .push(widget::text_input(T.name, self.uptime_name_input.as_str()).width(Length::FillPortion(1)).on_input(|text| Message::Draft(|s| &mut s.uptime_name_input, text)))
                    .push(
                        widget::text_input(T.uptime_target, self.uptime_target_input.as_str())
                            .width(Length::FillPortion(2))
                            .on_input(|text| Message::Draft(|s| &mut s.uptime_target_input, text))
                            .on_submit(|_| Message::UptimeAdd),
                    )
                    .push(button::suggested(T.uptime_add).on_press(Message::UptimeAdd))
                    .wrap();
                sec = sec.add(add_row);
                column.push(sec.into());
            }
            Sub::Card(Section::Backups) => {
                column.push(text::caption(T.card_backups_hint).into());
                let step = |by: i32| set(move |p| p.backup_warn_days = (p.backup_warn_days as i32 + by).clamp(1, 90) as u16);
                let changed = self.backup_cmd_input.trim() != self.prefs.backup_custom_cmd;
                let command = widget::text_input("restic snapshots --latest 1", self.backup_cmd_input.as_str());
                column.push(
                    settings::section()
                        .add(settings::item(T.backups_warn_days, stepper(self.prefs.backup_warn_days, step(-1), step(1))))
                        .add(settings::item::builder(T.backups_custom_cmd).flex_control(self.kept_line(command, |s| &mut s.backup_cmd_input, Kept::BackupCommand, changed)))
                        .into(),
                );
            }
            Sub::Card(Section::HomeAssistant) => {
                column.push(text::caption(T.card_ha_hint).into());
                let p = &self.prefs;
                let changed = self.ha_url_input.trim() != p.ha_url || self.ha_token_input.trim() != p.ha_token || list(&self.ha_entities_input) != p.ha_entities;
                // One Save for the three: an address is no use without its token.
                fn line<'a>(input: widget::TextInput<'a, Message>, draft: fn(&mut Settings) -> &mut String) -> widget::TextInput<'a, Message> {
                    input.on_input(move |text| Message::Draft(draft, text)).on_submit(|_| Message::Keep(Kept::HomeAssistant))
                }
                let url = line(widget::text_input("http://homeassistant.local:8123", self.ha_url_input.as_str()), |s| &mut s.ha_url_input);
                let token = line(widget::text_input("", self.ha_token_input.as_str()).password(), |s| &mut s.ha_token_input);
                let entities = widget::text_input("light.desk, sensor.temp", self.ha_entities_input.as_str());
                column.push(
                    settings::section()
                        .add(settings::item::builder(T.ha_url).flex_control(url))
                        .add(settings::item::builder(T.ha_token).flex_control(token))
                        .add(settings::item::builder(T.ha_entities).flex_control(self.kept_line(entities, |s| &mut s.ha_entities_input, Kept::HomeAssistant, changed)))
                        .into(),
                );
            }
            Sub::Card(Section::RecentFiles) => {
                let rf = &self.prefs.recent_files;
                column.push(text::caption(T.card_recent_files_hint).into());
                column.push(
                    settings::section()
                        .add(settings::item(T.recent_files_used, switch(rf.recently_used, |p, on| p.recent_files.recently_used = on)))
                        .add(settings::item(T.recent_files_downloads, switch(rf.downloads, |p, on| p.recent_files.downloads = on)))
                        .add(settings::item(T.recent_files_pictures, switch(rf.pictures, |p, on| p.recent_files.pictures = on)))
                        .add(settings::item(T.recent_files_documents, switch(rf.documents, |p, on| p.recent_files.documents = on)))
                        .add(settings::item(T.recent_files_desktop, switch(rf.desktop, |p, on| p.recent_files.desktop = on)))
                        .add(settings::item::builder(T.recent_files_limit).flex_control(segments(
                            vec![(5u8, "5"), (8, "8"), (12, "12")],
                            rf.limit,
                            |p, v| p.recent_files.limit = v,
                        )))
                        .add(settings::item::builder(T.recent_files_view).flex_control(segments(
                            vec![
                                (crate::recent_files::RecentFilesView::Grid, T.recent_files_view_grid),
                                (crate::recent_files::RecentFilesView::Rows, T.recent_files_view_rows),
                            ],
                            rf.view,
                            |p, v| p.recent_files.view = v,
                        )))
                        .into(),
                );
            }
            Sub::Card(_) => {}
            Sub::Appearance => column.extend(self.appearance()),
            Sub::Scripts => column.push(self.script_cards()),
            Sub::AddTiles => column.push(self.add_tiles()),
            Sub::TileStyle => column.push(settings::section().add(self.tile_style_cards()).into()),
            Sub::YourTiles => {
                column.push(text::caption(T.your_tiles_hint).into());
                column.push(self.custom_tiles());
            }
            Sub::Scenes => {
                column.push(text::caption(T.scenes_hint).into());
                column.push(self.scenes());
            }
        }
        settings::view_column(column).into()
    }

    /// A tile's name: the user's own and scenes by theirs.
    fn tile_name(&self, tile: Tile) -> String {
        match tile {
            Tile::Custom(id) => self.custom.iter().find(|c| c.id == id).map_or(String::new(), |c| c.name.clone()),
            Tile::Scene(id) => self.prefs.scenes.iter().find(|s| s.id == id).map_or(String::new(), |s| s.name.clone()),
            _ => tile.name().to_string(),
        }
    }

    /// A tile's icon: the user's own and scenes by theirs, when set.
    fn tile_icon(&self, tile: Tile) -> icon::Handle {
        let own = match tile {
            Tile::Custom(id) => self.custom.iter().find(|c| c.id == id).map(|c| c.icon.trim()),
            Tile::Scene(id) => self.prefs.scenes.iter().find(|s| s.id == id).map(|s| s.icon.trim()),
            _ => None,
        };
        match own.filter(|i| !i.is_empty()) {
            Some(icon_name) => icon::from_name(icon_name.to_string()).handle(),
            None => tile.glyph(),
        }
    }

    /// The controls card's: first the short rows to how its tiles show
    /// they're on, the user's own and scenes; then the shown tiles as they
    /// lay out on the popup (drag to move, click to resize, − to hide), the
    /// way to the others above them. The rows go first so the grid can't
    /// bury them, and each opens a page of its own, so this one stays short.
    fn tiles_page(&self) -> Vec<Element<'_, Message>> {
        let style = match self.prefs.tile_style {
            TileStyle::High => T.style_high,
            TileStyle::Medium => T.style_medium,
            TileStyle::Low => T.style_low,
        };
        // A few names, or what the page is for while there are none.
        let few = |names: Vec<&str>, hint: &str| -> String {
            if names.is_empty() {
                return hint.to_string();
            }
            let mut shown: Vec<&str> = names.iter().copied().take(3).collect();
            if names.len() > 3 {
                shown.push("…");
            }
            shown.join(", ")
        };
        let yours = few(self.custom.iter().map(|c| c.name.as_str()).collect(), T.your_tiles_hint);
        let scenes = few(self.prefs.scenes.iter().map(|s| s.name.as_str()).collect(), T.scenes_hint);
        let rows = settings::section()
            .add(go_next(T.tile_style, Some(style.to_string()), "preferences-appearance-symbolic", Sub::TileStyle))
            .add(go_next(T.your_tiles, Some(yours), "utilities-terminal-symbolic", Sub::YourTiles))
            .add(go_next(T.scenes, Some(scenes), SCENE_ICONS[0], Sub::Scenes));
        // Above the grid, the hint and the way to the hidden tiles (when
        // there are any); below it, the rarer reset.
        let mut top = widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(widget::container(text::caption(T.edit_hint)).width(Length::Fill));
        if !self.hidden_tiles().is_empty() {
            top = top.push(
                button::standard(T.add_tiles)
                    .leading_icon(icon::from_name("list-add-symbolic"))
                    .on_press(Message::Sub(Some(Sub::AddTiles))),
            );
        }
        let reset = widget::Row::new()
            .push(widget::space().width(Length::Fill))
            .push(button::text(T.reset).leading_icon(icon::from_name("edit-undo-symbolic")).on_press(Message::ResetTiles));
        vec![rows.into(), settings::section().title(T.tiles).add(top).add(self.shown_tiles()).add(reset).into()]
    }

    /// The tiles not on the popup: all the others, the user's own and
    /// scenes among them.
    fn hidden_tiles(&self) -> Vec<Tile> {
        Tile::ALL
            .into_iter()
            .chain(self.custom.iter().map(|c| Tile::Custom(c.id)))
            .chain(self.prefs.scenes.iter().map(|s| Tile::Scene(s.id)))
            .filter(|t| !self.prefs.tiles.contains(t))
            .collect()
    }

    /// The tiles not on the popup, each as it looks there with a + to add it,
    /// its name under it.
    fn add_tiles(&self) -> Element<'_, Message> {
        let cells = self
            .hidden_tiles()
            .into_iter()
            .map(|tile| {
                let add = button::custom(
                    widget::Row::new()
                        .spacing(4)
                        .align_y(Alignment::Center)
                        .push(icon::icon(self.tile_icon(tile)).size(18))
                        .push(icon::from_name("list-add-symbolic").size(12)),
                )
                .class(crate::style::tile(false))
                .padding([12, 14])
                .on_press(Message::ShowTile(tile, true));
                widget::Column::new()
                    .spacing(4)
                    .width(Length::Fixed(104.0))
                    .align_x(Alignment::Center)
                    .push(add)
                    .push(text::caption(self.tile_name(tile)).align_x(iced::alignment::Horizontal::Center))
                    .into()
            })
            .collect();
        widget::flex_row(cells).row_spacing(12).column_spacing(8).into()
    }

    /// The shown tiles, four columns wide as on the popup, wide ones
    /// taking two.
    fn shown_tiles(&self) -> Element<'_, Message> {
        let mut grid = widget::Column::new().spacing(8);
        for row in crate::app::rows(&self.prefs.tiles, &self.prefs.small) {
            let mut line = widget::Row::new().spacing(8);
            let mut used = 0;
            for (i, tile) in row {
                let small = self.prefs.small.contains(&tile);
                let width = if small { 1 } else { 2 };
                used += width;
                let mut inner = widget::Row::new().spacing(8).align_y(Alignment::Center).push(icon::icon(self.tile_icon(tile)).size(18));
                inner = if small {
                    inner.push(widget::space().width(Length::Fill))
                } else {
                    inner.push(
                        widget::container(text::body(self.tile_name(tile)).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true),
                    )
                };
                inner = inner.push(
                    button::icon(icon::from_name("list-remove-symbolic"))
                        .class(crate::style::picked())
                        .padding(2)
                        .on_press(Message::ShowTile(tile, false)),
                );
                let dragged = self.tile_drag == Some(i);
                let target = self.tile_drag.is_some() && self.tile_over == Some(i) && !dragged;
                let cell = widget::container(inner)
                    .padding([10, 10])
                    .height(Length::Fixed(52.0))
                    .width(Length::Fill)
                    .class(cosmic::theme::Container::custom(move |theme| {
                        let cosmic = theme.cosmic();
                        widget::container::Style {
                            background: Some(iced::Color::from(cosmic.button.base).scale_alpha(if dragged { 0.5 } else { 1.0 }).into()),
                            text_color: Some(cosmic.button.on.into()),
                            icon_color: Some(cosmic.button.on.into()),
                            border: iced::Border {
                                color: if target { cosmic.accent_color().into() } else { iced::Color::TRANSPARENT },
                                width: 2.0,
                                radius: cosmic.corner_radii.radius_m.into(),
                            },
                            ..Default::default()
                        }
                    }));
                line = line.push(
                    widget::container(
                        widget::mouse_area(cell)
                            .interaction(iced::mouse::Interaction::Grab)
                            .on_press(Message::TileDragStart(i))
                            .on_enter(Message::TileDragOver(i))
                            .on_exit(Message::TileDragOut(i))
                            .on_release(Message::TileDragEnd),
                    )
                    .width(Length::FillPortion(width)),
                );
            }
            if used < 4 {
                line = line.push(widget::space().width(Length::FillPortion(4 - used)));
            }
            grid = grid.push(line);
        }
        grid.into()
    }

    /// Scenes: each to change, a new one, a few to start from.
    fn scenes(&self) -> Element<'_, Message> {
        let mut section = settings::section();
        if let Some(form) = &self.scene_form {
            // Each change sends the whole form, changed.
            let edit = |f: fn(&mut Scene, usize)| {
                let form = form.clone();
                move |i| {
                    let mut s = form.clone();
                    f(&mut s, i);
                    Message::SceneForm(s)
                }
            };
            // Leave as is, on, off.
            let tri = |label: &'static str, now: Option<bool>, on: &'static str, off: &'static str, f: fn(&mut Scene, usize)| {
                let at = match now {
                    None => 0,
                    Some(true) => 1,
                    Some(false) => 2,
                };
                settings::item(label, widget::dropdown(vec![T.leave_as_is, on, off], Some(at), edit(f)))
            };
            // A line of text; empty: left as it is.
            let words = |label: &'static str, hint: &'static str, now: &Option<String>, f: fn(&mut Scene, Option<String>)| {
                let form = form.clone();
                settings::item::builder(label).flex_control(widget::text_input(hint, now.clone().unwrap_or_default()).on_input(move |text| {
                    let mut s = form.clone();
                    f(&mut s, Some(text).filter(|t| !t.trim().is_empty()));
                    Message::SceneForm(s)
                }))
            };
            // A level, set or left; its slider while set.
            let level = |label: &'static str, now: Option<f32>, f: fn(&mut Scene, Option<f32>)| {
                let toggle = {
                    let form = form.clone();
                    move |on: bool| {
                        let mut s = form.clone();
                        f(&mut s, on.then_some(0.5));
                        Message::SceneForm(s)
                    }
                };
                let mut column = widget::Column::new().spacing(4).push(settings::item(label, widget::toggler(now.is_some()).on_toggle(toggle)));
                if let Some(value) = now {
                    let form = form.clone();
                    column = column.push(
                        widget::Row::new()
                            .spacing(12)
                            .align_y(Alignment::Center)
                            .push(
                                widget::slider(0.0..=1.0, value, move |v| {
                                    let mut s = form.clone();
                                    f(&mut s, Some(v));
                                    Message::SceneForm(s)
                                })
                                .step(0.01_f32),
                            )
                            .push(text::body(format!("{:.0}%", value * 100.0)).width(Length::Fixed(44.0))),
                    );
                }
                column
            };
            let mut icons: Vec<Element<'_, Message>> = Vec::new();
            for name in SCENE_ICONS {
                let picked = form.icon == name || (form.icon.is_empty() && name == SCENE_ICONS[0]);
                icons.push(
                    button::custom(icon::from_name(name).size(18))
                        .class(crate::style::tile(picked))
                        .padding([8, 10])
                        .on_press(Message::SceneForm(Scene { icon: name.to_string(), ..form.clone() }))
                        .into(),
                );
            }
            const PROFILES: [&str; 3] = ["power-saver", "balanced", "performance"];
            let power_at = form.power.as_deref().and_then(|p| PROFILES.iter().position(|q| *q == p)).map_or(0, |i| i + 1);
            let mut power_names = vec![T.leave_as_is];
            power_names.extend(PROFILES.map(crate::app::profile_name));
            let power = widget::dropdown(
                power_names,
                Some(power_at),
                edit(|s, i| s.power = i.checked_sub(1).map(|i| PROFILES[i].to_string())),
            );
            let ready = !form.name.trim().is_empty();
            let mut buttons = widget::Row::new().spacing(8).push(widget::space().width(Length::Fill));
            if form.id != 0 {
                buttons = buttons.push(button::destructive(T.delete).on_press(Message::DeleteScene));
            }
            buttons = buttons
                .push(button::standard(T.cancel).on_press(Message::CancelScene))
                .push(button::suggested(T.save).on_press_maybe(ready.then_some(Message::SaveScene)));
            let name_form = form.clone();
            return section
                .add(
                    widget::Column::new().spacing(4).push(text::body(T.name)).push(
                        widget::text_input("", form.name.clone()).on_input(move |v| Message::SceneForm(Scene { name: v, ..name_form.clone() })),
                    ),
                )
                .add(widget::Column::new().spacing(4).push(text::body(T.icon)).push(widget::flex_row(icons).row_spacing(6).column_spacing(6)))
                .add(tri(T.dnd, form.dnd, T.on, T.off, |s, i| s.dnd = leave_on_off(i)))
                .add(tri(T.dark, form.dark, T.on, T.off, |s, i| s.dark = leave_on_off(i)))
                // The microphone's tile is lit when muted: here, plainly.
                .add(tri(T.mic, form.mic_muted.map(|m| !m), T.on, T.muted, |s, i| s.mic_muted = leave_on_off(i).map(|on| !on)))
                .add(level(T.volume, form.volume, |s, v| s.volume = v))
                .add(level(T.brightness, form.brightness, |s, v| s.brightness = v))
                .add(level(T.scene_ddc_brightness, form.ddc_brightness, |s, v| s.ddc_brightness = v))
                .add(settings::item(T.power, power))
                .add(tri(T.keep_awake, form.keep_awake, T.on, T.off, |s, i| s.keep_awake = leave_on_off(i)))
                .add(tri(T.game_mode, form.game_mode, T.on, T.off, |s, i| s.game_mode = leave_on_off(i)))
                .add(tri(T.airplane, form.airplane, T.on, T.off, |s, i| s.airplane = leave_on_off(i)))
                .add(words(T.scene_audio_sink, "", &form.audio_sink, |s, v| s.audio_sink = v))
                .add(words(T.scene_command, "", &form.command, |s, v| s.command = v))
                .add(words(T.scene_widget_profile, "", &form.widget_profile, |s, v| s.widget_profile = v))
                .add(words(T.scene_ha_entity, "scene.focus / light.desk", &form.ha_entity, |s, v| s.ha_entity = v))
                .add(scene_triggers(form))
                .add(buttons)
                .into();
        }
        for s in &self.prefs.scenes {
            let icon_name = if s.icon.trim().is_empty() { SCENE_ICONS[0] } else { s.icon.trim() };
            section = section.add(
                widget::list::button(
                    widget::Row::new()
                        .spacing(10)
                        .align_y(Alignment::Center)
                        .push(icon::from_name(icon_name.to_string()).size(18))
                        .push(text::body(s.name.as_str()).width(Length::Fill))
                        .push(icon::from_name("edit-symbolic").size(16)),
                )
                .on_press(Message::EditScene(Some(s.id))),
            );
        }
        section = section.add(button::standard(T.new_scene).leading_icon(icon::from_name("list-add-symbolic")).on_press(Message::EditScene(None)));
        // Suggested ones, until one of that name is there.
        let offered: Vec<Scene> = suggested_scenes().into_iter().filter(|s| !self.prefs.scenes.iter().any(|t| t.name == s.name)).collect();
        if !offered.is_empty() {
            // Chips that wrap onto more lines, not one row out of a narrow window.
            let chips: Vec<Element<'_, Message>> = offered
                .into_iter()
                .map(|s| {
                    button::custom(
                        widget::Row::new()
                            .spacing(6)
                            .align_y(Alignment::Center)
                            .push(icon::from_name(s.icon.clone()).size(16))
                            .push(text::caption(s.name.clone())),
                    )
                    .class(crate::style::tile(false))
                    .padding([6, 10])
                    .on_press(Message::AddScene(s))
                    .into()
                })
                .collect();
            section = section.add(
                widget::Column::new().spacing(6).push(text::body(T.suggestions)).push(widget::flex_row(chips).row_spacing(6).column_spacing(6)),
            );
        }
        section.into()
    }

    /// The user's own tiles: each to change, a new one, launchers to add.
    fn custom_tiles(&self) -> Element<'_, Message> {
        let mut section = settings::section();
        if let Some(form) = &self.custom_form {
            let field = |label: &'static str, hint: &'static str, value: &str, which: CustomField| {
                widget::Column::new()
                    .spacing(4)
                    .push(text::body(label))
                    .push(widget::text_input(hint, value.to_string()).on_input(move |v| Message::CustomForm(which, v)))
            };
            let ready = !form.name.trim().is_empty() && !form.command.trim().is_empty();
            let mut buttons = widget::Row::new().spacing(8).push(widget::space().width(Length::Fill));
            if form.id != 0 {
                buttons = buttons.push(button::destructive(T.delete).on_press(Message::DeleteCustom));
            }
            buttons = buttons
                .push(button::standard(T.cancel).on_press(Message::CancelCustom))
                .push(button::suggested(T.save).on_press_maybe(ready.then_some(Message::SaveCustom)));
            return section
                .add(field(T.name, "", &form.name, |c| &mut c.name))
                .add(field(T.command, "cosmic-term", &form.command, |c| &mut c.command))
                .add(field(T.icon_name, "application-x-executable-symbolic", &form.icon, |c| &mut c.icon))
                .add(
                    widget::Column::new()
                        .spacing(4)
                        .push(field(T.status_command, "systemctl --user is-active -q syncthing", &form.status, |c| &mut c.status))
                        .push(text::caption(T.status_command_hint)),
                )
                .add(settings::item::builder(T.ask_first).toggler(form.confirm, Message::CustomConfirm))
                .add(buttons)
                .into();
        }
        for c in &self.custom {
            let icon_name = if c.icon.trim().is_empty() { "application-x-executable-symbolic" } else { c.icon.trim() };
            section = section.add(
                widget::list::button(
                    widget::Row::new()
                        .spacing(10)
                        .align_y(Alignment::Center)
                        .push(icon::from_name(icon_name.to_string()).size(18))
                        .push(
                            widget::Column::new()
                                .push(text::body(c.name.as_str()))
                                .push(text::caption(c.command.as_str()).wrapping(iced::widget::text::Wrapping::None))
                                .width(Length::Fill),
                        )
                        .push(icon::from_name("edit-symbolic").size(16)),
                )
                .on_press(Message::EditCustom(Some(c.id))),
            );
        }
        section = section.add(button::standard(T.new_tile).leading_icon(icon::from_name("list-add-symbolic")).on_press(Message::EditCustom(None)));
        // Installed launchers not yet a tile.
        let offered: Vec<Suggestion> =
            self.suggestions.iter().copied().filter(|s| !self.custom.iter().any(|c| c.command == s.command)).collect();
        if !offered.is_empty() {
            let chips: Vec<Element<'_, Message>> = offered
                .into_iter()
                .map(|s| {
                    button::custom(
                        widget::Row::new().spacing(6).align_y(Alignment::Center).push(icon::from_name(s.icon).size(16)).push(text::caption(s.name)),
                    )
                    .class(crate::style::tile(false))
                    .padding([6, 10])
                    .on_press(Message::AddSuggestion(s))
                    .into()
                })
                .collect();
            section = section.add(
                widget::Column::new().spacing(6).push(text::body(T.suggestions)).push(widget::flex_row(chips).row_spacing(6).column_spacing(6)),
            );
        }
        section.into()
    }

    /// Searched once typing pauses; `more`: the more places' field.
    fn search_soon(&mut self, more: bool) -> app::Task<Message> {
        self.city_search += 1;
        self.city_status = (more, CityStatus::Idle);
        let search = self.city_search;
        Task::perform(tokio::time::sleep(std::time::Duration::from_millis(350)), move |()| {
            cosmic::Action::App(Message::SearchCity(more, search))
        })
    }

    /// Where the search of one field (`more`: the more places') is.
    fn city_status(&self, more: bool) -> CityStatus {
        if self.city_status.0 == more { self.city_status.1 } else { CityStatus::Idle }
    }

    /// The weather card's main settings: location, units, panel/alerts, what to show,
    /// and a subpage link for granular chart & display options.
    fn weather(&self) -> Vec<Element<'_, Message>> {
        use crate::config::Units;
        let p = &self.prefs;
        let spinning = self.city_status(false) == CityStatus::Spinning;
        let mut place = settings::section().title(T.weather_location).add(searching(
            widget::text_input(T.city_auto, self.city_input.as_str())
                .on_input(Message::City)
                .on_submit(|_| Message::CitySubmit),
            spinning,
        ));
        for found in &self.places {
            place = place.add(
                widget::list::button(text::body(found.label()))
                    .on_press_maybe((!spinning).then(|| Message::PickPlace(found.clone()))),
            );
        }
        if let Some(note) = search_note(self.city_status(false)) {
            place = place.add(note);
        }
        let mut more = settings::section().title(T.more_places);
        for (i, other) in p.weather_places.iter().enumerate() {
            more = more.add(settings::item(
                other.label(),
                button::icon(icon::from_name("list-remove-symbolic")).on_press(set(move |p| {
                    if i < p.weather_places.len() {
                        p.weather_places.remove(i);
                    }
                })),
            ));
        }
        if p.weather_places.len() < MORE_PLACES {
            let spinning = self.city_status(true) == CityStatus::Spinning;
            more = more.add(searching(
                widget::text_input(T.add_place, self.more_input.as_str())
                    .on_input(Message::MoreCity)
                    .on_submit(|_| Message::MoreSubmit),
                spinning,
            ));
            for found in &self.more_places {
                more = more.add(
                    widget::list::button(text::body(found.label())).on_press_maybe((!spinning).then(|| Message::AddPlace(found.clone()))),
                );
            }
            if let Some(note) = search_note(self.city_status(true)) {
                more = more.add(note);
            }
        }
        let units = settings::section()
            .title(T.units)
            .add(settings::item::builder(T.units).flex_control(segments(
                vec![(Units::Auto, T.automatic), (Units::Metric, "°C"), (Units::Imperial, "°F")],
                p.units,
                |p, v| p.units = v,
            )))
            .add(settings::item(T.wind_ms, switch(p.wind_ms, |p, on| p.wind_ms = on)));

        let mut panel_alerts = settings::section()
            .title(T.weather_alerts_section)
            .add(settings::item(T.show_on_panel, switch(p.weather_panel, |p, on| p.weather_panel = on)))
            .add(settings::item(T.weather_alerts, switch(p.weather_alerts, |p, on| p.weather_alerts = on)))
            .add(settings::item(T.pollen_alerts, switch(p.pollen_alerts, |p, on| p.pollen_alerts = on)));
        if p.pollen_alerts {
            use crate::air::Level;
            panel_alerts = panel_alerts.add(settings::item(
                T.pollen_alert_from,
                pick(vec![(Level::Moderate, T.pollen_moderate), (Level::High, T.pollen_high)], p.pollen_alert_level, |p, v| {
                    p.pollen_alert_level = v
                }),
            ));
        }

        let mut show = settings::section()
            .title(T.weather_details_section)
            .add(settings::item(T.hourly, switch(p.weather_hourly, |p, on| p.weather_hourly = on)))
            .add(settings::item(T.days, pick(vec![(3u8, "3"), (5, "5"), (7, "7")], p.weather_days, |p, v| p.weather_days = v)))
            .add(settings::item(T.air_quality, switch(p.weather_air, |p, on| p.weather_air = on)))
            .add(settings::item(T.pollen, switch(p.weather_pollen, |p, on| p.weather_pollen = on)));
        for detail in Detail::ALL {
            let on = p.weather_details.contains(&detail);
            show = show.add(settings::item(
                detail_name(detail),
                widget::toggler(on).on_toggle(move |on| {
                    set(move |p| {
                        p.weather_details.retain(|d| *d != detail);
                        if on {
                            p.weather_details.push(detail);
                        }
                    })
                }),
            ));
        }

        let charts_link = settings::section().add(go_next(
            T.weather_charts,
            Some(T.weather_charts_hint.to_string()),
            "preferences-appearance-symbolic",
            Sub::WeatherStyle,
        ));

        vec![place.into(), more.into(), units.into(), panel_alerts.into(), show.into(), charts_link.into()]
    }

    /// Weather chart styles, bar metrics, colors, precision, and animations (`Sub::WeatherStyle`).
    fn weather_style(&self) -> Vec<Element<'_, Message>> {
        let p = &self.prefs;
        let mut sections = Vec::new();
        if p.weather_hourly {
            let mut hours = settings::section()
                .title(T.hourly)
                .add(settings::item(
                    T.hours_look,
                    pick(vec![(HourStyle::Bar, T.style_bar), (HourStyle::Strip, T.style_strip)], p.weather_style, |p, v| p.weather_style = v),
                ))
                .add(settings::item(
                    T.hours,
                    pick(vec![(6u8, "6"), (12, "12"), (24, "24"), (48, "48")], p.weather_hours, |p, v| p.weather_hours = v),
                ))
                .add(settings::item(
                    T.hour_measure,
                    pick(
                        measures(&[Measure::Off, Measure::Chance, Measure::Amount, Measure::Wind, Measure::Humidity, Measure::Uv]),
                        p.weather_hour_measure,
                        |p, v| p.weather_hour_measure = v,
                    ),
                ));
            hours = match p.weather_style {
                HourStyle::Strip => hours.add(settings::item(T.sun_times, switch(p.weather_sun, |p, on| p.weather_sun = on))),
                HourStyle::Bar => hours
                    .add(settings::item(
                        T.bar_label,
                        pick(
                            vec![(BarLabel::Icon, T.label_icon), (BarLabel::Name, T.label_name), (BarLabel::Off, T.off)],
                            p.weather_bar_label,
                            |p, v| p.weather_bar_label = v,
                        ),
                    ))
                    .add(settings::item(
                        T.label_every,
                        pick(
                            vec![(1u8, "1"), (2, "2"), (3, "3"), (4, "4"), (6, "6")],
                            p.weather_label_every,
                            |p, v| p.weather_label_every = v,
                        ),
                    ))
                    .add(settings::item(T.bar_temperatures, switch(p.weather_bar_temperatures, |p, on| p.weather_bar_temperatures = on))),
            };
            sections.push(hours.into());
        }

        let mut days = settings::section().title(T.days).add(settings::item(
            T.day_measure,
            pick(
                measures(&[Measure::Temperature, Measure::Chance, Measure::Amount, Measure::Wind, Measure::Uv]),
                p.weather_day_measure,
                |p, v| p.weather_day_measure = v,
            ),
        ));
        if p.weather_day_measure == Measure::Temperature {
            days = days.add(settings::item(T.now_dot, switch(p.weather_now_dot, |p, on| p.weather_now_dot = on)));
        }
        sections.push(days.into());

        let look = settings::section()
            .title(T.usage_display)
            .add(settings::item(
                T.palette,
                pick(
                    vec![(Palette::Theme, T.palette_theme), (Palette::Colorful, T.palette_colorful), (Palette::Accent, T.palette_accent)],
                    p.weather_palette,
                    |p, v| p.weather_palette = v,
                ),
            ))
            .add(settings::item(T.decimals, switch(p.weather_decimals, |p, on| p.weather_decimals = on)));
        sections.push(look.into());
        sections.push(scenery(p.weather_scenery, |p, v| p.weather_scenery = v));
        sections
    }

    /// The clocks card's: other places' time zones.
    fn clocks(&self) -> Element<'_, Message> {
        let mut clocks = settings::section();
        for (i, zone) in self.prefs.clocks.iter().enumerate() {
            clocks = clocks.add(settings::item(
                zone.replace('_', " "),
                button::icon(icon::from_name("list-remove-symbolic")).on_press(set(move |p| {
                    if i < p.clocks.len() {
                        p.clocks.remove(i);
                    }
                })),
            ));
        }
        clocks = clocks.add(widget::text_input(T.add_clock, self.clock_input.as_str()).on_input(Message::ClockInput));
        for zone in &self.clock_matches {
            clocks = clocks.add(
                widget::list::button(text::body(zone.replace('_', " ")))
                    .on_press(Message::AddClock(zone.clone())),
            );
        }
        clocks.into()
    }

    /// The notifications card's: the apps muted from a notification, to unmute.
    fn muted_apps(&self) -> Element<'_, Message> {
        let mut muted = settings::section().title(T.muted_apps);
        if self.prefs.muted_apps.is_empty() {
            muted = muted.add(text::caption(T.no_muted_apps));
        }
        for app in &self.prefs.muted_apps {
            let gone = app.clone();
            muted = muted.add(settings::item(
                app.as_str(),
                button::text(T.unmute).on_press(set(move |p| p.muted_apps.retain(|a| *a != gone))),
            ));
        }
        muted.into()
    }

    /// The AI usage card's: visibility, display, and assistant sources.
    fn usage_settings(&self) -> Vec<Element<'_, Message>> {
        let p = &self.prefs;
        let panel_on = (p.sections.contains(&Section::Usage) || p.is_pinned(Section::Usage)) && p.usage_panel;
        let mut visibility = settings::section()
            .title(T.usage_visibility)
            .add(settings::item(
                T.usage_show_card,
                switch(p.sections.contains(&Section::Usage), |p, on| {
                    p.sections.retain(|s| *s != Section::Usage);
                    if on {
                        p.sections.push(Section::Usage);
                    }
                }),
            ))
            .add(settings::item(
                T.show_on_panel,
                switch(panel_on, |p, on| {
                    p.usage_panel = on;
                    if on && !p.sections.contains(&Section::Usage) && !p.is_pinned(Section::Usage) {
                        p.sections.push(Section::Usage);
                    }
                }),
            ));
        if panel_on {
            visibility = visibility.add(settings::item(
                T.usage_panel_fullest,
                switch(p.usage_panel_fullest, |p, on| p.usage_panel_fullest = on),
            ));
        }
        visibility = visibility.add(
            settings::item::builder(T.usage_alerts)
                .description(T.usage_alerts_hint)
                .control(switch(p.usage_alerts, |p, on| p.usage_alerts = on)),
        );

        let display = settings::section()
            .title(T.usage_display)
            .add(settings::item(T.usage_pairs, switch(p.usage_pairs, |p, on| p.usage_pairs = on)))
            .add(settings::item(T.usage_left, switch(p.usage_left, |p, on| p.usage_left = on)))
            .add(
                settings::item::builder(T.usage_pace)
                    .description(T.usage_pace_hint)
                    .control(switch(p.usage_pace, |p, on| p.usage_pace = on)),
            )
            .add(settings::item(T.usage_forecast, switch(p.usage_forecast, |p, on| p.usage_forecast = on)))
            .add(settings::item(T.usage_history, switch(p.usage_history, |p, on| p.usage_history = on)));
        // Each assistant, on the card and the panel or left out.
        let shown = |name: &'static str| {
            widget::toggler(!p.usage_hidden.iter().any(|hidden| hidden == name)).on_toggle(move |on| {
                set(move |p| {
                    p.usage_hidden.retain(|hidden| hidden != name);
                    if !on {
                        p.usage_hidden.push(name.to_string());
                    }
                })
            })
        };

        let format_limits = |provider: &usage::Provider| -> String {
            provider
                .limits
                .iter()
                .map(|l| format!("{} {:.0}%", crate::app::window_name(&l.window), if p.usage_left { 100.0 - l.percent } else { l.percent }))
                .collect::<Vec<_>>()
                .join(" · ")
        };
        let refresh = || {
            tip(
                button::icon(icon::from_name("view-refresh-symbolic"))
                    .on_press_maybe((!self.usage_probing).then_some(Message::UsageProbe)),
                T.usage_check,
                widget::tooltip::Position::Top,
            )
        };

        let claude_status = self.usage_status.as_ref().map(|s| &s.claude);
        let claude_desc = match claude_status {
            Some(ClaudeStatus::Active(provider)) => format_limits(provider),
            Some(ClaudeStatus::Configured) => T.usage_claude_configured.to_string(),
            _ => T.usage_claude_hint.to_string(),
        };
        let needs_setup = matches!(claude_status, Some(ClaudeStatus::NeedsSetup { .. } | ClaudeStatus::NotFound));
        let mut claude_controls = widget::Row::new().spacing(8).align_y(Alignment::Center);
        if needs_setup {
            claude_controls = claude_controls.push(
                button::suggested(T.usage_claude_setup)
                    .on_press_maybe((!self.claude_setting_up).then_some(Message::SetupClaude)),
            );
        }
        claude_controls = claude_controls.push(refresh()).push(shown("Claude"));

        let mut sources = settings::section().title(T.usage_assistants).add(
            settings::item::builder("Claude Code")
                .description(claude_desc)
                .flex_control(claude_controls),
        );
        if needs_setup {
            sources = sources.add(copyable(usage::CLAUDE_SNIPPET.to_string(), self.copied.as_ref()));
        }
        if let Some(err) = &self.claude_setup_error {
            let msg = err.clone();
            sources = sources.add(widget::container(text::caption(msg)).class(cosmic::theme::Container::custom(|theme| {
                iced::widget::container::Style {
                    text_color: Some(theme.cosmic().destructive_color().into()),
                    ..Default::default()
                }
            })));
        }

        let codex_desc = match self.usage_status.as_ref().map(|s| &s.codex) {
            Some(CodexStatus::Active(provider)) => Some(format_limits(provider)),
            Some(CodexStatus::Waiting) => Some(T.usage_codex_waiting.to_string()),
            Some(CodexStatus::NotFound) => Some(T.usage_not_found.to_string()),
            None => None,
        };
        let mut codex = settings::item::builder("Codex");
        if let Some(desc) = codex_desc {
            codex = codex.description(desc);
        }
        let controls = |name| widget::Row::new().spacing(8).align_y(Alignment::Center).push(refresh()).push(shown(name));
        sources = sources.add(codex.control(controls("Codex")));

        let antigravity_desc = match self.usage_status.as_ref().map(|s| &s.antigravity) {
            Some(AntigravityStatus::Active(provider)) => Some(format_limits(provider)),
            Some(AntigravityStatus::Idle) => Some(T.usage_antigravity_idle.to_string()),
            Some(AntigravityStatus::NotFound) => Some(T.usage_not_found.to_string()),
            None => None,
        };
        let mut antigravity = settings::item::builder("Antigravity");
        if let Some(desc) = antigravity_desc {
            antigravity = antigravity.description(desc);
        }
        sources = sources.add(antigravity.control(controls("Antigravity")));

        vec![visibility.into(), display.into(), sources.into()]
    }

    /// The settings found: each by its name, the page it's on under it; a
    /// click goes there.
    fn search_results(&self) -> Element<'_, Message> {
        if self.found.is_empty() {
            return text::caption(T.no_matches).into();
        }
        let mut section = settings::section();
        for &at in &self.found {
            let Some(&(label, _, page, sub)) = INDEX.get(at) else { continue };
            let place = match sub {
                Some(Sub::Card(section)) => section_name(section),
                // The tiles' pages: under the controls card's.
                Some(Sub::AddTiles | Sub::TileStyle | Sub::YourTiles | Sub::Scenes) => section_name(Section::Controls),
                Some(Sub::WeatherStyle) => section_name(Section::Weather),
                Some(Sub::Appearance) => T.popup_appearance,
                Some(Sub::Scripts) => T.script_cards,
                None => page.title(),
            };
            let row = settings::item::builder(label).description(place).control(icon::from_name("go-next-symbolic").size(16));
            section = section.add(widget::list::button(row).on_press(Message::Found(at)));
        }
        section.into()
    }

    fn end_search(&mut self) {
        self.search.clear();
        self.found.clear();
    }

    fn about(&self) -> Element<'_, Message> {
        let link = |label: &'static str| {
            settings::item_row(vec![
                text::body(label).width(Length::Fill).into(),
                icon::from_name("go-next-symbolic").size(16).into(),
            ])
        };
        let links = [
            (T.website, SITE.to_string()),
            (T.report_problem, format!("{HOME}/issues")),
            (T.help_translate, format!("{HOME}/tree/main/i18n")),
        ];
        let mut section = settings::section();
        for (label, url) in links {
            section = section.add(
                widget::list::button(link(label))
                    .on_press(Message::OpenUrl(url)),
            );
        }
        // The settings as a file, out and in; under the buttons the file
        // it was, or why not.
        let mut transfer = widget::Column::new()
            .spacing(8)
            .push(
                widget::Row::new()
                    .spacing(8)
                    .push(button::standard(T.export_settings).on_press(Message::Export))
                    .push(button::standard(T.import_settings).on_press(Message::Import))
                    // A narrow window: one under the other.
                    .wrap(),
            )
            .push(text::caption(T.settings_file_hint));
        // A file with commands: all of them, before anything is imported.
        if let Some(importing) = &self.importing {
            let mut commands = widget::Column::new().spacing(8);
            for (name, command) in &importing.commands {
                // Whole, however long: what's cut off could hide what it does.
                let command = text::caption(command.as_str()).font(iced::Font::MONOSPACE).wrapping(iced::widget::text::Wrapping::WordOrGlyph);
                commands = commands.push(widget::Column::new().push(text::body(name.as_str())).push(command));
            }
            transfer = transfer
                .push(text::body(T.import_commands))
                .push(widget::container(widget::scrollable(commands.width(Length::Fill))).max_height(260))
                .push(
                    widget::Row::new()
                        .spacing(8)
                        .push(button::standard(T.import_prefs_only).on_press(Message::ImportConfirm(false)))
                        .push(button::destructive(T.import_all).on_press(Message::ImportConfirm(true)))
                        .push(button::text(T.cancel).on_press(Message::ImportCancel))
                        .wrap(),
                );
        }
        match &self.transfer {
            Some(Ok(file)) => {
                let done = widget::Row::new().spacing(6).align_y(Alignment::Center);
                transfer = transfer.push(done.push(icon::from_name("object-select-symbolic").size(14)).push(text::caption(file.as_str())));
            }
            Some(Err(err)) => {
                transfer = transfer.push(widget::container(text::caption(err.as_str())).class(cosmic::theme::Container::custom(|theme| {
                    iced::widget::container::Style { text_color: Some(theme.cosmic().destructive_color().into()), ..Default::default() }
                })));
            }
            None => {}
        }
        let mut support = settings::section().title(T.support);
        for (name, url) in SUPPORT {
            support = support.add(widget::list::button(link(name)).on_press(Message::OpenUrl(url.to_string())));
        }
        settings::view_column(vec![
            widget::Column::new()
                .spacing(4)
                .align_x(Alignment::Center)
                .width(Length::Fill)
                // Clicked five times quickly: its moon goes round.
                .push(widget::mouse_area(match self.orbiting.and_then(|at| flourish::orbit(at.elapsed())) {
                    Some(svg) => icon::icon(icon::from_svg_bytes(svg.into_bytes())).size(96),
                    None => icon::from_name(crate::APP_ID).size(96).icon(),
                }).on_press(Message::Moon))
                .push(text::title3("Orbit"))
                .push(text::caption(format!("{} {}", T.version, env!("CARGO_PKG_VERSION"))))
                .push(text::body(T.about_text).align_x(iced::alignment::Horizontal::Center))
                .into(),
            settings::section()
                .add(settings::item(T.developer, text::body("Dániel Hánzs")))
                .add(settings::item(T.license, text::body("GPL-3.0")))
                .into(),
            section.into(),
            settings::section().add(transfer).into(),
            support.into(),
            text::caption(T.trademark).into(),
        ])
        .into()
    }
}

impl Application for Settings {
    type Executor = cosmic::executor::Default;
    type Flags = Flags;
    type Message = Message;
    const APP_ID: &'static str = crate::APP_ID;

    fn core(&self) -> &app::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut app::Core {
        &mut self.core
    }

    fn init(core: app::Core, flags: Flags) -> (Self, app::Task<Message>) {
        let mut nav = nav_bar::Model::default();
        for (page, icon_name) in [
            (Page::Popup, "view-app-grid-symbolic"),
            (Page::Desktop, "preferences-desktop-display-symbolic"),
            (Page::Profiles, "user-bookmarks-symbolic"),
            (Page::Panel, "preferences-panel-symbolic"),
            (Page::About, "help-about-symbolic"),
        ] {
            nav.insert().text(page.title()).icon(icon::from_name(icon_name)).data(page);
        }
        nav.activate_position(0);
        let prefs = saved();
        // Times here (the alarms') as COSMIC's clock writes them.
        crate::i18n::set_hours(crate::config::cosmic_clock().0);
        let has_desktop = !prefs.desktop_stacks.is_empty();
        let mut settings = Self {
            core,
            nav,
            city_input: prefs.weather_place.as_ref().map(|p| p.name.clone()).unwrap_or_default(),
            prefs,
            sub: None,
            scroll: widget::Id::unique(),
            drag: None,
            grip_at: iced::Point::ORIGIN,
            city_search: 0,
            places: Vec::new(),
            city_status: (false, CityStatus::Idle),
            more_input: String::new(),
            more_places: Vec::new(),
            clock_input: String::new(),
            clock_matches: Vec::new(),
            usage_status: None,
            usage_probing: false,
            usage_probes: 0,
            claude_setting_up: false,
            claude_setup_error: None,
            tile_drag: None,
            tile_over: None,
            custom: crate::config::load_custom(),
            custom_form: None,
            scripts: crate::config::load_scripts(),
            script_form: None,
            transfer: None,
            importing: None,
            search: String::new(),
            search_id: widget::Id::unique(),
            found: Vec::new(),
            card_category: CardCategory::Everyday,
            card_filter: String::new(),
            desktop_card_category: CardCategory::Everyday,
            desktop_card_filter: String::new(),
            copied: None,
            super_key: !crate::config::previewing() && crate::shortcut::super_key_enabled(),
            super_key_failed: false,
            taps: flourish::Taps::default(),
            orbiting: None,
            suggestions: Vec::new(),
            kdeconnect: false,
            tailscale_prefs: None,
            tailscale_hostname: String::new(),
            tailscale_busy: false,
            tailscale_error: None,
            git_roots_input: String::new(),
            uptime_name_input: String::new(),
            uptime_target_input: String::new(),
            backup_cmd_input: String::new(),
            ha_url_input: String::new(),
            ha_token_input: String::new(),
            ha_entities_input: String::new(),
            popup_layout_input: String::new(),
            previous_popup_layout: None,
            profile_save_popup: true,
            profile_save_desktop: has_desktop,
            calendars: Vec::new(),
            scene_form: None,
            displays: Vec::new(),
            panel_insets: Vec::new(),
            pin_target_output: None,
        };
        if let Some(card) = &flags.card {
            settings.open_card(card);
        }
        let title = window_title();
        settings.set_header_title(title.clone());
        let title_task = match settings.core.main_window_id() {
            Some(id) => settings.set_window_title(title, id),
            None => Task::none(),
        };
        settings.drafts();
        let probe_task = if settings.sub == Some(Sub::Card(Section::Usage)) {
            settings.probe_usage()
        } else if settings.sub == Some(Sub::Card(Section::Tailscale)) {
            read_tailscale_prefs()
        } else {
            Task::none()
        };
        let suggestions = Task::perform(Suggestion::installed(), |found| cosmic::Action::App(Message::Suggestions(found)));
        let kdeconnect = Task::perform(crate::phone::installed(), |found| cosmic::Action::App(Message::KdeConnect(found)));
        let displays = Task::perform(crate::displays::list(), |found| cosmic::Action::App(Message::Displays(found)));
        (settings, Task::batch([title_task, probe_task, suggestions, kdeconnect, displays, read_calendars()]))
    }

    /// The search, in the header as COSMIC Settings has it.
    fn header_start(&self) -> Vec<Element<'_, Message>> {
        vec![
            widget::search_input(T.search, self.search.as_str())
                .width(Length::Fixed(200.0))
                .id(self.search_id.clone())
                .on_input(Message::Search)
                .on_clear(Message::Search(String::new()))
                .into(),
        ]
    }

    /// Ctrl+F: into the search field.
    fn on_search(&mut self) -> app::Task<Message> {
        widget::text_input::focus(self.search_id.clone())
    }

    fn nav_model(&self) -> Option<&nav_bar::Model> {
        // A preview's screenshot is the page alone: the side may be under
        // another window, which mustn't end up in it.
        if crate::config::previewing() {
            return None;
        }
        Some(&self.nav)
    }

    fn on_nav_select(&mut self, id: nav_bar::Id) -> app::Task<Message> {
        self.end_search();
        self.nav.activate(id);
        self.sub = None;
        sync_script_form(self.sub, &mut self.script_form);
        self.drag = None;
        self.scroll_top()
    }

    /// Opened again while open: brought up, on the card's page if named.
    fn dbus_activation(&mut self, msg: cosmic::dbus_activation::Message) -> app::Task<Message> {
        let mut tasks = Vec::new();
        if let cosmic::dbus_activation::Details::ActivateAction { action, .. } = &msg.msg {
            self.end_search();
            self.open_card(action);
            sync_script_form(self.sub, &mut self.script_form);
            self.drag = None;
            tasks.push(self.scroll_top());
            if self.sub == Some(Sub::Card(Section::Usage)) {
                tasks.push(self.probe_usage());
            }
            if self.sub == Some(Sub::Card(Section::Tailscale)) {
                tasks.push(read_tailscale_prefs());
            }
        }
        if let Some(token) = msg.activation_token {
            tasks.push(cosmic::task::message(cosmic::Action::Cosmic(app::Action::Activate(token))));
        }
        Task::batch(tasks)
    }

    fn update(&mut self, message: Message) -> app::Task<Message> {
        match message {
            Message::Set(Change(change)) => self.change(|p| change(p)),
            Message::Reload => {
                let custom = std::mem::take(&mut self.prefs.custom);
                self.prefs = saved();
                self.prefs.custom = custom;
                self.custom = crate::config::load_custom();
                self.scripts = crate::config::load_scripts();
            }
            Message::TileDragStart(i) => {
                self.tile_drag = Some(i);
                self.tile_over = Some(i);
            }
            Message::TileDragOver(i) => {
                if self.tile_drag.is_some() {
                    self.tile_over = Some(i);
                }
            }
            // Only if still over this one (the next may have come first).
            Message::TileDragOut(i) => {
                if self.tile_over == Some(i) {
                    self.tile_over = None;
                }
            }
            Message::TileDragEnd => {
                if let (Some(from), Some(to)) = (self.tile_drag.take(), self.tile_over.take()) {
                    self.change(move |p| {
                        if from >= p.tiles.len() || to >= p.tiles.len() {
                            return;
                        }
                        if from == to {
                            // A click, not a drag: wide to small and back.
                            let tile = p.tiles[from];
                            match p.small.iter().position(|t| *t == tile) {
                                Some(at) => _ = p.small.remove(at),
                                None => p.small.push(tile),
                            }
                        } else {
                            let tile = p.tiles.remove(from);
                            p.tiles.insert(to, tile);
                        }
                    });
                }
            }
            Message::ShowTile(tile, on) => self.change(move |p| {
                p.tiles.retain(|t| *t != tile);
                if on {
                    p.tiles.push(tile);
                }
            }),
            Message::ResetTiles => self.change(|p| {
                p.tiles = Tile::DEFAULT.to_vec();
                p.small.clear();
            }),
            Message::EditCustom(id) => {
                self.custom = crate::config::load_custom();
                self.custom_form = Some(id.and_then(|id| self.custom.iter().find(|c| c.id == id).cloned()).unwrap_or_default());
            }
            Message::CustomForm(field, value) => {
                if let Some(form) = self.custom_form.as_mut() {
                    *field(form) = value;
                }
            }
            Message::CustomConfirm(on) => {
                if let Some(form) = self.custom_form.as_mut() {
                    form.confirm = on;
                }
            }
            Message::SaveCustom => {
                if let Some(form) = self.custom_form.take().filter(|f| !f.name.trim().is_empty() && !f.command.trim().is_empty()) {
                    self.change_custom(move |custom, p| match custom.iter_mut().find(|c| c.id == form.id && form.id != 0) {
                        Some(c) => *c = form,
                        None => {
                            let mut form = form;
                            form.id = custom.iter().map(|c| c.id).max().unwrap_or(0) + 1;
                            p.tiles.push(Tile::Custom(form.id));
                            custom.push(form);
                        }
                    });
                }
            }
            Message::DeleteCustom => {
                if let Some(form) = self.custom_form.take() {
                    self.change_custom(move |custom, p| {
                        custom.retain(|c| c.id != form.id);
                        p.tiles.retain(|t| *t != Tile::Custom(form.id));
                        p.small.retain(|t| *t != Tile::Custom(form.id));
                    });
                }
            }
            Message::CancelCustom => self.custom_form = None,
            // Opened on the Script cards subpage, from wherever.
            Message::EditScript(id) => {
                self.scripts = crate::config::load_scripts();
                self.script_form = Some(id.and_then(|id| self.scripts.iter().find(|c| c.id == id).cloned()).unwrap_or_default());
                if self.sub != Some(Sub::Scripts) {
                    self.sub = Some(Sub::Scripts);
                    self.drag = None;
                    return self.scroll_top();
                }
            }
            Message::ScriptForm(field, value) => {
                if let Some(form) = self.script_form.as_mut() {
                    *field(form) = value;
                }
            }
            Message::ScriptInterval(value) => {
                if let Some(form) = self.script_form.as_mut() {
                    // Digits only; at least five seconds when used (see `ScriptCard::every`).
                    let digits: String = value.chars().filter(char::is_ascii_digit).take(5).collect();
                    form.interval_secs = digits.parse().unwrap_or(0);
                }
            }
            Message::SaveScript => {
                if let Some(mut form) = self.script_form.take().filter(|f| !f.name.trim().is_empty() && !f.command.trim().is_empty()) {
                    form.interval_secs = form.interval_secs.max(5);
                    self.change_scripts(move |scripts, p| match scripts.iter_mut().find(|c| c.id == form.id && form.id != 0) {
                        Some(c) => *c = form,
                        None => {
                            let mut form = form;
                            form.id = scripts.iter().map(|c| c.id).max().unwrap_or(0) + 1;
                            p.sections.push(Section::Script(form.id));
                            scripts.push(form);
                        }
                    });
                }
            }
            Message::DeleteScript => {
                if let Some(form) = self.script_form.take() {
                    self.change_scripts(move |scripts, p| {
                        scripts.retain(|c| c.id != form.id);
                        p.sections.retain(|s| *s != Section::Script(form.id));
                        p.placement.retain(|(s, _)| *s != Section::Script(form.id));
                        // Off the desktop and saved popup layouts too: its id may be the next script's.
                        p.unpin_card(Section::Script(form.id));
                        crate::profiles::prune_script(&mut p.popup_layouts, form.id);
                    });
                }
            }
            Message::CancelScript => self.script_form = None,
            Message::Export => {
                let text = crate::config::export(&saved(), &crate::config::load_custom(), &crate::config::load_scripts());
                let write = async move {
                    use std::os::unix::fs::PermissionsExt;
                    use tokio::io::AsyncWriteExt;
                    let Some(path) = pick_file(true).await? else { return Ok(None) };
                    // With every command of the user's in it: theirs alone to read.
                    let mut file = tokio::fs::OpenOptions::new()
                        .write(true)
                        .create(true)
                        .truncate(true)
                        .mode(0o600)
                        .open(&path)
                        .await
                        .map_err(|err| err.to_string())?;
                    file.set_permissions(std::fs::Permissions::from_mode(0o600))
                        .await
                        .map_err(|err| err.to_string())?;
                    file.write_all(text.as_bytes()).await.map_err(|err| err.to_string())?;
                    file.flush().await.map_err(|err| err.to_string())?;
                    Ok(Some(file_shown(&path)))
                };
                return Task::perform(write, |written| cosmic::Action::App(Message::Exported(written)));
            }
            Message::Exported(written) => self.transfer = written.transpose(),
            Message::Import => {
                let read = async {
                    use tokio::io::AsyncReadExt;
                    const MAX_IMPORT_BYTES: u64 = 2 * 1024 * 1024;
                    let Some(path) = pick_file(false).await? else { return Ok(None) };
                    let file = tokio::fs::File::open(&path).await.map_err(|_| T.import_failed.to_string())?;
                    let meta = file.metadata().await.map_err(|_| T.import_failed.to_string())?;
                    if !meta.is_file() || meta.len() > MAX_IMPORT_BYTES {
                        return Err(T.import_failed.to_string());
                    }
                    let mut bytes = Vec::new();
                    file.take(MAX_IMPORT_BYTES + 1)
                        .read_to_end(&mut bytes)
                        .await
                        .map_err(|_| T.import_failed.to_string())?;
                    if bytes.len() as u64 > MAX_IMPORT_BYTES {
                        return Err(T.import_failed.to_string());
                    }
                    // Not text at all: no settings of Orbit's either.
                    let text = String::from_utf8(bytes).map_err(|_| T.import_failed.to_string())?;
                    Ok(Some((file_shown(&path), text)))
                };
                return Task::perform(read, |read| cosmic::Action::App(Message::Imported(read)));
            }
            // Read, nothing written yet: a file with commands waits for
            // the user to see them.
            Message::Imported(Ok(Some((file, text)))) => match crate::config::import(&text) {
                Ok((prefs, tiles, scripts)) => {
                    let commands = crate::config::commands(&prefs, &tiles, &scripts);
                    let straight = commands.is_empty();
                    self.transfer = None;
                    self.importing = Some(Importing { file, prefs, tiles, scripts, commands });
                    if straight {
                        return self.update(Message::ImportConfirm(true));
                    }
                }
                Err(err) => {
                    tracing::warn!("{file} doesn't import: {err}");
                    self.importing = None;
                    self.transfer = Some(Err(T.import_failed.to_string()));
                }
            },
            Message::ImportCancel => self.importing = None,
            Message::ImportConfirm(all) => {
                let Some(Importing { file, prefs, tiles, scripts, .. }) = self.importing.take() else { return Task::none() };
                match crate::config::replace(prefs, all.then_some((tiles.as_slice(), scripts.as_slice()))) {
                    // The window's own state: as saved now.
                    Ok(()) => {
                        self.transfer = Some(Ok(file));
                        self.custom_form = None;
                        self.script_form = None;
                        self.scene_form = None;
                        self.prefs = saved();
                        self.custom = crate::config::load_custom();
                        self.scripts = crate::config::load_scripts();
                        self.drafts();
                        self.city_input = self.prefs.weather_place.as_ref().map(|p| p.name.clone()).unwrap_or_default();
                    }
                    Err(err) => self.transfer = Some(Err(err)),
                }
            }
            Message::Imported(read) => self.transfer = read.err().map(Err),
            Message::CardCategory(cat) => {
                self.card_category = cat;
                self.card_filter.clear();
            }
            Message::CardFilter(text) => self.card_filter = text,
            Message::DesktopCardCategory(cat) => {
                self.desktop_card_category = cat;
                self.desktop_card_filter.clear();
            }
            Message::DesktopCardFilter(text) => self.desktop_card_filter = text,
            Message::Search(text) => {
                self.found = find(&text, &INDEX);
                self.search = text;
                return self.scroll_top();
            }
            Message::Found(at) => {
                let Some(&(_, _, page, sub)) = INDEX.get(at) else { return Task::none() };
                self.end_search();
                let side = self.nav.iter().find(|id| self.nav.data::<Page>(*id) == Some(&page));
                if let Some(id) = side {
                    self.nav.activate(id);
                }
                // The page under it as a click on its row opens it, with
                // what it reads then.
                self.sub = None;
                sync_script_form(self.sub, &mut self.script_form);
                self.drag = None;
                return match sub {
                    Some(sub) => self.update(Message::Sub(Some(sub))),
                    None => self.scroll_top(),
                };
            }
            Message::Suggestions(found) => self.suggestions = found,
            Message::KdeConnect(found) => self.kdeconnect = found,
            Message::Displays(found) => {
                self.panel_insets = found.iter().map(|d| (d.name.clone(), widgets::read_panel_insets(&d.name))).collect();
                self.displays = found;
                if self
                    .pin_target_output
                    .as_deref()
                    .is_none_or(|cur| !self.displays.iter().any(|d| d.enabled && d.name == cur))
                {
                    self.pin_target_output = crate::displays::primary(&self.displays).map(|d| d.name.clone());
                }
            }
            Message::Calendars(found) => self.calendars = found,
            Message::ShowCalendar(uid, on) => self.change(move |p| {
                p.hidden_calendars.retain(|u| *u != uid);
                if !on {
                    p.hidden_calendars.push(uid);
                }
            }),
            // Accounts added there show up here when the page opens again.
            Message::AddCalendar => crate::host::spawn("gnome-online-accounts-gtk", &[]),
            Message::AddSuggestion(s) => self.change_custom(move |custom, p| {
                let id = custom.iter().map(|c| c.id).max().unwrap_or(0) + 1;
                custom.push(Custom { id, name: s.name.to_string(), command: s.command.to_string(), icon: s.icon.to_string(), ..Default::default() });
                p.tiles.push(Tile::Custom(id));
            }),
            Message::EditScene(id) => {
                self.scene_form = Some(id.and_then(|id| self.prefs.scenes.iter().find(|s| s.id == id).cloned()).unwrap_or_default());
            }
            Message::SceneForm(form) => {
                if self.scene_form.is_some() {
                    self.scene_form = Some(form);
                }
            }
            Message::SaveScene => {
                if let Some(form) = self.scene_form.take().filter(|f| !f.name.trim().is_empty()) {
                    self.change_commands(move |p| match p.scenes.iter_mut().find(|s| s.id == form.id && form.id != 0) {
                        Some(s) => *s = form,
                        None => add_scene(p, form),
                    });
                }
            }
            Message::DeleteScene => {
                if let Some(form) = self.scene_form.take() {
                    // Its command with it: the next scene made may get its id.
                    self.change_commands(move |p| {
                        p.scenes.retain(|s| s.id != form.id);
                        p.tiles.retain(|t| *t != Tile::Scene(form.id));
                        p.small.retain(|t| *t != Tile::Scene(form.id));
                    });
                }
            }
            Message::CancelScene => self.scene_form = None,
            Message::AddScene(scene) => self.change(move |p| add_scene(p, scene)),
            Message::Sub(sub) => {
                if self.sub != sub {
                    self.sub = sub;
                    sync_script_form(self.sub, &mut self.script_form);
                    self.drag = None;
                    if sub == Some(Sub::Card(Section::Usage)) {
                        return Task::batch([self.scroll_top(), self.probe_usage()]);
                    }
                    // Accounts may have been added meanwhile.
                    if sub == Some(Sub::Card(Section::Calendar)) {
                        return Task::batch([self.scroll_top(), read_calendars()]);
                    }
                    if sub == Some(Sub::Card(Section::Tailscale)) {
                        return Task::batch([self.scroll_top(), read_tailscale_prefs()]);
                    }
                    return self.scroll_top();
                }
            }
            Message::City(city) => {
                self.city_input = city;
                return self.search_soon(false);
            }
            Message::MoreCity(city) => {
                self.more_input = city;
                return self.search_soon(true);
            }
            Message::SearchCity(more, search) => {
                let query = if more { &self.more_input } else { &self.city_input }.trim().to_string();
                if search != self.city_search || query.chars().count() < 2 {
                    if query.is_empty() {
                        if more { &mut self.more_places } else { &mut self.places }.clear();
                    }
                    return Task::none();
                }
                self.city_status = (more, CityStatus::Asking);
                let language = i18n::language();
                return Task::batch([
                    Task::perform(weather::search(query, language), move |places| cosmic::Action::App(Message::Places(more, search, places))),
                    Task::perform(tokio::time::sleep(std::time::Duration::from_millis(150)), move |()| {
                        cosmic::Action::App(Message::CitySpinner(more, search))
                    }),
                ]);
            }
            Message::CitySpinner(more, search) => {
                if search == self.city_search && self.city_status == (more, CityStatus::Asking) {
                    self.city_status = (more, CityStatus::Spinning);
                }
            }
            Message::Places(more, search, places) => {
                if search == self.city_search {
                    // Offline: the last matches stay, they still work.
                    let status = match &places {
                        None => CityStatus::Offline,
                        Some(places) if places.is_empty() => CityStatus::NoMatch,
                        Some(_) => CityStatus::Idle,
                    };
                    self.city_status = (more, status);
                    if let Some(places) = places {
                        *if more { &mut self.more_places } else { &mut self.places } = places;
                    }
                }
            }
            Message::AddPlace(place) => {
                self.more_input.clear();
                self.city_search += 1;
                self.city_status = (true, CityStatus::Idle);
                self.more_places.clear();
                self.change(|p| {
                    if p.weather_places.len() < MORE_PLACES && !p.weather_places.contains(&place) {
                        p.weather_places.push(place);
                    }
                });
            }
            Message::MoreSubmit => {
                if self.city_status(true) != CityStatus::Spinning
                    && let Some(place) = self.more_places.first().cloned()
                {
                    return self.update(Message::AddPlace(place));
                }
            }
            Message::PickPlace(place) => {
                self.city_input = place.name.clone();
                // A search still on its way shows no list under the city picked.
                self.city_search += 1;
                self.city_status = (false, CityStatus::Idle);
                self.places.clear();
                self.change(|p| p.weather_place = Some(place));
            }
            Message::CitySubmit => {
                // Enter takes the first match; an empty field, the time zone's city.
                if self.city_input.trim().is_empty() {
                    self.city_search += 1;
                    self.city_status = (false, CityStatus::Idle);
                    self.places.clear();
                    self.change(|p| p.weather_place = None);
                } else if self.city_status(false) != CityStatus::Spinning
                    && let Some(place) = self.places.first().cloned()
                {
                    return self.update(Message::PickPlace(place));
                }
            }
            Message::ClockInput(input) => {
                let wanted = input.trim().to_lowercase().replace(' ', "_");
                self.clock_matches = if wanted.len() < 2 {
                    Vec::new()
                } else {
                    jiff::tz::db()
                        .available()
                        .map(|name| name.as_str().to_string())
                        .filter(|name| name.contains('/') && name.to_lowercase().contains(&wanted))
                        .take(6)
                        .collect()
                };
                self.clock_input = input;
            }
            Message::AddClock(zone) => {
                self.clock_input.clear();
                self.clock_matches.clear();
                self.change(|p| {
                    if !p.clocks.contains(&zone) {
                        p.clocks.push(zone);
                    }
                });
            }
            Message::OpenUrl(url) => {
                crate::host::open_url(&url);
            }
            Message::GripAt(at) => self.grip_at = at,
            Message::DragStart(card, width) => {
                // Held where the grip was pressed: the grip is at the card's
                // left, in its middle.
                let grab = iced::Point::new(GRIP_X + self.grip_at.x, (CARD_H - GRIP_H) / 2.0 + self.grip_at.y);
                let grid = Grid::new(&self.prefs, width);
                let (column, index) = origin(&self.prefs, card);
                let at = iced::Point::new(grid.x(column) + grab.x, grid.y(index) + grab.y);
                self.drag = Some(CardDrag { card, grab, at: Some(at), width });
            }
            Message::DragMove(at, width) => {
                if let Some(drag) = &mut self.drag {
                    drag.at = at;
                    drag.width = width;
                }
            }
            Message::DragEnd => {
                // Let go where it was taken (a click), or outside: nothing moves.
                if let Some(drag) = self.drag.take()
                    && let Some((column, index)) = slot(&self.prefs, &drag)
                    && (column, index) != origin(&self.prefs, drag.card)
                {
                    self.change(|p| place_card(p, drag.card, column, index));
                }
            }
            Message::UsageProbe => return self.probe_usage(),
            Message::UsageProbed(probe, status) => {
                if probe == self.usage_probes {
                    self.usage_probing = false;
                    self.usage_status = Some(status);
                }
            }
            Message::TailscalePrefs(prefs) => {
                if let Some(p) = &prefs {
                    self.tailscale_hostname = p.hostname.clone();
                }
                self.tailscale_prefs = prefs;
            }
            Message::TailscaleSet(flag) => {
                if !self.tailscale_busy {
                    self.tailscale_busy = true;
                    self.tailscale_error = None;
                    return Task::perform(
                        async move {
                            let res = crate::tailscale::set_flag(flag).await;
                            let prefs = crate::tailscale::prefs().await;
                            (res, prefs)
                        },
                        |(res, prefs)| cosmic::Action::App(Message::TailscaleDone(res, prefs)),
                    );
                }
            }
            Message::TailscaleDone(res, prefs) => {
                self.tailscale_busy = false;
                self.tailscale_error = res.err();
                if let Some(p) = &prefs {
                    self.tailscale_hostname = p.hostname.clone();
                }
                self.tailscale_prefs = prefs;
            }
            Message::Draft(draft, text) => *draft(self) = text,
            Message::Keep(Kept::GitRoots) => {
                let roots = list(&self.git_roots_input);
                self.change_commands(|p| p.git_roots = roots);
            }
            Message::Keep(Kept::BackupCommand) => {
                let command = self.backup_cmd_input.trim().to_string();
                self.change_commands(|p| p.backup_custom_cmd = command);
            }
            Message::Keep(Kept::HomeAssistant) => {
                // The address and the token privately, before the settings
                // are saved: that tells the applet to read them again.
                crate::config::save_text(crate::config::HA_URL, &self.ha_url_input);
                crate::config::save_text(crate::config::HA_TOKEN, &self.ha_token_input);
                let entities = list(&self.ha_entities_input);
                self.change(|p| p.ha_entities = entities);
            }
            Message::UptimeAdd => {
                let target = self.uptime_target_input.trim().to_string();
                if !target.is_empty() {
                    let name = std::mem::take(&mut self.uptime_name_input).trim().to_string();
                    self.uptime_target_input.clear();
                    self.change_commands(|p| p.uptime_endpoints.push(crate::uptime::Endpoint { name, target }));
                }
            }
            Message::UptimeRemove(i) => {
                // The one shown there, wherever it is in what's saved now.
                if let Some(gone) = self.prefs.uptime_endpoints.get(i).cloned() {
                    self.change_commands(|p| p.uptime_endpoints.retain(|ep| *ep != gone));
                }
            }
            // Legacy Desktop-only widget profiles (also accessible on Page::Profiles).
            Message::WidgetProfileApply(name) => {
                crate::profiles::capture_previous_if_unsaved(&mut self.previous_popup_layout, &self.prefs, &self.prefs.popup_layouts);
                let scripts = self.scripts.clone();
                self.change(|p| _ = p.apply_widget_profile(&name, &scripts));
                if !self.prefs.desktop_stacks.is_empty() {
                    widgets::ensure_running(false);
                }
            }
            Message::WidgetProfileDelete(name) => self.change(|p| p.widget_profiles.retain(|profile| profile.name != name)),
            Message::PopupStarterApply(kind) => {
                crate::profiles::capture_previous_if_unsaved(&mut self.previous_popup_layout, &self.prefs, &self.prefs.popup_layouts);
                let preset = crate::profiles::starter(kind);
                let scripts = self.scripts.clone();
                self.change(|p| _ = crate::profiles::apply(p, &preset, &scripts));
            }
            Message::PopupLayoutSave => {
                let name = std::mem::take(&mut self.popup_layout_input);
                let (inc_popup, inc_desktop) = (self.profile_save_popup, self.profile_save_desktop);
                self.change(|p| {
                    let snap = p.clone();
                    _ = crate::profiles::save_scoped(&mut p.popup_layouts, &snap, &name, inc_popup, inc_desktop);
                });
            }
            Message::PopupLayoutApply(name) => {
                let Some(profile) = self.prefs.popup_layouts.iter().find(|p| p.name.eq_ignore_ascii_case(&name)).cloned() else {
                    return Task::none();
                };
                crate::profiles::capture_previous_if_unsaved(&mut self.previous_popup_layout, &self.prefs, &self.prefs.popup_layouts);
                let scripts = self.scripts.clone();
                self.change(|p| _ = crate::profiles::apply(p, &profile, &scripts));
                if !self.prefs.desktop_stacks.is_empty() {
                    widgets::ensure_running(false);
                }
            }
            Message::PopupLayoutDelete(name) => {
                self.change(|p| _ = crate::profiles::delete(&mut p.popup_layouts, &name));
            }
            Message::PopupLayoutRestore => {
                if let Some(prev) = self.previous_popup_layout.take() {
                    let scripts = self.scripts.clone();
                    self.change(|p| _ = crate::profiles::apply(p, &prev, &scripts));
                    if !self.prefs.desktop_stacks.is_empty() {
                        widgets::ensure_running(false);
                    }
                }
            }
            Message::ProfileScopePopup(on) => {
                if on || self.profile_save_desktop {
                    self.profile_save_popup = on;
                }
            }
            Message::ProfileScopeDesktop(on) => {
                if on || self.profile_save_popup {
                    self.profile_save_desktop = on;
                }
            }
            Message::SetupClaude => {
                if !self.claude_setting_up {
                    self.claude_setting_up = true;
                    self.claude_setup_error = None;
                    return Task::perform(usage::setup_claude(), |r| cosmic::Action::App(Message::ClaudeSetupDone(r)));
                }
            }
            Message::ClaudeSetupDone(res) => {
                self.claude_setting_up = false;
                match res {
                    Ok(()) => {
                        self.claude_setup_error = None;
                        // A look of after the setup, whatever one is on its way.
                        self.usage_probing = false;
                        return self.probe_usage();
                    }
                    Err(err) => self.claude_setup_error = Some(err),
                }
            }
            Message::Copy(text) => {
                self.copied = Some((text.clone(), std::time::Instant::now()));
                let back = Task::perform(tokio::time::sleep(flourish::COPIED), |()| cosmic::Action::App(Message::Frame));
                return Task::batch([iced::clipboard::write(text), back]);
            }
            Message::Moon => {
                let now = std::time::Instant::now();
                if self.taps.tap(now) && self.prefs.animate {
                    self.orbiting = Some(now);
                }
            }
            Message::Frame => {}
            Message::OpenShortcuts => crate::host::spawn("cosmic-settings", &["keyboard"]),
            Message::SuperKey(on) => {
                if crate::config::previewing() {
                    self.super_key = on;
                } else {
                    let set = crate::shortcut::set_super_key(on);
                    if let Err(err) = &set {
                        tracing::warn!("cannot set Super key shortcut: {err}");
                    }
                    // Said in the switch's line: it springs back otherwise without a word.
                    self.super_key_failed = set.is_err();
                    self.super_key = crate::shortcut::super_key_enabled();
                }
            }
            // Back at this window: COSMIC's settings may have given the key to something else.
            Message::SuperKeyRead if !crate::config::previewing() => self.super_key = crate::shortcut::super_key_enabled(),
            Message::SuperKeyRead => {}
            Message::OpenDesktopGrid => widgets::ensure_running(true),
            Message::SetPinTarget(target) => self.pin_target_output = target,
            Message::PinDesktop(section) => {
                let primary_name = crate::displays::primary(&self.displays).map(|d| d.name.clone());
                let target = self.pin_target_output.clone().or_else(|| primary_name.clone());
                let (scr, insets) = self.monitor_info(target.as_deref());
                self.change(|p| p.pin_card_on(section, target.clone(), primary_name.as_deref(), scr, insets));
                widgets::ensure_running(false);
            }
        }
        // The same for the last tile: back to the tiles, where it now is.
        if self.sub == Some(Sub::AddTiles) && self.hidden_tiles().is_empty() {
            self.sub = Some(Sub::Card(Section::Controls));
            return self.scroll_top();
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Message> {
        let focused = iced::event::listen_with(|event, _, _| matches!(event, iced::Event::Window(iced::window::Event::Focused)).then_some(Message::SuperKeyRead));
        let mut changes = Subscription::batch([crate::config::prefs_changes().map(|()| Message::Reload), focused]);
        // Esc ends a search, the field in focus (it takes the key) or not.
        if !self.search.is_empty() {
            let escape = iced::event::listen_with(|event, _, _| match event {
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape), .. }) => {
                    Some(Message::Search(String::new()))
                }
                _ => None,
            });
            changes = Subscription::batch([changes, escape]);
        }
        if self.orbiting.is_some_and(|at| at.elapsed() < flourish::ORBIT) {
            changes = Subscription::batch([changes, iced::time::every(std::time::Duration::from_millis(16)).map(|_| Message::Frame)]);
        }
        // A tile let go anywhere.
        if self.tile_drag.is_some() {
            let release = iced::event::listen_with(|event, _, _| match event {
                iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))
                | iced::Event::Touch(iced::touch::Event::FingerLifted { .. } | iced::touch::Event::FingerLost { .. }) => {
                    Some(Message::TileDragEnd)
                }
                _ => None,
            });
            return Subscription::batch([changes, release]);
        }
        if self.drag.is_none() {
            return changes;
        }
        // A card let go anywhere.
        let release = iced::event::listen_with(|event, _, _| match event {
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left))
            | iced::Event::Touch(iced::touch::Event::FingerLifted { .. } | iced::touch::Event::FingerLost { .. }) => {
                Some(Message::DragEnd)
            }
            _ => None,
        });
        Subscription::batch([changes, release])
    }

    fn view(&self) -> Element<'_, Message> {
        let column = widget::Column::new().spacing(12).max_width(800);
        // A page under this one (a card's, from Popup or from Panel for the
        // weather's place) has its own heading, with the way back.
        let column = match self.sub {
            // Searching: what's found, in the page's place.
            _ if !self.search.trim().is_empty() => column.push(self.search_results()),
            Some(sub) => column.push(self.sub_page(sub)),
            None => {
                let page = self.page();
                let body = match page {
                    Page::Popup => self.popup(),
                    Page::Desktop => self.desktop(),
                    Page::Profiles => self.profiles(),
                    Page::Panel => self.panel(),
                    Page::About => self.about(),
                };
                column.push(text::title3(page.title())).push(body)
            }
        };
        let page: Element<'_, Message> = widget::scrollable(widget::container(column).padding([16, 24, 32, 24]).center_x(Length::Fill))
            .id(self.scroll.clone())
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
        // ORBIT_PREVIEW: a magenta line around the page, to find the window by
        // in a screenshot of the whole screen and cut it out.
        if !crate::config::previewing() {
            return page;
        }
        widget::container(page)
            .padding(3)
            .class(cosmic::theme::Container::custom(|_| widget::container::Style {
                border: iced::Border { color: iced::Color::from_rgb(1.0, 0.0, 1.0), width: 3.0, ..Default::default() },
                ..Default::default()
            }))
            .into()
    }
}

/// "Orbit settings", as the popup's row names it, without its ellipsis.
/// Text to copy (a command, a snippet), in a box, with a Copy button.
fn copyable(code: String, copied: Option<&(String, std::time::Instant)>) -> Element<'static, Message> {
    let copy = flourish::copy_icon(copied, &code);
    let code_box = widget::container(text::caption(code.clone()).font(iced::Font::MONOSPACE))
        .padding([10, 12])
        .width(Length::Fill)
        .class(cosmic::theme::Container::custom(|theme| {
            let cosmic = theme.cosmic();
            let primary = cosmic.primary(theme.transparent);
            iced::widget::container::Style {
                background: Some(iced::Background::Color(primary.component.base.into())),
                text_color: Some(primary.on.into()),
                border: iced::Border {
                    color: cosmic.bg_divider().into(),
                    width: 1.0,
                    radius: cosmic.corner_radii.radius_s.into(),
                },
                ..Default::default()
            }
        }));
    widget::Row::new()
        .spacing(8)
        .align_y(Alignment::Center)
        .push(code_box)
        .push(tip(button::icon(icon::from_name(copy)).on_press(Message::Copy(code)), T.copy, widget::tooltip::Position::Top))
        .into()
}

// ---------------------------------------------------------------- search
//
// THE SEARCH'S INDEX. Every row of every page: its label, its description
// where it has one, the page at the side and the page under that. A row
// added to a page is added here too, under its page's heading.

/// A setting, for the search: (label, description, page, page under it).
type Setting = (&'static str, Option<&'static str>, Page, Option<Sub>);

static INDEX: std::sync::LazyLock<Vec<Setting>> = std::sync::LazyLock::new(|| {
    let card = |section| Some(Sub::Card(section));
    let (weather, calendar, usage) = (card(Section::Weather), card(Section::Calendar), card(Section::Usage));
    let mut index = vec![
        // ---- Desktop
        (T.desktop, Some(T.desktop_stacks), Page::Desktop, None),
        (T.desktop_editor, Some(T.desktop_editor_hint), Page::Desktop, None),
        (T.desktop_layer, Some(T.desktop_layer_hint), Page::Desktop, None),
        (T.desktop_spacing, Some(T.desktop_spacing_hint), Page::Desktop, None),
        (T.desktop_pin_cards, None, Page::Desktop, None),
        // ---- Profiles
        (T.profiles, Some(T.popup_layouts_hint), Page::Profiles, None),
        (T.popup_layouts, Some(T.popup_layouts_hint), Page::Profiles, None),
        (T.profiles_saved, None, Page::Profiles, None),
        (T.widget_profiles, None, Page::Profiles, None),
        // ---- Popup
        (T.columns, Some(T.columns_hint), Page::Popup, None),
        (T.islands, None, Page::Popup, None),
        (T.cards, Some(T.cards_drag_hint), Page::Popup, None),
        (T.cards_choose, None, Page::Popup, None),
        (T.add_cards, None, Page::Popup, None),
        // ---- Popup > Appearance & behavior
        (T.popup_appearance, Some(T.popup_appearance_hint), Page::Popup, Some(Sub::Appearance)),
        (T.layout, None, Page::Popup, Some(Sub::Appearance)),
        (T.animations, Some(T.animations_hint), Page::Popup, Some(Sub::Appearance)),
        (T.sounds, Some(T.sounds_hint), Page::Popup, Some(Sub::Appearance)),
        (T.entrance, None, Page::Popup, Some(Sub::Appearance)),
        (T.entrance_spring, None, Page::Popup, Some(Sub::Appearance)),
        (T.remember_open, Some(T.remember_open_hint), Page::Popup, Some(Sub::Appearance)),
        (T.dense, Some(T.dense_hint), Page::Popup, Some(Sub::Appearance)),
        (T.column_width, Some(T.column_width_hint), Page::Popup, Some(Sub::Appearance)),
        (T.compact_popup, Some(T.compact_popup_hint), Page::Popup, Some(Sub::Appearance)),
        // ---- Popup > Script cards
        (T.script_cards, Some(T.script_cards_hint), Page::Popup, Some(Sub::Scripts)),
        // ---- Popup > Tiles and sliders
        (T.tile_style, None, Page::Popup, Some(Sub::TileStyle)),
        (T.tiles, Some(T.edit_hint), Page::Popup, card(Section::Controls)),
        (T.add_tiles, None, Page::Popup, Some(Sub::AddTiles)),
        (T.your_tiles, Some(T.your_tiles_hint), Page::Popup, Some(Sub::YourTiles)),
        (T.scenes, Some(T.scenes_hint), Page::Popup, Some(Sub::Scenes)),
        // ---- Panel
        (T.clock, None, Page::Panel, None),
        (T.weather, Some(T.weather_panel_hint), Page::Panel, None),
        (T.pomodoro, Some(T.pomodoro_panel_hint), Page::Panel, None),
        (T.headphones_battery, Some(T.headphones_battery_hint), Page::Panel, None),
        (T.section_usage, Some(T.usage_panel_hint), Page::Panel, None),
        (T.next_meeting, Some(T.next_meeting_hint), Page::Panel, None),
        (T.meeting_ahead, None, Page::Panel, None),
        (T.desktop_hide_panel_info, Some(T.desktop_hide_panel_info_hint), Page::Panel, None),
        (T.clock_date, None, Page::Panel, None),
        (T.clock_weekday, None, Page::Panel, None),
        (T.clock_middle, None, Page::Panel, None),
        (T.clock_seconds, None, Page::Panel, None),
        (T.clock_zone, Some(T.clock_zone_hint), Page::Panel, None),
        (T.net_panel, None, Page::Panel, None),
        (T.battery_time_panel, None, Page::Panel, None),
        (T.calendar_week, None, Page::Panel, None),
        (T.panel_icons, Some(T.panel_icons_hint), Page::Panel, None),
        (T.panel_spacing, None, Page::Panel, None),
        (T.group_icons, Some(T.group_icons_hint), Page::Panel, None),
        (T.low_battery, Some(T.low_battery_hint), Page::Panel, None),
        (T.wifi_dropped, Some(T.wifi_dropped_hint), Page::Panel, None),
        (T.shown_for, None, Page::Panel, None),
        (T.meeting_notify, Some(T.meeting_notify_hint), Page::Panel, None),
        (T.keyboard_shortcut, Some(T.shortcut_command), Page::Panel, None),
        (T.super_key_orbit, Some(T.super_key_orbit_hint), Page::Panel, None),
        // ---- Weather card
        (T.city, None, Page::Popup, weather),
        (T.more_places, None, Page::Popup, weather),
        (T.units, None, Page::Popup, weather),
        (T.wind_ms, None, Page::Popup, weather),
        (T.weather_details, None, Page::Popup, weather),
        (T.feels_like, None, Page::Popup, weather),
        (T.wind, None, Page::Popup, weather),
        (T.humidity, None, Page::Popup, weather),
        (T.uv_index, None, Page::Popup, weather),
        (T.hourly, None, Page::Popup, weather),
        (T.days, None, Page::Popup, weather),
        (T.show_on_panel, None, Page::Popup, weather),
        (T.weather_alerts, None, Page::Popup, weather),
        (T.air_quality, None, Page::Popup, weather),
        (T.pollen, None, Page::Popup, weather),
        (T.pollen_alerts, None, Page::Popup, weather),
        (T.pollen_alert_from, None, Page::Popup, weather),
        (T.weather_charts, Some(T.weather_charts_hint), Page::Popup, Some(Sub::WeatherStyle)),
        (T.hours_look, None, Page::Popup, Some(Sub::WeatherStyle)),
        (T.hours, None, Page::Popup, Some(Sub::WeatherStyle)),
        (T.hour_measure, None, Page::Popup, Some(Sub::WeatherStyle)),
        (T.sun_times, None, Page::Popup, Some(Sub::WeatherStyle)),
        (T.bar_label, None, Page::Popup, Some(Sub::WeatherStyle)),
        (T.label_every, None, Page::Popup, Some(Sub::WeatherStyle)),
        (T.bar_temperatures, None, Page::Popup, Some(Sub::WeatherStyle)),
        (T.day_measure, None, Page::Popup, Some(Sub::WeatherStyle)),
        (T.now_dot, None, Page::Popup, Some(Sub::WeatherStyle)),
        (T.palette, None, Page::Popup, Some(Sub::WeatherStyle)),
        (T.decimals, None, Page::Popup, Some(Sub::WeatherStyle)),
        (T.animations, Some(T.scenery_hint), Page::Popup, Some(Sub::WeatherStyle)),
        // ---- Calendar card
        (T.calendar_layout, None, Page::Popup, calendar),
        (T.calendar_week, None, Page::Popup, calendar),
        (T.calendar_year_day, None, Page::Popup, calendar),
        (T.calendar_week_column, None, Page::Popup, calendar),
        (T.calendar_weekends, None, Page::Popup, calendar),
        (T.calendar_holidays, None, Page::Popup, calendar),
        (T.week_start, None, Page::Popup, calendar),
        (T.agenda_days, None, Page::Popup, calendar),
        (T.calendars, None, Page::Popup, calendar),
        (T.animations, Some(T.scenery_hint), Page::Popup, calendar),
        // ---- Clocks card
        (T.add_clock, None, Page::Popup, card(Section::Clocks)),
        // ---- Controls card (its tiles: see Tiles)
        // ---- Notifications card
        (T.muted_apps, Some(T.muted_apps_hint), Page::Popup, card(Section::Notifications)),
        // ---- Recent files card
        (T.recent_files_used, None, Page::Popup, card(Section::RecentFiles)),
        (T.recent_files_downloads, None, Page::Popup, card(Section::RecentFiles)),
        (T.recent_files_pictures, None, Page::Popup, card(Section::RecentFiles)),
        (T.recent_files_documents, None, Page::Popup, card(Section::RecentFiles)),
        (T.recent_files_desktop, None, Page::Popup, card(Section::RecentFiles)),
        (T.recent_files_limit, None, Page::Popup, card(Section::RecentFiles)),
        (T.recent_files_view, None, Page::Popup, card(Section::RecentFiles)),
        // ---- Clipboard / Git / Uptime / Backups / Home Assistant
        (T.clipboard_limit, None, Page::Popup, card(Section::Clipboard)),
        (T.git_roots, None, Page::Popup, card(Section::Git)),
        (T.uptime_endpoints, None, Page::Popup, card(Section::Uptime)),
        (T.backups_warn_days, None, Page::Popup, card(Section::Backups)),
        (T.backups_custom_cmd, None, Page::Popup, card(Section::Backups)),
        (T.ha_url, None, Page::Popup, card(Section::HomeAssistant)),
        (T.ha_entities, None, Page::Popup, card(Section::HomeAssistant)),
        // ---- Usage card
        (T.usage_show_card, None, Page::Popup, usage),
        (T.show_on_panel, None, Page::Popup, usage),
        (T.usage_panel_fullest, None, Page::Popup, usage),
        (T.usage_alerts, Some(T.usage_alerts_hint), Page::Popup, usage),
        (T.usage_pairs, None, Page::Popup, usage),
        (T.usage_left, None, Page::Popup, usage),
        (T.usage_pace, Some(T.usage_pace_hint), Page::Popup, usage),
        (T.usage_forecast, None, Page::Popup, usage),
        (T.usage_history, None, Page::Popup, usage),
        ("Claude Code", Some(T.usage_claude_hint), Page::Popup, usage),
        ("Codex", None, Page::Popup, usage),
        ("Antigravity", None, Page::Popup, usage),
        // ---- About
        (T.version, None, Page::About, None),
        (T.website, None, Page::About, None),
        (T.report_problem, None, Page::About, None),
        (T.help_translate, None, Page::About, None),
        (T.export_settings, Some(T.settings_file_hint), Page::About, None),
        (T.import_settings, Some(T.settings_file_hint), Page::About, None),
        (T.support, None, Page::About, None),
    ];
    // Each card with a page of its own, by its name.
    index.extend(Section::ALL.into_iter().filter(|s| has_settings(*s)).map(|s| (section_name(s), Some(section_hint(s)), Page::Popup, card(s))));
    index
});
// ------------------------------------------------------------ search ends

/// The settings that answer what's typed, by their places in `index`:
/// those with it anywhere in their name first, then those with it in
/// their description; whatever the case.
fn find(query: &str, index: &[Setting]) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let has = |text: &str| text.to_lowercase().contains(&query);
    let named = |at: &usize| has(index[*at].0);
    let (mut found, described): (Vec<usize>, Vec<usize>) = (0..index.len()).filter(|at| named(at) || index[*at].1.is_some_and(has)).partition(named);
    found.extend(described);
    found
}

/// A file picked in the desktop portal's chooser, to save the settings
/// into or to open: none if cancelled. From a Flatpak it's a path of the
/// document portal's, that one file the sandbox may read and write.
async fn pick_file(save: bool) -> Result<Option<std::path::PathBuf>, String> {
    use zbus::Variant;
    let (method, title) = if save { ("SaveFile", T.export_settings) } else { ("OpenFile", T.import_settings) };
    let title = title.trim_end_matches(['…', '.']);
    let options = |token: String| {
        let mut options = std::collections::HashMap::from([("handle_token", Variant::from(token))]);
        if save {
            options.insert("current_name", Variant::from("Orbit-settings.json"));
        }
        options
    };
    let picked = crate::bus::portal("org.freedesktop.portal.FileChooser", method, |token| ("", title, options(token))).await?;
    let uris = picked.and_then(|r| Vec::<String>::try_from(r.get("uris")?.try_clone().ok()?).ok()).unwrap_or_default();
    Ok(uris.first().and_then(|uri| url::Url::parse(uri).ok()?.to_file_path().ok()))
}

/// A picked file, as shown under the buttons: where it is; from a Flatpak
/// only its name (the document portal's path says nothing).
fn file_shown(path: &std::path::Path) -> String {
    match path.file_name() {
        Some(name) if crate::host::in_flatpak() => name.to_string_lossy().into_owned(),
        _ => path.display().to_string(),
    }
}

pub(crate) fn window_title() -> String {
    T.orbit_settings.trim_end_matches(['…', '.']).trim_end().to_string()
}

/// What switches a scene on by itself: each a row to change or remove,
/// and a pick of one more.
fn scene_triggers(form: &Scene) -> Element<'static, Message> {
    const MINUTES: [u8; 4] = [0, 15, 30, 45];
    const PERCENTS: [u8; 4] = [10, 15, 20, 30];
    // Each change sends the whole form, the trigger at `at` changed.
    let edit = |at: usize, f: fn(&mut Trigger, usize)| {
        let form = form.clone();
        move |i| {
            let mut s = form.clone();
            f(&mut s.triggers[at], i);
            Message::SceneForm(s)
        }
    };
    let mut column = widget::Column::new().spacing(8).push(text::body(T.switch_on_by_itself));
    for (at, trigger) in form.triggers.iter().enumerate() {
        let named = |row: widget::Row<'static, Message, cosmic::Theme>, label: &'static str, hint: &'static str, val: &str, ctor: fn(String) -> Trigger| {
            let f = form.clone();
            row.push(text::body(label).width(Length::Fill)).push(
                widget::text_input(hint, val.to_string())
                    .on_input(move |v| {
                        let mut s = f.clone();
                        s.triggers[at] = ctor(v);
                        Message::SceneForm(s)
                    })
                    .width(Length::Fixed(160.0)),
            )
        };
        let mut row = widget::Row::new().spacing(8).align_y(Alignment::Center);
        row = match trigger {
            Trigger::At { hour, minute } => row
                .push(text::body(T.trigger_time).width(Length::Fill))
                .push(widget::dropdown(
                    (0..24).map(|h| format!("{h:02}")).collect::<Vec<_>>(),
                    Some(*hour as usize),
                    edit(at, |t, i| {
                        if let Trigger::At { hour, .. } = t {
                            *hour = i as u8;
                        }
                    }),
                ))
                .push(widget::dropdown(
                    MINUTES.map(|m| format!("{m:02}")).to_vec(),
                    MINUTES.iter().position(|m| m == minute),
                    edit(at, |t, i| {
                        if let Trigger::At { minute, .. } = t {
                            *minute = MINUTES[i];
                        }
                    }),
                )),
            Trigger::BatteryBelow(percent) => row.push(text::body(T.trigger_battery).width(Length::Fill)).push(widget::dropdown(
                PERCENTS.map(|p| format!("{p}%")).to_vec(),
                PERCENTS.iter().position(|p| p == percent),
                edit(at, |t, i| *t = Trigger::BatteryBelow(PERCENTS[i])),
            )),
            Trigger::CameraOn => row.push(text::body(T.trigger_camera).width(Length::Fill)),
            Trigger::CameraOff => row.push(text::body(T.trigger_camera_off).width(Length::Fill)),
            Trigger::MeetingStarts => row.push(text::body(T.trigger_meeting).width(Length::Fill)),
            Trigger::MeetingEnds => row.push(text::body(T.trigger_meeting_ends).width(Length::Fill)),
            Trigger::PluggedIn => row.push(text::body(T.trigger_plugged_in).width(Length::Fill)),
            Trigger::Unplugged => row.push(text::body(T.trigger_unplugged).width(Length::Fill)),
            Trigger::WifiConnected(name) => named(row, T.trigger_wifi, T.wifi_name_hint, name, Trigger::WifiConnected),
            Trigger::MonitorConnected(name) => named(row, T.trigger_monitor_connected, "DP-1", name, Trigger::MonitorConnected),
            Trigger::MonitorDisconnected(name) => named(row, T.trigger_monitor_disconnected, "DP-1", name, Trigger::MonitorDisconnected),
            Trigger::BluetoothConnected(name) => named(row, T.trigger_bt_connected, "WH-1000XM5", name, Trigger::BluetoothConnected),
            Trigger::AppRunning(name) => named(row, T.trigger_app_running, "obs", name, Trigger::AppRunning),
        };
        let mut without = form.clone();
        without.triggers.remove(at);
        column = column.push(row.push(button::icon(icon::from_name("list-remove-symbolic")).on_press(Message::SceneForm(without))));
    }
    let add = {
        let form = form.clone();
        move |i: usize| {
            let mut s = form.clone();
            let chosen = match i {
                0 => Trigger::At { hour: 22, minute: 0 },
                1 => Trigger::CameraOn,
                2 => Trigger::CameraOff,
                3 => Trigger::MeetingStarts,
                4 => Trigger::MeetingEnds,
                5 => Trigger::BatteryBelow(20),
                6 => Trigger::PluggedIn,
                7 => Trigger::Unplugged,
                8 => Trigger::WifiConnected(String::new()),
                9 => Trigger::MonitorConnected(String::new()),
                10 => Trigger::MonitorDisconnected(String::new()),
                11 => Trigger::BluetoothConnected(String::new()),
                _ => Trigger::AppRunning(String::new()),
            };
            s.triggers.push(chosen);
            Message::SceneForm(s)
        }
    };
    let kinds = vec![
        T.trigger_time,
        T.trigger_camera,
        T.trigger_camera_off,
        T.trigger_meeting,
        T.trigger_meeting_ends,
        T.trigger_battery,
        T.trigger_plugged_in,
        T.trigger_unplugged,
        T.trigger_wifi,
        T.trigger_monitor_connected,
        T.trigger_monitor_disconnected,
        T.trigger_bt_connected,
        T.trigger_app_running,
    ];
    column.push(settings::item(T.add, widget::dropdown(kinds, None, add))).into()
}

/// A scene's choice from its dropdown: left as is, on, off.
fn leave_on_off(i: usize) -> Option<bool> {
    [None, Some(true), Some(false)][i.min(2)]
}

/// A new scene, with an id of its own, put on the popup. Ids come back
/// after a delete; harmless, as a scene's tile is worked out, not kept.
fn add_scene(p: &mut Prefs, mut scene: Scene) {
    scene.id = p.scenes.iter().map(|s| s.id).max().unwrap_or(0) + 1;
    p.tiles.push(Tile::Scene(scene.id));
    p.scenes.push(scene);
}

/// Scenes to start from: added only when picked.
fn suggested_scenes() -> [Scene; 3] {
    [
        Scene {
            name: T.meeting.into(),
            icon: SCENE_ICONS[1].into(),
            dnd: Some(true),
            mic_muted: Some(false),
            keep_awake: Some(true),
            ..Default::default()
        },
        Scene {
            name: T.night.into(),
            icon: SCENE_ICONS[2].into(),
            dark: Some(true),
            brightness: Some(0.3),
            volume: Some(0.3),
            ..Default::default()
        },
        Scene { name: T.focus.into(), icon: SCENE_ICONS[4].into(), dnd: Some(true), keep_awake: Some(true), ..Default::default() },
    ]
}

/// One of a few, from a dropdown: for more than fit side by side.
fn pick<V: Copy + PartialEq + Send + Sync + 'static>(
    options: Vec<(V, &'static str)>,
    now: V,
    apply: fn(&mut Prefs, V),
) -> Element<'static, Message> {
    let selected = options.iter().position(|(v, _)| *v == now);
    let (values, names): (Vec<V>, Vec<&'static str>) = options.into_iter().unzip();
    widget::dropdown(names, selected, move |i| {
        let v = values[i];
        set(move |p| apply(p, v))
    })
    .into()
}

/// One of a few, side by side: all of them in sight, one click to try each.
impl Settings {
    /// The calendars, each on or off on the card, its color beside it; and
    /// accounts to add more from.
    fn calendar_list(&self) -> Element<'_, Message> {
        let mut section = settings::section().title(T.calendars);
        for c in &self.calendars {
            let color = c.color.as_deref().and_then(color_of);
            let dot = widget::container(widget::space())
                .width(Length::Fixed(12.0))
                .height(Length::Fixed(12.0))
                .class(cosmic::theme::Container::custom(move |theme| widget::container::Style {
                    background: Some(color.unwrap_or_else(|| theme.cosmic().accent_color().into()).into()),
                    border: iced::Border { radius: 6.0.into(), ..Default::default() },
                    ..Default::default()
                }));
            let mut item = settings::item::builder(c.name.clone()).icon(dot);
            if !c.account.is_empty() {
                item = item.description(c.account.clone());
            }
            let shown = !self.prefs.hidden_calendars.contains(&c.uid);
            let uid = c.uid.clone();
            section = section.add(item.toggler(shown, move |on| Message::ShowCalendar(uid.clone(), on)));
        }
        if self.calendars.is_empty() {
            section = section.add(settings::item(T.no_calendar, widget::space()));
        }
        section
            .add(
                widget::Row::new()
                    .push(widget::space().width(Length::Fill))
                    .push(button::standard(T.add_accounts).leading_icon(icon::from_name("list-add-symbolic")).on_press(Message::AddCalendar)),
            )
            .into()
    }
}

fn read_calendars() -> app::Task<Message> {
    Task::perform(crate::calendar::calendars(), |found| cosmic::Action::App(Message::Calendars(found)))
}

/// Where a week can start: as the region does, or on a Monday, a Saturday
/// or a Sunday, named as the calendar's heads name them.
fn week_starts() -> Vec<(Option<u8>, &'static str)> {
    // 2024-01-01 was a Monday. Named once, kept for the window's life.
    static NAMES: std::sync::LazyLock<[&'static str; 3]> = std::sync::LazyLock::new(|| {
        [1, 6, 7].map(|day| &*Box::leak(crate::i18n::weekday_short(jiff::civil::date(2024, 1, day)).into_boxed_str()))
    });
    vec![(None, T.automatic), (Some(0), NAMES[0]), (Some(5), NAMES[1]), (Some(6), NAMES[2])]
}

/// "#rrggbb" as a color.
fn color_of(hex: &str) -> Option<iced::Color> {
    let n = u32::from_str_radix(hex.strip_prefix('#')?.get(..6)?, 16).ok()?;
    Some(iced::Color::from_rgb8((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

/// A card's moving picture: none, behind its head, or the whole card.
fn scenery(now: crate::config::Scenery, apply: fn(&mut Prefs, crate::config::Scenery)) -> Element<'static, Message> {
    use crate::config::Scenery;
    settings::section()
        .add(
            settings::item::builder(T.animations)
                .description(T.scenery_hint)
                .control(pick(vec![(Scenery::Off, T.off), (Scenery::Head, T.scenery_head), (Scenery::Card, T.scenery_card)], now, apply)),
        )
        .into()
}

fn segments<V: Copy + PartialEq + Send + Sync + 'static>(
    options: Vec<(V, &'static str)>,
    now: V,
    apply: fn(&mut Prefs, V),
) -> Element<'static, Message> {
    let mut row = widget::Row::new().spacing(2);
    for (v, name) in options {
        row = row.push(
            button::custom(text::body(name))
                .class(crate::style::segment(v == now))
                .padding([5, 14])
                .on_press(set(move |p| apply(p, v))),
        );
    }
    widget::container(row).padding(2).class(crate::style::segments()).into()
}

/// An entrance drawn: three cards (two columns of them for the one that
/// goes by column), and in the accent where each comes from.
#[derive(Clone, Copy, PartialEq)]
struct EntrancePicture(Entrance);

impl<M> iced::widget::canvas::Program<M, cosmic::Theme, iced::Renderer> for EntrancePicture {
    type State = ();

    fn draw(&self, _: &(), renderer: &iced::Renderer, theme: &cosmic::Theme, bounds: iced::Rectangle, _: iced::mouse::Cursor) -> Vec<iced::widget::canvas::Geometry> {
        use iced::{Point, widget::canvas::{Frame, Path}};
        let cosmic = theme.cosmic();
        let accent: iced::Color = cosmic.accent_color().into();
        let faint = iced::Color::from(cosmic.background(theme.transparent).on).scale_alpha(0.3);
        let mut frame = Frame::new(renderer, bounds.size());
        // The cards: 10 tall, 5 apart, in the middle.
        let wide = (bounds.width - 44.0).clamp(24.0, 72.0);
        let (left, top) = ((bounds.width - wide) / 2.0, 12.0);
        let (right, mid) = (left + wide, bounds.width / 2.0);
        let row = |i: usize| top + 5.0 + i as f32 * 15.0;
        let bar = |frame: &mut Frame, x: f32, i: usize, w: f32| {
            frame.fill(&Path::rounded_rectangle(Point::new(x, row(i) - 5.0), iced::Size::new(w, 10.0), 3.0.into()), faint);
        };
        let half = (wide - 5.0) / 2.0;
        for i in 0..3 {
            if self.0 == Entrance::Columns {
                bar(&mut frame, left, i, half);
                bar(&mut frame, right - half, i, half);
            } else {
                bar(&mut frame, left, i, wide);
            }
        }
        let arrow = |frame: &mut Frame, from: (f32, f32), to: (f32, f32)| {
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let len = dx.hypot(dy);
            // The head: 4.5 back from the tip, 3 to either side.
            let (ux, uy) = (dx / len, dy / len);
            let back = (to.0 - ux * 4.5, to.1 - uy * 4.5);
            let path = Path::new(|b| {
                b.move_to(Point::new(from.0, from.1));
                b.line_to(Point::new(to.0, to.1));
                b.move_to(Point::new(back.0 - uy * 3.0, back.1 + ux * 3.0));
                b.line_to(Point::new(to.0, to.1));
                b.line_to(Point::new(back.0 + uy * 3.0, back.1 - ux * 3.0));
            });
            frame.stroke(&path, crate::sky::stroke(accent, 2.0));
        };
        // One after another: each arrow a step along from the one before.
        let step = |i: usize| left + wide * (0.25 + 0.25 * i as f32);
        match self.0 {
            Entrance::Rise => (0..3).for_each(|i| arrow(&mut frame, (step(i), row(i) + 9.0), (step(i), row(i) - 3.0))),
            Entrance::Panel => {
                frame.fill(&Path::rounded_rectangle(Point::new(left - 12.0, 2.0), iced::Size::new(wide + 24.0, 4.0), 2.0.into()), faint);
                (0..3).for_each(|i| arrow(&mut frame, (step(i), row(i) - 9.0), (step(i), row(i) + 3.0)));
            }
            Entrance::Side => (0..3).for_each(|i| arrow(&mut frame, (right + 14.0, row(i)), (right - 6.0, row(i)))),
            Entrance::Zipper => (0..3).for_each(|i: usize| {
                if i.is_multiple_of(2) { arrow(&mut frame, (left - 14.0, row(i)), (left + 6.0, row(i))) } else { arrow(&mut frame, (right + 14.0, row(i)), (right - 6.0, row(i))) }
            }),
            Entrance::Diagonal => (0..3).for_each(|i| arrow(&mut frame, (right + 12.0, row(i) + 9.0), (right - 6.0, row(i) - 3.0))),
            // The second column behind the first.
            Entrance::Columns => {
                arrow(&mut frame, (left + half / 2.0, row(2) + 3.0), (left + half / 2.0, row(0) - 3.0));
                arrow(&mut frame, (right - half / 2.0, row(2) + 11.0), (right - half / 2.0, row(1) - 3.0));
            }
            Entrance::Whole => arrow(&mut frame, (mid, row(2) + 9.0), (mid, row(0) - 3.0)),
            Entrance::None => {}
        }
        vec![frame.into_geometry()]
    }
}

/// A little screen, its panel along the top and the popup where the layout
/// puts it, in the accent.
fn screen_picture(layout: Layout) -> Element<'static, Message> {
    let block = |accent: bool| {
        widget::container(widget::space()).width(Length::Fill).height(Length::Fill).class(cosmic::theme::Container::custom(
            move |theme| {
                let cosmic = theme.cosmic();
                let color: iced::Color = if accent {
                    cosmic.accent_color().into()
                } else {
                    iced::Color::from(cosmic.background(theme.transparent).on).scale_alpha(0.3)
                };
                iced::widget::container::Style {
                    background: Some(iced::Background::Color(color)),
                    border: iced::Border { radius: 3.0.into(), ..Default::default() },
                    ..Default::default()
                }
            },
        ))
    };
    let gap = || widget::space().width(Length::Fill).height(Length::Fill);
    let popup: Element<'static, Message> = match layout {
        Layout::Dropdown => widget::Row::new()
            .push(widget::container(gap()).width(Length::FillPortion(3)))
            .push(
                widget::Column::new()
                    .width(Length::FillPortion(2))
                    .push(widget::container(block(true)).height(Length::FillPortion(3)))
                    .push(widget::container(gap()).height(Length::FillPortion(2))),
            )
            .push(widget::space().width(Length::Fixed(6.0)))
            .into(),
        Layout::Side => widget::Row::new()
            .push(widget::container(gap()).width(Length::FillPortion(3)))
            .push(widget::container(block(true)).width(Length::FillPortion(2)))
            .into(),
        Layout::SideLeft => widget::Row::new()
            .push(widget::container(block(true)).width(Length::FillPortion(2)))
            .push(widget::container(gap()).width(Length::FillPortion(3)))
            .into(),
        Layout::Fullscreen => widget::container(block(true)).padding([0, 4, 4, 4]).into(),
    };
    let screen = widget::Column::new()
        .spacing(3)
        .push(widget::container(block(false)).height(Length::Fixed(5.0)))
        .push(popup);
    widget::container(screen)
        .padding(4)
        .width(Length::Fill)
        .height(Length::Fixed(72.0))
        .class(cosmic::theme::Container::custom(|theme| {
            let cosmic = theme.cosmic();
            iced::widget::container::Style {
                background: Some(iced::Background::Color(cosmic.background(theme.transparent).base.into())),
                border: iced::Border { color: cosmic.bg_divider().into(), width: 1.0, radius: cosmic.corner_radii.radius_s.into() },
                ..Default::default()
            }
        }))
        .into()
}

/// A row that opens a page under this one: its sign, its name, what is
/// there now, and the arrow, as COSMIC Settings' rows to its sub-pages.
fn go_next<'a>(title: &'a str, description: Option<String>, icon_name: &'static str, sub: Sub) -> widget::list::ListButton<'a, Message> {
    let mut item = settings::item::builder(title).icon(icon::from_name(icon_name).size(20));
    if let Some(description) = description {
        item = item.description(description);
    }
    widget::list::button(item.control(icon::from_name("go-next-symbolic").size(16))).on_press(Message::Sub(Some(sub)))
}

fn switch(on: bool, apply: fn(&mut Prefs, bool)) -> Element<'static, Message> {
    widget::toggler(on).on_toggle(move |on| set(move |p| apply(p, on))).into()
}

fn tip<'a>(
    content: impl Into<Element<'a, Message>>,
    hint: impl Into<std::borrow::Cow<'a, str>> + 'a,
    position: widget::tooltip::Position,
) -> Element<'a, Message> {
    widget::tooltip(content, text::caption(hint), position)
        .delay(std::time::Duration::from_millis(500))
        .into()
}

/// The cards in a column, but for one.
fn others(p: &Prefs, card: Section, column: usize) -> Vec<Section> {
    p.sections.iter().copied().filter(|s| *s != card && p.column(*s) == column).collect()
}

/// A card's column and its place in it.
fn origin(p: &Prefs, card: Section) -> (usize, usize) {
    let column = p.column(card);
    let index = p.sections.iter().filter(|s| p.column(**s) == column).position(|s| *s == card);
    (column, index.unwrap_or(0))
}

/// Where a card being moved would land: the column under its middle, and
/// the place among the others there that its middle is nearest. None while
/// it's outside the preview.
fn slot(p: &Prefs, drag: &CardDrag) -> Option<(usize, usize)> {
    let at = drag.at?;
    let grid = Grid::new(p, drag.width);
    let mid_x = at.x - drag.grab.x + grid.column / 2.0;
    let mid_y = at.y - drag.grab.y + CARD_H / 2.0;
    let column = ((mid_x - FRAME_PAD + grid.gap_x / 2.0) / (grid.column + grid.gap_x)).floor();
    let column = column.clamp(0.0, (grid.columns - 1) as f32) as usize;
    let len = others(p, drag.card, column).len();
    let index = ((mid_y - FRAME_PAD + grid.gap_y / 2.0) / (CARD_H + grid.gap_y)).floor();
    Some((column, index.clamp(0.0, len as f32) as usize))
}

/// A card put in a column, before the one at `index` there (past the end:
/// after the last).
fn place_card(p: &mut Prefs, card: Section, column: usize, index: usize) {
    if !p.sections.contains(&card) {
        return;
    }
    let others = others(p, card, column);
    p.sections.retain(|s| *s != card);
    let at = match others.get(index) {
        Some(next) => p.sections.iter().position(|s| s == next),
        None => others.last().and_then(|last| p.sections.iter().position(|s| s == last)).map(|i| i + 1),
    };
    match at {
        Some(i) => p.sections.insert(i, card),
        None => p.sections.push(card),
    }
    // Only put somewhere when there is more than one column to be in.
    if p.columns() > 1 && p.column(card) != column {
        p.placement.retain(|(s, _)| *s != card);
        p.placement.push((card, column as u8));
    }
}

/// The handle a card in the layout preview is moved by.
fn card_grip<'a>() -> Element<'a, Message> {
    let grip = widget::container(icon::from_name("grip-lines-symbolic").size(14)).class(cosmic::theme::Container::custom(move |theme| {
        let on: iced::Color = theme.cosmic().primary(theme.transparent).on.into();
        iced::widget::container::Style { icon_color: Some(on.scale_alpha(0.45)), ..Default::default() }
    }));
    widget::container(grip).padding([8, 6]).height(Length::Fixed(GRIP_H)).into()
}

/// A card's icon and name, with the arrow to its settings if it has some.
fn card_label<'a>(section: Section, name: String, arrow: bool) -> Element<'a, Message> {
    let row = widget::Row::new()
        .spacing(8)
        .align_y(Alignment::Center)
        .push(icon::icon(section_icon_handle(section)).size(16))
        .push(widget::container(text::body(name).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true));
    if arrow { row.push(icon::from_name("go-next-symbolic").size(16)).into() } else { row.into() }
}

/// What a card's row opens: its page, or a script card's form.
fn card_opens(section: Section) -> Option<Message> {
    match section {
        Section::Script(id) => Some(Message::EditScript(Some(id))),
        _ => has_settings(section).then_some(Message::Sub(Some(Sub::Card(section)))),
    }
}

/// Where the status line's hide button would be.
fn always_shown<'a>() -> Element<'a, Message> {
    widget::container(text::caption(T.always_shown))
        .padding([0, 8])
        .class(cosmic::theme::Container::custom(|theme| {
            let on: iced::Color = theme.cosmic().primary(theme.transparent).on.into();
            iced::widget::container::Style { text_color: Some(on.scale_alpha(0.6)), ..Default::default() }
        }))
        .into()
}

/// A card in the layout preview, around what's on it. Held: with a shadow
/// under it.
fn card_frame<'a>(head: impl Into<Element<'a, Message>>, width: Length, islands: bool, alpha: f32, held: bool) -> Element<'a, Message> {
    widget::container(head)
        .padding([4, 6, 4, GRIP_X as u16])
        .width(width)
        .height(Length::Fixed(CARD_H))
        .align_y(Alignment::Center)
        .class(cosmic::theme::Container::custom(move |theme| {
            let cosmic = theme.cosmic();
            let primary = cosmic.primary(theme.transparent);
            let base: iced::Color = if islands || held { primary.base.into() } else { primary.component.base.into() };
            iced::widget::container::Style {
                background: Some(base.scale_alpha(alpha).into()),
                text_color: Some(primary.on.into()),
                icon_color: Some(primary.on.into()),
                border: iced::Border {
                    color: if held { cosmic.accent_color().into() } else { iced::Color::TRANSPARENT },
                    width: if held { 1.0 } else { 0.0 },
                    radius: cosmic.corner_radii.radius_m.into(),
                },
                shadow: if held {
                    iced::Shadow { color: iced::Color::BLACK.scale_alpha(0.35), offset: iced::Vector::new(0.0, 4.0), blur_radius: 12.0 }
                } else {
                    iced::Shadow::default()
                },
                ..Default::default()
            }
        }))
        .into()
}

/// Where a card being moved would land, outlined.
fn landing_gap<'a>() -> Element<'a, Message> {
    widget::container(widget::space())
        .width(Length::Fill)
        .height(Length::Fixed(CARD_H))
        .class(cosmic::theme::Container::custom(|theme| {
            let cosmic = theme.cosmic();
            let accent: iced::Color = cosmic.accent_color().into();
            iced::widget::container::Style {
                background: Some(accent.scale_alpha(0.08).into()),
                border: iced::Border { color: accent, width: 2.0, radius: cosmic.corner_radii.radius_m.into() },
                ..Default::default()
            }
        }))
        .into()
}

/// A column with no cards, outlined: somewhere to put one.
fn empty_column<'a>() -> Element<'a, Message> {
    widget::container(widget::space())
        .width(Length::Fill)
        .height(Length::Fixed(EMPTY_H))
        .class(cosmic::theme::Container::custom(|theme| {
            let cosmic = theme.cosmic();
            iced::widget::container::Style {
                border: iced::Border { color: cosmic.bg_divider().into(), width: 1.0, radius: cosmic.corner_radii.radius_m.into() },
                ..Default::default()
            }
        }))
        .into()
}

fn show(section: Section, on: bool) -> Message {
    set(move |p| {
        p.sections.retain(|s| *s != section);
        if on {
            p.sections.push(section);
        }
    })
}

/// Which group of cards is shown in the Popup card picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardCategory {
    Everyday,
    Focus,
    System,
    All,
}

/// Which category a toggleable built-in card belongs to (`Status` is always shown).
fn card_category(section: Section) -> Option<CardCategory> {
    match section {
        Section::Status | Section::Script(_) => None,
        Section::Controls
        | Section::Calendar
        | Section::Weather
        | Section::Notifications
        | Section::Island
        | Section::Audio
        | Section::RecentFiles
        | Section::Clipboard
        | Section::Windows
        | Section::Phone => Some(CardCategory::Everyday),
        Section::Tasks | Section::Notes | Section::Habits | Section::Clocks => Some(CardCategory::Focus),
        Section::System
        | Section::Usage
        | Section::Docker
        | Section::Services
        | Section::Ssh
        | Section::Ports
        | Section::Vms
        | Section::Tailscale
        | Section::Git
        | Section::Uptime
        | Section::Backups
        | Section::HomeAssistant => Some(CardCategory::System),
    }
}

/// Toggleable built-in cards visible for the active category or search filter.
/// A non-empty query searches across all categories by card name or description.
fn matching_cards(category: CardCategory, query: &str, kdeconnect: bool, active: &[Section]) -> Vec<Section> {
    let needle = query.trim().to_lowercase();
    Section::ALL
        .into_iter()
        .filter(|&section| {
            let Some(cat) = card_category(section) else { return false };
            if section == Section::Phone && !kdeconnect && !active.contains(&Section::Phone) {
                return false;
            }
            if needle.is_empty() {
                category == CardCategory::All || cat == category
            } else {
                section_name(section).to_lowercase().contains(&needle)
                    || section_hint(section).to_lowercase().contains(&needle)
            }
        })
        .collect()
}

/// Built-in cards available to pin to the Desktop for the active category or search filter.
/// Unlike Popup, `Section::Status` can be pinned to the Desktop and appears under Everyday / All.
fn matching_desktop_cards(category: CardCategory, query: &str, kdeconnect: bool, active: &[Section]) -> Vec<Section> {
    let needle = query.trim().to_lowercase();
    Section::ALL
        .into_iter()
        .filter(|&section| {
            let cat = if section == Section::Status {
                CardCategory::Everyday
            } else {
                let Some(c) = card_category(section) else { return false };
                c
            };
            if section == Section::Phone && !kdeconnect && !active.contains(&Section::Phone) {
                return false;
            }
            if needle.is_empty() {
                category == CardCategory::All || cat == category
            } else {
                section_name(section).to_lowercase().contains(&needle)
                    || section_hint(section).to_lowercase().contains(&needle)
            }
        })
        .collect()
}

/// Clears any in-progress script edit form when navigating away from `Sub::Scripts`.
fn sync_script_form(sub: Option<Sub>, script_form: &mut Option<ScriptCard>) {
    if sub != Some(Sub::Scripts) {
        *script_form = None;
    }
}

/// Whether a user script card appears for the active category or search filter.
fn script_matches(script: &ScriptCard, category: CardCategory, query: &str) -> bool {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        matches!(category, CardCategory::System | CardCategory::All)
    } else {
        script.name.to_lowercase().contains(&needle) || script.command.to_lowercase().contains(&needle)
    }
}

/// What a card shows, for one not on the popup yet.
fn section_hint(section: Section) -> &'static str {
    match section {
        Section::Status => T.always_shown,
        Section::Controls => T.card_controls_hint,
        Section::Calendar => T.card_calendar_hint,
        Section::Weather => T.card_weather_hint,
        Section::Notifications => T.card_notifications_hint,
        Section::Island => T.card_island_hint,
        Section::Audio => T.card_audio_hint,
        Section::System => T.card_system_hint,
        Section::Tasks => T.card_tasks_hint,
        Section::Clocks => T.clocks_hint,
        Section::Notes => T.card_notes_hint,
        Section::Docker => T.card_docker_hint,
        Section::Services => T.card_services_hint,
        Section::Usage => T.card_usage_hint,
        Section::Ssh => T.card_ssh_hint,
        Section::Ports => T.card_ports_hint,
        Section::Vms => T.card_vms_hint,
        Section::Phone => T.card_phone_hint,
        Section::Tailscale => T.card_tailscale_hint,
        Section::Clipboard => T.card_clipboard_hint,
        Section::Git => T.card_git_hint,
        Section::Uptime => T.card_uptime_hint,
        Section::Backups => T.card_backups_hint,
        Section::HomeAssistant => T.card_ha_hint,
        Section::Habits => T.card_habits_hint,
        Section::Windows => T.card_windows_hint,
        Section::RecentFiles => T.card_recent_files_hint,
        Section::Script(_) => T.script_cards_hint,
    }
}

impl Settings {
    /// The Tailscale card's settings, read from the host daemon.
    fn tailscale_settings(&self) -> Vec<Element<'_, Message>> {
        use crate::tailscale::NetfilterMode;

        let Some(p) = &self.tailscale_prefs else {
            return vec![text::caption(T.tailscale_unavailable).into()];
        };
        let busy = self.tailscale_busy;
        let toggle = |on: bool, flag: &'static str| -> Element<'_, Message> {
            widget::toggler(on)
                .on_toggle_maybe((!busy).then_some(move |v| Message::TailscaleSet(format!("{flag}={v}"))))
                .into()
        };

        let mut sections: Vec<Element<'_, Message>> = Vec::new();
        if let Some(err) = &self.tailscale_error {
            sections.push(
                widget::container(text::caption(err.as_str()))
                    .class(cosmic::theme::Container::custom(|theme| iced::widget::container::Style {
                        text_color: Some(theme.cosmic().destructive_color().into()),
                        ..Default::default()
                    }))
                    .into(),
            );
        }

        // Tailscale
        let hostname_dirty = self.tailscale_hostname.trim() != p.hostname;
        let save_hostname = format!("--hostname={}", self.tailscale_hostname.trim());
        let hostname_control = widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(
                widget::text_input("", self.tailscale_hostname.as_str())
                    .width(Length::Fixed(200.0))
                    .on_input(|text| Message::Draft(|s| &mut s.tailscale_hostname, text))
                    .on_submit_maybe((!busy && hostname_dirty).then_some(|v: String| Message::TailscaleSet(format!("--hostname={}", v.trim())))),
            )
            .push(
                button::standard(T.save)
                    .on_press_maybe((!busy && hostname_dirty).then_some(Message::TailscaleSet(save_hostname))),
            );
        sections.push(
            settings::section()
                .title(section_name(Section::Tailscale))
                .add(settings::item::builder(T.tailscale_hostname).flex_control(hostname_control))
                .add(settings::item(T.tailscale_ssh, toggle(p.run_ssh, "--ssh")))
                .add(settings::item(T.tailscale_shields_up, toggle(p.shields_up, "--shields-up")))
                .add(settings::item(T.tailscale_accept_dns, toggle(p.accept_dns, "--accept-dns")))
                .into(),
        );

        // Routing & Firewall
        let nf_buttons = [
            (NetfilterMode::Off, T.off),
            (NetfilterMode::NoDivert, T.tailscale_netfilter_nodivert),
            (NetfilterMode::On, T.on),
        ]
        .into_iter()
        .fold(widget::Row::new().spacing(4), |row, (mode, label)| {
            let active = p.netfilter_mode == mode;
            let msg = (!busy && !active)
                .then(|| Message::TailscaleSet(format!("--netfilter-mode={}", mode.as_flag())));
            let btn = if active {
                button::suggested(label).on_press_maybe(msg)
            } else {
                button::standard(label).on_press_maybe(msg)
            };
            row.push(btn)
        });
        sections.push(
            settings::section()
                .title(T.tailscale_routing)
                .add(settings::item(T.tailscale_accept_routes, toggle(p.accept_routes, "--accept-routes")))
                .add(settings::item(T.tailscale_allow_lan, toggle(p.allow_lan_access, "--exit-node-allow-lan-access")))
                .add(settings::item(T.tailscale_stateful_filtering, toggle(p.stateful_filtering, "--stateful-filtering")))
                .add(settings::item::builder(T.tailscale_netfilter_mode).flex_control(nf_buttons))
                .add(settings::item(T.tailscale_advertise_connector, toggle(p.advertise_connector, "--advertise-connector")))
                .into(),
        );

        // Management
        sections.push(
            settings::section()
                .title(T.tailscale_management)
                .add(settings::item(T.tailscale_report_posture, toggle(p.report_posture, "--report-posture")))
                .add(settings::item(T.tailscale_webclient, toggle(p.webclient, "--webclient")))
                .add(settings::item(T.tailscale_update_check, toggle(p.update_check, "--update-check")))
                .add(settings::item(T.tailscale_auto_update, toggle(p.auto_update, "--auto-update")))
                .into(),
        );

        sections
    }
}

/// A number with a button to each side of it.
fn stepper(value: impl ToString, less: Message, more: Message) -> Element<'static, Message> {
    widget::Row::new()
        .spacing(6)
        .align_y(Alignment::Center)
        .push(button::icon(icon::from_name("list-remove-symbolic")).on_press(less))
        .push(text::body(value.to_string()))
        .push(button::icon(icon::from_name("list-add-symbolic")).on_press(more))
        .into()
}

fn read_tailscale_prefs() -> app::Task<Message> {
    Task::perform(crate::tailscale::prefs(), |prefs| cosmic::Action::App(Message::TailscalePrefs(prefs)))
}

fn has_settings(section: Section) -> bool {
    matches!(
        section,
        Section::Weather
            | Section::Calendar
            | Section::Clocks
            | Section::Controls
            | Section::Usage
            | Section::Notifications
            | Section::Tailscale
            | Section::Clipboard
            | Section::Git
            | Section::Uptime
            | Section::Backups
            | Section::HomeAssistant
            | Section::RecentFiles
    )
}

/// The card's sign in the layout.
pub(crate) fn section_icon(section: Section) -> &'static str {
    match section {
        Section::Status => "system-shutdown-symbolic",
        Section::Controls => "view-grid-symbolic",
        Section::Calendar => "x-office-calendar-symbolic",
        Section::Weather => "weather-few-clouds-symbolic",
        Section::Notifications => "preferences-system-notifications-symbolic",
        Section::Island => "media-playback-start-symbolic",
        Section::Audio => "audio-volume-high-symbolic",
        Section::System => "utilities-system-monitor-symbolic",
        Section::Tasks => "checkbox-checked-symbolic",
        Section::Clocks => "preferences-system-time-symbolic",
        Section::Notes => "accessories-text-editor-symbolic",
        Section::Docker => "package-x-generic-symbolic",
        Section::Services => "system-run-symbolic",
        Section::Usage => "dialog-information-symbolic",
        Section::Ssh => "utilities-terminal-symbolic",
        Section::Ports => "network-wired-symbolic",
        Section::Vms => "computer-symbolic",
        Section::Phone => "phone-symbolic",
        Section::Tailscale => "network-vpn-symbolic",
        Section::Clipboard => "edit-paste-symbolic",
        Section::Git => "utilities-terminal-symbolic",
        Section::Uptime => "network-server-symbolic",
        Section::Backups => "drive-harddisk-system-symbolic",
        Section::HomeAssistant => "go-home-symbolic",
        Section::Habits => "emblem-ok-symbolic",
        Section::Windows => "focus-windows-symbolic",
        Section::RecentFiles => "document-open-recent-symbolic",
        Section::Script(_) => "utilities-terminal-symbolic",
    }
}

/// The card's icon handle, using Orbit's own symbolic SVGs where themes lack one.
pub(crate) fn section_icon_handle(section: Section) -> icon::Handle {
    match section {
        Section::Git => crate::icons::git(),
        _ => icon::from_name(section_icon(section)).handle(),
    }
}

fn measures(list: &[Measure]) -> Vec<(Measure, &'static str)> {
    list.iter().map(|&m| (m, measure_name(m))).collect()
}

fn measure_name(measure: Measure) -> &'static str {
    match measure {
        Measure::Off => T.off,
        Measure::Temperature => T.measure_temperature,
        Measure::Chance => T.measure_chance,
        Measure::Amount => T.measure_amount,
        Measure::Wind => T.wind,
        Measure::Humidity => T.humidity,
        Measure::Uv => T.uv_index,
    }
}

fn detail_name(detail: Detail) -> &'static str {
    match detail {
        Detail::FeelsLike => T.feels_like,
        Detail::Wind => T.wind,
        Detail::Humidity => T.humidity,
        Detail::Uv => T.uv_index,
        Detail::Sun => T.sun_times,
    }
}

/// Opens the window from the applet: Orbit again, in a process of its own.
pub fn open(card: Option<&str>) {
    let exe = match std::env::current_exe() {
        // Reinstalled while running: the new one, where the old one was.
        Ok(exe) => std::path::PathBuf::from(exe.to_string_lossy().trim_end_matches(" (deleted)")),
        Err(err) => return tracing::warn!("cannot find Orbit to open its settings: {err}"),
    };
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--settings")
        .args(card)
        // The panel's connection is the applet's; the window gets the desktop's.
        .env_remove("WAYLAND_SOCKET")
        .env_remove("X_PRIVILEGED_WAYLAND_SOCKET")
        .env_remove("XDG_ACTIVATION_TOKEN")
        .env_remove("DESKTOP_STARTUP_ID");
    if crate::FORCED_TINY_SKIA.load(std::sync::atomic::Ordering::Relaxed) {
        cmd.env_remove("ICED_BACKEND");
    }
    let result = cmd.spawn();
    match result {
        // Reaped by a thread, not left a zombie.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(err) => tracing::warn!("cannot open the settings: {err}"),
    }
}


/// A place search's field, with a spinner in it while the search is slow.
fn searching<'a>(input: widget::TextInput<'a, Message>, spinning: bool) -> Element<'a, Message> {
    if spinning { input.trailing_icon(widget::progress_bar::indeterminate_circular().size(16.0).into()).into() } else { input.into() }
}

/// Under a place search: nothing found, or no answer at all.
fn search_note<'a>(status: CityStatus) -> Option<Element<'a, Message>> {
    let note = match status {
        CityStatus::NoMatch => T.city_none,
        CityStatus::Offline => T.city_offline,
        _ => return None,
    };
    Some(widget::container(text::caption(note)).padding([6, 10]).into())
}

#[cfg(test)]
mod smoke;

#[cfg(test)]
mod tests {
    use super::*;

    fn prefs(sections: &[Section], columns: u8) -> Prefs {
        Prefs { sections: sections.to_vec(), columns: Some(columns), placement: Vec::new(), ..Prefs::default() }
    }

    #[test]
    fn settings_are_found_by_name_then_by_description() {
        let index: [Setting; 4] = [
            ("Sounds", Some("A soft click on a tile"), Page::Popup, None),
            ("Tile style", None, Page::Popup, Some(Sub::TileStyle)),
            ("Hangok", Some("Halk KATTANÁS"), Page::Popup, None),
            ("Clock", None, Page::Panel, Some(Sub::Card(Section::Clocks))),
        ];
        // In the name first, then in the description; whatever the case.
        assert_eq!(find("tile", &index), [1, 0]);
        assert_eq!(find("  CLICK ", &index), [0]);
        assert_eq!(find("kattanás", &index), [2]);
        assert_eq!(find("lock", &index), [3]);
        assert!(find("moon", &index).is_empty());
        // Nothing typed finds nothing: the page stays.
        assert!(find("  ", &index).is_empty());
    }

    /// The index sends to pages there are.
    #[test]
    fn found_settings_have_a_page() {
        assert!(INDEX.iter().all(|(label, _, _, sub)| !label.is_empty() && !matches!(sub, Some(Sub::Card(s)) if !has_settings(*s))));
    }

    #[test]
    fn a_card_placed_in_its_column_goes_before_the_one_there() {
        use Section::*;
        let mut p = prefs(&[Status, Controls, Calendar, Weather], 1);
        place_card(&mut p, Weather, 0, 1);
        assert_eq!(p.sections, [Status, Weather, Controls, Calendar]);
        place_card(&mut p, Weather, 0, 2);
        assert_eq!(p.sections, [Status, Controls, Weather, Calendar]);
        place_card(&mut p, Status, 0, 3);
        assert_eq!(p.sections, [Controls, Weather, Calendar, Status]);
        assert!(p.placement.is_empty(), "one column: put nowhere");
    }

    #[test]
    fn a_card_placed_in_another_column_stays_there() {
        use Section::*;
        let mut p = prefs(&[Status, Controls, Calendar, Weather], 2);
        assert_eq!((p.column(Status), p.column(Calendar)), (0, 1));
        place_card(&mut p, Weather, 0, 1);
        assert_eq!(p.column(Weather), 0);
        assert_eq!(p.sections, [Status, Weather, Controls, Calendar]);
        place_card(&mut p, Status, 1, 1);
        assert_eq!(p.column(Status), 1);
        assert_eq!(p.sections.last(), Some(&Status));
    }

    #[test]
    fn a_held_card_lands_where_its_middle_is() {
        use Section::*;
        let p = prefs(&[Status, Controls, Calendar, Weather], 2);
        // Two columns of 200, 8 apart, in the padding.
        let width = 2.0 * FRAME_PAD + 2.0 * 200.0 + 8.0;
        let grab = iced::Point::new(10.0, 20.0);
        let drag = |x: f32, y: f32| CardDrag { card: Weather, grab, at: Some(iced::Point::new(x + grab.x, y + grab.y)), width };
        let grid = Grid::new(&p, width);
        assert_eq!(grid.column, 200.0);
        // Where it was: its own place.
        assert_eq!(slot(&p, &drag(grid.x(1), grid.y(1))), Some(origin(&p, Weather)));
        // Over the first column, just past the top card's middle: after it.
        assert_eq!(slot(&p, &drag(grid.x(0) + 30.0, grid.y(0) + CARD_H / 2.0 + 4.0)), Some((0, 1)));
        // Far below: the end of the column; far out: the nearest column.
        assert_eq!(slot(&p, &drag(-500.0, 900.0)), Some((0, 2)));
        assert_eq!(slot(&p, &drag(900.0, -50.0)), Some((1, 0)));
        assert_eq!(slot(&p, &CardDrag { at: None, ..drag(0.0, 0.0) }), None);
    }

    #[test]
    fn every_toggleable_section_has_a_card_category() {
        assert_eq!(card_category(Section::Status), None);
        let mut everyday = 0;
        let mut focus = 0;
        let mut system = 0;
        for section in Section::ALL {
            if section == Section::Status {
                continue;
            }
            match card_category(section) {
                Some(CardCategory::Everyday) => everyday += 1,
                Some(CardCategory::Focus) => focus += 1,
                Some(CardCategory::System) => system += 1,
                other => panic!("unexpected category {other:?} for {section:?}"),
            }
        }
        assert_eq!((everyday, focus, system), (10, 4, 12));
    }

    #[test]
    fn matching_cards_respects_category_and_phone_visibility() {
        let everyday_no_phone = matching_cards(CardCategory::Everyday, "", false, &[]);
        assert!(everyday_no_phone.contains(&Section::Weather));
        assert!(everyday_no_phone.contains(&Section::RecentFiles));
        assert!(!everyday_no_phone.contains(&Section::Docker));
        assert!(!everyday_no_phone.contains(&Section::Tasks));
        assert!(!everyday_no_phone.contains(&Section::Phone));

        // Whitespace-only query behaves identically to empty query.
        assert_eq!(matching_cards(CardCategory::Everyday, "   \t ", false, &[]), everyday_no_phone);

        // Phone appears if KDE Connect is installed OR if Phone is already active in prefs.
        assert!(matching_cards(CardCategory::Everyday, "", true, &[]).contains(&Section::Phone));
        assert!(matching_cards(CardCategory::Everyday, "", false, &[Section::Phone]).contains(&Section::Phone));

        // Focus & All categories.
        let focus = matching_cards(CardCategory::Focus, "", false, &[]);
        assert_eq!(focus.len(), 4);
        assert!(focus.contains(&Section::Tasks) && focus.contains(&Section::Notes));
        assert_eq!(matching_cards(CardCategory::All, "", true, &[]).len(), 26);
    }

    #[test]
    fn matching_cards_search_crosses_categories() {
        let docker_name = section_name(Section::Docker).to_uppercase();
        let found = matching_cards(CardCategory::Everyday, &docker_name, false, &[]);
        assert!(found.contains(&Section::Docker));

        // Matches description text too (case-insensitively).
        let hint_word = section_hint(Section::Git).split_whitespace().next().unwrap_or("git");
        let by_hint = matching_cards(CardCategory::Everyday, &hint_word.to_uppercase(), false, &[]);
        assert!(by_hint.contains(&Section::Git));
    }

    #[test]
    fn script_matches_rules() {
        let sc = ScriptCard { id: 1, name: "Disk Space".into(), command: "df -h /".into(), interval_secs: 60 };
        assert!(!script_matches(&sc, CardCategory::Everyday, ""));
        assert!(!script_matches(&sc, CardCategory::Focus, "  "));
        assert!(script_matches(&sc, CardCategory::System, ""));
        assert!(script_matches(&sc, CardCategory::All, ""));
        assert!(script_matches(&sc, CardCategory::Everyday, "disk"));
        assert!(script_matches(&sc, CardCategory::Focus, "DF -H"));
        assert!(!script_matches(&sc, CardCategory::All, "nonexistent"));
    }

    #[test]
    fn popup_subpages_are_indexed() {
        let has = |label: &str, page: Page, sub: Option<Sub>| {
            INDEX.iter().any(|&(l, _, p, s)| l == label && p == page && s == sub)
        };
        assert!(has(T.popup_appearance, Page::Popup, Some(Sub::Appearance)));
        assert!(has(T.animations, Page::Popup, Some(Sub::Appearance)));
        assert!(has(T.column_width, Page::Popup, Some(Sub::Appearance)));
        assert!(has(T.script_cards, Page::Popup, Some(Sub::Scripts)));
        assert!(has(T.cards_choose, Page::Popup, None));
        assert!(has(T.weather_charts, Page::Popup, Some(Sub::WeatherStyle)));
        assert!(has(T.desktop, Page::Desktop, None));
        assert!(has(T.desktop_editor, Page::Desktop, None));
        assert!(has(T.desktop_hide_panel_info, Page::Panel, None));
    }

    #[test]
    fn desktop_card_picker_includes_status_and_respects_kdeconnect() {
        let everyday = matching_desktop_cards(CardCategory::Everyday, "", false, &[]);
        assert!(everyday.contains(&Section::Status));
        assert!(everyday.contains(&Section::Weather));
        assert!(!everyday.contains(&Section::Phone));
        assert!(!everyday.contains(&Section::Docker));
        assert!(matching_desktop_cards(CardCategory::Everyday, "", true, &[]).contains(&Section::Phone));
        assert!(matching_desktop_cards(CardCategory::Everyday, "docker", false, &[]).contains(&Section::Docker));
        assert_eq!(matching_desktop_cards(CardCategory::All, "", true, &[]).len(), Section::ALL.len());
    }

    #[test]
    fn leaving_scripts_subpage_clears_abandoned_script_form() {
        let mut form = Some(ScriptCard { id: 1, name: "Disk".into(), command: "df".into(), interval_secs: 60 });
        sync_script_form(Some(Sub::Scripts), &mut form);
        assert!(form.is_some());
        sync_script_form(None, &mut form);
        assert!(form.is_none());
    }

    #[test]
    fn spanish_locales_localize_new_popup_picker_keys() {
        for locale in ["es-ES", "es-419", "es-MX"] {
            let path = format!("{}/i18n/{locale}/cosmic_ext_applet_orbit.ftl", env!("CARGO_MANIFEST_DIR"));
            let content = std::fs::read_to_string(&path).expect("read spanish locale");
            assert!(content.contains("popup-appearance = Apariencia y comportamiento"), "{locale} missing Spanish popup-appearance");
            assert!(content.contains("cards-choose = Elegir tarjetas"), "{locale} missing Spanish cards-choose");
        }
    }
}
