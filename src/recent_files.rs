// SPDX-License-Identifier: GPL-3.0-only

//! Recent Files card: offline list of recently used (`recently-used.xbel`) and
//! recently created/modified files strictly inside the user's built-in XDG home
//! folders (`Downloads`, `Pictures/Screenshots`, `Documents`, `Desktop`).
//!
//! Native builds scan directly via `std::fs`; Flatpak builds run one batched,
//! NUL-delimited (`\0`) `flatpak-spawn --host` probe so the Flatpak manifest
//! needs zero additional filesystem permissions.

use std::{
    collections::HashMap,
    fs,
    io::{ErrorKind, Read},
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_XBEL_BYTES: u64 = 4 * 1024 * 1024;
const MAX_ENTRIES_PER_DIR: usize = 2_000;
const MAX_XBEL_CANDIDATES: usize = 64;
const SCAN_TIMEOUT: Duration = Duration::from_secs(2);

/// Per-card settings for the Recent Files card (embedded in `Prefs`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RecentFilesPrefs {
    pub recently_used: bool,
    pub downloads: bool,
    pub pictures: bool,
    pub documents: bool,
    pub desktop: bool,
    /// Maximum items displayed on the card (5, 8, or 12).
    pub limit: u8,
}

impl Default for RecentFilesPrefs {
    fn default() -> Self {
        Self {
            recently_used: true,
            downloads: true,
            pictures: true,
            documents: false,
            desktop: false,
            limit: 8,
        }
    }
}

impl RecentFilesPrefs {
    pub fn display_limit(&self) -> usize {
        usize::from(self.limit.clamp(1, 20))
    }

    pub fn any_source(&self) -> bool {
        self.recently_used || self.downloads || self.pictures || self.documents || self.desktop
    }
}

/// One displayed file entry on the Recent Files card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentFile {
    pub name: String,
    pub path: String,
    pub folder: String,
    pub timestamp: i64,
    pub icon: &'static str,
}

/// Resolved localized XDG user directories for a given `$HOME`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserDirs {
    pub downloads: PathBuf,
    pub pictures: PathBuf,
    pub documents: PathBuf,
    pub desktop: PathBuf,
}

/// Diagnostic scan result used by both the card and `--check`.
#[derive(Debug, Clone, Default)]
pub struct ScanReport {
    pub items: Vec<RecentFile>,
    pub xbel_count: usize,
    pub sources_checked: Vec<String>,
    pub permission_denied: bool,
}

/// Parses `~/.config/user-dirs.dirs`, falling back to standard English folder
/// names when a key is absent. Never executes shell code.
pub fn parse_user_dirs(content: &str, home: &Path) -> UserDirs {
    let mut dirs = UserDirs {
        downloads: home.join("Downloads"),
        pictures: home.join("Pictures"),
        documents: home.join("Documents"),
        desktop: home.join("Desktop"),
    };
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else { continue };
        let val = val.trim();
        let unquoted = val.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(val);
        let expanded = unescape_user_dir(unquoted, home);
        if expanded.as_os_str().is_empty() {
            continue;
        }
        match key.trim() {
            "XDG_DOWNLOAD_DIR" => dirs.downloads = expanded,
            "XDG_PICTURES_DIR" => dirs.pictures = expanded,
            "XDG_DOCUMENTS_DIR" => dirs.documents = expanded,
            "XDG_DESKTOP_DIR" => dirs.desktop = expanded,
            _ => {}
        }
    }
    dirs
}

fn unescape_user_dir(raw: &str, home: &Path) -> PathBuf {
    let mut unescaped = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                unescaped.push(next);
            }
        } else {
            unescaped.push(ch);
        }
    }
    if let Some(rest) = unescaped.strip_prefix("$HOME/") {
        home.join(rest)
    } else if unescaped == "$HOME" {
        home.to_path_buf()
    } else {
        PathBuf::from(unescaped)
    }
}

