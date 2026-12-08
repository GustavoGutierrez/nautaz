//! Spec 042-A: `nautaz connect list|<client>` (preview, `--apply`, `--revert`, `--manual`).

use super::adapters::{self, Client, Current, Detection, HostEnv, Method, Scope, Target};
use super::exec::{self, ResolvedExe};
use super::ledger::{LEDGER_FILE, Ledger, Record};
use super::plan::{self, ApplyPlan, RevertPlan};
use super::{ConnectError, files, json_edit, now_ms};
use nautaz_protocol::CommandError;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Preview,
    Apply { expect: Option<String> },
    Revert { expect: Option<String> },
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectCommand {
    List,
    Client {
        client: Client,
        scope: Option<Scope>,
        mode: Mode,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectOptions {
    pub command: ConnectCommand,
    /// Resolved endpoint (explicit `--socket` or the default).
    pub socket: PathBuf,
    pub project: Option<PathBuf>,
    pub json: bool,
}

fn usage(message: impl Into<String>) -> CommandError {
    CommandError::invalid_argument(message)
}

/// Parse the arguments after `connect`.
pub fn parse(
    args: &[String],
    xdg_runtime: Option<&Path>,
    user: Option<&str>,
) -> Result<ConnectOptions, CommandError> {
    let mut positionals = Vec::new();
    let mut socket = None;
    let mut project = None;
    let mut scope = None;
    let mut json = false;
    let mut apply = false;
    let mut revert = false;
    let mut manual = false;
    let mut expect = None;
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
                json = true;
                index += 1;
            }
            "--apply" => {
                apply = true;
                index += 1;
            }
            "--revert" => {
                revert = true;
                index += 1;
            }
            "--manual" => {
                manual = true;
                index += 1;
            }
            "--socket" => socket = Some(PathBuf::from(value("--socket")?)),
            "--project" => project = Some(PathBuf::from(value("--project")?)),
            "--expect" => expect = Some(value("--expect")?),
            "--scope" => {
                let raw = value("--scope")?;
                scope = Some(
                    Scope::parse(&raw)
                        .ok_or_else(|| usage("--scope must be `user` or `project`"))?,
                );
            }
            other if other.starts_with('-') => {
                return Err(usage(format!("unknown connect option {arg:?}")));
            }
            _ => {
                positionals.push(arg.clone());
                index += 1;
            }
        }
    }
    let socket = crate::client::resolve_socket_path(socket.as_deref(), xdg_runtime, user)?;
    let names = Client::ALL.map(Client::as_str).join(", ");
    let command = match positionals.as_slice() {
        [list] if list == "list" => {
            if apply || revert || manual || expect.is_some() || scope.is_some() {
                return Err(usage(
                    "connect list only takes --json, --project and --socket",
                ));
            }
            ConnectCommand::List
        }
        [name] => {
            let client = Client::parse(name).ok_or_else(|| {
                usage(format!(
                    "unknown client {name:?}; expected list or one of {names}"
                ))
            })?;
            if [apply, revert, manual].iter().filter(|flag| **flag).count() > 1 {
                return Err(usage("--apply, --revert and --manual are exclusive"));
            }
            if expect.is_some() && !apply && !revert {
                return Err(usage("--expect only goes with --apply or --revert"));
            }
            let mode = if apply {
                Mode::Apply { expect }
            } else if revert {
                Mode::Revert { expect }
            } else if manual {
                Mode::Manual
            } else {
                Mode::Preview
            };
            ConnectCommand::Client {
                client,
                scope,
                mode,
            }
        }
        _ => {
            return Err(usage(format!(
                "connect requires `list` or one client ({names})"
            )));
        }
    };
    Ok(ConnectOptions {
        command,
        socket,
        project,
        json,
    })
}

/// Everything a connect or doctor step needs about this user and process.
pub struct Context {
    pub env: HostEnv,
    pub exe: ResolvedExe,
    /// `--socket` value for the entry (only when not the default endpoint).
    pub socket_arg: Option<PathBuf>,
    pub config_dir: Option<PathBuf>,
    pub project: PathBuf,
    pub project_given: bool,
}

pub fn config_dir() -> Option<PathBuf> {
    nautaz_runtime::artifact_dirs::config_path(&|name| std::env::var_os(name))
        .and_then(|path| path.parent().map(Path::to_path_buf))
}

