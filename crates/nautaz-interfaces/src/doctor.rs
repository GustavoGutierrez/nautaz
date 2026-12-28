//! Spec 042 C03: `nautaz doctor`, a staged diagnosis of the agent connection.
//!
//! Stages: `executable` (the path agents should launch), `endpoint` (`capabilities` over
//! the socket, no retry by default), `mcp` (that executable started as `mcp`, the way a
//! host does: `initialize` + `tools/list`), `isolated` (through that MCP child: a fresh
//! space loads a local fixture served by the doctor and reads its random marker; the space
//! is closed even after a failure) and per-client facts: `configured`, `serverVerified`
//! and `agentConnected` (only after a real host was observed calling `nautaz mcp`).

use crate::connect::adapters::{self, Client};
use crate::connect::command::{self, Context};
use crate::connect::{ConnectError, observed};
use nautaz_protocol::CommandError;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// `clientInfo.name` of the doctor's own MCP session (maps to no adapter, and its child
/// runs with `NAUTAZ_MCP_OBSERVE=0`, so it is never recorded as a host).
pub const DOCTOR_CLIENT_NAME: &str = "nautaz-doctor";
/// The tools every Nautaz MCP server lists (`mcp::TOOL_NAMES`).
const MCP_TOOLS: [&str; 5] = ["workspace", "observe", "act", "run", "inspect"];
const RPC_TIMEOUT: Duration = Duration::from_secs(20);
const MARKER_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorOptions {
    pub socket: PathBuf,
    pub json: bool,
    pub client: Option<Client>,
    pub isolated: bool,
    /// `--connect-timeout`: retry the endpoint while it starts (default: no retry).
    pub connect_timeout: Option<Duration>,
}

pub fn parse(
    args: &[String],
    xdg_runtime: Option<&Path>,
    user: Option<&str>,
) -> Result<DoctorOptions, CommandError> {
    let usage = CommandError::invalid_argument;
    let mut socket = None;
    let mut options = DoctorOptions {
        socket: PathBuf::new(),
        json: false,
        client: None,
        isolated: true,
        connect_timeout: None,
    };
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        let mut value = |label: &str| -> Result<String, CommandError> {
            if let Some(value) = inline.clone() {
                index += 1;
                return Ok(value);
            }
            let value = args
                .get(index + 1)
                .cloned()
                .ok_or_else(|| usage(format!("{label} requires a value")))?;
            index += 2;
            Ok(value)
        };
        match name {
            "--json" => {
                options.json = true;
                index += 1;
            }
            "--no-isolated" => {
                options.isolated = false;
                index += 1;
            }
            "--socket" => socket = Some(PathBuf::from(value("--socket")?)),
            "--client" => {
                let raw = value("--client")?;
                options.client = Some(Client::parse(&raw).ok_or_else(|| {
                    usage(format!(
                        "--client must be one of {}",
                        Client::ALL.map(Client::as_str).join(", ")
                    ))
                })?);
            }
            "--connect-timeout" => {
                let raw = value("--connect-timeout")?;
                options.connect_timeout = Some(
                    nautaz_runtime::transport::retry::parse_connect_timeout(&raw).map_err(usage)?,
                );
            }
            _ => return Err(usage(format!("unknown doctor option {arg:?}"))),
        }
    }
    options.socket = crate::client::resolve_socket_path(socket.as_deref(), xdg_runtime, user)?;
    Ok(options)
}

fn pass(details: Value) -> Value {
    let mut stage = json!({"status": "pass"});
    merge(&mut stage, details);
    stage
}

fn fail(error: &ConnectError, details: Value) -> Value {
    let mut stage = json!({
        "status": "fail",
        "code": error.code,
        "message": error.message,
        "action": error.action,
    });
    merge(&mut stage, details);
    stage
}

fn skip(reason: &str) -> Value {
    json!({"status": "skip", "reason": reason})
}

/// Spec 057 (N06): nothing can open the test page. Skipped, never passed nor a failure.
fn no_engine_skip() -> Value {
    let error = nautaz_protocol::engine_not_installed();
    let mut stage = skip(&error.message);
    merge(&mut stage, json!({"code": error.code}));
    stage
}

