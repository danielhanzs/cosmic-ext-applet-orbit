// SPDX-License-Identifier: GPL-3.0-only

//! The phones paired with KDE Connect, over its daemon on the session bus:
//! their battery and notifications; ringing one, pinging it, sending it text.

use std::{collections::HashMap, time::Duration};

use cosmic::iced::{Subscription, stream};
use futures::{FutureExt, SinkExt, StreamExt};
use zbus::{
    MatchRule, MessageStream,
    zvariant::{OwnedValue, Value},
};

/// The daemon's name: older releases took the first, newer ones the second.
const SERVICES: [&str; 2] = ["org.kde.kdeconnect", "org.kde.kdeconnect.daemon"];
const ROOT: &str = "/modules/kdeconnect";
const DEVICE: &str = "org.kde.kdeconnect.device";
const NOTIFICATION: &str = "org.kde.kdeconnect.device.notifications.notification";
/// Notifications shown per device: the newest.
const MAX_NOTIFICATIONS: usize = 5;

#[derive(Debug, Clone)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub tablet: bool,
    /// Percent and charging, when its battery plugin tells.
    pub battery: Option<(i32, bool)>,
    /// What its plugins let do.
    pub ring: bool,
    pub ping: bool,
    pub share: bool,
    pub notifications: Vec<Notification>,
}

#[derive(Debug, Clone)]
pub struct Notification {
    /// Its object, to dismiss it by.
    pub path: String,
    pub app: String,
    pub title: String,
    pub text: String,
    pub dismissable: bool,
}

/// A fake phone for previews: no one's real device.
pub fn preview(name: &str) -> Vec<Device> {
    vec![Device {
        id: String::new(),
        name: name.to_string(),
        tablet: false,
        battery: Some((76, false)),
        ring: true,
        ping: true,
        share: true,
        notifications: Vec::new(),
    }]
}

/// KDE Connect running, or there to run.
pub async fn installed() -> bool {
    if let Ok(conn) = crate::bus::session().await
        && service(&conn).await.is_some()
    {
        return true;
    }
    crate::host::output("sh", &["-c", "command -v kdeconnect-cli"], 5).await.is_ok()
}

/// The paired devices in reach; None: the daemon isn't running.
pub async fn devices() -> Option<Vec<Device>> {
    read().await.inspect_err(|err| tracing::info!("kdeconnect: {err}")).ok().flatten()
}

/// Rings, pings or sends text to a device: a method of one of its plugins.
pub async fn send(id: String, plugin: &'static str, method: &'static str, text: Option<String>) {
    let result = async {
        let conn = crate::bus::session().await?;
        let service = service(&conn).await.ok_or_else(|| zbus::Error::Failure("not running".into()))?;
        let path = format!("{ROOT}/devices/{id}/{plugin}");
        let interface = format!("{DEVICE}.{plugin}");
        match text {
            Some(text) => conn.call_method(Some(service), path.as_str(), Some(interface.as_str()), method, &(text,)).await,
            None => conn.call_method(Some(service), path.as_str(), Some(interface.as_str()), method, &()).await,
        }
    };
    if let Err(err) = result.await {
        tracing::warn!("kdeconnect {plugin} {method}: {err}");
    }
}

