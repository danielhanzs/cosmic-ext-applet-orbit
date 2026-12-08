// SPDX-License-Identifier: GPL-3.0-only

//! The media player to show: MPRIS, the one picked, else the one playing,
//! else the first.

use std::{collections::HashMap, path::PathBuf};

use cosmic::widget::image;
use zbus::zvariant::OwnedValue;

const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PATH: &str = "/org/mpris/MediaPlayer2";
/// Covers kept in the cache; older ones go.
const CACHED_COVERS: usize = 100;
/// The largest cover read or downloaded.
const MAX_COVER: u64 = 5_000_000;

#[derive(Debug, Clone)]
pub struct Media {
    pub bus: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub art: Option<image::Handle>,
    /// How long the track is, where the player says and lets it be sought.
    pub length: Option<std::time::Duration>,
    /// Where it was when read, and when that was.
    pub position: std::time::Duration,
    pub read_at: std::time::Instant,
    /// The track's id, which seeking names.
    track: zbus::zvariant::OwnedObjectPath,
    /// Every player with something on, this one among them, by bus name.
    pub players: Vec<String>,
}

/// A made-up track for previews, `at` seconds in: of no player (its bus is
/// empty), as what really plays is the user's.
pub fn preview(title: &str, artist: &str, playing: bool, at: u64) -> Media {
    Media {
        bus: String::new(),
        title: title.into(),
        artist: artist.into(),
        playing,
        art: None,
        length: Some(std::time::Duration::from_secs(214)),
        position: std::time::Duration::from_secs(at),
        read_at: std::time::Instant::now(),
        track: zbus::zvariant::OwnedObjectPath::try_from("/").expect("a path"),
        players: Vec::new(),
    }
}

/// Which player to show: the one picked if it's still there, else one
/// playing, else the first.
fn choose(players: &[(&str, bool)], chosen: Option<&str>) -> Option<usize> {
    players
        .iter()
        .position(|(bus, _)| Some(*bus) == chosen)
        .or_else(|| players.iter().position(|(_, playing)| *playing))
        .or((!players.is_empty()).then_some(0))
}

impl Media {
    /// Where it is now: playing on since it was read.
    pub fn at(&self) -> std::time::Duration {
        let now = if self.playing { self.position + self.read_at.elapsed() } else { self.position };
        self.length.map_or(now, |l| now.min(l))
    }
}

/// To `position` in the track `media` shows.
pub async fn seek(media: Media, position: std::time::Duration) {
    if let Ok(conn) = crate::bus::session().await {
        let micros = position.as_micros() as i64;
        _ = conn.call_method(Some(media.bus.as_str()), PATH, Some(PLAYER), "SetPosition", &(&media.track, micros)).await;
    }
}

async fn props(conn: &zbus::Connection, bus: &str) -> zbus::Result<HashMap<String, OwnedValue>> {
    let reply = conn
        .call_method(Some(bus), PATH, Some("org.freedesktop.DBus.Properties"), "GetAll", &(PLAYER,))
        .await?;
    Ok(reply.body().deserialize()?)
}

