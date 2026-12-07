// SPDX-License-Identifier: GPL-3.0-only

//! Installed desktop application scanner & launcher: reads standard XDG
//! `.desktop` files, pre-folds localized + English search keys for instant
//! launcher search, resolves icons for Wayland `app_id`s, and launches apps.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// One launchable desktop application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopApp {
    /// Desktop entry id without `.desktop` (e.g. `"org.mozilla.firefox"`).
    pub id: String,
    pub name: String,
    pub comment: String,
    pub icon: String,
    pub exec: String,
    pub terminal: bool,
    pub wm_class: String,
    /// Pre-folded name for fast prefix ranking.
    pub name_folded: String,
    /// Pre-folded full searchable text (localized + English name, comment, keywords, id).
    pub search_key: String,
}

/// Fast fold for search: lowercase, strip combining accents and hyphens.
/// Pure ASCII takes a zero-normalizer fast path.
pub fn fold(s: &str) -> String {
    if s.is_ascii() {
        return s
            .bytes()
            .filter(|&b| b != b'-')
            .map(|b| (b as char).to_ascii_lowercase())
            .collect();
    }
    use std::sync::LazyLock;
    static NFD: LazyLock<icu::normalizer::DecomposingNormalizerBorrowed<'static>> =
        LazyLock::new(icu::normalizer::DecomposingNormalizer::new_nfd);
    NFD.normalize(&s.to_lowercase())
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c) && *c != '-')
        .collect()
}

fn application_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.push(home.join(".local/share/applications"));
        dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
    }
    let prefix = if crate::host::in_flatpak() { "/run/host" } else { "" };
    for p in [
        "/usr/local/share/applications",
        "/usr/share/applications",
        "/var/lib/flatpak/exports/share/applications",
        "/var/lib/snapd/desktop/applications",
    ] {
        let full = if prefix.is_empty() {
            PathBuf::from(p)
        } else {
            PathBuf::from(format!("{prefix}{p}"))
        };
        dirs.push(full);
    }
    dirs
}

/// Parses a single `.desktop` file's `[Desktop Entry]` group.
pub fn parse_desktop(id: &str, content: &str, lang: Option<&str>) -> Option<DesktopApp> {
    // The group's lines by their keys: from its head to the next group's.
    let entry: HashMap<&str, &str> = content
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect();
    let get = |key: &str| entry.get(key).copied().unwrap_or_default();
    let local = |key: &str| lang.and_then(|lang| entry.get(format!("{key}[{lang}]").as_str()).copied()).unwrap_or_default();
    let on = |key: &str| get(key).eq_ignore_ascii_case("true");
    // In the user's language, where the entry has it.
    let or = |ours: &str, theirs: &str| if ours.is_empty() { theirs.to_string() } else { ours.to_string() };

    let (name, exec, wm_class) = (or(local("Name"), get("Name")), get("Exec"), get("StartupWMClass"));
    if get("Type") != "Application" || on("NoDisplay") || on("Hidden") || exec.is_empty() || name.is_empty() {
        return None;
    }
    let comment = or(local("Comment"), get("Comment"));
    let words = [&name, get("Name"), get("GenericName"), local("GenericName"), &comment, get("Comment"), get("Keywords"), local("Keywords"), id, wm_class];
    Some(DesktopApp {
        id: id.to_string(),
        name_folded: fold(&name),
        search_key: fold(&words.join(" ")),
        name,
        comment,
        icon: get("Icon").to_string(),
        exec: exec.to_string(),
        terminal: on("Terminal"),
        wm_class: wm_class.to_string(),
    })
}

/// Scans all XDG application directories and returns deduplicated launchable apps sorted by name.
pub fn scan() -> Vec<DesktopApp> {
    let lang = crate::i18n::language();
    let mut seen_ids = HashSet::new();
    let mut seen_names = HashSet::new();
    let mut apps = Vec::new();

    for dir in application_dirs() {
        collect_dir(&dir, &dir, Some(&lang), &mut seen_ids, &mut seen_names, &mut apps);
    }

    apps.sort_by(|a, b| a.name_folded.cmp(&b.name_folded));
    apps
}