/// Sends files to a device, picked in the desktop portal's file chooser.
/// Ok also when the user cancelled.
pub async fn send_files(id: String, title: &str) -> Result<(), String> {
    let conn = crate::bus::session().await.map_err(|e| e.to_string())?;
    let service = service(&conn).await.ok_or(crate::i18n::T.phone_not_running)?;
    let options = |token| HashMap::from([("handle_token", Value::from(token)), ("multiple", Value::from(true))]);
    let picked = crate::bus::portal("org.freedesktop.portal.FileChooser", "OpenFile", |token| ("", title, options(token))).await?;
    let uris = picked.and_then(|r| Vec::<String>::try_from(r.get("uris")?.try_clone().ok()?).ok()).unwrap_or_default();
    let path = format!("{ROOT}/devices/{id}/share");
    // One by one: shareUrls came later than shareUrl.
    for uri in uris {
        conn.call_method(Some(service), path.as_str(), Some("org.kde.kdeconnect.device.share"), "shareUrl", &(uri,))
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Dismisses a notification on the phone.
pub async fn dismiss(path: String) {
    let result = async {
        let conn = crate::bus::session().await?;
        let service = service(&conn).await.ok_or_else(|| zbus::Error::Failure("not running".into()))?;
        conn.call_method(Some(service), path.as_str(), Some(NOTIFICATION), "dismiss", &()).await
    };
    if let Err(err) = result.await {
        tracing::warn!("kdeconnect dismiss: {err}");
    }
}

/// Fires when the daemon says something changed (a device, its battery, a
/// notification). Subscribed only while the popup shows the card.
pub fn changes() -> Subscription<()> {
    Subscription::run(|| {
        stream::channel(4, async |mut out| {
            let rule = MatchRule::builder().msg_type(zbus::message::Type::Signal).path_namespace(ROOT).build();
            let signals = match (crate::bus::session().await, rule) {
                (Ok(conn), Ok(rule)) => MessageStream::for_match_rule(rule, &conn, std::num::NonZero::new(64)).await,
                (Err(err), _) | (_, Err(err)) => Err(err),
            };
            match signals {
                Ok(mut signals) => {
                    while signals.next().await.is_some() {
                        // A burst (a notification and the battery at once): read once after it.
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        while let Some(Some(_)) = signals.next().now_or_never() {}
                        _ = out.send(()).await;
                    }
                }
                Err(err) => tracing::warn!("cannot watch KDE Connect: {err}"),
            }
            futures::future::pending().await
        })
    })
}

/// The daemon's name on the bus, when it runs. Asked, not called: a call
/// would start it.
async fn service(conn: &zbus::Connection) -> Option<&'static str> {
    let dbus = zbus::fdo::DBusProxy::new(conn).await.ok()?;
    for name in SERVICES {
        if dbus.name_has_owner(name.try_into().ok()?).await.unwrap_or(false) {
            return Some(name);
        }
    }
    None
}

type Props = HashMap<String, OwnedValue>;

async fn call<R>(conn: &zbus::Connection, service: &str, path: &str, interface: &str, method: &str, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> zbus::Result<R>
where
    R: serde::de::DeserializeOwned + zbus::zvariant::Type,
{
    conn.call_method(Some(service), path, Some(interface), method, body).await?.body().deserialize()
}

async fn props(conn: &zbus::Connection, service: &str, path: &str, interface: &str) -> zbus::Result<Props> {
    call(conn, service, path, "org.freedesktop.DBus.Properties", "GetAll", &(interface,)).await
}

fn text(props: &Props, key: &str) -> String {
    props.get(key).and_then(|v| String::try_from(v.try_clone().ok()?).ok()).unwrap_or_default()
}

fn flag(props: &Props, key: &str) -> bool {
    props.get(key).and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
}

async fn read() -> zbus::Result<Option<Vec<Device>>> {
    let conn = crate::bus::session().await?;
    let Some(service) = service(&conn).await else { return Ok(None) };
    // Those in reach, paired.
    let ids: Vec<String> = call(&conn, service, ROOT, "org.kde.kdeconnect.daemon", "devices", &(true, true)).await?;
    let mut devices = Vec::new();
    for id in ids {
        match device(&conn, service, id).await {
            Ok(device) => devices.push(device),
            Err(err) => tracing::warn!("kdeconnect device: {err}"),
        }
    }
    Ok(Some(devices))
}

async fn device(conn: &zbus::Connection, service: &str, id: String) -> zbus::Result<Device> {
    let path = format!("{ROOT}/devices/{id}");
    let info = props(conn, service, &path, DEVICE).await?;
    let plugins: Vec<String> = call(conn, service, &path, DEVICE, "loadedPlugins", &()).await.unwrap_or_default();
    let has = |plugin: &str| plugins.iter().any(|p| p.strip_prefix("kdeconnect_") == Some(plugin));
    let mut battery = None;
    if has("battery")
        && let Ok(b) = props(conn, service, &format!("{path}/battery"), "org.kde.kdeconnect.device.battery").await
    {
        let charge = b.get("charge").and_then(|v| i32::try_from(v).ok()).unwrap_or(-1);
        // -1: not told yet.
        battery = (charge >= 0).then(|| (charge, flag(&b, "isCharging")));
    }
    let notifications = if has("notifications") { notifications(conn, service, &path).await } else { Vec::new() };
    Ok(Device {
        name: text(&info, "name"),
        tablet: text(&info, "type") == "tablet",
        battery,
        ring: has("findmyphone"),
        ping: has("ping"),
        share: has("share"),
        notifications,
        id,
    })
}

async fn notifications(conn: &zbus::Connection, service: &str, path: &str) -> Vec<Notification> {
    let ids: Vec<String> = call(conn, service, &format!("{path}/notifications"), "org.kde.kdeconnect.device.notifications", "activeNotifications", &())
        .await
        .unwrap_or_default();
    let mut list = Vec::new();
    for id in newest(ids).into_iter().take(MAX_NOTIFICATIONS) {
        let path = format!("{path}/notifications/{id}");
        let Ok(p) = props(conn, service, &path, NOTIFICATION).await else { continue };
        list.push(Notification { app: text(&p, "appName"), title: text(&p, "title"), text: text(&p, "text"), dismissable: flag(&p, "dismissable"), path });
    }
    list
}

/// The daemon numbers notifications as they come, and lists them in no order:
/// the newest first.
fn newest(mut ids: Vec<String>) -> Vec<String> {
    ids.sort_by_key(|id| std::cmp::Reverse(id.parse::<u64>().unwrap_or(0)));
    ids
}

#[cfg(test)]
mod tests {
    #[test]
    fn newest_first() {
        let ids = ["3", "10", "1", "x"].map(String::from).to_vec();
        assert_eq!(super::newest(ids), ["10", "3", "1", "x"]);
    }

    #[test]
    fn newest_handles_empty_and_non_numeric() {
        assert!(super::newest(Vec::new()).is_empty());
        let ids = ["a", "0", "2"].map(String::from).to_vec();
        assert_eq!(super::newest(ids), ["2", "a", "0"]);
    }
}