/// Bounded XML bookmark extractor for Freedesktop `recently-used.xbel`.
/// Skips `<bookmark:private/>` entries and non-`file://` URIs, decodes XML
/// entities and URL percent-encoding, and returns entries sorted newest-first.
pub fn parse_xbel(xml: &str) -> Vec<(PathBuf, i64)> {
    let mut results = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<bookmark") {
        let after = &rest[start + "<bookmark".len()..];
        // Make sure we matched `<bookmark ` or `<bookmark>`, not `<bookmark:private`.
        let Some(first) = after.chars().next() else { break };
        if !first.is_ascii_whitespace() && first != '>' && first != '/' {
            rest = after;
            continue;
        }
        let Some(tag_end) = after.find('>') else { break };
        let open_tag = &after[..tag_end];
        let self_closing = open_tag.trim_end().ends_with('/');
        let body_start = &after[tag_end + 1..];
        let (block_body, next_rest) = if self_closing {
            ("", body_start)
        } else if let Some(close) = body_start.find("</bookmark>") {
            (&body_start[..close], &body_start[close + "</bookmark>".len()..])
        } else {
            ("", body_start)
        };
        rest = next_rest;

        if block_body.contains("<bookmark:private") {
            continue;
        }
        let Some(href_raw) = extract_xml_attr(open_tag, "href") else { continue };
        let href = decode_xml_entities(href_raw);
        if !href.starts_with("file://") {
            continue;
        }
        let Ok(parsed_url) = url::Url::parse(&href) else { continue };
        let Ok(path) = parsed_url.to_file_path() else { continue };

        let modified = extract_xml_attr(open_tag, "modified").and_then(parse_iso_secs).unwrap_or(0);
        let visited = extract_xml_attr(open_tag, "visited").and_then(parse_iso_secs).unwrap_or(0);
        let added = extract_xml_attr(open_tag, "added").and_then(parse_iso_secs).unwrap_or(0);
        let ts = visited.max(modified).max(added);
        results.push((path, ts));
    }
    results.sort_by(|a, b| b.1.cmp(&a.1));
    results
}

fn extract_xml_attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let bytes = tag.as_bytes();
    let needle = attr.as_bytes();
    let mut i = 0;
    while i + needle.len() < bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            let boundary_ok = i == 0 || bytes[i - 1].is_ascii_whitespace();
            if boundary_ok {
                let mut j = i + needle.len();
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'=' {
                    j += 1;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                        let quote = bytes[j];
                        let val_start = j + 1;
                        if let Some(rel_end) = bytes[val_start..].iter().position(|&b| b == quote) {
                            return Some(&tag[val_start..val_start + rel_end]);
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn decode_xml_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let entity = &after[..semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => entity[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn parse_iso_secs(raw: &str) -> Option<i64> {
    raw.trim().parse::<jiff::Timestamp>().ok().map(|t| t.as_second())
}

/// Strictly checks that a canonical path lies inside `canon_home`, has no
/// hidden (`.`-prefixed) components, is not a browser partial/temp download,
/// and is not an executable/launcher extension.
pub fn is_allowed_in_home(canon_path: &Path, canon_home: &Path) -> bool {
    if !canon_path.is_absolute() || !canon_home.is_absolute() {
        return false;
    }
    if canon_path == canon_home || !canon_path.starts_with(canon_home) {
        return false;
    }
    let Ok(rel) = canon_path.strip_prefix(canon_home) else {
        return false;
    };
    let mut saw_normal = false;
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                saw_normal = true;
                let s = seg.to_string_lossy();
                if s.is_empty() || s.starts_with('.') {
                    return false;
                }
            }
            _ => return false,
        }
    }
    if !saw_normal {
        return false;
    }
    let Some(name) = canon_path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if is_blocked_extension(name) {
        return false;
    }
    true
}

fn is_blocked_extension(name: &str) -> bool {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some(
            "part"
                | "crdownload"
                | "tmp"
                | "opdownload"
                | "download"
                | "desktop"
                | "appimage"
                | "sh"
                | "run"
                | "bin"
                | "exe"
                | "msi"
        )
    )
}

/// Maps a filename to a lightweight Freedesktop symbolic icon name.
pub fn icon_for_name(name: &str) -> &'static str {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "avif" | "bmp" | "heic" | "ico") => "image-x-generic-symbolic",
        Some("pdf" | "djvu" | "epub") => "x-office-document-symbolic",
        Some("xls" | "xlsx" | "ods" | "csv" | "tsv") => "x-office-spreadsheet-symbolic",
        Some("ppt" | "pptx" | "odp") => "x-office-presentation-symbolic",
        Some("mp3" | "flac" | "ogg" | "wav" | "m4a" | "opus" | "aac") => "audio-x-generic-symbolic",
        Some("mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v") => "video-x-generic-symbolic",
        Some("zip" | "tar" | "gz" | "xz" | "zst" | "7z" | "rar" | "bz2" | "tgz") => "package-x-generic-symbolic",
        _ => "text-x-generic-symbolic",
    }
}

