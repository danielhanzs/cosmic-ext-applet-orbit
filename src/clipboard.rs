// SPDX-License-Identifier: GPL-3.0-only

//! Local clipboard history: watches the Wayland clipboard for text and images,
//! skips password-manager entries, persists recent & pinned items privately,
//! and serves copied images back natively over Wayland.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const MAX_TEXT_BYTES: usize = 8192;
// ponytail: each image up to this, and as many as the history is long (200
// at most): no ceiling on the folder's size as a whole; one summed over the
// entries, if someone's fills a disk.
const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
const THUMB: (u32, u32) = (260, 120);

/// One saved clipboard entry (either text or a saved PNG image).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub pinned: bool,
    /// Filename inside `<private>/clipboard-images/` when this entry is an image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Original pixel dimensions `(width, height)` for image entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<(u32, u32)>,
}

/// Newly captured clipboard item emitted by `subscription()`.
#[derive(Debug, Clone)]
pub enum Captured {
    Text(String),
    /// The file it was saved as, its size, and it small for the card.
    Image { filename: String, size: (u32, u32), thumb: image::RgbaImage },
}

fn images_dir() -> Option<PathBuf> {
    crate::config::private("clipboard-images")
}

/// Strict validation for saved clipboard image filenames (`img-<16 hex>.png`),
/// blocking path traversal (`..`, `/`) and arbitrary filenames from tampered JSON.
pub(crate) fn is_safe_image_name(name: &str) -> bool {
    let Some(hex) = name.strip_prefix("img-").and_then(|s| s.strip_suffix(".png")) else {
        return false;
    };
    hex.len() == 16 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Loads saved clipboard history: kept privately, as the user's tiles are.
pub fn load() -> Vec<Entry> {
    let mut entries: Vec<Entry> = crate::config::load_list(crate::config::private("clipboard.json"), "clipboard history");
    entries.retain(|e| e.image.as_deref().is_none_or(is_safe_image_name));
    entries
}

pub fn save(entries: &[Entry]) {
    crate::config::save_list(crate::config::private("clipboard.json"), entries, "clipboard history");
}

/// Saved from a thread of its own (written and synced to disk: not on the
/// thread that draws), one at a time, and a list never written over by an
/// earlier one.
pub fn save_later(entries: Vec<Entry>) {
    let at = Instant::now();
    std::thread::spawn(move || {
        static WRITTEN: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
        let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
        if written.is_none_or(|w| w < at) {
            *written = Some(at);
            save(&entries);
        }
    });
}

/// The saved images that no entry names any more, removed: once, as Orbit
/// starts (an image saved and never listed, Orbit ended in between). Not
/// later: a picture just saved isn't in the list yet. Nor with no history
/// at all: one that didn't read is kept aside, and its pictures with it.
pub fn tidy(entries: &[Entry]) {
    let live: HashSet<&str> = entries.iter().filter_map(|e| e.image.as_deref()).collect();
    let Some(read) = images_dir().filter(|_| !entries.is_empty()).and_then(|dir| std::fs::read_dir(dir).ok()) else { return };
    for item in read.flatten() {
        if item.file_name().to_str().is_some_and(|name| !live.contains(name)) {
            remove_image(&item.file_name().to_string_lossy());
        }
    }
}

/// An image's file gone with its entry. Not in a preview: nothing of the
/// user's is written there, or removed.
pub fn remove_image(file: &str) {
    if !is_safe_image_name(file) {
        return;
    }
    if std::env::var_os("ORBIT_PREVIEW").is_none()
        && let Some(dir) = images_dir()
    {
        let path = dir.join(file);
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink()) {
            _ = std::fs::remove_file(path);
        }
    }
}

