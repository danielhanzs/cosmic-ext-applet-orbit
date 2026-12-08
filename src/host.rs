// SPDX-License-Identifier: GPL-3.0-only

//! The system's programs and files, from wherever Orbit runs: directly, or
//! from a Flatpak sandbox, which has neither, through `flatpak-spawn --host`.

use std::{path::PathBuf, sync::LazyLock};

static FLATPAK: LazyLock<bool> = LazyLock::new(|| std::path::Path::new("/.flatpak-info").exists());

pub fn in_flatpak() -> bool {
    *FLATPAK
}

/// A host program, to give arguments to. In a sandbox it ends with Orbit.
pub fn command(program: &str) -> tokio::process::Command {
    if in_flatpak() {
        let mut command = tokio::process::Command::new("flatpak-spawn");
        command.args(["--host", "--watch-bus", program]);
        command
    } else {
        tokio::process::Command::new(program)
    }
}

/// Runs a host program to its end, at most `secs` seconds (then it's
/// ended): what it printed, or what went wrong (its error output).
pub async fn output(program: &str, args: &[&str], secs: u64) -> Result<String, String> {
    // A shell's script is the user's own command (a script card's, a
    // tile's): it may hold a token, so it stays out of the journal. As
    // may an address asked of curl ("user:password@", "?token=").
    let shown = if matches!(program, "sh" | "curl") { "…".to_string() } else { args.join(" ") };
    let run = command(program).args(args).kill_on_drop(true).output();
    match tokio::time::timeout(std::time::Duration::from_secs(secs), run).await {
        Ok(Ok(out)) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        Ok(Ok(out)) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            // Silent failures ("not found" from `command -v`) are answers.
            if !err.is_empty() {
                tracing::warn!("{program} {shown}: {err}");
            }
            Err(err)
        }
        Ok(Err(err)) => Err(format!("{program}: {err}")),
        Err(_) => {
            tracing::warn!("{program} {shown}: no answer in {secs} s");
            Err(format!("{program}: no answer"))
        }
    }
}

/// `N` bytes from the kernel's random source; none without one.
pub fn random<const N: usize>() -> Option<[u8; N]> {
    use std::io::Read;
    let mut bytes = [0u8; N];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).ok()?;
    Some(bytes)
}

/// `N` random bytes encoded as lowercase hex.
pub fn hex_random<const N: usize>() -> Option<String> {
    let bytes = random::<N>()?;
    let mut out = String::with_capacity(N * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    Some(out)
}

/// Validates that `raw` is a well-formed `http://` or `https://` URL and
/// returns its normalized string form.
pub fn safe_web_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    matches!(parsed.scheme(), "http" | "https").then(|| parsed.to_string())
}

/// Opens a validated `http://` or `https://` URL with the desktop's browser.
pub fn open_url(raw: &str) -> bool {
    let Some(url) = safe_web_url(raw) else {
        tracing::warn!("refused to open non-web URL");
        return false;
    };
    spawn("xdg-open", &[url.as_str()]);
    true
}

/// Opens an absolute filesystem path with the desktop's default handler.
pub fn open_path(path: &str) -> bool {
    if !path.starts_with('/') || path.contains('\0') {
        tracing::warn!("refused to open non-absolute path");
        return false;
    }
    spawn("xdg-open", &[path]);
    true
}

/// A host program for a thread of its own to start and wait for (`command`
/// is the runtime's). In a sandbox it outlives Orbit.
pub fn blocking(program: &str) -> std::process::Command {
    if in_flatpak() {
        let mut command = std::process::Command::new("flatpak-spawn");
        command.args(["--host", program]);
        command
    } else {
        std::process::Command::new(program)
    }
}

/// Starts a host program and leaves it be.
pub fn spawn(program: &str, args: &[&str]) {
    match blocking(program).args(args).spawn() {
        // Reaped by a thread, not left a zombie.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(err) => tracing::warn!("cannot run {program}: {err}"),
    }
}

/// The user's configuration directory on the host: in a sandbox,
/// XDG_CONFIG_HOME points into ~/.var/app instead.
pub fn config_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if in_flatpak() {
        return home.map(|h| h.join(".config"));
    }
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| home.map(|h| h.join(".config")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_web_url_allows_only_http_and_https() {
        assert_eq!(safe_web_url("https://example.com/a?b=1").as_deref(), Some("https://example.com/a?b=1"));
        assert_eq!(safe_web_url("http://localhost:8080").as_deref(), Some("http://localhost:8080/"));
        assert_eq!(safe_web_url("file:///etc/passwd"), None);
        assert_eq!(safe_web_url("javascript:alert(1)"), None);
        assert_eq!(safe_web_url("ssh://host"), None);
        assert_eq!(safe_web_url("https://example.com/\nfoo"), None);
    }

    #[test]
    fn hex_random_returns_expected_length() {
        let a = hex_random::<16>().expect("urandom");
        let b = hex_random::<16>().expect("urandom");
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
