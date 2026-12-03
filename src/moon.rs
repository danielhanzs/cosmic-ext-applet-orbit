// SPDX-License-Identifier: GPL-3.0-only

//! The moon's phase, from its mean month: off by a day at most, enough for
//! the weather's night icon and the calendar's marks.

use jiff::{Timestamp, civil, tz::TimeZone};

/// The mean synodic month, in days.
const MONTH: f64 = 29.530588853;
/// A new moon: 2000-01-06 18:14 UTC, in Unix seconds.
const NEW: f64 = 947_182_440.0;

/// How far through its month the moon is at `at`, 0 to 1: 0 new, 0.5 full.
pub fn phase(at: Timestamp) -> f64 {
    ((at.as_second() as f64 - NEW) / 86_400.0 / MONTH).rem_euclid(1.0)
}

/// How much of the face is lit at `phase`, 0 to 1.
pub fn illumination(phase: f64) -> f64 {
    (1.0 - (phase * std::f64::consts::TAU).cos()) / 2.0
}

#[allow(dead_code)] // Named for a label to come; drawn from `phase` now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    New,
    WaxingCrescent,
    FirstQuarter,
    WaxingGibbous,
    Full,
    WaningGibbous,
    LastQuarter,
    WaningCrescent,
}

#[allow(dead_code)]
impl Phase {
    /// The nearest of the eight.
    pub fn at(phase: f64) -> Self {
        use Phase::*;
        [New, WaxingCrescent, FirstQuarter, WaxingGibbous, Full, WaningGibbous, LastQuarter, WaningCrescent]
            [(phase * 8.0).round() as usize % 8]
    }
}

/// Whether the moon turns full (true) or new (false) during `date` in `tz`.
pub fn mark(date: civil::Date, tz: &TimeZone) -> Option<bool> {
    let start = phase(date.to_zoned_datetime(tz.clone()).ok()?.timestamp());
    let end = phase(date.tomorrow().ok()?.to_zoned_datetime(tz.clone()).ok()?.timestamp());
    if end < start {
        Some(false)
    } else if start < 0.5 && end >= 0.5 {
        Some(true)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    /// Days apart on the month's circle.
    fn off(a: f64, b: f64) -> f64 {
        let d = (a - b).rem_euclid(1.0);
        d.min(1.0 - d) * MONTH
    }

    #[test]
    fn finds_published_moons() {
        // USNO's: full 2024-01-25 17:54, new 2024-02-09 22:59, full 2026-12-24 01:28 (UTC).
        assert!(off(phase(at("2024-01-25T17:54Z")), 0.5) < 1.0);
        assert!(off(phase(at("2024-02-09T22:59Z")), 0.0) < 1.0);
        assert!(off(phase(at("2026-12-24T01:28Z")), 0.5) < 1.0);
        let utc = TimeZone::UTC;
        let marked = |day: i8, full| (day - 1..=day + 1).any(|d| mark(civil::date(2024, 1, d), &utc) == Some(full));
        assert!(marked(25, true));
        assert!(marked(11, false));
        assert_eq!(mark(civil::date(2024, 1, 18), &utc), None);
        // March 2024: new on the 10th, full on the 25th, one day each.
        let days: Vec<_> = (1..=31).filter_map(|d| mark(civil::date(2024, 3, d), &utc)).collect();
        assert_eq!(days, [false, true]);
    }

    #[test]
    fn names_phases() {
        assert_eq!(Phase::at(0.0), Phase::New);
        assert_eq!(Phase::at(0.98), Phase::New);
        assert_eq!(Phase::at(0.12), Phase::WaxingCrescent);
        assert_eq!(Phase::at(0.25), Phase::FirstQuarter);
        assert_eq!(Phase::at(0.5), Phase::Full);
        assert_eq!(Phase::at(0.62), Phase::WaningGibbous);
        assert_eq!(Phase::at(0.75), Phase::LastQuarter);
        assert_eq!(Phase::at(0.87), Phase::WaningCrescent);
        assert!((illumination(0.5) - 1.0).abs() < 1e-9 && illumination(0.0) < 1e-9);
    }
}
