//! Spec 042 C01/C02: one adapter per MCP host (P0: Claude Code, Codex, Cursor, generic).
//!
//! An adapter maps a client and scope to a target (a config file Nautaz edits, or the
//! client's official CLI), reads the current `nautaz` entry and applies or reverts it.
//! Only the `nautaz` entry is ever read out of a client config; other servers may hold
//! secrets and are never printed or stored. External commands run from an argument vector
//! (never a shell) with a timeout, and the client binary comes from absolute `PATH` entries
//! only (never from a project).

use super::ConnectError;
use super::files;
use super::json_edit;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Name of Nautaz's entry in every client.
pub const ENTRY_NAME: &str = "nautaz";
/// Budget of one client CLI call.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Client {
    ClaudeCode,
    Codex,
    Cursor,
    Generic,
}

impl Client {
    pub const ALL: [Client; 4] = [Self::ClaudeCode, Self::Codex, Self::Cursor, Self::Generic];

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|client| client.as_str() == value)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
            Self::Generic => "generic",
        }
    }

    /// Scopes Nautaz manages for this client.
    pub fn scopes(self) -> &'static [Scope] {
        match self {
            Self::ClaudeCode | Self::Cursor => &[Scope::User, Scope::Project],
            Self::Codex | Self::Generic => &[Scope::User],
        }
    }

    /// Without `--scope`: project when a project was named (Claude Code, Cursor), else user.
    pub fn default_scope(self, project_given: bool) -> Scope {
        match self {
            Self::ClaudeCode | Self::Cursor if project_given => Scope::Project,
            _ => Scope::User,
        }
    }

    /// Official CLI of the client, if Nautaz drives one.
    fn cli_name(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode => Some("claude"),
            Self::Codex => Some("codex"),
            Self::Cursor | Self::Generic => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    User,
    Project,
}

impl Scope {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "user" => Some(Self::User),
            "project" => Some(Self::Project),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Project => "project",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Nautaz edits the JSON file itself.
    File,
    /// Through the client's official CLI.
    Cli,
    /// Nothing to write: copy the configuration by hand.
    Manual,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Cli => "cli",
            Self::Manual => "manual",
        }
    }
}

/// Where the user's environment keeps things (injected for tests).
#[derive(Debug, Clone)]
pub struct HostEnv {
    pub home: PathBuf,
    pub path_var: Option<OsString>,
    /// `CLAUDE_CONFIG_DIR`, where Claude Code keeps `.claude.json` instead of `~`.
    pub claude_config_dir: Option<PathBuf>,
}

impl HostEnv {
    pub fn current() -> Result<Self, ConnectError> {
        let home = std::env::var_os("HOME")
            .filter(|home| !home.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                ConnectError::new(
                    "INVALID_ARGUMENT",
                    "HOME is not set",
                    "Run the command from your user session.",
                )
            })?;
        Ok(Self {
            home,
            path_var: std::env::var_os("PATH"),
            claude_config_dir: std::env::var_os("CLAUDE_CONFIG_DIR")
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from),
        })
    }
}

/// A client + scope resolved to what Nautaz touches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub client: Client,
    pub scope: Scope,
    pub method: Method,
    /// The config file (edited, or read by the client CLI); `None` for generic.
    pub location: Option<PathBuf>,
    /// Claude Code wants `"type": "stdio"`.
    pub stdio_type: bool,
    /// Mode of a file Nautaz creates.
    pub new_mode: u32,
}

impl Target {
    /// Ledger key and display name.
    pub fn key(&self) -> String {
        self.location
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| format!("{}:{}", self.client.as_str(), self.scope.as_str()))
    }
}

fn scope_unsupported(client: Client, scope: Scope) -> ConnectError {
    ConnectError::new(
        "SCOPE_UNSUPPORTED",
        format!(
            "Nautaz does not manage the {} scope of {}",
            scope.as_str(),
            client.as_str()
        ),
        "Copy the manual configuration (shown below, or with --manual) into that client's configuration.",
    )
}

