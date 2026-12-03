// SPDX-License-Identifier: GPL-3.0-only

//! External monitors' brightness over DDC/CI, through the host's `ddcutil`
//! (it needs the i2c devices: the `i2c` group, or ddcutil's udev rule).
//! Monitors without a backlight COSMIC can set, on a desktop, mostly.


#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    /// Its i2c bus. Asked for by it, ddcutil goes straight there; by its
    /// display number it looks through every bus first, each time, and the
    /// whole screen (the pointer too) stutters for the seconds that takes.
    pub bus: u8,
    pub name: String,
    pub level: u16,
    pub max: u16,
}

async fn ddcutil(args: &[&str]) -> Option<String> {
    // Asking a monitor over i2c takes a while; one that hangs, longer.
    crate::host::output("ddcutil", args, 10).await.ok()
}

/// The monitors that answer, with their brightness; none without ddcutil.
pub async fn monitors() -> Vec<Monitor> {
    let Some(found) = ddcutil(&["detect", "--terse"]).await else { return Vec::new() };
    let mut monitors = Vec::new();
    for (bus, name) in parse_detect(&found) {
        let number = bus.to_string();
        let Some(level) = ddcutil(&["getvcp", "10", "--bus", &number, "--terse"]).await else { continue };
        if let Some((level, max)) = parse_level(&level) {
            monitors.push(Monitor { bus, name, level, max });
        }
    }
    monitors
}

pub async fn set(bus: u8, level: u16) {
    let (number, level) = (bus.to_string(), level.to_string());
    if ddcutil(&["setvcp", "10", &level, "--bus", &number, "--noverify"]).await.is_none() {
        tracing::warn!("ddcutil could not set the brightness of the monitor on bus {number}");
    }
}

/// "Display 1" blocks, each with an "I2C bus: /dev/i2c-5" line and a
/// "Monitor: MFG:Model:Serial" one: the bus, and a name.
fn parse_detect(text: &str) -> Vec<(u8, String)> {
    let mut found = Vec::new();
    let (mut display, mut bus) = (None::<u8>, None::<u8>);
    for line in text.lines() {
        let field = line.trim();
        if let Some(n) = line.strip_prefix("Display ") {
            (display, bus) = (n.trim().parse().ok(), None);
        } else if line.starts_with(|c: char| !c.is_whitespace()) {
            // "Invalid display" and the like.
            display = None;
        } else if let Some(device) = field.strip_prefix("I2C bus:") {
            bus = device.trim().strip_prefix("/dev/i2c-").and_then(|n| n.parse().ok());
        } else if let (Some(n), Some(bus), Some(monitor)) = (display, bus, field.strip_prefix("Monitor:")) {
            let model = monitor.trim().split(':').nth(1).unwrap_or("").trim();
            found.push((bus, if model.is_empty() { format!("Display {n}") } else { model.to_string() }));
        }
    }
    found
}

/// "VCP 10 C 50 100": now, most.
fn parse_level(text: &str) -> Option<(u16, u16)> {
    let fields: Vec<&str> = text.split_whitespace().collect();
    match fields.as_slice() {
        ["VCP", "10", "C", level, max, ..] => Some((level.parse().ok()?, max.parse().ok().filter(|m: &u16| *m > 0)?)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ddcutil() {
        let detect = "Display 1\n   I2C bus:  /dev/i2c-5\n   Monitor:  DEL:DELL P2416D:07C536970JDS\n\n\
                      Invalid display\n   I2C bus:  /dev/i2c-7\n   Monitor:  XXX:Broken:1\n\n\
                      Display 2\n   I2C bus:  /dev/i2c-8\n   Monitor:  GSM::123\n";
        assert_eq!(parse_detect(detect), vec![(5, "DELL P2416D".into()), (8, "Display 2".into())]);
        assert_eq!(parse_level("VCP 10 C 50 100\n"), Some((50, 100)));
        assert_eq!(parse_level("VCP 10 ERR"), None);
        assert_eq!(parse_level("VCP 10 C 5 0"), None);
    }

    #[test]
    fn handles_empty_and_malformed_ddcutil() {
        assert!(parse_detect("").is_empty());
        assert!(parse_detect("No displays found\n").is_empty());
        assert_eq!(parse_detect("Display nope\n   Monitor: A:B:C\n"), Vec::new());
        // No bus to ask it by.
        assert_eq!(parse_detect("Display 1\n   Monitor: A:B:C\n"), Vec::new());
        assert_eq!(parse_level(""), None);
        assert_eq!(parse_level("VCP 10 C x 100"), None);
    }
}
