// SPDX-License-Identifier: GPL-3.0-only

//! The applet's views, each built and drawn with no display (see
//! `crate::headless`): every card, page, layout and tile, the panel's
//! button and the desktop's stacks. A test is a preview, so what they show
//! is made up, and nothing of the user's is read, started or saved.

use super::*;
use crate::headless::{Shot, draw, shoot, themes};

/// The applet as it starts, its popup open and come to rest.
fn app() -> App {
    let (mut app, _) = App::init(app::Core::default(), Flags::Applet);
    app.popup = Some(window::Id::unique());
    settle(&mut app);
    app
}

/// Past the popup's way in: what's drawn is what stays.
fn settle(app: &mut App) {
    let past = Instant::now().checked_sub(Duration::from_secs(30)).expect("thirty seconds since the system started");
    app.opened = past;
    app.paged = past;
    // Nothing folding: the popup at its own height, not held at its tallest.
    app.toggled = None;
    app.notified = None;
}

/// The size a popup is drawn at: its own width, and a screen's height.
fn room(app: &App) -> (f32, f32) {
    match app.prefs.layout {
        Layout::Dropdown => (app.main_width().max(WIDTH) + 60.0, 1080.0),
        _ => (1920.0, 1080.0),
    }
}

fn popup(app: &App, name: &str, theme: &cosmic::Theme) -> Shot {
    shoot(name, app.view_window(app.popup.expect("an open popup")), room(app), theme)
}

/// A card as its demo stages it: alone, with what's made up for it.
fn staged(section: Section) -> App {
    let mut app = app();
    app.stage(section);
    made_up(&mut app);
    app
}

/// What a demo has no need to stage, its card reading it as the popup
/// opens: the weather, the assistants' limits, the system's last minute,
/// a battery.
fn made_up(app: &mut App) {
    app.weather = Some(weather::sample(app.now.date()));
    _ = app.update(Message::Usage(usage::preview()));
    app.cpu_history = (0..60).map(|n| 0.5 + 0.4 * (n as f32 / 6.0).sin()).collect();
    app.net_history = (0..60).map(|n| 2e6 * (1.0 + (n as f64 / 4.0).cos())).collect();
    app.load = system::Load { cpu: 0.42, down: 3.2e6, up: 4.1e5 };
    app.battery = Some(BatteryState { percent: 64.0, charging: false, filling: false, left: Some(Duration::from_secs(3 * 3600)) });
    // What the pages list: networks, devices, outputs, screens.
    let path = |name: &str| zbus::OwnedObjectPath::try_from(format!("/made/up/{name}")).expect("a path");
    let network = |ssid: &str, strength, active| AccessPoint { ssid: ssid.into(), path: path(ssid), strength, secure: true, active, saved: active.then(|| path("saved")) };
    app.net = Network {
        wifi_enabled: true,
        wifi_device: Some(path("wifi")),
        primary: Some(sys::Primary { name: "Home".into(), wired: false }),
        access_points: vec![network("Home", 82, true), network("Cafe", 55, false), network("Guest", 20, false)],
        vpns: vec![
            sys::Vpn { name: "Work".into(), path: path("work"), last_used: 2, active: Some((path("up"), true)) },
            sys::Vpn { name: "Abroad".into(), path: path("abroad"), last_used: 1, active: None },
        ],
        hotspot: None,
    };
    let device = |name: &str, icon: &str, connected, battery| sys::BtDevice { path: path(name), name: name.into(), icon: icon.into(), connected, battery, headphones: icon == "audio-headphones" };
    app.bt = Bluetooth {
        adapter: Some(path("adapter")),
        powered: true,
        discovering: true,
        devices: vec![device("Headphones", "audio-headphones", true, Some(12)), device("Mouse", "input-mouse", false, None)],
        found: vec![device("Speaker", "audio-card", false, None)],
    };
    app.profiles = Profiles { active: "performance".into(), available: vec!["power-saver".into(), "balanced".into(), "performance".into()] };
    let output = |name: &str, default, headphones| audio::Output { name: name.into(), description: name.into(), default, headphones };
    app.audio = Audio {
        volume: 0.6,
        muted: false,
        mic_muted: true,
        mic_volume: 0.4,
        outputs: vec![output("Speakers", true, false), output("Headphones", false, true)],
        inputs: vec![output("Microphone", true, false), output("Webcam", false, false)],
        streams: vec![audio::Stream { index: 1, app: "Music".into(), icon: "audio-x-generic-symbolic".into(), volume: 0.8, muted: false }],
        recording: vec!["Meet".into()],
    };
    app.brightness = Some(0.7);
    app.keyboard_light = Some(("made-up".into(), 2, 3));
    app.monitors = vec![
        ddc::Monitor { bus: 5, name: "DELL U2723QE".into(), level: 40, max: 100 },
        ddc::Monitor { bus: 6, name: "LG HDR 4K".into(), level: 75, max: 100 },
    ];
    let display = |name: &str, x, enabled| displays::Display {
        name: name.into(),
        model: "Made Up 27".into(),
        enabled,
        scale: 1.0,
        position: (x, 0),
        mode: Some((2560, 1440, 60_000)),
        rotated: false,
        mirroring: None,
    };
    app.displays = vec![display("eDP-1", 0, true), display("HDMI-A-1", 2560, true), display("DP-3", 5120, false)];
    app.peripherals = vec![sys::Peripheral { name: "Mouse".into(), icon: "input-mouse-symbolic", percent: 12.0 }];
    app.updates = 3;
}

