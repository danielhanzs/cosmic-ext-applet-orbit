// SPDX-License-Identifier: GPL-3.0-only

//! The AI coding assistants' usage limits, as CodexBar shows them: Claude
//! Code's and Codex's session and weekly windows, Antigravity's by model.
//! Read only from what the tools themselves tell on this computer: no
//! sign-in of theirs is read, nothing is asked of their makers' servers.
//!
//! - Codex writes its limits into its session logs as it works.
//! - Antigravity, while it runs, answers on this computer only (127.0.0.1)
//!   to the key it leaves for its own tools in `~/.gemini/antigravity/daemon`.
//! - Claude Code hands them to its status line command; one line in its
//!   settings keeps a copy for Orbit (see the README):
//!   `tee ~/.claude/orbit-status.json | <the status line as it was>`.

use std::process::Stdio;

use jiff::Timestamp;
use serde_json::Value;
use tokio::io::AsyncWriteExt;

pub const CLAUDE_COMMAND: &str = "umask 077; tee ~/.claude/orbit-status.json >/dev/null";

pub const CLAUDE_SNIPPET: &str = r#""statusLine": {
  "type": "command",
  "command": "umask 077; tee ~/.claude/orbit-status.json >/dev/null"
}"#;

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub claude: ClaudeStatus,
    pub codex: CodexStatus,
    pub antigravity: AntigravityStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AntigravityStatus {
    Active(Provider),
    /// Installed, not running: only it knows its limits.
    Idle,
    NotFound,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClaudeStatus {
    Active(Provider),
    Configured,
    NeedsSetup { has_existing_status_line: bool },
    NotFound,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CodexStatus {
    Active(Provider),
    Waiting,
    NotFound,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Window {
    /// The rolling few hours (5 for both).
    Session,
    Weekly,
    /// A weekly allowance for one model ("Opus").
    Model(String),
    /// A window of its own name, its length not told ("Gemini").
    Named(String),
}

impl Window {
    /// How long it runs, where that's known.
    fn length(&self) -> Option<jiff::SignedDuration> {
        match self {
            Window::Session => Some(jiff::SignedDuration::from_hours(5)),
            Window::Weekly | Window::Model(_) => Some(jiff::SignedDuration::from_hours(7 * 24)),
            Window::Named(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    pub window: Window,
    /// 0..100
    pub percent: f32,
    pub resets: Option<Timestamp>,
    /// Near the limit.
    pub severe: bool,
}

impl Limit {
    /// The share of the window's time gone by `now` (0..1): used further
    /// than this, it runs out before it starts over. None when not known.
    pub fn gone(&self, now: Timestamp) -> Option<f32> {
        let (length, resets) = (self.window.length()?, self.resets?);
        let left = resets.duration_since(now).as_secs_f32() / length.as_secs_f32();
        Some((1.0 - left).clamp(0.0, 1.0))
    }

    /// When it's used up, going on at the rate since it started: only
    /// where that comes before it starts over. Not told in a window's
    /// first twentieth, where a little used would look like a lot.
    pub fn runs_out(&self, now: Timestamp) -> Option<Timestamp> {
        let (length, resets) = (self.window.length()?.as_secs_f64(), self.resets?);
        let left = resets.duration_since(now).as_secs_f64();
        let (elapsed, used) = (length - left, f64::from(self.percent) / 100.0);
        if used >= 1.0 || used <= 0.0 || elapsed < length * 0.05 {
            return None;
        }
        // What's left of it takes as long as what's used took, in proportion.
        let rest = elapsed * (1.0 - used) / used;
        if rest >= left {
            return None;
        }
        now.checked_add(jiff::SignedDuration::try_from_secs_f64(rest).ok()?).ok()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    pub name: &'static str,
    pub limits: Vec<Limit>,
}

/// What to tell of a window, read again.
#[derive(Debug, Clone, PartialEq)]
pub enum Alert {
    /// Nearly used up by now: so many percent.
    Near(f32),
    /// Nearly used up before, it has started over.
    Renewed,
}

/// What changed from one read to the next that's worth a notification:
/// each (assistant, window) that got near its limit, or got out of it.
pub fn alerts(old: &[Provider], new: &[Provider], told: &mut Vec<(&'static str, Window)>) -> Vec<(&'static str, Window, Alert)> {
    let mut found = Vec::new();
    for p in new {
        // An assistant not read before (just started): nothing to tell,
        // only what's near already to remember as told.
        if !old.iter().any(|o| o.name == p.name) {
            told.retain(|(name, _)| *name != p.name);
            told.extend(p.limits.iter().filter(|l| l.severe).map(|l| (p.name, l.window.clone())));
            continue;
        }
        for limit in &p.limits {
            let key = (p.name, limit.window.clone());
            let at = told.iter().position(|k| *k == key);
            match at {
                None if limit.severe => {
                    told.push(key);
                    found.push((p.name, limit.window.clone(), Alert::Near(limit.percent)));
                }
                // Started over only well below: readings around the line
                // (several sessions each telling its own) say nothing.
                Some(at) if limit.percent < 50.0 => {
                    told.remove(at);
                    found.push((p.name, limit.window.clone(), Alert::Renewed));
                }
                _ => {}
            }
        }
    }
    found
}

impl Provider {
    /// How far its fullest window is used.
    pub fn fullest(&self) -> f32 {
        self.limits.iter().map(|l| l.percent).fold(0.0, f32::max)
    }

    /// What the panel shows: the session window, or else the first.
    pub fn headline(&self) -> Option<&Limit> {
        self.limits.iter().find(|l| l.window == Window::Session).or(self.limits.first())
    }

    /// The panel's two bars: the session and the week, or else the first two.
    pub fn pair(&self) -> (f32, f32) {
        let of = |window: Window| self.limits.iter().find(|l| l.window == window).map(|l| l.percent);
        let nth = |n: usize| self.limits.get(n).map_or(0.0, |l| l.percent);
        match (of(Window::Session), of(Window::Weekly)) {
            (None, None) => (nth(0), nth(1)),
            (session, weekly) => (session.unwrap_or(0.0), weekly.unwrap_or(0.0)),
        }
    }
}

/// An assistant's headline window over the last day, by the assistant's
/// name: when read (Unix seconds) and how far used (0..100), oldest first.
pub type History = std::collections::BTreeMap<String, Vec<(i64, f32)>>;

/// How far back the history goes, and the points its curve draws (as
/// many as `sky::Curve` has room for).
const DAY: i64 = 24 * 3600;
const POINTS: i64 = 40;
/// Reads closer than this (the card opened, its refresh pressed) share a
/// sample: the reads come every five minutes.
const APART: i64 = 4 * 60;

/// Adds what was just read to the history and drops what's over a day
/// old; whether anything changed (and so is worth saving).
pub fn record(history: &mut History, read: &[Provider], now: Timestamp) -> bool {
    let now = now.as_second();
    let mut changed = false;
    for p in read {
        let Some(percent) = p.headline().map(|l| l.percent) else { continue };
        let samples = history.entry(p.name.to_string()).or_default();
        match samples.last_mut() {
            // Just read before: the newer share in its place.
            Some((at, last)) if (0..APART).contains(&(now - *at)) => {
                changed |= *last != percent;
                *last = percent;
            }
            _ => {
                samples.push((now, percent));
                changed = true;
            }
        }
    }
    // Older than a day, or (the clock set back) from after now.
    for samples in history.values_mut() {
        let before = samples.len();
        samples.retain(|(at, _)| (0..=DAY).contains(&(now - at)));
        changed |= samples.len() != before;
    }
    let before = history.len();
    history.retain(|_, samples| !samples.is_empty());
    changed | (history.len() != before)
}

/// The last day's samples as a curve's levels (0..1), a point for each
/// 36 minutes up to now: the last read in each, or else the one before
/// it. Nothing for the time before the first sample.
// ponytail: with no reads (computer off) the level stays as last read,
// even over a reset; cut the curve there if that misleads.
pub fn curve(samples: &[(i64, f32)], now: Timestamp) -> Vec<f32> {
    let (now, step) = (now.as_second(), DAY / POINTS);
    let mut levels = Vec::new();
    let mut last = None;
    let mut samples = samples.iter().filter(|(at, _)| (0..=DAY).contains(&(now - at))).peekable();
    for i in 1..=POINTS {
        let end = now - DAY + i * step;
        while let Some((_, percent)) = samples.next_if(|(at, _)| *at <= end) {
            last = Some(percent / 100.0);
        }
        levels.extend(last);
    }
    levels
}

/// A made-up curve for a preview: sessions filling up and starting over,
/// the last one at `percent` now.
/// Made-up limits, for a preview: its screenshots go public.
pub fn preview() -> Vec<Provider> {
    let soon = |hours| jiff::Timestamp::now().checked_add(jiff::SignedDuration::from_hours(hours)).ok();
    let limit = |window, percent, hours| Limit { window, percent, resets: soon(hours), severe: percent >= 90.0 };
    let claude = Provider {
        name: "Claude",
        limits: vec![limit(Window::Session, 31.0, 2), limit(Window::Weekly, 70.0, 50), limit(Window::Model("Opus".into()), 38.0, 50)],
    };
    let named = |name: &str, percent| limit(Window::Named(name.into()), percent, 3);
    let antigravity = Provider { name: "Antigravity", limits: vec![named("Gemini", 82.0), named("Claude", 12.0)] };
    vec![claude, antigravity]
}

pub fn sample_curve(percent: f32) -> Vec<f32> {
    let peaks = [0.55, 0.9, 0.35, 0.7, percent / 100.0];
    (0..POINTS as usize).map(|i| peaks[i / 8] * (i % 8 + 1) as f32 / 8.0).collect()
}

/// The history as kept from one run to the next, in Orbit's own folder.
pub fn load_history() -> History {
    crate::config::private("usage-history.json").and_then(|path| std::fs::read(path).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_history(history: &History) {
    if let Some(path) = crate::config::private("usage-history.json") {
        if let Err(err) = crate::config::write_private(&path, &serde_json::to_vec(history).unwrap_or_default()) {
            tracing::warn!("cannot save the usage history: {err}");
        }
    }
}

/// The output of a script run on the host, in the user's home (a Flatpak
/// doesn't see it); nothing for no output.
async fn home(script: &str, arg: &str) -> Option<String> {
    crate::host::output("sh", &["-c", script, "sh", arg], 5).await.ok().filter(|t| !t.trim().is_empty())
}

/// Every assistant that has told its limits, with them.
pub async fn read() -> Vec<Provider> {
    let (claude, codex, antigravity) = tokio::join!(claude(), codex(), antigravity());
    claude.into_iter().chain(codex).chain(antigravity).filter(|p| !p.limits.is_empty()).collect()
}

/// Inspects Claude Code and Codex state on the host.
pub async fn probe() -> Status {
    let (claude, codex, antigravity) = tokio::join!(probe_claude(), probe_codex(), probe_antigravity());
    Status { claude, codex, antigravity }
}

async fn probe_antigravity() -> AntigravityStatus {
    if let Some(p) = antigravity().await
        && !p.limits.is_empty()
    {
        return AntigravityStatus::Active(p);
    }
    if home(r#"test -d "$HOME/.gemini/antigravity" && echo YES"#, "").await.is_some() {
        AntigravityStatus::Idle
    } else {
        AntigravityStatus::NotFound
    }
}

async fn probe_claude() -> ClaudeStatus {
    if let Some(p) = claude().await
        && !p.limits.is_empty()
    {
        return ClaudeStatus::Active(p);
    }
    let script = r#"if [ -f "$HOME/.claude/settings.json" ]; then printf 'FILE\n'; cat "$HOME/.claude/settings.json"; elif [ -d "$HOME/.claude" ]; then printf 'DIR\n'; fi"#;
    match home(script, "").await {
        Some(out) if out.starts_with("FILE\n") => claude_settings_state(&out["FILE\n".len()..]),
        Some(out) if out.starts_with("DIR") => ClaudeStatus::NeedsSetup { has_existing_status_line: false },
        _ => ClaudeStatus::NotFound,
    }
}

fn claude_settings_state(raw: &str) -> ClaudeStatus {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return ClaudeStatus::NeedsSetup { has_existing_status_line: false };
    };
    match val["statusLine"]["command"].as_str() {
        Some(cmd) if cmd.contains("orbit-status.json") => ClaudeStatus::Configured,
        Some(cmd) if !cmd.trim().is_empty() => ClaudeStatus::NeedsSetup { has_existing_status_line: true },
        _ => ClaudeStatus::NeedsSetup { has_existing_status_line: false },
    }
}

async fn probe_codex() -> CodexStatus {
    if let Some(p) = codex().await
        && !p.limits.is_empty()
    {
        return CodexStatus::Active(p);
    }
    if home(r#"test -d "$HOME/.codex" && echo YES"#, "").await.is_some() {
        CodexStatus::Waiting
    } else {
        CodexStatus::NotFound
    }
}

/// Safely adds or wraps Orbit's status line copy command in `~/.claude/settings.json`.
pub async fn setup_claude() -> Result<(), String> {
    // Told apart: no file yet, and a file that couldn't be read (no right to,
    // or too slow), which must never be taken for none and written over.
    let read = r#"f="$HOME/.claude/settings.json"; if [ -e "$f" ]; then printf 'FILE\n'; cat "$f"; else printf 'NONE\n'; fi"#;
    let out = home(read, "").await.ok_or("~/.claude/settings.json could not be read; add the snippet manually.")?;
    let existing = match out.split_once('\n') {
        Some(("FILE", rest)) => Some(rest),
        Some(("NONE", _)) | None if out.trim() == "NONE" => None,
        _ => return Err("~/.claude/settings.json could not be read; add the snippet manually.".into()),
    };
    let patched = patch_claude_settings(existing)?;
    write_claude_settings(&patched).await
}

fn patch_claude_settings(existing: Option<&str>) -> Result<String, String> {
    let mut root = match existing.map(str::trim).filter(|s| !s.is_empty()) {
        None => serde_json::json!({}),
        Some(s) => serde_json::from_str::<Value>(s)
            .map_err(|err| format!("~/.claude/settings.json is not valid JSON ({err}); add the snippet manually."))?,
    };
    let obj = root
        .as_object_mut()
        .ok_or_else(|| "~/.claude/settings.json is not a JSON object; add the snippet manually.".to_string())?;
    match obj.get_mut("statusLine") {
        None | Some(Value::Null) => {
            obj.insert(
                "statusLine".into(),
                serde_json::json!({ "type": "command", "command": CLAUDE_COMMAND }),
            );
        }
        Some(Value::Object(sl)) => {
            if let Some(kind) = sl.get("type").and_then(Value::as_str)
                && kind != "command"
            {
                return Err(format!("Unsupported statusLine type \"{kind}\" in ~/.claude/settings.json; add the snippet manually."));
            }
            let cmd = sl.get("command").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if !cmd.contains("orbit-status.json") {
                let next_cmd = if cmd.is_empty() {
                    CLAUDE_COMMAND.to_string()
                } else if !cmd.contains([';', '&', '|', '\n']) {
                    format!("umask 077; tee ~/.claude/orbit-status.json | {cmd}")
                } else {
                    format!("umask 077; tee ~/.claude/orbit-status.json | ( {cmd} )")
                };
                sl.insert("type".into(), Value::String("command".into()));
                sl.insert("command".into(), Value::String(next_cmd));
            }
        }
        Some(_) => {
            return Err("Unexpected statusLine format in ~/.claude/settings.json; add the snippet manually.".to_string());
        }
    }
    let mut out = serde_json::to_string_pretty(&root).map_err(|err| err.to_string())?;
    out.push('\n');
    Ok(out)
}

async fn write_claude_settings(content: &str) -> Result<(), String> {
    // Into the file a link points to (dotfiles), not over the link; next to
    // it first, then moved in whole.
    let script = r#"mkdir -p "$HOME/.claude" && f=$(readlink -f "$HOME/.claude/settings.json") && tmp=$(mktemp "$f.orbit.XXXXXX") && { cat > "$tmp" && chmod 600 "$tmp" && mv -f "$tmp" "$f" || { rm -f "$tmp"; exit 1; }; }"#;
    let mut child = crate::host::command("sh")
        .args(["-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|err| format!("sh: {err}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(content.as_bytes()).await.map_err(|err| format!("write: {err}"))?;
        stdin.shutdown().await.map_err(|err| format!("write: {err}"))?;
    }
    match tokio::time::timeout(std::time::Duration::from_secs(5), child.wait_with_output()).await {
        Ok(Ok(out)) if out.status.success() => Ok(()),
        Ok(Ok(out)) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if err.is_empty() { "Failed to write ~/.claude/settings.json".into() } else { err })
        }
        Ok(Err(err)) => Err(format!("sh: {err}")),
        Err(_) => Err("Timed out writing ~/.claude/settings.json".into()),
    }
}

/// A window as last told; one whose reset has passed since starts over.
fn limit(window: Window, percent: f64, resets: Option<Timestamp>) -> Limit {
    let over = resets.is_some_and(|r| r <= Timestamp::now());
    let percent = if over { 0.0 } else { percent.clamp(0.0, 100.0) as f32 };
    Limit { window, percent, resets: resets.filter(|_| !over), severe: percent >= 90.0 }
}

fn title(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

// ---------------------------------------------------------------- Claude

async fn claude() -> Option<Provider> {
    let status = home(r#"test -f "$HOME/$1" && head -c 65536 "$HOME/$1""#, ".claude/orbit-status.json").await?;
    let status: Value = serde_json::from_str(&status).ok()?;
    Some(Provider { name: "Claude", limits: claude_limits(&status["rate_limits"]) })
}

/// The status line's `rate_limits`: {"five_hour", "seven_day", (a model's
/// own week) "seven_day_opus"…: {"used_percentage", "resets_at" (Unix
/// seconds)}}; a window is left out until used.
fn claude_limits(limits: &Value) -> Vec<Limit> {
    let mut found: Vec<Limit> = limits
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, w)| {
            let window = match key.as_str() {
                "five_hour" => Window::Session,
                "seven_day" => Window::Weekly,
                other => Window::Model(title(other.strip_prefix("seven_day_")?)),
            };
            let resets = w["resets_at"].as_i64().and_then(|s| Timestamp::from_second(s).ok());
            Some(limit(window, w["used_percentage"].as_f64()?, resets))
        })
        .collect();
    found.sort_by_key(|l| match l.window {
        Window::Session => 0,
        Window::Weekly => 1,
        Window::Model(_) | Window::Named(_) => 2,
    });
    found
}

// ---------------------------------------------------------------- Codex

/// The limits Codex was last told: the last such line of the latest
/// session log that has one, however long ago (a window whose time is
/// over since then shows as started over). The newest 40 logs are looked
/// at, each from its end, stopping at the first line found.
const CODEX_SCRIPT: &str = r#"ls -t "$HOME"/.codex/sessions/*/*/*/rollout-*.jsonl 2>/dev/null | head -n 40 | while IFS= read -r f; do
        line=$(tac "$f" 2>/dev/null | grep -m 1 -F '"rate_limits":{')
        if [ -n "$line" ]; then printf '%s' "$line" | head -c 65536; break; fi
    done"#;

async fn codex() -> Option<Provider> {
    let line: Value = serde_json::from_str(&home(CODEX_SCRIPT, "").await?).ok()?;
    Some(Provider { name: "Codex", limits: codex_limits(&line) })
}

/// A session log's line: {"timestamp", "payload": {"rate_limits":
/// {"primary", "secondary": {"used_percent", "window_minutes", "resets_at"
/// (Unix seconds), or before that "resets_in_seconds" (from the line's
/// time)}}}}.
fn codex_limits(line: &Value) -> Vec<Limit> {
    let at = line["timestamp"].as_str().and_then(|t| t.parse::<Timestamp>().ok());
    ["primary", "secondary"]
        .iter()
        .filter_map(|key| {
            let w = &line["payload"]["rate_limits"][key];
            let percent = w["used_percent"].as_f64()?;
            // Up to a day long: the session; longer: the week.
            let window = if w["window_minutes"].as_i64().unwrap_or(0) <= 1440 { Window::Session } else { Window::Weekly };
            let resets = match w["resets_at"].as_i64() {
                Some(s) => Timestamp::from_second(s).ok(),
                None => at.zip(w["resets_in_seconds"].as_i64()).and_then(|(at, s)| at.checked_add(jiff::SignedDuration::from_secs(s)).ok()),
            };
            Some(limit(window, percent, resets))
        })
        .collect()
}

// ----------------------------------------------------------- Antigravity

async fn antigravity() -> Option<Provider> {
    // Its running service's own note for local tools: where it listens (on
    // this computer only) and the key it answers to. The key goes to curl
    // on its input, not among its arguments, which other users could read.
    let script = r#"find "$HOME/.gemini/antigravity/daemon" -maxdepth 1 -type f -name 'hub_*.json' -printf '%T@\t%p\n' 2>/dev/null | sort -rn | head -n 3 | cut -f2- | while IFS= read -r f; do
        [ -f "$f" ] || continue
        pid=$(sed -n 's/.*"pid": *\([0-9]*\).*/\1/p' "$f")
        port=$(sed -n 's/.*"httpPort": *\([0-9]*\).*/\1/p' "$f")
        key=$(sed -n 's/.*"csrfToken": *"\([A-Za-z0-9-]*\)".*/\1/p' "$f")
        [ -n "$pid" ] && [ -n "$port" ] && [ -n "$key" ] || continue
        [ -O "/proc/$pid" ] || continue
        grep -qa language_server "/proc/$pid/cmdline" 2>/dev/null || continue
        # Straight to this computer, whatever proxy the session has (the key
        # would go to it in the clear); the next one if this doesn't answer.
        out=$(printf 'header = "X-Codeium-Csrf-Token: %s"\n' "$key" | curl -q -sf --noproxy '*' --connect-timeout 1 -m 1.5 --config - -H 'Content-Type: application/json' -H 'Connect-Protocol-Version: 1' -d '{"metadata":{"ideName":"antigravity","extensionName":"antigravity","locale":"en"}}' "http://127.0.0.1:$port/exa.language_server_pb.LanguageServerService/GetUserStatus") || continue
        [ -n "$out" ] || continue
        printf '%s' "$out" | head -c 1048576
        break
    done"#;
    let status: Value = serde_json::from_str(&home(script, "").await?).ok()?;
    Some(Provider { name: "Antigravity", limits: antigravity_limits(&status) })
}

/// Its status: {"userStatus": {"cascadeModelConfigData":
/// {"clientModelConfigs": [{"label": "Gemini 4 Neon (High)", "quotaInfo":
/// {"remainingFraction" (left out at zero), "resetTime"}}]}}}. Models
/// sharing an allowance tell the same: one bar for each allowance, named
/// by its first model's family ("Gemini", "Claude"). Of the account, its
/// name and address in there, nothing is kept.
fn antigravity_limits(status: &Value) -> Vec<Limit> {
    let mut found: Vec<(String, Limit)> = Vec::new();
    let mut seen: Vec<(String, u64)> = Vec::new();
    for model in status["userStatus"]["cascadeModelConfigData"]["clientModelConfigs"].as_array().into_iter().flatten() {
        let quota = &model["quotaInfo"];
        let Some(resets) = quota["resetTime"].as_str() else { continue };
        let left = quota["remainingFraction"].as_f64().unwrap_or(0.0);
        let allowance = (resets.to_string(), left.to_bits());
        if seen.contains(&allowance) {
            continue;
        }
        // "Gemini 4 Neon (High)": "Gemini", or with another Gemini
        // allowance there already, "Gemini 4 Neon".
        let label = model["label"].as_str().unwrap_or_default();
        let whole = label.split(" (").next().unwrap_or(label).trim();
        let family = whole.split_whitespace().next().unwrap_or_default();
        let name = if found.iter().any(|(n, _)| n == family) { whole } else { family };
        // Nameless, or a name there already: no bar, and its allowance
        // still open to a model that has a name of its own.
        if name.is_empty() || found.iter().any(|(n, _)| n == name) {
            continue;
        }
        seen.push(allowance);
        found.push((name.to_string(), limit(Window::Named(name.to_string()), (1.0 - left) * 100.0, resets.parse().ok())));
    }
    found.into_iter().map(|(_, limit)| limit).take(4).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_antigravity() {
        let status: Value = serde_json::from_str(
            r#"{"userStatus":{"name":"x","email":"x","cascadeModelConfigData":{"clientModelConfigs":[
                {"label":"Gemini 4 Neon (High)","quotaInfo":{"remainingFraction":0.75,"resetTime":"2099-01-01T00:00:00Z"}},
                {"label":"Gemini 4 Neon (Low)","quotaInfo":{"remainingFraction":0.75,"resetTime":"2099-01-01T00:00:00Z"}},
                {"label":"Orchestrator (Neon)","quotaInfo":{"remainingFraction":0.75,"resetTime":"2099-01-01T00:00:00Z"}},
                {"label":"Gemini 4 Hydrogen (Low)","quotaInfo":{"remainingFraction":0.5,"resetTime":"2099-01-01T00:00:00Z"}},
                {"label":"Claude Opus 5.5 (High)","quotaInfo":{"resetTime":"2099-01-01T02:00:00Z"}},
                {"label":"No quota told"}]}}}"#,
        )
        .unwrap();
        let limits = antigravity_limits(&status);
        let named = |n: &str| Window::Named(n.into());
        assert_eq!(limits.iter().map(|l| l.window.clone()).collect::<Vec<_>>(), [named("Gemini"), named("Gemini 4 Hydrogen"), named("Claude")]);
        assert_eq!(limits.iter().map(|l| l.percent).collect::<Vec<_>>(), [25.0, 50.0, 100.0]);
        assert!(limits[2].severe && limits[2].resets.is_some());
        assert!(antigravity_limits(&Value::Null).is_empty());
        // A nameless model doesn't hide the allowance it shares; no name twice.
        let status: Value = serde_json::from_str(
            r#"{"userStatus":{"cascadeModelConfigData":{"clientModelConfigs":[
                {"quotaInfo":{"remainingFraction":0.75,"resetTime":"2099-01-01T00:00:00Z"}},
                {"label":"Gemini 4 Neon (High)","quotaInfo":{"remainingFraction":0.75,"resetTime":"2099-01-01T00:00:00Z"}},
                {"label":"Gemini 4 Neon (Low)","quotaInfo":{"remainingFraction":0.5,"resetTime":"2099-01-01T00:00:00Z"}},
                {"label":"Gemini 4 Neon (Tiny)","quotaInfo":{"remainingFraction":0.25,"resetTime":"2099-01-01T00:00:00Z"}}]}}}"#,
        )
        .unwrap();
        let limits = antigravity_limits(&status);
        assert_eq!(limits.iter().map(|l| l.window.clone()).collect::<Vec<_>>(), [named("Gemini"), named("Gemini 4 Neon")]);
    }

    #[test]
    fn alerts_when_near_and_when_over() {
        let read = |name, session: f32, weekly: f32| Provider {
            name,
            limits: vec![
                Limit { window: Window::Session, percent: session, resets: None, severe: session >= 90.0 },
                Limit { window: Window::Weekly, percent: weekly, resets: None, severe: weekly >= 90.0 },
            ],
        };
        let before = [read("Claude", 80.0, 95.0)];
        // First read, or an assistant new since: quiet.
        let mut told = Vec::new();
        assert!(alerts(&[], &before, &mut told).is_empty());
        assert!(alerts(&before, &[read("Codex", 99.0, 99.0)], &mut told).is_empty());
        // The session got near; the week, near before, isn't told again.
        assert_eq!(alerts(&before, &[read("Claude", 92.0, 96.0)], &mut told), [("Claude", Window::Session, Alert::Near(92.0))]);
        // Readings around the line: neither started over nor near anew.
        assert!(alerts(&before, &[read("Claude", 89.0, 96.0)], &mut told).is_empty());
        assert!(alerts(&before, &[read("Claude", 91.0, 96.0)], &mut told).is_empty());
        assert_eq!(alerts(&before, &[read("Claude", 85.0, 0.0)], &mut told), [("Claude", Window::Weekly, Alert::Renewed)]);
        assert_eq!(alerts(&before, &[read("Claude", 0.0, 0.0)], &mut told), [("Claude", Window::Session, Alert::Renewed)]);
        assert_eq!(alerts(&before, &[read("Claude", 95.0, 0.0)], &mut told), [("Claude", Window::Session, Alert::Near(95.0))]);
        assert_eq!(read("Claude", 85.0, 40.0).fullest(), 85.0);
    }

    #[test]
    fn paces() {
        let now: Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();
        let at = |window, hours| Limit { window, percent: 0.0, resets: now.checked_add(jiff::SignedDuration::from_hours(hours)).ok(), severe: false };
        assert_eq!(at(Window::Session, 5).gone(now), Some(0.0));
        assert!((at(Window::Session, 1).gone(now).unwrap() - 0.8).abs() < 1e-6);
        assert_eq!(at(Window::Weekly, 84).gone(now), Some(0.5));
        // Past its end, or longer ahead than it lasts: within 0..1.
        assert_eq!((at(Window::Session, -1).gone(now), at(Window::Session, 9).gone(now)), (Some(1.0), Some(0.0)));
        assert_eq!(at(Window::Named("Gemini".into()), 1).gone(now), None);
        let pair = |limits: Vec<Limit>| Provider { name: "x", limits }.pair();
        let used = |window, percent| Limit { window, percent, resets: None, severe: false };
        assert_eq!(pair(vec![used(Window::Weekly, 70.0), used(Window::Session, 30.0)]), (30.0, 70.0));
        assert_eq!(pair(vec![used(Window::Named("a".into()), 20.0), used(Window::Named("b".into()), 40.0)]), (20.0, 40.0));
        assert_eq!(pair(vec![used(Window::Weekly, 70.0)]), (0.0, 70.0));
    }

    #[test]
    fn forecasts() {
        let now: Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();
        let after = |minutes| now.checked_add(jiff::SignedDuration::from_mins(minutes)).unwrap();
        let at = |window, percent, minutes| Limit { window, percent, resets: Some(after(minutes)), severe: false };
        // Two of its five hours gone, half used: the rest takes two more.
        assert_eq!(at(Window::Session, 50.0, 180).runs_out(now), Some(after(120)));
        // A week half gone, 80% used: 21 hours left of it.
        assert_eq!(at(Window::Weekly, 80.0, 84 * 60).runs_out(now), Some(after(21 * 60)));
        // Behind its pace, or right on it: it lasts.
        assert_eq!(at(Window::Session, 30.0, 180).runs_out(now), None);
        assert_eq!(at(Window::Session, 40.0, 180).runs_out(now), None);
        // Just started over (10 of 300 minutes in): no guessing yet.
        assert_eq!(at(Window::Session, 20.0, 290).runs_out(now), None);
        assert!(at(Window::Session, 20.0, 270).runs_out(now).is_some());
        // Its length not known, no end told, used up, untouched, or over.
        assert_eq!(at(Window::Named("Gemini".into()), 90.0, 60).runs_out(now), None);
        assert_eq!(Limit { resets: None, ..at(Window::Session, 90.0, 60) }.runs_out(now), None);
        assert_eq!(at(Window::Session, 100.0, 60).runs_out(now), None);
        assert_eq!(at(Window::Session, 0.0, 60).runs_out(now), None);
        assert_eq!(at(Window::Session, 90.0, -5).runs_out(now), None);
    }

    #[test]
    fn keeps_a_day_of_history() {
        let start: Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();
        let after = |minutes| start.checked_add(jiff::SignedDuration::from_mins(minutes)).unwrap();
        let read = |name, session: f32| Provider {
            name,
            limits: vec![
                Limit { window: Window::Weekly, percent: 99.0, resets: None, severe: true },
                Limit { window: Window::Session, percent: session, resets: None, severe: false },
            ],
        };
        let mut history = History::new();
        // The session's share is kept, not the week's before it.
        assert!(record(&mut history, &[read("Claude", 10.0), read("Codex", 5.0)], start));
        assert_eq!(history["Claude"], [(start.as_second(), 10.0)]);
        // Read again a minute later: the same sample, at its newer share;
        // nothing to save when that's the same too.
        assert!(record(&mut history, &[read("Claude", 12.0)], after(1)));
        assert!(!record(&mut history, &[read("Claude", 12.0)], after(2)));
        assert_eq!(history["Claude"], [(start.as_second(), 12.0)]);
        assert!(record(&mut history, &[read("Claude", 20.0)], after(5)));
        assert_eq!(history["Claude"].len(), 2);
        // A day on: the first sample is dropped, and Codex, not read since.
        assert!(record(&mut history, &[read("Claude", 30.0)], after(24 * 60 + 3)));
        assert_eq!(history["Claude"], [(after(5).as_second(), 20.0), (after(24 * 60 + 3).as_second(), 30.0)]);
        assert!(!history.contains_key("Codex"));
        // An assistant with no window told leaves no sample.
        assert!(!record(&mut history, &[Provider { name: "Codex", limits: Vec::new() }], after(24 * 60 + 3)));
        assert!(!history.contains_key("Codex"));
    }

    #[test]
    fn draws_the_history_as_forty_points() {
        let now: Timestamp = "2026-01-02T00:00:00Z".parse().unwrap();
        let ago = |minutes: i64| now.as_second() - minutes * 60;
        // A sample every five minutes of the day, rising: forty points,
        // each the last of its 36 minutes, the newest at the end.
        let day: Vec<(i64, f32)> = (0..=288).rev().map(|i| (ago(i * 5), 100.0 - i as f32 * 100.0 / 288.0)).collect();
        let levels = curve(&day, now);
        assert_eq!(levels.len(), 40);
        assert_eq!(levels[39], 1.0);
        assert!(levels.windows(2).all(|w| w[0] < w[1]) && levels.iter().all(|l| (0.0..=1.0).contains(l)));
        // Only the last two hours known: the points of that time, the
        // gap between the reads filled with the one before.
        let late = [(ago(26 * 60), 90.0), (ago(110), 20.0), (ago(10), 60.0)];
        assert_eq!(curve(&late, now), [0.2, 0.2, 0.2, 0.6]);
        assert!(curve(&[], now).is_empty());
        let made = sample_curve(31.0);
        assert_eq!((made.len(), made[39]), (40, 0.31));
    }

    #[test]
    fn finds_the_last_codex_limits() {
        // Sessions as Codex keeps them, the newest two without limits.
        let home = std::env::temp_dir().join(format!("orbit test codex {}", std::process::id()));
        let day = home.join(".codex/sessions/2026/01/02");
        std::fs::create_dir_all(&day).unwrap();
        let told = |n: u32| format!(r#"{{"timestamp":"2026-01-02T00:00:00Z","payload":{{"rate_limits":{{"primary":{{"used_percent":{n}}}}}}}}}"#);
        let quiet = r#"{"payload":{"text":"he said \"rate_limits\":{ and \"rate_limits\":null"}}"#;
        let logs = [
            ("rollout-2026-01-02T01-00-00-a.jsonl", format!("{}\n{quiet}\n", told(1))),
            ("rollout-2026-01-02T02-00-00-b.jsonl", format!("{}\n{quiet}\n{}\n{quiet}\n", told(2), told(3))),
            ("rollout-2026-01-02T03-00-00-c.jsonl", format!("{quiet}\n")),
            ("rollout-2026-01-02T04-00-00-d.jsonl", String::new()),
        ];
        for (i, (name, text)) in logs.iter().enumerate() {
            let file = std::fs::File::create(day.join(name)).unwrap();
            std::io::Write::write_all(&mut &file, text.as_bytes()).unwrap();
            // Written a minute apart, the last the newest.
            file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000 + i as u64 * 60)).unwrap();
        }
        let run = || std::process::Command::new("sh").args(["-c", CODEX_SCRIPT]).env("HOME", &home).output().unwrap();
        let out = run();
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout), told(3));
        // No session at all: nothing, and no failure.
        std::fs::remove_dir_all(home.join(".codex")).unwrap();
        let out = run();
        assert!(out.status.success() && out.stdout.is_empty());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn reads_claude() {
        let status: Value = serde_json::from_str(
            r#"{"model":{"id":"x"},"rate_limits":{"seven_day":{"used_percentage":91.5,"resets_at":4102444800},
                "five_hour":{"used_percentage":23.5,"resets_at":4102444800},
                "seven_day_opus":{"used_percentage":38,"resets_at":1000},
                "spend_limit":{"used_percentage":62.8,"resets_at":4102444800}}}"#,
        )
        .unwrap();
        let limits = claude_limits(&status["rate_limits"]);
        assert_eq!(limits.iter().map(|l| l.window.clone()).collect::<Vec<_>>(), [Window::Session, Window::Weekly, Window::Model("Opus".into())]);
        assert_eq!((limits[0].percent, limits[0].severe, limits[1].severe), (23.5, false, true));
        // Its reset long past: started over.
        assert_eq!((limits[2].percent, limits[2].resets), (0.0, None));
        assert!(claude_limits(&Value::Null).is_empty());
    }

    #[test]
    fn reads_codex() {
        let line: Value = serde_json::from_str(
            r#"{"timestamp":"2099-01-01T00:00:00Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{
                "primary":{"used_percent":12,"window_minutes":300,"resets_in_seconds":600},
                "secondary":{"used_percent":95,"window_minutes":10080,"resets_at":4102444800}}}}"#,
        )
        .unwrap();
        let limits = codex_limits(&line);
        assert_eq!(limits.iter().map(|l| l.window.clone()).collect::<Vec<_>>(), [Window::Session, Window::Weekly]);
        assert_eq!(limits[0].resets, Some("2099-01-01T00:10:00Z".parse().unwrap()));
        assert!(limits[1].severe && !limits[0].severe);
    }

    #[test]
    fn patches_claude_settings() {
        let fresh: Value = serde_json::from_str(&patch_claude_settings(None).unwrap()).unwrap();
        assert_eq!(fresh["statusLine"]["type"], "command");
        assert_eq!(fresh["statusLine"]["command"], CLAUDE_COMMAND);

        let without: Value = serde_json::from_str(&patch_claude_settings(Some(r#"{"theme":"dark"}"#)).unwrap()).unwrap();
        assert_eq!(without["theme"], "dark");
        assert_eq!(without["statusLine"]["command"], CLAUDE_COMMAND);

        let simple: Value = serde_json::from_str(
            &patch_claude_settings(Some(r#"{"statusLine":{"type":"command","command":"my-status","padding":0}}"#)).unwrap(),
        )
        .unwrap();
        assert_eq!(simple["statusLine"]["padding"], 0);
        assert_eq!(simple["statusLine"]["command"], "umask 077; tee ~/.claude/orbit-status.json | my-status");

        let compound: Value = serde_json::from_str(
            &patch_claude_settings(Some(r#"{"statusLine":{"type":"command","command":"foo && bar"}}"#)).unwrap(),
        )
        .unwrap();
        assert_eq!(compound["statusLine"]["command"], "umask 077; tee ~/.claude/orbit-status.json | ( foo && bar )");

        let already: Value = serde_json::from_str(
            &patch_claude_settings(Some(r#"{"statusLine":{"type":"command","command":"tee ~/.claude/orbit-status.json | my-status"}}"#))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(already["statusLine"]["command"], "tee ~/.claude/orbit-status.json | my-status");

        assert!(patch_claude_settings(Some("{bad json")).is_err());
        assert!(patch_claude_settings(Some(r#"{"statusLine":{"type":"script","command":"x"}}"#)).is_err());
    }

    #[test]
    fn classifies_claude_settings_state() {
        assert_eq!(
            claude_settings_state(r#"{"statusLine":{"type":"command","command":"umask 077; tee ~/.claude/orbit-status.json >/dev/null"}}"#),
            ClaudeStatus::Configured
        );
        assert_eq!(
            claude_settings_state(r#"{"statusLine":{"type":"command","command":"my-status"}}"#),
            ClaudeStatus::NeedsSetup { has_existing_status_line: true }
        );
        assert_eq!(
            claude_settings_state(r#"{"theme":"dark"}"#),
            ClaudeStatus::NeedsSetup { has_existing_status_line: false }
        );
        assert_eq!(
            claude_settings_state("{bad json"),
            ClaudeStatus::NeedsSetup { has_existing_status_line: false }
        );
    }
}
