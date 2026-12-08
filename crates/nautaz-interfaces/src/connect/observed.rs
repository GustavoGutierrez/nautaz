//! Spec 042 C03: hosts observed by `nautaz mcp`.
//!
//! The stdio server records who called it (the MCP `clientInfo`, from `initialize` or the
//! 2026-07-28 `_meta`) in `<config>/mcp-clients/<slug>.json`: sanitized name and version,
//! protocol era, first and last time seen and the last `tools/call`. Never arguments,
//! results, environment or paths. "Agent connected" needs such an observation; the label
//! a client sends is attribution only and never grants anything.

use serde_json::{Value, json};

pub const MCP_CLIENTS_DIR: &str = "mcp-clients";
/// `_meta` key of the client identity in MCP 2026-07-28 requests.
pub const META_CLIENT_INFO: &str = "io.modelcontextprotocol/clientInfo";
/// `NAUTAZ_MCP_OBSERVE=0` turns recording off (used by `nautaz doctor` for its own child).
pub const ENV_OBSERVE: &str = "NAUTAZ_MCP_OBSERVE";
/// `tools/call` timestamps are written at most this often.
pub const TOOL_CALL_THROTTLE_MS: u64 = 5_000;
const NAME_MAX: usize = 64;
const VERSION_MAX: usize = 32;

/// Host names reported in `clientInfo.name` → adapter. First match wins; the patterns are
/// lowercase substrings. Verified against real hosts before release (spec 042 C01).
pub const HOST_NAMES: &[(&str, &[&str])] = &[
    ("claude-code", &["claude-code", "claude"]),
    ("codex", &["codex"]),
    ("cursor", &["cursor"]),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInfo {
    pub name: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub name: String,
    pub version: Option<String>,
    pub era: String,
    pub first_seen_at: u64,
    pub last_seen_at: u64,
    pub last_tool_call_at: Option<u64>,
}

/// What the server should write after one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touch {
    pub slug: String,
    pub info: ClientInfo,
    pub era: &'static str,
    pub tool_call: bool,
}

const LEGACY_ERA: &str = "2025-11-25";
const MODERN_ERA: &str = "2026-07-28";

fn keep(raw: &str, max: usize) -> Option<String> {
    let kept: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ' ' | '-'))
        .take(max)
        .collect();
    let trimmed = kept.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// `[A-Za-z0-9._ -]`, at most 64 characters, trimmed; `None` when nothing is left.
pub fn sanitize_name(raw: &str) -> Option<String> {
    keep(raw, NAME_MAX)
}

/// Same alphabet as names, at most 32 characters.
pub fn sanitize_version(raw: &str) -> Option<String> {
    keep(raw, VERSION_MAX)
}

/// File name stem for a sanitized name: lowercase `[a-z0-9._-]`, never starting with `.`.
pub fn slug(name: &str) -> Option<String> {
    let lowered: String = name
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') => {
                Some(c.to_ascii_lowercase())
            }
            _ => None,
        })
        .take(NAME_MAX)
        .collect();
    let trimmed = lowered.trim_start_matches(['.', '-']);
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

pub fn adapter_for_host(name: &str) -> Option<&'static str> {
    let lowered = name.to_ascii_lowercase();
    HOST_NAMES
        .iter()
        .find(|(_, patterns)| patterns.iter().any(|pattern| lowered.contains(pattern)))
        .map(|(adapter, _)| *adapter)
}

/// `clientInfo` of a request: `initialize` `params.clientInfo`, or the modern `_meta` key.
pub fn client_info(method: &str, params: Option<&Value>, modern: bool) -> Option<ClientInfo> {
    let params = params?;
    let info = if method == "initialize" {
        params.get("clientInfo")?
    } else if modern {
        params.get("_meta")?.get(META_CLIENT_INFO)?
    } else {
        return None;
    };
    let name = sanitize_name(info.get("name")?.as_str()?)?;
    let version = info
        .get("version")
        .and_then(Value::as_str)
        .and_then(sanitize_version);
    Some(ClientInfo { name, version })
}

impl Observation {
    pub fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            name: sanitize_name(value.get("name")?.as_str()?)?,
            version: value
                .get("version")
                .and_then(Value::as_str)
                .and_then(sanitize_version),
            era: value.get("era")?.as_str()?.to_string(),
            first_seen_at: value.get("firstSeenAt")?.as_u64()?,
            last_seen_at: value.get("lastSeenAt")?.as_u64()?,
            last_tool_call_at: value.get("lastToolCallAt").and_then(Value::as_u64),
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "version": self.version,
            "era": self.era,
            "firstSeenAt": self.first_seen_at,
            "lastSeenAt": self.last_seen_at,
            "lastToolCallAt": self.last_tool_call_at,
        })
    }

    /// The record after a touch at `now` (keeps `firstSeenAt` of an existing record).
    pub fn merged(existing: Option<Self>, touch: &Touch, now: u64) -> Self {
        let first_seen_at = existing
            .as_ref()
            .map_or(now, |old| old.first_seen_at.min(now));
        let last_tool_call_at = if touch.tool_call {
            Some(now)
        } else {
            existing.as_ref().and_then(|old| old.last_tool_call_at)
        };
        Self {
            name: touch.info.name.clone(),
            version: touch.info.version.clone(),
            era: touch.era.to_string(),
            first_seen_at,
            last_seen_at: now,
            last_tool_call_at,
        }
    }
}

