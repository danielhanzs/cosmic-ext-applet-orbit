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
const THUMB_SIZE: (u32, u32) = (260, 120);
const MAX_DIRECT_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_CACHED_THUMB_BYTES: u64 = 4 * 1024 * 1024;

/// Display mode for the Recent Files card.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecentFilesView {
    #[default]
    Grid,
    Rows,
}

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
    /// Visual layout: thumbnail tile grid (`Grid`) or compact file rows (`Rows`).
    pub view: RecentFilesView,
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
            view: RecentFilesView::Grid,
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
    if !path.starts_with('/') || path.contains('\0') {
        return false;
    }
    if !crate::host::in_flatpak() {
        let p = Path::new(path);
        let Ok(meta) = fs::symlink_metadata(p) else {
            tracing::info!("recent_files: file no longer exists on click");
            return false;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            return false;
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from).and_then(|h| fs::canonicalize(h).ok())
            && let Ok(canon) = fs::canonicalize(p)
            && !is_allowed_in_home(&canon, &home)
        {
            return false;
        }
    }
    crate::host::spawn("xdg-open", &[path]);
    true
}

/// Opens the containing folder of `path` in the default file manager.
pub fn open_folder(path: &str) -> bool {
    if !path.starts_with('/') || path.contains('\0') {
        return false;
    }
    let Some(parent) = Path::new(path).parent().and_then(|p| p.to_str()) else {
        return false;
    };
    if !parent.starts_with('/') {
        return false;
    }
    if !crate::host::in_flatpak() {
        let p = Path::new(parent);
        if !p.is_dir() {
            return false;
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from).and_then(|h| fs::canonicalize(h).ok())
            && let Ok(canon) = fs::canonicalize(p)
            && !canon.starts_with(&home)
        {
            return false;
        }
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

/// Computes the lowercase hex RFC 1321 MD5 digest of `data` (used for
/// Freedesktop Thumbnail Managing Standard cache filenames).
pub fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(((data.len() + 8) / 64 + 1) * 64);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    for chunk in msg.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            *word = u32::from_le_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            b = b.wrapping_add(a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]).rotate_left(S[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut hex = String::with_capacity(32);
    for word in [a0, b0, c0, d0] {
        for byte in word.to_le_bytes() {
            use std::fmt::Write;
            let _ = write!(hex, "{byte:02x}");
        }
    }
    hex
}

/// Returns `<md5(file://URI)>.png` per the Freedesktop Thumbnail Managing Standard.
pub fn freedesktop_thumb_name(canon_path: &Path) -> Option<String> {
    let uri = url::Url::from_file_path(canon_path).ok()?;
    Some(format!("{}.png", md5_hex(uri.as_str().as_bytes())))
}

/// True for image extensions that Orbit can decode directly without an external tool.
pub fn is_direct_image(name: &str) -> bool {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    matches!(ext.as_deref(), Some("png" | "jpg" | "jpeg" | "webp"))
}

fn decode_thumb_bytes(bytes: &[u8]) -> Option<image::RgbaImage> {
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(orientation);
    let rgba = img.to_rgba8();
    if rgba.width() == 0 || rgba.height() == 0 {
        return None;
    }
    Some(crate::clipboard::fit(rgba, THUMB_SIZE))
}

fn read_regular_bounded(path: &Path, max_bytes: u64, min_mtime: Option<i64>) -> Option<Vec<u8>> {
    use std::os::unix::fs::OpenOptionsExt;
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() == 0 || meta.len() > max_bytes {
        return None;
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let fmeta = file.metadata().ok()?;
    if !fmeta.is_file() || fmeta.len() == 0 || fmeta.len() > max_bytes {
        return None;
    }
    if let Some(min_ts) = min_mtime {
        let mtime = fmeta.modified().ok().and_then(system_time_secs).unwrap_or(0);
        if mtime < min_ts {
            return None;
        }
    }
    let mut buf = Vec::with_capacity(fmeta.len().min(max_bytes) as usize);
    file.take(max_bytes + 1).read_to_end(&mut buf).ok()?;
    (buf.len() as u64 <= max_bytes).then_some(buf)
}

/// Loads thumbnails natively for `items` `(path, timestamp)`, decoding direct images
/// inside `$HOME` and falling back to Freedesktop cached PNGs in `cache_home/thumbnails`.
pub fn load_thumbs_native(items: &[(String, i64)], home: &Path, cache_home: &Path) -> Vec<((String, i64), image::RgbaImage)> {
    let Ok(canon_home) = fs::canonicalize(home) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (raw_path, ts) in items {
        let p = Path::new(raw_path);
        let Ok(meta) = fs::symlink_metadata(p) else { continue };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Ok(canon) = fs::canonicalize(p) else { continue };
        if !is_allowed_in_home(&canon, &canon_home) {
            continue;
        }
        let mut thumb = None;
        if is_direct_image(raw_path)
            && let Some(bytes) = read_regular_bounded(&canon, MAX_DIRECT_IMAGE_BYTES, None)
        {
            thumb = decode_thumb_bytes(&bytes);
        }
        if thumb.is_none()
            && let Some(thumb_name) = freedesktop_thumb_name(&canon)
        {
            let min_mtime = (*ts > 0).then_some(*ts);
            for dir_name in ["large", "normal"] {
                let candidate = cache_home.join("thumbnails").join(dir_name).join(&thumb_name);
                if let Some(bytes) = read_regular_bounded(&candidate, MAX_CACHED_THUMB_BYTES, min_mtime)
                    && let Some(img) = decode_thumb_bytes(&bytes)
                {
                    thumb = Some(img);
                    break;
                }
            }
        }
        if let Some(img) = thumb {
            out.push(((raw_path.clone(), *ts), img));
        }
    }
    out
}

/// Synthetic RGBA thumbnails matching `ORBIT_PREVIEW` screenshot item(s).
pub fn sample_thumbs_for(items: &[RecentFile]) -> Vec<((String, i64), image::RgbaImage)> {
    let Some(first) = items.first() else {
        return Vec::new();
    };
    let Some((_, img)) = crate::clipboard::sample_thumbs().into_iter().next() else {
        return Vec::new();
    };
    vec![((first.path.clone(), first.timestamp), crate::clipboard::fit(img, THUMB_SIZE))]
}

fn decode_base64(input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for &b in input {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

const FLATPAK_THUMB_SCRIPT: &str = r#"
cache_base="${XDG_CACHE_HOME:-$HOME/.cache}/thumbnails"
while [ "$#" -ge 5 ]; do
    idx="$1"; is_img="$2"; p="$3"; ts="$4"; tname="$5"
    shift 5
    [ -f "$p" ] && [ ! -L "$p" ] || continue
    rp="$(readlink -f -- "$p" 2>/dev/null)" || continue
    case "$rp" in "$HOME"/*) ;; *) continue ;; esac
    src=""
    if [ "$is_img" = "1" ]; then
        sz="$(wc -c < "$rp" 2>/dev/null)"
        if [ -n "$sz" ] && [ "$sz" -gt 0 ] && [ "$sz" -le 16777216 ]; then
            src="$rp"
        fi
    fi
    if [ -z "$src" ] && [ -n "$tname" ]; then
        for sub in large normal; do
            tf="$cache_base/$sub/$tname"
            [ -f "$tf" ] && [ ! -L "$tf" ] || continue
            sz="$(wc -c < "$tf" 2>/dev/null)"
            [ -n "$sz" ] && [ "$sz" -gt 0 ] && [ "$sz" -le 4194304 ] || continue
            if [ "$ts" -gt 0 ] 2>/dev/null; then
                mt="$(stat -c %Y -- "$tf" 2>/dev/null)"
                [ -n "$mt" ] && [ "$mt" -ge "$ts" ] 2>/dev/null || continue
            fi
            src="$tf"
            break
        done
    fi
    if [ -n "$src" ]; then
        printf 'T\0%s\0' "$idx"
        head -c 16777216 -- "$src" 2>/dev/null | base64 | tr -d '\n'
        printf '\0'
    fi
done
"#;

/// Parses NUL-delimited `T\0<idx>\0<base64>\0` records emitted by `FLATPAK_THUMB_SCRIPT`.
pub fn parse_flatpak_thumbs(stdout: &[u8], items: &[(String, i64)]) -> Vec<((String, i64), image::RgbaImage)> {
    let tokens: Vec<&[u8]> = stdout.split(|&b| b == 0).collect();
    let mut seen = vec![false; items.len()];
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 < tokens.len() {
        if tokens[i] == b"T" {
            if let Ok(idx_str) = std::str::from_utf8(tokens[i + 1])
                && let Ok(idx) = idx_str.parse::<usize>()
                && let Some(item) = items.get(idx)
                && !seen[idx]
            {
                seen[idx] = true;
                if let Some(bytes) = decode_base64(tokens[i + 2])
                    && let Some(img) = decode_thumb_bytes(&bytes)
                {
                    out.push((item.clone(), img));
                }
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    out
}

async fn load_thumbs_flatpak(items: &[(String, i64)]) -> Vec<((String, i64), image::RgbaImage)> {
    let mut cmd = crate::host::command("sh");
    cmd.arg("-c").arg(FLATPAK_THUMB_SCRIPT).arg("--");
    for (idx, (path, ts)) in items.iter().enumerate() {
        let is_img = if is_direct_image(path) { "1" } else { "0" };
        let thumb_name = freedesktop_thumb_name(Path::new(path)).unwrap_or_default();
        cmd.arg(idx.to_string())
            .arg(is_img)
            .arg(path)
            .arg(ts.to_string())
            .arg(thumb_name);
    }
    cmd.kill_on_drop(true);
    let Ok(Ok(out)) = tokio::time::timeout(SCAN_TIMEOUT * 2, cmd.output()).await else {
        tracing::warn!("recent_files: Flatpak thumbnail probe timed out or failed");
        return Vec::new();
    };
    parse_flatpak_thumbs(&out.stdout, items)
}

/// Async entry point loading thumbnails for `(path, timestamp)` entries in native or Flatpak mode.
pub async fn load_thumbs(items: Vec<(String, i64)>) -> Vec<((String, i64), image::RgbaImage)> {
    if items.is_empty() {
        return Vec::new();
    }
    if crate::host::in_flatpak() {
        return load_thumbs_flatpak(&items).await;
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let cache_home = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".cache"));
    match tokio::time::timeout(
        SCAN_TIMEOUT * 2,
        tokio::task::spawn_blocking(move || load_thumbs_native(&items, &home, &cache_home)),
    )
    .await
    {
        Ok(Ok(thumbs)) => thumbs,
        Ok(Err(err)) => {
            tracing::warn!("recent_files: thumbnail task panicked: {err}");
            Vec::new()
        }
        Err(_) => {
            tracing::warn!("recent_files: thumbnail task timed out");
            Vec::new()
        }
    }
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
            ..Default::default()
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

    #[test]
    fn md5_hex_and_freedesktop_thumb_name_match_spec() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        let pdf = Path::new("/home/daniel/Downloads/A & B.pdf");
        let expected_uri = b"file:///home/daniel/Downloads/A%20&%20B.pdf";
        assert_eq!(
            freedesktop_thumb_name(pdf),
            Some(format!("{}.png", md5_hex(expected_uri)))
        );
    }

    #[test]
    fn load_thumbs_native_decodes_images_respects_cache_and_rejects_unsafe_paths() {
        let root = std::env::temp_dir().join(format!("orbit-recent-thumbs-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let home = root.join("home");
        let cache = root.join("cache");
        let outside = root.join("outside.png");
        fs::create_dir_all(home.join("Pictures")).unwrap();
        fs::create_dir_all(home.join("Downloads")).unwrap();
        fs::create_dir_all(cache.join("thumbnails/normal")).unwrap();
        fs::create_dir_all(cache.join("thumbnails/large")).unwrap();

        let write_png = |path: &Path, w: u32, h: u32| {
            let img = image::RgbaImage::from_pixel(w, h, image::Rgba([20, 120, 220, 255]));
            let mut bytes = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
            fs::write(path, bytes).unwrap();
        };

        let shot = home.join("Pictures/shot.png");
        write_png(&shot, 400, 300);

        let broken = home.join("Pictures/broken.png");
        fs::write(&broken, b"not a valid png").unwrap();

        write_png(&outside, 100, 100);
        let link = home.join("Pictures/link.png");
        symlink(&outside, &link).unwrap();

        let pdf = home.join("Downloads/doc.pdf");
        fs::write(&pdf, b"%PDF-1.4").unwrap();
        let pdf_canon = fs::canonicalize(&pdf).unwrap();
        let pdf_thumb = cache.join("thumbnails/normal").join(freedesktop_thumb_name(&pdf_canon).unwrap());
        write_png(&pdf_thumb, 128, 128);

        let stale_pdf = home.join("Downloads/stale.pdf");
        fs::write(&stale_pdf, b"%PDF-1.4").unwrap();
        let stale_canon = fs::canonicalize(&stale_pdf).unwrap();
        let stale_thumb = cache.join("thumbnails/large").join(freedesktop_thumb_name(&stale_canon).unwrap());
        write_png(&stale_thumb, 128, 128);

        let now = jiff::Timestamp::now().as_second();
        let shot_canon = fs::canonicalize(&shot).unwrap();
        let broken_canon = fs::canonicalize(&broken).unwrap();
        let items = vec![
            (shot_canon.to_string_lossy().into_owned(), now),
            (broken_canon.to_string_lossy().into_owned(), now),
            (link.to_string_lossy().into_owned(), now),
            (outside.to_string_lossy().into_owned(), now),
            (pdf_canon.to_string_lossy().into_owned(), now - 60),
            (stale_canon.to_string_lossy().into_owned(), now + 3600),
        ];

        let loaded = load_thumbs_native(&items, &home, &cache);
        let keys: Vec<&str> = loaded.iter().map(|((p, _), _)| p.as_str()).collect();
        assert_eq!(keys.len(), 2);
        assert!(keys.contains(&shot_canon.to_string_lossy().as_ref()));
        assert!(keys.contains(&pdf_canon.to_string_lossy().as_ref()));
        for (_, img) in &loaded {
            assert!(img.width() <= 260 && img.height() <= 120);
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sample_thumbs_matches_preview_screenshot() {
        let items = preview();
        let thumbs = sample_thumbs_for(&items);
        assert_eq!(thumbs.len(), 1);
        assert_eq!(thumbs[0].0, (items[0].path.clone(), items[0].timestamp));
        assert!(thumbs[0].1.width() <= 260 && thumbs[0].1.height() <= 120);
    }

    #[test]
    fn parses_flatpak_thumbs_safely() {
        let img = image::RgbaImage::from_pixel(320, 200, image::Rgba([80, 160, 240, 255]));
        let mut png_bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png).unwrap();
        const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut b64 = String::new();
        for chunk in png_bytes.chunks(3) {
            let b0 = chunk[0] as usize;
            let b1 = *chunk.get(1).unwrap_or(&0) as usize;
            let b2 = *chunk.get(2).unwrap_or(&0) as usize;
            let n = (b0 << 16) | (b1 << 8) | b2;
            b64.push(B64[(n >> 18) & 63] as char);
            b64.push(B64[(n >> 12) & 63] as char);
            b64.push(if chunk.len() > 1 { B64[(n >> 6) & 63] as char } else { '=' });
            b64.push(if chunk.len() > 2 { B64[n & 63] as char } else { '=' });
        }

        let items = vec![
            ("/home/daniel/Pictures/shot.png".to_string(), 1000),
            ("/home/daniel/Downloads/bad.pdf".to_string(), 2000),
        ];
        let mut stdout = Vec::new();
        stdout.extend_from_slice(b"T\x000\x00");
        stdout.extend_from_slice(b64.as_bytes());
        stdout.extend_from_slice(b"\x00T\x001\x00not-valid-base64!!\x00T\x0099\x00");
        stdout.extend_from_slice(b64.as_bytes());
        stdout.extend_from_slice(b"\0");

        let parsed = parse_flatpak_thumbs(&stdout, &items);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].0, items[0]);
        assert!(parsed[0].1.width() <= 260 && parsed[0].1.height() <= 120);
    }

    #[test]
    fn recent_files_view_defaults_to_grid_and_roundtrips() {
        let legacy: RecentFilesPrefs = serde_json::from_str(r#"{"limit":5}"#).unwrap();
        assert_eq!(legacy.view, RecentFilesView::Grid);

        let rows: RecentFilesPrefs = serde_json::from_str(r#"{"view":"rows"}"#).unwrap();
        assert_eq!(rows.view, RecentFilesView::Rows);

        let encoded = serde_json::to_string(&rows).unwrap();
        let decoded: RecentFilesPrefs = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.view, RecentFilesView::Rows);
    }
}
