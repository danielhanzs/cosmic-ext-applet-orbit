// SPDX-License-Identifier: GPL-3.0-only

//! The applet's words, in the interface language (Fluent files under
//! `i18n/`, English where a translation lacks one), and dates in the region's
//! format (ICU, as COSMIC's own clock formats them).

use std::sync::LazyLock;

use i18n_embed::{
    DesktopLanguageRequester,
    fluent::{FluentLanguageLoader, fluent_language_loader},
};
use icu::{
    calendar::{Gregorian, week::WeekInformation},
    datetime::{
        DateTimeFormatter, DateTimeFormatterPreferences, fieldsets,
        input::{Date as IcuDate, DateTime, Time},
        options::TimePrecision,
    },
    locale::Locale,
};

#[derive(rust_embed::RustEmbed)]
#[folder = "i18n/"]
struct Localizations;

static LOADER: LazyLock<FluentLanguageLoader> = LazyLock::new(|| {
    let loader: FluentLanguageLoader = fluent_language_loader!();
    // No invisible direction marks around the app names put into a message.
    loader.set_use_isolating(false);
    let requested = DesktopLanguageRequester::requested_languages();
    if let Err(err) = i18n_embed::select(&loader, &Localizations, &requested) {
        tracing::warn!("cannot load translations: {err}");
    }
    loader
});

