//! Scenes that switch on by themselves: each trigger fires as its moment
//! comes, once, never for a state that already was.

use std::collections::{HashMap, HashSet};

use jiff::civil;

use crate::config::{Scene, Trigger};

/// What has fired, kept while running only.
#[derive(Default)]
pub struct Watch {
    /// The last tick's time; None before the first.
    last: Option<civil::DateTime>,
    /// The day each daily time last fired: (scene, hour, minute). Guards
    /// a clock set back (the hour that comes twice).
    fired_on: HashMap<(u32, u8, u8), civil::Date>,
    /// A camera in use at the last look.
    camera: bool,
    /// The battery read at least once.
    battery_seen: bool,
    /// Charging state at the last battery reading.
    last_charging: Option<bool>,
    /// Battery triggers fired (or below at the start), until charged back
    /// five percent above: (scene, percent).
    low: HashSet<(u32, u8)>,
    /// Wi-Fi read at least once, and the SSID last seen.
    wifi_seen: bool,
    last_ssid: Option<String>,
    /// The monitors, the connected Bluetooth devices and the processes
    /// (lowercased) at the last look; None before the first.
    seen_monitors: Option<HashSet<String>>,
    seen_bt: Option<HashSet<String>>,
    seen_apps: Option<HashSet<String>>,
}

impl Watch {
    /// Each second: the scenes whose daily time came since the last tick,
    /// and those whose battery level or charger state changed.
    /// `battery`: percent and charging.
    pub fn tick(&mut self, scenes: &[Scene], now: civil::DateTime, battery: Option<(f64, bool)>) -> Vec<u32> {
        let mut on = Vec::new();
        let last = self.last.replace(now);
        for scene in scenes {
            for trigger in &scene.triggers {
                match trigger {
                    // Crossed since the last tick: at midnight the last
                    // was yesterday's, still before today's 00:00.
                    Trigger::At { hour, minute } => {
                        let Some(last) = last else { continue };
                        let Ok(at) = civil::Time::new(*hour as i8, *minute as i8, 0, 0) else { continue };
                        let at = now.date().to_datetime(at);
                        if last < at && at <= now && self.fired_on.insert((scene.id, *hour, *minute), now.date()) != Some(now.date()) {
                            on.push(scene.id);
                        }
                    }
                    Trigger::BatteryBelow(percent) => {
                        let Some((level, charging)) = battery else { continue };
                        let key = (scene.id, *percent);
                        let below = level < *percent as f64;
                        if !self.battery_seen {
                            if below {
                                self.low.insert(key);
                            }
                        } else if level >= *percent as f64 + 5.0 {
                            self.low.remove(&key);
                        } else if below && !charging && self.low.insert(key) {
                            on.push(scene.id);
                        }
                    }
                    Trigger::PluggedIn => {
                        if let (Some(false), Some((_, true))) = (self.last_charging, battery) {
                            on.push(scene.id);
                        }
                    }
                    Trigger::Unplugged => {
                        if let (Some(true), Some((_, false))) = (self.last_charging, battery) {
                            on.push(scene.id);
                        }
                    }
                    Trigger::CameraOn
                    | Trigger::CameraOff
                    | Trigger::MeetingStarts
                    | Trigger::MeetingEnds
                    | Trigger::WifiConnected(_)
                    | Trigger::MonitorConnected(_)
                    | Trigger::MonitorDisconnected(_)
                    | Trigger::BluetoothConnected(_)
                    | Trigger::AppRunning(_) => {}
                }
            }
        }
        self.battery_seen |= battery.is_some();
        if let Some((_, charging)) = battery {
            self.last_charging = Some(charging);
        }
        dedup(on)
    }

    /// The camera looked at: the scenes it switches on as it comes on or goes off.
    pub fn camera(&mut self, scenes: &[Scene], in_use: bool) -> Vec<u32> {
        let was = std::mem::replace(&mut self.camera, in_use);
        if !was && in_use {
            with(scenes, &Trigger::CameraOn)
        } else if was && !in_use {
            with(scenes, &Trigger::CameraOff)
        } else {
            Vec::new()
        }
    }