fn merge(stage: &mut Value, details: Value) {
    if let (Some(stage), Value::Object(details)) = (stage.as_object_mut(), details) {
        stage.extend(details);
    }
}

fn passed(stage: &Value) -> bool {
    stage["status"] == "pass"
}

pub fn run(options: &DoctorOptions) -> i32 {
    let report = diagnose(options);
    let ok = report["ok"] == json!(true);
    if options.json {
        println!("{report}");
    } else {
        println!("{}", human(&report));
    }
    if ok { 0 } else { 1 }
}

fn diagnose(options: &DoctorOptions) -> Value {
    diagnose_with(options, None, &mut |_, _| {})
}

/// The stages in report order (the window shows them as a checklist).
pub const STAGES: [&str; 4] = ["executable", "endpoint", "mcp", "isolated"];

/// The report `nautaz doctor --json` prints, without printing. `progress(stage, result)`
/// runs as each stage finishes (the window's assistant shows them one by one); `project`
/// is the folder whose project-scope files the `clients` part reads.
pub fn diagnose_with(
    options: &DoctorOptions,
    project: Option<&Path>,
    progress: &mut dyn FnMut(&str, &Value),
) -> Value {
    let mut stages = serde_json::Map::new();
    let ctx = match Context::new(&options.socket, project) {
        Ok(ctx) => ctx,
        Err(error) => {
            let failed = fail(&error, json!({}));
            progress("executable", &failed);
            stages.insert("executable".into(), failed);
            for name in ["endpoint", "mcp", "isolated"] {
                let skipped = skip("the executable could not be resolved");
                progress(name, &skipped);
                stages.insert(name.into(), skipped);
            }
            return json!({"ok": false, "stages": stages, "clients": []});
        }
    };
    let executable = executable_stage(&ctx);
    progress("executable", &executable);
    let mut endpoint = endpoint_stage(options);
    // Spec 042: hosts like Codex start `nautaz mcp` without XDG_RUNTIME_DIR/USER.
    let scrubbed = crate::client::scrubbed_default_socket_path().ok();
    merge(
        &mut endpoint,
        json!({"scrubbedSocket": scrubbed.as_ref().map(|path| path.display().to_string())}),
    );
    if let Some(warning) = endpoint_env_warning(
        &options.socket,
        scrubbed.as_deref(),
        ctx.socket_arg.is_some(),
    ) {
        merge(&mut endpoint, json!({"warning": warning}));
    }
    progress("endpoint", &endpoint);
    let browser = endpoint["browserAvailable"] == json!(true);
    let mut child = None;
    let mcp = if passed(&executable) {
        match McpChild::start(&ctx, &options.socket) {
            Ok(mut started) => {
                let stage = started.handshake();
                child = Some(started);
                stage
            }
            Err(error) => fail(&error, json!({})),
        }
    } else {
        skip("the executable stage failed")
    };
    progress("mcp", &mcp);
    let isolated = if !options.isolated {
        skip("--no-isolated")
    } else if !passed(&endpoint) {
        skip("Nautaz is not reachable on the socket")
    } else if !browser {
        no_engine_skip()
    } else if !passed(&mcp) {
        skip("the mcp stage failed")
    } else {
        match child.as_mut() {
            Some(child) => isolated_stage(child),
            None => skip("the mcp stage failed"),
        }
    };
    progress("isolated", &isolated);
    if let Some(child) = child {
        child.stop();
    }
    let clients = clients_report(&ctx, options.client, passed(&mcp));
    let ok = [&executable, &endpoint, &mcp, &isolated]
        .iter()
        .all(|stage| stage["status"] != "fail");
    stages.insert("executable".into(), executable);
    stages.insert("endpoint".into(), endpoint);
    stages.insert("mcp".into(), mcp);
    stages.insert("isolated".into(), isolated);
    json!({"ok": ok, "stages": stages, "clients": clients})
}