impl Context {
    pub fn new(socket: &Path, project: Option<&Path>) -> Result<Self, ConnectError> {
        let env = HostEnv::current()?;
        let exe = exec::resolve_current().ok_or_else(|| {
            ConnectError::new(
                "EXECUTABLE_NOT_FOUND",
                "cannot resolve the path of this nautaz executable",
                "Run nautaz from its installed location (package, AppImage or build folder).",
            )
        })?;
        // Spec 042: a host may start `nautaz mcp` with a scrubbed environment (Codex), so the
        // entry omits --socket only when that environment resolves the same endpoint.
        let scrubbed = crate::client::scrubbed_default_socket_path().ok();
        let default = crate::client::default_socket_path()
            .ok()
            .filter(|live| scrubbed.as_ref() == Some(live));
        let socket_arg = exec::socket_arg(socket, default.as_deref()).map(Path::to_path_buf);
        let (project, project_given) = match project {
            Some(dir) => {
                let canonical = std::fs::canonicalize(dir)
                    .ok()
                    .filter(|dir| dir.is_dir())
                    .ok_or_else(|| {
                        ConnectError::new(
                            "INVALID_ARGUMENT",
                            format!("project folder {} does not exist", dir.display()),
                            "Pass an existing folder with --project.",
                        )
                    })?;
                (canonical, true)
            }
            None => (
                std::env::current_dir()
                    .and_then(std::fs::canonicalize)
                    .unwrap_or_else(|_| PathBuf::from(".")),
                false,
            ),
        };
        Ok(Self {
            env,
            exe,
            socket_arg,
            config_dir: config_dir(),
            project,
            project_given,
        })
    }

    pub fn desired(&self, target: &Target) -> Value {
        exec::desired_entry(&self.exe, self.socket_arg.as_deref(), target.stdio_type)
    }

    pub fn ledger(&self) -> Ledger {
        self.config_dir
            .as_ref()
            .and_then(|dir| std::fs::read_to_string(dir.join(LEDGER_FILE)).ok())
            .map(|text| Ledger::parse(&text))
            .unwrap_or_default()
    }

    fn save_ledger(&self, ledger: &Ledger) -> Result<(), String> {
        let dir = self
            .config_dir
            .as_ref()
            .ok_or("no configuration folder (HOME, XDG_CONFIG_HOME or NAUTAZ_CONFIG_DIR)")?;
        let text = serde_json::to_string_pretty(&ledger.to_json()).map_err(|e| e.to_string())?;
        files::write_private(&dir.join(LEDGER_FILE), text.as_bytes()).map_err(|e| e.to_string())
    }

    /// The project used for project scope, and excluded from `PATH` lookups.
    fn exclude(&self) -> Option<&Path> {
        self.project_given.then_some(self.project.as_path())
    }
}

/// One client + scope, read and planned.
pub struct View {
    pub target: Target,
    pub detection: Detection,
    pub desired: Value,
    pub current: Current,
    pub ledger: Option<Value>,
    /// `None` for generic (manual only).
    pub plan: Option<ApplyPlan>,
}

impl View {
    pub fn state(&self) -> &'static str {
        match self.plan {
            None => "manual",
            Some(ApplyPlan::Create) => "absent",
            Some(ApplyPlan::Unchanged) => "configured",
            Some(ApplyPlan::Update) => "outdated",
            Some(ApplyPlan::Conflict) => "foreign",
        }
    }

    pub fn configured(&self) -> bool {
        self.plan == Some(ApplyPlan::Unchanged)
    }
}

/// Read the target of `client`/`scope` and plan the apply.
pub fn inspect(
    ctx: &Context,
    client: Client,
    scope: Scope,
    with_version: bool,
) -> Result<View, (ConnectError, Option<Value>)> {
    let detection = adapters::detect(client, &ctx.env, ctx.exclude(), with_version);
    let target = match adapters::target(client, scope, &ctx.project, &ctx.env) {
        Ok(target) => target,
        Err(error) => {
            let entry = exec::desired_entry(&ctx.exe, ctx.socket_arg.as_deref(), false);
            let manual = adapters::manual(client, scope, None, &entry);
            return Err((error, Some(manual)));
        }
    };
    let desired = ctx.desired(&target);
    let manual = || adapters::manual(client, scope, target.location.as_deref(), &desired);
    let current = adapters::read_current(&target, detection.cli.as_deref())
        .map_err(|error| (error, Some(manual())))?;
    let ledger = ctx
        .ledger()
        .find(client.as_str(), scope.as_str(), &target.key())
        .map(|record| record.entry.clone());
    let plan = (target.method != Method::Manual)
        .then(|| plan::plan_apply(current.entry.as_ref(), &desired, ledger.as_ref()));
    Ok(View {
        target,
        detection,
        desired,
        current,
        ledger,
        plan,
    })
}

