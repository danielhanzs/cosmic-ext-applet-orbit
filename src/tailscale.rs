// SPDX-License-Identifier: GPL-3.0-only

//! Tailscale VPN status and peers, through the host's `tailscale` CLI:
//! connecting and disconnecting, copying node IPs, picking an exit node,
//! and opening an SSH session in COSMIC's terminal.

use serde_json::Value;

/// A machine of the tailnet, this one among them.
#[derive(Debug, Clone, PartialEq)]
pub struct Peer {
    /// Short hostname (first MagicDNS label, or HostName).
    pub name: String,
    /// Full MagicDNS name without the trailing dot, if any.
    pub dns_name: String,
    /// Primary Tailscale IP (IPv4 preferred).
    pub ip: String,
    /// Operating system reported by Tailscale (e.g. "linux", "android").
    pub os: String,
    pub online: bool,
    /// True for this local machine (`Self` in `tailscale status --json`).
    pub is_self: bool,
    /// Currently selected as the active exit node.
    pub exit_node: bool,
    /// Advertises exit node capability.
    pub exit_node_option: bool,
}

/// What `tailscale status` tells: connected or not, and who's there.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub connected: bool,
    /// Login URL when `BackendState == "NeedsLogin"`.
    pub auth_url: Option<String>,
    pub peers: Vec<Peer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetfilterMode {
    Off,
    NoDivert,
    On,
}

impl NetfilterMode {
    pub fn as_flag(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::NoDivert => "nodivert",
            Self::On => "on",
        }
    }

    fn from_u64(v: u64) -> Self {
        match v {
            0 => Self::Off,
            1 => Self::NoDivert,
            _ => Self::On,
        }
    }
}

/// Tailscale daemon preferences read from `tailscale debug prefs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prefs {
    pub hostname: String,
    pub run_ssh: bool,
    pub shields_up: bool,
    pub accept_dns: bool,
    pub accept_routes: bool,
    pub allow_lan_access: bool,
    pub stateful_filtering: bool,
    pub netfilter_mode: NetfilterMode,
    pub advertise_connector: bool,
    pub report_posture: bool,
    pub webclient: bool,
    pub update_check: bool,
    pub auto_update: bool,
}

/// Made-up status for previews: screenshots go public, and real node names
/// and tailnets stay private.
pub fn preview() -> Status {
    let peer = |name: &str, ip: &str, os: &str, online, is_self, exit_node_option| Peer {
        name: name.into(),
        dns_name: format!("{name}.example.ts.net"),
        ip: ip.into(),
        os: os.into(),
        online,
        is_self,
        exit_node: false,
        exit_node_option,
    };
    Status {
        connected: true,
        auth_url: None,
        peers: vec![
            peer("workstation", "100.64.0.10", "linux", true, true, false),
            peer("homelab", "100.64.0.1", "linux", true, false, true),
            peer("nas", "100.64.0.2", "linux", true, false, false),
            peer("phone", "100.64.0.15", "android", false, false, false),
        ],
    }
}

/// Current Tailscale status; None when `tailscale` is missing or its daemon
/// is unreachable.
pub async fn status() -> Option<Status> {
    let out = crate::host::output("tailscale", &["status", "--json"], 10).await.ok()?;
    parse_status(&out)
}

/// Connects (`up`) or disconnects (`down`) Tailscale.
pub async fn set_connected(up: bool) -> Result<(), String> {
    let arg = if up { "up" } else { "down" };
    run(&[arg]).await
}

/// Uses `ip` as the exit node, or clears the exit node when `None`.
pub async fn set_exit_node(ip: Option<String>) -> Result<(), String> {
    let value = match ip {
        Some(raw) if !raw.is_empty() => {
            let parsed: std::net::IpAddr = raw.trim().parse().map_err(|_| format!("invalid exit node IP: {raw}"))?;
            parsed.to_string()
        }
        _ => String::new(),
    };
    set_flag(format!("--exit-node={value}")).await
}

/// Current Tailscale preferences; None when unavailable.
pub async fn prefs() -> Option<Prefs> {
    let out = crate::host::output("tailscale", &["debug", "prefs"], 10).await.ok()?;
    parse_prefs(&out)
}

/// Applies a single `tailscale set` flag (e.g. `--ssh=true`, `--hostname=work`).
pub async fn set_flag(flag: String) -> Result<(), String> {
    run(&["set", &flag]).await
}

