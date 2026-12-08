// SPDX-License-Identifier: GPL-3.0-only

//! Notifications, as cosmic-notifications hands them to panel applets.
//! Adapted from cosmic-ext-applet-quick-settings.
//!
//! The panel gives applets marked `X-NotificationsApplet` a socket to the
//! daemon in `COSMIC_NOTIFICATIONS`; new notifications come through it. They
//! are dismissed through the usual `org.freedesktop.Notifications`.
//!
//! As in COSMIC's own applet, the center holds what the daemon does: one
//! closed anywhere (its popup, its app, here) is gone, and none outlive the
//! session but those put off till later.

use std::{
    collections::HashMap,
    os::unix::io::{FromRawFd, RawFd},
    time::SystemTime,
};

use cosmic::iced::{Subscription, stream};
use futures::{SinkExt, StreamExt, channel::mpsc};
use tokio::sync::OnceCell;
use zbus::{connection::Builder, zvariant::Value};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Notification {
    pub id: u32,
    pub app: String,
    pub icon: String,
    pub summary: String,
    pub body: String,
    /// Pairs of action key and label.
    pub actions: Vec<(String, String)>,
    pub time: SystemTime,
    /// Kept from before the applet started: the daemon has forgotten it, and
    /// its id may be another's now.
    #[serde(default)]
    pub restored: bool,
    /// Asked by its app not to be kept (a transient hint): shown, never saved.
    #[serde(skip)]
    pub transient: bool,
    /// Orbit's own name for it: daemon ids start over when it restarts, so a
    /// kept notification's id may be a live one's.
    #[serde(skip)]
    pub key: u64,
    /// Put off until then (wall clock, so it survives a relogin): hidden
    /// till it comes back as new.
    #[serde(default)]
    pub snoozed_until: Option<SystemTime>,
    /// Precomputed 6–8 digit OTP/2FA code (if any) so `view()` never re-parses.
    #[serde(skip)]
    pub otp: Option<String>,
}

/// How long "remind me later" puts one off.
pub const SNOOZE: std::time::Duration = std::time::Duration::from_secs(3600);

/// Extracts a 6–8 digit verification/2FA code when the text looks like an OTP message.
pub fn otp_code(summary: &str, body: &str) -> Option<String> {
    const WORDS: [&str; 16] = [
        "code",
        "kód",
        "kod",
        "otp",
        "pin",
        "token",
        "passcode",
        "verification",
        "verify",
        "mfa",
        "2fa",
        "login",
        "belépés",
        "belépési",
        "azonosító",
        "hitelesítés",
    ];
    let combined = format!("{summary} {body}");
    let lower = combined.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has_keyword = words.iter().any(|w| WORDS.contains(w) || *w == "hitelesítő")
        || words.windows(2).any(|p| p == ["sign", "in"]);
    if !has_keyword {
        return None;
    }
    fn trim_punct(s: &str) -> &str {
        s.trim_matches(|c: char| matches!(c, '.' | ':' | ',' | ';' | '!' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\''))
    }
    let tokens: Vec<&str> = combined.split_whitespace().collect();
    for (i, raw) in tokens.iter().enumerate() {
        let tok = trim_punct(raw);
        if tok.is_empty() || tok.contains("://") || tok.contains('/') || tok.contains('@') || tok.starts_with('+') || tok.starts_with('#') {
            continue;
        }
        // Single token: "482910", "123-456", "83920145".
        let digits = match tok.split_once('-') {
            Some((a, b)) if !a.is_empty() && !b.is_empty() && a.bytes().all(|c| c.is_ascii_digit()) && b.bytes().all(|c| c.is_ascii_digit()) => {
                format!("{a}{b}")
            }
            Some(_) => continue,
            None => tok.to_string(),
        };
        if (6..=8).contains(&digits.len()) && digits.bytes().all(|c| c.is_ascii_digit()) {
            return Some(digits);
        }
        // Split across a space: "123 456".
        if tok.len() == 3
            && tok.bytes().all(|c| c.is_ascii_digit())
            && let Some(next) = tokens.get(i + 1).map(|n| trim_punct(n))
            && next.len() == 3
            && next.bytes().all(|c| c.is_ascii_digit())
        {
            return Some(format!("{tok}{next}"));
        }
    }
    None
}