pub fn target(
    client: Client,
    scope: Scope,
    project: &Path,
    env: &HostEnv,
) -> Result<Target, ConnectError> {
    let file = |location: PathBuf, stdio_type, new_mode| Target {
        client,
        scope,
        method: Method::File,
        location: Some(location),
        stdio_type,
        new_mode,
    };
    match (client, scope) {
        (Client::ClaudeCode, Scope::Project) => Ok(file(project.join(".mcp.json"), true, 0o644)),
        (Client::ClaudeCode, Scope::User) => Ok(Target {
            client,
            scope,
            method: Method::Cli,
            location: Some(claude_user_file(env)),
            stdio_type: true,
            new_mode: 0o600,
        }),
        (Client::Codex, Scope::User) => Ok(Target {
            client,
            scope,
            method: Method::Cli,
            location: Some(env.home.join(".codex").join("config.toml")),
            stdio_type: false,
            new_mode: 0o600,
        }),
        (Client::Cursor, Scope::User) => Ok(file(
            env.home.join(".cursor").join("mcp.json"),
            false,
            0o600,
        )),
        (Client::Cursor, Scope::Project) => {
            Ok(file(project.join(".cursor").join("mcp.json"), false, 0o644))
        }
        (Client::Generic, Scope::User) => Ok(Target {
            client,
            scope,
            method: Method::Manual,
            location: None,
            stdio_type: false,
            new_mode: 0o600,
        }),
        (client, scope) => Err(scope_unsupported(client, scope)),
    }
}

fn claude_user_file(env: &HostEnv) -> PathBuf {
    env.claude_config_dir
        .clone()
        .unwrap_or_else(|| env.home.clone())
        .join(".claude.json")
}

/// `name` in an absolute `PATH` entry outside `exclude` (the project); relative entries
/// such as `.` are skipped, so a project can never provide the client binary.
pub fn find_on_path(
    name: &str,
    path_var: Option<&OsString>,
    exclude: Option<&Path>,
) -> Option<PathBuf> {
    let exclude = exclude.and_then(|dir| std::fs::canonicalize(dir).ok());
    std::env::split_paths(path_var?)
        .filter(|dir| dir.is_absolute())
        .filter(|dir| {
            let canonical = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
            exclude
                .as_ref()
                .is_none_or(|project| !canonical.starts_with(project))
        })
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

pub fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    meta.is_file()
}

/// Result of one external command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    pub fn success(&self) -> bool {
        self.status == Some(0)
    }
}

