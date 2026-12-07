// SPDX-License-Identifier: GPL-3.0-only

//! Typing on the popup: open windows, installed applications (Start Menu /
//! launcher), tiles, cards, quick commands, calculator, and settings to open.

use super::*;

use crate::apps::fold;

/// A result the arrow keys can stand on, and Enter runs: which of what's
/// shown is lit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SelectedHit {
    Quick,
    Sum,
    Window(usize),
    App(usize),
    Tile(Tile),
    Settings(usize),
}

fn matches_folded(folded_query: &str, text: &str) -> bool {
    if folded_query.trim().is_empty() {
        return true;
    }
    let folded_text = fold(text);
    folded_query.split_whitespace().all(|word| folded_text.contains(word))
}

fn words_match_pre_folded(query_words: &[&str], pre_folded: &str) -> bool {
    query_words.iter().all(|w| pre_folded.contains(w))
}

/// How well an app answers the words: its name starting with the first (0),
/// its name holding them all (1), only what else is known of it (2). None:
/// not at all.
fn app_rank(words: &[&str], app: &crate::apps::DesktopApp) -> Option<u8> {
    if !words_match_pre_folded(words, &app.search_key) {
        None
    } else if app.name_folded.starts_with(words[0]) {
        Some(0)
    } else {
        Some(if words_match_pre_folded(words, &app.name_folded) { 1 } else { 2 })
    }
}

/// Results under a caption, `slots` deciding how many go side by side (1 to 3).
fn hits_grid<'a>(caption: &'static str, slots: usize, cells: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let per_row = match slots {
        0..=2 => 1,
        3..=4 => 2,
        _ => 3,
    };
    let mut column = widget::Column::new().spacing(4).push(text::caption(caption));
    let mut cells = cells.into_iter().map(|cell| container(cell).width(Length::Fill).into()).peekable();
    while cells.peek().is_some() {
        let row: Vec<Element<'a, Message>> = cells.by_ref().take(per_row).collect();
        let fill = (row.len()..per_row).map(|_| widget::space().width(Length::Fill).into());
        column = column.push(widget::Row::with_children(row).extend(fill).spacing(6).width(Length::Fill));
    }
    column.into()
}

impl App {
    /// Open windows matching the query by title or app_id.
    pub(super) fn window_hits(&self) -> Vec<&workspaces::OpenWindow> {
        let fq = fold(&self.query);
        let words: Vec<&str> = fq.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        self.open_windows
            .iter()
            .filter(|w| {
                let hay = format!("{} {}", fold(&w.title), fold(&w.app_id));
                words_match_pre_folded(&words, &hay)
            })
            // ponytail: the first six; the Windows card has them all.
            .take(6)
            .collect()
    }

    /// Installed desktop applications matching the query (prefix matches ranked first).
    pub(super) fn app_hits(&self) -> Vec<&crate::apps::DesktopApp> {
        let fq = fold(&self.query);
        let words: Vec<&str> = fq.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut ranked: Vec<_> = self.installed_apps.iter().filter_map(|app| Some((app_rank(&words, app)?, app))).collect();
        // Stable: among equals, the order they were listed in.
        ranked.sort_by_key(|(rank, _)| *rank);
        // ponytail: the best eight; more words narrow it.
        ranked.into_iter().take(8).map(|(_, app)| app).collect()
    }

    /// The tiles shown whose name or line under it matches, and whether it
    /// was the name.
    fn tile_matches(&self) -> Vec<(Tile, bool)> {
        let fq = fold(&self.query);
        self.prefs
            .tiles
            .iter()
            .copied()
            .filter(|t| self.available(*t))
            .filter_map(|t| {
                let view = self.tile(t);
                let named = matches_folded(&fq, &view.title);
                (named || matches_folded(&fq, &view.subtitle)).then_some((t, named))
            })
            .collect()
    }

    /// A card as found: whole if its name matches; of the controls, the
    /// tiles that match, `picked` of them lit.
    pub(super) fn found(&self, section: Section, picked: Option<Tile>) -> Option<(Element<'_, Message>, Look)> {
        let fq = fold(&self.query);
        let name = match section {
            Section::Script(id) => self.prefs.scripts.iter().find(|c| c.id == id).map(|c| c.name.as_str()).unwrap_or_default(),
            _ => section_name(section),
        };
        if matches_folded(&fq, name) {
            return self.section(section);
        }
        let hits: Vec<Tile> = if section == Section::Controls { self.tile_matches().into_iter().map(|(tile, _)| tile).collect() } else { Vec::new() };
        (!hits.is_empty()).then(|| (self.tiles_of(&hits, picked), Look::Padded))
    }