    /// Wi-Fi state updated: fires scenes matching the newly connected SSID.
    pub fn wifi(&mut self, scenes: &[Scene], ssid: Option<&str>) -> Vec<u32> {
        let cur = ssid.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        if !self.wifi_seen {
            self.wifi_seen = true;
            self.last_ssid = cur;
            return Vec::new();
        }
        let changed = cur.is_some() && cur != self.last_ssid;
        self.last_ssid = cur.clone();
        if !changed {
            return Vec::new();
        }
        let Some(cur) = cur else { return Vec::new() };
        let mut on = Vec::new();
        for scene in scenes {
            if scene.triggers.iter().any(|t| matches!(t, Trigger::WifiConnected(target) if !target.trim().is_empty() && target.trim().eq_ignore_ascii_case(&cur))) {
                on.push(scene.id);
            }
        }
        dedup(on)
    }

    /// Connected monitors updated: fires `MonitorConnected` / `MonitorDisconnected`.
    pub fn monitors(&mut self, scenes: &[Scene], outputs: &[String]) -> Vec<u32> {
        let (added, removed) = turnover(&mut self.seen_monitors, outputs.iter().map(|s| s.trim().to_string()));
        // Without a name: any monitor.
        let among = |name: &str, list: &[String]| {
            !list.is_empty() && (name.trim().is_empty() || list.iter().any(|m| m.eq_ignore_ascii_case(name.trim())))
        };
        firing(scenes, |t| match t {
            Trigger::MonitorConnected(name) => among(name, &added),
            Trigger::MonitorDisconnected(name) => among(name, &removed),
            _ => false,
        })
    }

    /// Connected Bluetooth device names updated: fires `BluetoothConnected`
    /// for a device with the trigger's words in its name (none: any device).
    pub fn bluetooth(&mut self, scenes: &[Scene], connected: &[String]) -> Vec<u32> {
        let (added, _) = turnover(&mut self.seen_bt, connected.iter().map(|s| s.trim().to_ascii_lowercase()));
        firing(scenes, |t| matches!(t, Trigger::BluetoothConnected(name) if added.iter().any(|d| d.contains(&name.trim().to_ascii_lowercase()))))
    }

    /// Running process names updated: fires `AppRunning` when a matching process starts.
    pub fn apps(&mut self, scenes: &[Scene], running: &[String]) -> Vec<u32> {
        let (added, _) = turnover(&mut self.seen_apps, running.iter().map(|s| s.trim().to_ascii_lowercase()));
        firing(scenes, |t| {
            // The kernel keeps 15 letters of a name: a longer one is known by those.
            let cut = |name: &str| name.trim().to_ascii_lowercase().chars().take(15).collect::<String>();
            matches!(t, Trigger::AppRunning(name) if !name.trim().is_empty() && added.iter().any(|a| a.contains(&cut(name))))
        })
    }
}

/// What came and what went since the last look at a set of names. Nothing
/// at the first look: what was there already didn't just come.
fn turnover(seen: &mut Option<HashSet<String>>, now: impl Iterator<Item = String>) -> (Vec<String>, Vec<String>) {
    let now: HashSet<String> = now.filter(|name| !name.is_empty()).collect();
    let moved = match seen.as_ref() {
        Some(before) => (now.difference(before).cloned().collect(), before.difference(&now).cloned().collect()),
        None => Default::default(),
    };
    *seen = Some(now);
    moved
}

/// The scenes with a trigger that `hit`, each once.
fn firing(scenes: &[Scene], hit: impl Fn(&Trigger) -> bool) -> Vec<u32> {
    scenes.iter().filter(|s| s.triggers.iter().any(&hit)).map(|s| s.id).collect()
}

/// The names of what's running, as `ps` gives them (cut at 15 letters,
/// see `Watch::apps`). None: it couldn't be asked this time.
pub async fn running() -> Option<Vec<String>> {
    let read = crate::host::output("ps", &["-eo", "comm="], 3).await.ok()?;
    Some(read.lines().map(|line| line.trim().to_string()).collect())
}

