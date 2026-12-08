// SPDX-License-Identifier: GPL-3.0-only

//! The keyboard shortcut: `--toggle` asks the Orbit on the panel, over the
//! session bus, to open or close its popup, as a click on its button does.

use cosmic::iced::{Subscription, stream};
use futures::{SinkExt, StreamExt, channel::mpsc};

/// A name under the app's own, which a Flatpak may own and call.
const NAME: &str = "io.github.danielhanzs.CosmicExtAppletOrbit.Applet";
const PATH: &str = "/io/github/danielhanzs/CosmicExtAppletOrbit";

struct Applet {
    toggles: mpsc::Sender<()>,
}

#[zbus::interface(name = "io.github.danielhanzs.CosmicExtAppletOrbit.Applet")]
impl Applet {
    async fn toggle(&mut self) {
        _ = self.toggles.try_send(());
    }
}

/// Every toggle asked for. cosmic-panel can run one Orbit per screen: the
/// first answers, the others wait in line for the name in case it goes.
pub fn subscription() -> Subscription<()> {
    Subscription::run(|| {
        stream::channel(4, async |mut out| {
            let (tx, mut rx) = mpsc::channel(4);
            let served = async {
                let bus = crate::bus::session().await?;
                bus.object_server().at(PATH, Applet { toggles: tx }).await?;
                bus.request_name_with_flags(NAME, Default::default()).await?;
                zbus::Result::Ok(())
            }
            .await;
            if let Err(err) = served {
                tracing::warn!("no keyboard shortcut: {err}");
            }
            while rx.next().await.is_some() {
                _ = out.send(()).await;
            }
            futures::future::pending().await
        })
    })
}

/// `--toggle`: the call, without a window of our own. 1 when no Orbit answers.
pub fn send() -> i32 {
    let call = async {
        let bus = zbus::Connection::session().await?;
        bus.call_method(Some(NAME), PATH, Some(NAME), "Toggle", &()).await?;
        zbus::Result::Ok(())
    };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    match runtime.block_on(async { tokio::time::timeout(std::time::Duration::from_secs(5), call).await }) {
        Ok(Ok(())) => 0,
        Ok(Err(err)) => {
            eprintln!("No Orbit on the panel to open: {err}");
            1
        }
        Err(_) => {
            eprintln!("Orbit on the panel didn't answer.");
            1
        }
    }
}

// ---------------------------------------------------------------- Super key

/// Orbit's own toggle, as COSMIC may run it: as installed, and as a Flatpak.
fn toggle_commands() -> [String; 2] {
    ["cosmic-ext-applet-orbit --toggle".to_string(), format!("flatpak run {} --toggle", crate::APP_ID)]
}

/// Command COSMIC runs to toggle Orbit's popup from a keyboard shortcut.
pub fn toggle_command() -> String {
    let [installed, flatpak] = toggle_commands();
    if crate::host::in_flatpak() { flatpak } else { installed }
}

/// What the Super key did before Orbit took it, kept in Orbit's own
/// folder: put back when the key is given back.
const KEPT: &str = "super-key";

fn custom_shortcuts_path() -> Option<std::path::PathBuf> {
    crate::host::config_dir().map(|dir| dir.join("cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom"))
}

/// Whether COSMIC's bare Super key is currently bound to toggle Orbit.
/// Disabled by default: returns `false` when no custom override exists.
pub fn super_key_enabled() -> bool {
    const MAX_SHORTCUTS_BYTES: u64 = 256 * 1024;
    let Some(path) = custom_shortcuts_path() else { return false };
    let Ok(text) = crate::config::read_regular_string(&path, MAX_SHORTCUTS_BYTES) else { return false };
    has_super_key_orbit(&text)
}

