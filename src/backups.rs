// SPDX-License-Identifier: GPL-3.0-only

//! Local backup & snapshot status: checks Timeshift snapshots, Snapper Btrfs
//! snapshots, and systemd backup/restic/borg timers, flagging stale backups.

use jiff::Timestamp;

use crate::i18n::T;

/// Status of one detected backup/snapshot source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub tool: String,
    pub label: String,
    /// Age of the latest snapshot in hours, if known.
    pub age_hours: Option<u64>,
    pub detail: String,
}

impl Source {
    pub fn is_stale(&self, warn_days: u16) -> bool {
        let limit = u64::from(warn_days.max(1)) * 24;
        self.age_hours.is_none_or(|h| h >= limit)
    }

    /// A source whose latest run was `age_hours` ago (None: never, or not known).
    fn aged(tool: &str, label: String, age_hours: Option<u64>) -> Self {
        let detail = age_hours.map_or_else(|| "—".into(), format_age);
        Self { tool: tool.into(), label, age_hours, detail }
    }
}

/// Parses a Timeshift snapshot directory name like `2026-12-05_14-30-00`,
/// which is in local time.
pub fn parse_timeshift_name(name: &str) -> Option<Timestamp> {
    local(jiff::civil::DateTime::strptime("%Y-%m-%d_%H-%M-%S", name).ok()?)
}

fn local(dt: jiff::civil::DateTime) -> Option<Timestamp> {
    jiff::tz::TimeZone::system().to_ambiguous_zoned_datetime(dt).compatible().ok().map(|z| z.timestamp())
}

/// Whole hours from `then` to `now`; none for a time yet to come.
fn hours_since(now: Timestamp, then: Timestamp) -> u64 {
    now.as_second().saturating_sub(then.as_second()).max(0) as u64 / 3600
}

/// Formats an age in hours as a concise string ("3 h", "2 d"): the units'
/// international signs, so not translated.
pub fn format_age(hours: u64) -> String {
    if hours < 1 {
        "< 1 h".into()
    } else if hours < 48 {
        format!("{hours} h")
    } else {
        format!("{} d", hours / 24)
    }
}

/// Timeshift's snapshots, from a listing of the folders it keeps them in.
fn parse_timeshift(listing: &str, now: Timestamp) -> Option<Source> {
    let latest = listing.lines().filter_map(|name| parse_timeshift_name(name.trim())).max()?;
    Some(Source::aged("Timeshift", "Timeshift".into(), Some(hours_since(now, latest))))
}

/// Parses `snapper --csvout list`. Its columns differ by version and
/// options, so the date's is found by its name in the header.
pub fn parse_snapper_csv(out: &str, now: Timestamp) -> Option<Source> {
    let mut lines = out.lines();
    let date_at = lines.next()?.split(',').position(|column| column.trim() == "date")?;
    // The current system (snapshot 0) has no date.
    let dates: Vec<&str> = lines.filter_map(|line| line.split(',').nth(date_at)).map(str::trim).filter(|d| !d.is_empty()).collect();
    if dates.is_empty() {
        return None;
    }
    let latest = dates.iter().filter_map(|d| d.replace(' ', "T").parse::<jiff::civil::DateTime>().ok().and_then(local)).max();
    Some(Source::aged("Snapper", "Btrfs / Snapper".into(), latest.map(|l| hours_since(now, l))))
}

/// Parses `systemctl list-timers --all --output=json` for backup/restic/borg timers.
pub fn parse_backup_timers(out: &str, now: Timestamp) -> Vec<Source> {
    let Ok(timers) = serde_json::from_str::<Vec<serde_json::Value>>(out) else {
        return Vec::new();
    };
    timers
        .iter()
        .filter_map(|timer| {
            let unit = timer.get("unit")?.as_str()?;
            let lower = unit.to_ascii_lowercase();
            if !["backup", "restic", "borg", "timeshift"].iter().any(|word| lower.contains(word)) {
                return None;
            }
            // Microseconds; 0 for a timer that never ran.
            let last = timer.get("last").and_then(|v| v.as_i64()).filter(|us| *us > 0);
            let age = last.and_then(|us| Timestamp::from_microsecond(us).ok()).map(|then| hours_since(now, then));
            Some(Source::aged("systemd", unit.trim_end_matches(".timer").to_string(), age))
        })
        .collect()
}

