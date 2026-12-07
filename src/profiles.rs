// SPDX-License-Identifier: GPL-3.0-only

//! Popup Layouts: built-in everyday Starter layouts and user-created Saved
//! layouts. Strictly snapshots and mutates popup layout topology only —
//! never personal card data, credentials, Scenes, or Desktop widget stacks.

use crate::config::{DesktopStack, Layout, Prefs, ScriptCard, Section};

pub const MAX_PROFILES: usize = 16;
pub const MAX_NAME_LEN: usize = 48;

const fn yes() -> bool {
    true
}

/// A saved layout profile snapshot. Can store Popup layout topology, Desktop
/// widget stacks, or both (`has_popup` + `desktop_stacks`). Never holds
/// personal card data, credentials, or Scenes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PopupLayout {
    pub name: String,
    #[serde(default = "yes")]
    pub has_popup: bool,
    pub layout: Layout,
    pub columns: Option<u8>,
    pub column_slots: [u8; 3],
    pub islands: bool,
    pub dense: bool,
    pub compact: bool,
    pub sections: Vec<Section>,
    pub placement: Vec<(Section, u8)>,
    pub pinned: Vec<Section>,
    /// Optional desktop widget stacks snapshot. `None` leaves the desktop untouched.
    pub desktop_stacks: Option<Vec<DesktopStack>>,
    /// Cards pinned on desktop that also stay visible in the popup (used when `desktop_stacks` is `Some`).
    pub desktop_popup_also: Vec<Section>,
}

impl Default for PopupLayout {
    fn default() -> Self {
        Self {
            name: String::new(),
            has_popup: true,
            layout: Layout::Dropdown,
            columns: None,
            column_slots: [2, 2, 2],
            islands: false,
            dense: false,
            compact: false,
            sections: vec![Section::Status],
            placement: Vec::new(),
            pinned: Vec::new(),
            desktop_stacks: None,
            desktop_popup_also: Vec::new(),
        }
    }
}

/// Built-in everyday starter layout identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StarterKind {
    Minimal,
    Everyday,
    Focus,
    Dashboard,
}

impl StarterKind {
    pub const ALL: [StarterKind; 4] = [
        StarterKind::Minimal,
        StarterKind::Everyday,
        StarterKind::Focus,
        StarterKind::Dashboard,
    ];
}

/// Returns the compile-time built-in Starter layout for `kind`.
/// Never enables opt-in privacy-sensitive cards (like Recent Files) or dev/ops cards.
pub fn starter(kind: StarterKind) -> PopupLayout {
    match kind {
        StarterKind::Minimal => PopupLayout {
            name: "Minimal".into(),
            layout: Layout::Dropdown,
            columns: Some(1),
            column_slots: [2, 2, 2],
            islands: false,
            dense: false,
            compact: false,
            sections: vec![Section::Status, Section::Controls, Section::Island, Section::Notifications],
            placement: Vec::new(),
            pinned: vec![Section::Status, Section::Controls, Section::Island, Section::Notifications],
            ..Default::default()
        },
        StarterKind::Everyday => PopupLayout {
            name: "Everyday".into(),
            layout: Layout::Dropdown,
            columns: Some(1),
            column_slots: [2, 2, 2],
            islands: false,
            dense: false,
            compact: false,
            sections: vec![
                Section::Status,
                Section::Controls,
                Section::Calendar,
                Section::Weather,
                Section::Island,
                Section::Notifications,
            ],
            placement: Vec::new(),
            pinned: vec![Section::Status, Section::Controls, Section::Calendar, Section::Weather],
            ..Default::default()
        },
        StarterKind::Focus => PopupLayout {
            name: "Focus".into(),
            layout: Layout::Side,
            columns: Some(1),
            column_slots: [2, 2, 2],
            islands: true,
            dense: false,
            compact: false,
            sections: vec![
                Section::Status,
                Section::Controls,
                Section::Calendar,
                Section::Tasks,
                Section::Notes,
                Section::Clocks,
                Section::Notifications,
            ],
            placement: Vec::new(),
            pinned: vec![Section::Status, Section::Controls, Section::Calendar, Section::Tasks, Section::Notes],
            ..Default::default()
        },
        StarterKind::Dashboard => PopupLayout {
            name: "Dashboard".into(),
            layout: Layout::Dropdown,
            columns: Some(2),
            column_slots: [2, 2, 2],
            islands: true,
            dense: false,
            compact: false,
            sections: vec![
                Section::Status,
                Section::Controls,
                Section::Calendar,
                Section::Weather,
                Section::Audio,
                Section::Tasks,
                Section::Notes,
                Section::Clipboard,
                Section::Island,
                Section::Notifications,
            ],
            placement: Vec::new(),
            pinned: vec![Section::Status, Section::Controls, Section::Calendar, Section::Weather],
            ..Default::default()
        },
    }
}