/// The snoozed ones whose time has come, taken out of `snoozed` and made
/// new again.
pub fn due(snoozed: &mut Vec<Notification>, now: SystemTime) -> Vec<Notification> {
    let (mut due, wait): (Vec<_>, Vec<_>) =
        std::mem::take(snoozed).into_iter().partition(|n| n.snoozed_until.is_none_or(|t| t <= now));
    *snoozed = wait;
    for n in &mut due {
        n.snoozed_until = None;
        n.time = now;
    }
    due
}

/// Notifications by app, newest first; the apps by their newest.
pub fn groups(list: &[Notification]) -> Vec<Vec<&Notification>> {
    let mut sorted: Vec<&Notification> = list.iter().collect();
    sorted.sort_by(|a, b| b.time.cmp(&a.time));
    let mut groups: Vec<Vec<&Notification>> = Vec::new();
    for n in sorted {
        match groups.iter_mut().find(|g| g[0].app == n.app) {
            Some(group) => group.push(n),
            None => groups.push(vec![n]),
        }
    }
    groups
}

fn history_file() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state"))
        })?;
    Some(dir.join(crate::APP_ID).join("notifications.json"))
}

/// The snoozed notifications kept from the last run.
pub fn load() -> Vec<Notification> {
    let Some(file) = history_file() else {
        return Vec::new();
    };
    let Ok(data) = std::fs::read(file) else {
        return Vec::new();
    };
    let mut notifications: Vec<Notification> = serde_json::from_slice(&data).unwrap_or_default();
    notifications.retain(|n| n.snoozed_until.is_some());
    for notification in &mut notifications {
        notification.restored = true;
        notification.actions.clear();
        // Kept before icons came from the apps' entries, or a file since gone.
        notification.icon = app_icon(&notification.app, None, &notification.icon, None);
        notification.body = plain(&notification.body);
        notification.otp = otp_code(&notification.summary, &notification.body);
    }
    notifications
}

pub fn save<'a>(notifications: impl IntoIterator<Item = &'a Notification>) {
    // A preview has none of the user's: saved, its empty list would be
    // written over theirs.
    if std::env::var_os("ORBIT_PREVIEW").is_some() {
        return;
    }
    let Some(file) = history_file() else {
        return;
    };
    let kept: Vec<&Notification> = notifications.into_iter().filter(|n| !n.transient).collect();
    let Ok(data) = serde_json::to_vec(&kept) else {
        return;
    };
    // Bodies can hold codes and messages: saved privately (0o700 dir, 0o600
    // file, O_CREAT | O_EXCL temp) on a background worker off the UI thread.
    crate::config::write_private_later(file, data);
}

#[derive(Clone, Debug)]
pub enum Event {
    New(Notification),
    /// Gone: opened, closed on its popup, by its app or from here. A popup
    /// that times out closes nothing: its notification stays.
    Closed(u32),
}

