// SPDX-License-Identifier: GPL-3.0-only

//! Events from the calendars synced to the system: Evolution Data Server,
//! which GNOME Online Accounts (Google, Microsoft, Nextcloud…) fills.

use std::collections::HashMap;

use jiff::{ZonedDateTime, civil, tz::TimeZone};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

const SOURCES: &str = "org.gnome.evolution.dataserver.Sources5";
const FACTORY: &str = "org.gnome.evolution.dataserver.Calendar8";

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub summary: String,
    /// None: all day.
    pub start: Option<civil::Time>,
    pub end: Option<civil::Time>,
    pub location: String,
    /// A video meeting to join, found in the event's text.
    pub link: Option<String>,
    /// Someone's birthday: from contacts, marked so by its calendar.
    pub birthday: bool,
    /// A public holiday: an all-day event of a calendar of holidays.
    pub holiday: bool,
    /// For an all-day event: its own dates, which EDS reads as UTC times and
    /// so lets spill into a neighbouring day.
    days: Option<AllDay>,
}

#[derive(Debug, Clone, PartialEq)]
struct AllDay {
    start: civil::Date,
    /// Days it lasts (DTEND is the day after).
    length: i32,
    /// How it repeats, from its RRULE.
    repeats: Option<&'static str>,
}

impl Event {
    /// A timed event of today, made up: the preview's, the tests'.
    pub fn timed(summary: &str, start: civil::Time, end: civil::Time) -> Self {
        Self { summary: summary.into(), start: Some(start), end: Some(end), location: String::new(), link: None, birthday: false, holiday: false, days: None }
    }

    /// Minutes to its start when it starts within `ahead` minutes; 0 once
    /// begun, for five minutes or until it ends if sooner; None otherwise,
    /// and for an all-day event.
    pub fn coming(&self, now: civil::Time, ahead: i64) -> Option<i64> {
        let start = self.start?;
        if now < start {
            let secs = start.duration_since(now).as_secs();
            return (secs <= ahead * 60).then(|| (secs + 59) / 60);
        }
        let five = start.saturating_add(jiff::Span::new().minutes(5));
        // An end before the start is tomorrow's: past midnight.
        let until = self.end.filter(|end| *end > start).map_or(five, |end| end.min(five));
        (now < until).then_some(0)
    }

    /// Whether it falls on `day`: always for a timed event, as EDS matched
    /// it; for an all-day one, by its own dates and how it repeats.
    fn on(&self, day: civil::Date) -> bool {
        let Some(d) = &self.days else { return true };
        // The latest start of an occurrence on or before `day`.
        let start = match d.repeats {
            None => d.start,
            Some("DAILY") => day,
            Some("WEEKLY") => day.saturating_sub(jiff::Span::new().days(
                (day.weekday().to_monday_zero_offset() as i64 - d.start.weekday().to_monday_zero_offset() as i64).rem_euclid(7),
            )),
            Some("MONTHLY") => {
                // A month without that day (no 31st) has none: the month before.
                let on = |month: civil::Date| month.with().day(d.start.day()).build().ok();
                match on(day) {
                    Some(this) if this <= day => this,
                    _ => on(day.saturating_sub(jiff::Span::new().months(1))).unwrap_or(d.start),
                }
            }
            Some(_) => {
                let this = d.start.with().year(day.year()).build().unwrap_or(d.start);
                if this <= day { this } else { this.saturating_sub(jiff::Span::new().years(1)) }
            }
        };
        start <= day && day < start.saturating_add(jiff::Span::new().days(d.length.max(1) as i64))
    }
}

/// Each day's events of the month `first` starts; None: no calendar service
/// on the system.
pub async fn month(first: civil::Date) -> Option<HashMap<civil::Date, Vec<Event>>> {
    let first = first.first_of_month();
    range(first, first.days_in_month()).await
}

/// Days the agenda shows, today first, unless set otherwise.
#[cfg(test)]
const AGENDA_DAYS: i8 = 7;

/// Each day's events of `days` days from `from`, across months; None: no
/// calendar service on the system.
pub async fn range(from: civil::Date, days: i8) -> Option<HashMap<civil::Date, Vec<Event>>> {
    match read(from, days).await {
        Ok(days) => Some(days),
        Err(err) => {
            tracing::info!("calendars: {err}");
            None
        }
    }
}

/// Today's events; None: no calendar service on the system.
pub async fn day(day: civil::Date) -> Option<Vec<Event>> {
    match read(day, 1).await {
        Ok(mut days) => Some(days.remove(&day).unwrap_or_default()),
        Err(err) => {
            tracing::info!("calendars: {err}");
            None
        }
    }
}

/// The agenda: the days of `count` from `from` that have events, in order.
pub fn agenda(days: &HashMap<civil::Date, Vec<Event>>, from: civil::Date, count: i8) -> Vec<(civil::Date, &[Event])> {
    (0..count as i64)
        .map(|i| from.saturating_add(jiff::Span::new().days(i)))
        .filter_map(|day| Some((day, days.get(&day).map(Vec::as_slice).filter(|e| !e.is_empty())?)))
        .collect()
}

