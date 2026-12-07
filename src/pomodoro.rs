// SPDX-License-Identifier: GPL-3.0-only

//! A pomodoro timer: focus, then a break, a long one every fourth; each
//! phase starts the next when it ends.

use std::time::{Duration, Instant};

pub const FOCUS: Duration = Duration::from_secs(25 * 60);
pub const BREAK: Duration = Duration::from_secs(5 * 60);
pub const LONG_BREAK: Duration = Duration::from_secs(15 * 60);
/// Focus phases before a long break.
const ROUNDS: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Focus,
    Break,
    LongBreak,
}

#[derive(Debug, Clone)]
pub struct Pomodoro {
    pub phase: Phase,
    /// Focus phases done since the last long break.
    done: u8,
    /// While running: when the phase ends. While paused: what's left.
    ends: Option<Instant>,
    left: Duration,
    /// Total length of the active phase when it started/was reset.
    phase_total: Duration,
    /// Started since the last reset, running or paused.
    started: bool,
    focus: Duration,
    short_break: Duration,
    long_break: Duration,
}

impl Default for Pomodoro {
    fn default() -> Self {
        Self {
            phase: Phase::Focus,
            done: 0,
            ends: None,
            left: FOCUS,
            phase_total: FOCUS,
            started: false,
            focus: FOCUS,
            short_break: BREAK,
            long_break: LONG_BREAK,
        }
    }
}

impl Pomodoro {
    /// Applies custom phase durations (in minutes).
    /// If not yet started, updates the waiting countdown immediately.
    pub fn configure(&mut self, focus_min: u16, break_min: u16, long_break_min: u16) {
        self.focus = Duration::from_secs(u64::from(focus_min.clamp(1, 180)) * 60);
        self.short_break = Duration::from_secs(u64::from(break_min.clamp(1, 60)) * 60);
        self.long_break = Duration::from_secs(u64::from(long_break_min.clamp(1, 120)) * 60);
        if !self.started {
            self.left = self.phase_length(self.phase);
            self.phase_total = self.left;
        }
    }

    pub fn phase_length(&self, phase: Phase) -> Duration {
        match phase {
            Phase::Focus => self.focus,
            Phase::Break => self.short_break,
            Phase::LongBreak => self.long_break,
        }
    }

    /// How far the phase is, 0 to 1.
    pub fn done(&self, now: Instant) -> f32 {
        1.0 - self.remaining(now).as_secs_f32() / self.phase_total.as_secs_f32()
    }

    pub fn running(&self) -> bool {
        self.ends.is_some()
    }

    /// Started at all: running, or paused partway.
    pub fn started(&self) -> bool {
        self.started
    }

    pub fn remaining(&self, now: Instant) -> Duration {
        match self.ends {
            Some(ends) => ends.saturating_duration_since(now),
            None => self.left,
        }
    }

    pub fn start(&mut self, now: Instant) {
        if self.ends.is_none() {
            self.ends = Some(now + self.left);
        }
        self.started = true;
    }

    pub fn pause(&mut self, now: Instant) {
        if let Some(ends) = self.ends.take() {
            self.left = ends.saturating_duration_since(now);
        }
    }

    pub fn reset(&mut self) {
        let (focus, short_break, long_break) = (self.focus, self.short_break, self.long_break);
        *self = Self {
            phase: Phase::Focus,
            done: 0,
            ends: None,
            left: focus,
            phase_total: focus,
            started: false,
            focus,
            short_break,
            long_break,
        };
    }

    /// On to the next phase, running on if this one ran.
    pub fn skip(&mut self, now: Instant) {
        let running = self.running();
        self.started = true;
        self.phase = match self.phase {
            Phase::Focus => {
                self.done += 1;
                if self.done >= ROUNDS {
                    self.done = 0;
                    Phase::LongBreak
                } else {
                    Phase::Break
                }
            }
            Phase::Break | Phase::LongBreak => Phase::Focus,
        };
        self.left = self.phase_length(self.phase);
        self.phase_total = self.left;
        self.ends = running.then(|| now + self.left);
    }

    /// Time focused so far in this focus phase; nothing in a break.
    pub fn focused(&self, now: Instant) -> Duration {
        if self.phase == Phase::Focus { self.phase_total.saturating_sub(self.remaining(now)) } else { Duration::ZERO }
    }

    /// The phase that just began, if the running one ended.
    pub fn tick(&mut self, now: Instant) -> Option<Phase> {
        let ends = self.ends?;
        if now < ends {
            return None;
        }
        // Counted from when it ended, not when we noticed.
        self.skip(ends);
        Some(self.phase)
    }
}