/// Run `program args…` (no shell), with stdin closed, killed after `timeout`.
pub fn run_command(
    program: &Path,
    args: &[String],
    timeout: Duration,
) -> Result<CommandOutput, ConnectError> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let failed = |message: String| {
        ConnectError::new(
            "CLIENT_COMMAND_FAILED",
            message,
            "Run the client's own command shown in the manual configuration, or check that the client works from a terminal.",
        )
    };
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| failed(format!("cannot run {}: {error}", program.display())))?;
    let reader = |stream: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            if let Some(stream) = stream {
                let _ = stream.take(1 << 20).read_to_end(&mut text);
            }
            String::from_utf8_lossy(&text).into_owned()
        })
    };
    let stdout = reader(
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
    );
    let stderr = reader(
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
    );
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(failed(format!(
                    "{} did not finish within {} s",
                    program.display(),
                    timeout.as_secs()
                )));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(error) => {
                return Err(failed(format!(
                    "waiting for {}: {error}",
                    program.display()
                )));
            }
        }
    };
    Ok(CommandOutput {
        status: status.code(),
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

/// Whether the client looks installed, and how that was decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    pub detected: bool,
    pub how: Option<String>,
    pub version: Option<String>,
    pub cli: Option<PathBuf>,
}

impl Detection {
    pub fn to_json(&self) -> Value {
        json!({
            "detected": self.detected,
            "how": self.how,
            "version": self.version,
        })
    }
}

pub fn detect(
    client: Client,
    env: &HostEnv,
    exclude: Option<&Path>,
    with_version: bool,
) -> Detection {
    let cli = client
        .cli_name()
        .and_then(|name| find_on_path(name, env.path_var.as_ref(), exclude));
    if let Some(cli) = cli {
        let version = with_version
            .then(|| run_command(&cli, &["--version".to_string()], VERSION_TIMEOUT).ok())
            .flatten()
            .filter(CommandOutput::success)
            .and_then(|output| output.stdout.lines().next().map(str::to_string))
            .and_then(|line| super::observed::sanitize_name(&line));
        return Detection {
            detected: true,
            how: Some("cli-on-path".into()),
            version,
            cli: Some(cli),
        };
    }
    match client {
        Client::Cursor if env.home.join(".cursor").is_dir() => Detection {
            detected: true,
            how: Some("config-dir".into()),
            version: None,
            cli: None,
        },
        Client::Generic => Detection {
            detected: true,
            how: Some("manual".into()),
            version: None,
            cli: None,
        },
        _ => Detection {
            detected: false,
            how: None,
            version: None,
            cli: None,
        },
    }
}

fn client_not_found(client: Client) -> ConnectError {
    let name = client.cli_name().unwrap_or(client.as_str());
    ConnectError::new(
        "CLIENT_NOT_FOUND",
        format!("the `{name}` command was not found on PATH"),
        format!(
            "Install {} or add it to PATH, or copy the manual configuration (--manual).",
            client.as_str()
        ),
    )
}

/// The current `nautaz` entry of a target and its fingerprint (the file's for file
/// targets; the entry's own for CLI targets, whose files the client rewrites constantly).
#[derive(Debug, Clone, PartialEq)]
pub struct Current {
    pub entry: Option<Value>,
    pub fingerprint: String,
    /// File text (file targets only), for the splice.
    pub text: Option<String>,
    /// Other servers in the same `mcpServers` (count only, never their contents); `None`
    /// when Nautaz cannot read them (Codex, generic).
    pub others: Option<usize>,
}

fn config_invalid(path: &Path, why: impl std::fmt::Display) -> ConnectError {
    ConnectError::new(
        "CONFIG_INVALID",
        format!("{} is not valid JSON: {why}", path.display()),
        "Fix or remove that file by hand (Nautaz never rewrites an invalid file), or copy the manual configuration (--manual).",
    )
}

pub fn entry_fingerprint(entry: Option<&Value>) -> String {
    files::fingerprint(entry.map(|entry| entry.to_string().into_bytes()).as_deref())
}

pub fn read_current(target: &Target, cli: Option<&Path>) -> Result<Current, ConnectError> {
    match (target.client, target.method) {
        (_, Method::Manual) => Ok(Current {
            entry: None,
            fingerprint: files::ABSENT.into(),
            text: None,
            others: None,
        }),
        (_, Method::File) => {
            let path = target
                .location
                .as_deref()
                .expect("file targets have a path");
            let bytes = files::read_optional(path)?;
            let fingerprint = files::fingerprint(bytes.as_deref());
            let text = match bytes {
                None => String::new(),
                Some(bytes) => {
                    String::from_utf8(bytes).map_err(|_| config_invalid(path, "not UTF-8 text"))?
                }
            };
            let entry = json_edit::read_member(&text, ENTRY_NAME).map_err(|error| match error {
                json_edit::EditError::Invalid(why) => config_invalid(path, why),
                json_edit::EditError::Mismatch => config_invalid(path, "unexpected structure"),
            })?;
            Ok(Current {
                others: json_edit::count_others(&text, ENTRY_NAME),
                entry,
                fingerprint,
                text: Some(text),
            })
        }
        (Client::ClaudeCode, Method::Cli) => {
            // Read-only: only `mcpServers.nautaz` is taken out of `~/.claude.json`.
            let path = target.location.as_deref().expect("claude user has a path");
            let (entry, others) = match files::read_optional(path)? {
                None => (None, Some(0)),
                Some(bytes) => {
                    let value: Value = serde_json::from_slice(&bytes)
                        .map_err(|error| config_invalid(path, error))?;
                    let servers = value.get(json_edit::SERVERS_KEY);
                    let others = match servers {
                        None => Some(0),
                        Some(servers) => servers
                            .as_object()
                            .map(|servers| servers.keys().filter(|k| *k != ENTRY_NAME).count()),
                    };
                    (
                        servers.and_then(|servers| servers.get(ENTRY_NAME)).cloned(),
                        others,
                    )
                }
            };
            Ok(Current {
                fingerprint: entry_fingerprint(entry.as_ref()),
                entry,
                text: None,
                others,
            })
        }
        (Client::Codex, Method::Cli) => {
            let cli = cli.ok_or_else(|| client_not_found(Client::Codex))?;
            let output = run_command(cli, &codex_get_args(), COMMAND_TIMEOUT)?;
            let entry = codex_entry_from_get(&output)?;
            Ok(Current {
                fingerprint: entry_fingerprint(entry.as_ref()),
                entry,
                text: None,
                others: None,
            })
        }
        (client, Method::Cli) => Err(scope_unsupported(client, target.scope)),
    }
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

pub fn claude_add_args(entry: &Value) -> Vec<String> {
    vec![
        "mcp".into(),
        "add-json".into(),
        ENTRY_NAME.into(),
        entry.to_string(),
        "-s".into(),
        "user".into(),
    ]
}

pub fn claude_remove_args() -> Vec<String> {
    strings(&["mcp", "remove", ENTRY_NAME, "-s", "user"])
}

pub fn codex_add_args(entry: &Value) -> Vec<String> {
    let mut args = strings(&["mcp", "add", ENTRY_NAME]);
    if let Some(env) = entry.get("env").and_then(Value::as_object) {
        for (key, value) in env {
            args.push("--env".into());
            args.push(format!("{key}={}", value.as_str().unwrap_or_default()));
        }
    }
    args.push("--".into());
    args.push(entry["command"].as_str().unwrap_or_default().to_string());
    for arg in entry["args"].as_array().into_iter().flatten() {
        args.push(arg.as_str().unwrap_or_default().to_string());
    }
    args
}

pub fn codex_get_args() -> Vec<String> {
    strings(&["mcp", "get", ENTRY_NAME, "--json"])
}

pub fn codex_remove_args() -> Vec<String> {
    strings(&["mcp", "remove", ENTRY_NAME])
}

/// The entry from `codex mcp get nautaz --json` (`transport.command/args/env`); absent
/// when Codex reports no such server.
pub fn codex_entry_from_get(output: &CommandOutput) -> Result<Option<Value>, ConnectError> {
    if !output.success() {
        let said = format!("{}\n{}", output.stdout, output.stderr).to_ascii_lowercase();
        if said.contains("no mcp server") || said.contains("not found") {
            return Ok(None);
        }
        return Err(ConnectError::new(
            "CLIENT_COMMAND_FAILED",
            format!(
                "`codex mcp get` failed (exit {:?}): {}",
                output.status,
                output.stderr.trim().chars().take(200).collect::<String>()
            ),
            "Check that `codex mcp get nautaz --json` works from a terminal, or copy the manual configuration (--manual).",
        ));
    }
    let value: Value = serde_json::from_str(output.stdout.trim()).map_err(|error| {
        ConnectError::new(
            "CLIENT_COMMAND_FAILED",
            format!("`codex mcp get` did not print JSON: {error}"),
            "Update Codex, or copy the manual configuration (--manual).",
        )
    })?;
    let transport = value.get("transport").unwrap_or(&value);
    let Some(command) = transport.get("command").and_then(Value::as_str) else {
        // Not a stdio server (for example a URL): not Nautaz's shape.
        return Ok(Some(json!({"transport": transport.get("type").cloned()})));
    };
    let mut entry = json!({
        "command": command,
        "args": transport.get("args").cloned().filter(Value::is_array).unwrap_or_else(|| json!([])),
    });
    if let Some(env) = transport
        .get("env")
        .and_then(Value::as_object)
        .filter(|env| !env.is_empty())
    {
        entry["env"] = Value::Object(env.clone());
    }
    Ok(Some(entry))
}

/// Run one client CLI step; a non-zero exit is `CLIENT_COMMAND_FAILED`.
pub fn run_step(cli: &Path, args: &[String]) -> Result<(), ConnectError> {
    let output = run_command(cli, args, COMMAND_TIMEOUT)?;
    if output.success() {
        return Ok(());
    }
    Err(ConnectError::new(
        "CLIENT_COMMAND_FAILED",
        format!(
            "`{} {}` failed (exit {:?}): {}",
            cli.file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_default(),
            args.first().map(String::as_str).unwrap_or_default(),
            output.status,
            output.stderr.trim().chars().take(200).collect::<String>()
        ),
        "Run the client's command from the manual configuration in a terminal to see the full error.",
    ))
}

/// The client CLI of a CLI target, or `CLIENT_NOT_FOUND`.
pub fn require_cli(client: Client, detection: &Detection) -> Result<&Path, ConnectError> {
    detection
        .cli
        .as_deref()
        .ok_or_else(|| client_not_found(client))
}

/// POSIX single-quoted rendering of an argv, for display only (never executed).
pub fn shell_display(argv: &[String]) -> String {
    argv.iter()
        .map(|arg| {
            if !arg.is_empty()
                && arg
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./=:@,+".contains(c))
            {
                arg.clone()
            } else {
                format!("'{}'", arg.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// TOML block for Codex's `config.toml` (basic strings; JSON escapes are valid TOML).
pub fn codex_toml(entry: &Value) -> String {
    let quote = |value: &Value| {
        value
            .as_str()
            .map(|s| json!(s).to_string())
            .unwrap_or_default()
    };
    let args: Vec<String> = entry["args"]
        .as_array()
        .into_iter()
        .flatten()
        .map(quote)
        .collect();
    let mut text = format!(
        "[mcp_servers.{ENTRY_NAME}]\ncommand = {}\nargs = [{}]\n",
        quote(&entry["command"]),
        args.join(", ")
    );
    if let Some(env) = entry.get("env").and_then(Value::as_object) {
        text.push_str(&format!("\n[mcp_servers.{ENTRY_NAME}.env]\n"));
        for (key, value) in env {
            text.push_str(&format!("{} = {}\n", json!(key), quote(value)));
        }
    }
    text
}

/// What to copy by hand for this target (also shown next to every preview).
pub fn manual(
    target_client: Client,
    scope: Scope,
    location: Option<&Path>,
    entry: &Value,
) -> Value {
    let block = json!({ json_edit::SERVERS_KEY: { ENTRY_NAME: entry } });
    match (target_client, scope) {
        (Client::ClaudeCode, Scope::User) => {
            let mut argv = vec!["claude".to_string()];
            argv.extend(claude_add_args(entry));
            json!({
                "text": "Run this command in a terminal (Claude Code user scope).",
                "command": shell_display(&argv),
                "argv": argv,
            })
        }
        (Client::ClaudeCode, Scope::Project) => json!({
            "text": format!(
                "Add the nautaz member to mcpServers in {} (create the file if it does not exist).",
                location.map(|p| p.display().to_string()).unwrap_or_default()
            ),
            "json": block,
        }),
        (Client::Codex, _) => {
            let mut argv = vec!["codex".to_string()];
            argv.extend(codex_add_args(entry));
            json!({
                "text": "Run this command in a terminal, or add the TOML block to the Codex configuration file you use (for example ~/.codex/config.toml).",
                "command": shell_display(&argv),
                "argv": argv,
                "toml": codex_toml(entry),
            })
        }
        (Client::Cursor, _) => json!({
            "text": format!(
                "Add the nautaz member to mcpServers in {} (create the file if it does not exist).",
                location.map(|p| p.display().to_string()).unwrap_or_default()
            ),
            "json": block,
        }),
        (Client::Generic, _) => {
            let mut argv = vec![entry["command"].as_str().unwrap_or_default().to_string()];
            argv.extend(
                entry["args"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|arg| arg.as_str().unwrap_or_default().to_string()),
            );
            json!({
                "text": "Configure your MCP client to start this stdio server (command and arguments; JSON block for clients that use mcpServers).",
                "command": shell_display(&argv),
                "argv": argv,
                "env": entry.get("env").cloned().unwrap_or_else(|| json!({})),
                "json": block,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(home: &str) -> HostEnv {
        HostEnv {
            home: PathBuf::from(home),
            path_var: None,
            claude_config_dir: None,
        }
    }

    /// `dir` joined with `file` as the host prints it (`/home/u/.claude.json` on Unix).
    fn shown(dir: &str, file: &str) -> String {
        Path::new(dir).join(file).display().to_string()
    }

    #[test]
    fn s042_c02_targets_per_client_and_scope() {
        let env = env("/home/u");
        let project = Path::new("/w/My Project");
        let t = target(Client::ClaudeCode, Scope::Project, project, &env).unwrap();
        assert_eq!(
            (t.method, t.location.clone()),
            (Method::File, Some(PathBuf::from("/w/My Project/.mcp.json")))
        );
        assert!(t.stdio_type);
        let t = target(Client::ClaudeCode, Scope::User, project, &env).unwrap();
        assert_eq!(
            (t.method, t.key()),
            (Method::Cli, shown("/home/u", ".claude.json"))
        );
        let with_dir = HostEnv {
            claude_config_dir: Some(PathBuf::from("/cfg")),
            ..env.clone()
        };
        assert_eq!(
            target(Client::ClaudeCode, Scope::User, project, &with_dir)
                .unwrap()
                .key(),
            shown("/cfg", ".claude.json")
        );
        let t = target(Client::Cursor, Scope::User, project, &env).unwrap();
        assert_eq!(t.location, Some(PathBuf::from("/home/u/.cursor/mcp.json")));
        assert_eq!(t.new_mode, 0o600);
        let t = target(Client::Cursor, Scope::Project, project, &env).unwrap();
        assert_eq!(
            t.location,
            Some(PathBuf::from("/w/My Project/.cursor/mcp.json"))
        );
        assert!(!t.stdio_type);
        assert_eq!(
            target(Client::Codex, Scope::Project, project, &env)
                .unwrap_err()
                .code,
            "SCOPE_UNSUPPORTED"
        );
        assert_eq!(
            target(Client::Generic, Scope::User, project, &env)
                .unwrap()
                .method,
            Method::Manual
        );
        assert_eq!(Client::ClaudeCode.default_scope(true), Scope::Project);
        assert_eq!(Client::Codex.default_scope(true), Scope::User);
        assert_eq!(Client::Cursor.default_scope(false), Scope::User);
    }

    #[test]
    fn s042_c01_client_cli_argv_never_needs_a_shell() {
        let entry = json!({"command": "/a b/nautaz", "args": ["mcp", "--socket", "/x y.sock"], "env": {"LD_LIBRARY_PATH": "/a b"}});
        assert_eq!(
            codex_add_args(&entry),
            [
                "mcp",
                "add",
                "nautaz",
                "--env",
                "LD_LIBRARY_PATH=/a b",
                "--",
                "/a b/nautaz",
                "mcp",
                "--socket",
                "/x y.sock"
            ]
        );
        let claude =
            claude_add_args(&json!({"type": "stdio", "command": "/a b/nautaz", "args": ["mcp"]}));
        assert_eq!(claude[..3], ["mcp", "add-json", "nautaz"]);
        assert_eq!(
            serde_json::from_str::<Value>(&claude[3]).unwrap()["command"],
            "/a b/nautaz"
        );
        assert_eq!(claude[4..], ["-s", "user"]);
        assert_eq!(
            shell_display(&["codex".into(), "/a b/it's".into(), "mcp".into()]),
            "codex '/a b/it'\\''s' mcp"
        );
        let toml = codex_toml(&entry);
        assert!(toml.contains("command = \"/a b/nautaz\""), "{toml}");
        assert!(
            toml.contains("args = [\"mcp\", \"--socket\", \"/x y.sock\"]"),
            "{toml}"
        );
        assert!(toml.contains("\"LD_LIBRARY_PATH\" = \"/a b\""), "{toml}");
    }

    #[test]
    fn s042_c02_codex_get_output_maps_to_an_entry() {
        let ok = |stdout: &str| CommandOutput {
            status: Some(0),
            stdout: stdout.into(),
            stderr: String::new(),
        };
        let out = ok(
            r#"{"name":"nautaz","enabled":true,"transport":{"type":"stdio","command":"/n","args":["mcp"],"env":null,"env_vars":[]}}"#,
        );
        assert_eq!(
            codex_entry_from_get(&out).unwrap(),
            Some(json!({"command": "/n", "args": ["mcp"]}))
        );
        let out =
            ok(r#"{"transport":{"type":"stdio","command":"/n","args":["mcp"],"env":{"A":"1"}}}"#);
        assert_eq!(
            codex_entry_from_get(&out).unwrap(),
            Some(json!({"command": "/n", "args": ["mcp"], "env": {"A": "1"}}))
        );
        let missing = CommandOutput {
            status: Some(1),
            stdout: String::new(),
            stderr: "Error: No MCP server named 'nautaz' found.".into(),
        };
        assert_eq!(codex_entry_from_get(&missing).unwrap(), None);
        let broken = CommandOutput {
            status: Some(2),
            stdout: String::new(),
            stderr: "panic".into(),
        };
        assert_eq!(
            codex_entry_from_get(&broken).unwrap_err().code,
            "CLIENT_COMMAND_FAILED"
        );
        assert_eq!(
            codex_entry_from_get(&ok("nope")).unwrap_err().code,
            "CLIENT_COMMAND_FAILED"
        );
    }

    #[cfg(unix)]
    #[test]
    fn s042_c01_client_binary_only_from_absolute_path_entries_outside_the_project() {
        use std::os::unix::fs::PermissionsExt;
        let root = super::super::files::tests::scratch("path");
        let bin = root.join("bin dir");
        let project = root.join("project");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(project.join("tools")).unwrap();
        for dir in [&bin, &project.join("tools")] {
            let fake = dir.join("codex");
            std::fs::write(&fake, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path =
            std::env::join_paths([PathBuf::from("."), project.join("tools"), bin.clone()]).unwrap();
        assert_eq!(
            find_on_path("codex", Some(&path), Some(&project)),
            Some(bin.join("codex"))
        );
        let only_project = std::env::join_paths([project.join("tools")]).unwrap();
        assert_eq!(
            find_on_path("codex", Some(&only_project), Some(&project)),
            None
        );
        assert_eq!(find_on_path("codex", None, None), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn s042_c01_commands_time_out_and_report_output() {
        let out = run_command(
            Path::new("/bin/sh"),
            &["-c".into(), "echo hi; echo err >&2; exit 3".into()],
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(
            (out.status, out.stdout.as_str(), out.stderr.as_str()),
            (Some(3), "hi\n", "err\n")
        );
        let started = std::time::Instant::now();
        let error = run_command(
            Path::new("/bin/sh"),
            &["-c".into(), "sleep 5".into()],
            Duration::from_millis(200),
        )
        .unwrap_err();
        assert_eq!(error.code, "CLIENT_COMMAND_FAILED");
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