fn executable_stage(ctx: &Context) -> Value {
    let details = json!({
        "path": ctx.exe.command.display().to_string(),
        "via": ctx.exe.via.as_str(),
        "env": ctx.exe.env,
    });
    if adapters::is_executable(&ctx.exe.command) {
        pass(details)
    } else {
        fail(
            &ConnectError::new(
                "EXECUTABLE_NOT_FOUND",
                format!("{} is not an executable file", ctx.exe.command.display()),
                "Reinstall Nautaz or run doctor from the installed nautaz command.",
            ),
            details,
        )
    }
}

fn endpoint_stage(options: &DoctorOptions) -> Value {
    let socket = options.socket.display().to_string();
    let request = json!({"id": "doctor-capabilities", "method": "capabilities"}).to_string();
    let budget = options.connect_timeout.unwrap_or(Duration::ZERO);
    let not_running = |code: &str, message: String| {
        let error = ConnectError {
            code: if code == "SOCKET_CONNECT" {
                "ENDPOINT_UNREACHABLE"
            } else {
                "ENDPOINT_FAILED"
            },
            message,
            action: format!(
                "Start Nautaz (open the Nautaz window, or run `nautaz serve --socket {socket}`) and run doctor again."
            ),
        };
        fail(&error, json!({"socket": socket}))
    };
    let line = match nautaz_runtime::transport::exchange_with_retry(
        &options.socket,
        &request,
        Duration::from_secs(10),
        budget,
    ) {
        Ok(line) => line,
        Err(error) => {
            return not_running(error.code, format!("{}: {}", error.code, error.message));
        }
    };
    let reply: Value = serde_json::from_str(line.trim()).unwrap_or(Value::Null);
    if reply["ok"] != json!(true) {
        return not_running(
            "",
            format!("unexpected capabilities reply: {}", line.trim()),
        );
    }
    let result = &reply["result"];
    pass(json!({
        "socket": socket,
        "browserAvailable": browser_available(result),
        "window": result["window"]["present"] == json!(true),
    }))
}

/// A warning when a host that starts `nautaz mcp` with a scrubbed environment (no
/// `XDG_RUNTIME_DIR`, `USER`, `TMPDIR`) would look for another endpoint than `live`, and
/// the configured entry does not name it with `--socket`.
fn endpoint_env_warning(
    live: &Path,
    scrubbed: Option<&Path>,
    entry_names_socket: bool,
) -> Option<Value> {
    if entry_names_socket || scrubbed == Some(live) {
        return None;
    }
    let elsewhere = scrubbed.map_or_else(
        || "cannot resolve any endpoint".to_string(),
        |path| format!("would look for {}", path.display()),
    );
    Some(json!({
        "code": "ENDPOINT_ENV_DEPENDENT",
        "message": format!(
            "Nautaz listens on {}, but an agent host that starts `nautaz mcp` without XDG_RUNTIME_DIR {elsewhere}.",
            live.display()
        ),
        "action": format!(
            "Run `nautaz connect` again so the entry passes --socket {}, or forward XDG_RUNTIME_DIR to the MCP server.",
            live.display()
        ),
    }))
}

/// The protocol-only build says `browserAvailable:false`; the CEF engine says `engine:"cef"`.
fn browser_available(capabilities: &Value) -> bool {
    match capabilities
        .get("browserAvailable")
        .and_then(Value::as_bool)
    {
        Some(available) => available,
        None => capabilities["engine"]
            .as_str()
            .is_some_and(|engine| engine != "none"),
    }
}

/// `<exe> mcp --socket S` as a child, spoken to like a host would.
struct McpChild {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next: u64,
}

