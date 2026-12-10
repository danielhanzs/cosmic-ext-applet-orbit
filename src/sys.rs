// SPDX-License-Identifier: GPL-3.0-only

//! System state over D-Bus: NetworkManager, BlueZ, UPower, power profiles and
//! COSMIC's brightness. Every read is a fresh snapshot; `changes()` tells the
//! app when to take a new one.

use std::collections::HashMap;

use cosmic::iced::{Subscription, stream};
use futures::{SinkExt, StreamExt};
use zbus::{
    MatchRule, MessageStream,
    proxy::{CacheProperties, Defaults},
    ObjectPath, OwnedObjectPath, OwnedVariant, Variant,
};

type Settings = HashMap<String, HashMap<String, OwnedVariant>>;

/// A proxy that reads properties fresh instead of caching them.
async fn proxy<T>(conn: &zbus::Connection, path: Option<OwnedObjectPath>) -> zbus::Result<T>
where
    T: From<zbus::Proxy<'static>> + Defaults,
{
    let builder = zbus::proxy::Builder::<T>::new(conn).cache_properties(CacheProperties::No);
    match path {
        Some(path) => builder.path(path.into_inner()).build().await,
        None => builder.build().await,
    }
}

fn root() -> ObjectPath<'static> {
    ObjectPath::from_static_str_unchecked("/")
}

// ---------------------------------------------------------------- network

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
trait Nm {
    fn get_devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
    fn activate_connection(
        &self,
        connection: &ObjectPath<'_>,
        device: &ObjectPath<'_>,
        specific_object: &ObjectPath<'_>,
    ) -> zbus::Result<OwnedObjectPath>;
    fn add_and_activate_connection(
        &self,
        connection: HashMap<&str, HashMap<&str, Variant<'_>>>,
        device: &ObjectPath<'_>,
        specific_object: &ObjectPath<'_>,
    ) -> zbus::Result<(OwnedObjectPath, OwnedObjectPath)>;
    fn deactivate_connection(&self, active_connection: &ObjectPath<'_>) -> zbus::Result<()>;
    #[zbus(property)]
    fn wireless_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_wireless_enabled(&self, value: bool) -> zbus::Result<()>;
    #[zbus(property)]
    fn active_connections(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
    #[zbus(property)]
    fn primary_connection(&self) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Settings",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager/Settings"
)]
trait NmSettings {
    fn list_connections(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Settings.Connection",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/"
)]
trait NmConnection {
    fn get_settings(&self) -> zbus::Result<Settings>;
    fn get_secrets(&self, setting_name: &str) -> zbus::Result<Settings>;
    fn update(&self, properties: Settings) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Connection.Active",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/"
)]
trait NmActive {
    #[zbus(property)]
    fn connection(&self) -> zbus::Result<OwnedObjectPath>;
    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;
    #[zbus(property, name = "Type")]
    fn kind(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn id(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Device",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/"
)]
trait NmDevice {
    #[zbus(property)]
    fn device_type(&self) -> zbus::Result<u32>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Device.Wireless",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/"
)]
trait NmWireless {
    fn request_scan(&self, options: HashMap<&str, Variant<'_>>) -> zbus::Result<()>;
    #[zbus(property)]
    fn access_points(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
    #[zbus(property)]
    fn active_access_point(&self) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.AccessPoint",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/"
)]
trait NmAccessPoint {
    #[zbus(property)]
    fn ssid(&self) -> zbus::Result<Vec<u8>>;
    #[zbus(property)]
    fn strength(&self) -> zbus::Result<u8>;
    #[zbus(property)]
    fn wpa_flags(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn rsn_flags(&self) -> zbus::Result<u32>;
}

#[derive(Debug, Clone, Default)]
pub struct Network {
    pub wifi_enabled: bool,
    pub wifi_device: Option<OwnedObjectPath>,
    /// The wired or wireless connection in use.
    pub primary: Option<Primary>,
    pub access_points: Vec<AccessPoint>,
    pub vpns: Vec<Vpn>,
    /// The saved hotspot: a Wi-Fi connection in access point mode.
    pub hotspot: Option<Hotspot>,
}

#[derive(Debug, Clone)]
pub struct Hotspot {
    pub path: OwnedObjectPath,
    pub ssid: String,
    /// The active connection while it's on.
    pub active: Option<OwnedObjectPath>,
}

#[derive(Debug, Clone)]
pub struct Primary {
    pub name: String,
    pub wired: bool,
}

#[derive(Debug, Clone)]
pub struct AccessPoint {
    pub ssid: String,
    pub path: OwnedObjectPath,
    pub strength: u8,
    pub secure: bool,
    pub active: bool,
    /// The saved connection for this network, if any.
    pub saved: Option<OwnedObjectPath>,
}

#[derive(Debug, Clone)]
pub struct Vpn {
    pub name: String,
    pub path: OwnedObjectPath,
    pub last_used: u64,
    /// The active connection, and whether it is fully up.
    pub active: Option<(OwnedObjectPath, bool)>,
}

fn text(settings: &Settings, group: &str, key: &str) -> Option<String> {
    String::try_from(settings.get(group)?.get(key)?.try_clone().ok()?).ok()
}

pub async fn network() -> zbus::Result<Network> {
    let conn = crate::bus::system().await?;
    let nm: NmProxy = proxy(&conn, None).await?;
    let mut net = Network {
        wifi_enabled: nm.wireless_enabled().await?,
        ..Default::default()
    };

    // Saved connections: VPNs, and Wi-Fi networks by SSID.
    let mut saved_wifi = HashMap::new();
    let mut vpns = HashMap::new();
    let list: NmSettingsProxy = proxy(&conn, None).await?;
    // Objects can go between listing and reading them: those are skipped,
    // not the whole snapshot.
    for path in list.list_connections().await? {
        let Ok(connection) = proxy::<NmConnectionProxy>(&conn, Some(path.clone())).await else { continue };
        let Ok(settings) = connection.get_settings().await else { continue };
        let name = text(&settings, "connection", "id").unwrap_or_default();
        let last_used = settings
            .get("connection")
            .and_then(|c| c.get("timestamp"))
            .and_then(|v| u64::try_from(v).ok())
            .unwrap_or(0);
        match text(&settings, "connection", "type").as_deref() {
            Some("vpn" | "wireguard") => {
                vpns.insert(path.clone(), Vpn { name, path, last_used, active: None });
            }
            Some("802-11-wireless") => {
                let ssid = settings
                    .get("802-11-wireless")
                    .and_then(|w| w.get("ssid"))
                    .and_then(|v| Vec::<u8>::try_from(v.try_clone().ok()?).ok())
                    .map(|ssid| String::from_utf8_lossy(&ssid).into_owned());
                let Some(ssid) = ssid else { continue };
                if text(&settings, "802-11-wireless", "mode").as_deref() == Some("ap") {
                    net.hotspot = Some(Hotspot { path, ssid, active: None });
                } else {
                    saved_wifi.insert(ssid, path);
                }
            }
            _ => {}
        }
    }

    for path in nm.active_connections().await? {
        let Ok(active) = proxy::<NmActiveProxy>(&conn, Some(path.clone())).await else { continue };
        let Ok(kind) = active.kind().await else { continue };
        let up = active.state().await.unwrap_or(0) == 2;
        let saved = active.connection().await.ok();
        if let Some(hotspot) = net.hotspot.as_mut().filter(|h| saved.as_ref() == Some(&h.path)) {
            hotspot.active = Some(path);
            continue;
        }
        match kind.as_str() {
            "vpn" | "wireguard" => {
                if let Some(vpn) = saved.as_ref().and_then(|saved| vpns.get_mut(saved)) {
                    vpn.active = Some((path, up));
                }
            }
            // The cable before Wi-Fi when both are up: it's the one the
            // traffic takes.
            "802-3-ethernet" | "802-11-wireless" if up && net.primary.as_ref().is_none_or(|p| !p.wired && kind == "802-3-ethernet") => {
                net.primary = Some(Primary {
                    name: active.id().await.unwrap_or_default(),
                    wired: kind == "802-3-ethernet",
                });
            }
            _ => {}
        }
    }
    net.vpns = vpns.into_values().collect();
    net.vpns.sort_by_key(|v| (std::cmp::Reverse(v.last_used), v.name.clone()));

    for device in nm.get_devices().await? {
        let Ok(device_proxy) = proxy::<NmDeviceProxy>(&conn, Some(device.clone())).await else { continue };
        let Ok(kind) = device_proxy.device_type().await else { continue };
        // 2: Wi-Fi.
        if kind != 2 {
            continue;
        }
        let Ok(wireless) = proxy::<NmWirelessProxy>(&conn, Some(device.clone())).await else { continue };
        let current = wireless.active_access_point().await.ok();
        let mut seen = HashMap::<String, AccessPoint>::new();
        for ap_path in wireless.access_points().await.unwrap_or_default() {
            let Ok(ap) = proxy::<NmAccessPointProxy>(&conn, Some(ap_path.clone())).await else { continue };
            let Ok(ssid) = ap.ssid().await else { continue };
            if ssid.is_empty() {
                continue;
            }
            let ssid = String::from_utf8_lossy(&ssid).into_owned();
            let strength = ap.strength().await.unwrap_or(0);
            let secure = ap.wpa_flags().await.unwrap_or(0) != 0 || ap.rsn_flags().await.unwrap_or(0) != 0;
            let active = current.as_ref() == Some(&ap_path);
            // One entry per network: the strongest access point, or the one in use.
            if seen.get(&ssid).is_some_and(|old| old.active || old.strength >= strength) && !active {
                continue;
            }
            let saved = saved_wifi.get(&ssid).cloned();
            seen.insert(ssid.clone(), AccessPoint { ssid, path: ap_path, strength, secure, active, saved });
        }
        net.access_points = seen.into_values().collect();
        net.access_points
            .sort_by_key(|ap| (!ap.active, ap.saved.is_none(), std::cmp::Reverse(ap.strength)));
        net.wifi_device = Some(device);
        break;
    }
    Ok(net)
}

pub async fn set_wifi(on: bool) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    proxy::<NmProxy>(&conn, None).await?.set_wireless_enabled(on).await
}

pub async fn scan_wifi(device: OwnedObjectPath) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    proxy::<NmWirelessProxy>(&conn, Some(device)).await?.request_scan(HashMap::new()).await
}

