// SPDX-License-Identifier: GPL-3.0-only

//! COSMIC's own switches: accessibility (magnifier, color inversion, screen
//! reader, high contrast), the touchpad, keeping awake. Adapted from
//! cosmic-ext-applet-quick-settings, which does these as COSMIC's applets do.

use cosmic::iced::{Subscription, stream};
use futures::SinkExt;

pub use cosmic_settings_a11y_manager_subscription::{AccessibilityEvent, AccessibilityRequest, ColorFilter};
pub use cosmic_settings_accessibility_subscription::{Request as ReaderRequest, Response as ReaderResponse};

pub type A11ySender = cosmic::cctk::sctk::reexports::calloop::channel::Sender<AccessibilityRequest>;

#[derive(Clone, Debug)]
pub enum A11y {
    Ready(A11ySender),
    Event(AccessibilityEvent),
}

/// The magnifier and screen filters, through COSMIC's accessibility protocol.
pub fn a11y() -> Subscription<A11y> {
    Subscription::run(|| {
        stream::channel(8, async |mut out| {
            match cosmic_settings_a11y_manager_subscription::spawn_wayland_connection(1) {
                Ok((tx, mut rx)) => {
                    _ = out.send(A11y::Ready(tx)).await;
                    while let Some(event) = rx.recv().await {
                        if out.send(A11y::Event(event)).await.is_err() {
                            break;
                        }
                    }
                }
                Err(err) => tracing::warn!("no accessibility protocol: {err}"),
            }
            futures::future::pending().await
        })
    })
}

/// The screen reader (Orca), as COSMIC Settings switches it.
pub fn screen_reader() -> Subscription<ReaderResponse> {
    cosmic_settings_accessibility_subscription::subscription()
}

/// High contrast in both the dark and the light theme, as COSMIC's
/// accessibility applet switches it.
pub fn set_high_contrast(enabled: bool) {
    use cosmic::{
        cosmic_config::CosmicConfigEntry,
        cosmic_theme::{CosmicPalette, Theme, ThemeBuilder},
    };
    std::thread::spawn(move || {
        for dark in [true, false] {
            let result = (|| {
                let builder_config = if dark { ThemeBuilder::dark_config()? } else { ThemeBuilder::light_config()? };
                let mut builder = ThemeBuilder::get_entry(&builder_config).unwrap_or_else(|(_, b)| b);
                let palette = builder.palette.inner();
                builder.palette = match (dark, enabled) {
                    (true, true) => CosmicPalette::HighContrastDark(palette),
                    (true, false) => CosmicPalette::Dark(palette),
                    (false, true) => CosmicPalette::HighContrastLight(palette),
                    (false, false) => CosmicPalette::Light(palette),
                };
                builder.write_entry(&builder_config)?;
                let theme_config = if dark { Theme::dark_config()? } else { Theme::light_config()? };
                builder.build().write_entry(&theme_config)?;
                Ok::<(), cosmic::cosmic_config::Error>(())
            })();
            if let Err(err) = result {
                tracing::warn!("cannot set high contrast: {err:?}");
            }
        }
    });
}

// ---------------------------------------------------------------- touchpad

/// cosmic-comp's touchpad settings, as text: only `state` is changed, so the
/// rest (speed, scrolling…) stays as COSMIC Settings left it.
fn touchpad_files() -> (Option<std::path::PathBuf>, Vec<std::path::PathBuf>) {
    const KEY: &str = "com.system76.CosmicComp/v1/input_touchpad";
    let user = crate::host::config_dir().map(|dir| dir.join("cosmic").join(KEY));
    // A sandbox sees the host's /usr under /run/host.
    let data_dirs = if crate::host::in_flatpak() {
        "/run/host/usr/local/share:/run/host/usr/share".to_string()
    } else {
        std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into())
    };
    let system = data_dirs.split(':').map(|dir| std::path::Path::new(dir).join("cosmic").join(KEY)).collect();
    (user, system)
}

fn touchpad_text() -> Option<(String, std::path::PathBuf)> {
    let (user, system) = touchpad_files();
    let user = user?;
    let text = std::fs::read_to_string(&user)
        .ok()
        .or_else(|| system.iter().find_map(|p| std::fs::read_to_string(p).ok()))?;
    Some((text, user))
}

