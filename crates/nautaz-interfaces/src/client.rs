//! Daemon client shared by the CLI, the MCP server and the Gherkin runner.
//! The transport is a Unix socket on Unix and a named pipe on Windows.

use nautaz_protocol::CommandError;
use nautaz_runtime::transport::{self, TransportPlatform, retry};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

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
    let xdg = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let user = transport::current_user_hint();
    resolve_socket_path(None, xdg.as_deref(), user.as_deref())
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
    transport::exchange_with_retry(socket, request, timeout, connect_timeout())
        .map_err(|error| CommandError::new(error.code, error.message))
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
    serde_json::to_string(&serde_json::Value::Object(request))
        .map_err(|error| invalid(error.to_string()))
}

pub fn daemon_call(
    socket: &Path,
    method: &str,
    params: &serde_json::Value,
    id: &str,
) -> Result<serde_json::Value, CommandError> {
    let request = serde_json::json!({
        "id": id,
        "method": method,
        "params": params,
    });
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

pub fn default_socket_path() -> Result<PathBuf, CommandError> {
    default_socket()
}