/// Binds (or unbinds) COSMIC's bare Super key to Orbit's `--toggle` command
/// in `com.system76.CosmicSettings.Shortcuts/v1/custom`, preserving all other
/// custom shortcuts. What the key did before is kept aside, and unbinding
/// puts it back (nothing kept: COSMIC's own default, `Open Launcher`).
pub fn set_super_key(enabled: bool) -> Result<(), String> {
    const MAX_SHORTCUTS_BYTES: u64 = 256 * 1024;
    let path = custom_shortcuts_path().ok_or("no COSMIC config directory")?;
    let kept = crate::config::private(KEPT).ok_or("no folder of Orbit's own")?;
    if let Ok(meta) = std::fs::symlink_metadata(&path)
        && meta.file_type().is_symlink()
    {
        return Err("refusing to overwrite symlinked shortcuts file".into());
    }
    let read = || match crate::config::read_regular_string(&path, MAX_SHORTCUTS_BYTES) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.to_string()),
    };
    // ponytail: no lock is shared with COSMIC's settings. A change of theirs
    // between the read and the rename is seen, and the work done again.
    for _ in 0..3 {
        let existing = read()?;
        let before = crate::config::read_regular_string(&kept, MAX_SHORTCUTS_BYTES).unwrap_or_default();
        let (updated, aside) = apply_super_key(existing.as_deref(), enabled, &toggle_command(), &before)?;
        if read()? != existing {
            continue;
        }
        // Aside first: what the key did is not to be lost between the two.
        if let Some(aside) = aside {
            crate::config::write_private(&kept, aside.as_bytes()).map_err(|e| e.to_string())?;
        }
        // Written atomically via O_CREAT | O_EXCL temp file for cosmic-comp.
        return crate::config::write_atomic(&path, updated.as_bytes(), false).map_err(|e| e.to_string());
    }
    Err("COSMIC's shortcuts kept changing".into())
}

fn has_super_key_orbit(text: &str) -> bool {
    split_map_entries(text).is_some_and(|entries| entries.iter().any(|(k, v)| is_bare_super_key(k) && is_orbit_toggle(v)))
}

/// COSMIC's custom shortcuts with the bare Super key given to Orbit (`cmd`),
/// or given back. With them, when the key is taken: what was on it, to keep
/// aside. `kept` is that, when the key is given back.
fn apply_super_key(existing: Option<&str>, enabled: bool, cmd: &str, kept: &str) -> Result<(String, Option<String>), String> {
    let mut entries = match existing {
        Some(text) if !text.trim().is_empty() => split_map_entries(text).ok_or("could not parse COSMIC custom shortcuts")?,
        _ => Vec::new(),
    };
    let ours = |(k, v): &(String, String)| is_bare_super_key(k) && is_orbit_toggle(v);
    let had = entries.iter().any(ours);
    let mut aside = None;
    if enabled && !had {
        let (before, rest): (Vec<_>, Vec<_>) = entries.into_iter().partition(|(k, _)| is_bare_super_key(k));
        aside = Some(emit(&before));
        entries = rest;
        entries.push(("(modifiers: [Super])".to_string(), format!("Spawn({cmd:?})")));
    } else if !enabled && had {
        entries.retain(|entry| !ours(entry));
        // Back to what had it, unless COSMIC's settings gave it to something since.
        if !entries.iter().any(|(k, _)| is_bare_super_key(k)) {
            entries.extend(split_map_entries(kept).unwrap_or_default().into_iter().filter(|(k, _)| is_bare_super_key(k)));
        }
    }
    Ok((emit(&entries), aside))
}

/// The pairs as a RON map again.
fn emit(entries: &[(String, String)]) -> String {
    if entries.is_empty() {
        return "{}\n".to_string();
    }
    let lines: String = entries.iter().map(|(k, v)| format!("    {k}: {v},\n")).collect();
    format!("{{\n{lines}}}\n")
}