    /// Settings to open: Orbit's (None), or a card's page.
    pub(super) fn settings_hits(&self) -> Vec<Option<Section>> {
        let fq = fold(&self.query);
        let mut hits: Vec<_> = Section::ALL
            .into_iter()
            .filter(|s| matches_folded(&fq, section_name(*s)))
            .take(3)
            .map(Some)
            .collect();
        if matches_folded(&fq, T.orbit_settings) || matches_folded(&fq, T.card_settings) {
            hits.insert(0, None);
        }
        hits
    }

    /// What's typed, if it's a sum or a conversion: worked out.
    fn sum(&self) -> Option<(String, String)> {
        crate::calc::answer(&self.query, i18n::decimal_comma())
    }

    /// Quick command from the search bar:
    /// "timer 10 tea", "alarm 7:30 wake", "todo Buy milk", "note Remember X",
    /// "ssh host", "docker restart web", "habit Read".
    fn quick_action(&self) -> Option<(String, &'static str, &'static str, Message)> {
        let trimmed = self.query.trim();
        if !self.prefs.sections.contains(&Section::RecentFiles) && !self.prefs.is_pinned(Section::RecentFiles) {
            let fq = fold(trimmed);
            let section_fq = fold(T.section_recent_files);
            if matches!(
                fq.as_str(),
                "recent" | "recent files" | "downloads" | "screenshots" | "legutobbi" | "letoltesek"
            ) || (!section_fq.is_empty() && fq == section_fq)
            {
                return Some((
                    T.recent_files_enable.to_string(),
                    "document-open-recent-symbolic",
                    T.section_recent_files,
                    Message::EnableRecentFiles,
                ));
            }
        }
        let (cmd, rest) = trimmed.split_once(char::is_whitespace)?;
        let rest = rest.trim();
        if rest.is_empty() {
            return None;
        }
        if cmd.eq_ignore_ascii_case("timer") {
            let (length, name) = crate::alarms::timer(rest)?;
            let label = if name.is_empty() {
                pomodoro::clock(length)
            } else {
                format!("{} · {}", crate::alarms::title(&name), pomodoro::clock(length))
            };
            return Some((label, "preferences-system-time-symbolic", T.section_clocks, Message::StartTimer(length, name)));
        }
        if cmd.eq_ignore_ascii_case("alarm") {
            let (time, name) = crate::alarms::alarm(rest)?;
            let label = if name.is_empty() {
                i18n::clock(time)
            } else {
                format!("{} · {}", crate::alarms::title(&name), i18n::clock(time))
            };
            return Some((label, "alarm-symbolic", T.section_clocks, Message::QuickAlarm(time, name)));
        }
        if cmd.eq_ignore_ascii_case("todo") {
            return Some((rest.to_string(), "checkbox-checked-symbolic", T.section_tasks, Message::QuickTask(rest.to_string())));
        }
        if cmd.eq_ignore_ascii_case("note") {
            return Some((rest.to_string(), "accessories-text-editor-symbolic", T.section_notes, Message::QuickNote(rest.to_string())));
        }
        if cmd.eq_ignore_ascii_case("ssh") {
            let target = self
                .ssh_hosts
                .iter()
                .find(|h| h.name.to_ascii_lowercase().contains(&rest.to_ascii_lowercase()))
                .map(|h| h.name.clone())
                .unwrap_or_else(|| rest.to_string());
            return Some((format!("ssh {target}"), "utilities-terminal-symbolic", "SSH", Message::Ssh(target)));
        }
        if cmd.eq_ignore_ascii_case("docker") {
            let (verb, name) = rest.split_once(char::is_whitespace)?;
            let action: &'static str = match verb.to_ascii_lowercase().as_str() {
                "start" => "start",
                "stop" => "stop",
                "restart" => "restart",
                _ => return None,
            };
            let needle = name.trim().to_ascii_lowercase();
            if needle.is_empty() {
                return None;
            }
            if let Some(stacks) = &self.docker {
                for stack in stacks {
                    for c in &stack.containers {
                        if c.service.to_ascii_lowercase().contains(&needle) {
                            return Some((
                                format!("docker {action} {}", c.service),
                                "applications-system-symbolic",
                                "Docker",
                                Message::DockerContainer(action, c.id.clone()),
                            ));
                        }
                    }
                }
            }
        }
        if cmd.eq_ignore_ascii_case("habit") {
            return Some((rest.to_string(), "emblem-ok-symbolic", T.section_habits, Message::HabitQuickAdd(rest.to_string())));
        }
        None
    }

    /// Every result the keys can reach, in the order Enter prefers them: a
    /// command or a sum, a tile by its name (as before there were windows
    /// and apps to find), windows, apps, tiles by the line under their
    /// name, settings.
    fn navigable_hits(&self) -> Vec<(SelectedHit, Message)> {
        let mut hits = Vec::new();
        if let Some((_, _, _, msg)) = self.quick_action() {
            hits.push((SelectedHit::Quick, msg));
        } else if let Some((value, _)) = self.sum() {
            hits.push((SelectedHit::Sum, Message::Copy(value)));
        }
        let (named, other): (Vec<_>, Vec<_>) = self.tile_matches().into_iter().partition(|(_, named)| *named);
        let tile = |(tile, _)| (SelectedHit::Tile(tile), Message::TileClick(tile));
        hits.extend(named.into_iter().map(tile));
        for (i, win) in self.window_hits().into_iter().enumerate() {
            hits.push((SelectedHit::Window(i), Message::WindowActivate(win.id.clone())));
        }
        for (i, app) in self.app_hits().into_iter().enumerate() {
            hits.push((SelectedHit::App(i), Message::LaunchApp(app.id.clone())));
        }
        hits.extend(other.into_iter().map(tile));
        for (i, s) in self.settings_hits().into_iter().enumerate() {
            hits.push((SelectedHit::Settings(i), Message::OpenCardSettings(s)));
        }
        hits
    }

    /// Moves keyboard selection up/down through search results, wrapping around.
    pub(super) fn search_move(&mut self, delta: isize) {
        let len = self.navigable_hits().len();
        if len == 0 {
            self.search_selected = 0;
            return;
        }
        let cur = self.search_selected.min(len - 1) as isize;
        self.search_selected = (cur + delta).rem_euclid(len as isize) as usize;
    }

    /// The result the keys stand on: which it is (to light it) and what
    /// Enter does with it. Asked once a view and handed to its parts: it
    /// looks everything up again.
    pub(super) fn selected_hit(&self) -> Option<(SelectedHit, Message)> {
        let mut hits = self.navigable_hits();
        let at = self.search_selected.min(hits.len().checked_sub(1)?);
        Some(hits.swap_remove(at))
    }

    /// Quick command row under the search line.
    pub(super) fn quick_line(&self, selected: Option<SelectedHit>) -> Option<(Element<'_, Message>, Look)> {
        let (label, icon_name, section_label, msg) = self.quick_action()?;
        Some((
            self.card_item_styled(
                icon::from_name(icon_name).into(),
                label,
                Some(section_label.to_string()),
                false,
                selected == Some(SelectedHit::Quick),
                Some(msg),
            ),
            Look::Padded,
        ))
    }

    /// Matching open windows in the search results (click to focus, × to close).
    pub(super) fn windows_search_card(&self, slots: usize, selected: Option<SelectedHit>) -> Option<(Element<'_, Message>, Look)> {
        let hits = self.window_hits();
        let cells = hits.iter().enumerate().map(|(i, win)| {
            let icon_name = crate::apps::icon_for_app_id(&self.installed_apps, &win.app_id).unwrap_or("focus-windows-symbolic");
            let main = self.card_item_styled(
                icon::from_name(icon_name).into(),
                crate::clipboard::one_line(&win.title, 42),
                Some(T.open_window.to_string()),
                win.active,
                selected == Some(SelectedHit::Window(i)),
                Some(Message::WindowActivate(win.id.clone())),
            );
            let close = super::cards::tip_button("window-close-symbolic", T.close, Some(Message::WindowClose(win.id.clone())));
            widget::Row::new().spacing(4).align_y(Alignment::Center).push(container(main).width(Length::Fill)).push(close).into()
        });
        (!hits.is_empty()).then(|| (hits_grid(T.section_windows, slots, cells.collect()), Look::Padded))
    }

    /// Matching installed desktop apps in the search results (Start Menu launcher).
    pub(super) fn apps_search_card(&self, slots: usize, selected: Option<SelectedHit>) -> Option<(Element<'_, Message>, Look)> {
        let hits = self.app_hits();
        let cells = hits.iter().enumerate().map(|(i, app)| {
            let icon_name = if app.icon.is_empty() { "application-x-executable-symbolic" } else { app.icon.as_str() };
            let subtitle = (!app.comment.is_empty()).then(|| crate::clipboard::one_line(&app.comment, 44));
            self.card_item_styled(icon::from_name(icon_name).into(), app.name.as_str(), subtitle, false, selected == Some(SelectedHit::App(i)), Some(Message::LaunchApp(app.id.clone())))
        });
        (!hits.is_empty()).then(|| (hits_grid(T.installed_apps, slots, cells.collect()), Look::Padded))
    }

    /// Subtle launcher search prompt shown in Fullscreen mode before typing.
    pub(super) fn search_prompt_line(&self) -> (Element<'_, Message>, Look) {
        let row = widget::Row::new()
            .spacing(10)
            .align_y(Alignment::Center)
            .push(icon::from_name("system-search-symbolic").size(16))
            .push(text::caption(T.search_apps_hint).width(Length::Fill));
        (container(row).padding([8, 12]).into(), Look::Flush)
    }

    /// What's typed, and a way to let it go.
    pub(super) fn search_line(&self) -> (Element<'_, Message>, Look) {
        let row = widget::Row::new()
            .spacing(10)
            .align_y(Alignment::Center)
            .push(icon::from_name("system-search-symbolic").size(16))
            .push(text::body(self.query.clone()).width(Length::Fill))
            .push(button::icon(icon::from_name("edit-clear-symbolic")).padding(4).on_press(Message::SearchClear));
        (container(row).padding([6, 10]).into(), Look::Flush)
    }

    /// "= 84" under what's typed: a click (or Enter) copies it.
    pub(super) fn sum_line(&self, selected: Option<SelectedHit>) -> Option<(Element<'_, Message>, Look)> {
        let (value, unit) = self.sum()?;
        let icon_name = flourish::copy_icon(self.copied.as_ref(), &value);
        let title = format!("= {value} {unit}").trim_end().to_string();
        Some((
            self.card_item_styled(
                icon::from_name(icon_name).into(),
                title,
                None,
                false,
                selected == Some(SelectedHit::Sum),
                Some(Message::Copy(value)),
            ),
            Look::Padded,
        ))
    }

    /// Under what's found: settings to open; nothing found and none, a line saying so.
    pub(super) fn search_end(&self, found: bool, selected: Option<SelectedHit>) -> Option<(Element<'_, Message>, Look)> {
        let hits = self.settings_hits();
        if hits.is_empty() {
            return (!found).then(|| (text::body(T.no_matches).into(), Look::Padded));
        }
        let column = hits.into_iter().enumerate().fold(widget::Column::new().spacing(2), |column, (i, hit)| {
            let (handle, title) = match hit {
                Some(s) => (crate::settings::section_icon_handle(s), section_name(s)),
                None => (icon::from_name("preferences-system-symbolic").handle(), T.orbit_settings),
            };
            let subtitle = hit.map(|_| T.card_settings.to_string());
            column.push(self.card_item_styled(
                handle,
                title,
                subtitle,
                false,
                selected == Some(SelectedHit::Settings(i)),
                Some(Message::OpenCardSettings(hit)),
            ))
        });
        Some((column.into(), Look::Padded))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What's typed is in the text, case, accents and word order aside.
    fn matches(query: &str, text: &str) -> bool {
        matches_folded(&fold(query), text)
    }

    #[test]
    fn apps_rank_by_how_their_name_answers() {
        let app = |name: &str, more: &str| crate::apps::DesktopApp {
            id: name.into(),
            name: name.into(),
            comment: String::new(),
            icon: String::new(),
            exec: String::new(),
            terminal: false,
            wm_class: String::new(),
            name_folded: fold(name),
            search_key: fold(&format!("{name} {more}")),
        };
        assert_eq!(app_rank(&["fire"], &app("Firefox", "web browser")), Some(0));
        assert_eq!(app_rank(&["fox"], &app("Firefox", "web browser")), Some(1));
        assert_eq!(app_rank(&["web"], &app("Firefox", "web browser")), Some(2));
        // Every word has to be somewhere.
        assert_eq!(app_rank(&["fire", "mail"], &app("Firefox", "web browser")), None);
    }

    #[test]
    fn matching() {
        assert!(matches("halozat", "Hálózat"));
        assert!(matches("HÁLÓ", "hálózat"));
        assert!(matches("wi", "Wi-Fi"));
        assert!(matches("eroforras", "Erőforrás"));
        assert!(!matches("bluetooth", "Wi-Fi"));
        // Nothing typed: anything goes.
        assert!(matches("", "Wi-Fi"));
        assert!(matches("   ", "Wi-Fi"));
        // Leading/trailing spaces trimmed; accented multi-word queries match.
        assert!(matches("  ne zavarj  ", "Ne zavarjanak"));
        assert!(matches("éjszakai fény", "Éjszakai feny"));
        assert!(matches("café", "Cafe"));
        // Empty target only matches empty/whitespace query.
        assert!(matches("  ", ""));
        assert!(!matches("wifi", ""));
        // Multi-word out-of-order matching.
        assert!(matches("wifi set", "Wi-Fi Settings"));
        assert!(matches("beallitas halozat", "Hálózati beállítások"));
        assert!(!matches("wifi bluetooth", "Wi-Fi Settings"));
    }
}