/// Compact relative age label for a file row (`<1m`, `14m`, `3h`, `2d`, or `YYYY-MM-DD`).
pub fn format_age(timestamp: i64, now_sec: i64) -> String {
    if timestamp <= 0 {
        return String::new();
    }
    let delta = now_sec.saturating_sub(timestamp);
    if delta < 60 {
        "<1m".into()
    } else if delta < 3600 {
        format!("{}m", delta / 60)
    } else if delta < 86_400 {
        format!("{}h", delta / 3600)
    } else if delta < 86_400 * 14 {
        format!("{}d", delta / 86_400)
    } else {
        jiff::Timestamp::from_second(timestamp)
            .map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::system()).date().to_string())
            .unwrap_or_default()
    }
}

fn folder_label(path: &Path, home: &Path) -> String {
    path.parent()
        .and_then(|p| if p == home { Some("~".to_string()) } else { p.file_name().map(|n| n.to_string_lossy().into_owned()) })
        .unwrap_or_default()
}

fn make_item(canon_path: &Path, canon_home: &Path, timestamp: i64) -> Option<RecentFile> {
    let name = canon_path.file_name()?.to_string_lossy().into_owned();
    let path = canon_path.to_string_lossy().into_owned();
    let folder = folder_label(canon_path, canon_home);
    let icon = icon_for_name(&name);
    Some(RecentFile { name, path, folder, timestamp, icon })
}

fn system_time_secs(t: SystemTime) -> Option<i64> {
    t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs() as i64)
}

fn read_bounded(path: &Path, max_bytes: u64) -> Result<String, std::io::Error> {
    let file = fs::File::open(path)?;
    let mut buf = String::new();
    file.take(max_bytes).read_to_string(&mut buf)?;
    Ok(buf)
}

/// Scans built-in XDG sources natively using direct `std::fs` calls.
pub fn scan_native(prefs: &RecentFilesPrefs, home: &Path) -> ScanReport {
    let started = Instant::now();
    let mut report = ScanReport::default();
    if !prefs.any_source() {
        return report;
    }
    let Ok(canon_home) = fs::canonicalize(home) else {
        tracing::warn!("recent_files: cannot canonicalize home directory");
        return report;
    };
    let home_dev = fs::metadata(&canon_home).map(|m| m.dev()).ok();

    let user_dirs_content = read_bounded(&canon_home.join(".config/user-dirs.dirs"), 32 * 1024).unwrap_or_default();
    let user_dirs = parse_user_dirs(&user_dirs_content, &canon_home);

    let mut by_path: HashMap<PathBuf, i64> = HashMap::new();
    let mut record = |canon: PathBuf, ts: i64| {
        by_path.entry(canon).and_modify(|old| *old = (*old).max(ts)).or_insert(ts);
    };

    if prefs.recently_used {
        let xbel_path = canon_home.join(".local/share/recently-used.xbel");
        match read_bounded(&xbel_path, MAX_XBEL_BYTES) {
            Ok(xml) => {
                let parsed = parse_xbel(&xml);
                report.xbel_count = parsed.len();
                report.sources_checked.push("recently-used.xbel".into());
                let mut kept = 0usize;
                for (candidate, ts) in parsed.into_iter().take(MAX_XBEL_CANDIDATES) {
                    if started.elapsed() > SCAN_TIMEOUT {
                        tracing::warn!("recent_files: scan budget exceeded while verifying XBEL entries");
                        break;
                    }
                    // Lexical pre-filter before hitting `stat` (avoids hanging on non-home mounts).
                    if !is_allowed_in_home(&candidate, &canon_home) {
                        continue;
                    }
                    let Ok(meta) = fs::symlink_metadata(&candidate) else { continue };
                    if meta.file_type().is_symlink() || !meta.is_file() {
                        continue;
                    }
                    if home_dev.is_some_and(|d| meta.dev() != d) {
                        continue;
                    }
                    let Ok(canon) = fs::canonicalize(&candidate) else { continue };
                    if !is_allowed_in_home(&canon, &canon_home) {
                        continue;
                    }
                    record(canon, ts);
                    kept += 1;
                    if kept >= prefs.display_limit() * 2 {
                        break;
                    }
                }
            }
            Err(err) if err.kind() == ErrorKind::PermissionDenied => {
                report.permission_denied = true;
                tracing::warn!("recent_files: permission denied reading recently-used.xbel");
            }
            Err(err) if err.kind() != ErrorKind::NotFound => {
                tracing::warn!("recent_files: failed reading recently-used.xbel: {err}");
            }
            Err(_) => {}
        }
    }

    let mut folders: Vec<PathBuf> = Vec::new();
    if prefs.downloads {
        folders.push(user_dirs.downloads.clone());
    }
    if prefs.pictures {
        let shots = user_dirs.pictures.join("Screenshots");
        if shots.is_dir() {
            folders.push(shots);
        }
        folders.push(user_dirs.pictures.clone());
    }
    if prefs.documents {
        folders.push(user_dirs.documents.clone());
    }
    if prefs.desktop {
        folders.push(user_dirs.desktop.clone());
    }

    for folder in folders {
        if started.elapsed() > SCAN_TIMEOUT {
            tracing::warn!("recent_files: scan budget exceeded");
            break;
        }
        let Ok(canon_dir) = fs::canonicalize(&folder) else { continue };
        if !canon_dir.starts_with(&canon_home) || canon_dir == canon_home {
            continue;
        }
        let entries = match fs::read_dir(&canon_dir) {
            Ok(iter) => iter,
            Err(err) if err.kind() == ErrorKind::PermissionDenied => {
                report.permission_denied = true;
                tracing::warn!("recent_files: permission denied reading user folder");
                continue;
            }
            Err(_) => continue,
        };
        report.sources_checked.push(folder_label(&canon_dir.join("x"), &canon_home));
        for entry in entries.take(MAX_ENTRIES_PER_DIR).flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            if home_dev.is_some_and(|d| meta.dev() != d) {
                continue;
            }
            let Ok(canon) = fs::canonicalize(&path) else { continue };
            if !is_allowed_in_home(&canon, &canon_home) {
                continue;
            }
            let mtime = meta.modified().ok().and_then(system_time_secs).unwrap_or(0);
            let btime = meta.created().ok().and_then(system_time_secs).unwrap_or(0);
            record(canon, mtime.max(btime));
        }
    }

    let mut items: Vec<RecentFile> = by_path
        .into_iter()
        .filter_map(|(path, ts)| make_item(&path, &canon_home, ts))
        .collect();
    items.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| a.name.cmp(&b.name)));
    items.truncate(prefs.display_limit());
    tracing::debug!(
        elapsed_ms = started.elapsed().as_millis() as u64,
        sources = report.sources_checked.len(),
        xbel = report.xbel_count,
        kept = items.len(),
        "recent_files: native scan complete"
    );
    report.items = items;
    report
}

