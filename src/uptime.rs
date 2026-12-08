// SPDX-License-Identifier: GPL-3.0-only

//! Server & endpoint uptime/ping monitor: checks HTTP(S) URLs via `curl` and
//! hostnames/IPs via `ping`, returning reachability and latency in ms.

use serde::{Deserialize, Serialize};

/// One configured endpoint to monitor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub name: String,
    pub target: String,
}

/// Latest probe result for an endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub name: String,
    pub target: String,
    pub up: bool,
    pub detail: String,
}

/// Parses `curl -w "%{http_code} %{time_total}"` output.
pub fn parse_curl(out: &str) -> (bool, Option<u16>, Option<u64>) {
    let mut parts = out.split_whitespace();
    let code: Option<u16> = parts.next().and_then(|s| s.parse().ok()).filter(|&c| c > 0);
    let latency_ms = parts
        .next()
        .and_then(|s| s.replace(',', ".").parse::<f64>().ok())
        .map(|secs| (secs * 1000.0).round() as u64);
    let up = code.is_some_and(|c| (200..400).contains(&c));
    (up, code, latency_ms)
}

/// Parses `ping -c 1` output for `time=12.3 ms`.
pub fn parse_ping(out: &str) -> Option<u64> {
    for line in out.lines() {
        if let Some(idx) = line.find("time=") {
            let rest = &line[idx + 5..];
            let num = rest.split_whitespace().next()?;
            if let Ok(ms) = num.replace(',', ".").parse::<f64>() {
                return Some(ms.round() as u64);
            }
        }
    }
    None
}

/// Probes a single endpoint.
pub async fn check_one(ep: &Endpoint) -> Status {
    let target = ep.target.trim();
    let name = if ep.name.trim().is_empty() { target } else { ep.name.trim() };
    // What went wrong in a program's own words, or a dash where it said nothing.
    let why = |err: String| err.lines().next().filter(|line| !line.is_empty()).unwrap_or("\u{2014}").to_string();
    let (up, detail) = if target.starts_with("http://") || target.starts_with("https://") {
        // One address as written ("[1-254]" is no range of them), over the web only, redirects too.
        let web = ["--globoff", "--proto", "=http,https", "--proto-redir", "=http,https"];
        let args = [&["-q", "-sS", "-o", "/dev/null", "-w", "%{http_code} %{time_total}", "--max-time", "5", "-L"][..], &web, &["--", target]].concat();
        match crate::host::output("curl", &args, 6).await {
            Ok(out) => match parse_curl(&out) {
                (up, Some(code), Some(ms)) => (up, format!("HTTP {code} \u{b7} {ms} ms")),
                (up, Some(code), None) => (up, format!("HTTP {code}")),
                _ => (false, "\u{2014}".into()),
            },
            Err(err) => (false, why(err)),
        }
    } else {
        // "--": a target is never read as one of ping's options.
        match crate::host::output("ping", &["-c", "1", "-W", "3", "--", target], 5).await {
            Ok(out) => (true, parse_ping(&out).map_or_else(String::new, |ms| format!("{ms} ms"))),
            Err(err) => (false, why(err)),
        }
    };
    Status { name: name.into(), target: target.into(), up, detail }
}

/// Probes all endpoints concurrently.
pub async fn check_all(endpoints: Vec<Endpoint>) -> Vec<Status> {
    let futs = endpoints.iter().map(check_one);
    futures::future::join_all(futs).await
}

/// Made-up results for a preview's screenshots.
pub fn preview() -> Vec<Status> {
    let status = |name: &str, target: &str, up, detail: &str| Status { name: name.into(), target: target.into(), up, detail: detail.into() };
    vec![
        status("Website", "https://example.com", true, "HTTP 200 \u{b7} 84 ms"),
        status("API", "https://api.example.com/health", true, "HTTP 200 \u{b7} 132 ms"),
        status("NAS", "nas.example.lan", false, "\u{2014}"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_curl_and_ping() {
        assert_eq!(parse_curl("200 0.0423"), (true, Some(200), Some(42)));
        assert_eq!(parse_curl("301 0.1200"), (true, Some(301), Some(120)));
        assert_eq!(parse_curl("503 0.2500"), (false, Some(503), Some(250)));
        assert_eq!(parse_curl("000 5.001"), (false, None, Some(5001)));

        let ping_out = "64 bytes from 1.1.1.1: icmp_seq=1 ttl=58 time=14.6 ms\n";
        assert_eq!(parse_ping(ping_out), Some(15));
        assert_eq!(parse_ping("no reply"), None);
    }
}