/// Join a network: its saved connection, or a new one; NetworkManager asks
/// our secret agent for the password if it needs one.
pub async fn join_wifi(device: OwnedObjectPath, ap: AccessPoint) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    let nm: NmProxy = proxy(&conn, None).await?;
    match ap.saved {
        Some(saved) => nm.activate_connection(&saved, &device, &ap.path).await.map(drop),
        None => nm.add_and_activate_connection(HashMap::new(), &device, &ap.path).await.map(drop),
    }
}

pub async fn disconnect(active: OwnedObjectPath) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    proxy::<NmProxy>(&conn, None).await?.deactivate_connection(&active).await
}

/// Starts the hotspot: the saved one, or a new one named after the computer
/// with a random password, which NetworkManager keeps.
pub async fn start_hotspot(device: OwnedObjectPath, saved: Option<OwnedObjectPath>) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    let nm: NmProxy = proxy(&conn, None).await?;
    if let Some(saved) = saved {
        return nm.activate_connection(&saved, &device, &root()).await.map(drop);
    }
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_string();
    // SSIDs are at most 32 bytes: cut a long host name on a character boundary.
    let mut ssid = if host.is_empty() { "Orbit".to_string() } else { host };
    while ssid.len() > 32 {
        ssid.pop();
    }
    let settings = HashMap::from([
        (
            "connection",
            HashMap::from([
                ("id", Variant::from("Hotspot")),
                ("type", Variant::from("802-11-wireless")),
                ("autoconnect", Variant::from(false)),
            ]),
        ),
        (
            "802-11-wireless",
            HashMap::from([("ssid", Variant::from(ssid.into_bytes())), ("mode", Variant::from("ap"))]),
        ),
        (
            "802-11-wireless-security",
            HashMap::from([("key-mgmt", Variant::from("wpa-psk")), ("psk", Variant::from(password().ok_or_else(|| zbus::Error::Failure("no random source".into()))?))]),
        ),
        ("ipv4", HashMap::from([("method", Variant::from("shared"))])),
        ("ipv6", HashMap::from([("method", Variant::from("ignore"))])),
    ]);
    nm.add_and_activate_connection(settings, &device, &root()).await.map(drop)
}

/// Twelve letters and digits, from the kernel's random source; none
/// without one (a guessable password would be worse than no hotspot).
fn password() -> Option<String> {
    const CHARS: &[u8] = b"abcdefghjkmnpqrstuvwxyzABCDEFGHJKMNPQRSTUVWXYZ23456789";
    Some(crate::host::random::<12>()?.iter().map(|b| CHARS[*b as usize % CHARS.len()] as char).collect())
}

/// A saved Wi-Fi network's password (the hotspot's, or one joined), to
/// show or share.
pub async fn wifi_password(saved: OwnedObjectPath) -> Option<String> {
    let conn = crate::bus::system().await.ok()?;
    let secrets = proxy::<NmConnectionProxy>(&conn, Some(saved)).await.ok()?.get_secrets("802-11-wireless-security").await.ok()?;
    text(&secrets, "802-11-wireless-security", "psk")
}

pub async fn connect(saved: OwnedObjectPath) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    proxy::<NmProxy>(&conn, None).await?.activate_connection(&saved, &root(), &root()).await.map(drop)
}

// ---------------------------------------------------------------- bluetooth

#[derive(Debug, Clone, Default)]
pub struct Bluetooth {
    pub adapter: Option<OwnedObjectPath>,
    pub powered: bool,
    /// Looking for devices near.
    pub discovering: bool,
    /// Paired ones.
    pub devices: Vec<BtDevice>,
    /// Others found near, with a name to tell them by.
    pub found: Vec<BtDevice>,
}

#[derive(Debug, Clone)]
pub struct BtDevice {
    pub path: OwnedObjectPath,
    pub name: String,
    pub icon: String,
    pub connected: bool,
    pub battery: Option<u8>,
    /// Headphones or a headset.
    pub headphones: bool,
}

type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedVariant>>>;

