//! Unix socket client shared by the CLI, the MCP server and the Gherkin runner.

use nautaz_protocol::CommandError;
use std::path::{Path, PathBuf};

const SOCKET_NAME: &str = "nautaz.sock";
const MAX_SOCKET_PATH_BYTES: usize = 100;

pub(crate) fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::invalid_argument(message)
}

fn sanitize_user(user: Option<&str>) -> String {
    let value = user.unwrap_or("user");
    let cleaned: String = value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(64)
        .collect();
    if cleaned.is_empty() {
        "user".to_string()
    } else {
        cleaned
    }
}

/// Resolve an explicit `--socket` or the default XDG/private-temp socket path.
pub fn resolve_socket_path(
    explicit: Option<&Path>,
    xdg_runtime: Option<&Path>,
    user: Option<&str>,
) -> Result<PathBuf, CommandError> {
    let path = if let Some(explicit) = explicit {
        if explicit.as_os_str().is_empty() {
            return Err(invalid("--socket requires a path"));
        }
        std::path::absolute(explicit).map_err(|error| invalid(error.to_string()))?
    } else if let Some(runtime) = xdg_runtime.filter(|path| !path.as_os_str().is_empty()) {
        runtime.join("nautaz").join(SOCKET_NAME)
    } else {
        std::env::temp_dir()
            .join(format!("nautaz-{}", sanitize_user(user)))
            .join(SOCKET_NAME)
    };
    let bytes = path.as_os_str().as_encoded_bytes().len();
    if bytes > MAX_SOCKET_PATH_BYTES {
        return Err(CommandError::new(
            "SOCKET_PATH_TOO_LONG",
            format!(
                "socket path is {bytes} bytes; Unix socket paths must be <= {MAX_SOCKET_PATH_BYTES}"
            ),
        ));
    }
    Ok(path)
}

#[cfg(unix)]
fn default_socket() -> Result<PathBuf, CommandError> {
    let xdg = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let user = std::env::var("USER").ok();
    resolve_socket_path(None, xdg.as_deref(), user.as_deref())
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

#[cfg(unix)]
pub fn daemon_call(
    socket: &Path,
    method: &str,
    params: &serde_json::Value,
    id: &str,
) -> Result<serde_json::Value, CommandError> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let request = serde_json::json!({
        "id": id,
        "method": method,
        "params": params,
    });
    let mut stream = UnixStream::connect(socket).map_err(|error| {
        CommandError::new("SOCKET_CONNECT", format!("{}: {error}", socket.display()))
    })?;
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .and_then(|_| stream.set_write_timeout(Some(Duration::from_secs(30))))
        .map_err(|error| CommandError::new("SOCKET_IO", error.to_string()))?;
    stream
        .write_all(format!("{}\n", request).as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|error| CommandError::new("SOCKET_IO", error.to_string()))?;
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .map_err(|error| CommandError::new("SOCKET_IO", error.to_string()))?;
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
        Err(CommandError::new(
            error
                .get("code")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("DAEMON_ERROR"),
            error
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("daemon error"),
        ))
    }
}

#[cfg(not(unix))]
pub fn daemon_call(
    _socket: &Path,
    _method: &str,
    _params: &serde_json::Value,
    _id: &str,
) -> Result<serde_json::Value, CommandError> {
    Err(CommandError::new(
        "UNSUPPORTED_ACTION",
        "daemon socket is not available on this target",
    ))
}

#[cfg(unix)]
pub fn default_socket_path() -> Result<PathBuf, CommandError> {
    default_socket()
}

#[cfg(not(unix))]
pub fn default_socket_path() -> Result<PathBuf, CommandError> {
    Err(CommandError::new(
        "UNSUPPORTED_ACTION",
        "Unix socket daemon is not available on this target",
    ))
}