fn normalized_columns(layout: Layout, columns: Option<u8>) -> u8 {
    let default = match layout {
        Layout::Fullscreen => 3,
        Layout::Dropdown | Layout::Side | Layout::SideLeft => 1,
    };
    columns.unwrap_or(default).clamp(1, 3)
}

fn clamp_slots(slots: [u8; 3]) -> [u8; 3] {
    [slots[0].clamp(1, 5), slots[1].clamp(1, 5), slots[2].clamp(1, 5)]
}

/// Captures popup layout, desktop widget stacks, or both depending on flags.
pub fn capture_scoped(name: &str, prefs: &Prefs, include_popup: bool, include_desktop: bool) -> PopupLayout {
    PopupLayout {
        name: name.trim().chars().take(MAX_NAME_LEN).collect(),
        has_popup: include_popup,
        layout: prefs.layout,
        columns: Some(prefs.columns() as u8),
        column_slots: clamp_slots(prefs.column_slots),
        islands: prefs.islands,
        dense: prefs.dense,
        compact: prefs.compact,
        sections: if include_popup { prefs.sections.clone() } else { Vec::new() },
        placement: if include_popup { prefs.placement.clone() } else { Vec::new() },
        pinned: if include_popup { prefs.pinned.clone() } else { Vec::new() },
        desktop_stacks: include_desktop.then(|| prefs.desktop_stacks.clone()),
        desktop_popup_also: if include_desktop { prefs.desktop_popup_also.clone() } else { Vec::new() },
    }
}

/// Saves a profile with explicit Popup and/or Desktop scope. Returns `false` if
/// name is empty, both scopes are false, or `MAX_PROFILES` is reached.
pub fn save_scoped(profiles: &mut Vec<PopupLayout>, prefs: &Prefs, name: &str, include_popup: bool, include_desktop: bool) -> bool {
    if !include_popup && !include_desktop {
        return false;
    }
    let trimmed: String = name.trim().chars().take(MAX_NAME_LEN).collect();
    if trimmed.is_empty() {
        return false;
    }
    let snap = capture_scoped(&trimmed, prefs, include_popup, include_desktop);
    if let Some(existing) = profiles.iter_mut().find(|p| p.name.eq_ignore_ascii_case(&trimmed)) {
        *existing = snap;
        return true;
    }
    if profiles.len() >= MAX_PROFILES {
        return false;
    }
    profiles.push(snap);
    true
}

