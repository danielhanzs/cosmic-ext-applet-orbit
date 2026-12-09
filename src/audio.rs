// SPDX-License-Identifier: GPL-3.0-only

//! Sound through PipeWire's own tools: wpctl for levels, pactl for the
//! outputs, who records, and to hear about changes.

use cosmic::iced::{Subscription, stream};
use futures::SinkExt;
use tokio::io::AsyncBufReadExt;

#[derive(Debug, Clone, Default)]
pub struct Audio {
    pub volume: f32,
    pub muted: bool,
    pub mic_muted: bool,
    pub mic_volume: f32,
    pub outputs: Vec<Output>,
    /// Microphones and other inputs, not the outputs' monitors.
    pub inputs: Vec<Output>,
    /// What apps play, each with its own volume.
    pub streams: Vec<Stream>,
    /// Apps using the microphone right now.
    pub recording: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Stream {
    pub index: u32,
    pub app: String,
    pub icon: String,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Debug, Clone)]
pub struct Output {
    pub name: String,
    pub description: String,
    pub default: bool,
    /// Worn, not a room's speakers (see `headphones`). Inputs: never.
    pub headphones: bool,
}

impl Output {
    pub fn icon(&self) -> &'static str {
        if self.headphones { "audio-headphones-symbolic" } else { "audio-speakers-symbolic" }
    }
}

/// Whether a sink plays into headphones: as the device says of itself
/// (Bluetooth and USB ones do), or by the jack in use on a sound card.
fn headphones(sink: &serde_json::Value) -> bool {
    let form = sink["properties"]["device.form_factor"].as_str().unwrap_or_default();
    let port = sink["active_port"].as_str().unwrap_or_default();
    matches!(form, "headphone" | "headset" | "hands-free") || port.contains("headphone") || port.contains("headset")
}

async fn run(program: &str, args: &[&str]) -> Option<String> {
    let out = crate::host::command(program).args(args).output().await.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// "Volume: 0.45 [MUTED]" → (0.45, true)
fn parse_volume(text: &str) -> Option<(f32, bool)> {
    let level = text.split_whitespace().nth(1)?.parse().ok()?;
    Some((level, text.contains("[MUTED]")))
}

/// A device's name for people. pactl prints "(null)" for a node without a
/// description (virtual and some Pro Audio ones): then its properties'.
fn label(device: &serde_json::Value, name: &str) -> String {
    let props = &device["properties"];
    [&device["description"], &props["node.description"], &props["node.nick"], &props["device.description"]]
        .into_iter()
        .filter_map(|v| v.as_str())
        .map(str::trim)
        .find(|d| !d.is_empty() && *d != "(null)")
        .unwrap_or(name)
        .to_string()
}

pub async fn read() -> Audio {
    let (sink, source, sinks, default, outputs, sources, default_source, sink_inputs) = tokio::join!(
        run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]),
        run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SOURCE@"]),
        run("pactl", &["-f", "json", "list", "sinks"]),
        run("pactl", &["get-default-sink"]),
        run("pactl", &["-f", "json", "list", "source-outputs"]),
        run("pactl", &["-f", "json", "list", "sources"]),
        run("pactl", &["get-default-source"]),
        run("pactl", &["-f", "json", "list", "sink-inputs"]),
    );
    // Parse PipeWire/PulseAudio JSON off SingleThreadExecutor so bursts never hitch UI frames.
    tokio::task::spawn_blocking(move || {
        let (volume, muted) = sink.as_deref().and_then(parse_volume).unwrap_or((0.0, true));
        let (mic_volume, mic_muted) = source.as_deref().and_then(parse_volume).unwrap_or((0.0, true));
        let default = default.unwrap_or_default();
        let json = |text: Option<String>| -> Vec<serde_json::Value> {
            text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
        };
        let outputs_list = json(sinks)
            .iter()
            .filter_map(|sink| {
                let name = sink["name"].as_str()?.to_string();
                Some(Output {
                    default: name == default.trim(),
                    description: label(sink, &name),
                    headphones: headphones(sink),
                    name,
                })
            })
            .collect();
        let mut recording: Vec<String> = json(outputs)
            .iter()
            .filter(|o| o["properties"]["stream.monitor"].as_str() != Some("true"))
            .filter_map(|o| o["properties"]["application.name"].as_str().map(str::to_string))
            .collect();
        recording.sort();
        recording.dedup();
        let default_source = default_source.unwrap_or_default();
        let inputs = json(sources)
            .iter()
            .filter(|s| s["properties"]["device.class"].as_str() != Some("monitor"))
            .filter_map(|s| {
                let name = s["name"].as_str()?.to_string();
                Some(Output {
                    default: name == default_source.trim(),
                    description: label(s, &name),
                    headphones: false,
                    name,
                })
            })
            .collect();
        let streams = json(sink_inputs)
            .iter()
            .filter_map(|s| {
                let props = &s["properties"];
                let app = props["application.name"].as_str().or(props["media.name"].as_str())?.to_string();
                // The loudest channel, as a 0..1 level.
                let volume = s["volume"]
                    .as_object()?
                    .values()
                    .filter_map(|c| c["value_percent"].as_str()?.trim_end_matches('%').parse::<f32>().ok())
                    .fold(0.0, f32::max)
                    / 100.0;
                Some(Stream {
                    index: s["index"].as_u64()? as u32,
                    icon: props["application.icon_name"].as_str().unwrap_or("audio-x-generic").to_string(),
                    app,
                    volume,
                    muted: s["mute"].as_bool().unwrap_or(false),
                })
            })
            .collect();
        Audio { volume, muted, mic_muted, mic_volume, outputs: outputs_list, inputs, streams, recording }
    })
    .await
    .unwrap_or_default()
}