fn view_json(view: &View) -> Value {
    let target = &view.target;
    json!({
        "client": target.client.as_str(),
        "scope": target.scope.as_str(),
        "method": target.method.as_str(),
        "target": target.location.as_ref().map(|path| path.display().to_string()),
        "detection": view.detection.to_json(),
        "state": view.state(),
        "plan": view.plan.map(ApplyPlan::as_str).unwrap_or("manual"),
        "ownedByNautaz": view.ledger.as_ref().zip(view.current.entry.as_ref())
            .is_some_and(|(written, current)| plan::same_entry(written, current)),
        "current": view.current.entry,
        "entry": view.desired,
        "fingerprint": view.current.fingerprint,
        "otherServers": view.current.others,
        "manual": adapters::manual(target.client, target.scope, target.location.as_deref(), &view.desired),
    })
}

/// Outcome printed by `run`.
struct Outcome {
    ok: bool,
    body: Value,
    exit: i32,
}

fn failure(error: &ConnectError, mut body: Value) -> Outcome {
    body["ok"] = json!(false);
    body["error"] = error.to_json();
    Outcome {
        ok: false,
        body,
        exit: if error.code == "INVALID_ARGUMENT" {
            2
        } else {
            1
        },
    }
}

fn success(mut body: Value) -> Outcome {
    body["ok"] = json!(true);
    Outcome {
        ok: true,
        body,
        exit: 0,
    }
}

pub fn run(options: &ConnectOptions) -> i32 {
    let outcome = outcome(
        &options.socket,
        options.project.as_deref(),
        &options.command,
    );
    print(options.json, &outcome)
}

/// The body `nautaz connect … --json` prints (`ok`, and `error` on failure), without
/// printing. The window's «Conectar mi agente» assistant runs exactly this (spec 042-A).
pub fn execute(socket: &Path, project: Option<&Path>, command: &ConnectCommand) -> Value {
    outcome(socket, project, command).body
}

fn outcome(socket: &Path, project: Option<&Path>, command: &ConnectCommand) -> Outcome {
    let ctx = match Context::new(socket, project) {
        Ok(ctx) => ctx,
        Err(error) => return failure(&error, json!({})),
    };
    match command {
        ConnectCommand::List => list(&ctx),
        ConnectCommand::Client {
            client,
            scope,
            mode,
        } => {
            let scope = scope.unwrap_or_else(|| client.default_scope(ctx.project_given));
            client_command(&ctx, *client, scope, mode)
        }
    }
}

fn executable_json(exe: &ResolvedExe) -> Value {
    json!({"path": exe.command.display().to_string(), "via": exe.via.as_str(), "env": exe.env})
}

fn list(ctx: &Context) -> Outcome {
    let clients: Vec<Value> = Client::ALL
        .into_iter()
        .map(|client| {
            let detection = adapters::detect(client, &ctx.env, ctx.exclude(), true);
            let scopes: Vec<Value> = client
                .scopes()
                .iter()
                .map(|scope| match inspect(ctx, client, *scope, false) {
                    Ok(view) => json!({
                        "scope": scope.as_str(),
                        "method": view.target.method.as_str(),
                        "target": view.target.location.as_ref().map(|p| p.display().to_string()),
                        "state": view.state(),
                        "plan": view.plan.map(ApplyPlan::as_str).unwrap_or("manual"),
                    }),
                    Err((error, _)) => json!({
                        "scope": scope.as_str(),
                        "error": error.to_json(),
                    }),
                })
                .collect();
            json!({
                "client": client.as_str(),
                "detection": detection.to_json(),
                "scopes": scopes,
            })
        })
        .collect();
    success(json!({
        "executable": executable_json(&ctx.exe),
        "clients": clients,
    }))
}