/// Applies `profile` to `prefs` without touching personal data, credentials,
/// or Scenes. Updates popup topology if `profile.has_popup` is true, and
/// updates Desktop widget stacks if `profile.desktop_stacks` is `Some`.
/// Enforces `Section::Status`, clamps geometry, deduplicates sections, and
/// filters dead `Section::Script(id)` references. Returns `true` if anything changed.
pub fn apply(prefs: &mut Prefs, profile: &PopupLayout, scripts: &[ScriptCard]) -> bool {
    let mut changed = false;

    if profile.has_popup {
        let cols = normalized_columns(profile.layout, profile.columns);
        let slots = clamp_slots(profile.column_slots);

        let mut sections: Vec<Section> = Vec::with_capacity(profile.sections.len() + 1);
        for &sec in &profile.sections {
            if matches!(sec, Section::Script(id) if !scripts.iter().any(|s| s.id == id)) {
                continue;
            }
            if !sections.contains(&sec) {
                sections.push(sec);
            }
        }
        if !sections.contains(&Section::Status) {
            tracing::warn!("profiles: layout '{}' lacked Section::Status; restoring it", profile.name);
            sections.insert(0, Section::Status);
        }

        let max_col = cols.saturating_sub(1);
        let mut placement: Vec<(Section, u8)> = Vec::new();
        for &(sec, col) in &profile.placement {
            if sections.contains(&sec) && !placement.iter().any(|(s, _)| *s == sec) {
                placement.push((sec, col.min(max_col)));
            }
        }

        let mut pinned: Vec<Section> = Vec::new();
        for &sec in &profile.pinned {
            if sections.contains(&sec) && !pinned.contains(&sec) {
                pinned.push(sec);
            }
        }

        let popup_changed = prefs.layout != profile.layout
            || prefs.columns() as u8 != cols
            || prefs.column_slots != slots
            || prefs.islands != profile.islands
            || prefs.dense != profile.dense
            || prefs.compact != profile.compact
            || prefs.sections != sections
            || prefs.placement != placement
            || prefs.pinned != pinned;

        if popup_changed {
            prefs.layout = profile.layout;
            prefs.columns = Some(cols);
            prefs.column_slots = slots;
            prefs.islands = profile.islands;
            prefs.dense = profile.dense;
            prefs.compact = profile.compact;
            prefs.sections = sections;
            prefs.placement = placement;
            prefs.pinned = pinned;
            changed = true;
        }
    }

    if let Some(raw_stacks) = &profile.desktop_stacks {
        let mut stacks = raw_stacks.clone();
        for stack in &mut stacks {
            stack.cards.retain(|card| !matches!(card, Section::Script(id) if !scripts.iter().any(|s| s.id == *id)));
        }
        stacks.retain(|stack| !stack.cards.is_empty());
        let pinned_cards: Vec<Section> = stacks.iter().flat_map(|s| s.cards.iter().copied()).collect();
        let popup_also: Vec<Section> = profile
            .desktop_popup_also
            .iter()
            .copied()
            .filter(|c| pinned_cards.contains(c))
            .collect();

        if stacks != prefs.desktop_stacks || popup_also != prefs.desktop_popup_also {
            prefs.desktop_popup_also = popup_also;
            prefs.desktop_panel_hidden.retain(|card| pinned_cards.contains(card));
            if prefs.desktop_hide_panel_info {
                let new_cards: Vec<Section> = pinned_cards
                    .iter()
                    .copied()
                    .filter(|card| card.has_panel_info() && !prefs.is_pinned(*card) && !prefs.desktop_panel_hidden.contains(card))
                    .collect();
                prefs.desktop_panel_hidden.extend(new_cards);
            }
            prefs.desktop_stacks = stacks;
            changed = true;
        }
    }

    if changed {
        tracing::info!(
            name = profile.name.as_str(),
            popup = profile.has_popup,
            desktop = profile.desktop_stacks.is_some(),
            "profiles: applied profile"
        );
    }
    changed
}

/// Checks whether `prefs` structurally matches every facet stored in `profile`.
pub fn matches(prefs: &Prefs, profile: &PopupLayout) -> bool {
    if !profile.has_popup && profile.desktop_stacks.is_none() {
        return false;
    }
    let popup_ok = if profile.has_popup {
        let cols = normalized_columns(profile.layout, profile.columns);
        prefs.layout == profile.layout
            && prefs.columns() as u8 == cols
            && clamp_slots(prefs.column_slots) == clamp_slots(profile.column_slots)
            && prefs.islands == profile.islands
            && prefs.dense == profile.dense
            && prefs.compact == profile.compact
            && prefs.sections == profile.sections
            && prefs.placement == profile.placement
    } else {
        true
    };
    let desktop_ok = match &profile.desktop_stacks {
        Some(stacks) => prefs.desktop_stacks == *stacks,
        None => true,
    };
    popup_ok && desktop_ok
}

/// Returns `true` if `prefs` matches any built-in Starter layout or Saved profile.
pub fn matches_any(prefs: &Prefs, saved: &[PopupLayout]) -> bool {
    StarterKind::ALL.iter().any(|&k| matches(prefs, &starter(k)))
        || saved.iter().any(|p| matches(prefs, p))
}

/// Single-slot cushion: captures BOTH current popup layout and current desktop
/// stacks into `previous` ONLY when leaving an unsaved/custom state.
pub fn capture_previous_if_unsaved(previous: &mut Option<PopupLayout>, prefs: &Prefs, saved: &[PopupLayout]) {
    if !matches_any(prefs, saved) {
        *previous = Some(capture_scoped("", prefs, true, true));
    }
}