pub async fn read(chosen: Option<String>) -> Option<Media> {
    let conn = crate::bus::session().await.ok()?;
    let names = zbus::fdo::DBusProxy::new(&conn).await.ok()?.list_names().await.ok()?;
    let mut found: Vec<(Media, String)> = Vec::new();
    for name in names.iter().filter(|n| n.starts_with("org.mpris.MediaPlayer2.")) {
        let Ok(props) = props(&conn, name).await else { continue };
        let status = props
            .get("PlaybackStatus")
            .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
            .unwrap_or_default();
        if status == "Stopped" {
            continue;
        }
        let meta: HashMap<String, OwnedValue> = props
            .get("Metadata")
            .and_then(|v| v.try_clone().ok()?.try_into().ok())
            .unwrap_or_default();
        let string = |key: &str| {
            meta.get(key).and_then(|v| String::try_from(v.try_clone().ok()?).ok()).unwrap_or_default()
        };
        let artist = meta
            .get("xesam:artist")
            .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
            .map(|a| a.join(", "))
            .unwrap_or_default();
        let micros = |v: Option<&OwnedValue>| {
            let v = v?.try_clone().ok()?;
            i64::try_from(v.try_clone().ok()?).ok().or_else(|| u64::try_from(v).ok().map(|u| u as i64))
        };
        let can_seek = props.get("CanSeek").and_then(|v| bool::try_from(v).ok()).unwrap_or(false);
        let track = meta
            .get("mpris:trackid")
            .and_then(|v| zbus::zvariant::OwnedObjectPath::try_from(v.try_clone().ok()?).ok())
            .or_else(|| zbus::zvariant::OwnedObjectPath::try_from(string("mpris:trackid")).ok());
        let length = micros(meta.get("mpris:length"))
            // A stream says "forever" (i64::MAX): no length then.
            .filter(|l| *l > 0 && *l < 24 * 3600 * 1_000_000 && can_seek && track.is_some())
            .map(|l| std::time::Duration::from_micros(l as u64));
        let media = Media {
            bus: name.to_string(),
            title: string("xesam:title"),
            artist,
            playing: status == "Playing",
            art: None,
            length,
            position: std::time::Duration::from_micros(micros(props.get("Position")).unwrap_or(0).max(0) as u64),
            read_at: std::time::Instant::now(),
            track: track.unwrap_or_else(|| zbus::zvariant::OwnedObjectPath::try_from("/").expect("a path")),
            players: Vec::new(),
        };
        if media.title.is_empty() {
            continue;
        }
        found.push((media, string("mpris:artUrl")));
    }
    let candidates: Vec<(&str, bool)> = found.iter().map(|(m, _)| (m.bus.as_str(), m.playing)).collect();
    let index = choose(&candidates, chosen.as_deref())?;
    let players = found.iter().map(|(m, _)| m.bus.clone()).collect();
    // Only the shown player's cover is fetched.
    let (mut media, url) = found.swap_remove(index);
    media.players = players;
    media.art = art(&url).await;
    Some(media)
}

/// The cover, read anew each time: players that rewrite one file for every
/// track show the right one.
async fn art(url: &str) -> Option<image::Handle> {
    let bytes = if let Some(path) = url.strip_prefix("file://") {
        let read = read_cover(percent_decoded(path));
        tokio::time::timeout(std::time::Duration::from_secs(3), read).await.ok()??
    } else if url.starts_with("https://") {
        tokio::fs::read(download(url).await?).await.ok()?
    } else {
        return None;
    };
    Some(image::Handle::from_bytes(bytes))
}

/// A local cover: a regular file of at most MAX_COVER bytes, not whatever a
/// player names (a device, a huge file).
async fn read_cover(path: PathBuf) -> Option<Vec<u8>> {
    let bytes = if crate::host::in_flatpak() {
        // A sandbox doesn't see the player's files (its /tmp, its home).
        let out = crate::host::command("sh")
            .args(["-c", "test -f \"$1\" && head -c \"$2\" -- \"$1\"", "sh"])
            .arg(&path)
            .arg((MAX_COVER + 1).to_string())
            .output()
            .await
            .ok()?;
        out.status.success().then_some(out.stdout)?
    } else {
        use tokio::io::AsyncReadExt;
        // Checked before opening: opening a FIFO would block for good. Then
        // opened without blocking, should it have been swapped meanwhile.
        if !tokio::fs::metadata(&path).await.ok()?.is_file() {
            return None;
        }
        let file = tokio::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&path)
            .await
            .ok()?;
        if !file.metadata().await.ok()?.is_file() {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(MAX_COVER + 1).read_to_end(&mut bytes).await.ok()?;
        bytes
    };
    (bytes.len() as u64 <= MAX_COVER).then_some(bytes)
}

