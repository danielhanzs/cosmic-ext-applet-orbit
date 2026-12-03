// SPDX-License-Identifier: GPL-3.0-only

//! The displays, through the host's `cosmic-randr`: on or off, their scale,
//! one mirroring another.

#[derive(Debug, Clone, PartialEq)]
pub struct Display {
    /// The connector: "eDP-1", "DP-3".
    pub name: String,
    /// Its make and model, or nothing.
    pub model: String,
    pub enabled: bool,
    pub scale: f32,
    pub position: (i32, i32),
    /// The current mode: width, height, refresh in mHz.
    pub mode: Option<(u32, u32, u32)>,
    /// Turned on its side (90° or 270°): the mode's width is its height.
    pub rotated: bool,
    /// The display it shows the picture of, while it mirrors one.
    pub mirroring: Option<String>,
}

/// Picks the primary enabled display (origin `(0, 0)`, or the top-left-most enabled display).
pub fn primary(displays: &[Display]) -> Option<&Display> {
    displays
        .iter()
        .filter(|d| d.enabled)
        .min_by_key(|d| (d.position != (0, 0), d.position.0, d.position.1, d.name.as_str()))
}

impl Display {
    /// A laptop's own screen, by its connector.
    /// Its size as the desktop lays it out: the mode by the scale, turned with it.
    pub fn logical_size(&self) -> Option<(u32, u32)> {
        let (w, h, _) = self.mode?;
        let by_scale = |v: u32| (v as f32 / self.scale.max(0.5)).round() as u32;
        Some(if self.rotated { (by_scale(h), by_scale(w)) } else { (by_scale(w), by_scale(h)) })
    }

    pub fn builtin(&self) -> bool {
        ["eDP", "LVDS", "DSI"].iter().any(|p| self.name.starts_with(p))
    }
}

async fn randr(args: &[&str]) -> Option<String> {
    crate::host::output("cosmic-randr", args, 15).await.ok()
}

pub async fn list() -> Vec<Display> {
    randr(&["list", "--kdl"]).await.map(|kdl| parse(&kdl)).unwrap_or_default()
}

/// On, or (false) off. Turning on one that mirrors makes it a display of
/// its own again.
pub async fn set_enabled(name: String, on: bool) {
    randr(&[if on { "enable" } else { "disable" }, &name]).await;
}

pub async fn set_scale(display: Display, scale: f32) {
    let Some((width, height, refresh)) = display.mode else { return };
    let (width, height) = (width.to_string(), height.to_string());
    let refresh = format!("{:.3}", refresh as f32 / 1000.0);
    let scale = format!("{scale:.2}");
    randr(&["mode", &display.name, &width, &height, "--refresh", &refresh, "--scale", &scale]).await;
}

/// `name` shows what `from` shows.
pub async fn mirror(name: String, from: String) {
    randr(&["mirror", &name, &from]).await;
}

/// `cosmic-randr list --kdl`:
/// ```text
/// output "DP-3" enabled=#true {
///   description make="Dell Inc." model="DELL P2416D"
///   scale 1.00
///   modes {
///     mode 2560 1440 59951 current=#true preferred=#true
/// ```
fn parse(kdl: &str) -> Vec<Display> {
    let quoted = |text: &str, key: &str| -> Option<String> {
        let start = text.find(&format!("{key}=\""))? + key.len() + 2;
        Some(text[start..].split('"').next()?.to_string())
    };
    let mut displays: Vec<Display> = Vec::new();
    for line in kdl.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("output ") {
            let name = rest.split('"').nth(1).unwrap_or_default().to_string();
            displays.push(Display {
                name,
                model: String::new(),
                enabled: rest.contains("enabled=#true"),
                scale: 1.0,
                position: (0, 0),
                mode: None,
                rotated: false,
                mirroring: None,
            });
            continue;
        }
        let Some(display) = displays.last_mut() else { continue };
        if line.starts_with("description ") {
            let parts: Vec<String> = ["make", "model"].iter().filter_map(|k| quoted(line, k)).filter(|s| !s.is_empty()).collect();
            display.model = parts.join(" ");
        } else if let Some(from) = line.strip_prefix("mirroring ") {
            display.mirroring = Some(from.trim().trim_matches('"').to_string()).filter(|f| !f.is_empty());
        } else if let Some(pos) = line.strip_prefix("position ") {
            let coords: Vec<i32> = pos.split_whitespace().take(2).filter_map(|v| v.parse().ok()).collect();
            if let [x, y] = coords[..] {
                display.position = (x, y);
            }
        } else if let Some(transform) = line.strip_prefix("transform ") {
            display.rotated = transform.contains("90") || transform.contains("270");
        } else if let Some(scale) = line.strip_prefix("scale ") {
            display.scale = scale.trim().parse().unwrap_or(1.0);
        } else if line.starts_with("mode ") && line.contains("current=#true") {
            let n: Vec<u32> = line.split_whitespace().skip(1).take(3).filter_map(|f| f.parse().ok()).collect();
            if let [w, h, r] = n[..] {
                display.mode = Some((w, h, r));
            }
        }
    }
    displays
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_randr() {
        let kdl = r#"output "eDP-1" enabled=#true {
  description model=""
  scale 1.25
  transform "rotate90"
  modes {
    mode 2560 1600 165001 current=#true preferred=#true
    mode 2560 1600 60000
  }
}
output "DP-3" enabled=#true {
  description make="Dell Inc." model="DELL P2416D"
  scale 1.00
  mirroring "eDP-1"
}
"#;
        let d = parse(kdl);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].name.as_str(), d[0].model.as_str(), d[0].enabled, d[0].scale), ("eDP-1", "", true, 1.25));
        assert_eq!(d[0].mode, Some((2560, 1600, 165001)));
        // On its side: the height by the scale first.
        assert_eq!((d[0].rotated, d[0].logical_size()), (true, Some((1280, 2048))));
        assert_eq!((d[1].rotated, d[1].logical_size()), (false, None));
        assert_eq!((d[1].model.as_str(), d[1].enabled, d[1].mode), ("Dell Inc. DELL P2416D", true, None));
        assert_eq!((d[0].mirroring.as_deref(), d[1].mirroring.as_deref()), (None, Some("eDP-1")));
    }

    #[test]
    fn handles_empty_and_malformed_kdl() {
        assert!(parse("").is_empty());
        let bad = "scale 2.0\noutput \"HDMI-1\" enabled=#false {\n  scale nope\n  mode 1920 1080 current=#true\n}\n";
        let d = parse(bad);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].name, "HDMI-1");
        assert!(!d[0].enabled);
        assert_eq!(d[0].scale, 1.0);
        assert_eq!(d[0].mode, None);
    }
}