impl McpChild {
    fn start(ctx: &Context, socket: &Path) -> Result<Self, ConnectError> {
        let mut command = Command::new(&ctx.exe.command);
        command
            .arg("mcp")
            .arg("--socket")
            .arg(socket)
            .envs(&ctx.exe.env)
            .env(observed::ENV_OBSERVE, "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().map_err(|error| {
            ConnectError::new(
                "MCP_START_FAILED",
                format!("cannot start {} mcp: {error}", ctx.exe.command.display()),
                "Reinstall Nautaz, or check that the executable runs from a terminal.",
            )
        })?;
        let stdout = child.stdout.take().expect("piped stdout");
        let (sender, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            stdin: child.stdin.take(),
            child,
            lines,
            next: 0,
        })
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("stdin closed")?;
        stdin
            .write_all(format!("{message}\n").as_bytes())
            .and_then(|_| stdin.flush())
            .map_err(|error| error.to_string())
    }

    fn rpc(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        self.next += 1;
        let id = format!("doctor-{}", self.next);
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self
                .lines
                .recv_timeout(left)
                .map_err(|_| format!("no reply to {method} within {} s", timeout.as_secs()))?;
            let Ok(reply) = serde_json::from_str::<Value>(&line) else {
                return Err(format!(
                    "stdout is not JSON-RPC: {}",
                    line.chars().take(120).collect::<String>()
                ));
            };
            if reply["id"] != json!(id) {
                continue;
            }
            if let Some(error) = reply.get("error") {
                return Err(format!("{method}: {error}"));
            }
            return Ok(reply["result"].clone());
        }
    }

    fn handshake(&mut self) -> Value {
        let failed = |message: String| {
            fail(
                &ConnectError::new(
                    "MCP_HANDSHAKE_FAILED",
                    message,
                    "Run `nautaz mcp` from a terminal to see its error; reinstall Nautaz if it does not start.",
                ),
                json!({}),
            )
        };
        let init = match self.rpc(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": DOCTOR_CLIENT_NAME, "version": env!("CARGO_PKG_VERSION")},
            }),
            RPC_TIMEOUT,
        ) {
            Ok(init) => init,
            Err(error) => return failed(error),
        };
        let _ = self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        let tools = match self.rpc("tools/list", json!({}), RPC_TIMEOUT) {
            Ok(result) => result["tools"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|tool| tool["name"].as_str().map(str::to_string))
                .collect::<Vec<_>>(),
            Err(error) => return failed(error),
        };
        let details = json!({
            "protocolVersion": init["protocolVersion"],
            "serverVersion": init["serverInfo"]["version"],
            "tools": tools,
        });
        let missing: Vec<&str> = MCP_TOOLS
            .into_iter()
            .filter(|name| !tools.iter().any(|tool| tool == name))
            .collect();
        if missing.is_empty() {
            pass(details)
        } else {
            fail(
                &ConnectError::new(
                    "MCP_TOOLS_MISSING",
                    format!("tools/list lacks {}", missing.join(", ")),
                    "The executable is an older or different Nautaz; update it and run doctor again.",
                ),
                details,
            )
        }
    }

    /// `tools/call`: the parsed text body, or the tool error.
    fn tool(&mut self, name: &str, arguments: Value) -> Result<Value, String> {
        let result = self.rpc(
            "tools/call",
            json!({"name": name, "arguments": arguments}),
            RPC_TIMEOUT,
        )?;
        let body = result["content"][0]["text"]
            .as_str()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .unwrap_or(Value::Null);
        if result["isError"] == json!(true) {
            return Err(format!(
                "{name}: {} {}",
                body["error"]["code"].as_str().unwrap_or("ERROR"),
                body["error"]["message"].as_str().unwrap_or_default()
            ));
        }
        Ok(body)
    }

    fn stop(mut self) {
        drop(self.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A random-enough marker for one run.
fn marker() -> String {
    use sha2::{Digest, Sha256};
    let seed = format!(
        "{}-{:?}-{:?}",
        std::process::id(),
        std::time::SystemTime::now(),
        Instant::now()
    );
    let digest = Sha256::digest(seed.as_bytes());
    let hex: String = digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("nautaz-doctor-{hex}")
}

/// One-page HTTP fixture on `127.0.0.1:<ephemeral>`, served until the process exits.
fn serve_fixture(marker: &str) -> std::io::Result<String> {
    serve_page(format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Nautaz doctor</title></head><body><p id=\"marker\">{marker}</p></body></html>"
    ))
}

/// Serves `body` as the only page of `127.0.0.1:<ephemeral>`, until the process exits.
pub(crate) fn serve_page(body: String) -> std::io::Result<String> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let address = listener.local_addr()?;
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let body = body.clone();
            std::thread::spawn(move || {
                use std::io::Read;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut request = Vec::new();
                let mut buffer = [0u8; 1024];
                while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                    match stream.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => request.extend_from_slice(&buffer[..read]),
                    }
                    if request.len() > 64 * 1024 {
                        break;
                    }
                }
                let favicon = request.starts_with(b"GET /favicon");
                let response = if favicon {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                let _ = stream.write_all(response.as_bytes());
            });
        }
    });
    Ok(format!("http://127.0.0.1:{}/", address.port()))
}