pub async fn bluetooth() -> zbus::Result<Bluetooth> {
    let conn = crate::bus::system().await?;
    let objects: Objects = zbus::fdo::ObjectManagerProxy::builder(&conn)
        .destination("org.bluez")
        .path("/")
        .build()
        .await?
        .get_managed_objects()
        .await?
        .into_iter()
        .map(|(path, ifaces)| (path, ifaces.into_iter().map(|(k, v)| (k.to_string(), v)).collect()))
        .collect();
    let flag = |props: &HashMap<String, OwnedVariant>, key: &str| {
        props.get(key).and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
    };
    let string = |props: &HashMap<String, OwnedVariant>, key: &str| {
        props.get(key).and_then(|v| String::try_from(v.try_clone().ok()?).ok())
    };
    let mut bt = Bluetooth::default();
    for (path, ifaces) in &objects {
        if let Some(adapter) = ifaces.get("org.bluez.Adapter1") {
            if bt.adapter.is_none() {
                bt.adapter = Some(path.clone());
                bt.powered = flag(adapter, "Powered");
                bt.discovering = flag(adapter, "Discovering");
            }
        }
        if let Some(device) = ifaces.get("org.bluez.Device1") {
            let paired = flag(device, "Paired");
            // Unpaired and nameless: a bare address, of no use to pick from.
            if !paired && string(device, "Name").is_none() {
                continue;
            }
            let icon = string(device, "Icon").unwrap_or_else(|| "bluetooth".into());
            // Without the icon, by its class: audio (major 4), and a headset,
            // hands-free or headphones (minor 1, 2, 6).
            let class = device.get("Class").and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
            let headphones = matches!(icon.as_str(), "audio-headset" | "audio-headphones")
                || ((class >> 8) & 0x1f == 4 && matches!((class >> 2) & 0x3f, 1 | 2 | 6));
            (if paired { &mut bt.devices } else { &mut bt.found }).push(BtDevice {
                path: path.clone(),
                name: string(device, "Alias").or_else(|| string(device, "Name")).unwrap_or_default(),
                headphones,
                icon,
                connected: flag(device, "Connected"),
                battery: ifaces
                    .get("org.bluez.Battery1")
                    .and_then(|b| b.get("Percentage"))
                    .and_then(|v| u8::try_from(v).ok()),
            });
        }
    }
    bt.devices.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    bt.found.sort_by_key(|d| d.name.to_lowercase());
    Ok(bt)
}

async fn set_property(
    conn: &zbus::Connection,
    service: &str,
    path: &ObjectPath<'_>,
    iface: &str,
    name: &str,
    value: Variant<'_>,
) -> zbus::Result<()> {
    zbus::fdo::PropertiesProxy::builder(conn)
        .destination(service)
        .path(path)
        .build()
        .await?
        .set(iface.try_into()?, name, &value)
        .await
        .map_err(Into::into)
}

/// Turning on first lifts any rfkill soft block: COSMIC's own Bluetooth
/// switch turns off with `rfkill block`, and BlueZ refuses to power a
/// blocked adapter (`org.bluez.Error.Failed`). Right after the unblock the
/// adapter can still refuse for a moment, so powering is retried.
pub async fn set_bluetooth(adapter: OwnedObjectPath, on: bool) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    if !on {
        return set_property(&conn, "org.bluez", &adapter, "org.bluez.Adapter1", "Powered", false.into()).await;
    }
    if let Err(e) = rfkill_unblock_bluetooth() {
        // In the Flatpak that device isn't there: the host's rfkill then.
        if crate::host::output("rfkill", &["unblock", "bluetooth"], 3).await.is_err() {
            tracing::warn!("rfkill unblock: {e}");
        }
    }
    let mut result = Ok(());
    for attempt in 0..5u64 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(200 * attempt)).await;
        }
        result = set_property(&conn, "org.bluez", &adapter, "org.bluez.Adapter1", "Powered", true.into()).await;
        if result.is_ok() {
            break;
        }
    }
    result
}

/// Lifts the soft block on every Bluetooth radio, as `rfkill unblock
/// bluetooth` does, by writing one `struct rfkill_event` (idx: u32, type,
/// op, soft, hard: u8) to /dev/rfkill. The session user may write to it
/// (logind's uaccess ACL).
fn rfkill_unblock_bluetooth() -> std::io::Result<()> {
    use std::io::Write;
    const TYPE_BLUETOOTH: u8 = 2;
    const OP_CHANGE_ALL: u8 = 3;
    let mut event = [0u8; 8];
    event[4] = TYPE_BLUETOOTH;
    event[5] = OP_CHANGE_ALL;
    // event[6], soft = 0: unblocked.
    std::fs::OpenOptions::new().write(true).open("/dev/rfkill")?.write_all(&event)
}

/// Looking for devices near started or stopped. BlueZ counts it per
/// client: ours stops when we say so, or when Orbit goes.
pub async fn bt_discover(adapter: OwnedObjectPath, on: bool) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    let method = if on { "StartDiscovery" } else { "StopDiscovery" };
    conn.call_method(Some("org.bluez"), &adapter, Some("org.bluez.Adapter1"), method, &()).await.map(drop)
}

/// A found device paired, trusted (so it comes back by itself) and
/// connected. One that asks for a code needs the desktop's pairing agent.
pub async fn bt_pair(device: OwnedObjectPath) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    conn.call_method(Some("org.bluez"), &device, Some("org.bluez.Device1"), "Pair", &()).await?;
    set_property(&conn, "org.bluez", &device, "org.bluez.Device1", "Trusted", true.into()).await?;
    conn.call_method(Some("org.bluez"), &device, Some("org.bluez.Device1"), "Connect", &()).await.map(drop)
}

pub async fn bt_connect(device: OwnedObjectPath, connect: bool) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    let method = if connect { "Connect" } else { "Disconnect" };
    conn.call_method(Some("org.bluez"), &device, Some("org.bluez.Device1"), method, &())
        .await
        .map(drop)
}

// ---------------------------------------------------------------- power

