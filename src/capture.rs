// SPDX-License-Identifier: GPL-3.0-only

//! Recording the screen with gpu-screen-recorder, and picking a color off it.

use std::collections::HashMap;

use zbus::zvariant::Value;

const FLATPAK: &str = "com.dec05eba.gpu_screen_recorder";

/// Whether gpu-screen-recorder is there: on the host, or as its Flatpak.
pub async fn recorder() -> bool {
    let script = format!("command -v gpu-screen-recorder || flatpak info {FLATPAK} >/dev/null 2>&1");
    crate::host::output("sh", &["-c", &script], 5).await.is_ok()
}

/// Into the videos folder, as $1, its path told first. Exec'd, so signals
/// reach the recorder. The portal asks which screen.
const RECORD: &str = r#"dir=$(xdg-user-dir VIDEOS 2>/dev/null); [ -n "$dir" ] || dir="$HOME/Videos"
mkdir -p "$dir" || exit 1
file="$dir/$1"
printf '%s\n' "$file"
if command -v gpu-screen-recorder >/dev/null; then set -- gpu-screen-recorder
else set -- flatpak run --command=gpu-screen-recorder com.dec05eba.gpu_screen_recorder; fi
exec "$@" -w portal -f 60 -a default_output -v no -o "$file""#;

/// Records to `name` in the videos folder until `stop` is sent (or
/// dropped). Its path once saved; what went wrong if it ended by itself
/// (the portal's dialog cancelled, an error).
pub async fn record(name: String, stop: tokio::sync::oneshot::Receiver<()>) -> Result<String, String> {
    let mut command = crate::host::command("sh");
    command
        .args(["-c", RECORD, "sh", &name])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        // Its own group, so SIGINT reaches whatever flatpak puts between.
        .process_group(0);
    // Ended with Orbit, however it ends, and with SIGINT, not a kill: the
    // recorder still finishes the file. No kill_on_drop: SIGKILL would
    // leave a file no player opens.
    // SAFETY: prctl is async-signal-safe, all a pre_exec may call.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGINT);
            Ok(())
        });
    }
    let child = command.spawn().map_err(|e| e.to_string())?;
    let pid = child.id();
    // Reads its errors meanwhile, so a full pipe never stalls it.
    let output = child.wait_with_output();
    tokio::pin!(output);
    tokio::select! {
        out = &mut output => return Err(failure(out)),
        _ = stop => {}
    }
    if let Some(pid) = pid {
        // SAFETY: a plain kill(2) of the group we made.
        unsafe { libc::kill(-(pid as i32), libc::SIGINT) };
    }
    match output.await {
        Ok(out) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or(&name).to_string()),
        out => Err(failure(out)),
    }
}

/// The recorder's last word on why it ended.
fn failure(out: std::io::Result<std::process::Output>) -> String {
    match out {
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            err.lines().rev().find(|l| !l.trim().is_empty()).map_or(out.status.to_string(), |l| l.trim().to_string())
        }
        Err(err) => err.to_string(),
    }
}

/// A color picked off the screen, "#rrggbb"; None if the user cancelled.
/// The desktop portal's picker first, else hyprpicker.
pub async fn pick_color() -> Result<Option<String>, String> {
    match portal_color().await {
        Ok(color) => Ok(color.map(hex)),
        Err(portal) => {
            tracing::warn!("color picker portal: {portal}");
            match crate::host::output("hyprpicker", &["-f", "hex"], 120).await {
                Ok(out) => Ok(parse_hex(&out)),
                // Not there either: the portal's error says more.
                Err(_) => Err(portal),
            }
        }
    }
}

async fn portal_color() -> Result<Option<(f64, f64, f64)>, String> {
    let results = crate::bus::portal("org.freedesktop.portal.Screenshot", "PickColor", |token| {
        ("", HashMap::from([("handle_token", Value::from(token))]))
    })
    .await?;
    let Some(results) = results else { return Ok(None) };
    results.get("color").and_then(|c| <(f64, f64, f64)>::try_from(c.clone()).ok()).map(Some).ok_or_else(|| "no color".into())
}

/// The portal's 0..1 channels as "#rrggbb".
fn hex((r, g, b): (f64, f64, f64)) -> String {
    let c = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", c(r), c(g), c(b))
}

/// hyprpicker's "#RRGGBB"; nothing when it was cancelled.
fn parse_hex(out: &str) -> Option<String> {
    let out = out.trim();
    let digits = out.strip_prefix('#')?;
    (digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit())).then(|| out.to_ascii_lowercase())
}