/// Parses the NUL-delimited (`\0`) output of the batched Flatpak host probe.
/// Returns `(folder_items, parsed_xbel_entries, host_home)`.
pub fn parse_flatpak_probe(stdout: &[u8], limit: usize) -> (Vec<RecentFile>, Vec<(PathBuf, i64)>, Option<PathBuf>) {
    let tokens: Vec<&[u8]> = stdout.split(|&b| b == 0).collect();
    let mut home: Option<PathBuf> = None;
    let mut raw_files: Vec<(PathBuf, i64)> = Vec::new();
    let mut xbel_entries: Vec<(PathBuf, i64)> = Vec::new();

    let mut i = 0;
    while i < tokens.len() {
        match tokens[i] {
            b"HOME" if i + 1 < tokens.len() => {
                let s = String::from_utf8_lossy(tokens[i + 1]);
                if !s.is_empty() {
                    home = Some(PathBuf::from(s.as_ref()));
                }
                i += 2;
            }
            b"F" if i + 3 < tokens.len() => {
                let btime = parse_find_epoch(tokens[i + 1]);
                let mtime = parse_find_epoch(tokens[i + 2]);
                let path_str = String::from_utf8_lossy(tokens[i + 3]);
                if !path_str.is_empty() {
                    raw_files.push((PathBuf::from(path_str.as_ref()), mtime.max(btime)));
                }
                i += 4;
            }
            b"XBEL" if i + 1 < tokens.len() => {
                let xml = String::from_utf8_lossy(tokens[i + 1]);
                xbel_entries = parse_xbel(&xml);
                i += 2;
            }
            _ => i += 1,
        }
    }

    let Some(home_path) = home.clone() else {
        return (Vec::new(), xbel_entries, None);
    };

    let mut by_path: HashMap<PathBuf, i64> = HashMap::new();
    for (path, ts) in raw_files {
        if is_allowed_in_home(&path, &home_path) {
            by_path.entry(path).and_modify(|old| *old = (*old).max(ts)).or_insert(ts);
        }
    }
    let mut items: Vec<RecentFile> = by_path
        .into_iter()
        .filter_map(|(path, ts)| make_item(&path, &home_path, ts))
        .collect();
    items.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| a.name.cmp(&b.name)));
    items.truncate(limit);
    (items, xbel_entries, Some(home_path))
}

