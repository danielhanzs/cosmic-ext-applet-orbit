// SPDX-License-Identifier: GPL-3.0-only

//! A card at work, for a recording: `ORBIT_PREVIEW=demo:tasks` opens the
//! popup with that card alone, on made-up data, and does on it what a hand
//! would, a move at a time.
//!
//! The moves are the card's own messages, so what's recorded is what a click
//! does. Only ones that stay in the applet, or that the next move undoes
//! (do not disturb, keeping awake): none starts, stops, sends or deletes
//! anything of the user's.

use std::time::{Duration, SystemTime};

use cosmic::iced::widget::text_editor::{Action, Edit};
use jiff::civil;

use super::{App, Message, Tile, preview};
use crate::{
    calendar::Event,
    config::Section,
    media,
    notifications::{self, Notification},
    weather,
};

/// A made-up notification's id: none of the daemon's, so it's let through
/// where a preview keeps the real ones out.
pub(super) const MADE_UP: u32 = u32::MAX;

/// The card a demo is of: the `demo:tasks` among ORBIT_PREVIEW's options.
pub(super) fn card() -> Option<Section> {
    let preview = preview()?;
    let name = preview.split(',').find_map(|option| option.strip_prefix("demo:"))?;
    Section::ALL.into_iter().find(|s| format!("{s:?}").eq_ignore_ascii_case(name))
}

/// The day a calendar's demo picks, and what's on it: two days on, or back
/// where that's another month.
pub(super) fn day(today: civil::Date) -> (civil::Date, Vec<Event>) {
    let on = today.saturating_add(jiff::Span::new().days(2));
    let day = if on.month() == today.month() { on } else { today.saturating_add(jiff::Span::new().days(-2)) };
    let at = |hour, minute| civil::time(hour, minute, 0, 0);
    (day, vec![Event::timed("Design review", at(10, 0), at(10, 45)), Event::timed("Lunch with Anna", at(12, 30), at(13, 30))])
}

fn note(app: &str, icon: &str, summary: &str, body: &str) -> Message {
    Message::Notification(notifications::Event::New(Notification {
        id: MADE_UP,
        app: app.into(),
        icon: icon.into(),
        summary: summary.into(),
        body: body.into(),
        actions: Vec::new(),
        time: SystemTime::now(),
        // Nothing of it is the daemon's to close.
        restored: true,
        transient: true,
        key: 0,
        snoozed_until: None,
        otp: notifications::otp_code(summary, body),
    }))
}

/// `text` a letter at a time from `at`, as `to` takes what's typed so far.
fn typed(at: f32, text: &str, to: fn(String) -> Message) -> Vec<(f32, Message)> {
    text.char_indices().enumerate().map(|(n, (i, c))| (at + n as f32 * 0.09, to(text[..i + c.len_utf8()].to_string()))).collect()
}

