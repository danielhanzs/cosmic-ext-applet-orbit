// SPDX-License-Identifier: GPL-3.0-only

//! Local Home Assistant LAN integration: reads entity states and toggles
//! lights, switches, fans, and scenes over the local REST API using `curl`.
//! The bearer token is passed via stdin (`-K -`) so it never appears in argv.

use serde_json::Value;

use crate::i18n::T;

/// One Home Assistant entity displayed in Orbit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entity {
    pub entity_id: String,
    pub domain: String,
    pub name: String,
    pub state: String,
    pub unit: String,
}

impl Entity {
    pub fn is_toggleable(&self) -> bool {
        matches!(
            self.domain.as_str(),
            "light" | "switch" | "input_boolean" | "fan" | "scene" | "script" | "automation"
        )
    }

    pub fn is_on(&self) -> bool {
        self.state.eq_ignore_ascii_case("on")
    }

    pub fn display_state(&self) -> String {
        if self.unit.is_empty() {
            self.state.clone()
        } else {
            format!("{} {}", self.state, self.unit)
        }
    }
}

/// An entity as `/api/states` lists it.
#[derive(serde::Deserialize)]
struct State {
    entity_id: String,
    state: Option<String>,
    #[serde(default)]
    attributes: Attributes,
}

#[derive(serde::Deserialize, Default)]
struct Attributes {
    friendly_name: Option<String>,
    unit_of_measurement: Option<String>,
}

/// Parses `/api/states` JSON, filtering to `wanted_ids` in their order (or
/// returning the first lights, switches, scenes and sensors when there are
/// none). An entity that isn't as expected is left out, not the whole list.
pub fn parse_states(raw: &str, wanted_ids: &[String]) -> Result<Vec<Entity>, String> {
    let items: Vec<Value> = serde_json::from_str(raw).map_err(|_| T.ha_bad_answer.to_string())?;
    let wanted: Vec<&str> = wanted_ids.iter().map(|id| id.trim()).filter(|id| !id.is_empty()).collect();
    let place = |id: &str| wanted.iter().position(|w| w.eq_ignore_ascii_case(id));
    let mut out: Vec<Entity> = items
        .into_iter()
        .filter_map(|item| serde_json::from_value::<State>(item).ok())
        .map(|item| Entity {
            domain: item.entity_id.split('.').next().unwrap_or_default().to_string(),
            name: item.attributes.friendly_name.unwrap_or_else(|| item.entity_id.clone()),
            state: item.state.unwrap_or_else(|| "unknown".into()),
            unit: item.attributes.unit_of_measurement.unwrap_or_default(),
            entity_id: item.entity_id,
        })
        .filter(|e| if wanted.is_empty() { matches!(e.domain.as_str(), "light" | "switch" | "scene" | "sensor") } else { place(&e.entity_id).is_some() })
        .collect();
    if wanted.is_empty() {
        // ponytail: the first dozen; the ones wanted are named in the settings.
        out.truncate(12);
    } else {
        out.sort_by_key(|e| place(&e.entity_id));
    }
    Ok(out)
}

/// Validates a Home Assistant base URL: `http://` or `https://`, host present,
/// no embedded credentials, query string, fragment, or control characters.
pub(crate) fn validate_base_url(base_url: &str) -> Result<String, String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(T.ha_bad_answer.to_string());
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| T.ha_bad_answer.to_string())?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(T.ha_bad_answer.to_string());
    }
    Ok(parsed.as_str().trim_end_matches('/').to_string())
}

/// Sanitizes a value for curl's `-K -` quoted config syntax (`"..."`),
/// stripping characters that could escape quotes or inject config directives.
pub(crate) fn sanitize_curl_config_value(value: &str) -> String {
    value.replace(['\r', '\n', '"', '\\'], "")
}