fn isolated_stage(child: &mut McpChild) -> Value {
    let failed = |message: String, details: Value| {
        fail(
            &ConnectError::new(
                "ISOLATED_CHECK_FAILED",
                message,
                "Check that Nautaz can open pages (run `nautaz cli capabilities`); restart Nautaz and run doctor again.",
            ),
            details,
        )
    };
    let marker = marker();
    let url = match serve_fixture(&marker) {
        Ok(url) => url,
        Err(error) => {
            return failed(
                format!("cannot serve the local fixture: {error}"),
                json!({}),
            );
        }
    };
    let space = match child.tool("workspace", json!({"action": "create"})) {
        Ok(created) => match created["space"].as_str() {
            Some(space) => space.to_string(),
            None => {
                return failed(
                    format!("workspace create returned no space: {created}"),
                    json!({}),
                );
            }
        },
        Err(error) => return failed(error, json!({})),
    };
    let started = Instant::now();
    let outcome = (|| -> Result<u128, String> {
        child.tool(
            "act",
            json!({"action": "navigate", "space": space, "url": url}),
        )?;
        // Reading text while the page is still loading can block the probe; wait first.
        child.tool(
            "observe",
            json!({"action": "wait", "space": space, "condition": {"kind": "load"}, "timeoutMs": 10000}),
        )?;
        let mut last;
        loop {
            match child.tool("observe", json!({"action": "text", "space": space})) {
                Ok(text) if text.to_string().contains(&marker) => {
                    return Ok(started.elapsed().as_millis());
                }
                Ok(text) => last = text.to_string().chars().take(160).collect(),
                Err(error) => last = error,
            }
            if started.elapsed() > MARKER_TIMEOUT {
                return Err(format!(
                    "the marker did not appear within {} s (last read: {last})",
                    MARKER_TIMEOUT.as_secs()
                ));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    })();
    // Always close the test space, also after a failure.
    let closed = child
        .tool("workspace", json!({"action": "close", "space": space}))
        .is_ok();
    let details = json!({"space": space, "url": url, "closed": closed});
    match outcome {
        Ok(elapsed) => {
            let mut stage = pass(details);
            stage["markerMs"] = json!(elapsed);
            stage
        }
        Err(error) => failed(error, details),
    }
}

fn clients_report(ctx: &Context, only: Option<Client>, mcp_passed: bool) -> Vec<Value> {
    let observations = ctx
        .config_dir
        .as_deref()
        .map(observed::load_all)
        .unwrap_or_default();
    let ledger = ctx.ledger();
    Client::ALL
        .into_iter()
        .filter(|client| only.is_none_or(|only| only == *client))
        .map(|client| {
            let detection = adapters::detect(client, &ctx.env, None, true);
            let mut configured_targets = Vec::new();
            let scopes: Vec<Value> = client
                .scopes()
                .iter()
                .map(|scope| match command::inspect(ctx, client, *scope, false) {
                    Ok(view) => {
                        if view.configured() {
                            configured_targets.push(view.target.key());
                        }
                        json!({
                            "scope": scope.as_str(),
                            "target": view.target.location.as_ref().map(|p| p.display().to_string()),
                            "state": view.state(),
                        })
                    }
                    Err((error, _)) => json!({"scope": scope.as_str(), "error": error.to_json()}),
                })
                .collect();
            let observation = observed::latest_for_adapter(&observations, client.as_str());
            let mut report = json!({
                "client": client.as_str(),
                "detected": detection.detected,
                "how": detection.how,
                "version": detection.version,
                "scopes": scopes,
                "observedVersion": observation.and_then(|o| o.version.clone()),
                "lastSeenAt": observation.map(|o| o.last_seen_at),
            });
            if client == Client::Generic {
                // Nothing Nautaz can read back: only the server check applies.
                report["configured"] = Value::Null;
                report["serverVerified"] = Value::Null;
                report["agentConnected"] = Value::Null;
                return report;
            }
            let configured = !configured_targets.is_empty();
            let targets: Vec<&str> = configured_targets.iter().map(String::as_str).collect();
            let since = ledger.last_write(client.as_str(), &targets).unwrap_or(0);
            report["configured"] = json!(configured);
            report["configuredAt"] = json!(since);
            report["serverVerified"] = json!(configured && mcp_passed);
            report["agentConnected"] =
                json!(configured && observation.is_some_and(|o| o.last_seen_at > since));
            report
        })
        .collect()
}

/// Hosts observed calling `nautaz mcp`, per adapter, and when Nautaz last wrote each
/// adapter's entry. Files only (no client CLI, no MCP child): the window polls it while it
/// waits for «agente conectado». Never arguments, results or other servers' entries.
pub fn observed_status() -> Value {
    let Some(dir) = command::config_dir() else {
        return json!({"clients": []});
    };
    let observations = observed::load_all(&dir);
    let ledger = std::fs::read_to_string(dir.join(crate::connect::ledger::LEDGER_FILE))
        .map(|text| crate::connect::ledger::Ledger::parse(&text))
        .unwrap_or_default();
    let clients: Vec<Value> = Client::ALL
        .into_iter()
        .map(|client| {
            let observation = observed::latest_for_adapter(&observations, client.as_str());
            let written = ledger
                .records
                .iter()
                .filter(|record| record.client == client.as_str())
                .map(|record| record.written_at)
                .max();
            json!({
                "client": client.as_str(),
                "host": observation.map(|o| o.name.clone()),
                "version": observation.and_then(|o| o.version.clone()),
                "lastSeenAt": observation.map(|o| o.last_seen_at),
                "writtenAt": written,
            })
        })
        .collect();
    json!({"clients": clients})
}

fn human(report: &Value) -> String {
    let text = |value: &Value| match value {
        Value::String(text) => text.clone(),
        Value::Null => "-".into(),
        other => other.to_string(),
    };
    let mut lines = Vec::new();
    for name in ["executable", "endpoint", "mcp", "isolated"] {
        let stage = &report["stages"][name];
        let status = text(&stage["status"]);
        let summary = match (name, status.as_str()) {
            (_, "fail") => format!("{}: {}", text(&stage["code"]), text(&stage["message"])),
            (_, "skip") => text(&stage["reason"]),
            ("executable", _) => format!("{} ({})", text(&stage["path"]), text(&stage["via"])),
            ("endpoint", _) => format!(
                "{} (browser: {}, window: {})",
                text(&stage["socket"]),
                if stage["browserAvailable"] == json!(true) {
                    "yes"
                } else {
                    "no"
                },
                if stage["window"] == json!(true) {
                    "yes"
                } else {
                    "no"
                }
            ),
            ("mcp", _) => format!(
                "{} tools, protocol {}",
                stage["tools"].as_array().map_or(0, Vec::len),
                text(&stage["protocolVersion"])
            ),
            _ => format!(
                "marker read in {} ms, test space closed",
                text(&stage["markerMs"])
            ),
        };
        lines.push(format!("[{status}] {name:<11} {summary}"));
        if let Some(warning) = stage.get("warning") {
            lines.push(format!("       Warning: {}", text(&warning["message"])));
            lines.push(format!("       What to do: {}", text(&warning["action"])));
        }
        if status == "fail" {
            lines.push(format!("       What to do: {}", text(&stage["action"])));
        }
    }
    let yes_no = |value: &Value| match value {
        Value::Bool(true) => "yes",
        Value::Bool(false) => "no",
        _ => "n/a",
    };
    lines.push("Clients:".into());
    for client in report["clients"].as_array().into_iter().flatten() {
        lines.push(format!(
            "  {:<12} detected: {:<3}  configured: {:<3}  server verified: {:<3}  agent connected: {}",
            text(&client["client"]),
            yes_no(&client["detected"]),
            yes_no(&client["configured"]),
            yes_no(&client["serverVerified"]),
            yes_no(&client["agentConnected"]),
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn s042_c03_doctor_arguments() {
        // `--socket` is a named pipe on Windows and a socket path elsewhere.
        let socket = if cfg!(windows) {
            r"\\.\pipe\nautaz-a b"
        } else {
            "/tmp/a b.sock"
        };
        let options = parse(
            &args(&[
                "--json",
                "--socket",
                socket,
                "--client",
                "codex",
                "--no-isolated",
                "--connect-timeout=3",
            ]),
            Some(Path::new("/run/user/1")),
            Some("u"),
        )
        .unwrap();
        assert!(options.json && !options.isolated);
        assert_eq!(options.socket, PathBuf::from(socket));
        assert_eq!(options.client, Some(Client::Codex));
        assert_eq!(options.connect_timeout, Some(Duration::from_secs(3)));
        let defaults = parse(&[], Some(Path::new("/run/user/1")), Some("u")).unwrap();
        assert!(defaults.isolated && defaults.connect_timeout.is_none());
        for bad in [&["--client", "vim"][..], &["--bogus"], &["--socket"]] {
            assert_eq!(
                parse(&args(bad), Some(Path::new("/run/user/1")), Some("u"))
                    .unwrap_err()
                    .code,
                "INVALID_ARGUMENT"
            );
        }
    }

    #[test]
    fn s042_c03_browser_availability_from_both_builds() {
        assert!(browser_available(&json!({"engine": "cef"})));
        assert!(!browser_available(
            &json!({"engine": "none", "browserAvailable": false})
        ));
        assert!(!browser_available(&json!({"browserAvailable": false})));
        assert!(!browser_available(&json!({})));
    }

    #[test]
    fn n06_without_an_engine_the_browsing_stage_is_skipped_with_its_reason() {
        let stage = no_engine_skip();
        assert_eq!(stage["status"], "skip");
        assert!(!passed(&stage));
        assert_eq!(stage["code"], "ENGINE_NOT_INSTALLED");
        let reason = stage["reason"].as_str().unwrap();
        assert!(reason.contains("no browser engine"), "{reason}");
        // The text report shows the reason too.
        let text = human(&json!({"stages": {"isolated": stage}, "clients": []}));
        assert!(text.contains("[skip] isolated"), "{text}");
        assert!(text.contains("no browser engine"), "{text}");
    }

    #[test]
    fn s042_scrubbed_environment_mismatch_is_reported() {
        let live = Path::new("/custom/rt/nautaz/nautaz.sock");
        let warning = endpoint_env_warning(
            live,
            Some(Path::new("/run/user/1000/nautaz/nautaz.sock")),
            false,
        )
        .unwrap();
        assert_eq!(warning["code"], "ENDPOINT_ENV_DEPENDENT");
        assert!(
            warning["message"]
                .as_str()
                .unwrap()
                .contains("/run/user/1000")
        );
        assert!(warning["action"].as_str().unwrap().contains("--socket"));
        // Same endpoint either way, or the entry already names it with --socket.
        assert_eq!(endpoint_env_warning(live, Some(live), false), None);
        assert_eq!(
            endpoint_env_warning(live, Some(Path::new("/tmp/nautaz-alice/nautaz.sock")), true),
            None
        );
        assert!(endpoint_env_warning(live, None, false).is_some());
    }

    #[test]
    fn s042_c03_doctor_session_is_never_a_host() {
        assert_eq!(observed::adapter_for_host(DOCTOR_CLIENT_NAME), None);
    }

    #[test]
    fn s042_c03_fixture_serves_the_marker() {
        let url = serve_fixture("m-123").unwrap();
        let address = url.trim_start_matches("http://").trim_end_matches('/');
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        use std::io::Read;
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(response.contains("m-123"));
        assert_ne!(marker(), marker());
    }
}