#[zbus::proxy(
    interface = "org.freedesktop.UPower.Device",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower/devices/DisplayDevice"
)]
trait Battery {
    #[zbus(property)]
    fn percentage(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn is_present(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn time_to_empty(&self) -> zbus::Result<i64>;
    #[zbus(property)]
    fn time_to_full(&self) -> zbus::Result<i64>;
}

#[derive(Debug, Clone)]
pub struct BatteryState {
    pub percent: f64,
    /// Plugged in: charging, or full.
    pub charging: bool,
    /// Charge going in now: not full, nor held at a charge limit.
    pub filling: bool,
    /// Until empty, or (charging) full; None while UPower can't tell.
    pub left: Option<std::time::Duration>,
}

pub async fn battery() -> zbus::Result<Option<BatteryState>> {
    let conn = crate::bus::system().await?;
    let battery: BatteryProxy = proxy(&conn, None).await?;
    if !battery.is_present().await? {
        return Ok(None);
    }
    // 1: charging, 4: fully charged, 5: plugged in but held (a charge limit).
    let state = battery.state().await?;
    let left = match state {
        1 => battery.time_to_full().await.unwrap_or(0),
        2 => battery.time_to_empty().await.unwrap_or(0),
        _ => 0,
    };
    Ok(Some(BatteryState {
        percent: battery.percentage().await?,
        charging: matches!(state, 1 | 4 | 5),
        filling: state == 1,
        left: (left > 0).then(|| std::time::Duration::from_secs(left as u64)),
    }))
}

#[zbus::proxy(
    interface = "org.freedesktop.UPower",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower"
)]
trait UPower {
    fn enumerate_devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

#[zbus::proxy(interface = "org.freedesktop.UPower.Device", default_service = "org.freedesktop.UPower", default_path = "/")]
trait UPowerDevice {
    #[zbus(property, name = "Type")]
    fn kind(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn model(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn percentage(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn power_supply(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn charge_threshold_settings_supported(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn charge_threshold_supported(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn charge_threshold_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn charge_end_threshold(&self) -> zbus::Result<u32>;
    fn enable_charge_threshold(&self, enable: bool) -> zbus::Result<()>;
    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn energy_full(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn energy_full_design(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn energy_rate(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn charge_cycles(&self) -> zbus::Result<i32>;
    /// (when, value, state) records.
    fn get_history(&self, kind: &str, timespan: u32, resolution: u32) -> zbus::Result<Vec<(u32, f64, u32)>>;
}

/// The laptop battery's wear, what flows in or out, and its day.
#[derive(Debug, Clone, Default)]
pub struct BatteryHealth {
    /// What it holds full of what it held new, 0..1 (or a bit above).
    pub health: Option<f64>,
    pub cycles: Option<i32>,
    /// Watts, in while `charging`.
    pub rate: f64,
    pub charging: bool,
    /// The charge over the last day, 0..1, oldest first.
    pub history: Vec<f32>,
}

pub async fn battery_health() -> Option<BatteryHealth> {
    let conn = crate::bus::system().await.ok()?;
    for path in proxy::<UPowerProxy>(&conn, None).await.ok()?.enumerate_devices().await.ok()? {
        let Ok(device) = proxy::<UPowerDeviceProxy>(&conn, Some(path)).await else { continue };
        // 2: a battery; one that powers the computer.
        if device.kind().await.ok() != Some(2) || device.power_supply().await.ok() != Some(true) {
            continue;
        }
        let (full, design) = (device.energy_full().await.unwrap_or(0.0), device.energy_full_design().await.unwrap_or(0.0));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
        return Some(BatteryHealth {
            health: (full > 0.0 && design > 0.0).then(|| full / design),
            cycles: device.charge_cycles().await.ok().filter(|c| *c > 0),
            rate: device.energy_rate().await.unwrap_or(0.0),
            charging: device.state().await.ok() == Some(1),
            history: charge_curve(&device.get_history("charge", 86400, 120).await.unwrap_or_default(), now),
        });
    }
    None
}

/// UPower's charge records (newest first, sparse: one when it changes) as
/// 40 even steps over the day, each the last known; none before the first.
fn charge_curve(records: &[(u32, f64, u32)], now: u32) -> Vec<f32> {
    let mut known: Vec<(u32, f64)> = records.iter().filter(|r| r.2 != 0).map(|r| (r.0, r.1)).collect();
    known.sort_by_key(|r| r.0);
    (1..=40u32)
        .filter_map(|i| {
            let at = now.saturating_sub(86400) + i * 2160;
            known.iter().rev().find(|r| r.0 <= at).map(|r| (r.1 / 100.0) as f32)
        })
        .collect()
}

/// A mouse, keyboard, headset, phone… with a battery.
#[derive(Debug, Clone)]
pub struct Peripheral {
    pub name: String,
    pub icon: &'static str,
    pub percent: f64,
}

/// UPower's device types, as icons.
fn peripheral_icon(kind: u32) -> &'static str {
    match kind {
        5 => "input-mouse-symbolic",
        6 => "input-keyboard-symbolic",
        8 => "phone-symbolic",
        12 => "input-gaming-symbolic",
        13 | 10 => "input-tablet-symbolic",
        17 => "audio-headset-symbolic",
        18 => "audio-speakers-symbolic",
        19 => "audio-headphones-symbolic",
        _ => "bluetooth-active-symbolic",
    }
}

pub async fn peripherals() -> zbus::Result<Vec<Peripheral>> {
    let conn = crate::bus::system().await?;
    let mut found = Vec::new();
    for path in proxy::<UPowerProxy>(&conn, None).await?.enumerate_devices().await? {
        let Ok(device) = proxy::<UPowerDeviceProxy>(&conn, Some(path)).await else { continue };
        // The computer's own batteries and power lines supply it; these don't.
        let (Ok(false), Ok(kind)) = (device.power_supply().await, device.kind().await) else { continue };
        // 1: line power, 2: battery, 3: UPS, 4: monitor.
        if kind <= 4 {
            continue;
        }
        let percent = device.percentage().await.unwrap_or(0.0);
        if percent <= 0.0 {
            continue;
        }
        found.push(Peripheral {
            name: device.model().await.unwrap_or_default(),
            icon: peripheral_icon(kind),
            percent,
        });
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

#[zbus::proxy(
    interface = "net.hadess.PowerProfiles",
    default_service = "net.hadess.PowerProfiles",
    default_path = "/net/hadess/PowerProfiles"
)]
trait PowerProfiles {
    #[zbus(property)]
    fn active_profile(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn set_active_profile(&self, profile: &str) -> zbus::Result<()>;
    #[zbus(property)]
    fn profiles(&self) -> zbus::Result<Vec<HashMap<String, OwnedVariant>>>;
}

#[derive(Debug, Clone, Default)]
pub struct Profiles {
    pub active: String,
    pub available: Vec<String>,
}

pub async fn profiles() -> zbus::Result<Profiles> {
    let conn = crate::bus::system().await?;
    let ppd: PowerProfilesProxy = proxy(&conn, None).await?;
    let mut available: Vec<String> = ppd
        .profiles()
        .await?
        .into_iter()
        .filter_map(|p| String::try_from(p.get("Profile")?.try_clone().ok()?).ok())
        .collect();
    // In the order COSMIC's battery applet lists them.
    available.sort_by_key(|p| match p.as_str() {
        "power-saver" => 0,
        "balanced" => 1,
        "performance" => 2,
        _ => 3,
    });
    Ok(Profiles { active: ppd.active_profile().await?, available })
}

pub async fn set_profile(profile: String) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    proxy::<PowerProfilesProxy>(&conn, None).await?.set_active_profile(&profile).await
}

#[zbus::proxy(
    interface = "com.system76.CosmicSettingsDaemon",
    default_service = "com.system76.CosmicSettingsDaemon",
    default_path = "/com/system76/CosmicSettingsDaemon"
)]
trait SettingsDaemon {
    #[zbus(property)]
    fn display_brightness(&self) -> zbus::Result<i32>;
    #[zbus(property)]
    fn set_display_brightness(&self, value: i32) -> zbus::Result<()>;
    #[zbus(property)]
    fn max_display_brightness(&self) -> zbus::Result<i32>;
}

/// The screen's brightness, 0 to 1, if it can be set.
pub async fn brightness() -> zbus::Result<Option<f32>> {
    let conn = crate::bus::session().await?;
    let daemon: SettingsDaemonProxy = proxy(&conn, None).await?;
    let max = daemon.max_display_brightness().await?;
    if max <= 0 {
        return Ok(None);
    }
    Ok(Some(daemon.display_brightness().await? as f32 / max as f32))
}

pub async fn set_brightness(level: f32) -> zbus::Result<()> {
    let conn = crate::bus::session().await?;
    let daemon: SettingsDaemonProxy = proxy(&conn, None).await?;
    let max = daemon.max_display_brightness().await?;
    daemon.set_display_brightness((level * max as f32).round().max(1.0) as i32).await
}

// ---------------------------------------------------------------- changes

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    Network,
    Bluetooth,
    Battery,
    Profiles,
    Brightness,
    Media,
}

/// Fires whenever one of the watched services says something changed.
pub fn changes() -> Subscription<Source> {
    Subscription::run(|| {
        stream::channel(16, async |mut out| {
            let (Ok(system), Ok(session)) =
                (crate::bus::system().await, crate::bus::session().await)
            else {
                tracing::error!("no D-Bus connection");
                return futures::future::pending().await;
            };
            // By path: zbus can't tell a well-known sender apart on its side,
            // so a sender rule would let every signal on the bus through.
            let watch: [(&zbus::Connection, &str, Source); 7] = [
                (&system, "/org/freedesktop/NetworkManager", Source::Network),
                (&system, "/org/bluez", Source::Bluetooth),
                (&system, "/org/freedesktop/UPower/devices", Source::Battery),
                (&system, "/org/freedesktop/UPower/PowerProfiles", Source::Profiles),
                (&system, "/net/hadess/PowerProfiles", Source::Profiles),
                (&session, "/com/system76/CosmicSettingsDaemon", Source::Brightness),
                // Bluetooth devices come and go through BlueZ's object manager at /.
                (&system, "/", Source::Bluetooth),
            ];
            let mut streams = Vec::new();
            for (conn, path, source) in watch {
                let rule = MatchRule::builder().msg_type(zbus::message::Type::Signal);
                let rule = if path == "/" {
                    rule.path("/").interface("org.freedesktop.DBus.ObjectManager")
                } else {
                    rule.path_namespace(path)
                };
                let Ok(rule) = rule.build() else { continue };
                match MessageStream::for_match_rule(rule, conn, std::num::NonZero::new(64)).await {
                    Ok(s) => streams.push(s.map(move |_| source).boxed()),
                    Err(err) => tracing::warn!("cannot watch {path}: {err}"),
                }
            }
            // MPRIS players have no fixed name: their path is fixed.
            let rule = MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .path("/org/mpris/MediaPlayer2")
                .build()
                .expect("valid path");
            if let Ok(s) = MessageStream::for_match_rule(rule, &session, std::num::NonZero::new(64)).await {
                streams.push(s.map(|_| Source::Media).boxed());
            }
            // A player quitting says nothing on its path: the bus tells.
            let gone = MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .sender("org.freedesktop.DBus")
                .interface("org.freedesktop.DBus")
                .member("NameOwnerChanged")
                .arg0ns("org.mpris.MediaPlayer2")
                .build();
            if let Ok(gone) = gone {
                if let Ok(s) = MessageStream::for_match_rule(gone, &session, std::num::NonZero::new(64)).await {
                    streams.push(s.map(|_| Source::Media).boxed());
                }
            }
            let mut all = futures::stream::select_all(streams);
            while let Some(source) = all.next().await {
                _ = out.send(source).await;
            }
            futures::future::pending().await
        })
    })
}

// ---------------------------------------------------------------- DNS

/// The name servers a connection can use instead of what the network hands
/// out. Set on the connection in NetworkManager, which lets the user change
/// their own connections without a password (systemd-resolved would ask
/// every time). Idea from cosmic-control-center-applet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dns {
    Automatic,
    Cloudflare,
    Google,
    Quad9,
    AdGuard,
}

impl Dns {
    pub const ALL: [Dns; 5] = [Dns::Automatic, Dns::Cloudflare, Dns::Google, Dns::Quad9, Dns::AdGuard];

    pub fn servers(self) -> &'static [[u8; 4]] {
        match self {
            Dns::Automatic => &[],
            Dns::Cloudflare => &[[1, 1, 1, 1], [1, 0, 0, 1]],
            Dns::Google => &[[8, 8, 8, 8], [8, 8, 4, 4]],
            Dns::Quad9 => &[[9, 9, 9, 9], [149, 112, 112, 112]],
            Dns::AdGuard => &[[94, 140, 14, 14], [94, 140, 15, 15]],
        }
    }

    /// The same servers over IPv6, so a choice holds on both.
    pub fn servers6(self) -> &'static [[u16; 8]] {
        match self {
            Dns::Automatic => &[],
            Dns::Cloudflare => &[[0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111], [0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1001]],
            Dns::Google => &[[0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888], [0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8844]],
            Dns::Quad9 => &[[0x2620, 0xfe, 0, 0, 0, 0, 0, 0xfe], [0x2620, 0xfe, 0, 0, 0, 0, 0, 0x9]],
            Dns::AdGuard => &[[0x2a10, 0x50c0, 0, 0, 0, 0, 0xad1, 0xff], [0x2a10, 0x50c0, 0, 0, 0, 0, 0xad2, 0xff]],
        }
    }

    /// The servers' names, for showing.
    pub fn name(self) -> Option<&'static str> {
        match self {
            Dns::Automatic => None,
            Dns::Cloudflare => Some("Cloudflare"),
            Dns::Google => Some("Google"),
            Dns::Quad9 => Some("Quad9"),
            Dns::AdGuard => Some("AdGuard"),
        }
    }

    /// Which one these servers are; None: someone else's choice.
    fn of(servers: &[[u8; 4]], automatic: bool) -> Option<Dns> {
        if automatic {
            return Some(Dns::Automatic);
        }
        Dns::ALL.into_iter().find(|d| !d.servers().is_empty() && d.servers() == servers)
    }
}

/// The connection in use, its settings' path and its device.
async fn primary() -> zbus::Result<(NmConnectionProxy<'static>, Option<OwnedObjectPath>)> {
    let conn = crate::bus::system().await?;
    let nm: NmProxy = proxy(&conn, None).await?;
    let active_path = nm.primary_connection().await?;
    if active_path.as_str() == "/" {
        return Err(zbus::Error::Failure("no connection".into()));
    }
    let active: NmActiveProxy = proxy(&conn, Some(active_path)).await?;
    let settings_path = active.connection().await?;
    let device = active.devices().await.unwrap_or_default().into_iter().next();
    Ok((proxy(&conn, Some(settings_path)).await?, device))
}

fn ignores_auto_dns(settings: &Settings, family: &str) -> bool {
    settings.get(family).and_then(|s| s.get("ignore-auto-dns")).and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
}

/// Whether the connection has IPv6 on at all.
fn uses_ipv6(settings: &Settings) -> bool {
    !matches!(text(settings, "ipv6", "method").as_deref(), Some("ignore" | "disabled"))
}

/// The connection in use's name servers: one of ours, or None (its own,
/// or none to read).
pub async fn dns() -> Option<Dns> {
    let (connection, _) = primary().await.ok()?;
    let settings = connection.get_settings().await.ok()?;
    // NetworkManager keeps IPv4 addresses as their bytes in order, read as
    // a native integer.
    let servers: Vec<[u8; 4]> = settings
        .get("ipv4")?
        .get("dns")
        .and_then(|v| Vec::<u32>::try_from(v.try_clone().ok()?).ok())
        .unwrap_or_default()
        .into_iter()
        .map(u32::to_ne_bytes)
        .collect();
    let choice = Dns::of(&servers, !ignores_auto_dns(&settings, "ipv4") && servers.is_empty())?;
    // Ours only if IPv6 goes the same way (where the connection has it).
    (!uses_ipv6(&settings) || ignores_auto_dns(&settings, "ipv6") == (choice != Dns::Automatic)).then_some(choice)
}

pub async fn set_dns(choice: Dns) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    let (connection, device) = primary().await?;
    let mut settings = connection.get_settings().await?;
    let ipv6 = uses_ipv6(&settings);
    // Ours instead of the network's, not added to them; over IPv6 too, or
    // lookups would still go to the network's servers that way.
    let mut put = |family: &str, servers: Variant<'static>| -> zbus::Result<()> {
        let section = settings.entry(family.into()).or_default();
        // Read back, NetworkManager refuses these; it keeps them its side.
        section.remove("addresses");
        section.remove("routes");
        section.insert("dns".into(), OwnedVariant::try_from(servers).map_err(|e| zbus::Error::Failure(e.to_string()))?);
        section.insert("ignore-auto-dns".into(), OwnedVariant::from(choice != Dns::Automatic));
        Ok(())
    };
    put("ipv4", Variant::from(choice.servers().iter().map(|s| u32::from_ne_bytes(*s)).collect::<Vec<u32>>()))?;
    if ipv6 {
        let servers: Vec<Vec<u8>> =
            choice.servers6().iter().map(|groups| groups.iter().flat_map(|g| g.to_be_bytes()).collect()).collect();
        put("ipv6", Variant::from(servers))?;
    }
    connection.update(settings).await?;
    // Saved; the running connection takes it in place, without dropping.
    // Where it can't (a VPN), it's brought up again.
    let Some(device) = device else { return Ok(()) };
    let reapplied = conn
        .call_method(
            Some("org.freedesktop.NetworkManager"),
            &device,
            Some("org.freedesktop.NetworkManager.Device"),
            "Reapply",
            &(HashMap::<&str, HashMap<&str, Variant<'_>>>::new(), 0u64, 0u32),
        )
        .await;
    if reapplied.is_err() {
        let nm: NmProxy = proxy(&conn, None).await?;
        nm.activate_connection(&connection.inner().path().as_ref(), &device.as_ref(), &root()).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------- user

/// Who's logged in, as AccountsService knows them: their name and picture.
#[derive(Debug, Clone)]
pub struct User {
    pub name: String,
    pub picture: Option<cosmic::iced::widget::image::Handle>,
}

const AVATAR_SIZE: u32 = 144;

/// Decodes, orientates, center-crops, resizes, and applies an antialiased
/// circular mask in straight RGBA so software rendering never breaks
/// premultiplied-alpha edges.
fn circular_avatar_rgba(bytes: &[u8], size: u32) -> Option<Vec<u8>> {
    use image::ImageDecoder;

    let mut decoder = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(orientation);
    if img.width() == 0 || img.height() == 0 {
        return None;
    }

    let side = img.width().min(img.height());
    let x = (img.width() - side) / 2;
    let y = (img.height() - side) / 2;
    let cropped = img.crop_imm(x, y, side, side);
    let mut rgba = image::imageops::resize(&cropped.to_rgba8(), size, size, image::imageops::FilterType::Lanczos3);

    let center = size as f32 / 2.0;
    let radius = center - 1.0;
    for (px, py, pixel) in rgba.enumerate_pixels_mut() {
        let dist = (px as f32 + 0.5 - center).hypot(py as f32 + 0.5 - center);
        let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
        let alpha = (f32::from(pixel[3]) * cov).round() as u8;
        if alpha == 0 {
            *pixel = image::Rgba([0, 0, 0, 0]);
        } else {
            pixel[3] = alpha;
        }
    }

    Some(rgba.into_raw())
}

fn circular_avatar(bytes: &[u8]) -> Option<cosmic::iced::widget::image::Handle> {
    let pixels = circular_avatar_rgba(bytes, AVATAR_SIZE)?;
    Some(cosmic::iced::widget::image::Handle::from_rgba(AVATAR_SIZE, AVATAR_SIZE, pixels))
}

pub async fn user() -> Option<User> {
    let conn = crate::bus::system().await.ok()?;
    let login = std::env::var("USER").ok()?;
    let accounts = "org.freedesktop.Accounts";
    let reply = conn
        .call_method(Some(accounts), "/org/freedesktop/Accounts", Some(accounts), "FindUserByName", &(login.as_str(),))
        .await
        .ok()?;
    let path: OwnedObjectPath = reply.body().deserialize().ok()?;
    let get = |name: &'static str| {
        let (conn, path) = (&conn, &path);
        async move {
            let reply = conn
                .call_method(Some(accounts), path, Some("org.freedesktop.DBus.Properties"), "Get", &("org.freedesktop.Accounts.User", name))
                .await
                .ok()?;
            String::try_from(reply.body().deserialize::<OwnedVariant>().ok()?).ok().filter(|s| !s.is_empty())
        }
    };
    let name = get("RealName").await.unwrap_or(login);
    // The picture, read on the host (it's under /var/lib), a few MB at most.
    let picture = match get("IconFile").await.filter(|f| f.starts_with('/')) {
        Some(file) => {
            let script = "test -f \"$1\" && head -c 4000000 -- \"$1\"";
            let read = crate::host::command("sh").args(["-c", script, "sh", &file]).kill_on_drop(true).output();
            let out = tokio::time::timeout(std::time::Duration::from_secs(5), read).await.ok().and_then(Result::ok);
            match out.filter(|o| o.status.success() && !o.stdout.is_empty()) {
                Some(o) => tokio::task::spawn_blocking(move || circular_avatar(&o.stdout)).await.ok().flatten(),
                None => None,
            }
        }
        None => None,
    };
    Some(User { name, picture })
}

// ---------------------------------------------------------------- drives

const UDISKS: &str = "org.freedesktop.UDisks2";

/// A removable drive's mounted file system.
#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    /// Its label, or the drive's model.
    pub name: String,
    /// "16 GB"
    pub size: String,
    pub mount: String,
    drive: OwnedObjectPath,
    /// Every mounted file system on the same drive (other partitions too),
    /// and the encrypted ones' locked side, to undo before it goes.
    mounted: Vec<OwnedObjectPath>,
    unlocked: Vec<OwnedObjectPath>,
}

pub async fn drives() -> zbus::Result<Vec<Drive>> {
    let conn = crate::bus::system().await?;
    let objects: Objects = zbus::fdo::ObjectManagerProxy::builder(&conn)
        .destination(UDISKS)
        .path("/org/freedesktop/UDisks2")
        .build()
        .await?
        .get_managed_objects()
        .await?
        .into_iter()
        .map(|(path, ifaces)| (path, ifaces.into_iter().map(|(i, props)| (i.to_string(), props)).collect()))
        .collect();
    let prop = |path: &OwnedObjectPath, iface: &str, key: &str| objects.get(path)?.get(iface)?.get(key)?.try_clone().ok();
    let mut found = Vec::new();
    for (path, ifaces) in &objects {
        let Some(fs) = ifaces.get("org.freedesktop.UDisks2.Filesystem") else { continue };
        // The first mount point, as NUL-ended bytes.
        let mount = fs
            .get("MountPoints")
            .and_then(|v| Vec::<Vec<u8>>::try_from(v.try_clone().ok()?).ok())
            .and_then(|points| points.into_iter().next())
            .map(|bytes| String::from_utf8_lossy(bytes.split(|b| *b == 0).next().unwrap_or_default()).into_owned());
        let Some(mount) = mount.filter(|m| !m.is_empty()) else { continue };
        let block = "org.freedesktop.UDisks2.Block";
        if prop(path, block, "HintIgnore").and_then(|v| bool::try_from(v).ok()) == Some(true) {
            continue;
        }
        let drive_of = |p: &OwnedObjectPath| prop(p, block, "Drive").and_then(|v| OwnedObjectPath::try_from(v).ok()).filter(|d| d.as_str() != "/");
        // An unlocked encrypted (LUKS) one has no drive itself: its
        // encrypted side, the partition, has.
        let backing = prop(path, block, "CryptoBackingDevice").and_then(|v| OwnedObjectPath::try_from(v).ok()).filter(|d| d.as_str() != "/");
        let Some(drive) = drive_of(path).or_else(|| backing.as_ref().and_then(drive_of)) else { continue };
        let flag = |key| prop(&drive, "org.freedesktop.UDisks2.Drive", key).and_then(|v| bool::try_from(v).ok()) == Some(true);
        // A stick or card, not the computer's own disks.
        if !(flag("Removable") || flag("Ejectable") || flag("MediaRemovable")) {
            continue;
        }
        let text = |p: &OwnedObjectPath, iface: &str, key: &str| {
            prop(p, iface, key).and_then(|v| String::try_from(v).ok()).filter(|s| !s.trim().is_empty())
        };
        let name = text(path, block, "IdLabel")
            .or_else(|| text(&drive, "org.freedesktop.UDisks2.Drive", "Model"))
            .unwrap_or_else(|| mount.rsplit('/').next().unwrap_or_default().to_string());
        let bytes = prop(path, block, "Size").and_then(|v| u64::try_from(v).ok()).unwrap_or(0);
        found.push((Drive { name, size: size(bytes), mount, drive, mounted: Vec::new(), unlocked: Vec::new() }, path.clone(), backing));
    }
    // Each drive's file systems, to unmount (and lock) all before it goes.
    let mut drives: Vec<Drive> = found
        .iter()
        .map(|(d, ..)| {
            let mut d = d.clone();
            for (_, path, backing) in found.iter().filter(|(o, ..)| o.drive == d.drive) {
                d.mounted.push(path.clone());
                d.unlocked.extend(backing.clone());
            }
            d
        })
        .collect();
    drives.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(drives)
}

/// Unmounted or locked already (in Files, since the list was read): done.
fn done(result: zbus::Result<zbus::Message>) -> zbus::Result<()> {
    match result {
        Err(zbus::Error::MethodError(name, _, _)) if ["NotMounted", "NotUnlocked"].iter().any(|e| name.as_str().ends_with(e)) => Ok(()),
        other => other.map(drop),
    }
}

/// "16 GB", "512 MB": as drives are sold, in powers of ten.
fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1_000_000_000 => format!("{:.0} GB", b as f64 / 1e9),
        b => format!("{:.0} MB", b as f64 / 1e6),
    }
}