/// The event counted down to: its name and its day ("2026-12-24").
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Countdown {
    pub name: String,
    pub date: String,
}

impl Countdown {
    pub fn to(event: &Event, day: civil::Date) -> Self {
        Self { name: event.summary.clone(), date: day.to_string() }
    }

    /// Days to go from `today` (0: it's today); None once its day has
    /// passed, or doesn't read.
    pub fn days_left(&self, today: civil::Date) -> Option<i64> {
        let days = (self.date.parse::<civil::Date>().ok()? - today).get_days() as i64;
        (days >= 0).then_some(days)
    }
}

/// How much of the year is gone by the end of `date`, 0 to 1.
pub fn year_done(date: civil::Date) -> f32 {
    date.day_of_year() as f32 / date.days_in_year() as f32
}

/// The first of `events` starting soon or just begun, and its minutes to
/// go (0: begun).
pub fn next_meeting(events: &[Event], now: civil::Time, ahead: i64) -> Option<(&Event, i64)> {
    events.iter().find_map(|e| Some((e, e.coming(now, ahead)?)))
}

/// "Standup · 5 min", "Standup · Now": the title cut short for the panel.
pub fn meeting_label(event: &Event, minutes: i64, now: &str) -> String {
    let title = if event.summary.chars().count() > 18 {
        event.summary.chars().take(17).collect::<String>() + "…"
    } else {
        event.summary.clone()
    };
    if minutes == 0 { format!("{title} · {now}") } else { format!("{title} · {minutes} min") }
}

/// The shown sources of a kind ("Calendar", "Task List"), opened with the
/// factory's `method` ("OpenCalendar", "OpenTaskList"): the bus and path to
/// ask each at.
pub(crate) async fn open_all(
    conn: &zbus::Connection,
    kind: &str,
    method: &str,
) -> zbus::Result<Vec<(String, OwnedObjectPath)>> {
    Ok(open_marked(conn, kind, method).await?.into_iter().map(|(source, _)| source).collect())
}

/// As `open_all`, each with whether it's a calendar of holidays.
async fn open_marked(
    conn: &zbus::Connection,
    kind: &str,
    method: &str,
) -> zbus::Result<Vec<((String, OwnedObjectPath), bool)>> {
    let objects = zbus::fdo::ObjectManagerProxy::builder(conn)
        .destination(SOURCES)?
        .path("/org/gnome/evolution/dataserver/SourceManager")?
        .build()
        .await?
        .get_managed_objects()
        .await?;
    // Calendars turned off in Orbit's settings (its own choice; GNOME's
    // and the others' stay as they are).
    let hidden = if kind == "Calendar" { crate::config::Prefs::load_shared().hidden_calendars } else { Vec::new() };
    let mut opened = Vec::new();
    for ifaces in objects.values() {
        let Some((_, props)) =
            ifaces.iter().find(|(name, _)| name.as_str() == "org.gnome.evolution.dataserver.Source")
        else {
            continue;
        };
        let props: &HashMap<String, OwnedValue> = props;
        let string = |key: &str| props.get(key).and_then(|v| String::try_from(v.try_clone().ok()?).ok());
        let (Some(uid), Some(data)) = (string("UID"), string("Data")) else { continue };
        if !is_shown(&data, kind) || hidden.contains(&uid) {
            continue;
        }
        match open(conn, &uid, method).await {
            // The user's accounts before the computer's own lists.
            Ok(source) => opened.push((uid.starts_with("system-"), uid, source, is_holidays(&data))),
            Err(err) => tracing::warn!("{kind} {uid}: {err}"),
        }
    }
    // A fixed order (where new events go shouldn't change from run to run):
    // the user's accounts before the computer's own lists.
    opened.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    Ok(opened.into_iter().map(|(_, _, source, holidays)| (source, holidays)).collect())
}

/// Adds an iCalendar object to the first shown source of `kind` that takes
/// it (read-only ones, birthdays, don't).
pub(crate) async fn add(kind: &str, method: &str, ics: String) -> zbus::Result<()> {
    let conn = crate::bus::session().await?;
    let mut result = Err(zbus::Error::Failure(format!("no {kind} to add to")));
    for (bus, path) in open_all(&conn, kind, method).await? {
        result = conn
            .call_method(Some(bus.as_str()), &path, Some("org.gnome.evolution.dataserver.Calendar"), "CreateObjects", &(vec![ics.clone()], 0u32))
            .await
            .map(drop);
        if result.is_ok() {
            break;
        }
    }
    result
}

/// A new object's id: random, as long as a UUID; none without a random
/// source (a fixed one would clash).
pub(crate) fn new_uid() -> zbus::Result<String> {
    let bytes = crate::host::random::<16>().ok_or_else(|| zbus::Error::Failure("no random source".into()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect::<String>() + "@orbit")
}

/// Text as an iCalendar value: line breaks as "\n", other control
/// characters (which could start lines of their own) left out, and
/// backslashes, commas and semicolons escaped.
pub(crate) fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect::<String>()
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\n', "\\n")
}