/// Saves the current popup layout under `name` (case-insensitive upsert, capped
/// at `MAX_PROFILES`). Returns `true` if saved.
#[cfg_attr(not(test), allow(dead_code))]
pub fn save(profiles: &mut Vec<PopupLayout>, prefs: &Prefs, name: &str) -> bool {
    save_scoped(profiles, prefs, name, true, false)
}

/// Deletes a saved layout by name (case-insensitive). Returns `true` if removed.
pub fn delete(profiles: &mut Vec<PopupLayout>, name: &str) -> bool {
    let before = profiles.len();
    let target = name.trim();
    profiles.retain(|p| !p.name.eq_ignore_ascii_case(target));
    profiles.len() != before
}

/// Scrubs all `Section::Script(_)` entries from saved profiles (both popup and
/// desktop facets) so imported settings ("Settings only") cannot activate local
/// script cards on click.
pub fn scrub_scripts(profiles: &mut [PopupLayout]) {
    let is_script = |s: &Section| matches!(s, Section::Script(_));
    for profile in profiles {
        profile.sections.retain(|s| !is_script(s));
        profile.placement.retain(|(s, _)| !is_script(s));
        profile.pinned.retain(|s| !is_script(s));
        if let Some(stacks) = &mut profile.desktop_stacks {
            for stack in stacks.iter_mut() {
                stack.cards.retain(|s| !is_script(s));
            }
            stacks.retain(|stack| !stack.cards.is_empty());
        }
        profile.desktop_popup_also.retain(|s| !is_script(s));
    }
}

