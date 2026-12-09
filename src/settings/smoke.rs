// SPDX-License-Identifier: GPL-3.0-only

//! The settings window's pages, each built and drawn with no display (see
//! `crate::headless`): the side's five, every card's own, the ones under
//! those, their forms open, and the search. A test is a preview: the
//! settings are the defaults, and nothing is saved.

use super::*;
use crate::headless::{draw, shoot, themes};

/// Taller than the window opens: more of a page in its picture.
const SIZE: (f32, f32) = (860.0, 1200.0);

/// The window as it opens, with something of each kind the pages list: a
/// tile and a script of the user's, a scene, cards on the desktop, places.
fn settings() -> Settings {
    let (mut settings, _) = Settings::init(app::Core::default(), Flags { card: None });
    let prefs = &mut settings.prefs;
    prefs.sections = Section::ALL.to_vec();
    prefs.clocks = vec!["America/New_York".into(), "Asia/Tokyo".into()];
    prefs.scenes.push(Scene { id: 1, name: "Focus".into(), ..Default::default() });
    for section in [Section::Calendar, Section::Weather, Section::System] {
        prefs.pin_card(section, (1920, 1080), widgets::SafeInsets::default());
    }
    settings.custom.push(Custom { id: 1, name: "Deploy".into(), command: "true".into(), ..Default::default() });
    settings.scripts.push(ScriptCard { id: 1, name: "Disk".into(), command: "true".into(), ..Default::default() });
    settings
}

/// The page as it stands: a picture of it in the dark theme, the pointer
/// over each part of it first; in the light one drawn only, a page this
/// large being slow to make a picture of.
fn drawn(settings: &Settings, name: &str) {
    let [(_, dark), (_, light)] = themes();
    let shot = shoot(&format!("settings-{name}").to_lowercase(), settings.view(), SIZE, &dark);
    assert!(shot.colors() > 1, "{name} drawn: {} colors", shot.colors());
    draw(settings.view(), SIZE, &light);
}

#[test]
fn every_page_is_drawn() {
    let mut settings = settings();
    for position in 0..5 {
        settings.nav.activate_position(position);
        drawn(&settings, &format!("page-{:?}", settings.page()));
    }
}

#[test]
fn every_card_has_its_settings() {
    let mut settings = settings();
    for section in Section::ALL {
        settings.sub = Some(Sub::Card(section));
        drawn(&settings, &format!("card-{section:?}"));
    }
}

#[test]
fn the_pages_under_a_card_are_drawn() {
    let mut settings = settings();
    for sub in [Sub::Appearance, Sub::Scripts, Sub::WeatherStyle, Sub::AddTiles, Sub::TileStyle, Sub::YourTiles, Sub::Scenes] {
        settings.sub = Some(sub);
        drawn(&settings, &format!("sub-{sub:?}"));
    }
    // Their forms open: a tile, a script and a scene being written.
    settings.custom_form = Some(Custom { name: "Backup".into(), ..Default::default() });
    settings.sub = Some(Sub::YourTiles);
    drawn(&settings, "form-tile");
    settings.script_form = Some(ScriptCard { name: "Disk".into(), ..Default::default() });
    settings.sub = Some(Sub::Scripts);
    drawn(&settings, "form-script");
    settings.scene_form = Some(Scene { name: "Evening".into(), ..Default::default() });
    settings.sub = Some(Sub::Scenes);
    drawn(&settings, "form-scene");
}

#[test]
fn the_search_is_drawn() {
    let mut settings = settings();
    for query in ["weather", "tile", "clock", "zzzz nothing"] {
        _ = settings.update(Message::Search(query.into()));
        assert_eq!(settings.search, query);
        drawn(&settings, &format!("search-{}", query.replace(' ', "-")));
    }
    // Found: a card's settings have that word in them.
    _ = settings.update(Message::Search("weather".into()));
    assert!(!settings.found.is_empty());
}
