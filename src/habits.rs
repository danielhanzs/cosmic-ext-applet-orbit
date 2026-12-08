// SPDX-License-Identifier: GPL-3.0-only

//! Daily habit tracker: checkable daily routines with streak counting and
//! 7-day history, persisted locally in `habits.json`.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

const KEPT_DAYS: i64 = 90;

/// One daily habit and the ISO dates (`YYYY-MM-DD`) it was completed on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Habit {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub done_dates: Vec<String>,
}

/// The habits: kept privately, as the user's tiles are.
pub fn load() -> Vec<Habit> {
    crate::config::load_list(crate::config::private("habits.json"), "habits")
}

pub fn save(habits: &[Habit]) {
    if let Some(path) = crate::config::private("habits.json") {
        crate::config::write_private_later(path, serde_json::to_vec_pretty(habits).unwrap_or_default());
    }
}

/// Made-up habits for a preview's screenshots: kept up these days.
pub fn sample(today: Date) -> Vec<Habit> {
    let kept = |id, name: &str, back: &[i64]| Habit {
        id,
        name: name.into(),
        done_dates: back.iter().filter_map(|days| today.checked_sub(jiff::Span::new().days(*days)).ok()).map(|day| day.to_string()).collect(),
    };
    vec![kept(1, "Read", &[0, 1, 2, 3, 5]), kept(2, "Walk", &[1, 2, 4, 6]), kept(3, "Stretch", &[0, 3])]
}

pub fn add(habits: &mut Vec<Habit>, name: String) -> bool {
    let name = name.trim().to_string();
    if name.is_empty() {
        return false;
    }
    let next_id = habits.iter().map(|h| h.id).max().unwrap_or(0).saturating_add(1);
    habits.push(Habit { id: next_id, name, done_dates: Vec::new() });
    true
}

pub fn remove(habits: &mut Vec<Habit>, id: u32) -> bool {
    let before = habits.len();
    habits.retain(|h| h.id != id);
    habits.len() != before
}

pub fn is_done_on(habit: &Habit, day: Date) -> bool {
    let key = day.to_string();
    habit.done_dates.iter().any(|d| d == &key)
}

/// Toggles completion for `day` and prunes dates older than 90 days.
pub fn toggle(habits: &mut [Habit], id: u32, day: Date) -> bool {
    let Some(habit) = habits.iter_mut().find(|h| h.id == id) else { return false };
    let key = day.to_string();
    if let Some(pos) = habit.done_dates.iter().position(|d| d == &key) {
        habit.done_dates.remove(pos);
    } else {
        habit.done_dates.push(key);
    }
    if let Ok(cutoff) = day.checked_sub(jiff::Span::new().days(KEPT_DAYS)) {
        let cut = cutoff.to_string();
        habit.done_dates.retain(|d| *d >= cut);
    }
    true
}

/// Consecutive completed days ending today (or yesterday if not yet done today).
pub fn streak(habit: &Habit, today: Date) -> u32 {
    crate::pomodoro::streak_of(|day| is_done_on(habit, day), today)
}

/// Completion flags for the last 7 days ending at `today` (oldest first).
pub fn last_7_days(habit: &Habit, today: Date) -> [bool; 7] {
    std::array::from_fn(|i| today.checked_sub(jiff::Span::new().days(6 - i as i64)).is_ok_and(|day| is_done_on(habit, day)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn toggle_streak_and_week() {
        let mut list = Vec::new();
        assert!(add(&mut list, "Water".into()));
        let id = list[0].id;
        let d1 = date(2026, 12, 4);
        let d2 = date(2026, 12, 5);
        let d3 = date(2026, 12, 6);

        assert!(toggle(&mut list, id, d1));
        assert!(toggle(&mut list, id, d2));
        assert_eq!(streak(&list[0], d3), 2);
        assert!(toggle(&mut list, id, d3));
        assert_eq!(streak(&list[0], d3), 3);

        let w = last_7_days(&list[0], d3);
        assert_eq!(w, [false, false, false, false, true, true, true]);

        // Unchecking today drops streak back to 2.
        assert!(toggle(&mut list, id, d3));
        assert_eq!(streak(&list[0], d3), 2);
        assert!(remove(&mut list, id));
        assert!(list.is_empty());
    }

    #[test]
    fn a_missed_day_breaks_the_streak_and_old_days_go() {
        let mut list = Vec::new();
        add(&mut list, "Read".into());
        assert!(!add(&mut list, "  ".into()));
        let id = list[0].id;
        let today = date(2026, 12, 6);
        for day in [date(2026, 8, 1), date(2026, 12, 2), date(2026, 12, 3), date(2026, 12, 5)] {
            toggle(&mut list, id, day);
        }
        // Yesterday counts while today isn't done; the 4th was missed.
        assert_eq!(streak(&list[0], today), 1);
        assert_eq!(last_7_days(&list[0], today), [false, false, true, true, false, true, false]);
        // More than 90 days back: dropped with the next change.
        assert_eq!(list[0].done_dates, ["2026-12-02", "2026-12-03", "2026-12-05"]);
        toggle(&mut list, id, today);
        assert_eq!(streak(&list[0], today), 2);
        assert!(!toggle(&mut list, id + 1, today));
    }
}