async fn curl_ha(url: &str, token: &str, body: Option<&str>) -> Result<String, String> {
    use tokio::io::AsyncWriteExt;
    // "-q" first: no curlrc of the user's (a proxy, "insecure") applies to
    // a request that carries the token. Web addresses only, and an answer
    // of a size a list of states has. Both URL and Authorization header go
    // through stdin (-K -) so neither is visible in process listings.
    let mut args = vec![
        "-q",
        "-sS",
        "--globoff",
        "--fail-with-body",
        "--max-time",
        "5",
        "--proto",
        "=http,https",
        "--max-filesize",
        "16000000",
        "-K",
        "-",
    ];
    if body.is_some() {
        args.extend(["-X", "POST", "-H", "Content-Type: application/json", "-d"]);
    }
    let mut cmd = crate::host::command("curl");
    cmd.args(&args);
    if let Some(b) = body {
        cmd.arg(b);
    }
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|e| format!("curl: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let safe_url = sanitize_curl_config_value(url);
        let safe_token = sanitize_curl_config_value(token);
        let cfg = format!("url = \"{safe_url}\"\nheader = \"Authorization: Bearer {safe_token}\"\n");
        _ = stdin.write_all(cfg.as_bytes()).await;
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(6), child.wait_with_output())
        .await
        .map_err(|_| T.ha_no_answer.to_string())?
        .map_err(|e| format!("curl: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { T.ha_no_answer.to_string() } else { err })
    }
}

/// Fetches configured entity states from Home Assistant; none where it
/// isn't set up yet.
pub async fn fetch_states(base_url: String, token: String, wanted_ids: Vec<String>) -> Result<Vec<Entity>, String> {
    if base_url.trim().is_empty() || token.trim().is_empty() {
        return Ok(Vec::new());
    }
    let base = validate_base_url(&base_url)?;
    let url = format!("{base}/api/states");
    let raw = curl_ha(&url, token.trim(), None).await?;
    parse_states(&raw, &wanted_ids)
}

/// The service that switches an entity: a scene or a script is only ever
/// turned on; anything else is toggled by its card's switch, and turned on
/// by a scene of Orbit's (`on`), which sets things and so may come twice.
fn service(entity_id: &str, on: bool) -> (&str, &'static str) {
    let domain = entity_id.split('.').next().unwrap_or("homeassistant");
    (domain, if on || matches!(domain, "scene" | "script") { "turn_on" } else { "toggle" })
}

/// Toggles an entity, or turns it on (see `service`).
pub async fn switch_entity(base_url: String, token: String, entity_id: String, on: bool) -> Result<(), String> {
    if base_url.trim().is_empty() || token.trim().is_empty() {
        return Ok(());
    }
    let base = validate_base_url(&base_url)?;
    // "domain.name", of letters, digits and "_": nothing else of an id goes
    // into the address asked with the token.
    let word = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if !entity_id.split_once('.').is_some_and(|(domain, name)| word(domain) && word(name)) {
        return Err(format!("{entity_id}?"));
    }
    let (domain, service) = service(&entity_id, on);
    let url = format!("{base}/api/services/{domain}/{service}");
    let body = serde_json::json!({ "entity_id": entity_id }).to_string();
    curl_ha(&url, token.trim(), Some(&body)).await.map(|_| ())
}

/// Made-up entities for a preview's screenshots.
pub fn preview() -> Vec<Entity> {
    let entity = |id: &str, name: &str, state: &str, unit: &str| Entity {
        entity_id: id.into(),
        domain: id.split('.').next().unwrap_or_default().into(),
        name: name.into(),
        state: state.into(),
        unit: unit.into(),
    };
    vec![
        entity("light.desk", "Desk lamp", "on", ""),
        entity("switch.heater", "Heater", "off", ""),
        entity("scene.movie", "Movie night", "scening", ""),
        entity("sensor.living_room", "Living room", "21.5", "\u{b0}C"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_filters_entities() {
        let raw = r#"[
            {"entity_id": "light.desk", "state": "on", "attributes": {"friendly_name": "Desk Lamp"}},
            {"entity_id": "sensor.temp", "state": "22.4", "attributes": {"friendly_name": "Office Temp", "unit_of_measurement": "°C"}},
            {"entity_id": "scene.focus", "state": "scening", "attributes": {"friendly_name": "Focus Scene"}}
        ]"#;
        let list = parse_states(raw, &["sensor.temp".into(), "light.desk".into()]).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].entity_id, "sensor.temp");
        assert_eq!(list[0].display_state(), "22.4 °C");
        assert!(!list[0].is_toggleable());
        assert_eq!(list[1].entity_id, "light.desk");
        assert!(list[1].is_on());
        assert!(list[1].is_toggleable());
    }

    #[test]
    fn a_scene_turns_on_what_a_switch_toggles() {
        assert_eq!(service("light.desk", false), ("light", "toggle"));
        assert_eq!(service("light.desk", true), ("light", "turn_on"));
        assert_eq!(service("scene.focus", false), ("scene", "turn_on"));
        assert_eq!(service("script.goodnight", false), ("script", "turn_on"));
    }

    #[test]
    fn without_a_wanted_list_a_dozen_of_the_usual_kinds() {
        let many: Vec<String> = (0..20).map(|i| format!(r#"{{"entity_id": "light.l{i}", "state": "off"}}"#)).collect();
        let raw = format!(r#"[{{"entity_id": "person.me", "state": "home"}}, {}]"#, many.join(","));
        let list = parse_states(&raw, &[]).unwrap();
        assert_eq!(list.len(), 12);
        assert!(list.iter().all(|e| e.domain == "light" && e.name == e.entity_id));
        assert!(parse_states("not json", &[]).is_err());
    }

    #[test]
    fn validates_ha_base_url_and_sanitizes_curl_config() {
        assert_eq!(validate_base_url("http://homeassistant.local:8123/").unwrap(), "http://homeassistant.local:8123");
        assert!(validate_base_url("file:///etc/passwd").is_err());
        assert!(validate_base_url("https://user:pass@ha.local").is_err());
        assert!(validate_base_url("https://ha.local?foo=bar").is_err());
        assert!(validate_base_url("https://ha.local\n--next").is_err());
        assert_eq!(sanitize_curl_config_value("tok\\\"en\r\nnext"), "tokennext");
    }
}