/// The saved images of these files, small, for the card.
pub fn load_thumbs(files: &[String]) -> Vec<(String, image::RgbaImage)> {
    let Some(dir) = images_dir() else { return Vec::new() };
    let small = |file: &String| {
        if !is_safe_image_name(file) {
            return None;
        }
        let bytes = crate::config::read_regular_bounded(&dir.join(file), MAX_IMAGE_BYTES as u64).ok()?;
        Some((file.clone(), fit(image::load_from_memory(&bytes).ok()?.to_rgba8(), THUMB)))
    };
    files.iter().filter_map(small).collect()
}

/// Made-up history for a preview's screenshots (includes 2 sample images + text).
pub fn sample() -> Vec<Entry> {
    let entry = |id, text: &str, pinned| Entry { id, text: text.into(), pinned, ..Default::default() };
    vec![
        Entry {
            id: 6,
            text: "1280 × 720 PNG".into(),
            pinned: false,
            image: Some("sample-sunset.png".into()),
            size: Some((1280, 720)),
        },
        Entry {
            id: 5,
            text: "960 × 540 PNG".into(),
            pinned: false,
            image: Some("sample-chart.png".into()),
            size: Some((960, 540)),
        },
        entry(4, "cargo build --release", false),
        entry(3, "https://orbit.dhanzs.dev/", false),
        entry(2, "Meeting moved to 14:30, room 4", false),
        entry(1, "hello@example.com", true),
    ]
}

/// Synthetic RGBA thumbnails matching `sample()`'s two image entries.
pub fn sample_thumbs() -> Vec<(String, image::RgbaImage)> {
    let (w, h) = (220u32, 124u32);
    // 1. Warm twilight gradient + horizon silhouette
    let mut img1 = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let t = y as f32 / h as f32;
        let (r, g, b) = if y > h * 7 / 10 {
            (22u8, 26u8, 42u8)
        } else {
            ((48.0 + t * 185.0) as u8, (52.0 + t * 90.0) as u8, (130.0 - t * 40.0) as u8)
        };
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            img1[i..i + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    // Sun circle
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - 150.0;
            let dy = y as f32 - 58.0;
            if dx * dx + dy * dy < 16.0 * 16.0 {
                let i = ((y * w + x) * 4) as usize;
                img1[i..i + 4].copy_from_slice(&[253, 224, 120, 255]);
            }
        }
    }

    // 2. Clean dark analytics chart card
    let mut img2 = vec![0u8; (w * h * 4) as usize];
    for px in img2.chunks_exact_mut(4) {
        px.copy_from_slice(&[26, 30, 38, 255]);
    }
    let bars = [36u32, 58, 44, 78, 66, 92, 72];
    for (idx, &bh) in bars.iter().enumerate() {
        let x0 = 22 + idx as u32 * 26;
        let y0 = h.saturating_sub(16 + bh);
        let col = if idx == 5 { [111, 211, 168, 255] } else { [92, 165, 218, 230] };
        for y in y0..(h - 16) {
            for x in x0..(x0 + 16).min(w) {
                let i = ((y * w + x) * 4) as usize;
                img2[i..i + 4].copy_from_slice(&col);
            }
        }
    }

    [("sample-sunset.png", img1), ("sample-chart.png", img2)].into_iter().filter_map(|(file, pixels)| Some((file.to_string(), image::RgbaImage::from_raw(w, h, pixels)?))).collect()
}

/// True if the offered MIME types indicate a secret/password manager entry.
pub fn is_sensitive_mime(types_output: &str) -> bool {
    types_output.lines().any(|line| {
        let t = line.trim().to_ascii_lowercase();
        t == "x-kde-passwordmanagerhint"
            || t.contains("passwordmanager")
            || t.contains("keepass")
            || t.contains("bitwarden")
            || t == "application/x-qt-windows-mime;value=\"clipboard viewer ignore\""
    })
}