impl App {
    /// The card's settings for its demo, whatever the user's are, and what
    /// it shows there from the first frame: read as the popup opens, the
    /// made-up lists would come a moment after it.
    pub(super) fn stage(&mut self, card: Section) {
        let today = self.now.date();
        let prefs = &mut self.prefs;
        prefs.sections = vec![card];
        prefs.columns = Some(1);
        prefs.compact = false;
        prefs.entrance = crate::config::Entrance::None;
        self.updated = None;
        match card {
            Section::Controls => {
                for tile in [Tile::Dnd, Tile::KeepAwake] {
                    if !prefs.tiles.contains(&tile) {
                        prefs.tiles.push(tile);
                    }
                }
            }
            Section::Weather => {
                prefs.weather_hourly = true;
                let place = |name: &str, region: &str, latitude, longitude| weather::Place { name: name.into(), region: region.into(), latitude, longitude };
                prefs.weather_places = vec![place("Tokyo", "Japan", 35.6895, 139.6917), place("Reykjavik", "Iceland", 64.1355, -21.8954)];
            }
            Section::Notifications => prefs.notifications_open = true,
            Section::Clocks if prefs.clocks.is_empty() => prefs.clocks = vec!["America/New_York".into(), "Asia/Tokyo".into()],
            Section::Services => {
                prefs.pinned_services = vec!["system:nginx.service".into()];
                self.services = Some(crate::services::preview());
            }
            // Five seconds before the popup opens, and two more to its pause at 0:44.
            Section::Island => self.media = Some(media::preview("Slow Morning", "Northern Lights Trio", true, 37)),
            Section::Tasks => self.tasks = Some(crate::tasks::preview(today)),
            Section::Ssh => self.ssh_hosts = crate::dev::preview_hosts(),
            Section::Docker => {
                let stacks = crate::docker::preview();
                self.docker_open.extend(stacks.first().map(|s| s.name.clone()));
                self.docker = Some(stacks);
            }
            Section::Tailscale => {
                self.tailscale_open = true;
                self.tailscale = Some(crate::tailscale::preview());
            }
            Section::Windows => {
                self.open_windows = crate::workspaces::preview_windows();
                self.installed_apps = [
                    ("com.system76.CosmicEdit", "accessories-text-editor-symbolic"),
                    ("org.mozilla.firefox", "web-browser-symbolic"),
                    ("com.system76.CosmicTerm", "utilities-terminal-symbolic"),
                    ("com.system76.CosmicFiles", "system-file-manager-symbolic"),
                ]
                .into_iter()
                .map(|(id, icon)| crate::apps::DesktopApp {
                    id: id.into(),
                    name: id.into(),
                    comment: String::new(),
                    icon: icon.into(),
                    exec: String::new(),
                    terminal: false,
                    wm_class: id.into(),
                    name_folded: id.to_lowercase(),
                    search_key: id.to_lowercase(),
                })
                .collect();
                self.window_thumbs.clear();
                for t in crate::workspaces::preview_thumbs() {
                    self.window_thumbs.insert(
                        t.id,
                        cosmic::iced::widget::image::Handle::from_rgba(t.width, t.height, t.rgba),
                    );
                }
            }
            Section::Clipboard => {
                self.clipboard_open = false;
                self.clipboard_query.clear();
                self.clipboard_history = crate::clipboard::sample();
                self.clipboard_thumbs.clear();
                self.clipboard_thumbs.extend(crate::clipboard::sample_thumbs().into_iter().map(|(file, thumb)| (file, Some(super::picture(thumb)))));
            }
            Section::Habits => {
                self.habits = crate::habits::sample(today);
            }
            Section::Git => {
                self.git_repos = crate::git::preview();
            }
            Section::Uptime => {
                prefs.uptime_endpoints = vec![
                    crate::uptime::Endpoint { name: "orbit.dhanzs.dev".into(), target: "https://orbit.dhanzs.dev".into() },
                    crate::uptime::Endpoint { name: "API Gateway".into(), target: "https://api.example.com".into() },
                    crate::uptime::Endpoint { name: "Home NAS".into(), target: "10.0.0.10".into() },
                    crate::uptime::Endpoint { name: "Staging DB".into(), target: "10.0.0.42".into() },
                ];
                self.uptime_statuses = crate::uptime::preview();
            }
            Section::Backups => {
                self.backups = crate::backups::preview();
            }
            Section::RecentFiles => {
                self.prefs.recent_files_open = true;
                self.recent_files = crate::recent_files::preview();
                self.recent_file_thumbs.clear();
                for ((path, ts), thumb) in crate::recent_files::sample_thumbs_for(&self.recent_files) {
                    self.recent_file_thumbs.insert(path, (ts, Some(super::picture(thumb))));
                }
            }
            Section::HomeAssistant => {
                prefs.ha_url = "http://homeassistant.local:8123".into();
                prefs.ha_token = "demo".into();
                self.ha_entities = crate::homeassistant::preview();
            }
            _ => {}
        }
    }

