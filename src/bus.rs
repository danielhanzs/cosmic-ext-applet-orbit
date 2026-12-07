// SPDX-License-Identifier: GPL-3.0-only

//! One connection to each bus, shared: a new one for every read would
//! connect, authenticate and say hello again each time. And asking the
//! desktop portal, which answers by a signal.

use std::{
    collections::HashMap,
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

use futures::StreamExt;
use tokio::sync::OnceCell;
use zbus::zvariant::OwnedValue;

pub async fn system() -> zbus::Result<zbus::Connection> {
    static BUS: OnceCell<zbus::Connection> = OnceCell::const_new();
    BUS.get_or_try_init(zbus::Connection::system).await.cloned()
}

pub async fn session() -> zbus::Result<zbus::Connection> {
    static BUS: OnceCell<zbus::Connection> = OnceCell::const_new();
    BUS.get_or_try_init(zbus::Connection::session).await.cloned()
}

/// Asks the desktop portal and waits for the answer: its results, None if
/// the user cancelled. `body` makes the call's arguments from the request's
/// handle_token, which goes in its options.
pub async fn portal<B>(interface: &str, method: &str, body: impl FnOnce(String) -> B) -> Result<Option<HashMap<String, OwnedValue>>, String>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let fail = |e: zbus::Error| e.to_string();
    let conn = session().await.map_err(fail)?;
    static ASKED: AtomicU32 = AtomicU32::new(0);
    let token = format!("orbit{}", ASKED.fetch_add(1, Ordering::Relaxed));
    let sender = conn.unique_name().ok_or("no bus name")?.trim_start_matches(':').replace('.', "_");
    // The answer comes on a request object named by our token: listened
    // for before asking, so it can't come first.
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .and_then(|r| r.member("Response"))
        // The portal's own answer: the path can be guessed by anyone on the bus.
        .and_then(|r| r.sender("org.freedesktop.portal.Desktop"))
        .and_then(|r| r.path(path.as_str()))
        .map_err(fail)?
        .build();
    let mut responses = zbus::MessageStream::for_match_rule(rule, &conn, Some(1)).await.map_err(fail)?;
    conn.call_method(Some("org.freedesktop.portal.Desktop"), "/org/freedesktop/portal/desktop", Some(interface), method, &body(token))
        .await
        .map_err(fail)?;
    // Long enough to look through folders.
    let message = match tokio::time::timeout(Duration::from_secs(600), responses.next()).await {
        Ok(Some(Ok(message))) => message,
        _ => return Ok(None),
    };
    let (code, results): (u32, HashMap<String, OwnedValue>) = message.body().deserialize().map_err(fail)?;
    match code {
        0 => Ok(Some(results)),
        1 => Ok(None),
        _ => Err("the portal failed".into()),
    }
}