/// Every file system on it unmounted, encrypted ones locked again, then
/// powered off (or ejected) so it can be pulled out.
pub async fn eject(drive: Drive) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    let none: HashMap<&str, Variant<'_>> = HashMap::new();
    for fs in &drive.mounted {
        done(conn.call_method(Some(UDISKS), fs, Some("org.freedesktop.UDisks2.Filesystem"), "Unmount", &(&none,)).await)?;
    }
    for encrypted in &drive.unlocked {
        done(conn.call_method(Some(UDISKS), encrypted, Some("org.freedesktop.UDisks2.Encrypted"), "Lock", &(&none,)).await)?;
    }
    let iface = Some("org.freedesktop.UDisks2.Drive");
    if conn.call_method(Some(UDISKS), &drive.drive, iface, "PowerOff", &(&none,)).await.is_err() {
        conn.call_method(Some(UDISKS), &drive.drive, iface, "Eject", &(&none,)).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------- details

/// The connection in use, as numbers: to read out or copy.
#[derive(Debug, Clone, Default)]
pub struct Details {
    pub name: String,
    /// "192.168.1.20/24"
    pub ipv4: Option<String>,
    pub ipv6: Option<String>,
    pub gateway: Option<String>,
    pub dns: Vec<String>,
}

pub async fn details() -> Option<Details> {
    let conn = crate::bus::system().await.ok()?;
    let nm: NmProxy = proxy(&conn, None).await.ok()?;
    let active_path = nm.primary_connection().await.ok()?;
    if active_path.as_str() == "/" {
        return None;
    }
    let active: NmActiveProxy = proxy(&conn, Some(active_path.clone())).await.ok()?;
    let get = |path: OwnedObjectPath, interface: &'static str, name: &'static str| {
        let conn = conn.clone();
        async move {
            let reply = conn
                .call_method(
                    Some("org.freedesktop.NetworkManager"),
                    &path,
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &(interface, name),
                )
                .await
                .ok()?;
            reply.body().deserialize::<OwnedVariant>().ok()
        }
    };
    // Lists of {address, prefix} dictionaries.
    let addresses = |value: Option<OwnedVariant>| -> Vec<(String, Option<u32>)> {
        value
            .and_then(|v| Vec::<HashMap<String, OwnedVariant>>::try_from(v).ok())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|entry| {
                let address = String::try_from(entry.get("address")?.try_clone().ok()?).ok()?;
                let prefix = entry.get("prefix").and_then(|p| u32::try_from(p).ok());
                Some((address, prefix))
            })
            .collect()
    };
    let config = |name: &'static str| {
        let get = &get;
        let active_path = active_path.clone();
        async move {
            get(active_path, "org.freedesktop.NetworkManager.Connection.Active", name)
                .await
                .and_then(|v| OwnedObjectPath::try_from(v).ok())
                .filter(|p| p.as_str() != "/")
        }
    };
    let mut details = Details { name: active.id().await.unwrap_or_default(), ..Default::default() };
    if let Some(ip4) = config("Ip4Config").await {
        let first = addresses(get(ip4.clone(), "org.freedesktop.NetworkManager.IP4Config", "AddressData").await).into_iter().next();
        details.ipv4 = first.map(|(a, p)| p.map_or(a.clone(), |p| format!("{a}/{p}")));
        details.gateway = get(ip4.clone(), "org.freedesktop.NetworkManager.IP4Config", "Gateway")
            .await
            .and_then(|v| String::try_from(v).ok())
            .filter(|g| !g.is_empty());
        details.dns =
            addresses(get(ip4, "org.freedesktop.NetworkManager.IP4Config", "NameserverData").await).into_iter().map(|(a, _)| a).collect();
    }
    if let Some(ip6) = config("Ip6Config").await {
        // The global one, not the link-local.
        details.ipv6 = addresses(get(ip6, "org.freedesktop.NetworkManager.IP6Config", "AddressData").await)
            .into_iter()
            .find(|(a, _)| !a.starts_with("fe80"))
            .map(|(a, p)| p.map_or(a.clone(), |p| format!("{a}/{p}")));
    }
    Some(details)
}