pub async fn set_stream_volume(index: u32, level: f32) {
    let percent = format!("{}%", (level * 100.0).round() as u32);
    _ = run("pactl", &["set-sink-input-volume", &index.to_string(), &percent]).await;
}

pub async fn toggle_stream_mute(index: u32) {
    _ = run("pactl", &["set-sink-input-mute", &index.to_string(), "toggle"]).await;
}

fn set_default_argv<'a>(subcmd: &'a str, name: &'a str) -> Option<[&'a str; 3]> {
    (!name.is_empty() && !name.starts_with('-')).then_some(["--", subcmd, name])
}

fn set_card_profile_argv<'a>(card: &'a str, profile: &'a str) -> Option<[&'a str; 4]> {
    (!card.is_empty() && !card.starts_with('-') && !profile.is_empty() && !profile.starts_with('-'))
        .then_some(["--", "set-card-profile", card, profile])
}

pub async fn set_input(name: String) {
    if let Some(args) = set_default_argv("set-default-source", &name) {
        _ = run("pactl", &args).await;
    }
}

pub async fn set_volume(level: f32) {
    _ = run("wpctl", &["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", &format!("{level:.2}")]).await;
}

pub async fn set_mic_volume(level: f32) {
    _ = run("wpctl", &["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SOURCE@", &format!("{level:.2}")]).await;
}

pub async fn toggle_mute(mic: bool) {
    let target = if mic { "@DEFAULT_AUDIO_SOURCE@" } else { "@DEFAULT_AUDIO_SINK@" };
    _ = run("wpctl", &["set-mute", target, "toggle"]).await;
}

pub async fn set_output(name: String) {
    if let Some(args) = set_default_argv("set-default-sink", &name) {
        _ = run("pactl", &args).await;
    }
}

/// A Bluetooth headset's sound: high quality one way (music), or the
/// phone-call kind with its microphone (calls).
#[derive(Debug, Clone, PartialEq)]
pub struct BtCard {
    /// "bluez_card.AA_BB_CC_DD_EE_FF": the device's address in it.
    pub name: String,
    /// The best profile of each kind it offers now.
    pub music: String,
    pub calls: String,
    /// The calls' kind is in use.
    pub calling: bool,
}