/// Where `state:`'s value is in the text.
fn state_value(text: &str) -> Option<std::ops::Range<usize>> {
    let key = text.find("state")?;
    let colon = key + text[key..].find(':')?;
    let rest = &text[colon + 1..];
    let start = colon + 1 + rest.len() - rest.trim_start().len();
    let end = start + text[start..].find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(text.len() - start);
    Some(start..end)
}

/// None: no touchpad settings at all.
pub fn touchpad() -> Option<bool> {
    let (text, _) = touchpad_text()?;
    Some(&text[state_value(&text)?] != "Disabled")
}

pub fn set_touchpad(enabled: bool) {
    let result = (|| {
        let (mut text, path) = touchpad_text().ok_or("no touchpad settings")?;
        let range = state_value(&text).ok_or("no state in the touchpad settings")?;
        text.replace_range(range, if enabled { "Enabled" } else { "Disabled" });
        std::fs::create_dir_all(path.parent().ok_or("no directory")?).map_err(|e| e.to_string())?;
        // Written whole, for cosmic-comp, which watches the file.
        let new = path.with_extension("new");
        std::fs::write(&new, text).map_err(|e| e.to_string())?;
        std::fs::rename(&new, &path).map_err(|e| e.to_string())?;
        Ok::<(), String>(())
    })();
    if let Err(err) = result {
        tracing::warn!("cannot set the touchpad: {err}");
    }
}

// ---------------------------------------------------------------- keep awake


const SCREENSAVER: &str = "org.freedesktop.ScreenSaver";

/// Keeps the screen on and the computer awake; the cookie ends it.
pub async fn inhibit_idle(reason: &str) -> Option<u32> {
    // Inhibitions end with the connection that made them: the shared one lives on.
    let conn = crate::bus::session().await.ok()?;
    let reply = conn
        .call_method(Some(SCREENSAVER), "/org/freedesktop/ScreenSaver", Some(SCREENSAVER), "Inhibit", &(crate::APP_ID, reason))
        .await
        .inspect_err(|e| tracing::warn!("cannot keep awake: {e}"))
        .ok()?;
    reply.body().deserialize().ok()
}

pub async fn allow_idle(cookie: u32) {
    if let Ok(conn) = crate::bus::session().await {
        _ = conn
            .call_method(Some(SCREENSAVER), "/org/freedesktop/ScreenSaver", Some(SCREENSAVER), "UnInhibit", &(cookie,))
            .await;
    }
}

// ---------------------------------------------------------------- tiling

/// Whether new workspaces tile; the active one is switched through the
/// workspace protocol (`workspaces.rs`).
pub fn autotile() -> bool {
    AUTOTILE.get()
}

pub fn set_autotile(on: bool) {
    AUTOTILE.set(on);
}

const AUTOTILE: crate::config::Flag = crate::config::Flag("com.system76.CosmicComp", "autotile");

#[cfg(test)]
mod tests {
    #[test]
    fn touchpad_state() {
        let text = "(\n    state: DisabledOnExternalMouse,\n    acceleration: None,\n)";
        assert_eq!(&text[super::state_value(text).unwrap()], "DisabledOnExternalMouse");
    }
}

/// A sound of the desktop's sound theme, played and left be: through
/// libcanberra (the user's theme), else freedesktop's file by PipeWire or
/// PulseAudio. `id` is one of Orbit's own names, safe in a shell line.
pub fn sound(id: &'static str) {
    let file = format!("/usr/share/sounds/freedesktop/stereo/{id}.oga");
    let line = format!("exec 2>/dev/null; canberra-gtk-play -i {id} || pw-play {file} || paplay {file}");
    crate::host::spawn("sh", &["-c", &line]);
}

/// A desktop notification, as any app sends one.
pub async fn notify(summary: String, body: String) {
    notify_with(summary, body, Vec::new()).await;
}

/// A notification with buttons, as (key, label); "default" is a click on
/// it. Its id, to know its answers by (`answers`).
/// Orbit's bodies are plain text: escaped, as COSMIC's server reads markup
/// (and links) in them, which an event's title or a file name could carry.
pub async fn notify_with(summary: String, body: String, actions: Vec<(&'static str, String)>) -> Option<u32> {
    send(summary, body, actions, 0).await
}

/// One that comes again and again (the eyes' break): in the place of the
/// one before it, not piled on it.
// ponytail: sent whether anyone is at the screen; skipped while idle, once Orbit watches for that.
pub async fn remind(summary: String, body: String) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static LAST: AtomicU32 = AtomicU32::new(0);
    if let Some(id) = send(summary, body, Vec::new(), LAST.load(Ordering::Relaxed)).await {
        LAST.store(id, Ordering::Relaxed);
    }
}