/// A quick event on `day`: "14:30 Dentist" an hour from then, otherwise
/// all day.
pub async fn add_event(day: civil::Date, input: String) -> zbus::Result<()> {
    let input = input.trim();
    let now = jiff::Timestamp::now().strftime("%Y%m%dT%H%M%SZ").to_string();
    let (when, title) = match input.split_once(' ').and_then(|(t, rest)| Some((civil::Time::strptime("%H:%M", t).ok()?, rest))) {
        Some((time, title)) => {
            let start = day.to_datetime(time).to_zoned_datetime(TimeZone::system()).map_err(|e| zbus::Error::Failure(e.to_string()))?;
            let end = start.saturating_add(jiff::Span::new().hours(1));
            let utc = |z: &ZonedDateTime| z.timestamp().strftime("%Y%m%dT%H%M%SZ").to_string();
            (format!("DTSTART:{}\r\nDTEND:{}", utc(&start), utc(&end)), title)
        }
        None => {
            let next = day.saturating_add(jiff::Span::new().days(1));
            (format!("DTSTART;VALUE=DATE:{}\r\nDTEND;VALUE=DATE:{}", day.strftime("%Y%m%d"), next.strftime("%Y%m%d")), input)
        }
    };
    let ics = format!(
        "BEGIN:VEVENT\r\nUID:{}\r\nDTSTAMP:{now}\r\n{when}\r\nSUMMARY:{}\r\nEND:VEVENT",
        new_uid()?,
        escape(title.trim())
    );
    add("Calendar", "OpenCalendar", ics).await
}

async fn read(first: civil::Date, days: i8) -> zbus::Result<HashMap<civil::Date, Vec<Event>>> {
    let conn = crate::bus::session().await?;
    let calendars = open_marked(&conn, "Calendar", "OpenCalendar").await?;

    let tz = TimeZone::system();
    let utc = |time: civil::DateTime| -> String {
        time.to_zoned_datetime(tz.clone())
            .map(|z| z.timestamp().strftime("%Y%m%dT%H%M%SZ").to_string())
            .unwrap_or_default()
    };
    // One query a day: EDS works out which repeating events fall on it.
    // The days are asked all at once.
    let day_events = |offset: i8| {
        let (conn, calendars, tz, utc) = (&conn, &calendars, &tz, &utc);
        async move {
            let day = first.saturating_add(jiff::Span::new().days(offset));
            // A second inside each end: an all-day event ends at the next
            // midnight, and would touch the next day too.
            let start = day.to_datetime(civil::Time::midnight());
            let query = format!(
                "(occur-in-time-range? (make-time \"{}\") (make-time \"{}\"))",
                utc(start.saturating_add(jiff::Span::new().seconds(1))),
                utc(start.saturating_add(jiff::Span::new().days(1)).saturating_sub(jiff::Span::new().seconds(1))),
            );
            let mut events = Vec::new();
            for ((bus, path), holidays) in calendars {
                let reply = conn
                    .call_method(
                        Some(bus.as_str()),
                        path,
                        Some("org.gnome.evolution.dataserver.Calendar"),
                        "GetObjectList",
                        &(query.as_str(),),
                    )
                    .await;
                match reply.and_then(|r| r.body().deserialize::<Vec<String>>().map_err(Into::into)) {
                    Ok(objects) => events.extend(objects.iter().flat_map(|ics| {
                        let holiday = *holidays && !observance(ics);
                        parse(ics, tz).into_iter().filter(|e| e.on(day)).map(move |mut e| {
                            e.holiday = holiday && e.start.is_none();
                            e
                        })
                    })),
                    Err(err) => tracing::warn!("calendar query: {err}"),
                }
            }
            events.sort_by_key(|e| e.start);
            events.dedup();
            (day, events)
        }
    };
    let days: HashMap<_, _> = futures::future::join_all((0..days).map(day_events))
        .await
        .into_iter()
        .filter(|(_, events)| !events.is_empty())
        .collect();
    Ok(days)
}

/// A source of `kind` ("Calendar", "Task List"), enabled and selected to show.
fn is_shown(keyfile: &str, kind: &str) -> bool {
    let mut section = "";
    let (mut of_kind, mut enabled, mut selected) = (false, true, true);
    for line in keyfile.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
            of_kind |= name == kind;
        } else if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "Enabled" if section == "Data Source" => enabled = value.trim() == "true",
                "Selected" if section == kind => selected = value.trim() == "true",
                _ => {}
            }
        }
    }
    of_kind && enabled && selected
}