/// "12:34"
pub fn clock(left: Duration) -> String {
    let secs = left.as_secs();
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

/// Minutes focused by day, "2026-12-01" → 75.
pub type Days = std::collections::BTreeMap<String, u32>;

/// Days kept.
const KEPT: i64 = 60;

/// Adds what was focused on `day`, a minute or more; older days drop off.
/// Whether anything was added.
pub fn log(days: &mut Days, day: jiff::civil::Date, focused: Duration) -> bool {
    let minutes = (focused.as_secs() / 60) as u32;
    if minutes == 0 {
        return false;
    }
    *days.entry(day.to_string()).or_default() += minutes;
    // ISO dates sort as they follow each other.
    if let Ok(first) = day.checked_sub(jiff::Span::new().days(KEPT - 1)) {
        days.retain(|d, _| *d >= first.to_string());
    }
    true
}

/// The week of `today`, from the region's first weekday: each day and its minutes.
pub fn week(days: &Days, today: jiff::civil::Date) -> Vec<(jiff::civil::Date, u32)> {
    let start = today.checked_sub(jiff::Span::new().days(crate::i18n::week_offset(today))).unwrap_or(today);
    (0..7)
        .filter_map(|i| start.checked_add(jiff::Span::new().days(i)).ok())
        .map(|d| (d, days.get(&d.to_string()).copied().unwrap_or(0)))
        .collect()
}

/// Days in a row with some focus, back from today, or from yesterday
/// while today has none yet.
pub fn streak(days: &Days, today: jiff::civil::Date) -> u32 {
    streak_of(|d| days.get(&d.to_string()).is_some_and(|m| *m > 0), today)
}

/// Days in a row that are `done`, back from today, or from yesterday
/// while today isn't yet.
pub fn streak_of(done: impl Fn(jiff::civil::Date) -> bool, today: jiff::civil::Date) -> u32 {
    let mut day = if done(today) { today } else { today.yesterday().unwrap_or(today) };
    let mut n = 0;
    while done(day) {
        n += 1;
        let Ok(before) = day.yesterday() else { break };
        day = before;
    }
    n
}

/// Made-up days for a preview's screenshots: this week up to today.
pub fn sample(today: jiff::civil::Date) -> Days {
    let mut days = Days::new();
    for (back, minutes) in [(0, 75), (1, 125), (2, 50), (3, 100), (4, 150), (5, 25), (6, 0)] {
        if let Ok(d) = today.checked_sub(jiff::Span::new().days(back)) {
            days.insert(d.to_string(), minutes);
        }
    }
    days
}

/// "3 h 20 min", "45 min"
pub fn hours_minutes(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// 20-20-20 eye-care break reminder: fires every 20 minutes while enabled.
pub const EYE_CARE_INTERVAL: Duration = Duration::from_secs(20 * 60);

#[derive(Debug, Clone, Default)]
pub struct EyeCare {
    next_break: Option<Instant>,
}

impl EyeCare {
    pub fn set_enabled(&mut self, enabled: bool, now: Instant) {
        self.next_break = enabled.then(|| self.next_break.unwrap_or(now + EYE_CARE_INTERVAL));
    }

    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.next_break.map(|next| next.saturating_duration_since(now))
    }

    /// Returns `true` when 20 minutes have elapsed and schedules the next reminder.
    pub fn tick(&mut self, now: Instant) -> bool {
        let Some(next) = self.next_break else { return false };
        if now >= next {
            self.next_break = Some(now + EYE_CARE_INTERVAL);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_follow_each_other() {
        let t0 = Instant::now();
        let mut p = Pomodoro::default();
        assert!(!p.started());
        p.start(t0);
        assert_eq!(p.tick(t0 + Duration::from_secs(60)), None);
        let mut now = t0;
        let mut seen = Vec::new();
        for _ in 0..8 {
            now = now + p.remaining(now);
            seen.push(p.tick(now).expect("a phase ended"));
        }
        use Phase::*;
        assert_eq!(seen, [Break, Focus, Break, Focus, Break, Focus, LongBreak, Focus]);
        assert!(p.running());
    }

    #[test]
    fn pausing_keeps_what_is_left() {
        let t0 = Instant::now();
        let mut p = Pomodoro::default();
        p.start(t0);
        p.pause(t0 + Duration::from_secs(100));
        assert_eq!(p.remaining(t0 + Duration::from_secs(5000)), FOCUS - Duration::from_secs(100));
        assert_eq!(p.tick(t0 + Duration::from_secs(5000)), None);
        assert_eq!(clock(Duration::from_secs(25 * 60 - 100)), "23:20");
        p.reset();
        assert!(!p.started());
        // Skipped into the long break while paused: still on.
        for _ in 0..7 {
            p.skip(t0);
        }
        assert_eq!(p.phase, Phase::LongBreak);
        assert!(p.started() && !p.running());
    }

    #[test]
    fn focus_is_logged_by_day() {
        let t0 = Instant::now();
        let mut p = Pomodoro::default();
        p.start(t0);
        assert_eq!(p.focused(t0 + Duration::from_secs(150)), Duration::from_secs(150));
        assert_eq!(p.focused(t0 + FOCUS + Duration::from_secs(9)), FOCUS);
        p.skip(t0);
        assert_eq!(p.focused(t0 + Duration::from_secs(150)), Duration::ZERO, "a break");

        let day = jiff::civil::date(2026, 12, 1);
        let mut days = Days::new();
        assert!(!log(&mut days, day, Duration::from_secs(59)), "under a minute");
        assert!(log(&mut days, day, FOCUS));
        assert!(log(&mut days, day, Duration::from_secs(150)));
        assert_eq!(days["2026-12-01"], 27);
        days.insert("2026-10-02".into(), 5);
        days.insert("2026-10-03".into(), 5);
        log(&mut days, day, FOCUS);
        assert_eq!(days.keys().next().map(String::as_str), Some("2026-10-03"), "60 days kept");
        assert_eq!(hours_minutes(200), "3 h 20 min");
        assert_eq!(hours_minutes(45), "45 min");
        assert_eq!(hours_minutes(120), "2 h");

        let mut run = Days::new();
        for d in ["2026-11-27", "2026-11-29", "2026-11-30"] {
            run.insert(d.into(), 25);
        }
        assert_eq!(streak(&run, day), 2, "today not yet: from yesterday");
        run.insert("2026-12-01".into(), 5);
        assert_eq!(streak(&run, day), 3);
        assert_eq!(streak(&run, jiff::civil::date(2026, 12, 3)), 0, "a day missed");

        let week = week(&days, day);
        assert_eq!(week.len(), 7);
        assert!(week.iter().any(|&(d, m)| d == day && m == 52));
    }

    #[test]
    fn custom_durations_and_mid_session_reconfigure() {
        let t0 = Instant::now();
        let mut p = Pomodoro::default();
        p.configure(50, 10, 20);
        assert_eq!(p.remaining(t0), Duration::from_secs(50 * 60));
        assert_eq!(p.done(t0), 0.0);

        p.start(t0);
        let at_1m = t0 + Duration::from_secs(60);
        // Reconfiguring 50/10 -> 15/3 mid-session keeps active phase_total (50m).
        p.configure(15, 3, 10);
        assert_eq!(p.remaining(at_1m), Duration::from_secs(49 * 60));
        assert!((p.done(at_1m) - (1.0 / 50.0)).abs() < 1e-4);
        assert_eq!(p.focused(at_1m), Duration::from_secs(60));

        // Reset picks up newly configured 15/3 durations.
        p.reset();
        assert_eq!(p.remaining(t0), Duration::from_secs(15 * 60));
        p.start(t0);
        let at_2m = t0 + Duration::from_secs(120);
        // Switching 15/3 -> 50/10 mid-session must not inflate focused() to 37m.
        p.configure(50, 10, 20);
        assert_eq!(p.focused(at_2m), Duration::from_secs(120));
        assert!((p.done(at_2m) - (2.0 / 15.0)).abs() < 1e-4);

        // Next phases use the newly configured 50/10/20 lengths.
        p.skip(at_2m);
        assert_eq!(p.phase, Phase::Break);
        assert_eq!(p.remaining(at_2m), Duration::from_secs(10 * 60));
    }

    #[test]
    fn eye_care_fires_every_20_minutes() {
        let t0 = Instant::now();
        let mut eye = EyeCare::default();
        assert!(!eye.tick(t0 + EYE_CARE_INTERVAL));
        eye.set_enabled(true, t0);
        assert!(!eye.tick(t0 + Duration::from_secs(600)));
        assert!(eye.tick(t0 + EYE_CARE_INTERVAL));
        assert!(!eye.tick(t0 + EYE_CARE_INTERVAL + Duration::from_secs(60)));
        assert!(eye.tick(t0 + EYE_CARE_INTERVAL * 2));
        eye.set_enabled(false, t0 + EYE_CARE_INTERVAL * 2);
        assert!(eye.remaining(t0 + EYE_CARE_INTERVAL * 2).is_none());
    }
}