fn client_command(ctx: &Context, client: Client, scope: Scope, mode: &Mode) -> Outcome {
    let base = json!({"client": client.as_str(), "scope": scope.as_str()});
    let view = match inspect(ctx, client, scope, matches!(mode, Mode::Preview)) {
        Ok(view) => view,
        Err((error, manual)) => {
            let mut body = base;
            if let Some(manual) = manual {
                body["manual"] = manual;
            }
            return failure(&error, body);
        }
    };
    let mut body = view_json(&view);
    match mode {
        Mode::Preview => {
            body["executable"] = executable_json(&ctx.exe);
            success(body)
        }
        Mode::Manual => success(json!({
            "client": client.as_str(),
            "scope": scope.as_str(),
            "entry": view.desired,
            "manual": body["manual"].take(),
        })),
        Mode::Apply { expect } => match apply(ctx, &view, expect.as_deref()) {
            Ok((result, fingerprint, warning)) => {
                body["result"] = json!(result);
                body["fingerprint"] = json!(fingerprint);
                if let Some(warning) = warning {
                    body["warning"] = json!(warning);
                }
                success(body)
            }
            Err(error) => failure(&error, body),
        },
        Mode::Revert { expect } => match revert(ctx, &view, expect.as_deref()) {
            Ok((result, fingerprint, warning)) => {
                body["result"] = json!(result);
                body["fingerprint"] = json!(fingerprint);
                if let Some(warning) = warning {
                    body["warning"] = json!(warning);
                }
                success(body)
            }
            Err(error) => failure(&error, body),
        },
    }
}

fn check_expect(view: &View, expect: Option<&str>) -> Result<(), ConnectError> {
    match expect {
        Some(expected) if expected != view.current.fingerprint => Err(ConnectError::new(
            "CONFIG_CHANGED",
            format!(
                "{} changed since the preview (fingerprint {} now)",
                view.target.key(),
                view.current.fingerprint
            ),
            "Run the preview again, review the new plan and apply with its fingerprint.",
        )),
        _ => Ok(()),
    }
}

fn manual_only(view: &View) -> ConnectError {
    ConnectError::new(
        "INVALID_ARGUMENT",
        format!(
            "{} has nothing Nautaz can write",
            view.target.client.as_str()
        ),
        "Copy the manual configuration (--manual) into your MCP client.",
    )
}

fn edit_error(path: &Path, error: json_edit::EditError) -> ConnectError {
    let why = match error {
        json_edit::EditError::Invalid(why) => why,
        json_edit::EditError::Mismatch => "the edit could not be verified".into(),
    };
    ConnectError::new(
        "CONFIG_INVALID",
        format!("{}: {why}", path.display()),
        "Nothing was changed. Fix the file by hand, or copy the manual configuration (--manual).",
    )
}

/// After a CLI step: the entry as the client now reports it.
fn reread(view: &View) -> Result<Current, ConnectError> {
    adapters::read_current(&view.target, view.detection.cli.as_deref())
}