/// Whether `tesseract` is installed on the host for screen OCR.
pub async fn ocr_available() -> bool {
    crate::host::output("sh", &["-c", "command -v tesseract >/dev/null 2>&1"], 3).await.is_ok()
}

/// Captures an interactive screenshot via the desktop portal and runs
/// `tesseract` on it, returning the recognized text (empty where it read
/// none; `None` if cancelled).
pub async fn ocr_screen() -> Result<Option<String>, String> {
    let results = crate::bus::portal("org.freedesktop.portal.Screenshot", "Screenshot", |token| {
        (
            "",
            HashMap::from([
                ("handle_token", Value::from(token)),
                ("interactive", Value::from(true)),
            ]),
        )
    })
    .await?;
    let Some(results) = results else { return Ok(None) };
    let uri = results
        .get("uri")
        .and_then(|v| String::try_from(v.clone()).ok())
        .ok_or_else(|| "no screenshot uri".to_string())?;
    let path = url::Url::parse(&uri)
        .ok()
        .and_then(|u| (u.scheme() == "file").then(|| u.to_file_path().ok()).flatten())
        .ok_or_else(|| format!("invalid uri: {uri}"))?;
    let path_str = path.to_string_lossy().into_owned();
    let mut args = vec![path_str.as_str(), "stdout", "--psm", "6"];
    let languages = ocr_languages().await;
    if let Some(languages) = &languages {
        args.extend(["-l", languages]);
    }
    let text = crate::host::output("tesseract", &args, 30).await;
    // The picture was taken for its text only: remove only if it is a regular
    // non-symlink PNG/image in a temp/cache/pictures/screenshots folder.
    if is_safe_screenshot_cleanup(&path) {
        _ = tokio::fs::remove_file(&path).await;
    }
    Ok(Some(text?.trim().to_string()))
}

fn is_safe_screenshot_cleanup(path: &std::path::Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
    if !matches!(ext.as_deref(), Some("png" | "jpg" | "jpeg" | "webp" | "bmp")) {
        return false;
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() || !meta.is_file() {
            return false;
        }
    } else {
        return false;
    }
    let Ok(canon) = std::fs::canonicalize(path) else { return false };
    let allowed_roots: Vec<std::path::PathBuf> = [
        Some(std::env::temp_dir()),
        std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from),
        std::env::var_os("XDG_CACHE_HOME").map(std::path::PathBuf::from),
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".cache")),
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("Pictures")),
    ]
    .into_iter()
    .flatten()
    .filter_map(|p| std::fs::canonicalize(p).ok())
    .collect();
    allowed_roots.iter().any(|root| canon.starts_with(root))
}

/// The languages `tesseract` has data for, as it takes them ("eng+hun"):
/// what's installed is what the user reads. None to leave it its default
/// (English), where it doesn't say, or has more than it reads well at once.
async fn ocr_languages() -> Option<String> {
    let list = crate::host::output("tesseract", &["--list-langs"], 5).await.ok()?;
    parse_languages(&list)
}

fn parse_languages(list: &str) -> Option<String> {
    // Not the heading, nor the data that isn't a language (orientation, equations).
    let word = |l: &&str| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !matches!(*l, "osd" | "equ");
    let languages: Vec<&str> = list.lines().map(str::trim).filter(word).collect();
    // ponytail: every language at once is slow and reads worse; pick by the UI's language if someone installs them all.
    (1..=5).contains(&languages.len()).then(|| languages.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ocr_reads_the_languages_installed() {
        let list = "List of available languages in \"/usr/share/tesseract-ocr/5/tessdata/\" (4):\neng\nhun\nosd\nchi_sim\n";
        assert_eq!(parse_languages(list).as_deref(), Some("eng+hun+chi_sim"));
        assert_eq!(parse_languages(""), None);
        assert_eq!(parse_languages("a\nb\nc\nd\ne\nf\n"), None);
    }

    #[test]
    fn colors() {
        assert_eq!(hex((1.0, 0.0, 0.5)), "#ff0080");
        assert_eq!(hex((1.2, -0.1, 0.2)), "#ff0033");
        assert_eq!(parse_hex("#A1B2C3\n").as_deref(), Some("#a1b2c3"));
        assert_eq!(parse_hex(""), None);
        assert_eq!(parse_hex("#12345"), None);
    }

    #[test]
    fn rejects_invalid_hex_strings() {
        assert_eq!(parse_hex("ff00ff"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
        assert_eq!(parse_hex("#1234567"), None);
        assert_eq!(hex((0.0, 0.0, 0.0)), "#000000");
    }
}