/// Every card at once, each with what's made up for it, and all that folds open.
fn everything(app: &mut App) {
    for section in Section::ALL {
        app.stage(section);
    }
    made_up(app);
    let prefs = &mut app.prefs;
    prefs.sections = Section::ALL.to_vec();
    prefs.calendar_open = true;
    prefs.weather_open = true;
    prefs.mixer_open = true;
    prefs.notifications_open = true;
    prefs.recent_files_open = true;
    app.clipboard_open = true;
    app.tailscale_open = true;
}

#[test]
fn every_card_is_drawn() {
    for section in Section::ALL {
        let app = staged(section);
        assert!(app.section(section).is_some(), "{section:?} has a card");
        for (theme_name, theme) in themes() {
            let shot = popup(&app, &format!("card-{section:?}-{theme_name}").to_lowercase(), &theme);
            assert!(shot.colors() > 1, "{section:?} drawn in {theme_name}: {} colors", shot.colors());
        }
    }
}

/// What a hand does on each card in its demo, a move at a time, the card
/// drawn after each. Not the controls': their moves switch do not disturb
/// and keeping awake for real.
#[test]
fn every_card_plays_its_demo() {
    let theme = cosmic::Theme::dark();
    for section in Section::ALL.into_iter().filter(|s| *s != Section::Controls) {
        let mut app = staged(section);
        let id = app.popup.expect("an open popup");
        for (_, message) in app.script(section) {
            _ = app.update(message);
            draw(app.view_window(id), room(&app), &theme);
        }
        settle(&mut app);
        let shot = popup(&app, &format!("demo-{section:?}").to_lowercase(), &theme);
        assert!(shot.colors() > 1, "{section:?} drawn after its demo: {} colors", shot.colors());
    }
}

#[test]
fn every_page_is_drawn() {
    let mut app = app();
    made_up(&mut app);
    app.prefs.custom.push(crate::config::Custom { id: 7, name: "Deploy".into(), command: "true".into(), confirm: true, ..Default::default() });
    // Three workspaces, the second in use and floating; the window hint on.
    app.spaces = (1..=3).map(|n| workspaces::Space { id: n, name: n.to_string(), tiling: n != 2, active: n == 2 }).collect();
    app.windowing = desktop::Windowing { new_tiled: true, hint: true, hint_size: 2, gap: 4, ..Default::default() };
    let pages = [
        Page::Wifi,
        Page::Bluetooth,
        Page::Vpn,
        Page::Power,
        Page::Sound,
        Page::Hotspot,
        Page::Pomodoro,
        Page::Keyboard,
        Page::Dns,
        Page::KeepAwake,
        Page::Network,
        Page::Displays,
        Page::Drives,
        Page::Tiling,
        Page::Confirm(7),
        Page::Password,
    ];
    for page in pages {
        app.page = page;
        for (theme_name, theme) in themes() {
            let shot = popup(&app, &format!("page-{page:?}-{theme_name}").to_lowercase(), &theme);
            assert!(shot.colors() > 1, "{page:?} drawn in {theme_name}: {} colors", shot.colors());
        }
    }
}