type Done = (&'static str, String, Option<String>);

fn apply(ctx: &Context, view: &View, expect: Option<&str>) -> Result<Done, ConnectError> {
    check_expect(view, expect)?;
    let plan = view.plan.ok_or_else(|| manual_only(view))?;
    match plan {
        ApplyPlan::Unchanged => {
            return Ok((plan.as_str(), view.current.fingerprint.clone(), None));
        }
        ApplyPlan::Conflict => {
            return Err(ConnectError::new(
                "CONFLICT",
                format!(
                    "{} already has an entry named nautaz that Nautaz did not write",
                    view.target.key()
                ),
                "Nothing was changed. Remove or rename that entry yourself and run the command again, or copy the manual configuration (--manual).",
            ));
        }
        ApplyPlan::Create | ApplyPlan::Update => {}
    }
    let target = &view.target;
    let (written, fingerprint) = match target.method {
        Method::Manual => return Err(manual_only(view)),
        Method::File => {
            let path = target.location.as_deref().expect("file target");
            let text = view.current.text.as_deref().unwrap_or_default();
            let next = json_edit::set_member(text, adapters::ENTRY_NAME, &view.desired)
                .map_err(|error| edit_error(path, error))?;
            files::write_replacing(
                path,
                next.as_bytes(),
                &view.current.fingerprint,
                target.new_mode,
            )?;
            (
                view.desired.clone(),
                files::fingerprint(Some(next.as_bytes())),
            )
        }
        Method::Cli => {
            let cli = adapters::require_cli(target.client, &view.detection)?;
            let (add, remove) = match target.client {
                Client::ClaudeCode => (
                    adapters::claude_add_args(&view.desired),
                    adapters::claude_remove_args(),
                ),
                _ => (
                    adapters::codex_add_args(&view.desired),
                    adapters::codex_remove_args(),
                ),
            };
            if plan == ApplyPlan::Update {
                adapters::run_step(cli, &remove)?;
            }
            adapters::run_step(cli, &add)?;
            let after = reread(view)?;
            match after.entry {
                Some(entry) if plan::same_entry(&entry, &view.desired) => {
                    (entry, after.fingerprint)
                }
                _ => {
                    return Err(ConnectError::new(
                        "CLIENT_COMMAND_FAILED",
                        format!(
                            "{} reported success but its nautaz entry is not the expected one",
                            target.client.as_str()
                        ),
                        "Check the client's configuration, or copy the manual configuration (--manual).",
                    ));
                }
            }
        }
    };
    let mut ledger = ctx.ledger();
    ledger.record(Record {
        client: target.client.as_str().into(),
        scope: target.scope.as_str().into(),
        target: target.key(),
        entry: written,
        written_at: now_ms(),
    });
    let warning = ctx
        .save_ledger(&ledger)
        .err()
        .map(|error| format!("applied, but the record for --revert was not saved: {error}"));
    Ok((plan.as_str(), fingerprint, warning))
}

fn revert(ctx: &Context, view: &View, expect: Option<&str>) -> Result<Done, ConnectError> {
    check_expect(view, expect)?;
    if view.plan.is_none() {
        return Err(manual_only(view));
    }
    let target = &view.target;
    let decision = plan::plan_revert(view.current.entry.as_ref(), view.ledger.as_ref());
    let fingerprint = match decision {
        RevertPlan::RevertConflict => {
            return Err(ConnectError::new(
                "REVERT_CONFLICT",
                format!(
                    "the nautaz entry in {} is not the one Nautaz wrote",
                    target.key()
                ),
                "Nothing was changed. Edit or remove that entry yourself if you no longer want it.",
            ));
        }
        RevertPlan::NothingToRevert => view.current.fingerprint.clone(),
        RevertPlan::Remove => match target.method {
            Method::Manual => return Err(manual_only(view)),
            Method::File => {
                let path = target.location.as_deref().expect("file target");
                let text = view.current.text.as_deref().unwrap_or_default();
                let next = json_edit::remove_member(text, adapters::ENTRY_NAME)
                    .map_err(|error| edit_error(path, error))?;
                files::write_replacing(
                    path,
                    next.as_bytes(),
                    &view.current.fingerprint,
                    target.new_mode,
                )?;
                files::fingerprint(Some(next.as_bytes()))
            }
            Method::Cli => {
                let cli = adapters::require_cli(target.client, &view.detection)?;
                let remove = match target.client {
                    Client::ClaudeCode => adapters::claude_remove_args(),
                    _ => adapters::codex_remove_args(),
                };
                adapters::run_step(cli, &remove)?;
                let after = reread(view)?;
                if after.entry.is_some() {
                    return Err(ConnectError::new(
                        "CLIENT_COMMAND_FAILED",
                        format!("{} still lists the nautaz entry", target.client.as_str()),
                        "Remove it with the client's own command.",
                    ));
                }
                after.fingerprint
            }
        },
    };
    let mut ledger = ctx.ledger();
    let had = ledger
        .find(target.client.as_str(), target.scope.as_str(), &target.key())
        .is_some();
    ledger.forget(target.client.as_str(), target.scope.as_str(), &target.key());
    let warning = if had {
        ctx.save_ledger(&ledger)
            .err()
            .map(|error| format!("reverted, but the record was not updated: {error}"))
    } else {
        None
    };
    Ok((decision.as_str(), fingerprint, warning))
}

fn print(json_output: bool, outcome: &Outcome) -> i32 {
    if json_output {
        println!("{}", outcome.body);
    } else if outcome.ok {
        println!("{}", human(&outcome.body));
    } else {
        eprintln!("{}", human(&outcome.body));
    }
    outcome.exit
}

fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "-".into(),
        other => other.to_string(),
    }
}