/// The words, as fields: `T.wifi`. Fluent ids are the field names with
/// dashes for underscores.
macro_rules! strings {
    ($($field:ident),* $(,)?) => {
        pub struct Strings {
            $(pub $field: &'static str,)*
        }

        fn load(loader: &FluentLanguageLoader) -> Strings {
            // Loaded once, kept for the applet's life.
            let text = |id: &str| -> &'static str { Box::leak(loader.get(id).into_boxed_str()) };
            Strings { $($field: text(&stringify!($field).replace('_', "-")),)* }
        }

        #[cfg(test)]
        const KEYS: &[&str] = &[$(stringify!($field)),*];
    };
}

strings!(
    wifi,
    wired,
    bluetooth,
    vpn,
    power,
    dnd,
    dark,
    airplane,
    mic,
    on,
    off,
    not_connected,
    connecting,
    connected,
    muted,
    network_settings,
    bluetooth_settings,
    vpn_settings,
    power_settings,
    display_settings,
    sound_settings,
    keyboard_settings,
    orbit_settings,
    sound_output,
    no_events,
    no_calendar,
    add_accounts,
    all_day,
    password_for,
    password,
    remember,
    connect,
    cancel,
    layout,
    dropdown,
    side,
    fullscreen,
    performance,
    balanced,
    power_saver,
    performance_hint,
    balanced_hint,
    power_saver_hint,
    keep_awake,
    tiling,
    new_workspace,
    tiled,
    floating,
    active_hint,
    hint_size,
    gaps,
    focus_follows_cursor,
    cursor_follows_focus,
    window_management_settings,
    magnifier,
    invert_colors,
    screen_reader,
    high_contrast,
    screenshot,
    workspaces,
    touchpad,
    add,
    reset,
    edit_hint,
    panel_icons,
    islands,
    panel_spacing,
    small,
    medium,
    large,
    icons_none,
    icons_active,
    icons_all,
    hotspot,
    network_name,
    hotspot_hint,
    updates,
    applications,
    no_apps_playing,
    pomodoro,
    focus,
    short_break,
    long_break,
    show_on_panel,
    pomodoro_break_time,
    pomodoro_focus_again,
    join,
    weather,
    weather_unavailable,
    feels_like,
    wind,
    weather_clear,
    weather_partly_cloudy,
    weather_cloudy,
    weather_fog,
    weather_drizzle,
    weather_rain,
    weather_snow,
    weather_storm,
    city,
    city_auto,
    city_none,
    city_offline,
    notifications,
    clear_all,
    columns,
    section_status,
    section_controls,
    calendar,
    section_island,
    section_audio,
    keyboard,
    tiles,
    cards,
    hourly,
    hours,
    days,
    native,
    section_system,
    section_tasks,
    section_clocks,
    no_tasks,
    timer_done,
    add_clock,
    game_mode,
    charge_limit,
    charge_limit_hint,
    automatic,
    dns_automatic_hint,
    dns_hint,
    confirm_run,
    run,
    terminal,
    files,
    text_editor,
    system_monitor,
    app_store,
    about,
    dropdown_hint,
    side_hint,
    fullscreen_hint,
    columns_hint,
    compact_popup,
    compact_popup_hint,
    cards_drag_hint,
    tile_style,
    style_high,
    style_high_hint,
    style_medium,
    style_medium_hint,
    style_low,
    style_low_hint,
    panel,
    low_battery,
    low_battery_hint,
    wifi_dropped,
    wifi_dropped_hint,
    until_back,
    version,
    about_text,
    developer,
    license,
    website,
    report_problem,
    help_translate,
    trademark,
    your_tiles,
    your_tiles_hint,
    new_tile,
    name,
    command,
    icon_name,
    status_command,
    status_command_hint,
    ask_first,
    save,
    delete,
    close,
    suggestions,
    weather_hint,
    weather_details,
    humidity,
    uv_index,
    sun_times,
    hours_look,
    style_strip,
    style_bar,
    hour_measure,
    measure_chance,
    measure_amount,
    measure_temperature,
    bar_label,
    label_name,
    label_icon,
    label_every,
    bar_temperatures,
    day_measure,
    palette,
    palette_colorful,
    palette_accent,
    now_dot,
    decimals,
    now,
    palette_theme,
    animations,
    other_devices,
    available_networks,
    clocks_hint,
    until_off,
    focus_dnd,
    add_task,
    add_event,
    gateway,
    copy,
    share_wifi,
    displays,
    drives,
    scale,
    mirror,
    eject,
    section_notes,
    note_placeholder,
    today,
    docker_unavailable,
    no_containers,
    other_containers,
    logs,
    start,
    stop,
    restart,
    open_port,
    project_terminal,
    section_services,
    user,
    search_services,
    services_hint,
    pin,
    unpin,
    ssh_hint,
    section_ports,
    no_ports,
    search_ports,
    end_process,
    processes,
    section_vms,
    no_vms,
    console,
    shut_down,
    sure,
    stop_mirroring,
    section_usage,
    session_window,
    weekly,
    usage_none,
    usage_hint,
    usage_show_card,
    usage_claude_setup,
    usage_claude_hint,
    usage_claude_configured,
    usage_codex_waiting,
    usage_not_found,
    usage_check,
    add_cards,
    add_tiles,
    popup,
    animations_hint,
    panel_icons_hint,
    weather_panel_hint,
    pomodoro_panel_hint,
    usage_panel_hint,
    panel_alerts,
    always_shown,
    hide_card,
    card_settings,
    clock,
    icons,
    shown_for,
    cards_drag_hint_one,
    card_controls_hint,
    card_calendar_hint,
    card_weather_hint,
    card_notifications_hint,
    card_island_hint,
    card_audio_hint,
    card_system_hint,
    card_tasks_hint,
    card_notes_hint,
    card_docker_hint,
    card_services_hint,
    card_usage_hint,
    card_ssh_hint,
    card_ports_hint,
    card_vms_hint,
    cards_system,
    no_more_events,
    weather_alerts,
    weather_alert_rain,
    weather_alert_light_rain,
    weather_alert_heavy_rain,
    weather_alert_snow,
    weather_alert_hail,
    weather_alert_ice,
    battery_health,
    charge_cycles,
    charging_rate,
    discharging_rate,
    charge_history,
    screen_recording,
    recording_file,
    recording_saved,
    open_folder,
    color_picker,
    color_copied,
    section_phone,
    phone_not_running,
    no_phone,
    phone_ring,
    phone_ping,
    phone_send_clipboard,
    phone_send_files,
    card_phone_hint,
    card_tailscale_hint,
    tailscale_unavailable,
    tailscale_operator,
    tailscale_no_peers,
    tailscale_login,
    tailscale_exit_node,
    tailscale_use_exit_node,
    tailscale_clear_exit_node,
    tailscale_hostname,
    tailscale_ssh,
    tailscale_shields_up,
    tailscale_accept_dns,
    tailscale_routing,
    tailscale_accept_routes,
    tailscale_allow_lan,
    tailscale_stateful_filtering,
    tailscale_netfilter_mode,
    tailscale_netfilter_nodivert,
    tailscale_advertise_connector,
    tailscale_management,
    tailscale_report_posture,
    ocr,
    ocr_copied,
    ocr_empty,
    section_clipboard,
    clipboard_empty,
    clipboard_search,
    clipboard_clear,
    clipboard_limit,
    card_clipboard_hint,
    section_git,
    git_empty,
    git_roots,
    git_clean,
    card_git_hint,
    section_uptime,
    uptime_empty,
    uptime_endpoints,
    uptime_add,
    uptime_target,
    card_uptime_hint,
    section_backups,
    backups_empty,
    backups_warn_days,
    backups_custom_cmd,
    card_backups_hint,
    section_homeassistant,
    ha_unconfigured,
    ha_url,
    ha_token,
    ha_entities,
    card_ha_hint,
    ha_no_answer,
    ha_bad_answer,
    section_habits,
    habits_empty,
    habits_add_placeholder,
    card_habits_hint,
    eye_care,
    eye_care_hint,
    eye_care_notify,
    widget_profiles,
    widget_profile_name,
    widget_profile_save,
    trigger_monitor_connected,
    trigger_monitor_disconnected,
    trigger_bt_connected,
    trigger_app_running,
    scene_ddc_brightness,
    scene_audio_sink,
    scene_command,
    scene_widget_profile,
    scene_ha_entity,
    section_windows,
    windows_empty,
    card_windows_hint,
    open_window,
    installed_apps,
    search_apps_hint,
    column_width,
    column_width_hint,
    tailscale_webclient,
    tailscale_update_check,
    tailscale_auto_update,
    next_meeting,
    next_meeting_hint,
    meeting_ahead,
    meeting_notify,
    meeting_notify_hint,
    video_meeting,
    meeting_sample,
    snooze_hour,
    dismiss_app,
    muted_apps,
    muted_apps_hint,
    no_muted_apps,
    unmute,
    scenes,
    scenes_hint,
    new_scene,
    leave_as_is,
    volume,
    brightness,
    icon,
    meeting,
    night,
    script_card,
    script_cards,
    script_cards_hint,
    new_script_card,
    script_interval,
    script_failed,
    keyboard_shortcut,
    shortcut_command,
    shortcut_hint,
    open_shortcuts,
    super_key_orbit,
    super_key_orbit_hint,
    super_key_failed,
    scene_on,
    switch_on_by_itself,
    trigger_time,
    trigger_camera,
    trigger_meeting,
    trigger_battery,
    this_week,
    charge_alert,
    charged_unplug,
    no_matches,
    days_in_a_row,
    all_caught_up,
    good_morning,
    good_afternoon,
    good_evening,
    good_night,
    greeting_comma,
    scenery_hint,
    scenery_head,
    scenery_card,
    calendars,
    tomorrow,
    month_view,
    agenda,
    no_events_week,
    calendar_layout,
    calendar_week,
    calendar_year_day,
    calendar_week_column,
    usage_left,
    usage_pace,
    usage_pace_hint,
    usage_antigravity_idle,
    usage_pairs,
    usage_forecast,
    usage_history,
    support,
    usage_panel_fullest,
    usage_alerts,
    usage_alerts_hint,
    usage_near,
    usage_renewed,
    calendar_weekends,
    calendar_holidays,
    countdown,
    week_start,
    agenda_days,
    clock_date,
    clock_weekday,
    clock_seconds,
    clock_middle,
    group_icons,
    group_icons_hint,
    net_panel,
    battery_time_panel,
    clock_zone,
    clock_zone_hint,
    units,
    wind_ms,
    animations_calm,
    animations_full,
    entrance,
    entrance_rise,
    entrance_side,
    entrance_whole,
    entrance_panel,
    entrance_zipper,
    entrance_diagonal,
    entrance_columns,
    entrance_spring,
    side_left,
    remember_open,
    remember_open_hint,
    dense,
    dense_hint,
    whats_new,
    export_settings,
    import_settings,
    settings_file_hint,
    import_failed,
    import_commands,
    import_all,
    import_prefs_only,
    search,
    air_quality,
    aqi,
    aqi_good,
    aqi_fair,
    aqi_moderate,
    aqi_poor,
    aqi_very_poor,
    aqi_extremely_poor,
    pollen,
    pollen_alerts,
    pollen_alert_from,
    pollen_today,
    pollen_low,
    pollen_moderate,
    pollen_high,
    pollen_very_high,
    pollen_alder,
    pollen_birch,
    pollen_grass,
    pollen_mugwort,
    pollen_olive,
    pollen_ragweed,
    sunrise_in,
    sunset_in,
    more_places,
    add_place,
    sounds,
    sounds_hint,
    headphones_battery,
    headphones_battery_hint,
    music,
    calls,
    alarm,
    every_day,
    timer_hint,
    alarm_hint,
    suspend,
    log_out,
    lock,
    account_settings,
    clear_done,
    weekdays,
    snooze_five,
    trigger_camera_off,
    trigger_meeting_ends,
    trigger_plugged_in,
    trigger_unplugged,
    trigger_wifi,
    wifi_name_hint,
    copy_code,
    uptime,
    section_recent_files,
    card_recent_files_hint,
    recent_files_empty,
    recent_files_used,
    recent_files_downloads,
    recent_files_pictures,
    recent_files_documents,
    recent_files_desktop,
    recent_files_limit,
    recent_files_view,
    recent_files_view_grid,
    recent_files_view_rows,
    recent_files_enable,
    popup_layouts,
    popup_layouts_hint,
    popup_layout_minimal,
    popup_layout_everyday,
    popup_layout_dashboard,
    popup_layout_restore,
    profiles,
    profiles_saved,
    popup_appearance,
    popup_appearance_hint,
    cards_choose,
    cards_everyday,
    cards_focus,
    cards_all,
    cards_filter,
    desktop,
    desktop_stacks,
    desktop_editor,
    desktop_editor_hint,
    desktop_open_editor,
    desktop_layer,
    desktop_layer_hint,
    desktop_layer_default,
    desktop_layer_bg,
    desktop_layer_top,
    desktop_layer_overlay,
    desktop_spacing,
    desktop_spacing_hint,
    desktop_hide_panel_info,
    desktop_hide_panel_info_hint,
    desktop_pinned_stacks,
    desktop_no_pinned,
    desktop_no_pinned_hint,
    desktop_stack,
    desktop_width,
    desktop_click_through,
    desktop_monitor,
    desktop_only,
    desktop_only_hint,
    desktop_panel_info,
    desktop_pin_cards,
    desktop_pin_monitor,
    desktop_pin,
    desktop_all_pinned,
    profile_apply,
    profile_active,
    profiles_empty,
    weather_charts,
    weather_charts_hint,
    weather_location,
    weather_alerts_section,
    weather_details_section,
    usage_visibility,
    usage_display,
    usage_assistants,
);

pub static T: LazyLock<Strings> = LazyLock::new(|| load(&LOADER));

/// Messages that take the names of apps, placed where the language puts them.
const WITH_APPS: [&str; 8] = ["recording", "filming", "mute-app", "week-n", "usage-runs-out", "in-days", "updated-to", "habits-streak"];

/// "Discord, Zoom using the microphone": `what` is one of `WITH_APPS`.
pub fn using(what: &str, apps: &[String]) -> String {
    debug_assert!(WITH_APPS.contains(&what));
    LOADER.get_args(what, std::collections::HashMap::from([("apps", apps.join(", "))]))
}

/// "Week 49": the week of the year `date` is in, where the language puts
/// its number.
pub fn week(date: jiff::civil::Date) -> String {
    using("week-n", &[week_number(date).to_string()])
}

/// "Runs out 14:20": when a limit would be used up at this pace.
pub fn runs_out(at: &str) -> String {
    using("usage-runs-out", &[at.to_string()])
}

/// "in 23 days", where the language puts the number.
pub fn in_days(days: i64) -> String {
    using("in-days", &[days.to_string()])
}

/// "Orbit was updated to 1.5.0".
pub fn updated_to(version: &str) -> String {
    using("updated-to", &[version.to_string()])
}

/// The number of the week `date` is in, as the calendar's rows count them:
/// the ISO week of the row's middle day. Where weeks start on a Monday
/// that's the day's own ISO week; where they start on a Sunday (or a
/// Saturday), that day already counts to the week it opens.
pub fn week_number(date: jiff::civil::Date) -> i8 {
    let middle = date.saturating_add(jiff::Span::new().days(3 - week_offset(date)));
    middle.iso_week_date().week()
}

/// "Good morning" from 5, afternoon from noon, evening from 6 PM, night from 10.
pub fn greeting(hour: i8) -> &'static str {
    match hour {
        5..=11 => T.good_morning,
        12..=17 => T.good_afternoon,
        18..=21 => T.good_evening,
        _ => T.good_night,
    }
}