/// "WIFI:T:WPA;S:name;P:password;;", which phones join by scanning.
pub fn wifi_qr_text(ssid: &str, password: Option<&str>) -> String {
    let escape = |s: &str| s.chars().fold(String::new(), |mut out, c| {
        if matches!(c, '\\' | ';' | ',' | ':' | '"') {
            out.push('\\');
        }
        out.push(c);
        out
    });
    match password {
        Some(p) => format!("WIFI:T:WPA;S:{};P:{};;", escape(ssid), escape(p)),
        None => format!("WIFI:T:nopass;S:{};;", escape(ssid)),
    }
}

// ---------------------------------------------------------------- charge limit

/// The laptop's battery, if UPower can stop its charging short of full to
/// spare it: its path, whether that's on, and where it stops.
pub async fn charge_limit() -> Option<(OwnedObjectPath, bool, u8)> {
    let conn = crate::bus::system().await.ok()?;
    for path in proxy::<UPowerProxy>(&conn, None).await.ok()?.enumerate_devices().await.ok()? {
        let Ok(device) = proxy::<UPowerDeviceProxy>(&conn, Some(path.clone())).await else { continue };
        // 2: a battery; one that powers the computer.
        if device.kind().await.ok() != Some(2) || device.power_supply().await.ok() != Some(true) {
            continue;
        }
        // Newer UPower: a bit field of what can be set; older: a flag.
        let supported = match device.charge_threshold_settings_supported().await {
            Ok(bits) => bits != 0,
            Err(_) => device.charge_threshold_supported().await.unwrap_or(false),
        };
        if supported {
            // ponytail: 80 when UPower doesn't say, its usual end.
            let end = device.charge_end_threshold().await.ok().filter(|e| (1..=100).contains(e)).unwrap_or(80) as u8;
            return Some((path, device.charge_threshold_enabled().await.unwrap_or(false), end));
        }
    }
    None
}