/// The scenes `trigger` switches on.
pub fn with(scenes: &[Scene], trigger: &Trigger) -> Vec<u32> {
    scenes.iter().filter(|s| s.triggers.contains(trigger)).map(|s| s.id).collect()
}

/// Each scene once, in order, though two of its triggers came together.
fn dedup(mut ids: Vec<u32>) -> Vec<u32> {
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(*id));
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn scene(id: u32, triggers: Vec<Trigger>) -> Scene {
        Scene { id, triggers, ..Default::default() }
    }

    #[test]
    fn a_time_fires_once_a_day() {
        let scenes = [scene(1, vec![Trigger::At { hour: 22, minute: 0 }]), scene(2, vec![Trigger::At { hour: 0, minute: 0 }])];
        let mut w = Watch::default();
        // Started after it: not caught up.
        assert!(w.tick(&scenes, date(2026, 3, 1).at(22, 0, 0, 0), None).is_empty());
        assert!(w.tick(&scenes, date(2026, 3, 1).at(22, 0, 1, 0), None).is_empty());
        // Asleep past midnight: today's 00:00 was crossed meanwhile.
        assert_eq!(w.tick(&scenes, date(2026, 3, 2).at(21, 59, 59, 0), None), [2]);
        // As the second comes; not again the second after.
        assert_eq!(w.tick(&scenes, date(2026, 3, 2).at(22, 0, 0, 0), None), [1]);
        assert!(w.tick(&scenes, date(2026, 3, 2).at(22, 0, 1, 0), None).is_empty());
        // Midnight, across the day.
        assert!(w.tick(&scenes, date(2026, 3, 2).at(23, 59, 59, 0), None).is_empty());
        assert_eq!(w.tick(&scenes, date(2026, 3, 3).at(0, 0, 0, 0), None), [2]);
        // A tick missed (a busy second) still fires; the clock set back doesn't twice.
        assert_eq!(w.tick(&scenes, date(2026, 3, 3).at(22, 0, 2, 0), None), [1]);
        assert!(w.tick(&scenes, date(2026, 3, 3).at(21, 0, 0, 0), None).is_empty());
        assert!(w.tick(&scenes, date(2026, 3, 3).at(22, 0, 0, 0), None).is_empty());
    }

    #[test]
    fn monitor_bt_and_app_triggers() {
        let scenes = [
            scene(1, vec![Trigger::MonitorConnected("DP-1".into())]),
            scene(2, vec![Trigger::MonitorDisconnected(String::new())]),
            scene(3, vec![Trigger::BluetoothConnected("sony".into())]),
            scene(4, vec![Trigger::AppRunning("obs".into())]),
        ];
        let mut w = Watch::default();
        // Baseline observations never fire.
        assert!(w.monitors(&scenes, &["eDP-1".into()]).is_empty());
        assert!(w.bluetooth(&scenes, &[]).is_empty());
        assert!(w.apps(&scenes, &["bash".into()]).is_empty());

        // Plugging in DP-1 fires scene 1.
        assert_eq!(w.monitors(&scenes, &["eDP-1".into(), "DP-1".into()]), [1]);
        // Unplugging DP-1 fires scene 2.
        assert_eq!(w.monitors(&scenes, &["eDP-1".into()]), [2]);
        // Connecting Sony headphones fires scene 3.
        assert_eq!(w.bluetooth(&scenes, &["Sony WH-1000XM5".into()]), [3]);
        // Starting obs fires scene 4 once.
        assert_eq!(w.apps(&scenes, &["bash".into(), "obs".into()]), [4]);
        assert!(w.apps(&scenes, &["bash".into(), "obs".into()]).is_empty());
        // A long name is known by the 15 letters the kernel keeps of it.
        let long = [scene(5, vec![Trigger::AppRunning("gnome-calculator".into())])];
        assert_eq!(w.apps(&long, &["bash".into(), "obs".into(), "gnome-calculato".into()]), [5]);
        // Any monitor going fires scene 2 once, though two went together.
        w.monitors(&scenes, &["eDP-1".into(), "DP-1".into(), "DP-2".into()]);
        assert_eq!(w.monitors(&scenes, &["eDP-1".into()]), [2]);
        assert!(w.monitors(&scenes, &["eDP-1".into()]).is_empty());
    }

    #[test]
    fn the_camera_fires_as_it_comes_on() {
        let scenes = [
            scene(1, vec![Trigger::CameraOn]),
            scene(2, vec![Trigger::MeetingStarts]),
            scene(3, vec![Trigger::CameraOff]),
            scene(4, vec![Trigger::MeetingEnds]),
        ];
        let mut w = Watch::default();
        assert!(w.camera(&scenes, false).is_empty());
        assert_eq!(w.camera(&scenes, true), [1]);
        assert!(w.camera(&scenes, true).is_empty());
        assert_eq!(w.camera(&scenes, false), [3]);
        assert!(w.camera(&scenes, false).is_empty());
        assert_eq!(w.camera(&scenes, true), [1]);
        assert_eq!(with(&scenes, &Trigger::MeetingStarts), [2]);
        assert_eq!(with(&scenes, &Trigger::MeetingEnds), [4]);
    }

    #[test]
    fn charger_and_wifi_triggers() {
        let scenes = [
            scene(1, vec![Trigger::PluggedIn]),
            scene(2, vec![Trigger::Unplugged]),
            scene(3, vec![Trigger::WifiConnected("Office-5G".into())]),
            scene(4, vec![Trigger::WifiConnected(String::new())]),
        ];
        let mut w = Watch::default();
        let noon = date(2026, 3, 1).at(12, 0, 0, 0);
        // First battery reading does not fire.
        assert!(w.tick(&scenes, noon, Some((50.0, true))).is_empty());
        // Still charging -> nothing.
        assert!(w.tick(&scenes, noon, Some((51.0, true))).is_empty());
        // Unplugged -> fires scene 2.
        assert_eq!(w.tick(&scenes, noon, Some((51.0, false))), [2]);
        // Plugged back in -> fires scene 1.
        assert_eq!(w.tick(&scenes, noon, Some((51.0, true))), [1]);

        // First Wi-Fi reading does not fire.
        assert!(w.wifi(&scenes, Some("Office-5G")).is_empty());
        // Same SSID again -> nothing.
        assert!(w.wifi(&scenes, Some("Office-5G")).is_empty());
        // Disconnect then reconnect (case-insensitive) -> fires scene 3, not empty target scene 4.
        assert!(w.wifi(&scenes, None).is_empty());
        assert_eq!(w.wifi(&scenes, Some("office-5g")), [3]);
    }

    #[test]
    fn the_battery_fires_once_until_charged_back() {
        let scenes = [scene(1, vec![Trigger::BatteryBelow(20)])];
        let mut w = Watch::default();
        let mut at = |level: f64, charging: bool| w.tick(&scenes, date(2026, 3, 1).at(12, 0, 0, 0), Some((level, charging)));
        assert!(at(30.0, false).is_empty());
        assert_eq!(at(19.0, false), [1]);
        assert!(at(18.0, false).is_empty());
        // Charged a little, not enough to arm again.
        assert!(at(23.0, true).is_empty());
        assert!(at(19.0, false).is_empty());
        assert!(at(25.0, true).is_empty());
        // Below while charging: not yet; unplugged there, it does.
        assert!(at(19.0, true).is_empty());
        assert_eq!(at(19.0, false), [1]);
    }

    #[test]
    fn already_low_at_the_start_does_not_fire() {
        let scenes = [scene(1, vec![Trigger::BatteryBelow(20)])];
        let mut w = Watch::default();
        let noon = date(2026, 3, 1).at(12, 0, 0, 0);
        assert!(w.tick(&scenes, noon, None).is_empty());
        assert!(w.tick(&scenes, noon, Some((15.0, false))).is_empty());
        assert!(w.tick(&scenes, noon, Some((14.0, false))).is_empty());
    }
}