fn parse_find_epoch(token: &[u8]) -> i64 {
    let s = String::from_utf8_lossy(token);
    s.trim()
        .split('.')
        .next()
        .and_then(|whole| whole.parse::<i64>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(0)
}

/// Single batched read-only host probe for Flatpak builds: resolves host `$HOME`
/// and localized XDG user directories, runs shallow `-xdev` `find` with NUL
/// separators, and emits up to 4 MB of `recently-used.xbel`. No user-supplied
/// paths are ever interpolated into shell syntax.
const FLATPAK_PROBE_SCRIPT: &str = r#"
printf 'HOME\0%s\0' "$HOME"
scan_dir() {
    [ -d "$1" ] || return 0
    find "$1" -maxdepth 1 -xdev -type f ! -name '.*' -printf 'F\0%B@\0%T@\0%p\0' 2>/dev/null | head -z -n 8000
}
xdg_dir() {
    d=""
    if command -v xdg-user-dir >/dev/null 2>&1; then
        d="$(xdg-user-dir "$1" 2>/dev/null)"
    fi
    if [ -z "$d" ] || [ "$d" = "$HOME" ]; then
        d="$HOME/$2"
    fi
    printf '%s' "$d"
}
for src in "$@"; do
    case "$src" in
        downloads) scan_dir "$(xdg_dir DOWNLOAD Downloads)" ;;
        pictures)
            p="$(xdg_dir PICTURES Pictures)"
            scan_dir "$p/Screenshots"
            scan_dir "$p"
            ;;
        documents) scan_dir "$(xdg_dir DOCUMENTS Documents)" ;;
        desktop) scan_dir "$(xdg_dir DESKTOP Desktop)" ;;
        xbel)
            xf="$HOME/.local/share/recently-used.xbel"
            if [ -f "$xf" ]; then
                printf 'XBEL\0'
                head -c 4194304 "$xf" 2>/dev/null
                printf '\0'
            fi
            ;;
    esac
done
"#;

const FLATPAK_VERIFY_SCRIPT: &str = r#"
for p in "$@"; do
    if [ -f "$p" ] && [ ! -L "$p" ]; then
        rp="$(readlink -f -- "$p" 2>/dev/null)"
        [ -n "$rp" ] && printf '%s\0%s\0' "$p" "$rp"
    fi
done
"#;

async fn scan_flatpak(prefs: &RecentFilesPrefs) -> ScanReport {
    let mut report = ScanReport::default();
    if !prefs.any_source() {
        return report;
    }
    let mut flags: Vec<&str> = Vec::new();
    if prefs.downloads {
        flags.push("downloads");
        report.sources_checked.push("Downloads".into());
    }
    if prefs.pictures {
        flags.push("pictures");
        report.sources_checked.push("Pictures".into());
    }
    if prefs.documents {
        flags.push("documents");
        report.sources_checked.push("Documents".into());
    }
    if prefs.desktop {
        flags.push("desktop");
        report.sources_checked.push("Desktop".into());
    }
    if prefs.recently_used {
        flags.push("xbel");
        report.sources_checked.push("recently-used.xbel".into());
    }

    let mut cmd = crate::host::command("sh");
    cmd.arg("-c").arg(FLATPAK_PROBE_SCRIPT).arg("--").args(&flags).kill_on_drop(true);
    let Ok(Ok(out)) = tokio::time::timeout(SCAN_TIMEOUT, cmd.output()).await else {
        tracing::warn!("recent_files: Flatpak host probe timed out or failed");
        return report;
    };
    let (folder_items, xbel_entries, Some(home_path)) = parse_flatpak_probe(&out.stdout, prefs.display_limit() * 2) else {
        return report;
    };
    report.xbel_count = xbel_entries.len();

    let mut by_path: HashMap<PathBuf, i64> = HashMap::new();
    for item in folder_items {
        let p = PathBuf::from(&item.path);
        by_path.entry(p).and_modify(|old| *old = (*old).max(item.timestamp)).or_insert(item.timestamp);
    }

    // Verify top in-home XBEL candidates on the host using positional args (never interpolated).
    let xbel_candidates: Vec<(PathBuf, i64)> = xbel_entries
        .into_iter()
        .filter(|(p, _)| is_allowed_in_home(p, &home_path))
        .take(32)
        .collect();
    if !xbel_candidates.is_empty() {
        let mut verify = crate::host::command("sh");
        verify.arg("-c").arg(FLATPAK_VERIFY_SCRIPT).arg("--");
        for (p, _) in &xbel_candidates {
            verify.arg(p.as_os_str());
        }
        verify.kill_on_drop(true);
        if let Ok(Ok(vout)) = tokio::time::timeout(SCAN_TIMEOUT, verify.output()).await {
            let ts_map: HashMap<&Path, i64> = xbel_candidates.iter().map(|(p, ts)| (p.as_path(), *ts)).collect();
            let parts: Vec<&[u8]> = vout.stdout.split(|&b| b == 0).collect();
            let mut idx = 0;
            while idx + 1 < parts.len() {
                let orig = PathBuf::from(String::from_utf8_lossy(parts[idx]).as_ref());
                let real = PathBuf::from(String::from_utf8_lossy(parts[idx + 1]).as_ref());
                if is_allowed_in_home(&real, &home_path) {
                    if let Some(&ts) = ts_map.get(orig.as_path()) {
                        by_path.entry(real).and_modify(|old| *old = (*old).max(ts)).or_insert(ts);
                    }
                }
                idx += 2;
            }
        }
    }

    let mut items: Vec<RecentFile> = by_path
        .into_iter()
        .filter_map(|(path, ts)| make_item(&path, &home_path, ts))
        .collect();
    items.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| a.name.cmp(&b.name)));
    items.truncate(prefs.display_limit());
    report.items = items;
    report
}