/// Tells once when a plugged in battery reaches `limit`; again only after
/// it drops 5% below it or is unplugged.
#[derive(Debug, Default)]
pub struct ChargeAlert {
    /// None until the first reading: one already charged then isn't news.
    told: Option<bool>,
}

impl ChargeAlert {
    /// Whether to tell now.
    pub fn check(&mut self, percent: f64, plugged: bool, limit: u8) -> bool {
        let limit = limit as f64;
        let reached = plugged && percent.round() >= limit;
        let first = self.told.is_none();
        let told = self.told.get_or_insert(reached);
        if !plugged || percent <= limit - 5.0 {
            *told = false;
        } else if reached && !*told && !first {
            *told = true;
            return true;
        }
        false
    }
}

pub async fn set_charge_limit(battery: OwnedObjectPath, on: bool) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    proxy::<UPowerDeviceProxy>(&conn, Some(battery)).await?.enable_charge_threshold(on).await
}

// ---------------------------------------------------------------- keyboard backlight

/// The keyboard's backlight: its name under /sys/class/leds, and its
/// level and most, read through the host's files.
pub async fn keyboard_light() -> Option<(String, u32, u32)> {
    let script = "for d in /sys/class/leds/*kbd_backlight*; do [ -r \"$d/max_brightness\" ] && \
                  echo \"${d##*/} $(cat \"$d/brightness\") $(cat \"$d/max_brightness\")\" && break; done";
    let out = crate::host::command("sh").args(["-c", script]).output().await.ok()?;
    let line = String::from_utf8_lossy(&out.stdout).lines().next()?.to_string();
    let mut parts = line.split_whitespace();
    let (name, level, max) = (parts.next()?, parts.next()?.parse().ok()?, parts.next()?.parse::<u32>().ok()?);
    (max > 0).then(|| (name.to_string(), level, max))
}