    /// The demo's moves, each with its seconds after the popup opens (before
    /// it, below zero).
    pub(super) fn script(&self, card: Section) -> Vec<(f32, Message)> {
        let today = self.now.date();
        let s = String::from;
        match card {
            Section::Controls => vec![
                (1.0, Message::TileClick(Tile::Dnd)),
                (2.6, Message::TileClick(Tile::Dnd)),
                (3.8, Message::TileClick(Tile::KeepAwake)),
                (5.4, Message::TileClick(Tile::KeepAwake)),
            ],
            Section::Calendar => vec![
                (1.0, Message::ToggleCalendar),
                (2.4, Message::NextMonth),
                (3.2, Message::NextMonth),
                (4.2, Message::Today),
                (5.2, Message::Day(day(today).0)),
            ],
            // The other places read before the popup opens: shown at once.
            Section::Weather => vec![
                (-3.0, Message::WeatherPlace(1)),
                (-2.5, Message::WeatherPlace(2)),
                (-2.0, Message::WeatherPlace(0)),
                (1.0, Message::ToggleWeather),
                (3.0, Message::WeatherPlace(1)),
                (4.4, Message::WeatherPlace(2)),
                (5.8, Message::WeatherPlace(0)),
            ],
            Section::Notifications => vec![
                (0.8, note("Mail", "mail-message-new-symbolic", "Anna", "Lunch tomorrow?")),
                (1.8, note("Messages", "chat-symbolic", "Ben", "Running five minutes late")),
                (2.8, note("Mail", "mail-message-new-symbolic", "Weekly report", "Your summary is ready")),
                (4.0, Message::NotificationGroup(s("Mail"))),
                (5.4, Message::NotificationsDismissApp(s("Messages"))),
            ],
            Section::Island => vec![
                (2.0, Message::Media(Some(media::preview("Slow Morning", "Northern Lights Trio", false, 44)))),
                (3.4, Message::Media(Some(media::preview("Slow Morning", "Northern Lights Trio", true, 44)))),
                (4.8, Message::Media(Some(media::preview("Harbour Lights", "Northern Lights Trio", true, 0)))),
            ],
            Section::Audio => vec![(1.2, Message::ToggleMixer)],
            Section::System => vec![(2.0, Message::ProcessesBy(true)), (4.4, Message::ProcessesBy(false))],
            Section::Tasks => {
                let mut moves = typed(0.8, "Buy flowers", Message::TaskInput);
                moves.extend([
                    (2.2, Message::AddTask),
                    (3.4, Message::CompleteTask(s("Book the train tickets"))),
                    (4.6, Message::CompleteTask(s("Water the plants"))),
                ]);
                moves
            }
            Section::Clocks => {
                let mut moves = typed(0.8, "5 tea", Message::TimerInput);
                moves.push((1.8, Message::StartTimer(Duration::from_secs(5 * 60), s("tea"))));
                moves.extend(typed(2.8, "12 pasta", Message::TimerInput));
                moves.push((4.0, Message::StartTimer(Duration::from_secs(12 * 60), s("pasta"))));
                moves
            }
            Section::Notes => {
                let mut moves: Vec<(f32, Message)> = "- [ ] Milk\n- [ ] Stamps"
                    .chars()
                    .enumerate()
                    .map(|(n, c)| (0.8 + n as f32 * 0.09, Message::Note(Action::Edit(if c == '\n' { Edit::Enter } else { Edit::Insert(c) }))))
                    .collect();
                moves.extend([(3.8, Message::NoteCheck(0)), (5.0, Message::NoteCheck(1))]);
                moves
            }
            Section::Docker => vec![
                (1.2, Message::DockerStack(s("blog"))),
                (2.8, Message::DockerStack(s("shop"))),
                (4.4, Message::DockerStack(s("shop"))),
            ],
            Section::Services => {
                let mut moves = typed(1.0, "post", Message::ServicesQuery);
                moves.extend([(2.6, Message::PinService(s("system:postgresql.service"))), (3.8, Message::ServicesQuery(String::new()))]);
                moves
            }
            Section::Usage => vec![(2.0, Message::UsageRefresh)],
            Section::Ssh => {
                let mut moves = typed(1.0, "web", Message::SshInput);
                moves.push((2.8, Message::SshInput(String::new())));
                moves.extend(typed(3.6, "db", Message::SshInput));
                moves
            }
            Section::Ports => {
                let mut moves = typed(1.2, "80", Message::PortsQuery);
                moves.extend([(3.0, Message::PortsQuery(String::new())), (4.0, Message::PortsRefresh)]);
                moves
            }
            Section::Windows => vec![
                (1.6, Message::WindowClose(s("demo-4"))),
                (3.6, Message::WindowsCapture),
            ],
            Section::Clipboard => {
                let mut moves = vec![
                    (0.8, Message::ClipboardToggle),
                    (2.2, Message::ClipboardPin(4)),
                ];
                moves.extend(typed(3.2, "cargo", Message::ClipboardQuery));
                moves.push((5.0, Message::ClipboardQuery(String::new())));
                moves
            }
            Section::Habits => {
                let mut moves = vec![
                    (1.0, Message::HabitToggle(2)),
                    (2.2, Message::HabitToggle(3)),
                ];
                moves.extend(typed(3.2, "Read 20 pages", Message::HabitInput));
                moves.push((5.0, Message::HabitAdd));
                moves
            }
            Section::Git => vec![(2.2, Message::GitRefresh)],
            Section::Uptime => vec![(2.2, Message::UptimeRefresh)],
            Section::Backups => vec![(2.2, Message::BackupsRefresh)],
            Section::HomeAssistant => vec![
                (1.2, Message::HaToggle(s("light.desk"))),
                (2.6, Message::HaToggle(s("switch.heater"))),
                (4.2, Message::HaToggle(s("light.desk"))),
            ],
            Section::Tailscale => vec![
                (1.6, Message::TailscalePeersToggle),
                (3.2, Message::TailscalePeersToggle),
                (4.8, Message::TailscaleRefresh),
            ],
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_a_letter_at_a_time() {
        let moves = typed(1.0, "né", Message::SshInput);
        assert!(matches!(&moves[..], [(a, Message::SshInput(n)), (b, Message::SshInput(ne))] if n == "n" && ne == "né" && *a == 1.0 && *b > *a));
    }

    #[test]
    fn the_picked_day_is_of_this_month() {
        for (y, m, d) in [(2026, 12, 3), (2026, 12, 30), (2026, 12, 31), (2027, 2, 28), (2027, 1, 1)] {
            let today = civil::date(y, m, d);
            let (day, events) = day(today);
            assert_eq!(day.month(), today.month(), "{today}");
            assert_ne!(day, today);
            assert_eq!(events.len(), 2);
        }
    }
}