/// An HTTPS cover, downloaded once into the cache.
async fn download(url: &str) -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?
        .join(crate::APP_ID);
    let file = dir.join(format!("{:016x}", fnv1a(url.as_bytes())));
    if file.exists() {
        return Some(file);
    }
    tokio::fs::create_dir_all(&dir).await.ok()?;
    // Into a unique part file first: concurrent downloads never collide and a
    // cut-off download never passes for a cover.
    let suffix = crate::host::hex_random::<6>().unwrap_or_else(|| std::process::id().to_string());
    let part = dir.join(format!("{:016x}.{}.{suffix}.part", fnv1a(url.as_bytes()), std::process::id()));
    // The player is a local app the user runs; its URL is trusted as much
    // as the app, but curl still gets only plain HTTPS, small files, no curlrc.
    let mut cmd = crate::host::command("curl");
    cmd.args(["-q", "-sfL", "--globoff", "--proto", "=https", "--proto-redir", "=https"])
        .args(["--max-time", "5", "--max-filesize", &MAX_COVER.to_string(), "-o"])
        .arg(&part)
        .arg("--")
        .arg(url)
        .kill_on_drop(true);
    let ok = tokio::time::timeout(std::time::Duration::from_secs(7), cmd.status())
        .await
        .ok()
        .and_then(Result::ok)
        .is_some_and(|s| s.success());
    if !ok || tokio::fs::rename(&part, &file).await.is_err() {
        _ = tokio::fs::remove_file(&part).await;
        return None;
    }
    prune(&dir).await;
    Some(file)
}

/// Keeps the newest covers only.
async fn prune(dir: &std::path::Path) {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else { return };
    let mut files = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        if let Ok(modified) = entry.metadata().await.and_then(|m| m.modified()) {
            files.push((modified, entry.path()));
        }
    }
    if files.len() > CACHED_COVERS {
        files.sort();
        for (_, path) in &files[..files.len() - CACHED_COVERS] {
            _ = tokio::fs::remove_file(path).await;
        }
    }
}

/// A hash that stays the same across Rust versions, for file names.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

/// "My%20Album/c%C3%B3ver.jpg" → "My Album/cóver.jpg"
fn percent_decoded(path: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (bytes[i], bytes.get(i + 1).copied().and_then(hex), bytes.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    PathBuf::from(std::ffi::OsString::from_vec(out))
}

pub async fn control(bus: String, method: &'static str) {
    if let Ok(conn) = crate::bus::session().await {
        _ = conn.call_method(Some(bus.as_str()), PATH, Some(PLAYER), method, &()).await;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_paths() {
        assert_eq!(super::percent_decoded("/m/My%20Album/c%C3%B3ver.jpg"), std::path::PathBuf::from("/m/My Album/cóver.jpg"));
        assert_eq!(super::percent_decoded("/a/100%/b%2"), std::path::PathBuf::from("/a/100%/b%2"));
    }

    #[tokio::test]
    async fn covers_are_regular_small_files() {
        assert!(super::read_cover("/dev/zero".into()).await.is_none());
        let dir0 = std::env::temp_dir().join(format!("orbit-fifo-{}", std::process::id()));
        std::fs::create_dir_all(&dir0).unwrap();
        let fifo = dir0.join("cover.jpg");
        assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
        assert!(super::read_cover(fifo).await.is_none(), "a FIFO is not a cover");
        std::fs::remove_dir_all(dir0).unwrap();
        let dir = std::env::temp_dir().join(format!("orbit-cover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let small = dir.join("cover.jpg");
        std::fs::write(&small, b"jpeg").unwrap();
        assert_eq!(super::read_cover(small).await.as_deref(), Some(&b"jpeg"[..]));
        let big = dir.join("big.jpg");
        std::fs::write(&big, vec![0; super::MAX_COVER as usize + 1]).unwrap();
        assert!(super::read_cover(big).await.is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn chooses_the_player() {
        let players = [("a", false), ("b", true), ("c", true)];
        assert_eq!(super::choose(&players, Some("c")), Some(2), "the pick, though another plays");
        assert_eq!(super::choose(&players, Some("gone")), Some(1), "else the first playing");
        assert_eq!(super::choose(&players, None), Some(1));
        assert_eq!(super::choose(&[("a", false), ("b", false)], None), Some(0), "else the first");
        assert_eq!(super::choose(&[], Some("a")), None);
    }

    #[test]
    fn stable_names() {
        assert_eq!(super::fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(super::fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