#[zbus::proxy(
    default_service = "com.system76.NotificationsApplet",
    interface = "com.system76.NotificationsApplet",
    default_path = "/com/system76/NotificationsApplet"
)]
trait NotificationsApplet {
    #[zbus(signal)]
    fn notify(
        &self,
        app_name: &str,
        id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: Vec<&str>,
        hints: HashMap<&str, Value<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<()>;

    fn invoke_action(&self, id: u32, action: String) -> zbus::Result<()>;
}

#[zbus::proxy(
    default_service = "org.freedesktop.Notifications",
    interface = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait Notifications {
    fn close_notification(&self, id: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    fn notification_closed(&self, id: u32, reason: u32) -> zbus::Result<()>;
}

/// The connection to the daemon, if the panel gave us one.
async fn daemon() -> Option<NotificationsAppletProxy<'static>> {
    static DAEMON: OnceCell<Option<NotificationsAppletProxy<'static>>> = OnceCell::const_new();
    DAEMON
        .get_or_init(|| async {
            let fd: RawFd = std::env::var("COSMIC_NOTIFICATIONS").ok()?.parse().ok()?;
            let stream = unsafe { std::os::unix::net::UnixStream::from_raw_fd(fd) };
            stream.set_nonblocking(true).ok()?;
            let stream = tokio::net::UnixStream::from_std(stream).ok()?;
            let conn = Builder::socket(stream).p2p().build().await.ok()?;
            NotificationsAppletProxy::new(&conn).await.ok()
        })
        .await
        .clone()
}

pub fn subscription() -> Subscription<Event> {
    Subscription::run_with("notifications", |_| {
        stream::channel(50, |mut output: mpsc::Sender<Event>| async move {
            let Some(daemon) = daemon().await else {
                tracing::info!("no notifications socket from the panel");
                return futures::future::pending().await;
            };
            let Ok(session) = crate::bus::session().await else {
                return futures::future::pending().await;
            };
            let Ok(freedesktop) = NotificationsProxy::new(&session).await else {
                return futures::future::pending().await;
            };
            let (Ok(notify), Ok(closed)) = (
                daemon.receive_notify().await,
                freedesktop.receive_notification_closed().await,
            ) else {
                return futures::future::pending().await;
            };
            let notify = notify.filter_map(|signal| async move {
                let args = signal.args().ok()?;
                let actions = args
                    .actions
                    .chunks(2)
                    .filter_map(|pair| match pair {
                        [key, label] => Some((key.to_string(), label.to_string())),
                        _ => None,
                    })
                    .collect();
                let hint = |key: &str| match args.hints.get(key) {
                    Some(Value::Str(value)) => Some(value.to_string()),
                    _ => None,
                };
                let summary = args.summary.to_owned();
                let body = plain(args.body);
                let otp = otp_code(&summary, &body);
                Some(Event::New(Notification {
                    id: args.id,
                    app: args.app_name.to_owned(),
                    icon: {
                        // Looking through the apps' entries reads files: off the async threads.
                        let (app, entry, icon, image) = (
                            args.app_name.to_owned(),
                            hint("desktop-entry"),
                            args.app_icon.to_owned(),
                            hint("image-path"),
                        );
                        tokio::task::spawn_blocking(move || app_icon(&app, entry.as_deref(), &icon, image.as_deref()))
                            .await
                            .unwrap_or_default()
                    },
                    summary,
                    body,
                    actions,
                    time: SystemTime::now(),
                    restored: false,
                    key: 0,
                    snoozed_until: None,
                    transient: matches!(args.hints.get("transient"), Some(Value::Bool(true))),
                    otp,
                }))
            });
            let closed = closed.filter_map(|signal| async move {
                Some(Event::Closed(signal.args().ok()?.id))
            });
            let mut events = futures::stream::select(notify.boxed(), closed.boxed());
            while let Some(event) = events.next().await {
                if output.send(event).await.is_err() {
                    return;
                }
            }
            futures::future::pending().await
        })
    })
}

/// The icon a notification shows, by name or as a file: its app's, from the
/// app's desktop entry, as GNOME shows it; else the one it came with.
/// Browsers send theirs as a `file://` URI, often to a file soon gone.
fn app_icon(app: &str, desktop_entry: Option<&str>, icon: &str, image: Option<&str>) -> String {
    if let Some(icon) = desktop_icon(app, desktop_entry) {
        return icon;
    }
    [Some(icon), image]
        .into_iter()
        .flatten()
        .map(|icon| icon.strip_prefix("file://").unwrap_or(icon))
        .find(|icon| {
            !icon.is_empty() && (!icon.starts_with('/') || std::path::Path::new(icon).exists())
        })
        .unwrap_or_default()
        .to_owned()
}

/// An app's icon from its desktop entry: by the entry's name, which apps
/// may say, or by the app's name.
fn desktop_icon(app: &str, desktop_entry: Option<&str>) -> Option<String> {
    use std::{collections::HashMap, sync::Mutex};
    struct Entry {
        id: String,
        name: String,
        wm_class: String,
        icon: String,
    }
    static ENTRIES: Mutex<Option<(std::time::Instant, Vec<Entry>)>> = Mutex::new(None);
    // Only what was found: an app installed later may have its entry then.
    static FOUND: Mutex<Option<HashMap<(String, Option<String>), Option<String>>>> =
        Mutex::new(None);

    let key = (app.to_owned(), desktop_entry.map(str::to_owned));
    if let Some(found) = FOUND.lock().ok()?.get_or_insert_default().get(&key) {
        return found.clone();
    }
    let mut entries = ENTRIES.lock().ok()?;
    // Read again a minute on, for apps installed since.
    if entries.as_ref().is_some_and(|(at, _)| at.elapsed() > std::time::Duration::from_secs(60)) {
        *entries = None;
    }
    let (_, entries) = entries.get_or_insert_with(|| (std::time::Instant::now(), {
        let home = std::env::var("HOME").unwrap_or_default();
        let data_home = std::env::var("XDG_DATA_HOME")
            .unwrap_or_else(|_| format!("{home}/.local/share"));
        let data_dirs = std::env::var("XDG_DATA_DIRS")
            .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned());
        let dirs = std::iter::once(data_home)
            .chain(data_dirs.split(':').map(str::to_owned))
            .chain([
                format!("{home}/.local/share/flatpak/exports/share"),
                "/var/lib/flatpak/exports/share".to_owned(),
                // the host's, from a Flatpak sandbox
                "/run/host/usr/share".to_owned(),
            ]);
        let mut entries = Vec::new();
        for dir in dirs {
            let Ok(files) = std::fs::read_dir(format!("{dir}/applications")) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                if path.extension().is_none_or(|e| e != "desktop") {
                    continue;
                }
                const MAX_DESKTOP_BYTES: u64 = 256 * 1024;
                let Ok(f) = std::fs::File::open(&path) else {
                    continue;
                };
                if !f.metadata().is_ok_and(|m| m.is_file() && m.len() <= MAX_DESKTOP_BYTES) {
                    continue;
                }
                use std::io::Read;
                let mut text = String::new();
                if f.take(MAX_DESKTOP_BYTES + 1).read_to_string(&mut text).is_err()
                    || text.len() as u64 > MAX_DESKTOP_BYTES
                {
                    continue;
                }
                let mut entry = Entry {
                    id: path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase(),
                    name: String::new(),
                    wm_class: String::new(),
                    icon: String::new(),
                };
                // [Desktop Entry] only, not its actions'.
                for line in text
                    .lines()
                    .skip_while(|l| l.trim() != "[Desktop Entry]")
                    .skip(1)
                    .take_while(|l| !l.starts_with('['))
                {
                    match line.split_once('=') {
                        Some(("Name", value)) => entry.name = value.trim().to_lowercase(),
                        Some(("StartupWMClass", value)) => {
                            entry.wm_class = value.trim().to_lowercase()
                        }
                        Some(("Icon", value)) => entry.icon = value.trim().to_owned(),
                        _ => {}
                    }
                }
                if !entry.icon.is_empty() {
                    entries.push(entry);
                }
            }
        }
        entries
    }));
    let app = app.trim().to_lowercase();
    let wanted = desktop_entry.map(|e| e.trim_end_matches(".desktop").to_lowercase());
    let found = wanted
        .and_then(|id| {
            entries
                .iter()
                .find(|e| e.id == id)
                .or_else(|| entries.iter().find(|e| e.id.rsplit('.').next() == Some(&id)))
        })
        .or_else(|| {
            if app.is_empty() {
                return None;
            }
            let dashed = app.replace(' ', "-");
            entries
                .iter()
                .find(|e| e.name == app)
                .or_else(|| entries.iter().find(|e| e.wm_class == app || e.id == dashed))
                .or_else(|| entries.iter().find(|e| e.id.rsplit('.').next() == Some(&dashed)))
        })
        .map(|e| e.icon.clone());
    if found.is_some() {
        FOUND.lock().ok()?.get_or_insert_default().insert(key, found.clone());
    }
    found
}