/// Whether a source is a calendar of public holidays, by its address, not
/// its name (which is in any language, and anyone's to give): Google's
/// holiday calendars' id ("en.hungarian#holiday@group.v.calendar.google.com")
/// written out, as a subscription has it, or as its CalDAV has it, in
/// base32hex before "@virtual"; Apple's and Thunderbird's holiday feeds.
/// An address not known is no holiday calendar.
fn is_holidays(keyfile: &str) -> bool {
    const GOOGLE: &str = "#holiday@group.v.calendar.google.com";
    // The end of the host, and the folder that holds only holidays there.
    const FEEDS: [(&str, &str); 2] = [("calendars.icloud.com", "/holidays/"), ("thunderbird.net", "/media/caldata/")];
    let (mut section, mut host, mut path) = ("", "", String::new());
    for line in keyfile.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
        } else if let Some((key, value)) = line.split_once('=') {
            match (section, key.trim()) {
                ("Authentication", "Host") => host = value.trim(),
                ("WebDAV Backend", "ResourcePath") => path = value.trim().replace("%23", "#").replace("%40", "@"),
                _ => {}
            }
        }
    }
    path.contains(GOOGLE)
        || path.split('/').filter_map(|part| base32hex(part.strip_suffix("@virtual")?)).any(|id| id.ends_with(GOOGLE))
        || FEEDS.iter().any(|(end, folder)| host.ends_with(end) && path.starts_with(folder))
}

/// What Google's holiday calendars hold as only observed (Saint Nicholas'
/// Day, New Year's Eve), not a day off: by the description they give it.
// ponytail: the English calendars' word ("en.…#holiday") only; the other
// languages' observances stay red until their words are listed here.
fn observance(ics: &str) -> bool {
    ics.lines().any(|line| line.starts_with("DESCRIPTION:Observance"))
}

/// Text written in base32hex ("cln2sq…"), as Google's CalDAV writes a
/// calendar's id.
fn base32hex(text: &str) -> Option<String> {
    let (mut bits, mut count, mut bytes) = (0u32, 0, Vec::new());
    for c in text.chars() {
        bits = bits << 5 | c.to_digit(32)?;
        count += 5;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    String::from_utf8(bytes).ok()
}

/// A calendar for the settings' list: its id, name, account and color.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub uid: String,
    pub name: String,
    /// The account it's in ("Google: me@…"); empty for the computer's own.
    pub account: String,
    /// "#rrggbb", as the calendar app set it.
    pub color: Option<String>,
}

/// Every calendar shown in GNOME's apps, Orbit's hidden ones too.
pub async fn calendars() -> Vec<Listed> {
    let Ok(conn) = crate::bus::session().await else { return Vec::new() };
    let objects = async {
        zbus::fdo::ObjectManagerProxy::builder(&conn)
            .destination(SOURCES)?
            .path("/org/gnome/evolution/dataserver/SourceManager")?
            .build()
            .await?
            .get_managed_objects()
            .await
    };
    let Ok(objects) = objects.await else { return Vec::new() };
    // Every source's uid, keyfile.
    let sources: Vec<(String, String)> = objects
        .values()
        .filter_map(|ifaces| {
            let (_, props) = ifaces.iter().find(|(name, _)| name.as_str() == "org.gnome.evolution.dataserver.Source")?;
            let string = |key: &str| props.get(key).and_then(|v| String::try_from(v.try_clone().ok()?).ok());
            Some((string("UID")?, string("Data")?))
        })
        .collect();
    let mut found: Vec<Listed> = sources
        .iter()
        .filter(|(_, data)| is_shown(data, "Calendar"))
        .map(|(uid, data)| {
            let (name, parent, color) = describe(data);
            let account = parent
                .and_then(|p| sources.iter().find(|(u, _)| *u == p))
                .map(|(_, d)| describe(d).0)
                .unwrap_or_default();
            Listed { uid: uid.clone(), name, account, color }
        })
        .collect();
    found.sort_by(|a, b| (a.uid.starts_with("system-"), &a.account, &a.name).cmp(&(b.uid.starts_with("system-"), &b.account, &b.name)));
    found
}

/// A source keyfile's display name, its parent's uid and its calendar color.
fn describe(keyfile: &str) -> (String, Option<String>, Option<String>) {
    let (mut section, mut name, mut parent, mut color) = ("", String::new(), None, None);
    for line in keyfile.lines().map(str::trim) {
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = s;
        } else if let Some((key, value)) = line.split_once('=') {
            let value = value.trim();
            match (section, key.trim()) {
                ("Data Source", "DisplayName") => name = value.to_string(),
                ("Data Source", "Parent") if !value.is_empty() => parent = Some(value.to_string()),
                ("Calendar", "Color") if value.starts_with('#') => color = Some(value.to_string()),
                _ => {}
            }
        }
    }
    (name, parent, color)
}

/// Opens a calendar or task list: the bus and path to ask it at.
async fn open(conn: &zbus::Connection, uid: &str, method: &str) -> zbus::Result<(String, OwnedObjectPath)> {
    let reply = conn
        .call_method(
            Some(FACTORY),
            "/org/gnome/evolution/dataserver/CalendarFactory",
            Some("org.gnome.evolution.dataserver.CalendarFactory"),
            method,
            &(uid,),
        )
        .await?;
    // The path comes as a string, not an object path.
    let (path, bus): (String, String) = reply.body().deserialize()?;
    let path = OwnedObjectPath::try_from(path).map_err(zbus::Error::from)?;
    conn.call_method(Some(bus.as_str()), &path, Some("org.gnome.evolution.dataserver.Calendar"), "Open", &())
        .await?;
    Ok((bus, path))
}

