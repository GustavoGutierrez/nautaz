//! Native CLI and Unix-socket daemon helpers (F16).

use crate::CommandError;
use std::path::{Path, PathBuf};

const SOCKET_NAME: &str = "nautaz.sock";
const MAX_SOCKET_PATH_BYTES: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    Serve(ServeOptions),
    Cli(CliOptions),
    Mcp(McpOptions),
    Gherkin(GherkinOptions),
    /// Legacy `--service` stdin mode or desktop mode.
    Native,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServeOptions {
    pub socket: PathBuf,
    pub profile: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOptions {
    pub socket: PathBuf,
    pub method: String,
    pub params: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpOptions {
    pub socket: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GherkinOptions {
    pub socket: PathBuf,
    pub feature: PathBuf,
    pub base_url: Option<String>,
    pub secrets: Vec<String>,
    pub allow_console_errors: Vec<String>,
    pub tags: Vec<String>,
    pub json_report: Option<PathBuf>,
    pub junit_report: Option<PathBuf>,
}

fn invalid(message: impl Into<String>) -> CommandError {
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

/// Parse top-level arguments. Unknown legacy arguments are left for the existing native
/// parser; only `serve` and `cli` are consumed here.
pub fn parse_invocation(
    args: &[String],
    xdg_runtime: Option<&Path>,
    user: Option<&str>,
) -> Result<Invocation, CommandError> {
    match args.first().map(String::as_str) {
        Some("serve") => {
            let mut socket = None;
            let mut profile = None;
            let mut index = 1;
            while index < args.len() {
                let arg = &args[index];
                if arg == "--socket" || arg == "--profile" {
                    let value = args
                        .get(index + 1)
                        .ok_or_else(|| invalid(format!("{arg} requires a value")))?;
                    if arg == "--socket" {
                        socket = Some(PathBuf::from(value));
                    } else {
                        profile = Some(PathBuf::from(value));
                    }
                    index += 2;
                    continue;
                }
                if let Some(value) = arg.strip_prefix("--socket=") {
                    socket = Some(PathBuf::from(value));
                } else if let Some(value) = arg.strip_prefix("--profile=") {
                    profile = Some(PathBuf::from(value));
                } else {
                    return Err(invalid(format!("unknown serve option {arg:?}")));
                }
                index += 1;
            }
            let socket = resolve_socket_path(socket.as_deref(), xdg_runtime, user)?;
            Ok(Invocation::Serve(ServeOptions { socket, profile }))
        }
        Some("mcp") => {
            let mut socket = None;
            let mut index = 1;
            while index < args.len() {
                let arg = &args[index];
                if arg == "--socket" {
                    socket = Some(PathBuf::from(
                        args.get(index + 1)
                            .ok_or_else(|| invalid("--socket requires a value"))?,
                    ));
                    index += 2;
                    continue;
                }
                if let Some(value) = arg.strip_prefix("--socket=") {
                    socket = Some(PathBuf::from(value));
                } else {
                    return Err(invalid(format!("unknown mcp option {arg:?}")));
                }
                index += 1;
            }
            let socket = resolve_socket_path(socket.as_deref(), xdg_runtime, user)?;
            Ok(Invocation::Mcp(McpOptions { socket }))
        }
        Some("gherkin") => {
            let mut socket = None;
            let mut feature = None;
            let mut base_url = None;
            let mut secrets = Vec::new();
            let mut allow_console_errors = Vec::new();
            let mut tags = Vec::new();
            let mut json_report = None;
            let mut junit_report = None;
            let mut index = 1;
            while index < args.len() {
                let arg = &args[index];
                let take_value = |name: &str| -> Result<String, CommandError> {
                    args.get(index + 1)
                        .cloned()
                        .ok_or_else(|| invalid(format!("{name} requires a value")))
                };
                if arg == "--socket" {
                    socket = Some(PathBuf::from(take_value("--socket")?));
                    index += 2;
                    continue;
                }
                if arg == "--base-url" {
                    base_url = Some(take_value("--base-url")?);
                    index += 2;
                    continue;
                }
                if arg == "--secret" {
                    secrets.push(take_value("--secret")?);
                    index += 2;
                    continue;
                }
                if arg == "--allow-console-error" {
                    allow_console_errors.push(take_value("--allow-console-error")?);
                    index += 2;
                    continue;
                }
                if arg == "--tags" {
                    tags.push(take_value("--tags")?);
                    index += 2;
                    continue;
                }
                if arg == "--json-report" {
                    json_report = Some(PathBuf::from(take_value("--json-report")?));
                    index += 2;
                    continue;
                }
                if arg == "--junit" {
                    junit_report = Some(PathBuf::from(take_value("--junit")?));
                    index += 2;
                    continue;
                }
                if let Some(value) = arg.strip_prefix("--socket=") {
                    socket = Some(PathBuf::from(value));
                } else if let Some(value) = arg.strip_prefix("--base-url=") {
                    base_url = Some(value.to_string());
                } else if let Some(value) = arg.strip_prefix("--secret=") {
                    secrets.push(value.to_string());
                } else if let Some(value) = arg.strip_prefix("--allow-console-error=") {
                    allow_console_errors.push(value.to_string());
                } else if let Some(value) = arg.strip_prefix("--tags=") {
                    tags.push(value.to_string());
                } else if let Some(value) = arg.strip_prefix("--json-report=") {
                    json_report = Some(PathBuf::from(value));
                } else if let Some(value) = arg.strip_prefix("--junit=") {
                    junit_report = Some(PathBuf::from(value));
                } else if arg.starts_with('-') {
                    return Err(invalid(format!("unknown gherkin option {arg:?}")));
                } else if feature.is_some() {
                    return Err(invalid("gherkin accepts exactly one feature file"));
                } else {
                    feature = Some(PathBuf::from(arg));
                }
                index += 1;
            }
            let Some(feature) = feature else {
                return Err(invalid("gherkin requires a feature file"));
            };
            let socket = resolve_socket_path(socket.as_deref(), xdg_runtime, user)?;
            Ok(Invocation::Gherkin(GherkinOptions {
                socket,
                feature,
                base_url,
                secrets,
                allow_console_errors,
                tags,
                json_report,
                junit_report,
            }))
        }
        Some("cli") => {
            let mut socket = None;
            let mut positionals = Vec::new();
            let mut index = 1;
            while index < args.len() {
                let arg = &args[index];
                if arg == "--socket" {
                    socket = Some(PathBuf::from(
                        args.get(index + 1)
                            .ok_or_else(|| invalid("--socket requires a value"))?,
                    ));
                    index += 2;
                    continue;
                }
                if let Some(value) = arg.strip_prefix("--socket=") {
                    socket = Some(PathBuf::from(value));
                } else if arg.starts_with('-') {
                    return Err(invalid(format!("unknown cli option {arg:?}")));
                } else {
                    positionals.push(arg.clone());
                }
                index += 1;
            }
            let Some(method) = positionals.first() else {
                return Err(invalid("cli requires a method"));
            };
            if positionals.len() > 2 {
                return Err(invalid("cli accepts method and optional params-json only"));
            }
            let params = positionals.get(1).cloned();
            if let Some(params) = params.as_deref() {
                validate_params(params)?;
            }
            let socket = resolve_socket_path(socket.as_deref(), xdg_runtime, user)?;
            Ok(Invocation::Cli(CliOptions {
                socket,
                method: method.clone(),
                params,
            }))
        }
        _ => Ok(Invocation::Native),
    }
}

fn validate_params(params: &str) -> Result<(), CommandError> {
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
pub fn run_client(options: &CliOptions) -> Result<i32, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let id = format!("cli-{}", std::process::id());
    let request = build_request(&options.method, options.params.as_deref(), &id)
        .map_err(|error| error.to_string())?;
    let mut stream = UnixStream::connect(&options.socket)
        .map_err(|error| format!("SOCKET_CONNECT: {}: {error}", options.socket.display()))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .and_then(|_| stream.set_write_timeout(Some(Duration::from_secs(20))))
        .map_err(|error| format!("SOCKET_IO: {error}"))?;
    stream
        .write_all(format!("{request}\n").as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|error| format!("SOCKET_IO: {error}"))?;
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .map_err(|error| format!("SOCKET_IO: {error}"))?;
    if line.trim().is_empty() {
        return Err("CLI_INVALID_RESPONSE: empty response".into());
    }
    let value: serde_json::Value =
        serde_json::from_str(&line).map_err(|error| format!("CLI_INVALID_RESPONSE: {error}"))?;
    println!(
        "{}",
        serde_json::to_string(&value).map_err(|error| error.to_string())?
    );
    Ok(
        if value.get("ok").and_then(serde_json::Value::as_bool) == Some(true) {
            0
        } else {
            1
        },
    )
}

#[cfg(not(unix))]
pub fn run_client(_options: &CliOptions) -> Result<i32, String> {
    Err("serve/cli Unix sockets are not available on this target".into())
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[cfg(unix)]
    #[test]
    fn f16_socket_defaults_and_overrides() {
        let xdg =
            resolve_socket_path(None, Some(Path::new("/run/user/1000")), Some("alice")).unwrap();
        assert_eq!(xdg, Path::new("/run/user/1000/nautaz/nautaz.sock"));

        let fallback = resolve_socket_path(None, None, Some("alice")).unwrap();
        assert!(fallback.starts_with(std::env::temp_dir()));
        assert!(fallback.to_string_lossy().contains("nautaz-alice"));
        assert!(fallback.ends_with("nautaz.sock"));

        let explicit = resolve_socket_path(
            Some(Path::new("/tmp/custom.sock")),
            Some(Path::new("/run/user/1000")),
            Some("alice"),
        )
        .unwrap();
        assert_eq!(explicit, Path::new("/tmp/custom.sock"));

        let long = format!("/tmp/{}", "x".repeat(200));
        assert_eq!(
            resolve_socket_path(Some(Path::new(&long)), None, None)
                .unwrap_err()
                .code,
            "SOCKET_PATH_TOO_LONG"
        );
    }

    #[test]
    fn f16_serve_and_cli_argument_parsing() {
        #[cfg(unix)]
        {
            let invocation = parse_invocation(
                &args(&[
                    "serve",
                    "--socket",
                    "/tmp/nautaz.sock",
                    "--profile",
                    "/tmp/profile",
                ]),
                Some(Path::new("/run/user/1000")),
                Some("alice"),
            )
            .unwrap();
            match invocation {
                Invocation::Serve(options) => {
                    assert_eq!(options.socket, Path::new("/tmp/nautaz.sock"));
                    assert_eq!(options.profile.as_deref(), Some(Path::new("/tmp/profile")));
                }
                other => panic!("unexpected invocation: {other:?}"),
            }
        }

        let invocation = parse_invocation(
            &args(&["cli", "status", r#"{"space":"s"}"#, "--socket=/tmp/c.sock"]),
            None,
            None,
        )
        .unwrap();
        match invocation {
            Invocation::Cli(options) => {
                assert_eq!(options.method, "status");
                assert_eq!(options.params.as_deref(), Some(r#"{"space":"s"}"#));
                assert_eq!(options.socket, Path::new("/tmp/c.sock"));
            }
            other => panic!("unexpected invocation: {other:?}"),
        }

        assert_eq!(
            parse_invocation(&args(&["cli"]), None, None)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            parse_invocation(&args(&["serve", "--bogus"]), None, None)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        let invocation = parse_invocation(
            &args(&["mcp", "--socket=/tmp/mcp.sock"]),
            Some(Path::new("/run/user/1000")),
            Some("alice"),
        )
        .unwrap();
        match invocation {
            Invocation::Mcp(options) => assert_eq!(options.socket, Path::new("/tmp/mcp.sock")),
            other => panic!("unexpected invocation: {other:?}"),
        }
        assert_eq!(
            parse_invocation(&args(&["mcp", "--bogus"]), None, None)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );

        let gherkin = parse_invocation(
            &args(&[
                "gherkin",
                "feature.feature",
                "--socket",
                "/tmp/g.sock",
                "--base-url",
                "http://127.0.0.1:9",
                "--secret",
                "PASSWORD=x",
                "--allow-console-error",
                "expected",
                "--tags",
                "@smoke,@mobile",
                "--json-report",
                "/tmp/report.json",
                "--junit",
                "/tmp/report.xml",
            ]),
            None,
            None,
        )
        .unwrap();
        match gherkin {
            Invocation::Gherkin(options) => {
                assert_eq!(options.feature, Path::new("feature.feature"));
                assert_eq!(options.socket, Path::new("/tmp/g.sock"));
                assert_eq!(options.secrets, vec!["PASSWORD=x"]);
                assert_eq!(options.tags, vec!["@smoke,@mobile"]);
            }
            other => panic!("unexpected invocation: {other:?}"),
        }
        assert!(matches!(
            parse_invocation(&args(&["--service"]), None, None).unwrap(),
            Invocation::Native
        ));
        assert!(matches!(
            parse_invocation(&args(&[]), None, None).unwrap(),
            Invocation::Native
        ));
    }

    #[test]
    fn f16_cli_request_shape_and_validation() {
        let request = build_request("status", Some(r#"{"space":"s"}"#), "cli-1").unwrap();
        let value: serde_json::Value = serde_json::from_str(&request).unwrap();
        assert_eq!(value["id"], "cli-1");
        assert_eq!(value["method"], "status");
        assert_eq!(value["params"]["space"], "s");

        let request = build_request("capabilities", None, "cli-2").unwrap();
        let value: serde_json::Value = serde_json::from_str(&request).unwrap();
        assert!(value.get("params").is_none());

        assert_eq!(
            build_request("", None, "id").unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            build_request("status", Some("[]"), "id").unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            parse_invocation(&args(&["cli", "status", "not-json"]), None, None)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
    }
}