impl BtCard {
    /// Its BlueZ device, as "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF".
    pub fn of(&self, device: &str) -> bool {
        self.name.strip_prefix("bluez_card.") == device.rsplit("/dev_").next()
    }
}

/// PipeWire names them a2dp-sink-aac, headset-head-unit-msbc…; PulseAudio
/// a2dp_sink, headset_head_unit.
fn calls_profile(name: &str) -> bool {
    let name = name.replace('_', "-");
    name.starts_with("headset-head-unit") || name.starts_with("handsfree")
}

/// The Bluetooth cards that offer both kinds, from `LC_ALL=C pactl list cards`.
fn parse_cards(text: &str) -> Vec<BtCard> {
    struct Card<'a> {
        name: &'a str,
        active: &'a str,
        /// Each kind's best: (priority, profile).
        music: Option<(u32, &'a str)>,
        calls: Option<(u32, &'a str)>,
    }
    let mut cards: Vec<Card> = Vec::new();
    let mut profiles = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if line.starts_with("Card #") {
            cards.push(Card { name: "", active: "", music: None, calls: None });
            profiles = false;
            continue;
        }
        let Some(card) = cards.last_mut() else { continue };
        // Profiles are listed one level in, until the next heading.
        if profiles && line.starts_with("\t\t") {
            let Some((profile, rest)) = trimmed.split_once(": ") else { continue };
            if rest.ends_with("available: no)") {
                continue;
            }
            let priority = rest.rsplit_once("priority: ").and_then(|(_, p)| p.split(',').next()?.parse().ok()).unwrap_or(0);
            let kind = if profile.replace('_', "-").starts_with("a2dp-sink") {
                &mut card.music
            } else if calls_profile(profile) {
                &mut card.calls
            } else {
                continue;
            };
            if kind.is_none_or(|(p, _)| priority > p) {
                *kind = Some((priority, profile));
            }
            continue;
        }
        profiles = trimmed == "Profiles:";
        if let Some(name) = trimmed.strip_prefix("Name: ") {
            card.name = name;
        } else if let Some(active) = trimmed.strip_prefix("Active Profile: ") {
            card.active = active;
        }
    }
    cards
        .into_iter()
        .filter(|c| c.name.starts_with("bluez_card."))
        .filter_map(|c| {
            Some(BtCard { name: c.name.into(), music: c.music?.1.into(), calls: c.calls?.1.into(), calling: calls_profile(c.active) })
        })
        .collect()
}

/// The connected headsets that can switch between music and calls.
pub async fn bt_cards() -> Vec<BtCard> {
    crate::host::output("env", &["LC_ALL=C", "pactl", "list", "cards"], 3).await.map(|t| parse_cards(&t)).unwrap_or_default()
}

pub async fn set_card_profile(card: String, profile: String) {
    if let Some(args) = set_card_profile_argv(&card, &profile) {
        _ = crate::host::output("pactl", &args, 5).await;
    }
}