/// Removes a specific deleted script ID from every saved profile (both popup
/// and desktop facets) so a recycled script ID cannot silently hijack an older
/// profile.
pub fn prune_script(profiles: &mut [PopupLayout], script_id: u32) {
    let target = Section::Script(script_id);
    for profile in profiles {
        profile.sections.retain(|&s| s != target);
        profile.placement.retain(|&(s, _)| s != target);
        profile.pinned.retain(|&s| s != target);
        if let Some(stacks) = &mut profile.desktop_stacks {
            for stack in stacks.iter_mut() {
                stack.cards.retain(|&s| s != target);
            }
            stacks.retain(|stack| !stack.cards.is_empty());
        }
        profile.desktop_popup_also.retain(|&s| s != target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{DesktopStack, WidgetProfile};
    use crate::weather::Place;

    #[test]
    fn starter_layouts_keep_status_and_exclude_dev_cards() {
        let forbidden = [
            Section::Docker,
            Section::Services,
            Section::Ssh,
            Section::Ports,
            Section::Vms,
            Section::Tailscale,
            Section::Git,
            Section::Uptime,
            Section::Backups,
            Section::HomeAssistant,
            Section::Usage,
            Section::RecentFiles,
        ];
        for kind in StarterKind::ALL {
            let p = starter(kind);
            assert!(p.sections.contains(&Section::Status), "{kind:?} must include Status");
            for bad in forbidden {
                assert!(!p.sections.contains(&bad), "{kind:?} must not include {bad:?}");
            }
        }
        // Minimal starter is strictly offline (no Weather).
        assert!(!starter(StarterKind::Minimal).sections.contains(&Section::Weather));
    }

    #[test]
    fn capture_and_apply_preserve_personal_data_and_desktop_stacks() {
        let mut prefs = Prefs::default();
        prefs.weather_place = Some(Place { name: "Budapest".into(), region: "Hungary".into(), latitude: 47.5, longitude: 19.0 });
        prefs.muted_apps = vec!["chat".into()];
        prefs.desktop_stacks = vec![DesktopStack { id: 1, cards: vec![Section::Calendar], ..Default::default() }];
        prefs.widget_profiles = vec![WidgetProfile { name: "Desk".into(), stacks: prefs.desktop_stacks.clone() }];
        prefs.seen_version = "2.1.0".into();

        let focus = starter(StarterKind::Focus);
        assert!(apply(&mut prefs, &focus, &[]));
        assert_eq!(prefs.layout, Layout::Side);
        assert!(prefs.sections.contains(&Section::Tasks));
        assert!(prefs.sections.contains(&Section::Notes));
        // Personal data and desktop widgets untouched:
        assert_eq!(prefs.weather_place.as_ref().map(|p| p.name.as_str()), Some("Budapest"));
        assert_eq!(prefs.muted_apps, vec!["chat"]);
        assert_eq!(prefs.desktop_stacks.len(), 1);
        assert_eq!(prefs.widget_profiles.len(), 1);
        assert_eq!(prefs.seen_version, "2.1.0");
    }

    #[test]
    fn apply_enforces_status_clamps_geometry_and_prunes_dead_scripts() {
        let mut prefs = Prefs::default();
        let bad = PopupLayout {
            name: "Broken".into(),
            layout: Layout::Dropdown,
            columns: Some(9),
            column_slots: [0, 9, 3],
            islands: true,
            dense: false,
            compact: false,
            sections: vec![Section::Calendar, Section::Calendar, Section::Script(1), Section::Script(99)],
            placement: vec![(Section::Calendar, 8), (Section::Script(99), 2), (Section::Weather, 1)],
            pinned: vec![Section::Calendar, Section::Script(99), Section::Weather],
            ..Default::default()
        };
        let scripts = vec![ScriptCard { id: 1, name: "Disk".into(), command: "df".into(), interval_secs: 60 }];
        assert!(apply(&mut prefs, &bad, &scripts));
        assert_eq!(prefs.sections[0], Section::Status);
        assert_eq!(prefs.sections, vec![Section::Status, Section::Calendar, Section::Script(1)]);
        assert_eq!(prefs.columns, Some(3));
        assert_eq!(prefs.column_slots, [1, 5, 3]);
        assert_eq!(prefs.placement, vec![(Section::Calendar, 2)]);
        assert_eq!(prefs.pinned, vec![Section::Calendar]);
    }

    #[test]
    fn save_delete_upsert_and_cap_work() {
        let prefs = Prefs::default();
        let mut list = Vec::new();
        assert!(!save(&mut list, &prefs, "   "));
        assert!(save(&mut list, &prefs, "Daily"));
        assert!(save(&mut list, &prefs, "daily"));
        assert_eq!(list.len(), 1);
        for i in 0..25 {
            save(&mut list, &prefs, &format!("Layout {i}"));
        }
        assert_eq!(list.len(), MAX_PROFILES);
        assert!(delete(&mut list, "Daily"));
        assert!(!delete(&mut list, "Nonexistent"));
    }

    #[test]
    fn scrub_and_prune_remove_script_references() {
        let mut list = vec![PopupLayout {
            name: "WithScripts".into(),
            sections: vec![Section::Status, Section::Script(1), Section::Script(2)],
            placement: vec![(Section::Script(1), 1), (Section::Script(2), 2)],
            pinned: vec![Section::Script(1), Section::Script(2)],
            ..Default::default()
        }];
        prune_script(&mut list, 1);
        assert_eq!(list[0].sections, vec![Section::Status, Section::Script(2)]);
        assert_eq!(list[0].placement, vec![(Section::Script(2), 2)]);
        assert_eq!(list[0].pinned, vec![Section::Script(2)]);

        scrub_scripts(&mut list);
        assert_eq!(list[0].sections, vec![Section::Status]);
        assert!(list[0].placement.is_empty());
        assert!(list[0].pinned.is_empty());
    }

    #[test]
    fn previous_layout_cushion_keeps_original_unsaved_state_across_multiple_clicks() {
        let mut prefs = Prefs::default();
        prefs.sections = vec![Section::Status, Section::Controls, Section::Habits];
        let mut previous = None;

        // First jump from unsaved custom layout -> captures original layout.
        capture_previous_if_unsaved(&mut previous, &prefs, &[]);
        apply(&mut prefs, &starter(StarterKind::Minimal), &[]);
        assert!(previous.as_ref().is_some_and(|p| p.sections.contains(&Section::Habits)));

        // Second jump (Minimal -> Dashboard) -> must NOT overwrite original cushion!
        capture_previous_if_unsaved(&mut previous, &prefs, &[]);
        apply(&mut prefs, &starter(StarterKind::Dashboard), &[]);
        assert!(previous.as_ref().is_some_and(|p| p.sections.contains(&Section::Habits)));
        assert!(matches(&prefs, &starter(StarterKind::Dashboard)));
    }

    #[test]
    fn save_scoped_captures_and_restores_desktop_only_and_combined_profiles() {
        let mut prefs = Prefs::default();
        prefs.layout = Layout::Side;
        prefs.desktop_stacks = vec![DesktopStack { id: 1, cards: vec![Section::Calendar, Section::Weather], ..Default::default() }];
        prefs.desktop_popup_also = vec![Section::Calendar];

        let mut profiles = Vec::new();
        assert!(!save_scoped(&mut profiles, &prefs, "Empty", false, false));
        assert!(save_scoped(&mut profiles, &prefs, "DeskOnly", false, true));
        assert!(save_scoped(&mut profiles, &prefs, "Full", true, true));
        assert_eq!(profiles.len(), 2);
        assert!(!profiles[0].has_popup);
        assert!(profiles[0].desktop_stacks.is_some());
        assert!(profiles[1].has_popup && profiles[1].desktop_stacks.is_some());

        // Mutate both popup and desktop
        prefs.layout = Layout::Dropdown;
        prefs.desktop_stacks.clear();
        prefs.desktop_popup_also.clear();

        // Applying DeskOnly restores desktop stacks while leaving popup Dropdown untouched!
        assert!(apply(&mut prefs, &profiles[0], &[]));
        assert_eq!(prefs.layout, Layout::Dropdown);
        assert_eq!(prefs.desktop_stacks.len(), 1);
        assert_eq!(prefs.desktop_popup_also, vec![Section::Calendar]);
        assert!(matches(&prefs, &profiles[0]));

        // Applying Full restores popup Side too!
        assert!(apply(&mut prefs, &profiles[1], &[]));
        assert_eq!(prefs.layout, Layout::Side);
        assert!(matches(&prefs, &profiles[1]));
    }

    #[test]
    fn scrub_and_prune_also_clean_desktop_stacks_in_profiles() {
        let mut list = vec![PopupLayout {
            name: "DeskScripts".into(),
            has_popup: false,
            desktop_stacks: Some(vec![
                DesktopStack { id: 1, cards: vec![Section::Script(1), Section::Calendar], ..Default::default() },
                DesktopStack { id: 2, cards: vec![Section::Script(2)], ..Default::default() },
            ]),
            desktop_popup_also: vec![Section::Script(1), Section::Calendar],
            ..Default::default()
        }];
        prune_script(&mut list, 1);
        assert_eq!(list[0].desktop_stacks.as_ref().unwrap()[0].cards, vec![Section::Calendar]);
        assert_eq!(list[0].desktop_popup_also, vec![Section::Calendar]);

        scrub_scripts(&mut list);
        // Stack 2 became empty and is dropped.
        assert_eq!(list[0].desktop_stacks.as_ref().unwrap().len(), 1);
        assert_eq!(list[0].desktop_stacks.as_ref().unwrap()[0].cards, vec![Section::Calendar]);
    }

    #[test]
    fn previous_cushion_restores_both_popup_and_desktop_and_legacy_json_defaults_popup_only() {
        let legacy: PopupLayout = serde_json::from_str(r#"{"name":"Old","sections":["Status","Controls"]}"#).unwrap();
        assert!(legacy.has_popup);
        assert!(legacy.desktop_stacks.is_none());

        let mut prefs = Prefs::default();
        prefs.sections = vec![Section::Status, Section::Controls, Section::Habits];
        prefs.desktop_stacks = vec![DesktopStack { id: 1, cards: vec![Section::Notes], ..Default::default() }];
        let mut previous = None;
        capture_previous_if_unsaved(&mut previous, &prefs, &[]);

        let clear_desk = PopupLayout {
            name: "ClearDesk".into(),
            has_popup: false,
            desktop_stacks: Some(Vec::new()),
            ..Default::default()
        };
        assert!(apply(&mut prefs, &clear_desk, &[]));
        assert!(prefs.desktop_stacks.is_empty());

        assert!(apply(&mut prefs, previous.as_ref().unwrap(), &[]));
        assert_eq!(prefs.desktop_stacks.len(), 1);
        assert!(prefs.sections.contains(&Section::Habits));
    }
}