/// The events of an iCalendar text. EDS already matched them to the day, so
/// a repeating event's start counts only for its time of day.
fn parse(ics: &str, tz: &TimeZone) -> Vec<Event> {
    // Long lines go on in lines that start with a space.
    let unfolded = ics.replace("\r\n ", "").replace("\n ", "").replace('\r', "");
    let mut events = Vec::new();
    let mut current: Option<Event> = None;
    // Components inside the event (alarms…) have SUMMARYs of their own.
    let mut depth = 0;
    let mut texts = String::new();
    // An all-day event's start and end dates, and how it repeats.
    let mut all_day: (Option<civil::Date>, Option<civil::Date>, Option<&'static str>) = (None, None, None);
    for line in unfolded.lines() {
        match line {
            "BEGIN:VEVENT" => {
                current = Some(Event {
                    summary: String::new(),
                    start: None,
                    end: None,
                    location: String::new(),
                    link: None,
                    birthday: false,
                    holiday: false,
                    days: None,
                });
                all_day = (None, None, None);
                depth = 0;
                texts.clear();
            }
            "END:VEVENT" => {
                if let Some(mut event) = current.take() {
                    event.link = meeting_link(&texts);
                    if let (Some(start), end, repeats) = all_day {
                        let length = end.map_or(1, |end: civil::Date| (end - start).get_days());
                        event.days = Some(AllDay { start, length, repeats });
                    }
                    events.push(event);
                }
            }
            _ if current.is_some() && line.starts_with("BEGIN:") => depth += 1,
            _ if current.is_some() && line.starts_with("END:") => depth -= 1,
            _ if depth > 0 => {}
            _ => {
                let Some(event) = current.as_mut() else { continue };
                let Some((name, value)) = line.split_once(':') else { continue };
                let (key, params) = name.split_once(';').unwrap_or((name, ""));
                let value = value.replace("\\,", ",").replace("\\;", ";").replace("\\n", " ");
                if matches!(key, "LOCATION" | "DESCRIPTION" | "URL" | "X-GOOGLE-CONFERENCE") {
                    texts.push_str(&value);
                    texts.push(' ');
                }
                match key {
                    "SUMMARY" => event.summary = value,
                    "LOCATION" => event.location = value,
                    "DTSTART" => {
                        event.start = time(&value, params, tz);
                        all_day.0 = event.start.is_none().then(|| date(&value)).flatten();
                    }
                    "DTEND" => {
                        event.end = time(&value, params, tz);
                        all_day.1 = event.end.is_none().then(|| date(&value)).flatten();
                    }
                    "RRULE" => all_day.2 = frequency(&value),
                    // By how calendars of contacts' birthdays mark them, not
                    // by the title, which is in any language. EDS's: the
                    // contact's id and "-birthday"; Nextcloud's: its own
                    // field; others: a category.
                    "UID" => event.birthday |= value.ends_with("-birthday"),
                    "X-NEXTCLOUD-BC-FIELD-TYPE" => event.birthday |= value == "BDAY",
                    "CATEGORIES" => event.birthday |= value.split(',').any(|c| c.trim().eq_ignore_ascii_case("birthday")),
                    _ => {}
                }
            }
        }
    }
    events
}

/// The first video-meeting address in a text: HTTPS, on a meeting
/// service's own domain or a subdomain of it.
fn meeting_link(text: &str) -> Option<String> {
    const SERVICES: [&str; 8] = [
        "meet.google.com",
        "zoom.us",
        "teams.microsoft.com",
        "teams.live.com",
        "meet.jit.si",
        "whereby.com",
        "webex.com",
        "gotomeeting.com",
    ];
    text.match_indices("https://")
        .map(|(at, _)| {
            let rest = &text[at..];
            let end = rest.find(|c: char| c.is_whitespace() || "<>\"'(),;".contains(c)).unwrap_or(rest.len());
            &rest[..end]
        })
        // Read as browsers read URLs, so the host checked is the one opened.
        .filter_map(|text| url::Url::parse(text).ok())
        .find(|url| {
            let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
            url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && SERVICES.iter().any(|s| host == *s || host.ends_with(&format!(".{s}")))
        })
        .map(String::from)
}

/// "20261023" → 2026-10-23
fn date(value: &str) -> Option<civil::Date> {
    civil::Date::strptime("%Y%m%d", value.get(..8)?).ok()
}

/// "FREQ=YEARLY;BYMONTH=10" → "YEARLY"
fn frequency(rule: &str) -> Option<&'static str> {
    let freq = rule.split(';').find_map(|part| part.strip_prefix("FREQ="))?;
    ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"].into_iter().find(|f| *f == freq)
}