/// Fires on any change pactl reports.
pub fn changes() -> Subscription<()> {
    Subscription::run(|| {
        stream::channel(4, async |mut out| {
            loop {
                // In English whatever the language: its own reads' clients are
                // told apart by the word "client", and a translated one (Hungarian
                // "kliens") would have every read set off the next.
                let mut command = crate::host::command("env");
                command.args(["LC_ALL=C", "pactl", "subscribe"]).stdout(std::process::Stdio::piped()).kill_on_drop(true);
                // Ended with Orbit, however it ends: killed, it never drops the
                // child, which then lived on, each one a client of the sound
                // server, until it took no more (in a sandbox, --watch-bus).
                // SAFETY: prctl is async-signal-safe, all a pre_exec may call.
                unsafe {
                    command.pre_exec(|| {
                        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                        Ok(())
                    });
                }
                let child = command.spawn();
                if let Ok(mut child) = child {
                    let mut lines = tokio::io::BufReader::new(child.stdout.take().expect("piped")).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        if !line.contains("client") {
                            _ = out.send(()).await;
                        }
                    }
                }
                // PipeWire restarted, or pactl is missing: try again later.
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::{headphones, label, set_card_profile_argv, set_default_argv};

    #[test]
    fn pactl_mutator_argv_places_separator_before_subcommand() {
        assert_eq!(
            set_default_argv("set-default-sink", "bluez_output.80:C3:BA:95:1A:EF"),
            Some(["--", "set-default-sink", "bluez_output.80:C3:BA:95:1A:EF"])
        );
        assert_eq!(
            set_default_argv("set-default-source", "alsa_input.pci"),
            Some(["--", "set-default-source", "alsa_input.pci"])
        );
        assert_eq!(set_default_argv("set-default-sink", ""), None);
        assert_eq!(set_default_argv("set-default-sink", "--bad"), None);

        assert_eq!(
            set_card_profile_argv("bluez_card.AA_BB", "a2dp-sink"),
            Some(["--", "set-card-profile", "bluez_card.AA_BB", "a2dp-sink"])
        );
        assert_eq!(set_card_profile_argv("-card", "a2dp-sink"), None);
        assert_eq!(set_card_profile_argv("bluez_card.AA_BB", "-prof"), None);
    }

    #[test]
    fn headphones_by_form_or_jack() {
        assert!(headphones(&serde_json::json!({"properties": {"device.form_factor": "headset"}})));
        assert!(headphones(&serde_json::json!({"active_port": "analog-output-headphones", "properties": {"device.form_factor": "internal"}})));
        assert!(!headphones(&serde_json::json!({"active_port": "analog-output-speaker", "properties": {"device.form_factor": "internal"}})));
        assert!(!headphones(&serde_json::json!({"name": "hdmi"})));
    }

    #[test]
    fn null_descriptions() {
        let device = serde_json::json!({"description": "(null)", "properties": {"node.nick": "HDMI 0"}});
        assert_eq!(label(&device, "alsa_output.x"), "HDMI 0");
        assert_eq!(label(&serde_json::json!({"description": "(null)"}), "alsa_output.x"), "alsa_output.x");
        assert_eq!(label(&serde_json::json!({"description": "Speakers"}), "x"), "Speakers");
    }

    #[test]
    fn bluetooth_cards() {
        let text = "Card #48
\tName: alsa_card.pci-0000_02_00.1
\tProfiles:
\t\toff: Off (sinks: 0, sources: 0, priority: 0, available: yes)
\tActive Profile: off
Card #57
\tName: bluez_card.AA_BB_CC_DD_EE_FF
\tDriver: module-bluez5-device.c
\tProperties:
\t\tapi.bluez5.address = \"AA:BB:CC:DD:EE:FF\"
\tProfiles:
\t\toff: Off (sinks: 0, sources: 0, priority: 0, available: yes)
\t\ta2dp-sink-sbc: High Fidelity Playback (A2DP Sink, codec SBC) (sinks: 1, sources: 0, priority: 18, available: yes)
\t\ta2dp-sink: High Fidelity Playback (A2DP Sink, codec AAC) (sinks: 1, sources: 0, priority: 19, available: yes)
\t\ta2dp-sink-ldac: High Fidelity Playback (A2DP Sink, codec LDAC) (sinks: 1, sources: 0, priority: 40, available: no)
\t\theadset-head-unit-cvsd: Headset Head Unit (HSP/HFP, codec CVSD) (sinks: 1, sources: 1, priority: 1, available: yes)
\t\theadset-head-unit: Headset Head Unit (HSP/HFP, codec mSBC) (sinks: 1, sources: 1, priority: 2, available: yes)
\tActive Profile: headset-head-unit
\tPorts:
\t\theadset-output: Headset (type: Headset, priority: 0, latency offset: 0 usec, availability unknown)
\t\t\tPart of profile(s): a2dp-sink-sbc, a2dp-sink, headset-head-unit-cvsd, headset-head-unit
Card #60
\tName: bluez_card.11_22_33_44_55_66
\tProfiles:
\t\ta2dp_sink: High Fidelity Playback (A2DP Sink) (sinks: 1, sources: 0, priority: 40, available: yes)
\tActive Profile: a2dp_sink
";
        let cards = super::parse_cards(text);
        // The speaker with music alone has nothing to switch.
        assert_eq!(cards.len(), 1);
        let card = &cards[0];
        assert_eq!((card.music.as_str(), card.calls.as_str(), card.calling), ("a2dp-sink", "headset-head-unit", true));
        assert!(card.of("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF"));
        assert!(!card.of("/org/bluez/hci0/dev_11_22_33_44_55_66"));
    }

    #[test]
    fn volume() {
        assert_eq!(super::parse_volume("Volume: 0.45\n"), Some((0.45, false)));
        assert_eq!(super::parse_volume("Volume: 1.00 [MUTED]\n"), Some((1.0, true)));
        assert_eq!(super::parse_volume(""), None);
    }
}

/// Apps with a camera open: directly, as /proc shows, or through PipeWire
/// (the camera portal), where PipeWire holds the device for them.
pub async fn camera() -> Vec<String> {
    let holders = if crate::host::in_flatpak() {
        host_camera_holders().await
    } else {
        tokio::task::spawn_blocking(camera_holders).await.unwrap_or_default()
    };
    let mut apps: Vec<String> = holders
        .iter()
        .filter(|name| !matches!(name.as_str(), "pipewire" | "wireplumber"))
        .cloned()
        .collect();
    if holders.len() != apps.len() {
        apps.extend(pipewire_camera_users().await);
    }
    apps.sort();
    apps.dedup();
    apps
}

/// The same, asked of the host: a sandbox sees only its own processes.
async fn host_camera_holders() -> Vec<String> {
    // One find over all fds, not a process per process; then the names.
    const SCRIPT: &str = "find /proc/[0-9]*/fd -lname '/dev/video*' 2>/dev/null | cut -d/ -f3 | sort -u | while read p; do cat /proc/$p/comm; done";
    run("sh", &["-c", SCRIPT])
        .await
        .map(|out| out.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

/// Names of this user's processes holding a /dev/video* open.
fn camera_holders() -> Vec<String> {
    // Skip walking /proc/<pid>/fd entirely when no video device exists.
    let has_video = std::fs::read_dir("/dev").is_ok_and(|entries| {
        entries
            .flatten()
            .any(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("video")))
    });
    if !has_video {
        return Vec::new();
    }
    let Ok(procs) = std::fs::read_dir("/proc") else { return Vec::new() };
    procs
        .flatten()
        .filter(|p| p.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        .filter(|p| {
            std::fs::read_dir(p.path().join("fd")).is_ok_and(|fds| {
                fds.flatten().any(|fd| {
                    std::fs::read_link(fd.path())
                        .is_ok_and(|t| t.to_string_lossy().starts_with("/dev/video"))
                })
            })
        })
        .filter_map(|p| std::fs::read_to_string(p.path().join("comm")).ok())
        .map(|name| name.trim().to_string())
        .collect()
}

/// Streams linked, and running, from a camera node.
async fn pipewire_camera_users() -> Vec<String> {
    let Some(dump) = run("pw-dump", &[]).await else { return Vec::new() };
    // pw-dump can be several megabytes: parse off the UI SingleThreadExecutor.
    tokio::task::spawn_blocking(move || {
        let objects: Vec<serde_json::Value> = serde_json::from_str(&dump).unwrap_or_default();
        let cameras: Vec<u64> = objects
            .iter()
            .filter(|o| o["info"]["props"]["media.class"] == "Video/Source")
            .filter_map(|o| o["id"].as_u64())
            .collect();
        objects
            .iter()
            .filter(|o| o["type"] == "PipeWire:Interface:Link" && o["info"]["state"] == "active")
            .filter(|o| o["info"]["output-node-id"].as_u64().is_some_and(|id| cameras.contains(&id)))
            .filter_map(|link| {
                let input = link["info"]["input-node-id"].as_u64()?;
                let node = objects.iter().find(|o| o["id"].as_u64() == Some(input))?;
                let p = &node["info"]["props"];
                p["application.name"].as_str().or(p["node.name"].as_str()).map(str::to_string)
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}