/// A body as text: without the markup some apps send (links, bold…), and
/// with its entities read.
fn plain(body: &str) -> String {
    let mut text = String::with_capacity(body.len());
    let mut in_tag = false;
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            // A tag starts with a letter, '/' or '!': "I <3 you" is text.
            '<' if !in_tag && chars.peek().is_some_and(|n| n.is_ascii_alphabetic() || *n == '/' || *n == '!') => {
                in_tag = true
            }
            '>' if in_tag => in_tag = false,
            c if !in_tag => text.push(c),
            _ => {}
        }
    }
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

/// Run an action, `default` being a click on the notification.
pub async fn invoke(id: u32, action: String) {
    if let Some(daemon) = daemon().await {
        if let Err(err) = daemon.invoke_action(id, action).await {
            tracing::warn!("cannot run notification action: {err}");
        }
    }
}

pub async fn dismiss(ids: Vec<u32>) {
    let Ok(session) = crate::bus::session().await else {
        return;
    };
    let Ok(proxy) = NotificationsProxy::new(&session).await else {
        return;
    };
    for id in ids {
        _ = proxy.close_notification(id).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup() {
        assert_eq!(
            plain("Ready: <a href=\"https://claude.ai/\">claude.ai</a> &amp; <b>more</b>"),
            "Ready: claude.ai & more"
        );
        assert_eq!(plain("I <3 you, if a < b"), "I <3 you, if a < b");
    }

    fn note(app: &str, secs: u64) -> Notification {
        Notification {
            id: 0,
            app: app.into(),
            icon: String::new(),
            summary: format!("{app} {secs}"),
            body: String::new(),
            actions: Vec::new(),
            time: SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs),
            restored: false,
            transient: false,
            key: 0,
            snoozed_until: None,
            otp: None,
        }
    }

    #[test]
    fn grouped_newest_first() {
        let list = [note("Mail", 1), note("Chat", 5), note("Mail", 9), note("Disk", 3), note("Chat", 2)];
        let groups = groups(&list);
        let names: Vec<Vec<&str>> = groups.iter().map(|g| g.iter().map(|n| n.summary.as_str()).collect()).collect();
        assert_eq!(names, [vec!["Mail 9", "Mail 1"], vec!["Chat 5", "Chat 2"], vec!["Disk 3"]]);
    }

    #[test]
    fn snoozed_come_back_when_due() {
        let at = |secs| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        let mut snoozed = vec![note("Mail", 1), note("Chat", 2)];
        snoozed[0].snoozed_until = Some(at(100));
        snoozed[1].snoozed_until = Some(at(200));
        assert!(due(&mut snoozed, at(99)).is_empty());
        let back = due(&mut snoozed, at(100));
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].app, "Mail");
        assert_eq!((back[0].snoozed_until, back[0].time), (None, at(100)));
        assert_eq!(snoozed.len(), 1);
        assert_eq!(due(&mut snoozed, at(500)).len(), 1);
        assert!(snoozed.is_empty());
    }

    #[test]
    fn sent_icon() {
        assert_eq!(app_icon("", None, "dialog-information", None), "dialog-information");
        assert_eq!(app_icon("", None, "file:///nowhere/logo.png", None), "");
    }

    #[test]
    fn extracts_otp_codes() {
        assert_eq!(otp_code("Security", "Your verification code is 482910.").as_deref(), Some("482910"));
        assert_eq!(otp_code("Belépési kód", "Kód: 123-456").as_deref(), Some("123456"));
        assert_eq!(otp_code("Auth", "OTP: 83920145").as_deref(), Some("83920145"));
        assert_eq!(otp_code("Login", "Use 123 456 to sign in").as_deref(), Some("123456"));
        assert_eq!(otp_code("Sign-In", "482910").as_deref(), Some("482910"));
        assert_eq!(otp_code("Calendar", "Meeting at 14:30 in room 123456"), None);
        assert_eq!(otp_code("Shop", "Order #123456 shipped"), None);
        assert_eq!(otp_code("Verify", "Open https://example.com/123456"), None);
        assert_eq!(otp_code("Verification", "Call +3612345678"), None);
        // Substring words like "pinned", "opinion", "VSCode", "postcode" must not match.
        assert_eq!(otp_code("Chat", "Message pinned in channel 123456"), None);
        assert_eq!(otp_code("Forum", "My opinion on build 20260401"), None);
        assert_eq!(otp_code("Update", "VSCode 1940213 released"), None);
        assert_eq!(otp_code("Post", "New postcode 123456 added"), None);
    }
}
