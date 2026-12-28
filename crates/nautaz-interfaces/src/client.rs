//! Daemon client shared by the CLI, the MCP server and the Gherkin runner.
//! The transport is a Unix socket on Unix and a named pipe on Windows.

use nautaz_protocol::{ClientTag, CommandError};
use nautaz_runtime::transport::{self, TransportPlatform, retry};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Spec 042-B: `NAUTAZ_CLIENT_ID` / `NAUTAZ_CLIENT_NAME` name a CLI caller (for example the
/// agent that runs `nautaz cli`). Self-reported: a convenience, never authority.
pub const ENV_CLIENT_ID: &str = "NAUTAZ_CLIENT_ID";
pub const ENV_CLIENT_NAME: &str = "NAUTAZ_CLIENT_NAME";

/// Spec 042-B: the `client` member this process adds to every request (CLI, MCP, Gherkin).
static CLIENT_TAG: Mutex<Option<ClientTag>> = Mutex::new(None);

/// Sets (or clears) the client tag of this process's requests.
pub fn set_client_tag(tag: Option<ClientTag>) {
    *CLIENT_TAG.lock().unwrap_or_else(|e| e.into_inner()) = tag;
}

fn client_tag() -> Option<ClientTag> {
    CLIENT_TAG.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Spec 042-B: the CLI's tag. Id `cli` unless `NAUTAZ_CLIENT_ID` says another (validated
/// like any tag); name from `NAUTAZ_CLIENT_NAME` (none = «Cliente local»).
pub fn cli_client_tag(id: Option<&str>, name: Option<&str>) -> Result<ClientTag, CommandError> {
    let non_empty = |v: Option<&str>| {
        v.map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    let tag = ClientTag {
        id: non_empty(id).unwrap_or_else(|| "cli".into()),
        kind: "cli".into(),
        name: non_empty(name),
        version: Some(env!("CARGO_PKG_VERSION").into()),
    };
    tag.sanitize()
        .map_err(|error| invalid(format!("{ENV_CLIENT_ID}: {}", error.message)))?;
    Ok(tag)
}

/// Spec 042-B: a fresh session id for an MCP server or a Gherkin run (`<prefix>-<hex>`),
/// so pausing or revoking one session never touches another.
pub fn session_id(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or_default();
    format!("{prefix}-{:x}{:06x}", std::process::id(), nanos & 0xff_ffff)
}

fn with_client(request: &mut serde_json::Map<String, serde_json::Value>) {
    if let Some(tag) = client_tag()
        && let Ok(value) = serde_json::to_value(tag)
    {
        request.insert("client".into(), value);
    }
}

pub(crate) fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::invalid_argument(message)
}

/// Resolve an explicit `--socket` or the platform default endpoint:
/// Unix `$XDG_RUNTIME_DIR/nautaz/nautaz.sock` or `<temp>/nautaz-<user>/nautaz.sock`
/// (macOS: per-user `$TMPDIR`), Windows `\\.\pipe\nautaz-<user>`.
pub fn resolve_socket_path(
    explicit: Option<&Path>,
    xdg_runtime: Option<&Path>,
    user: Option<&str>,
) -> Result<PathBuf, CommandError> {
    transport::resolve_endpoint(
        TransportPlatform::current(),
        explicit,
        xdg_runtime,
        &std::env::temp_dir(),
        user,
    )
    .map_err(|error| CommandError::new(error.code, error.message))
}

fn default_socket() -> Result<PathBuf, CommandError> {
    transport::EndpointEnv::current()
        .resolve()
        .map_err(|error| CommandError::new(error.code, error.message))
}

/// The default endpoint a host would make `nautaz mcp` resolve with a scrubbed
/// environment (no `XDG_RUNTIME_DIR`/`USER`/`TMPDIR`, as Codex starts MCP servers).
pub fn scrubbed_default_socket_path() -> Result<PathBuf, CommandError> {
    transport::EndpointEnv::scrubbed()
        .resolve()
        .map_err(|error| CommandError::new(error.code, error.message))
}

static CONNECT_TIMEOUT: OnceLock<Duration> = OnceLock::new();

/// `--connect-timeout` if given, else `NAUTAZ_CONNECT_TIMEOUT`, else 10 s (`0` disables).
pub fn effective_connect_timeout(flag: Option<Duration>) -> Result<Duration, CommandError> {
    if let Some(flag) = flag {
        return Ok(flag);
    }
    let env = std::env::var(retry::ENV_CONNECT_TIMEOUT).ok();
    retry::resolve_connect_timeout(None, env.as_deref())
        .map_err(|message| invalid(format!("{}: {message}", retry::ENV_CONNECT_TIMEOUT)))
}

/// Fix the connect budget for this process (CLI, MCP and Gherkin call it once at start).
pub fn set_connect_timeout(budget: Duration) {
    let _ = CONNECT_TIMEOUT.set(budget);
}

fn connect_timeout() -> Duration {
    CONNECT_TIMEOUT.get().copied().unwrap_or_else(|| {
        effective_connect_timeout(None).unwrap_or(retry::DEFAULT_CONNECT_TIMEOUT)
    })
}

/// Send one request line over the daemon transport and return the raw response line.
/// Connecting retries while the daemon is still starting (bounded, see `transport::retry`).
pub(crate) fn exchange_line(
    socket: &Path,
    request: &str,
    timeout: Duration,
) -> Result<String, CommandError> {
    let timeout = reply_timeout(request, timeout);
    transport::exchange_with_retry(socket, request, timeout, connect_timeout())
        .map_err(|error| CommandError::new(error.code, error.message))
}

/// Spec 053 (H04): a handoff wait lasts its own `timeoutMs` (up to 30 min); the read
/// waits that long plus a margin. Every other request keeps the caller's timeout.
pub(crate) fn reply_timeout(request: &str, timeout: Duration) -> Duration {
    serde_json::from_str::<serde_json::Value>(request)
        .ok()
        .and_then(|value| nautaz_protocol::handoff_wait_timeout_of_request(&value))
        .map(|ms| timeout.max(Duration::from_millis(ms) + Duration::from_secs(10)))
        .unwrap_or(timeout)
}

pub(crate) fn validate_params(params: &str) -> Result<(), CommandError> {
    let value: serde_json::Value = serde_json::from_str(params)
        .map_err(|error| invalid(format!("params-json is not valid JSON: {error}")))?;
    if !value.is_object() {
        return Err(invalid("params-json must be a JSON object"));
    }
    Ok(())
}

pub fn build_request(method: &str, params: Option<&str>, id: &str) -> Result<String, CommandError> {
    if method.trim().is_empty() {
        return Err(invalid("method cannot be empty"));
    }
    let mut request = serde_json::Map::new();
    request.insert("id".into(), serde_json::Value::String(id.to_string()));
    request.insert(
        "method".into(),
        serde_json::Value::String(method.to_string()),
    );
    if let Some(params) = params {
        validate_params(params)?;
        request.insert(
            "params".into(),
            serde_json::from_str(params).map_err(|error| invalid(error.to_string()))?,
        );
    }
    with_client(&mut request);
    serde_json::to_string(&serde_json::Value::Object(request))
        .map_err(|error| invalid(error.to_string()))
}

pub fn daemon_call(
    socket: &Path,
    method: &str,
    params: &serde_json::Value,
    id: &str,
) -> Result<serde_json::Value, CommandError> {
    let mut request = serde_json::json!({
        "id": id,
        "method": method,
        "params": params,
    });
    if let Some(object) = request.as_object_mut() {
        with_client(object);
    }
    let line = exchange_line(socket, &request.to_string(), Duration::from_secs(30))?;
    if line.trim().is_empty() {
        return Err(CommandError::new(
            "CLI_INVALID_RESPONSE",
            "empty daemon response",
        ));
    }
    let value: serde_json::Value = serde_json::from_str(&line)
        .map_err(|error| CommandError::new("CLI_INVALID_RESPONSE", error.to_string()))?;
    if value.get("ok").and_then(serde_json::Value::as_bool) == Some(true) {
        value
            .get("result")
            .cloned()
            .ok_or_else(|| CommandError::new("CLI_INVALID_RESPONSE", "missing result"))
    } else {
        let error = value
            .get("error")
            .and_then(serde_json::Value::as_object)
            .ok_or_else(|| CommandError::new("CLI_INVALID_RESPONSE", "missing error"))?;
        let mut command_error = CommandError::new(
            error
                .get("code")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("DAEMON_ERROR"),
            error
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("daemon error"),
        );
        // The daemon flattens error details next to `code`/`message`; keep them
        // (`expected`/`actual`, `reason`…) for callers such as the Gherkin runner (spec 025).
        let details: serde_json::Map<String, serde_json::Value> = error
            .iter()
            .filter(|(key, _)| !matches!(key.as_str(), "code" | "message"))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if !details.is_empty() {
            command_error = command_error.with_details(serde_json::Value::Object(details));
        }
        Err(command_error)
    }
}

/// Spec 057: a `capabilities` reply that says the daemon has no browser engine.
pub(crate) fn says_no_engine(capabilities: &serde_json::Value) -> bool {
    // `engine` only speaks of the one inside the daemon; others run in their own process.
    match capabilities["browserAvailable"].as_bool() {
        Some(available) => !available,
        None => capabilities["engine"] == "none",
    }
}

pub fn default_socket_path() -> Result<PathBuf, CommandError> {
    default_socket()
}

#[cfg(test)]
mod client_tag_tests {
    use super::*;

    #[test]
    fn n05_an_engine_that_runs_apart_is_an_engine() {
        let says = |capabilities| says_no_engine(&capabilities);
        assert!(says(
            serde_json::json!({"engine": "none", "browserAvailable": false})
        ));
        assert!(says(serde_json::json!({"engine": "none"})));
        assert!(!says(serde_json::json!({"engine": "cef"})));
        // A base without Chromium that has another engine.
        assert!(!says(
            serde_json::json!({"engine": "none", "browserAvailable": true})
        ));
    }

    #[test]
    fn h04_a_handoff_wait_reads_for_its_own_timeout_plus_a_margin() {
        let base = Duration::from_secs(20);
        let wait = r#"{"id":"1","method":"wait","params":{"space":"s","condition":{"kind":"handoff"},"timeoutMs":600000}}"#;
        assert_eq!(reply_timeout(wait, base), Duration::from_secs(610));
        let short = r#"{"id":"1","method":"wait","params":{"space":"s","condition":{"kind":"handoff"},"timeoutMs":1000}}"#;
        assert_eq!(reply_timeout(short, base), base);
        let load = r#"{"id":"1","method":"wait","params":{"space":"s","condition":{"kind":"load"},"timeoutMs":600000}}"#;
        assert_eq!(reply_timeout(load, base), base);
    }

    #[test]
    fn s042b_c04_cli_tag_defaults_and_rejects_bad_ids() {
        let tag = cli_client_tag(None, None).unwrap();
        assert_eq!(
            (tag.id.as_str(), tag.kind.as_str(), tag.name),
            ("cli", "cli", None)
        );
        let tag = cli_client_tag(Some("ci-job.7"), Some(" codex ")).unwrap();
        assert_eq!(
            (tag.id.as_str(), tag.name.as_deref()),
            ("ci-job.7", Some("codex"))
        );
        assert_eq!(
            cli_client_tag(Some("bad id"), None).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        let a = session_id("mcp");
        assert!(a.starts_with("mcp-") && a.len() <= 64, "{a}");
        let tag = ClientTag {
            id: a,
            kind: "mcp".into(),
            name: None,
            version: None,
        };
        assert!(tag.sanitize().is_ok());
    }

    #[test]
    fn s042b_c04_requests_carry_the_process_tag() {
        set_client_tag(Some(
            cli_client_tag(Some("cli-test"), Some("tester")).unwrap(),
        ));
        let request = build_request("status", Some(r#"{"space":"s"}"#), "1").unwrap();
        set_client_tag(None);
        let value: serde_json::Value = serde_json::from_str(&request).unwrap();
        assert_eq!(value["client"]["id"], "cli-test");
        assert_eq!(value["client"]["kind"], "cli");
        assert_eq!(value["client"]["name"], "tester");
        // The daemon parses the envelope (deny_unknown_fields still holds).
        let parsed: nautaz_protocol::Request = serde_json::from_str(&request).unwrap();
        assert_eq!(parsed.client.unwrap().id, "cli-test");
    }
}