/// Every card at once in each layout: as islands and on one surface, in
/// one to three columns, loose and dense.
#[test]
fn every_layout_is_drawn() {
    let theme = cosmic::Theme::dark();
    let mut app = app();
    everything(&mut app);
    let id = app.popup.expect("an open popup");
    for layout in [Layout::Dropdown, Layout::Side, Layout::SideLeft, Layout::Fullscreen] {
        app.prefs.layout = layout;
        for islands in [true, false] {
            app.prefs.islands = islands;
            for columns in 1..=3 {
                app.prefs.columns = Some(columns);
                for dense in [false, true] {
                    app.prefs.dense = dense;
                    draw(app.view_window(id), room(&app), &theme);
                }
            }
        }
        app.prefs.columns = Some(3);
        app.prefs.islands = true;
        app.prefs.dense = false;
        let shot = popup(&app, &format!("layout-{layout:?}").to_lowercase(), &theme);
        assert!(shot.colors() > 1, "{layout:?} drawn: {} colors", shot.colors());
    }
    // The cards tucked under "More", shut and open.
    app.prefs.layout = Layout::Dropdown;
    app.prefs.columns = Some(1);
    app.prefs.compact = true;
    for more in [false, true] {
        app.prefs.more_open = more;
        draw(app.view_window(id), room(&app), &theme);
    }
}

/// The popup on its way in: every entrance, at its start and half-way.
#[test]
fn the_popup_is_drawn_as_it_opens() {
    let theme = cosmic::Theme::dark();
    let mut app = app();
    everything(&mut app);
    let id = app.popup.expect("an open popup");
    for entrance in [Entrance::None, Entrance::Whole, Entrance::Panel, Entrance::Zipper, Entrance::Diagonal, Entrance::Columns] {
        app.prefs.entrance = entrance;
        for layout in [Layout::Dropdown, Layout::Side] {
            app.prefs.layout = layout;
            for spring in [false, true] {
                app.prefs.spring = spring;
                for since in [0, 300] {
                    app.opened = Instant::now().checked_sub(Duration::from_millis(since)).expect("a moment ago");
                    draw(app.view_window(id), room(&app), &theme);
                }
            }
        }
    }
}

#[test]
fn every_tile_is_drawn_in_every_style() {
    let mut app = app();
    app.prefs.sections = vec![Section::Controls];
    app.prefs.custom.push(crate::config::Custom { id: 1, name: "Deploy".into(), command: "true".into(), ..Default::default() });
    app.prefs.scenes.push(crate::config::Scene { id: 1, name: "Focus".into(), ..Default::default() });
    app.prefs.tiles = Tile::ALL.into_iter().chain([Tile::Custom(1), Tile::Scene(1)]).collect();
    for tile in app.prefs.tiles.clone() {
        // Each has a name, an icon and a state to show, here or not.
        let view = app.tile(tile);
        assert!(!view.title.is_empty(), "{tile:?} has a name");
    }
    for style in [crate::config::TileStyle::High, crate::config::TileStyle::Medium, crate::config::TileStyle::Low] {
        app.prefs.tile_style = style;
        for small in [false, true] {
            app.prefs.small = if small { app.prefs.tiles.clone() } else { Vec::new() };
            for (theme_name, theme) in themes() {
                let shot = popup(&app, &format!("tiles-{style:?}-{}-{theme_name}", if small { "small" } else { "wide" }).to_lowercase(), &theme);
                assert!(shot.colors() > 1, "tiles drawn {style:?} in {theme_name}: {} colors", shot.colors());
            }
        }
    }
}