/// Reads the current text from the Wayland clipboard with the host's
/// `wl-paste`, if it is non-empty and not flagged as sensitive by a
/// password manager.
async fn read_current() -> Option<String> {
    // Check MIME types BEFORE reading payload so password manager secrets are
    // never fetched from the clipboard source at all, and re-verify after.
    let script = format!(
        "t=$(wl-paste --list-types 2>/dev/null) || exit 0\n\
         printf '%s\\n' \"$t\" | grep -qiE '^(x-kde-passwordmanagerhint|application/x-qt-windows-mime;value=\"clipboard viewer ignore\")$|passwordmanager|keepass|bitwarden' && exit 0\n\
         text=$( (wl-paste --no-newline --type 'text/plain;charset=utf-8' 2>/dev/null || wl-paste --no-newline 2>/dev/null) | head -c {})\n\
         [ \"$t\" = \"$(wl-paste --list-types 2>/dev/null)\" ] && printf '%s\\n\\n%s' \"$t\" \"$text\"",
        MAX_TEXT_BYTES + 1
    );
    let out = crate::host::output("sh", &["-c", &script], 2).await.ok()?;
    let (types, text) = out.split_once("\n\n")?;
    let is_text = |t: &str| t.starts_with("text/plain") || t == "UTF8_STRING" || t == "STRING";
    (!is_sensitive_mime(types) && types.lines().any(|line| is_text(line.trim())) && !text.trim().is_empty() && text.len() <= MAX_TEXT_BYTES).then(|| text.to_string())
}

/// Puts an entry on top, unless it's there: one like it (the same text, the
/// same image) comes up from where it was, pinned as it was. At most
/// `limit` unpinned ones are kept. Whether anything changed.
fn put(entries: &mut Vec<Entry>, mut entry: Entry, limit: usize) -> bool {
    let same = |e: &Entry| e.image == entry.image && (e.image.is_some() || e.text == entry.text);
    if entries.first().is_some_and(same) {
        return false;
    }
    let was = entries.iter().position(same);
    entry.pinned = was.is_some_and(|at| entries.remove(at).pinned);
    entry.id = entries.iter().map(|e| e.id).max().unwrap_or(0).saturating_add(1);
    entries.insert(0, entry);
    let mut unpinned = 0;
    entries.retain(|e| {
        unpinned += usize::from(!e.pinned);
        e.pinned || unpinned <= limit.clamp(5, 200)
    });
    true
}

/// A copied text put on top of `entries` (see `put`).
pub fn push(entries: &mut Vec<Entry>, text: String, limit: usize) -> bool {
    !text.trim().is_empty() && put(entries, Entry { text, ..Default::default() }, limit)
}

/// A copied image, saved as `filename`, put on top of `entries` (see `put`).
pub fn push_image(entries: &mut Vec<Entry>, filename: String, size: (u32, u32), limit: usize) -> bool {
    let text = format!("{} \u{d7} {} PNG", size.0, size.1);
    !filename.is_empty() && put(entries, Entry { text, image: Some(filename), size: Some(size), ..Default::default() }, limit)
}

/// Toggles the pinned flag on entry `id`.
pub fn toggle_pin(entries: &mut [Entry], id: u64) -> bool {
    if let Some(e) = entries.iter_mut().find(|e| e.id == id) {
        e.pinned = !e.pinned;
        true
    } else {
        false
    }
}

/// Removes entry `id`.
pub fn remove(entries: &mut Vec<Entry>, id: u64) -> bool {
    let before = entries.len();
    entries.retain(|e| e.id != id);
    entries.len() != before
}

/// Clears all unpinned entries.
pub fn clear_unpinned(entries: &mut Vec<Entry>) -> bool {
    let before = entries.len();
    entries.retain(|e| e.pinned);
    entries.len() != before
}

/// The entries matching `query` (case aside), the pinned ones first, each
/// group latest first. Read as far as is shown: a card asks at each frame.
pub fn visible<'a>(entries: &'a [Entry], query: &str) -> impl Iterator<Item = &'a Entry> {
    let q = query.trim().to_lowercase();
    let pinned = |want: bool| entries.iter().filter(move |e| e.pinned == want);
    pinned(true).chain(pinned(false)).filter(move |e| q.is_empty() || e.text.to_lowercase().contains(&q))
}