/// Short checklist-style text for people (scripts use `--json`).
fn human(body: &Value) -> String {
    let mut lines = Vec::new();
    if let Some(clients) = body.get("clients").and_then(Value::as_array) {
        lines.push(format!("Executable: {}", text(&body["executable"]["path"])));
        for client in clients {
            let detection = &client["detection"];
            let found = if detection["detected"] == json!(true) {
                format!("detected ({})", text(&detection["how"]))
            } else {
                "not detected".into()
            };
            let version = detection["version"]
                .as_str()
                .map(|v| format!(", {v}"))
                .unwrap_or_default();
            lines.push(format!("{}: {found}{version}", text(&client["client"])));
            for scope in client["scopes"].as_array().into_iter().flatten() {
                match scope.get("error") {
                    Some(error) => lines.push(format!(
                        "  {:<8} {}",
                        text(&scope["scope"]),
                        text(&error["code"])
                    )),
                    None => lines.push(format!(
                        "  {:<8} {:<7} {:<11} {}",
                        text(&scope["scope"]),
                        text(&scope["method"]),
                        text(&scope["state"]),
                        text(&scope["target"])
                    )),
                }
            }
        }
        return lines.join("\n");
    }
    if let Some(error) = body.get("error") {
        lines.push(format!(
            "{}: {}",
            text(&error["code"]),
            text(&error["message"])
        ));
        lines.push(format!("What to do: {}", text(&error["action"])));
    } else {
        for (label, key) in [
            ("Client", "client"),
            ("Scope", "scope"),
            ("Method", "method"),
            ("Target", "target"),
            ("State", "state"),
            ("Plan", "plan"),
            ("Result", "result"),
            ("Fingerprint", "fingerprint"),
            ("Warning", "warning"),
        ] {
            if let Some(value) = body.get(key) {
                lines.push(format!("{label:<12} {}", text(value)));
            }
        }
        if let Some(entry) = body.get("entry") {
            lines.push(format!("{:<12} {entry}", "Entry"));
        }
    }
    if let Some(manual) = body.get("manual") {
        lines.push(format!("Manual: {}", text(&manual["text"])));
        if let Some(command) = manual.get("command") {
            lines.push(format!("  {}", text(command)));
        }
        if let Some(block) = manual.get("json") {
            let pretty = serde_json::to_string_pretty(block).unwrap_or_default();
            lines.extend(pretty.lines().map(|line| format!("  {line}")));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn parse_ok(values: &[&str]) -> ConnectOptions {
        parse(&args(values), Some(Path::new("/run/user/1")), Some("u")).unwrap()
    }

    #[test]
    fn s042_c01_connect_arguments() {
        let options = parse_ok(&["list", "--json"]);
        assert_eq!(options.command, ConnectCommand::List);
        assert!(options.json);
        let options = parse_ok(&[
            "cursor",
            "--scope",
            "project",
            "--project=/w/a b",
            "--apply",
            "--expect",
            "abc",
        ]);
        assert_eq!(
            options.command,
            ConnectCommand::Client {
                client: Client::Cursor,
                scope: Some(Scope::Project),
                mode: Mode::Apply {
                    expect: Some("abc".into())
                }
            }
        );
        assert_eq!(options.project, Some(PathBuf::from("/w/a b")));
        assert_eq!(
            parse_ok(&["codex", "--revert"]).command,
            ConnectCommand::Client {
                client: Client::Codex,
                scope: None,
                mode: Mode::Revert { expect: None }
            }
        );
        // `--socket` is a named pipe on Windows and a socket path elsewhere.
        let socket = if cfg!(windows) {
            r"\\.\pipe\nautaz-n"
        } else {
            "/tmp/n.sock"
        };
        assert_eq!(
            parse_ok(&["generic", "--manual", "--socket", socket]).socket,
            PathBuf::from(socket)
        );
        for bad in [
            &["vim"][..],
            &[],
            &["cursor", "--apply", "--revert"],
            &["cursor", "--expect", "x"],
            &["cursor", "--scope", "global"],
            &["cursor", "--bogus"],
            &["list", "--apply"],
            &["cursor", "codex"],
        ] {
            let error = parse(&args(bad), Some(Path::new("/run/user/1")), Some("u")).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{bad:?}");
        }
    }
}
