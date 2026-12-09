// SPDX-License-Identifier: GPL-3.0-only

//! Icons drawn here rather than looked up: the icon theme lacks some
//! (dark style, keep awake, power profiles). Symbolic: drawn in one color,
//! which the theme then tints. The battery is COSMIC's own, looked up.

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

use cosmic::widget::icon;

static NAMED_CACHE: LazyLock<Mutex<HashMap<(String, bool), icon::Handle>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Looks up an icon from the current icon theme, caching its handle in memory
/// so per-frame `view()` calls do not hit disk via `icon::from_name`.
pub fn named(name: &str) -> icon::Handle {
    named_cached(name, true)
}

/// Looks up a non-symbolic (or full-color app) icon from the icon theme, cached.
pub fn app_icon(name: &str) -> icon::Handle {
    named_cached(name, false)
}

fn named_cached(name: &str, symbolic: bool) -> icon::Handle {
    let mut cache = NAMED_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(handle) = cache.get(&(name.to_string(), symbolic)) {
        return handle.clone();
    }
    if cache.len() >= 512 {
        cache.clear();
    }
    let builder = icon::from_name(name.to_string());
    let handle = if symbolic { builder.symbolic(true).handle() } else { builder.handle() };
    cache.insert((name.to_string(), symbolic), handle.clone());
    handle
}

/// Clears the icon-theme lookup cache (called when the system icon theme changes).
pub fn clear_theme_cache() {
    NAMED_CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// A QR code of `text`, dark on light, to scan from the screen.
pub fn qr(text: &str) -> Option<icon::Handle> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let svg = code
        .render::<qrcode::render::svg::Color>()
        .dark_color(qrcode::render::svg::Color("#000000"))
        .light_color(qrcode::render::svg::Color("#ffffff"))
        .quiet_zone(true)
        .build();
    Some(icon::from_svg_bytes(svg.into_bytes()))
}

fn svg(body: &str) -> icon::Handle {
    svg_with("", body)
}

fn svg_with(defs: &str, body: &str) -> icon::Handle {
    let text = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">{defs}<g fill="#000">{body}</g></svg>"##
    );
    icon::from_svg_bytes(text.into_bytes()).symbolic(true)
}

/// A usage meter, as CodexBar draws one: two bars, the session's above and
/// the week's below, each filled as far as it's used.
pub fn meter(session: f32, weekly: f32) -> icon::Handle {
    static CACHE: LazyLock<Mutex<HashMap<(u8, u8), icon::Handle>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let key = (session.clamp(0.0, 100.0).round() as u8, weekly.clamp(0.0, 100.0).round() as u8);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(handle) = cache.get(&key) {
        return handle.clone();
    }
    if cache.len() >= 128 {
        cache.clear();
    }
    let bar = |y: f32, used: u8| {
        let fill = (f32::from(used) / 100.0 * 14.0).max(1.0);
        format!(
            r#"<rect x="1" y="{y}" width="14" height="4" rx="2" opacity=".35"/><rect x="1" y="{y}" width="{fill:.2}" height="4" rx="2"/>"#
        )
    };
    let handle = svg(&format!("{}{}", bar(3.0, key.0), bar(9.0, key.1)));
    cache.insert(key, handle.clone());
    handle
}

fn battery_name(percent: f64, charging: bool, limited: bool) -> String {
    // Limited, the theme has nothing above 80.
    let levels: &[u8] = if limited { &[0, 5, 10, 20, 35, 50, 65, 80] } else { &[0, 5, 10, 20, 35, 50, 65, 80, 90, 100] };
    let percent = percent.clamp(0.0, 100.0);
    let level = levels.iter().min_by(|a, b| (f64::from(**a) - percent).abs().total_cmp(&(f64::from(**b) - percent).abs())).copied().unwrap_or(0);
    let limited = if limited { "limited-" } else { "" };
    let charging = if charging { "charging-" } else { "" };
    format!("cosmic-applet-battery-level-{level}-{limited}{charging}symbolic")
}