/// Per-process state of the MCP server: which client this is and when it last wrote.
#[derive(Debug, Default)]
pub struct Observer {
    current: Option<ClientInfo>,
    era: &'static str,
    written: Vec<String>,
    last_tool_touch: Option<u64>,
}

impl Observer {
    /// Decide whether this request needs a write.
    pub fn note(
        &mut self,
        method: &str,
        params: Option<&Value>,
        modern: bool,
        now: u64,
    ) -> Option<Touch> {
        if let Some(info) = client_info(method, params, modern) {
            self.era = if modern { MODERN_ERA } else { LEGACY_ERA };
            self.current = Some(info);
        }
        let info = self.current.clone()?;
        let slug = slug(&info.name)?;
        let tool_call = method == "tools/call";
        let first = !self.written.contains(&slug);
        let due = tool_call
            && self
                .last_tool_touch
                .is_none_or(|last| now.saturating_sub(last) >= TOOL_CALL_THROTTLE_MS);
        if !first && !due {
            return None;
        }
        if first {
            self.written.push(slug.clone());
        }
        if tool_call {
            self.last_tool_touch = Some(now);
        }
        Some(Touch {
            slug,
            info,
            era: self.era,
            tool_call,
        })
    }
}

/// Write the observation of `touch` under `<config_dir>/mcp-clients/`. Best effort: a
/// failure never reaches the MCP client (stdout stays JSON-RPC only).
pub fn record(config_dir: &std::path::Path, touch: &Touch, now: u64) {
    let path = config_dir
        .join(MCP_CLIENTS_DIR)
        .join(format!("{}.json", touch.slug));
    let existing = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| Observation::parse(&value));
    let next = Observation::merged(existing, touch, now);
    let _ = super::files::write_private(&path, next.to_json().to_string().as_bytes());
}