/// Scans all local backup & snapshot sources.
pub async fn scan(custom_cmd: String) -> Vec<Source> {
    let now = Timestamp::now();
    let mut sources = Vec::new();

    // Listed on the host (a sandbox doesn't see them), quietly where there are none.
    let timeshift = "ls -1 /run/timeshift/backup/timeshift/snapshots /timeshift/snapshots 2>/dev/null; true";
    if let Ok(listing) = crate::host::output("sh", &["-c", timeshift], 4).await {
        sources.extend(parse_timeshift(&listing, now));
    }

    if let Ok(out) = crate::host::output("snapper", &["--csvout", "list"], 4).await {
        sources.extend(parse_snapper_csv(&out, now));
    }

    for args in [
        &["list-timers", "--all", "--output=json"][..],
        &["--user", "list-timers", "--all", "--output=json"][..],
    ] {
        if let Ok(out) = crate::host::output("systemctl", args, 4).await {
            for s in parse_backup_timers(&out, now) {
                if !sources.iter().any(|existing| existing.label == s.label) {
                    sources.push(s);
                }
            }
        }
    }

    let cmd = custom_cmd.trim();
    if !cmd.is_empty() {
        // Succeeding: fresh, with its first line; failing: stale, with why.
        let (age_hours, detail) = match crate::host::output("sh", &["-c", cmd], 6).await {
            Ok(out) => (Some(0), out.lines().next().unwrap_or_default().trim().to_string()),
            Err(err) => (None, err.lines().next().unwrap_or("—").to_string()),
        };
        sources.push(Source { tool: "sh".into(), label: T.backups_custom_cmd.to_string(), age_hours, detail });
    }

    sources
}

/// Made-up sources for a preview's screenshots.
pub fn preview() -> Vec<Source> {
    vec![
        Source::aged("Timeshift", "Timeshift".into(), Some(5)),
        Source::aged("systemd", "restic-home".into(), Some(26)),
        Source::aged("systemd", "borg-nas".into(), Some(11 * 24)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeshift_and_snapper_parsing() {
        let ts = parse_timeshift_name("2026-12-05_14-30-00").expect("valid");
        assert!(parse_timeshift_name("not-a-date").is_none());
        assert!(parse_timeshift_name("/timeshift/snapshots:").is_none());

        let now = ts.checked_add(jiff::Span::new().hours(26)).unwrap();
        let listing = "/timeshift/snapshots:\n2026-12-01_09-00-00\n2026-12-05_14-30-00\n";
        assert_eq!(parse_timeshift(listing, now).expect("timeshift").age_hours, Some(26));
        assert!(parse_timeshift("", now).is_none());

        // As snapper 0.10 prints it: the date is not where older ones had it.
        let csv = "config,subvolume,number,default,active,type,pre-number,date,user,used-space,cleanup,description,userdata\n\
root,/,0,yes,yes,single,,,root,,,current,\n\
root,/,41,no,no,single,,2026-12-04 10:00:00,root,16384,timeline,timeline,\n\
root,/,42,no,no,single,,2026-12-05 14:30:00,root,16384,timeline,timeline,\n";
        let src = parse_snapper_csv(csv, now).expect("snapper");
        assert_eq!(src.age_hours, Some(26));
        assert_eq!(src.detail, "26 h");
        assert!(!src.is_stale(2));
        assert!(src.is_stale(1));
        // No date column, or no snapshot with one: not a source.
        assert!(parse_snapper_csv("number,type\n1,single\n", now).is_none());
        assert!(parse_snapper_csv("number,date\n0,\n", now).is_none());

        assert_eq!(format_age(0), "< 1 h");
        assert_eq!(format_age(12), "12 h");
        assert_eq!(format_age(72), "3 d");
    }

    #[test]
    fn backup_timers_are_picked_by_name() {
        let now = Timestamp::from_second(1_800_000_000).unwrap();
        let ran = (now.as_second() - 5 * 3600) * 1_000_000;
        let json = format!(
            r#"[{{"next":0,"left":0,"last":{ran},"passed":0,"unit":"restic-home.timer","activates":"restic-home.service"}},
                {{"next":0,"left":0,"last":0,"passed":0,"unit":"borg-nas.timer","activates":"borg-nas.service"}},
                {{"next":0,"left":0,"last":{ran},"passed":0,"unit":"fstrim.timer","activates":"fstrim.service"}}]"#
        );
        let sources = parse_backup_timers(&json, now);
        assert_eq!(sources.len(), 2);
        assert_eq!((sources[0].label.as_str(), sources[0].age_hours), ("restic-home", Some(5)));
        assert!(!sources[0].is_stale(1));
        // Never ran: stale, whatever the limit.
        assert_eq!((sources[1].label.as_str(), sources[1].age_hours), ("borg-nas", None));
        assert!(sources[1].is_stale(90));
        assert!(parse_backup_timers("not json", now).is_empty());
    }
}