/// COSMIC's own battery, at the level its battery applet would show: the
/// nearest it has a picture for. `limited`: charging stops short of full.
pub fn battery(percent: f64, charging: bool, limited: bool) -> icon::Handle {
    named(&battery_name(percent, charging, limited))
}

/// A lightning bolt: the battery just plugged in.
pub fn bolt() -> icon::Handle {
    static HANDLE: LazyLock<icon::Handle> = LazyLock::new(|| svg(r#"<path d="M9.6 1 3.8 9h3.6l-1 6 5.8-8H8.6z"/>"#));
    HANDLE.clone()
}

/// Orbit's own sign with a pencil cut into its corner: its settings, not
/// COSMIC's, whose gear sits beside it.
pub fn orbit_settings() -> icon::Handle {
    static HANDLE: LazyLock<icon::Handle> = LazyLock::new(|| {
        svg_with(
            r##"<defs><mask id="m"><rect width="16" height="16" fill="#fff"/><rect x="-2.3" y="-6" width="4.6" height="12" fill="#000" transform="translate(11.6 11.6) rotate(45)"/></mask></defs>"##,
            r#"<g mask="url(#m)"><path fill-rule="evenodd" d="M8 3a5 5 0 1 0 0 10A5 5 0 0 0 8 3zM5.6 5.6h1.9v1.9H5.6zm2.9 0h1.9v1.9H8.5zM5.6 8.5h1.9v1.9H5.6zm2.9 0h1.9v1.9H8.5z"/><path d="M14.3 3.6c.9.4 1.3 1.1 1 1.9-.4 1.3-2.3 2.8-5 3.9l-.1-1.2c2.1-.9 3.6-2 3.9-2.9.1-.3 0-.5-.3-.7zM1.7 12.4c-.9-.4-1.3-1.1-1-1.9.2-.6.8-1.3 1.6-2l.2 1.3c-.4.4-.6.7-.7 1-.1.3 0 .5.3.7.6.3 1.9.3 3.5-.1l.9.9c-2 .6-3.8.6-4.8.1z"/></g><g transform="translate(11.9 11.9) rotate(45)"><rect x="-1.25" y="-4.6" width="2.5" height="1.5" rx=".5"/><rect x="-1.25" y="-2.5" width="2.5" height="4.2"/><path d="M-1.25 2.3h2.5L0 4.6z"/></g>"#,
        )
    });
    HANDLE.clone()
}

/// A QR code's corners and a few dots: no icon theme COSMIC reaches has one.
pub fn qr_code() -> icon::Handle {
    static HANDLE: LazyLock<icon::Handle> = LazyLock::new(|| {
        svg(r#"<path fill-rule="evenodd" d="M1 1h6v6H1zm2 2v2h2V3zM9 1h6v6H9zm2 2v2h2V3zM1 9h6v6H1zm2 2v2h2v-2z"/><path d="M9 9h2v2H9zm4 0h2v2h-2zm-2 2h2v2h-2zm-2 2h2v2H9zm4 0h2v2h-2z"/>"#)
    });
    HANDLE.clone()
}

pub fn dark_style() -> icon::Handle {
    static HANDLE: LazyLock<icon::Handle> = LazyLock::new(|| svg(r#"<path d="M6.2 1.3a6.8 6.8 0 1 0 8.5 8.5A5.6 5.6 0 0 1 6.2 1.3z"/>"#));
    HANDLE.clone()
}

/// A Git branch symbol: two main-branch nodes and a side branch merging in.
pub fn git() -> icon::Handle {
    static HANDLE: LazyLock<icon::Handle> = LazyLock::new(|| {
        svg(r#"<circle cx="4.5" cy="3.5" r="2"/><circle cx="4.5" cy="12.5" r="2"/><circle cx="11.5" cy="5.5" r="2"/><path d="M4.5 5.2v5.6M11.5 7.2c0 2.6-1.8 3.6-7 3.8" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round"/>"#)
    });
    HANDLE.clone()
}

pub fn keep_awake() -> icon::Handle {
    // A cup of coffee, steaming.
    static HANDLE: LazyLock<icon::Handle> = LazyLock::new(|| {
        svg(r#"<path d="M1.5 6h10v4a4 4 0 0 1-4 4h-2a4 4 0 0 1-4-4zm10 1h1a2.5 2.5 0 0 1 0 5h-1.2l.4-1.4h.8a1.1 1.1 0 0 0 0-2.2h-1z"/><path d="M4 1c.8.8.8 1.7 0 2.5s-.8 1.7 0 2.5M7 1c.8.8.8 1.7 0 2.5s-.8 1.7 0 2.5" fill="none" stroke="black" stroke-width="1.1" stroke-linecap="round"/>"#)
    });
    HANDLE.clone()
}

/// A gauge, its needle at the profile's place.
pub fn power_profile(profile: &str) -> icon::Handle {
    static PERF: LazyLock<icon::Handle> = LazyLock::new(|| build_power_profile("performance"));
    static SAVER: LazyLock<icon::Handle> = LazyLock::new(|| build_power_profile("power-saver"));
    static BALANCED: LazyLock<icon::Handle> = LazyLock::new(|| build_power_profile("balanced"));
    match profile {
        "performance" => PERF.clone(),
        "power-saver" => SAVER.clone(),
        _ => BALANCED.clone(),
    }
}

fn build_power_profile(profile: &str) -> icon::Handle {
    let needle = match profile {
        "performance" => r#"<path d="m8 10 4.6-4.4" stroke="black" stroke-width="1.8" stroke-linecap="round"/>"#,
        "power-saver" => r#"<path d="M8 10 3.4 5.6" stroke="black" stroke-width="1.8" stroke-linecap="round"/>"#,
        _ => r#"<path d="M8 10V3.8" stroke="black" stroke-width="1.8" stroke-linecap="round"/>"#,
    };
    svg(&format!(
        r#"<path fill-rule="evenodd" d="M8 2a7 7 0 0 0-6.1 10.4l.3.6h11.6l.3-.6A7 7 0 0 0 8 2zm0 1.5a5.5 5.5 0 0 0-4.9 8h9.8A5.5 5.5 0 0 0 8 3.5z"/><circle cx="8" cy="10" r="1.6"/>{needle}"#
    ))
}

/// The sun half over the horizon, an arrow above it: up at sunrise, down at
/// sunset.
pub fn sun(rising: bool) -> icon::Handle {
    static RISING: LazyLock<icon::Handle> = LazyLock::new(|| {
        svg(r#"<path d="M8 .8 5.4 3.4h1.9V6h1.4V3.4h1.9z"/><path d="M3.5 12a4.5 4.5 0 0 1 9 0z"/><rect x="1" y="12.8" width="14" height="1.4" rx=".7"/>"#)
    });
    static SETTING: LazyLock<icon::Handle> = LazyLock::new(|| {
        svg(r#"<path d="M8 6.2 5.4 3.6h1.9V1h1.4v2.6h1.9z"/><path d="M3.5 12a4.5 4.5 0 0 1 9 0z"/><rect x="1" y="12.8" width="14" height="1.4" rx=".7"/>"#)
    });
    if rising { RISING.clone() } else { SETTING.clone() }
}

/// A processor: a chip with its pins.
pub fn cpu() -> icon::Handle {
    static HANDLE: LazyLock<icon::Handle> = LazyLock::new(|| {
        let pins: String = [5.2, 7.5, 9.8]
            .iter()
            .map(|at| {
                format!(
                    r#"<rect x="{at}" y="1" width="1" height="1.6" rx=".4"/><rect x="{at}" y="13.4" width="1" height="1.6" rx=".4"/><rect x="1" y="{at}" width="1.6" height="1" rx=".4"/><rect x="13.4" y="{at}" width="1.6" height="1" rx=".4"/>"#
                )
            })
            .collect();
        svg(&format!(
            r#"<path fill-rule="evenodd" d="M4.2 3h7.6A1.2 1.2 0 0 1 13 4.2v7.6a1.2 1.2 0 0 1-1.2 1.2H4.2A1.2 1.2 0 0 1 3 11.800V4.2A1.2 1.2 0 0 1 4.2 3zm.2 1.400v7.200h7.200V4.400z"/><rect x="6.2" y="6.2" width="3.600" height="3.600" rx=".6"/>{pins}"#
        ))
    });
    HANDLE.clone()
}

/// Memory: a module with its chips and contacts.
pub fn memory() -> icon::Handle {
    static HANDLE: LazyLock<icon::Handle> = LazyLock::new(|| {
        let chips: String = [3.4, 6.9, 10.4].iter().map(|x| format!(r#"<rect x="{x}" y="6" width="2.200" height="2.400" rx=".4"/>"#)).collect();
        let contacts: String = (0..6).map(|i| format!(r#"<rect x="{}" y="11.4" width="1.200" height="1.800" rx=".3"/>"#, 2.2 + i as f32 * 2.08)).collect();
        svg(&format!(r#"<path fill-rule="evenodd" d="M1 3.800h14v6.900H1zm1.400 1.400v4.100h11.200V5.200z"/>{chips}{contacts}"#))
    });
    HANDLE.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every symbolic icon the source names is in COSMIC's own icon theme,
    /// by that very name: one that isn't draws as nothing (libcosmic falls
    /// back to that theme whatever the user's is, and gives an empty picture
    /// for a name it doesn't find), or as another, full-color one. Where
    /// the theme isn't installed there is nothing to look in.
    #[test]
    fn every_symbolic_icon_named_is_in_cosmics_theme() {
        if !std::path::Path::new("/usr/share/icons/Cosmic/index.theme").exists() {
            return;
        }
        // Names that are not Orbit's to draw: an example of what a script
        // card may say, an app's icon in made-up data, a test's.
        let others = ["drive-harddisk-symbolic", "web-browser-symbolic", "chat-symbolic", "mail-message-new-symbolic"];
        fn sources(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(folder).expect("the source folder").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    sources(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    found.push(path);
                }
            }
        }
        let mut files = Vec::new();
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let mut missing = Vec::new();
        for file in files {
            let text = std::fs::read_to_string(&file).expect("a source file");
            // Each "…-symbolic" between quotes, a whole icon name.
            for (end, _) in text.match_indices("-symbolic\"") {
                let Some(start) = text[..end].rfind('"') else { continue };
                let name = &text[start + 1..end + "-symbolic".len()];
                let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
                if !plain || others.contains(&name) {
                    continue;
                }
                if icon::from_name(name).fallback(None).path().is_none() {
                    missing.push(format!("{name} ({})", file.file_name().unwrap_or_default().to_string_lossy()));
                }
            }
        }
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "not in the Cosmic icon theme: {}", missing.join(", "));
    }

    #[test]
    fn qr_valid_and_too_large() {
        assert!(qr("WIFI:S:Orbit;T:WPA;P:secret;;").is_some());
        let huge = "a".repeat(5000);
        assert!(qr(&huge).is_none());
    }

    #[test]
    fn battery_icon_naming_and_clamping() {
        assert_eq!(battery_name(-10.0, false, false), "cosmic-applet-battery-level-0-symbolic");
        assert_eq!(battery_name(150.0, false, false), "cosmic-applet-battery-level-100-symbolic");
        assert_eq!(battery_name(100.0, true, true), "cosmic-applet-battery-level-80-limited-charging-symbolic");
        assert_eq!(battery_name(49.0, false, true), "cosmic-applet-battery-level-50-limited-symbolic");
        let _ = battery(50.0, false, false);
    }

    #[test]
    fn svg_generators_construct() {
        let _ = meter(-5.0, 150.0);
        let _ = power_profile("performance");
        let _ = power_profile("power-saver");
        let _ = power_profile("balanced");
        let _ = sun(true);
        let _ = sun(false);
    }
}