/// Set through logind, which lets the session's user do it without root.
pub async fn set_keyboard_light(name: String, level: u32) -> zbus::Result<()> {
    let conn = crate::bus::system().await?;
    conn.call_method(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1/session/auto",
        Some("org.freedesktop.login1.Session"),
        "SetBrightness",
        &("leds", name.as_str(), level),
    )
    .await
    .map(drop)
}

#[cfg(test)]
mod dns_tests {
    use super::*;

    #[test]
    fn charge_over_the_day() {
        let now = 1_000_000;
        // Newest first; an unknown-state record left out.
        let records = [(now - 100, 80.0, 1), (now - 50_000, 40.0, 2), (now - 60_000, 0.0, 0)];
        let curve = charge_curve(&records, now);
        // Nothing known for the day's first steps, 80% at the end.
        assert_eq!(curve.len(), 40 - (86_400 - 50_000) / 2160);
        assert_eq!((curve[0], *curve.last().unwrap()), (0.4, 0.8));
        assert!(charge_curve(&[], now).is_empty());
    }

    #[test]
    fn tells_once_when_charged() {
        let mut alert = ChargeAlert::default();
        // Already there when Orbit starts: not news.
        assert!(!alert.check(80.0, true, 80));
        assert!(!alert.check(81.0, true, 80));
        // Unplugged, plugged in again, charged up: told once.
        assert!(!alert.check(79.0, false, 80));
        assert!(!alert.check(79.0, true, 80));
        assert!(alert.check(79.6, true, 80));
        assert!(!alert.check(80.0, true, 80));
        // Dipping a little doesn't re-arm; 5% below does.
        assert!(!alert.check(77.0, true, 80));
        assert!(!alert.check(80.0, true, 80));
        assert!(!alert.check(75.0, true, 80));
        assert!(alert.check(80.0, true, 80));
        // No limit: told at full.
        let mut alert = ChargeAlert::default();
        assert!(!alert.check(90.0, true, 100));
        assert!(!alert.check(99.0, true, 100));
        assert!(alert.check(100.0, true, 100));
    }

    #[test]
    fn names_servers() {
        assert_eq!(Dns::of(&[[9, 9, 9, 9], [149, 112, 112, 112]], false), Some(Dns::Quad9));
        assert_eq!(Dns::of(&[], true), Some(Dns::Automatic));
        assert_eq!(Dns::of(&[[10, 0, 0, 1]], false), None);
        assert_eq!(wifi_qr_text("Home;Net", Some("pa:ss")), "WIFI:T:WPA;S:Home\\;Net;P:pa\\:ss;;");
        assert_eq!(wifi_qr_text("Cafe", None), "WIFI:T:nopass;S:Cafe;;");
        assert_eq!((size(16_008_609_792), size(512_000_000)), ("16 GB".to_string(), "512 MB".to_string()));
        // Every provider has both families, two servers each.
        for d in Dns::ALL.into_iter().filter(|d| *d != Dns::Automatic) {
            assert_eq!((d.servers().len(), d.servers6().len()), (2, 2));
        }
    }

    #[test]
    fn circular_avatar_masks_cleanly() {
        let img = image::RgbaImage::from_pixel(80, 40, image::Rgba([220, 210, 200, 255]));
        let mut png_bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png).unwrap();

        let pixels = circular_avatar_rgba(&png_bytes, 144).expect("valid png should decode");
        assert_eq!(pixels.len(), 144 * 144 * 4);

        let pixel_at = |x: usize, y: usize| -> [u8; 4] {
            let idx = (y * 144 + x) * 4;
            [pixels[idx], pixels[idx + 1], pixels[idx + 2], pixels[idx + 3]]
        };

        assert_eq!(pixel_at(0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel_at(143, 0), [0, 0, 0, 0]);
        assert_eq!(pixel_at(0, 143), [0, 0, 0, 0]);
        assert_eq!(pixel_at(143, 143), [0, 0, 0, 0]);
        assert_eq!(pixel_at(72, 72), [220, 210, 200, 255]);

        let has_antialiased_edge = pixels.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255);
        assert!(has_antialiased_edge, "expected antialiased boundary pixels");

        assert!(circular_avatar_rgba(b"not an image", 144).is_none());
    }
}