/// A clipboard entry on one line, truncated safely at char boundaries.
pub fn one_line(text: &str, max_chars: usize) -> String {
    let mut chars = text.split_whitespace().flat_map(|word| [" ", word]).skip(1).flat_map(str::chars);
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() { format!("{head}…") } else { head }
}

/// Pixels made to fit a size, if they're bigger: a card's picture of what
/// was copied, or of a window.
pub fn fit(img: image::RgbaImage, (w, h): (u32, u32)) -> image::RgbaImage {
    if img.width() <= w && img.height() <= h { img } else { image::DynamicImage::ImageRgba8(img).thumbnail(w, h).into_rgba8() }
}

/// A copied image kept as a private PNG, named by what it shows: the same
/// one copied again is the same file. None if it isn't one, or can't be kept.
fn process_image(raw: &[u8], is_png: bool) -> Option<Captured> {
    use std::hash::{Hash, Hasher};
    let rgba = image::load_from_memory(raw).ok()?.to_rgba8();
    let size = rgba.dimensions();
    if size.0 == 0 || size.1 == 0 {
        return None;
    }
    let mut hash = std::hash::DefaultHasher::new();
    rgba.as_raw().hash(&mut hash);
    let filename = format!("img-{:016x}.png", hash.finish());
    let path = images_dir()?.join(&filename);
    if !path.exists() {
        let mut png = std::io::Cursor::new(Vec::new());
        if !is_png {
            rgba.write_to(&mut png, image::ImageFormat::Png).ok()?;
        }
        if let Err(err) = crate::config::write_private(&path, if is_png { raw } else { png.get_ref() }) {
            tracing::warn!("cannot keep a copied image: {err}");
            return None;
        }
    }
    Some(Captured::Image { filename, size, thumb: fit(rgba, THUMB) })
}

/// A saved image put back on the clipboard: served from here, by a thread
/// of its own, for as long as it is the selection. Where the compositor
/// doesn't let this client do that (a sandboxed one), handed to the host's
/// `wl-copy`, if there is one.
pub fn copy_image(filename: String) {
    if !is_safe_image_name(&filename) {
        return;
    }
    std::thread::spawn(move || {
        use std::io::Write;
        let Some(bytes) = images_dir()
            .and_then(|dir| crate::config::read_regular_bounded(&dir.join(&filename), MAX_IMAGE_BYTES as u64).ok())
        else {
            return;
        };
        let bytes = std::sync::Arc::new(bytes);
        let Err(err) = serve_wayland_image(bytes.clone()) else { return };
        tracing::debug!("cannot serve the image on the clipboard ({err}): asking wl-copy");
        let piped = crate::host::blocking("wl-copy").args(["--type", "image/png"]).stdin(std::process::Stdio::piped()).spawn();
        match piped {
            Ok(mut child) => {
                _ = child.stdin.take().map(|mut stdin| stdin.write_all(&bytes));
                _ = child.wait();
            }
            Err(err) => tracing::warn!("cannot copy the image: {err}"),
        }
    });
}