async fn send(summary: String, body: String, actions: Vec<(&'static str, String)>, replaces: u32) -> Option<u32> {
    let body = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let conn = crate::bus::session().await.ok()?;
    let hints: std::collections::HashMap<&str, zbus::zvariant::Value<'_>> =
        std::collections::HashMap::from([("desktop-entry", crate::APP_ID.into())]);
    let actions: Vec<String> = actions.into_iter().flat_map(|(key, label)| [key.to_string(), label]).collect();
    let reply = conn
        .call_method(
            Some(NOTIFICATIONS),
            "/org/freedesktop/Notifications",
            Some(NOTIFICATIONS),
            "Notify",
            &("Orbit", replaces, "alarm-symbolic", summary, body, actions, hints, -1i32),
        )
        .await
        .ok()?;
    reply.body().deserialize().ok()
}

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";

/// What became of a notification: a button pressed (by its key), or gone.
#[derive(Clone, Debug)]
pub enum Answer {
    Invoked(u32, String),
    Closed(u32),
}

/// Every notification's answers on the bus; whose they are, the caller
/// tells by id.
pub fn answers() -> Subscription<Answer> {
    use futures::StreamExt;
    Subscription::run(|| {
        stream::channel(8, async |mut out| {
            let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(NOTIFICATIONS).map(|r| r.build());
            let signals = match (crate::bus::session().await, rule) {
                (Ok(conn), Ok(rule)) => zbus::MessageStream::for_match_rule(rule, &conn, Some(16)).await,
                (Err(err), _) | (_, Err(err)) => Err(err),
            };
            match signals {
                Ok(mut signals) => {
                    while let Some(Ok(message)) = signals.next().await {
                        let answer = match message.header().member().map(|m| m.as_str()) {
                            Some("ActionInvoked") => message.body().deserialize().ok().map(|(id, key)| Answer::Invoked(id, key)),
                            Some("NotificationClosed") => {
                                message.body().deserialize().ok().map(|(id, _): (u32, u32)| Answer::Closed(id))
                            }
                            _ => None,
                        };
                        if let Some(answer) = answer
                            && out.send(answer).await.is_err()
                        {
                            break;
                        }
                    }
                }
                Err(err) => tracing::warn!("cannot hear notifications' answers: {err}"),
            }
            futures::future::pending().await
        })
    })
}

// ---------------------------------------------------------------- Game Mode

const GAMEMODE: &str = "com.feralinteractive.GameMode";

/// Feral GameMode: None when it isn't installed; else whether it's on.
/// Asked of the desktop portal. Outside the Flatpak, only once the daemon
/// runs (asking would start it); inside, the sandbox hides its bus name, so
/// the portal's answer is what tells it's there.
pub async fn gamemode() -> Option<bool> {
    let conn = crate::bus::session().await.ok()?;
    if !crate::host::in_flatpak() {
        let bus = zbus::fdo::DBusProxy::new(&conn).await.ok()?;
        let name = zbus::names::BusName::try_from(GAMEMODE).ok()?;
        if !bus.name_has_owner(name).await.unwrap_or(false) {
            let installed = bus.list_activatable_names().await.unwrap_or_default().iter().any(|n| n.as_str() == GAMEMODE);
            return installed.then_some(false);
        }
    }
    let reply = conn
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.portal.GameMode", "Active"),
        )
        .await
        .ok()?;
    let value: zbus::zvariant::OwnedValue = reply.body().deserialize().ok()?;
    bool::try_from(value).ok()
}

/// Holds GameMode on, as a game would, or lets it go. There's no switch:
/// a registered process is what keeps it on (and its going ends it).
pub async fn hold_gamemode(on: bool) -> bool {
    let Ok(conn) = crate::bus::session().await else { return false };
    let pid = std::process::id() as i32;
    let reply = conn
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.GameMode"),
            if on { "RegisterGame" } else { "UnregisterGame" },
            &(pid,),
        )
        .await;
    // GameMode answers a refusal with a negative number, not an error.
    match reply.and_then(|r| r.body().deserialize::<i32>().map_err(Into::into)) {
        Ok(result) if result >= 0 => true,
        Ok(result) => {
            tracing::warn!("game mode refused: {result}");
            false
        }
        Err(err) => {
            tracing::warn!("game mode: {err}");
            false
        }
    }
}