/// The local time of day of an iCalendar date-time; None for a whole day.
fn time(value: &str, params: &str, tz: &TimeZone) -> Option<civil::Time> {
    if params.contains("VALUE=DATE") && !params.contains("VALUE=DATE-TIME") || value.len() == 8 {
        return None;
    }
    let (text, utc) = match value.strip_suffix('Z') {
        Some(text) => (text, true),
        None => (value, false),
    };
    let local = civil::DateTime::strptime("%Y%m%dT%H%M%S", text).ok()?;
    if utc {
        let zoned: ZonedDateTime = local.to_zoned_datetime(TimeZone::UTC).ok()?.with_time_zone(tz.clone());
        return Some(zoned.time());
    }
    // ponytail: a TZID other than ours is read as local time; convert with jiff's tzdb if that matters.
    Some(local.time())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_a_source() {
        let keyfile = "[Data Source]\nDisplayName=Work\nEnabled=true\nParent=google-1\n\n[Calendar]\nBackendName=caldav\nColor=#62a0ea\nSelected=true\n";
        assert_eq!(describe(keyfile), ("Work".into(), Some("google-1".into()), Some("#62a0ea".into())));
        assert_eq!(describe("[Data Source]\nDisplayName=Personal\nParent=\n"), ("Personal".into(), None, None));
    }

    #[test]
    fn parses_events() {
        let ics = "BEGIN:VEVENT\r\nSUMMARY:Sprint review\\, team\r\nDTSTART;TZID=Europe/Budapest:20261029T140000\r\nDTEND;TZID=Europe/Budapest:20261029T15\r\n 0000\r\nLOCATION:Meet\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nSUMMARY:Holiday\r\nDTSTART;VALUE=DATE:20261029\r\nEND:VEVENT\r\n";
        let events = parse(ics, &TimeZone::UTC);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].summary, "Sprint review, team");
        assert_eq!(events[0].start, Some(civil::time(14, 0, 0, 0)));
        assert_eq!(events[0].end, Some(civil::time(15, 0, 0, 0)));
        assert_eq!(events[0].location, "Meet");
        assert_eq!(events[1].start, None);
    }

    #[test]
    fn alarms_keep_their_own_summary() {
        let ics = "BEGIN:VEVENT\r\nSUMMARY:Standup\r\nDESCRIPTION:Join: https://meet.google.com/abc-defg-hij\\nor call\r\nDTSTART:20261029T090000Z\r\nBEGIN:VALARM\r\nACTION:EMAIL\r\nSUMMARY:Alarm notification\r\nEND:VALARM\r\nEND:VEVENT\r\n";
        let events = parse(ics, &TimeZone::UTC);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].summary, "Standup");
        assert_eq!(events[0].link.as_deref(), Some("https://meet.google.com/abc-defg-hij"));
    }

    #[test]
    fn all_day_events_keep_their_days() {
        let ics = "BEGIN:VEVENT\r\nSUMMARY:Holiday\r\nDTSTART;VALUE=DATE:20261023\r\nDTEND;VALUE=DATE:20261024\r\nEND:VEVENT\r\n\
                   BEGIN:VEVENT\r\nSUMMARY:Birthday\r\nDTSTART;VALUE=DATE:19900503\r\nRRULE:FREQ=YEARLY\r\nEND:VEVENT\r\n";
        let events = parse(ics, &TimeZone::UTC);
        let holiday = &events[0];
        assert!(holiday.on(civil::date(2026, 10, 23)));
        assert!(!holiday.on(civil::date(2026, 10, 24)));
        let birthday = &events[1];
        assert!(birthday.on(civil::date(2026, 5, 3)));
        assert!(!birthday.on(civil::date(2026, 5, 4)));
        assert!(!birthday.on(civil::date(2026, 5, 2)));
        // On the 31st: not on the 1st of a month without one.
        let rent = AllDay { start: civil::date(2026, 1, 31), length: 1, repeats: Some("MONTHLY") };
        let rent = Event { days: Some(rent), ..holiday.clone() };
        assert!(rent.on(civil::date(2026, 10, 31)));
        assert!(!rent.on(civil::date(2026, 11, 1)) && !rent.on(civil::date(2026, 11, 30)) && !rent.on(civil::date(2026, 12, 1)));
    }

    #[test]
    fn birthdays() {
        let event = |lines: &str| parse(&format!("BEGIN:VEVENT\r\n{lines}SUMMARY:x\r\nDTSTART;VALUE=DATE:19900503\r\nEND:VEVENT\r\n"), &TimeZone::UTC)[0].birthday;
        // Evolution's contacts calendar, in any language.
        assert!(event("UID:pas-id-5F3A0C1B00000001-birthday\r\nCATEGORIES:Születésnap\r\nX-EVOLUTION-SINCE-YEAR:1990\r\nRRULE:FREQ=YEARLY\r\n"));
        assert!(!event("UID:pas-id-5F3A0C1B00000001-anniversary\r\nCATEGORIES:Anniversary\r\n"));
        assert!(event("UID:abc-BDAY\r\nX-NEXTCLOUD-BC-FIELD-TYPE:BDAY\r\n"));
        assert!(event("UID:1@x\r\nCATEGORIES:Family,BIRTHDAY\r\n"));
        // A title alone isn't enough.
        assert!(!parse("BEGIN:VEVENT\r\nUID:7@google.com\r\nSUMMARY:Anna's birthday party\r\nDTSTART:20261029T170000Z\r\nEND:VEVENT\r\n", &TimeZone::UTC)[0].birthday);
        // An alarm inside doesn't count.
        assert!(!event("BEGIN:VALARM\r\nUID:x-birthday\r\nEND:VALARM\r\n"));
    }

    #[test]
    fn meeting_links() {
        assert_eq!(meeting_link("Room 4, https://example.com/x"), None);
        assert_eq!(meeting_link("https://evil.com/?x=meet.google.com/abc"), None);
        assert_eq!(meeting_link("https://meet.google.com@evil.com/abc"), None);
        assert_eq!(meeting_link("https://notzoom.us/j/1"), None);
        assert_eq!(meeting_link("http://zoom.us/j/1"), None);
        // Read as a browser reads it: the host is zoom.us, "@evil.com" is path.
        assert_eq!(meeting_link("https://zoom.us\\@evil.com/j/1"), Some("https://zoom.us/@evil.com/j/1".into()));
        assert_eq!(meeting_link("https://evil.com%2Fzoom.us/j/1"), None);
        assert_eq!(
            meeting_link("<https://us02web.zoom.us/j/123?pwd=x>"),
            Some("https://us02web.zoom.us/j/123?pwd=x".into())
        );
    }

    #[test]
    fn next_meetings() {
        let t = |h, m| civil::time(h, m, 0, 0);
        let standup = Event::timed("Standup", t(9, 0), t(9, 30));
        let short = Event::timed("Quick sync", t(9, 0), t(9, 2));
        assert_eq!(standup.coming(t(8, 49), 10), None);
        assert_eq!(standup.coming(t(8, 50), 10), Some(10));
        assert_eq!(standup.coming(t(8, 55), 10), Some(5));
        assert_eq!(standup.coming(t(8, 59), 10), Some(1));
        assert_eq!(standup.coming(t(9, 0), 10), Some(0));
        assert_eq!(standup.coming(t(9, 4), 10), Some(0));
        assert_eq!(standup.coming(t(9, 5), 10), None);
        assert_eq!(short.coming(t(9, 1), 10), Some(0));
        assert_eq!(short.coming(t(9, 2), 10), None);
        // Past midnight: five minutes, the end read as tomorrow's.
        assert_eq!(Event::timed("Late", t(23, 50), t(0, 30)).coming(t(23, 52), 10), Some(0));
        let holiday = parse("BEGIN:VEVENT\r\nSUMMARY:Holiday\r\nDTSTART;VALUE=DATE:20261029\r\nEND:VEVENT\r\n", &TimeZone::UTC);
        assert_eq!(holiday[0].coming(t(0, 0), 10), None);
        let events = [holiday[0].clone(), standup.clone()];
        assert_eq!(next_meeting(&events, t(8, 55), 10), Some((&standup, 5)));
        assert_eq!(next_meeting(&events, t(8, 0), 10), None);
        assert_eq!(meeting_label(&standup, 5, "Now"), "Standup · 5 min");
        assert_eq!(meeting_label(&standup, 0, "Now"), "Standup · Now");
        let long = Event::timed("Quarterly planning with the whole team", t(9, 0), t(10, 0));
        assert_eq!(meeting_label(&long, 3, "Now"), "Quarterly plannin… · 3 min");
    }

    #[test]
    fn agenda_crosses_months() {
        let t = |h| civil::time(h, 0, 0, 0);
        let days: HashMap<_, _> = [
            (civil::date(2026, 12, 27), vec![Event::timed("Before", t(9), t(10))]),
            (civil::date(2026, 12, 29), vec![Event::timed("Dentist", t(9), t(10))]),
            (civil::date(2026, 12, 30), vec![]),
            (civil::date(2027, 1, 2), vec![Event::timed("Party", t(20), t(23)), Event::timed("After", t(23), t(23))]),
            (civil::date(2027, 1, 3), vec![Event::timed("Last", t(9), t(10))]),
            (civil::date(2027, 1, 4), vec![Event::timed("Too late", t(9), t(10))]),
        ]
        .into();
        let shown = agenda(&days, civil::date(2026, 12, 28), AGENDA_DAYS);
        let dates: Vec<_> = shown.iter().map(|(d, e)| (*d, e.len())).collect();
        assert_eq!(dates, [(civil::date(2026, 12, 29), 1), (civil::date(2027, 1, 2), 2), (civil::date(2027, 1, 3), 1)]);
        assert!(agenda(&HashMap::new(), civil::date(2026, 12, 28), AGENDA_DAYS).is_empty());
    }

    #[test]
    fn counts_down() {
        let to = Countdown::to(&Event::timed("Trip", civil::time(9, 0, 0, 0), civil::time(10, 0, 0, 0)), civil::date(2027, 1, 2));
        assert_eq!(to, Countdown { name: "Trip".into(), date: "2027-01-02".into() });
        assert_eq!(to.days_left(civil::date(2026, 12, 10)), Some(23));
        assert_eq!(to.days_left(civil::date(2027, 1, 1)), Some(1));
        assert_eq!(to.days_left(civil::date(2027, 1, 2)), Some(0));
        // Past, or saved as something else: gone.
        assert_eq!(to.days_left(civil::date(2027, 1, 3)), None);
        assert_eq!(Countdown::default().days_left(civil::date(2027, 1, 3)), None);
    }

    #[test]
    fn year_fraction() {
        assert_eq!(year_done(civil::date(2026, 1, 1)), 1.0 / 365.0);
        assert_eq!(year_done(civil::date(2026, 12, 31)), 1.0);
        assert_eq!(year_done(civil::date(2028, 12, 31)), 1.0);
        assert_eq!(year_done(civil::date(2028, 2, 29)), 60.0 / 366.0);
        assert_eq!(year_done(civil::date(2028, 1, 1)), 1.0 / 366.0);
    }

    #[test]
    fn utc_to_local() {
        let tz = TimeZone::fixed(jiff::tz::offset(1));
        assert_eq!(time("20261029T130000Z", "", &tz), Some(civil::time(14, 0, 0, 0)));
    }

    #[test]
    fn escapes_text() {
        assert_eq!(escape("a,b;c\\d\ne"), "a\\,b\\;c\\\\d\\ne");
        assert_eq!(new_uid().unwrap().len(), 32 + "@orbit".len());
        assert_eq!(escape("a\r\nDTSTART:x"), "a\\nDTSTART:x");
    }

    #[test]
    fn shown_calendars() {
        assert!(is_shown("[Data Source]\nDisplayName=Work\nEnabled=true\n\n[Calendar]\nBackendName=caldav\nSelected=true\n", "Calendar"));
        assert!(!is_shown("[Data Source]\nEnabled=true\n[Address Book]\n", "Calendar"));
        assert!(!is_shown("[Data Source]\nEnabled=false\n[Calendar]\n", "Calendar"));
        assert!(is_shown("[Data Source]\nEnabled=true\n[Task List]\nSelected=true\n", "Task List"));
        assert!(!is_shown("[Data Source]\nEnabled=true\n[Task List]\nSelected=false\n", "Task List"));
    }

    #[test]
    fn holiday_calendars() {
        let source = |name: &str, host: &str, path: &str| {
            format!("[Data Source]\nDisplayName={name}\nEnabled=true\n\n[Authentication]\nHost={host}\n\n[WebDAV Backend]\nDisplayName={name}\nResourcePath={path}\n\n[Calendar]\nBackendName=caldav\nSelected=true\n")
        };
        let google = "apidata.googleusercontent.com";
        // Google's, as GNOME Online Accounts adds it: the id in base32hex.
        assert_eq!(
            base32hex("cln2sq3ldpjm2sj9c5n26q3fdhkm8obp81jn4rrle0n7cbj3c5m6arj4c5p2sprfdtjmop9ecdnmq").as_deref(),
            Some("en.hungarian#holiday@group.v.calendar.google.com")
        );
        assert!(is_holidays(&source(
            "Holidays in Hungary",
            google,
            "/caldav/v2/cln2sq3ldpjm2sj9c5n26q3fdhkm8obp81jn4rrle0n7cbj3c5m6arj4c5p2sprfdtjmop9ecdnmq%40virtual/events/"
        )));
        // Subscribed to by its address, under any name.
        assert!(is_holidays(&source("Ünnepek", "calendar.google.com", "/calendar/ical/hu.hungarian%23holiday%40group.v.calendar.google.com/public/basic.ics")));
        assert!(is_holidays(&source("US", "p10-calendars.icloud.com", "/holidays/us_en.ics")));
        // The name alone isn't enough, nor a folder of one's own days off.
        assert!(!is_holidays(&source("Holidays in Hungary", google, "/caldav/v2/someone%40gmail.com/events/")));
        assert!(!is_holidays(&source("Holidays", "cloud.example.com", "/remote.php/dav/calendars/me/holidays/")));
        // Google's other made calendars: the contacts' birthdays.
        assert!(!is_holidays(&source(
            "Birthdays",
            google,
            "/caldav/v2/c5i68sj5edpm4rrfdchm6rreehgm6t3j81jn4rrle0n7cbj3c5m6arj4c5p2sprfdtjmop9ecdnmq%40virtual/events/"
        )));
        assert!(!is_holidays("[Data Source]\nDisplayName=Personal\n\n[Calendar]\nBackendName=local\n"));
        assert_eq!(base32hex("not base32hex!"), None);
        // Days off, not what's only observed.
        let event = |about: &str| format!("BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20261206\r\nCLASS:PUBLIC\r\nDESCRIPTION:{about}\r\nSUMMARY:x\r\nEND:VEVENT\r\n");
        assert!(observance(&event("Observance\\nTo hide observances\\, go to Google Calendar Settings > Holidays in Hungary")));
        assert!(!observance(&event("Public holiday")));
    }
}