/// Every readable observation in `<config_dir>/mcp-clients/`.
pub fn load_all(config_dir: &std::path::Path) -> Vec<Observation> {
    let Ok(entries) = std::fs::read_dir(config_dir.join(MCP_CLIENTS_DIR)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|entry| std::fs::read(entry.path()).ok())
        .filter_map(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter_map(|value| Observation::parse(&value))
        .collect()
}

/// Whether `nautaz mcp` records hosts (`NAUTAZ_MCP_OBSERVE=0` turns it off).
pub fn enabled(value: Option<&str>) -> bool {
    value != Some("0")
}

/// The most recent observation of a host that maps to `adapter`.
pub fn latest_for_adapter<'a>(
    observations: &'a [Observation],
    adapter: &str,
) -> Option<&'a Observation> {
    observations
        .iter()
        .filter(|observation| adapter_for_host(&observation.name) == Some(adapter))
        .max_by_key(|observation| observation.last_seen_at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s042_c03_client_names_are_sanitized() {
        assert_eq!(sanitize_name("claude-code").as_deref(), Some("claude-code"));
        assert_eq!(
            sanitize_name("  Cursor Agent (beta)\n").as_deref(),
            Some("Cursor Agent beta")
        );
        assert_eq!(
            sanitize_name("../../etc/passwd").as_deref(),
            Some("....etcpasswd")
        );
        assert_eq!(
            sanitize_name("\u{202e}evil<script>").as_deref(),
            Some("evilscript")
        );
        assert_eq!(
            sanitize_name("x".repeat(100).as_str()).map(|n| n.len()),
            Some(64)
        );
        assert_eq!(sanitize_name("   "), None);
        assert_eq!(sanitize_name("€€"), None);
        assert_eq!(
            sanitize_version("1.2.3+build/7").as_deref(),
            Some("1.2.3build7")
        );
        assert_eq!(sanitize_version(&"9".repeat(40)).map(|v| v.len()), Some(32));
        assert_eq!(
            slug("Cursor Agent beta").as_deref(),
            Some("cursor-agent-beta")
        );
        assert_eq!(slug("....etcpasswd").as_deref(), Some("etcpasswd"));
        assert_eq!(slug("..."), None);
    }

    #[test]
    fn s042_c03_host_table_maps_adapters() {
        assert_eq!(adapter_for_host("claude-code"), Some("claude-code"));
        assert_eq!(adapter_for_host("Claude Code"), Some("claude-code"));
        assert_eq!(adapter_for_host("codex-mcp-client"), Some("codex"));
        assert_eq!(adapter_for_host("cursor-vscode"), Some("cursor"));
        assert_eq!(adapter_for_host("nautaz-doctor"), None);
        assert_eq!(adapter_for_host("nautaz-gate"), None);
    }

    #[test]
    fn s042_c03_client_info_from_both_eras() {
        let init = json!({"protocolVersion": "2025-11-25", "clientInfo": {"name": "claude-code", "version": "2.1.0"}});
        assert_eq!(
            client_info("initialize", Some(&init), false),
            Some(ClientInfo {
                name: "claude-code".into(),
                version: Some("2.1.0".into())
            })
        );
        // Legacy requests other than initialize carry no identity.
        assert_eq!(client_info("tools/list", Some(&init), false), None);
        let modern = json!({"_meta": {META_CLIENT_INFO: {"name": "codex", "version": 3}}});
        assert_eq!(
            client_info("tools/call", Some(&modern), true),
            Some(ClientInfo {
                name: "codex".into(),
                version: None
            })
        );
        assert_eq!(client_info("tools/call", Some(&modern), false), None);
        assert_eq!(
            client_info(
                "initialize",
                Some(&json!({"clientInfo": {"name": "\n"}})),
                false
            ),
            None
        );
        assert_eq!(client_info("initialize", None, false), None);
    }

    #[test]
    fn s042_c03_observer_writes_once_and_throttles_tool_calls() {
        let mut observer = Observer::default();
        let init = json!({"clientInfo": {"name": "claude-code", "version": "2"}});
        let touch = observer
            .note("initialize", Some(&init), false, 1_000)
            .unwrap();
        assert_eq!(touch.slug, "claude-code");
        assert_eq!(touch.era, "2025-11-25");
        assert!(!touch.tool_call);
        assert_eq!(observer.note("tools/list", None, false, 1_100), None);
        let call = observer.note("tools/call", None, false, 1_200).unwrap();
        assert!(call.tool_call);
        assert_eq!(observer.note("tools/call", None, false, 3_000), None);
        assert!(observer.note("tools/call", None, false, 6_300).is_some());
        // Unknown client: nothing at all.
        let mut anonymous = Observer::default();
        assert_eq!(anonymous.note("tools/call", None, false, 1), None);
        // Modern: every request names the client; written once, then tool calls.
        let mut modern = Observer::default();
        let meta = json!({"_meta": {META_CLIENT_INFO: {"name": "Cursor"}}});
        let first = modern.note("tools/list", Some(&meta), true, 10).unwrap();
        assert_eq!(first.era, "2026-07-28");
        assert_eq!(modern.note("tools/list", Some(&meta), true, 20), None);
        assert!(
            modern
                .note("tools/call", Some(&meta), true, 30)
                .unwrap()
                .tool_call
        );
    }

    #[test]
    fn s042_c03_observation_merge_and_round_trip() {
        let touch = Touch {
            slug: "codex".into(),
            info: ClientInfo {
                name: "codex".into(),
                version: Some("1".into()),
            },
            era: "2025-11-25",
            tool_call: false,
        };
        let first = Observation::merged(None, &touch, 100);
        assert_eq!(
            (
                first.first_seen_at,
                first.last_seen_at,
                first.last_tool_call_at
            ),
            (100, 100, None)
        );
        let call = Touch {
            tool_call: true,
            ..touch.clone()
        };
        let second = Observation::merged(Some(first.clone()), &call, 200);
        assert_eq!(
            (
                second.first_seen_at,
                second.last_seen_at,
                second.last_tool_call_at
            ),
            (100, 200, Some(200))
        );
        let third = Observation::merged(Some(second.clone()), &touch, 300);
        assert_eq!(third.last_tool_call_at, Some(200));
        assert_eq!(Observation::parse(&third.to_json()), Some(third.clone()));
        let keys: Vec<String> = third
            .to_json()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(
            keys,
            [
                "era",
                "firstSeenAt",
                "lastSeenAt",
                "lastToolCallAt",
                "name",
                "version"
            ]
        );
        assert_eq!(Observation::parse(&json!({"name": "x"})), None);
        let older = Observation {
            name: "claude-code".into(),
            last_seen_at: 5,
            ..third.clone()
        };
        let newer = Observation {
            name: "Claude Code".into(),
            last_seen_at: 9,
            ..third.clone()
        };
        let list = [older, newer.clone(), third];
        assert_eq!(latest_for_adapter(&list, "claude-code"), Some(&newer));
        assert_eq!(
            latest_for_adapter(&list, "codex").map(|o| o.name.as_str()),
            Some("codex")
        );
        assert_eq!(latest_for_adapter(&list, "cursor"), None);
    }
}