/// `text` cut at each `at` that stands outside strings and brackets. None:
/// a string or a bracket left open.
// ponytail: raw strings (r#"…"#) and /* */ comments aren't known. COSMIC
// writes neither; a file with them that cuts wrong is refused or kept as
// it was, never rewritten otherwise.
fn split_top(text: &str, at: u8) -> Option<Vec<&str>> {
    let bytes = text.as_bytes();
    let (mut parts, mut start, mut depth, mut i) = (Vec::new(), 0, 0usize, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                // To its closing quote, an escaped one passed over.
                i += 1;
                while *bytes.get(i)? != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.checked_sub(1)?,
            b if b == at && depth == 0 => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    (depth == 0).then(|| {
        parts.push(&text[start..]);
        parts
    })
}

/// A top-level RON map `{ k1: v1, k2: v2, }` as its raw `(key, value)`
/// pairs, comments left out (COSMIC writes none). None: not such a map.
fn split_map_entries(text: &str) -> Option<Vec<(String, String)>> {
    let clean = strip_comments(text);
    let inner = clean.trim().strip_prefix('{')?.strip_suffix('}')?;
    split_top(inner, b',')?
        .into_iter()
        .filter(|piece| !piece.trim().is_empty())
        .map(|piece| match split_top(piece, b':')?.as_slice() {
            [key, value] if !key.trim().is_empty() && !value.trim().is_empty() => Some((key.trim().to_string(), value.trim().to_string())),
            _ => None,
        })
        .collect()
}

/// `s` without its `//` comments, those inside strings kept.
fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    let mut in_string = false;
    let mut escape = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == '/' && chars.peek() == Some(&'/') {
            for next in chars.by_ref() {
                if next == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// True when a RON `Binding` key represents the bare `Super` key (no `key` or `keycode`, only `Super` modifier).
fn is_bare_super_key(key: &str) -> bool {
    let Some(fields) = key.trim().strip_prefix('(').and_then(|s| s.strip_suffix(')')).and_then(|inner| split_top(inner, b',')) else {
        return false;
    };
    let mut only_super = false;
    for field in fields.iter().map(|field| field.trim()).filter(|field| !field.is_empty()) {
        let Some((name, value)) = field.split_once(':') else { return false };
        let value: String = value.chars().filter(|c| !c.is_whitespace()).collect();
        match name.trim() {
            "modifiers" if matches!(value.as_str(), "[Super]" | "[Super,]") => only_super = true,
            "key" | "keycode" if value == "None" => {}
            "description" => {}
            _ => return false,
        }
    }
    only_super
}

/// Orbit's own entry: one of its two commands and nothing else. A command
/// of the user's that happens to toggle Orbit too is theirs, and stays.
fn is_orbit_toggle(value: &str) -> bool {
    let Some(inner) = value.trim().strip_prefix("Spawn(").and_then(|rest| rest.strip_suffix(')')) else { return false };
    toggle_commands().iter().any(|cmd| inner.trim() == format!("{cmd:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CMD: &str = "cosmic-ext-applet-orbit --toggle";
    const SAMPLE_CUSTOM: &str = r#"{
    (
        modifiers: [
            Super,
        ],
        key: "v",
        description: Some("Clip Keep"),
    ): Spawn("flatpak run io.github.marcelogomes90.cosmic-ext-applet-clip-keep --toggle"),
    (
        modifiers: [
            Ctrl,
            Alt,
        ],
        key: "q",
    ): Spawn("/home/user/.local/bin/profile next"),
    (
        modifiers: [
            Super,
        ],
    ): System(Launcher),
}
"#;

    #[test]
    fn disabled_by_default_and_preserves_other_shortcuts() {
        assert!(!has_super_key_orbit(""));
        assert!(!has_super_key_orbit("{}\n"));
        assert!(!has_super_key_orbit(SAMPLE_CUSTOM));

        let (enabled, aside) = apply_super_key(Some(SAMPLE_CUSTOM), true, CMD, "").unwrap();
        assert!(has_super_key_orbit(&enabled));
        assert!(enabled.contains(r#"key: "v""#));
        assert!(enabled.contains("clip-keep --toggle"));
        assert!(enabled.contains("/home/user/.local/bin/profile next"));
        assert!(!enabled.contains("System(Launcher)"));
        // What the key did is kept aside, and nothing else is.
        let aside = aside.unwrap();
        assert!(aside.contains("System(Launcher)") && !aside.contains("clip-keep"));

        // Enabling twice changes nothing, what's aside included.
        let (again, aside_again) = apply_super_key(Some(&enabled), true, CMD, &aside).unwrap();
        assert_eq!(again.matches(CMD).count(), 1);
        assert_eq!(aside_again, None);

        // Disabling puts back what the key did, every other shortcut kept.
        let (disabled, _) = apply_super_key(Some(&enabled), false, CMD, &aside).unwrap();
        assert!(!has_super_key_orbit(&disabled));
        assert!(disabled.contains(r#"key: "v""#));
        assert!(disabled.contains("/home/user/.local/bin/profile next"));
        assert_eq!(split_map_entries(&disabled), split_map_entries(SAMPLE_CUSTOM));
    }

    #[test]
    fn the_key_goes_back_to_what_had_it() {
        let custom = "{\n    (modifiers: [Super]): System(WorkspaceOverview),\n}\n";
        // Not Orbit's: nothing to turn off.
        let (kept, _) = apply_super_key(Some(custom), false, CMD, "").unwrap();
        assert!(kept.contains("System(WorkspaceOverview)"));

        let (on, aside) = apply_super_key(Some(custom), true, CMD, "").unwrap();
        assert!(has_super_key_orbit(&on) && !on.contains("WorkspaceOverview"));
        let aside = aside.unwrap();
        let (off, _) = apply_super_key(Some(&on), false, CMD, &aside).unwrap();
        assert!(off.contains("System(WorkspaceOverview)") && !off.contains(CMD));

        // Given to something else in COSMIC's settings meanwhile: that stays, the old isn't put over it.
        let since = "{\n    (modifiers: [Super]): System(AppLibrary),\n}\n";
        let (left, _) = apply_super_key(Some(since), false, CMD, &aside).unwrap();
        assert!(left.contains("AppLibrary") && !left.contains("WorkspaceOverview"));

        // Only a bare Super comes back from what's aside, whatever else is in it.
        let odd = "{\n    (modifiers: [Super], key: \"x\"): Spawn(\"anything\"),\n}\n";
        let (off, _) = apply_super_key(Some(&on), false, CMD, odd).unwrap();
        assert_eq!(off, "{}\n");
    }

    #[test]
    fn a_command_of_the_users_is_not_orbits() {
        let own = "{\n    (modifiers: [Super]): Spawn(\"sh -c 'cosmic-ext-applet-orbit --toggle; notify-send hi'\"),\n}\n";
        assert!(!has_super_key_orbit(own));
        let (kept, _) = apply_super_key(Some(own), false, CMD, "").unwrap();
        assert!(kept.contains("notify-send hi"));
        // Not a map, or one cut short: refused, not rewritten.
        assert!(apply_super_key(Some("nonsense"), true, CMD, "").is_err());
        assert!(apply_super_key(Some("{\n    (modifiers: [Super]): Spawn(\"open"), true, CMD, "").is_err());
    }

    #[test]
    fn works_from_empty_or_missing_file_and_flatpak_cmd() {
        let cmd = format!("flatpak run {} --toggle", crate::APP_ID);
        let (created, aside) = apply_super_key(None, true, &cmd, "").unwrap();
        assert!(has_super_key_orbit(&created));
        assert_eq!(aside.as_deref(), Some("{}\n"));
        let (cleared, _) = apply_super_key(Some(&created), false, &cmd, "{}\n").unwrap();
        assert_eq!(cleared, "{}\n");
    }

    #[test]
    fn handles_commas_colons_and_comments_in_other_entries() {
        let tricky = r#"// user shortcuts
{
    (modifiers: [Super], key: "x"): Spawn("sh -c \"echo a:b,c // d\""), // inline
}
"#;
        let (on, _) = apply_super_key(Some(tricky), true, CMD, "").unwrap();
        assert!(has_super_key_orbit(&on));
        assert!(on.contains(r#"Spawn("sh -c \"echo a:b,c // d\"")"#));
    }
}
