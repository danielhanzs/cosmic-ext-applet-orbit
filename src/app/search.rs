// SPDX-License-Identifier: GPL-3.0-only

//! Typing on the popup: the tiles and cards that match, and settings to open.

use super::*;

/// Lowercase, accents and hyphens off: "Hálózat" is "halozat", "Wi-Fi" is "wifi".
fn fold(s: &str) -> String {
    icu::normalizer::DecomposingNormalizer::new_nfd()
        .normalize(&s.to_lowercase())
        .chars()
        // The accents, apart from their letters now.
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c) && *c != '-')
        .collect()
}

/// What's typed is in the text, case, accents and word order aside.
pub(super) fn matches(query: &str, text: &str) -> bool {
    let folded_text = fold(text);
    let folded_query = fold(query);
    folded_query.split_whitespace().all(|word| folded_text.contains(word))
}

impl App {
    /// The tiles shown whose name or line under it matches.
    pub(super) fn tile_hits(&self) -> Vec<Tile> {
        self.prefs
            .tiles
            .iter()
            .copied()
            .filter(|t| self.available(*t))
            .filter(|t| {
                let view = self.tile(*t);
                matches(&self.query, &view.title) || matches(&self.query, &view.subtitle)
            })
            .collect()
    }

    /// A card as found: whole if its name matches; of the controls, the
    /// tiles that match.
    pub(super) fn found(&self, section: Section) -> Option<(Element<'_, Message>, Look)> {
        let name = match section {
            Section::Script(id) => self.prefs.scripts.iter().find(|c| c.id == id).map(|c| c.name.as_str()).unwrap_or_default(),
            _ => section_name(section),
        };
        if matches(&self.query, name) {
            return self.section(section);
        }
        let hits = if section == Section::Controls { self.tile_hits() } else { Vec::new() };
        (!hits.is_empty()).then(|| (self.tiles_of(&hits), Look::Padded))
    }

    /// Settings to open: Orbit's (None), or a card's page.
    pub(super) fn settings_hits(&self) -> Vec<Option<Section>> {
        let mut hits: Vec<_> = Section::ALL.into_iter().filter(|s| matches(&self.query, section_name(*s))).take(3).map(Some).collect();
        if matches(&self.query, T.orbit_settings) || matches(&self.query, T.card_settings) {
            hits.insert(0, None);
        }
        hits
    }

    /// What's typed, if it's a sum or a conversion: worked out.
    fn sum(&self) -> Option<(String, String)> {
        crate::calc::answer(&self.query, i18n::decimal_comma())
    }

    /// Quick timer or alarm command from the search bar: "timer 10 tea", "alarm 7:30 wake".
    fn quick_action(&self) -> Option<(String, &'static str, Message)> {
        let (cmd, rest) = self.query.trim().split_once(char::is_whitespace)?;
        let rest = rest.trim();
        if cmd.eq_ignore_ascii_case("timer") {
            let (length, name) = crate::alarms::timer(rest)?;
            let label = if name.is_empty() {
                pomodoro::clock(length)
            } else {
                format!("{} · {}", crate::alarms::title(&name), pomodoro::clock(length))
            };
            return Some((label, "preferences-system-time-symbolic", Message::StartTimer(length, name)));
        }
        if cmd.eq_ignore_ascii_case("alarm") {
            let (time, name) = crate::alarms::alarm(rest)?;
            let label = if name.is_empty() {
                i18n::clock(time)
            } else {
                format!("{} · {}", crate::alarms::title(&name), i18n::clock(time))
            };
            return Some((label, "alarm-symbolic", Message::QuickAlarm(time, name)));
        }
        None
    }

    /// Enter: quick command, else sum copied, else first tile pressed, else first settings opened.
    pub(super) fn first_hit(&self) -> Option<Message> {
        if let Some((_, _, msg)) = self.quick_action() {
            return Some(msg);
        }
        if let Some((value, _)) = self.sum() {
            return Some(Message::Copy(value));
        }
        match self.tile_hits().first() {
            Some(tile) => Some(Message::TileClick(*tile)),
            None => self.settings_hits().first().map(|s| Message::OpenCardSettings(*s)),
        }
    }

    /// Quick timer/alarm row under the search line.
    pub(super) fn quick_line(&self) -> Option<(Element<'_, Message>, Look)> {
        let (label, icon_name, msg) = self.quick_action()?;
        Some((
            self.card_item(icon::from_name(icon_name).into(), label, Some(T.section_clocks.to_string()), false, Some(msg)),
            Look::Padded,
        ))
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
    pub(super) fn sum_line(&self) -> Option<(Element<'_, Message>, Look)> {
        let (value, unit) = self.sum()?;
        let icon_name = flourish::copy_icon(self.copied.as_ref(), &value);
        let title = format!("= {value} {unit}").trim_end().to_string();
        Some((self.card_item(icon::from_name(icon_name).into(), title, None, false, Some(Message::Copy(value))), Look::Padded))
    }

    /// Under what's found: settings to open; nothing found and none, a line saying so.
    pub(super) fn search_end(&self, found: bool) -> Option<(Element<'_, Message>, Look)> {
        let hits = self.settings_hits();
        if hits.is_empty() {
            return (!found).then(|| (text::body(T.no_matches).into(), Look::Padded));
        }
        let column = hits.into_iter().fold(widget::Column::new().spacing(2), |column, hit| {
            let (icon_name, title) = match hit {
                Some(s) => (crate::settings::section_icon(s), section_name(s)),
                None => ("preferences-system-symbolic", T.orbit_settings),
            };
            let subtitle = hit.map(|_| T.card_settings.to_string());
            column.push(self.card_item(icon::from_name(icon_name).into(), title, subtitle, false, Some(Message::OpenCardSettings(hit))))
        });
        Some((column.into(), Look::Padded))
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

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