fn serve_wayland_image(png_bytes: std::sync::Arc<Vec<u8>>) -> Result<(), String> {
    use cosmic::cctk::{
        sctk::reexports::protocols_wlr::data_control::v1::client::{
            zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
            zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
            zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
        },
        wayland_client::{
            Connection, Dispatch, QueueHandle,
            globals::{GlobalListContents, registry_queue_init},
            protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
        },
    };
    use std::io::Write;

    struct ServeState {
        bytes: std::sync::Arc<Vec<u8>>,
        done: bool,
    }
    impl Dispatch<WlRegistry, GlobalListContents> for ServeState {
        fn event(_: &mut Self, _: &WlRegistry, _: cosmic::cctk::wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
    }
    impl Dispatch<WlSeat, ()> for ServeState {
        fn event(_: &mut Self, _: &WlSeat, _: cosmic::cctk::wayland_client::protocol::wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }
    impl Dispatch<ZwlrDataControlManagerV1, ()> for ServeState {
        fn event(_: &mut Self, _: &ZwlrDataControlManagerV1, _: cosmic::cctk::sctk::reexports::protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }
    impl Dispatch<ZwlrDataControlDeviceV1, ()> for ServeState {
        fn event(_: &mut Self, _: &ZwlrDataControlDeviceV1, _: zwlr_data_control_device_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }
    impl Dispatch<ZwlrDataControlSourceV1, ()> for ServeState {
        fn event(
            state: &mut Self,
            source: &ZwlrDataControlSourceV1,
            event: zwlr_data_control_source_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                zwlr_data_control_source_v1::Event::Send { fd, .. } => {
                    let bytes = state.bytes.clone();
                    std::thread::spawn(move || {
                        let mut file = std::fs::File::from(fd);
                        _ = file.write_all(&bytes);
                    });
                }
                zwlr_data_control_source_v1::Event::Cancelled => {
                    source.destroy();
                    state.done = true;
                }
                _ => {}
            }
        }
    }

    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let (globals, mut queue) = registry_queue_init::<ServeState>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let seat: WlSeat = globals.bind(&qh, 1..=9, ()).map_err(|e| e.to_string())?;
    let mgr: ZwlrDataControlManagerV1 = globals.bind(&qh, 1..=2, ()).map_err(|e| e.to_string())?;
    let device = mgr.get_data_device(&seat, &qh, ());
    let source = mgr.create_data_source(&qh, ());
    source.offer("image/png".to_string());
    device.set_selection(Some(&source));
    _ = conn.flush();

    let mut state = ServeState { bytes: png_bytes, done: false };
    while !state.done {
        queue.blocking_dispatch(&mut state).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Copied text and images as they're copied, also while Orbit's popup is
/// closed, without what password managers flag. From the compositor itself
/// (`zwlr_data_control_manager_v1`); where it doesn't give this client the
/// clipboard (a sandboxed one's), the text is asked of the host's
/// `wl-paste` every two seconds instead, if there is one.
pub fn subscription() -> cosmic::iced::Subscription<Captured> {
    use cosmic::iced::{Subscription, futures::SinkExt, stream};
    Subscription::run_with(std::any::TypeId::of::<Entry>(), |_| {
        stream::channel(8, |mut output: cosmic::iced::futures::channel::mpsc::Sender<Captured>| async move {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Captured>();
            std::thread::spawn(move || {
                if let Err(err) = watch_wayland(tx) {
                    tracing::debug!("native wayland clipboard watcher unavailable: {err}");
                }
            });
            // Until nobody listens, or the watcher ended by itself: then `tx` is gone.
            while let Some(item) = rx.recv().await {
                if output.send(item).await.is_err() {
                    return;
                }
            }
            if crate::host::output("sh", &["-c", "command -v wl-paste"], 3).await.is_err() {
                return cosmic::iced::futures::future::pending().await;
            }
            // ponytail: two processes started every two seconds for as long as
            // Orbit runs; `wl-paste --watch` kept running, if that costs.
            let mut last = None;
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if let Some(text) = read_current().await.filter(|text| last.as_ref() != Some(text)) {
                    last = Some(text.clone());
                    if output.send(Captured::Text(text)).await.is_err() {
                        return;
                    }
                }
            }
        })
    })
}

/// What a client writes into a pipe, to its end: none of it if that's more
/// than `cap`, or isn't over in five seconds (a client that never closes
/// its end would keep a thread and a pipe each time it sets the selection).
fn read_all(mut pipe: std::io::PipeReader, cap: usize) -> Option<Vec<u8>> {
    use std::{io::Read, os::fd::AsRawFd};
    let until = Instant::now() + Duration::from_secs(5);
    let (mut all, mut some) = (Vec::new(), vec![0u8; 65536]);
    loop {
        let left = until.checked_duration_since(Instant::now())?;
        let mut waited = libc::pollfd { fd: pipe.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one pollfd of ours, a pipe open as long as `pipe` lives.
        if unsafe { libc::poll(&mut waited, 1, left.as_millis() as i32) } <= 0 {
            return None;
        }
        match pipe.read(&mut some).ok()? {
            0 => return Some(all),
            n => all.extend_from_slice(&some[..n]),
        }
        if all.len() > cap {
            return None;
        }
    }
}

fn watch_wayland(tx: tokio::sync::mpsc::UnboundedSender<Captured>) -> Result<(), String> {
    use cosmic::cctk::{
        sctk::reexports::protocols_wlr::data_control::v1::client::{
            zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
            zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
            zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
        },
        wayland_client::{
            Connection, Dispatch, Proxy, QueueHandle,
            globals::{GlobalListContents, registry_queue_init},
            protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
        },
    };
    use std::collections::HashMap;
    use std::os::fd::AsFd;

    struct WlState {
        offers: HashMap<u32, Vec<String>>,
        tx: tokio::sync::mpsc::UnboundedSender<Captured>,
    }

    impl Dispatch<WlRegistry, GlobalListContents> for WlState {
        fn event(_: &mut Self, _: &WlRegistry, _: cosmic::cctk::wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
    }
    impl Dispatch<WlSeat, ()> for WlState {
        fn event(_: &mut Self, _: &WlSeat, _: cosmic::cctk::wayland_client::protocol::wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }
    impl Dispatch<ZwlrDataControlManagerV1, ()> for WlState {
        fn event(_: &mut Self, _: &ZwlrDataControlManagerV1, _: cosmic::cctk::sctk::reexports::protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }
    impl Dispatch<ZwlrDataControlOfferV1, ()> for WlState {
        fn event(
            state: &mut Self,
            offer: &ZwlrDataControlOfferV1,
            event: zwlr_data_control_offer_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
                state.offers.entry(offer.id().protocol_id()).or_default().push(mime_type);
            }
        }
    }
    impl Dispatch<ZwlrDataControlDeviceV1, ()> for WlState {
        fn event(
            state: &mut Self,
            _: &ZwlrDataControlDeviceV1,
            event: zwlr_data_control_device_v1::Event,
            _: &(),
            conn: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                zwlr_data_control_device_v1::Event::DataOffer { id } => {
                    state.offers.insert(id.id().protocol_id(), Vec::new());
                }
                zwlr_data_control_device_v1::Event::Selection { id: Some(offer) } => {
                    let mimes = state.offers.remove(&offer.id().protocol_id()).unwrap_or_default();
                    let offered = |wanted: &[&'static str]| wanted.iter().copied().find(|m| mimes.iter().any(|x| x == m));
                    let image = offered(&["image/png", "image/webp", "image/jpeg"]);
                    let mime = image.or_else(|| offered(&["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "STRING"]));
                    // Nothing of a password manager's is even read.
                    if let (Some(mime), false, Ok((reader, writer))) = (mime, is_sensitive_mime(&mimes.join("\n")), std::io::pipe()) {
                        offer.receive(mime.to_string(), writer.as_fd());
                        drop(writer);
                        _ = conn.flush();
                        let tx = state.tx.clone();
                        std::thread::spawn(move || {
                            let captured = match image {
                                Some(mime) => read_all(reader, MAX_IMAGE_BYTES).and_then(|raw| process_image(&raw, mime == "image/png")),
                                None => (read_all(reader, MAX_TEXT_BYTES).and_then(|raw| String::from_utf8(raw).ok())).filter(|text| !text.trim().is_empty()).map(Captured::Text),
                            };
                            if let Some(captured) = captured {
                                _ = tx.send(captured);
                            }
                        });
                    }
                    offer.destroy();
                }
                // What's only selected isn't copied: not kept, nor read.
                zwlr_data_control_device_v1::Event::PrimarySelection { id: Some(offer) } => {
                    state.offers.remove(&offer.id().protocol_id());
                    offer.destroy();
                }
                _ => {}
            }
        }
        cosmic::cctk::wayland_client::event_created_child!(WlState, ZwlrDataControlDeviceV1, [
            zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
        ]);
    }

    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let (globals, mut queue) = registry_queue_init::<WlState>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let seat: WlSeat = globals.bind(&qh, 1..=9, ()).map_err(|e| e.to_string())?;
    let mgr: ZwlrDataControlManagerV1 = globals.bind(&qh, 1..=2, ()).map_err(|e| e.to_string())?;
    let _device = mgr.get_data_device(&seat, &qh, ());
    let mut state = WlState { offers: HashMap::new(), tx };
    while !state.tx.is_closed() {
        queue.blocking_dispatch(&mut state).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_pin_and_cap() {
        let mut entries = Vec::new();
        assert!(push(&mut entries, "first".into(), 5));
        assert!(!push(&mut entries, "first".into(), 5));
        assert!(push(&mut entries, "second".into(), 5));
        let first_id = entries[1].id;
        assert!(toggle_pin(&mut entries, first_id));

        for i in 0..8 {
            push(&mut entries, format!("item-{i}"), 5);
        }
        assert!(entries.iter().any(|e| e.text == "first" && e.pinned));
        assert_eq!(entries.iter().filter(|e| !e.pinned).count(), 5);

        assert!(push(&mut entries, "first".into(), 5));
        assert_eq!(entries[0].text, "first");
        assert!(entries[0].pinned);

        assert!(clear_unpinned(&mut entries));
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn image_dedup_pin_and_filter() {
        let mut entries = Vec::new();
        assert!(push_image(&mut entries, "img-1.png".into(), (1920, 1080), 5));
        assert!(!push_image(&mut entries, "img-1.png".into(), (1920, 1080), 5));
        assert!(push(&mut entries, "hello".into(), 5));
        assert_eq!(entries.len(), 2);
        assert_eq!(visible(&entries, "1920").count(), 1);
        assert_eq!(visible(&entries, "png").count(), 1);
        // Copied again, a pinned image comes up pinned; the limit counts the others.
        let image = entries[1].id;
        assert!(toggle_pin(&mut entries, image) && push_image(&mut entries, "img-1.png".into(), (1920, 1080), 5));
        assert!(entries[0].pinned && entries.len() == 2);
    }

    #[test]
    fn sensitive_mime_and_filtering() {
        assert!(is_sensitive_mime("text/plain\nx-kde-passwordManagerHint\n"));
        assert!(is_sensitive_mime("application/x-keepass-entry\n"));
        assert!(!is_sensitive_mime("text/plain;charset=utf-8\nUTF8_STRING\n"));

        let mut entries = Vec::new();
        push(&mut entries, "alpha hello".into(), 10);
        push(&mut entries, "beta world".into(), 10);
        let alpha_id = entries[1].id;
        toggle_pin(&mut entries, alpha_id);

        assert_eq!(visible(&entries, "").next().map(|e| e.text.as_str()), Some("alpha hello"));
        assert_eq!(visible(&entries, "WORLD").count(), 1);
        assert_eq!(one_line("hello\n   world   foo", 11), "hello world…");
    }

    #[test]
    fn image_filename_validation_blocks_traversal() {
        assert!(is_safe_image_name("img-0123456789abcdef.png"));
        assert!(!is_safe_image_name("../secret.png"));
        assert!(!is_safe_image_name("img-0123456789abcdef.png/../../etc/passwd"));
        assert!(!is_safe_image_name("/etc/passwd"));
        assert!(!is_safe_image_name("img-0123456789ABCDEF.png"));
        assert!(!is_safe_image_name("img-short.png"));
    }
}