/// Async entry point called by Orbit's popup/widgets when the card is visible.
pub async fn scan(prefs: RecentFilesPrefs) -> Vec<RecentFile> {
    if !prefs.any_source() {
        return Vec::new();
    }
    if crate::host::in_flatpak() {
        return scan_flatpak(&prefs).await.items;
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    match tokio::time::timeout(SCAN_TIMEOUT + Duration::from_millis(500), tokio::task::spawn_blocking(move || scan_native(&prefs, &home))).await {
        Ok(Ok(report)) => report.items,
        Ok(Err(err)) => {
            tracing::warn!("recent_files: scan task panicked: {err}");
            Vec::new()
        }
        Err(_) => {
            tracing::warn!("recent_files: scan timed out");
            Vec::new()
        }
    }
}

/// Opens a file with the desktop's default handler. Returns `false` if the file
/// is missing or invalid so the caller can trigger a refresh.
pub fn open_file(path: &str) -> bool {
    if !path.starts_with('/') {
        return false;
    }
    let p = Path::new(path);
    if !crate::host::in_flatpak() && !p.is_file() {
        tracing::info!("recent_files: file no longer exists on click");
        return false;
    }
    crate::host::spawn("xdg-open", &[path]);
    true
}

/// Opens the containing folder of `path` in the default file manager.
pub fn open_folder(path: &str) -> bool {
    if !path.starts_with('/') {
        return false;
    }
    let Some(parent) = Path::new(path).parent().and_then(|p| p.to_str()) else {
        return false;
    };
    if !parent.starts_with('/') {
        return false;
    }
    if !crate::host::in_flatpak() && !Path::new(parent).is_dir() {
        return false;
    }
    crate::host::spawn("xdg-open", &[parent]);
    true
}

/// Diagnostic line for `cosmic-ext-applet-orbit --check`.
pub async fn check_status(prefs: &RecentFilesPrefs) -> Result<String, String> {
    let report = if crate::host::in_flatpak() {
        scan_flatpak(prefs).await
    } else {
        let home = std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| "HOME is not set".to_string())?;
        let p = prefs.clone();
        tokio::task::spawn_blocking(move || scan_native(&p, &home))
            .await
            .map_err(|e| e.to_string())?
    };
    if report.permission_denied {
        return Err("permission denied reading one or more user sources".into());
    }
    if report.sources_checked.is_empty() {
        return Err("no readable user folders or recently-used.xbel found".into());
    }
    Ok(format!(
        "{} item(s) from {} ({} XBEL entries)",
        report.items.len(),
        report.sources_checked.join(", "),
        report.xbel_count
    ))
}