/// Parses `tailscale debug prefs` JSON.
fn parse_prefs(text: &str) -> Option<Prefs> {
    let root: Value = serde_json::from_str(text).ok()?;
    let bool_at = |ptr: &str| root.pointer(ptr).and_then(Value::as_bool).unwrap_or(false);
    Some(Prefs {
        hostname: root.get("Hostname").and_then(Value::as_str).unwrap_or_default().to_string(),
        run_ssh: bool_at("/RunSSH"),
        shields_up: bool_at("/ShieldsUp"),
        accept_dns: bool_at("/CorpDNS"),
        accept_routes: bool_at("/RouteAll"),
        allow_lan_access: bool_at("/ExitNodeAllowLANAccess"),
        stateful_filtering: !bool_at("/NoStatefulFiltering"),
        netfilter_mode: NetfilterMode::from_u64(
            root.get("NetfilterMode").and_then(Value::as_u64).unwrap_or(2),
        ),
        advertise_connector: bool_at("/AppConnector/Advertise"),
        report_posture: bool_at("/PostureChecking"),
        webclient: bool_at("/RunWebClient"),
        update_check: bool_at("/AutoUpdate/Check"),
        auto_update: bool_at("/AutoUpdate/Apply"),
    })
}

async fn run(args: &[&str]) -> Result<(), String> {
    crate::host::output("tailscale", args, 20).await.map(|_| ()).map_err(|err| format_error(&err))
}

fn format_error(err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if lower.contains("operator") || lower.contains("access denied") || lower.contains("permission denied") {
        format!("{} sudo tailscale set --operator=$USER", crate::i18n::T.tailscale_operator)
    } else {
        err.lines().next().unwrap_or(err).trim().to_string()
    }
}

/// Opens an SSH session to a peer in COSMIC's terminal.
/// Keeps the terminal open on non-zero exit so errors stay readable.
pub fn ssh(target: &str) {
    if crate::dev::safe_word(target) {
        crate::host::spawn(
            "cosmic-term",
            &[
                "-e",
                "sh",
                "-c",
                "ssh -- \"$1\"; code=$?; if [ $code -ne 0 ]; then printf '\\n[exit %d] Press Enter to close...' \"$code\"; read -r _; fi",
                "--",
                target,
            ],
        );
    }
}