/// What's typed in the open popup: the calculator, units, a timer, apps.
#[test]
fn the_search_is_drawn() {
    let theme = cosmic::Theme::dark();
    for query in ["2+2*3", "10 km in mi", "0xff in dec", "5 tea", "wifi", "zzzz nothing"] {
        let mut app = app();
        for letter in query.chars() {
            _ = app.update(Message::SearchType(letter.to_string()));
        }
        assert_eq!(app.query, query);
        let name: String = query.chars().filter(|c| c.is_alphanumeric()).collect();
        let shot = popup(&app, &format!("search-{name}"), &theme);
        assert!(shot.colors() > 1, "\"{query}\" drawn: {} colors", shot.colors());
        _ = app.update(Message::SearchMove(1));
        _ = app.update(Message::SearchBack);
        draw(app.view_window(app.popup.expect("an open popup")), room(&app), &theme);
    }
}

/// The panel's button: no icons, the ones on, all of them; along a
/// horizontal panel and a vertical one.
#[test]
fn the_panel_button_is_drawn() {
    use cosmic::applet::cosmic_panel_config::PanelAnchor;
    let mut app = app();
    everything(&mut app);
    app.popup = None;
    app.prefs.tiles = Tile::ALL.to_vec();
    for anchor in [PanelAnchor::Top, PanelAnchor::Left] {
        app.core.applet.anchor = anchor;
        let size = if anchor == PanelAnchor::Top { (900.0, 64.0) } else { (64.0, 900.0) };
        for icons in [PanelIcons::None, PanelIcons::Active, PanelIcons::All] {
            app.prefs.panel_icons = icons;
            for grouped in [false, true] {
                app.prefs.group_icons = grouped;
                for (theme_name, theme) in themes() {
                    let name = format!("panel-{anchor:?}-{icons:?}-{}-{theme_name}", if grouped { "grouped" } else { "apart" }).to_lowercase();
                    let shot = shoot(&name, app.view(), size, &theme);
                    assert!(shot.colors() > 1, "the panel's button drawn ({name}): {} colors", shot.colors());
                }
            }
        }
        // The clock in the middle, the shorter side padded.
        app.prefs.clock_middle = true;
        app.prefs.panel_icons = PanelIcons::None;
        for (theme_name, theme) in themes() {
            let name = format!("panel-{anchor:?}-middle-{theme_name}").to_lowercase();
            let shot = shoot(&name, app.view(), size, &theme);
            assert!(shot.colors() > 1, "the panel's button drawn ({name}): {} colors", shot.colors());
        }
        app.prefs.clock_middle = false;
    }
}

#[test]
fn the_header_menus_are_drawn() {
    let app = app();
    for which in [HeaderMenu::Account, HeaderMenu::Power] {
        for (theme_name, theme) in themes() {
            let shot = shoot(&format!("menu-{which:?}-{theme_name}").to_lowercase(), app.menu_view(which, window::Id::unique()), (320.0, 320.0), &theme);
            assert!(shot.colors() > 1, "{which:?} drawn in {theme_name}: {} colors", shot.colors());
        }
    }
}

/// The desktop's stacks: every card pinned, each stack drawn, and the
/// editor over them.
#[test]
fn every_card_is_drawn_on_the_desktop() {
    let (mut app, _) = App::init(app::Core::default(), Flags::Widgets { open_edit: false });
    everything(&mut app);
    app.prefs.desktop_stacks.clear();
    for section in Section::ALL {
        app.prefs.pin_card(section, (1920, 1080), widgets::SafeInsets::default());
    }
    assert!(!app.prefs.desktop_stacks.is_empty());
    for stack in app.prefs.desktop_stacks.clone() {
        for (theme_name, theme) in themes() {
            let name = format!("desktop-stack-{}-{theme_name}", stack.id);
            let shot = shoot(&name, app.desktop_stack_view(stack.id), (stack.width as f32 + 20.0, 1080.0), &theme);
            assert!(shot.colors() > 1, "stack {} ({:?}) drawn in {theme_name}: {} colors", stack.id, stack.cards, shot.colors());
        }
    }
    for (theme_name, theme) in themes() {
        let shot = shoot(&format!("desktop-editor-{theme_name}"), app.grid_overlay_view(), (1920.0, 1080.0), &theme);
        assert!(shot.colors() > 1, "the editor drawn in {theme_name}: {} colors", shot.colors());
    }
}