/// Synthetic preview items for `ORBIT_PREVIEW` (never touches real user disk).
pub fn preview() -> Vec<RecentFile> {
    let now = jiff::Timestamp::now().as_second();
    vec![
        RecentFile {
            name: "Screenshot_2026-12-07.png".into(),
            path: "/home/preview/Pictures/Screenshots/Screenshot_2026-12-07.png".into(),
            folder: "Screenshots".into(),
            timestamp: now - 120,
            icon: icon_for_name("Screenshot_2026-12-07.png"),
        },
        RecentFile {
            name: "December_Invoice.pdf".into(),
            path: "/home/preview/Downloads/December_Invoice.pdf".into(),
            folder: "Downloads".into(),
            timestamp: now - 1_500,
            icon: icon_for_name("December_Invoice.pdf"),
        },
        RecentFile {
            name: "Trip_Notes.md".into(),
            path: "/home/preview/Documents/Trip_Notes.md".into(),
            folder: "Documents".into(),
            timestamp: now - 7_200,
            icon: icon_for_name("Trip_Notes.md"),
        },
        RecentFile {
            name: "Budget_2026.xlsx".into(),
            path: "/home/preview/Documents/Budget_2026.xlsx".into(),
            folder: "Documents".into(),
            timestamp: now - 90_000,
            icon: icon_for_name("Budget_2026.xlsx"),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn parses_localized_user_dirs_with_fallbacks() {
        let home = Path::new("/home/daniel");
        let cfg = r#"
# Comment line
XDG_DOWNLOAD_DIR="$HOME/Letöltések"
XDG_PICTURES_DIR="$HOME/Képek"
XDG_DESKTOP_DIR="$HOME/Asztal"
"#;
        let dirs = parse_user_dirs(cfg, home);
        assert_eq!(dirs.downloads, PathBuf::from("/home/daniel/Letöltések"));
        assert_eq!(dirs.pictures, PathBuf::from("/home/daniel/Képek"));
        assert_eq!(dirs.documents, PathBuf::from("/home/daniel/Documents"));
        assert_eq!(dirs.desktop, PathBuf::from("/home/daniel/Asztal"));
    }

    #[test]
    fn parses_xbel_entities_skips_private_and_remote_sorts_newest() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<xbel version="1.0" xmlns:bookmark="http://www.freedesktop.org/standards/desktop-bookmarks">
  <bookmark href="file:///home/daniel/Downloads/A%20%26%20B.pdf" added="2026-12-01T10:00:00Z" modified="2026-12-05T10:00:00Z" visited="2026-12-06T08:00:00Z">
    <info><metadata owner="http://freedesktop.org"/></info>
  </bookmark>
  <bookmark href="file:///home/daniel/Downloads/secret.pdf" modified="2026-12-07T09:00:00Z" visited="2026-12-07T09:00:00Z">
    <info><metadata owner="http://freedesktop.org"><bookmark:private/></metadata></info>
  </bookmark>
  <bookmark href="smb://nas.local/share/movie.mkv" modified="2026-12-07T10:00:00Z" visited="2026-12-07T10:00:00Z"/>
  <bookmark href="file:///home/daniel/Documents/Tom&apos;s%20Plan.md" modified="2026-12-07T09:30:00Z" visited="2026-12-06T09:00:00Z"/>
</xbel>"#;
        let entries = parse_xbel(xml);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, PathBuf::from("/home/daniel/Documents/Tom's Plan.md"));
        assert_eq!(entries[1].0, PathBuf::from("/home/daniel/Downloads/A & B.pdf"));
        assert!(entries[0].1 > entries[1].1);
    }

    #[test]
    fn enforces_home_containment_and_filters_hidden_temp_and_executables() {
        let home = Path::new("/home/alice");
        assert!(is_allowed_in_home(Path::new("/home/alice/Downloads/report.pdf"), home));
        assert!(is_allowed_in_home(Path::new("/home/alice/Pictures/Screenshots/shot.png"), home));

        // Outside home & prefix confusion
        assert!(!is_allowed_in_home(Path::new("/etc/passwd"), home));
        assert!(!is_allowed_in_home(Path::new("/home/alice2/Downloads/file.pdf"), home));
        assert!(!is_allowed_in_home(Path::new("/home/alice"), home));

        // Hidden dotfiles / sensitive dirs
        assert!(!is_allowed_in_home(Path::new("/home/alice/.ssh/id_ed25519"), home));
        assert!(!is_allowed_in_home(Path::new("/home/alice/.config/orbit/secret.txt"), home));
        assert!(!is_allowed_in_home(Path::new("/home/alice/Downloads/.hidden.pdf"), home));

        // Partial browser downloads
        assert!(!is_allowed_in_home(Path::new("/home/alice/Downloads/iso.part"), home));
        assert!(!is_allowed_in_home(Path::new("/home/alice/Downloads/doc.crdownload"), home));
        assert!(!is_allowed_in_home(Path::new("/home/alice/Downloads/work.tmp"), home));

        // Executable / launcher extensions
        assert!(!is_allowed_in_home(Path::new("/home/alice/Downloads/app.AppImage"), home));
        assert!(!is_allowed_in_home(Path::new("/home/alice/Downloads/run.sh"), home));
        assert!(!is_allowed_in_home(Path::new("/home/alice/Desktop/evil.desktop"), home));
    }

    #[test]
    fn scan_native_merges_dedups_skips_symlinks_and_caps_limit() {
        let root = std::env::temp_dir().join(format!("orbit-recent-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let home = root.join("home");
        let outside = root.join("outside.txt");
        fs::create_dir_all(home.join("Downloads/nested")).unwrap();
        fs::create_dir_all(home.join("Pictures/Screenshots")).unwrap();
        fs::create_dir_all(home.join(".local/share")).unwrap();

        fs::write(&outside, "secret").unwrap();
        fs::write(home.join("Downloads/invoice.pdf"), "pdf").unwrap();
        fs::write(home.join("Downloads/.hidden.txt"), "hidden").unwrap();
        fs::write(home.join("Downloads/temp.crdownload"), "partial").unwrap();
        fs::write(home.join("Downloads/nested/deep.txt"), "too deep").unwrap();
        fs::write(home.join("Pictures/Screenshots/shot.png"), "png").unwrap();
        symlink(&outside, home.join("Downloads/escape.txt")).unwrap();

        // XBEL references both invoice.pdf (duplicate, newer timestamp) and outside.txt (must reject)
        let canon_home = fs::canonicalize(&home).unwrap();
        let invoice_url = url::Url::from_file_path(canon_home.join("Downloads/invoice.pdf")).unwrap();
        let outside_url = url::Url::from_file_path(fs::canonicalize(&outside).unwrap()).unwrap();
        let xbel = format!(
            r#"<xbel version="1.0"><bookmark href="{invoice_url}" visited="2099-01-01T00:00:00Z"/><bookmark href="{outside_url}" visited="2099-01-02T00:00:00Z"/></xbel>"#
        );
        fs::write(home.join(".local/share/recently-used.xbel"), xbel).unwrap();

        let prefs = RecentFilesPrefs {
            recently_used: true,
            downloads: true,
            pictures: true,
            documents: false,
            desktop: false,
            limit: 8,
        };
        let report = scan_native(&prefs, &home);
        let names: Vec<&str> = report.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["invoice.pdf", "shot.png"]);
        assert_eq!(report.items[0].folder, "Downloads");
        assert_eq!(report.items[1].folder, "Screenshots");
        assert_eq!(report.items[0].icon, "x-office-document-symbolic");
        assert_eq!(report.items[1].icon, "image-x-generic-symbolic");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parses_nul_delimited_flatpak_probe_safely() {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"HOME\0/home/daniel\0");
        buf.extend_from_slice(b"F\0-1.-000000010\01796638500.5\0/home/daniel/Downloads/Line1\nLine2.pdf\0");
        buf.extend_from_slice(b"F\01796639000.0\01796638000.0\0/home/daniel/Pictures/Screenshots/shot.png\0");
        buf.extend_from_slice(b"F\01796639999.0\01796639999.0\0/etc/passwd\0");
        buf.extend_from_slice(b"XBEL\0<xbel><bookmark href=\"file:///home/daniel/Documents/notes.md\" visited=\"2026-12-07T08:00:00Z\"/></xbel>\0");

        let (items, xbel, home) = parse_flatpak_probe(&buf, 8);
        assert_eq!(home, Some(PathBuf::from("/home/daniel")));
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name, "shot.png");
        assert_eq!(items[0].timestamp, 1796639000);
        assert_eq!(items[1].name, "Line1\nLine2.pdf");
        assert_eq!(xbel.len(), 1);
        assert_eq!(xbel[0].0, PathBuf::from("/home/daniel/Documents/notes.md"));
    }

    #[test]
    fn icons_age_and_preview_are_safe() {
        assert_eq!(icon_for_name("photo.WEBP"), "image-x-generic-symbolic");
        assert_eq!(icon_for_name("archive.tar.gz"), "package-x-generic-symbolic");
        assert_eq!(icon_for_name("budget.xlsx"), "x-office-spreadsheet-symbolic");
        assert_eq!(icon_for_name("song.flac"), "audio-x-generic-symbolic");
        assert_eq!(icon_for_name("clip.mkv"), "video-x-generic-symbolic");
        assert_eq!(icon_for_name("readme.txt"), "text-x-generic-symbolic");
        assert_eq!(format_age(1000, 1020), "<1m");
        assert_eq!(format_age(1000, 1900), "15m");
        assert_eq!(format_age(1000, 11_800), "3h");
        assert_eq!(format_age(1000, 1000 + 86_400 * 2), "2d");
        let sample = preview();
        assert!(!sample.is_empty());
        assert!(sample.iter().all(|f| !f.name.is_empty() && !f.folder.is_empty()));
    }
}
