// SPDX-License-Identifier: GPL-3.0-only

//! The user's script cards: a command's output drawn as a card, as waybar's
//! custom modules or Argos do. JSON (see `Output`) or plain text, a row a line.

use std::time::Instant;

/// Visual tone for a script card header dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Ok,
    Warn,
    Error,
}

/// What a script printed. Every field may be left out.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Output {
    pub title: Option<String>,
    /// A symbolic icon's name.
    pub icon: Option<String>,
    pub text: Option<String>,
    pub lines: Vec<Line>,
    /// 0 to 1: a bar.
    pub progress: Option<f32>,
    pub tone: Option<Tone>,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Line {
    pub icon: Option<String>,
    pub text: String,
    pub detail: Option<String>,
    /// Run when the row is clicked.
    pub command: Option<String>,
    /// Copied to the clipboard when the row is clicked (if `command` is None).
    pub copy: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Action {
    pub label: String,
    pub icon: Option<String>,
    pub command: String,
}

/// A card's latest output, and whether a run is under way.
#[derive(Debug, Default)]
pub struct State {
    pub out: Option<Result<Output, String>>,
    /// When the last run started.
    pub at: Option<Instant>,
    pub busy: bool,
}

const ROWS: usize = 12;

/// Strips ANSI CSI (`\x1b[...`) and OSC (`\x1b]...`) escape sequences.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    while let Some(next) = chars.next() {
                        if ('\u{40}'..='\u{7e}').contains(&next) {
                            break;
                        }
                    }
                    continue;
                }
                Some(']') => {
                    chars.next();
                    while let Some(next) = chars.next() {
                        if next == '\x07' {
                            break;
                        }
                        if next == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                    continue;
                }
                _ => {}
            }
        }
        out.push(c);
    }
    out
}

/// JSON when it reads as such; otherwise each line of text a row. Long
/// text is cut: the card stays a card.
pub fn parse(stdout: &str) -> Output {
    let parsed = serde_json::from_str::<Output>(stdout.trim());
    let is_json = parsed.is_ok();
    let mut out = parsed.unwrap_or_else(|_| Output {
        lines: stdout
            .lines()
            .map(|l| strip_ansi(l.trim_end()))
            .filter(|l| !l.trim().is_empty())
            .map(|l| Line { text: l, ..Line::default() })
            .collect(),
        ..Output::default()
    });
    let cap = |s: &mut String, n: usize| {
        if let Some((at, _)) = s.char_indices().nth(n) {
            s.truncate(at);
            s.push('…');
        }
    };
    if let Some(title) = &mut out.title {
        *title = strip_ansi(title);
    }
    for s in [&mut out.title, &mut out.icon].into_iter().flatten() {
        cap(s, 60);
    }
    if let Some(text) = &mut out.text {
        *text = strip_ansi(text);
        cap(text, 400);
    }
    out.lines.truncate(ROWS);
    for line in &mut out.lines {
        if is_json {
            line.text = strip_ansi(&line.text);
        }
        cap(&mut line.text, 120);
        if let Some(detail) = &mut line.detail {
            *detail = strip_ansi(detail);
            cap(detail, 120);
        }
        if let Some(copy) = &mut line.copy {
            cap(copy, 400);
        }
    }
    out.actions.truncate(6);
    out.actions.retain(|a| !a.command.trim().is_empty());
    for a in &mut out.actions {
        a.label = strip_ansi(&a.label);
        cap(&mut a.label, 30);
    }
    out.progress = out.progress.filter(|p| p.is_finite()).map(|p| p.clamp(0.0, 1.0));
    out
}

/// Runs the card's command through `sh -c` on the host, five seconds at
/// most: its output, or its error output's first line.
pub async fn run(command: String) -> Result<Output, String> {
    match crate::host::output("sh", &["-c", &command], 5).await {
        Ok(stdout) => Ok(parse(&stdout)),
        Err(err) => Err(err.lines().next().unwrap_or_default().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_full() {
        let out = parse(
            r#"{"title":"Disk","icon":"drive-harddisk-symbolic","text":"42 GB free","progress":0.7,
                "lines":[{"icon":"folder-symbolic","text":"/home","detail":"120 GB","command":"xdg-open ~"}],
                "actions":[{"label":"Clean","icon":"user-trash-symbolic","command":"rm -rf ~/.cache/thumbnails"}]}"#,
        );
        assert_eq!(out.title.as_deref(), Some("Disk"));
        assert_eq!(out.progress, Some(0.7));
        assert_eq!(out.lines[0].command.as_deref(), Some("xdg-open ~"));
        assert_eq!(out.actions[0].label, "Clean");
    }

    #[test]
    fn json_partial() {
        let out = parse(r#"{"text":"hi","progress":3,"lines":[{"detail":"no text"}],"actions":[{"label":"no command"}]}"#);
        assert_eq!(out.text.as_deref(), Some("hi"));
        assert_eq!(out.title, None);
        assert_eq!(out.progress, Some(1.0));
        assert_eq!(out.lines.len(), 1);
        assert!(out.actions.is_empty());
    }

    #[test]
    fn plain_text() {
        let text: String = (1..=20).map(|i| format!("line {i}\n")).collect();
        let out = parse(&format!("\n{text}"));
        assert_eq!(out.lines.len(), ROWS);
        assert_eq!(out.lines[0].text, "line 1");
        assert_eq!(out.title, None);
        // A bare JSON value isn't a card: shown as text.
        assert_eq!(parse("42").lines[0].text, "42");
    }

    #[test]
    fn garbage() {
        let long = "x".repeat(500);
        let out = parse(&format!("{{\"title\": oops\n{long}\n\u{1b}[31mred\u{1b}[0m"));
        assert_eq!(out.lines.len(), 3);
        assert_eq!(out.lines[1].text.chars().count(), 121);
        assert_eq!(out.lines[2].text, "red");
        assert_eq!(parse(""), Output::default());
    }

    #[test]
    fn ansi_copy_and_tone() {
        assert_eq!(strip_ansi("\x1b[1;32mOK\x1b[0m \x1b]0;title\x07done"), "OK done");
        assert_eq!(strip_ansi("\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\"), "link");

        let out = parse(
            r#"{"title":"\u001b[33mBuild\u001b[0m","tone":"warn","lines":[{"text":"Commit","detail":"abc1234","copy":"abc1234"}]}"#,
        );
        assert_eq!(out.title.as_deref(), Some("Build"));
        assert_eq!(out.tone, Some(Tone::Warn));
        assert_eq!(out.lines[0].copy.as_deref(), Some("abc1234"));

        assert_eq!(parse(r#"{"tone":"ok"}"#).tone, Some(Tone::Ok));
        assert_eq!(parse(r#"{"tone":"error"}"#).tone, Some(Tone::Error));
    }
}