/// Parses `tailscale status --json`.
fn parse_status(text: &str) -> Option<Status> {
    let root: Value = serde_json::from_str(text).ok()?;
    let connected = root.get("BackendState")?.as_str()? == "Running";
    let auth_url = root
        .get("AuthURL")
        .and_then(Value::as_str)
        .filter(|u| !u.is_empty())
        .and_then(|u| url::Url::parse(u).ok())
        .filter(|u| u.scheme() == "https")
        .map(|u| u.to_string());

    // This machine (online while connected), then the others.
    let mut peers: Vec<Peer> = root.get("Self").and_then(|node| peer(node, Some(connected))).into_iter().collect();
    if peers.first().is_some_and(|me| me.ip.is_empty()) {
        peers[0].ip = root.get("TailscaleIPs").and_then(pick_ip).unwrap_or_default();
    }
    if let Some(map) = root.get("Peer").and_then(Value::as_object) {
        peers.extend(map.values().filter_map(|node| peer(node, None)));
    }
    // This machine first, then active exit node, then online peers, then alphabetically.
    peers.sort_by(|a, b| {
        b.is_self
            .cmp(&a.is_self)
            .then_with(|| b.exit_node.cmp(&a.exit_node))
            .then_with(|| b.online.cmp(&a.online))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Some(Status { connected, auth_url, peers })
}

/// One node of the status; `me`: this machine, and whether it's online.
/// None for a node without a name.
fn peer(node: &Value, me: Option<bool>) -> Option<Peer> {
    let text = |key: &str| node.get(key).and_then(Value::as_str).unwrap_or_default();
    let flag = |key: &str| me.is_none() && node.get(key).and_then(Value::as_bool).unwrap_or(false);
    let dns_name = text("DNSName").trim_end_matches('.').to_string();
    let name = short_name(&dns_name, text("HostName"));
    (!name.is_empty()).then(|| Peer {
        name,
        dns_name,
        ip: node.get("TailscaleIPs").and_then(pick_ip).unwrap_or_default(),
        os: text("OS").to_string(),
        online: me.unwrap_or_else(|| flag("Online")),
        is_self: me.is_some(),
        exit_node: flag("ExitNode"),
        exit_node_option: flag("ExitNodeOption"),
    })
}

fn short_name(dns_name: &str, host_name: &str) -> String {
    let from_dns = dns_name.split('.').next().unwrap_or_default().trim();
    if !from_dns.is_empty() {
        from_dns.to_string()
    } else {
        host_name.trim().to_string()
    }
}

/// Prefers an IPv4 address (100.x.y.z) over IPv6.
fn pick_ip(value: &Value) -> Option<String> {
    let arr = value.as_array()?;
    arr.iter()
        .filter_map(Value::as_str)
        .find(|ip| !ip.contains(':'))
        .or_else(|| arr.iter().filter_map(Value::as_str).next())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_running_status_and_sorts_peers() {
        let json = r#"{
            "BackendState": "Running",
            "AuthURL": "",
            "TailscaleIPs": ["fd7a::1", "100.96.1.1"],
            "CurrentTailnet": { "Name": "alice@example.com" },
            "Self": {
                "HostName": "work",
                "DNSName": "work.tail123.ts.net.",
                "TailscaleIPs": ["100.96.1.1", "fd7a::1"]
            },
            "Peer": {
                "k1": {
                    "HostName": "zeta",
                    "DNSName": "zeta.tail123.ts.net.",
                    "OS": "linux",
                    "TailscaleIPs": ["fd7a::2", "100.96.1.2"],
                    "Online": true,
                    "ExitNode": false,
                    "ExitNodeOption": false
                },
                "k2": {
                    "HostName": "alpha",
                    "DNSName": "",
                    "OS": "android",
                    "TailscaleIPs": ["100.96.1.3"],
                    "Online": false,
                    "ExitNode": false,
                    "ExitNodeOption": false
                },
                "k3": {
                    "HostName": "exit-box",
                    "DNSName": "exit-box.tail123.ts.net.",
                    "OS": "linux",
                    "TailscaleIPs": ["100.96.1.4"],
                    "Online": true,
                    "ExitNode": true,
                    "ExitNodeOption": true
                }
            }
        }"#;
        let status = parse_status(json).expect("valid status");
        assert!(status.connected);
        assert_eq!(status.peers.len(), 4);
        assert_eq!(status.peers[0].name, "work");
        assert_eq!(status.peers[0].ip, "100.96.1.1");
        assert!(status.peers[0].is_self && status.peers[0].online);
        assert_eq!(status.peers[1].name, "exit-box");
        assert!(status.peers[1].exit_node);
        assert_eq!(status.peers[2].name, "zeta");
        assert_eq!(status.peers[2].ip, "100.96.1.2");
        assert_eq!(status.peers[3].name, "alpha");
        assert!(!status.peers[3].online);
    }

    #[test]
    fn parses_stopped_and_needs_login() {
        let json = r#"{
            "BackendState": "NeedsLogin",
            "AuthURL": "https://login.tailscale.com/a/1234",
            "Self": { "HostName": "laptop", "DNSName": "", "TailscaleIPs": [] },
            "Peer": null
        }"#;
        let status = parse_status(json).expect("valid status");
        assert!(!status.connected);
        assert_eq!(status.auth_url.as_deref(), Some("https://login.tailscale.com/a/1234"));
        assert_eq!(status.peers.len(), 1);
        assert!(status.peers[0].is_self);
        assert!(!status.peers[0].online);
    }

    #[test]
    fn detects_operator_permission_error() {
        // Told in the user's language, the command to run after it.
        assert!(format_error("Access denied: up access denied; run sudo tailscale set --operator=$USER").ends_with(" sudo tailscale set --operator=$USER"));
        assert_eq!(format_error("some other error\nsecond line"), "some other error");
    }

    #[test]
    fn rejects_invalid_json() {
        assert!(parse_status("not json").is_none());
        assert!(parse_status("{}").is_none());
        assert!(parse_prefs("not json").is_none());
        // Non-HTTPS AuthURL schemes are rejected.
        let bad_url = r#"{"BackendState":"NeedsLogin","AuthURL":"file:///etc/passwd","Self":{"HostName":"x","DNSName":"","TailscaleIPs":[]}}"#;
        assert_eq!(parse_status(bad_url).unwrap().auth_url, None);
    }

    #[test]
    fn parses_debug_prefs() {
        let json = r#"{
            "Hostname": "workstation",
            "RunSSH": true,
            "ShieldsUp": false,
            "CorpDNS": true,
            "RouteAll": true,
            "ExitNodeAllowLANAccess": true,
            "NoStatefulFiltering": false,
            "NetfilterMode": 1,
            "AppConnector": { "Advertise": true },
            "PostureChecking": true,
            "RunWebClient": false,
            "AutoUpdate": { "Check": true, "Apply": false }
        }"#;
        let prefs = parse_prefs(json).expect("valid prefs");
        assert_eq!(prefs.hostname, "workstation");
        assert!(prefs.run_ssh);
        assert!(!prefs.shields_up);
        assert!(prefs.accept_dns);
        assert!(prefs.accept_routes);
        assert!(prefs.allow_lan_access);
        assert!(prefs.stateful_filtering);
        assert_eq!(prefs.netfilter_mode, NetfilterMode::NoDivert);
        assert!(prefs.advertise_connector);
        assert!(prefs.report_posture);
        assert!(!prefs.webclient);
        assert!(prefs.update_check);
        assert!(!prefs.auto_update);
    }
}
