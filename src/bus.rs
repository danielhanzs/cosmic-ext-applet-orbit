// SPDX-License-Identifier: GPL-3.0-only

//! One connection to each bus, shared: a new one for every read would
//! connect, authenticate and say hello again each time. And asking the
//! desktop portal, which answers by a signal.

use std::{collections::HashMap, time::Duration};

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

/// Resolves the current unique bus name (`:1.xxx`) owning `name`, starting an
/// activatable service if needed. Required before matching signals by sender,
/// because `zbus` skips client-side sender matching for well-known names.
pub async fn name_owner(conn: &zbus::Connection, name: &'static str) -> zbus::Result<zbus::names::OwnedUniqueName> {
    let bus = zbus::fdo::DBusProxy::new(conn).await?;
    let well_known = zbus::names::WellKnownName::try_from(name)?;
    let bus_name = zbus::names::BusName::from(well_known.clone());
    if let Ok(owner) = bus.get_name_owner(bus_name.clone()).await {
        return Ok(owner);
    }
    _ = bus.start_service_by_name(well_known, 0).await;
    bus.get_name_owner(bus_name).await.map_err(zbus::Error::from)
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
    let portal_owner = name_owner(&conn, "org.freedesktop.portal.Desktop").await.map_err(fail)?;
    let rand = crate::host::hex_random::<16>().ok_or("no entropy for portal token")?;
    let token = format!("orbit_{rand}");
    let sender = conn.unique_name().ok_or("no bus name")?.trim_start_matches(':').replace('.', "_");
    // The answer comes on a request object named by our unguessable token:
    // subscribed before asking and pinned to the portal's unique bus owner.
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .and_then(|r| r.member("Response"))
        .and_then(|r| r.sender(portal_owner.as_str()))
        .and_then(|r| r.path(path.as_str()))
        .map_err(fail)?
        .build();
    let mut responses = zbus::MessageStream::for_match_rule(rule, &conn, Some(1)).await.map_err(fail)?;
    conn.call_method(Some(portal_owner.as_str()), "/org/freedesktop/portal/desktop", Some(interface), method, &body(token))
        .await
        .map_err(fail)?;
    // Long enough to look through folders; verify the unique sender on receipt.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
    let message = loop {
        match tokio::time::timeout_at(deadline, responses.next()).await {
            Ok(Some(Ok(msg))) => {
                if msg.header().sender().is_some_and(|s| s.as_str() == portal_owner.as_str()) {
                    break msg;
                }
            }
            _ => return Ok(None),
        }
    };
    let (code, results): (u32, HashMap<String, OwnedValue>) = message.body().deserialize().map_err(fail)?;
    match code {
        0 => Ok(Some(results)),
        1 => Ok(None),
        _ => Err("the portal failed".into()),
    }
}