fn collect_dir(
    root: &Path,
    dir: &Path,
    lang: Option<&str>,
    seen_ids: &mut HashSet<String>,
    seen_names: &mut HashSet<String>,
    apps: &mut Vec<DesktopApp>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_dir(root, &path, lang, seen_ids, seen_names, apps);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
            continue;
        }
        let rel = path.strip_prefix(root).unwrap_or(&path);
        let id = rel
            .with_extension("")
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "-");
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&path) else { continue };
        if let Some(app) = parse_desktop(&id, &content, lang) {
            let dedup_key = format!("{}::{}", app.name_folded, app.exec);
            if seen_names.insert(dedup_key) {
                apps.push(app);
            }
        }
    }
}

/// Strips freedesktop `%f/%F/%u/%U/%i/%c/%k` field codes from an `Exec=` line.
pub fn clean_exec(exec: &str) -> String {
    let words = exec.split_whitespace().filter(|word| !(word.starts_with('%') && word.len() == 2)).map(|word| word.replace("%%", "%"));
    words.collect::<Vec<_>>().join(" ")
}

/// Launches a desktop application on the host.
pub fn launch(app: &DesktopApp) {
    let cmd = clean_exec(&app.exec);
    if cmd.is_empty() {
        return;
    }
    if app.terminal {
        crate::host::spawn(
            "sh",
            &[
                "-c",
                "if command -v cosmic-term >/dev/null 2>&1; then exec cosmic-term -e sh -c \"$1\"; \
                 elif command -v x-terminal-emulator >/dev/null 2>&1; then exec x-terminal-emulator -e sh -c \"$1\"; \
                 else exec sh -c \"$1\"; fi",
                "sh",
                &cmd,
            ],
        );
    } else {
        crate::host::spawn("sh", &["-c", &cmd]);
    }
}

/// Resolves an icon name for a Wayland window's `app_id` from installed desktop apps.
pub fn icon_for_app_id<'a>(apps: &'a [DesktopApp], app_id: &str) -> Option<&'a str> {
    let needle = app_id.trim();
    if needle.is_empty() {
        return None;
    }
    let short = needle.rsplit('.').next().unwrap_or(needle);
    apps.iter()
        .find(|a| {
            !a.icon.is_empty()
                && (a.id.eq_ignore_ascii_case(needle)
                    || a.wm_class.eq_ignore_ascii_case(needle)
                    || a.id.rsplit_once('.').is_some_and(|(_, last)| last.eq_ignore_ascii_case(short))
                    || a.wm_class.eq_ignore_ascii_case(short))
        })
        .map(|a| a.icon.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_and_cleans_exec() {
        let sample = "\
[Desktop Entry]
Type=Application
Name=Files
Name[hu]=Fájlok
Comment=Browse files
Icon=system-file-manager
Exec=cosmic-files %U
StartupWMClass=com.system76.CosmicFiles
Keywords=folder;manager;
";
        let app = parse_desktop("com.system76.CosmicFiles", sample, Some("hu")).expect("parsed");
        assert_eq!(app.name, "Fájlok");
        assert_eq!(app.icon, "system-file-manager");
        assert_eq!(clean_exec(&app.exec), "cosmic-files");
        assert_eq!(clean_exec("sh -c 'echo 100%%' %f --name %c"), "sh -c 'echo 100%' --name");
        // Another group's keys aren't the entry's.
        let action = "[Desktop Entry]\nType=Application\nName=Files\nExec=files\n\n[Desktop Action new]\nName=New Window\nExec=files --new\n";
        assert_eq!(parse_desktop("files", action, None).map(|app| (app.name, app.exec)), Some(("Files".into(), "files".into())));
        assert!(app.search_key.contains("fajlok"));
        assert!(app.search_key.contains("files"));
        assert_eq!(icon_for_app_id(std::slice::from_ref(&app), "com.system76.CosmicFiles"), Some("system-file-manager"));
        // By the last part of the id too, whatever the case.
        assert_eq!(icon_for_app_id(std::slice::from_ref(&app), "cosmicfiles"), Some("system-file-manager"));
        assert_eq!(icon_for_app_id(&[app], "files"), None);
    }

    #[test]
    fn skips_hidden_and_nodisplay() {
        let sample = "[Desktop Entry]\nType=Application\nName=Secret\nExec=foo\nNoDisplay=true\n";
        assert!(parse_desktop("secret", sample, None).is_none());
    }
}