// ---------------------------------------------------------------- dates

/// The region's locale: LC_TIME may differ from the language, as English
/// words with Hungarian dates.
static LOCALE: LazyLock<Locale> = LazyLock::new(|| {
    ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .find_map(|var| parse(&std::env::var(var).ok()?))
        .unwrap_or_else(|| Locale::try_from_str("en-US").expect("a valid locale"))
});

/// "hu_HU.UTF-8" → hu-HU; None for C, POSIX or nothing.
fn parse(value: &str) -> Option<Locale> {
    let tag = value.split(['.', '@']).next()?.replace('_', "-");
    if tag.is_empty() || tag == "C" || tag == "POSIX" {
        return None;
    }
    Locale::try_from_str(&tag).ok()
}

/// The clock's hours as set in COSMIC (see `set_hours`): 0 the region's,
/// 1 twelve, 2 twenty-four.
static HOURS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Times are written with 24 hours, or 12, from now on, as COSMIC's Date &
/// Time settings have it; none: as the region writes them.
pub fn set_hours(military: Option<bool>) {
    let hours = match military {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    };
    HOURS.store(hours, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the clock is set to 12 hours (not: left to the region).
pub fn twelve_hours() -> bool {
    HOURS.load(std::sync::atomic::Ordering::Relaxed) == 1
}

fn prefs() -> DateTimeFormatterPreferences {
    use icu::locale::preferences::extensions::unicode::keywords::HourCycle;
    let mut prefs: DateTimeFormatterPreferences = (&*LOCALE).into();
    match HOURS.load(std::sync::atomic::Ordering::Relaxed) {
        1 => prefs.hour_cycle = Some(HourCycle::H12),
        2 => prefs.hour_cycle = Some(HourCycle::H23),
        _ => {}
    }
    prefs
}

fn datetime(date: jiff::civil::Date, time: jiff::civil::Time) -> Option<DateTime<Gregorian>> {
    Some(DateTime {
        date: IcuDate::try_new_gregorian(date.year() as i32, date.month() as u8, date.day() as u8).ok()?,
        time: Time::try_new(time.hour() as u8, time.minute() as u8, time.second() as u8, 0).ok()?,
    })
}

/// A function formatting a date and time with one ICU field set.
macro_rules! formatted {
    ($name:ident, $fieldset:ty, $make:expr) => {
        fn $name(date: jiff::civil::Date, time: jiff::civil::Time) -> String {
            // ICU's formatters aren't shared between threads: one each,
            // made anew when the clock's hours are set otherwise.
            thread_local! {
                static FORMATTER: std::cell::RefCell<(u8, Option<DateTimeFormatter<$fieldset>>)> =
                    const { std::cell::RefCell::new((u8::MAX, None)) };
            }
            let hours = HOURS.load(std::sync::atomic::Ordering::Relaxed);
            FORMATTER.with_borrow_mut(|(made, formatter)| {
                if *made != hours {
                    *formatter = DateTimeFormatter::try_new(prefs(), $make).ok();
                    *made = hours;
                }
                match (formatter.as_ref(), datetime(date, time)) {
                    (Some(formatter), Some(dt)) => formatter.format(&dt).to_string(),
                    _ => date.to_string(),
                }
            })
        }
    };
}

formatted!(long, fieldsets::MDE, fieldsets::MDE::long());
formatted!(short, fieldsets::MD, fieldsets::MD::medium());
formatted!(month, fieldsets::YM, fieldsets::YM::long());
formatted!(weekday, fieldsets::E, fieldsets::E::short());
formatted!(hour_minute, fieldsets::T, {
    let mut fs = fieldsets::T::medium();
    fs.time_precision = Some(TimePrecision::Minute);
    fs
});

formatted!(hour_minute_second, fieldsets::T, {
    let mut fs = fieldsets::T::medium();
    fs.time_precision = Some(TimePrecision::Second);
    fs
});

formatted!(short_with_time, fieldsets::MDT, fieldsets::MDT::medium().with_time_precision(TimePrecision::Minute));
formatted!(short_with_seconds, fieldsets::MDT, fieldsets::MDT::medium().with_time_precision(TimePrecision::Second));

/// "Oct 29, 2:05 PM" or "okt. 29. 14:05", as COSMIC's clock writes them:
/// each region with its own separator.
pub fn short_date_time(at: jiff::civil::DateTime, seconds: bool) -> String {
    if seconds { short_with_seconds(at.date(), at.time()) } else { short_with_time(at.date(), at.time()) }
}

/// "14:30:05" or "2:30:05 PM"
pub fn clock_seconds(time: jiff::civil::Time) -> String {
    hour_minute_second(jiff::civil::date(2026, 1, 1), time)
}

/// "Thursday, October 29" or "október 29., csütörtök"
pub fn long_date(date: jiff::civil::Date) -> String {
    long(date, jiff::civil::Time::midnight())
}

/// "Oct 29" or "okt. 29."
pub fn short_date(date: jiff::civil::Date) -> String {
    short(date, jiff::civil::Time::midnight())
}

/// "October 2026" or "2026. október"
pub fn month_title(date: jiff::civil::Date) -> String {
    month(date, jiff::civil::Time::midnight())
}

/// "2:05 PM" or "14:05", as the region keeps time.
pub fn clock(time: jiff::civil::Time) -> String {
    hour_minute(jiff::civil::date(2026, 1, 1), time)
}

/// Whether the region writes one and a half as "1,5".
pub fn decimal_comma() -> bool {
    static COMMA: LazyLock<bool> = LazyLock::new(|| {
        let Some(locale) = ["LC_ALL", "LC_NUMERIC", "LANG"].iter().find_map(|var| parse(&std::env::var(var).ok()?)) else {
            return false;
        };
        let Ok(half) = "1.5".parse::<icu::decimal::input::Decimal>() else { return false };
        icu::decimal::DecimalFormatter::try_new((&locale).into(), Default::default())
            .is_ok_and(|f| f.format_to_string(&half).contains(','))
    });
    *COMMA
}

/// The weekday a locale's weeks start on, Monday as 0.
fn first_weekday_of(locale: &Locale) -> i64 {
    WeekInformation::try_new(locale.into()).map(|w| w.first_weekday as i64 - 1).unwrap_or(0)
}

/// The week's first day as set (0 Monday … 6 Sunday), or -1: the region's.
static WEEK_START: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(-1);

/// Weeks start on `day` (0 Monday … 6 Sunday) from now on; none: where
/// the region starts them.
pub fn set_week_start(day: Option<u8>) {
    WEEK_START.store(day.map_or(-1, |d| i64::from(d.min(6))), std::sync::atomic::Ordering::Relaxed);
}

fn first_weekday() -> i64 {
    static FIRST: LazyLock<i64> = LazyLock::new(|| first_weekday_of(&LOCALE));
    match WEEK_START.load(std::sync::atomic::Ordering::Relaxed) {
        day @ 0..=6 => day,
        _ => *FIRST,
    }
}

/// The interface language's code, as "hu" or "en".
pub fn language() -> String {
    DesktopLanguageRequester::requested_languages()
        .first()
        .map(|l| l.language.to_string())
        .unwrap_or_else(|| "en".into())
}

/// Whether the region reads temperatures in Fahrenheit.
pub fn fahrenheit() -> bool {
    matches!(LOCALE.id.region.map(|r| r.to_string()).as_deref(), Some("US" | "LR" | "MM" | "BS" | "BZ" | "KY" | "PW"))
}

/// "Thu", "Cs"
pub fn weekday_short(date: jiff::civil::Date) -> String {
    weekday(date, jiff::civil::Time::midnight())
}

/// Days before `date` in its week.
pub fn week_offset(date: jiff::civil::Date) -> i64 {
    (date.weekday().to_monday_zero_offset() as i64 - first_weekday()).rem_euclid(7)
}

/// The calendar's column heads, from the first day of the week.
pub fn weekday_heads() -> Vec<String> {
    // 2024-01-01 was a Monday.
    (0..7)
        .map(|i| {
            let day = jiff::civil::date(2024, 1, 1 + ((i + first_weekday()) % 7) as i8);
            weekday(day, jiff::civil::Time::midnight())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long_in(tag: &str) -> String {
        let locale = parse(tag).expect("a locale");
        let formatter = DateTimeFormatter::try_new((&locale).into(), fieldsets::MDE::long()).expect("data");
        let dt = datetime(jiff::civil::date(2026, 10, 29), jiff::civil::Time::midnight()).expect("a date");
        formatter.format(&dt).to_string()
    }

    #[test]
    fn locales() {
        assert_eq!(parse("hu_HU.UTF-8").map(|l| l.to_string()), Some("hu-HU".into()));
        assert_eq!(parse("sr_RS@latin").map(|l| l.to_string()), Some("sr-RS".into()));
        assert!(parse("C").is_none() && parse("POSIX").is_none() && parse("").is_none());
    }

    #[test]
    fn dates_in_their_region() {
        assert_eq!(long_in("en_US.UTF-8"), "Thursday, October 29");
        assert!(long_in("hu_HU.UTF-8").starts_with("október 29."), "{}", long_in("hu_HU.UTF-8"));
        assert!(long_in("de_DE.UTF-8").contains("29. Oktober"), "{}", long_in("de_DE.UTF-8"));
        assert!(long_in("ja_JP.UTF-8").contains("10月29日"), "{}", long_in("ja_JP.UTF-8"));
    }

    #[test]
    fn weeks_start_where_set() {
        // Thursday 2026-10-29: fourth from Monday, fifth from Sunday.
        let day = jiff::civil::date(2026, 10, 29);
        set_week_start(Some(0));
        assert_eq!(week_offset(day), 3);
        // Sunday 2026-12-06 ends ISO week 49, and opens week 50 where
        // weeks start on Sundays; midweek both agree.
        let sunday = jiff::civil::date(2026, 12, 6);
        assert_eq!((week_number(sunday), week_number(day)), (49, 44));
        set_week_start(Some(6));
        assert_eq!((week_offset(day), weekday_heads().len()), (4, 7));
        assert_eq!((week_number(sunday), week_number(day)), (50, 44));
        // The year's last days in week 53, the new year's first in it too.
        set_week_start(Some(0));
        assert_eq!((week_number(jiff::civil::date(2026, 12, 31)), week_number(jiff::civil::date(2027, 1, 3)), week_number(jiff::civil::date(2027, 1, 4))), (53, 53, 1));
        set_week_start(None);
        // The hours as COSMIC's settings have them, whatever the region's.
        let afternoon = jiff::civil::time(14, 30, 5, 0);
        set_hours(Some(true));
        assert!(clock(afternoon).starts_with("14") && clock_seconds(afternoon).contains("05") && !twelve_hours());
        // The date and the time together: both there, seconds only if asked.
        let at = jiff::civil::date(2026, 12, 2).at(14, 30, 5, 0);
        let (plain, exact) = (short_date_time(at, false), short_date_time(at, true));
        assert!(plain.contains("14") && plain.contains("30") && plain.contains('2') && !plain.contains("05"), "{plain}");
        assert!(exact.contains("30") && exact.contains("05"), "{exact}");
        set_hours(Some(false));
        assert!(clock(afternoon).contains('2') && !clock(afternoon).contains("14") && twelve_hours(), "{}", clock(afternoon));
        set_hours(None);
    }

    #[test]
    fn weeks_start_where_the_region_says() {
        assert_eq!(first_weekday_of(&parse("en_US").unwrap()), 6, "Sunday");
        assert_eq!(first_weekday_of(&parse("hu_HU").unwrap()), 0, "Monday");
        assert_eq!(first_weekday_of(&parse("en_GB").unwrap()), 0, "Monday");
    }

    #[test]
    fn greetings_by_the_hour() {
        let bands: Vec<&str> = (0..24).map(greeting).collect();
        assert!(bands[..5].iter().chain(&bands[22..]).all(|g| *g == T.good_night));
        assert!(bands[5..12].iter().all(|g| *g == T.good_morning));
        assert!(bands[12..18].iter().all(|g| *g == T.good_afternoon));
        assert!(bands[18..22].iter().all(|g| *g == T.good_evening));
    }

    /// The ids in a Fluent file.
    fn ids(ftl: &str) -> Vec<String> {
        ftl.lines()
            .filter_map(|l| l.split_once(" = ").map(|(id, _)| id.trim().to_string()))
            .filter(|id| !id.starts_with('#') && !id.is_empty())
            .collect()
    }

    #[test]
    fn every_translation_is_whole_and_parses() {
        let english: Vec<String> =
            KEYS.iter().chain(WITH_APPS.iter()).map(|k| k.replace('_', "-")).collect();
        let mut languages = 0;
        for file in Localizations::iter() {
            let text = Localizations::get(&file).expect("embedded");
            let text = std::str::from_utf8(&text.data).expect("UTF-8");
            let found = ids(text);
            for id in &english {
                assert!(found.contains(id), "{file} lacks {id}");
            }
            for id in &found {
                assert!(english.contains(id), "{file} has unknown {id}");
            }
            for id in WITH_APPS {
                let line = text.lines().find(|l| l.starts_with(&format!("{id} ="))).expect("there");
                assert!(line.contains("{ $apps }"), "{file}: {id} lacks the app names");
            }
            let lang: unic_langid::LanguageIdentifier = file.split('/').next().unwrap().parse().expect("a language");
            i18n_embed::select(&*LOADER, &Localizations, &[lang.clone()]).expect("loads");
            assert!(LOADER.has("wifi"), "{file} does not load");
            languages += 1;
        }
        assert!(languages >= 2);
    }
}
