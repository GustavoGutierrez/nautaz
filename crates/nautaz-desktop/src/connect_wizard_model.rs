//! Spec 042-A: pure model of the «Conectar mi agente» / «Connect my agent» assistant.
//!
//! Steps **Elegir agente → Configurar → Verificar** and their transitions, which actions
//! are enabled in each state, the scopes of each host, how the JSON bodies of `nautaz
//! connect`/`nautaz doctor` (through [`crate::connect_port`]) become UI states and
//! translated messages, the diff of the `nautaz` entry, and the three levels
//! «configurado» / «servidor comprobado» / «agente conectado». The window only lays it
//! out (`connect_wizard_ui.rs`).
//!
//! Privacy rule: other MCP servers' entries never enter this model (only their count), and
//! a `nautaz` entry that Nautaz did not write is dropped when the preview is parsed, so no
//! view, copy or test hook can show it.

use crate::connect_port::{ConnectMode, ConnectRequest};
use crate::i18n::{ConnectKey as K, Locale, tr_connect, tr_connect_n};
use serde_json::{Value, json};
use std::path::PathBuf;

/// The clients of spec 042-A P0, in card order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Host {
    ClaudeCode,
    Codex,
    Cursor,
    Generic,
}

impl Host {
    pub const ALL: [Host; 4] = [Host::ClaudeCode, Host::Codex, Host::Cursor, Host::Generic];

    /// The `nautaz connect` client id.
    pub fn id(self) -> &'static str {
        match self {
            Host::ClaudeCode => "claude-code",
            Host::Codex => "codex",
            Host::Cursor => "cursor",
            Host::Generic => "generic",
        }
    }

    pub fn parse(id: &str) -> Option<Host> {
        Host::ALL.into_iter().find(|host| host.id() == id)
    }

    /// Product names are not translated; the generic card is.
    pub fn name(self, locale: Locale) -> &'static str {
        match self {
            Host::ClaudeCode => "Claude Code",
            Host::Codex => "Codex",
            Host::Cursor => "Cursor",
            Host::Generic => tr_connect(locale, K::GenericName),
        }
    }

    /// Scopes the assistant offers (Codex project scope stays a manual alternative).
    pub fn scopes(self) -> &'static [Scope] {
        match self {
            Host::ClaudeCode | Host::Cursor => &[Scope::User, Scope::Project],
            Host::Codex | Host::Generic => &[Scope::User],
        }
    }

    /// Spec 042: the mark drawn before its name (the generic card is any MCP host).
    pub fn agent_kind(self) -> crate::agent_identity::AgentKind {
        use crate::agent_identity::AgentKind;
        match self {
            Host::ClaudeCode => AgentKind::Claude,
            Host::Codex => AgentKind::Codex,
            Host::Cursor => AgentKind::Cursor,
            Host::Generic => AgentKind::Mcp,
        }
    }

    /// The official CLI Nautaz drives, if any.
    pub fn cli(self) -> Option<&'static str> {
        match self {
            Host::ClaudeCode => Some("claude"),
            Host::Codex => Some("codex"),
            Host::Cursor | Host::Generic => None,
        }
    }

    /// First scope offered: Claude Code without its CLI can only be written per project.
    pub fn default_scope(self, detected: Option<&Detected>) -> Scope {
        match (self, detected) {
            (Host::ClaudeCode, Some(Detected::Cli { .. })) => Scope::User,
            (Host::ClaudeCode, Some(Detected::NotDetected)) => Scope::Project,
            _ => Scope::User,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Scope {
    #[default]
    User,
    Project,
}

impl Scope {
    pub fn id(self) -> &'static str {
        match self {
            Scope::User => "user",
            Scope::Project => "project",
        }
    }

    pub fn parse(id: &str) -> Option<Scope> {
        match id {
            "user" => Some(Scope::User),
            "project" => Some(Scope::Project),
            _ => None,
        }
    }

    pub fn label(self) -> K {
        match self {
            Scope::User => K::ScopeUser,
            Scope::Project => K::ScopeProject,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Step {
    #[default]
    Choose,
    Configure,
    Verify,
}

impl Step {
    pub const ALL: [Step; 3] = [Step::Choose, Step::Configure, Step::Verify];

    pub fn id(self) -> &'static str {
        match self {
            Step::Choose => "choose",
            Step::Configure => "configure",
            Step::Verify => "verify",
        }
    }

    /// 1-based, for «Paso 2 de 3».
    pub fn number(self) -> usize {
        Step::ALL.iter().position(|s| *s == self).unwrap_or(0) + 1
    }

    pub fn title(self) -> K {
        match self {
            Step::Choose => K::StepChoose,
            Step::Configure => K::StepConfigure,
            Step::Verify => K::StepVerify,
        }
    }
}

/// What `connect list` found for a client on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Detected {
    /// The official CLI is on `PATH` (with its `--version` line when it answered).
    Cli { version: Option<String> },
    /// Its configuration folder exists (Cursor).
    ConfigDir,
    /// The generic option: nothing to detect.
    Manual,
    /// Inconclusive: neither CLI nor folder. Manual configuration and a folder chooser.
    NotDetected,
}

impl Detected {
    pub fn id(&self) -> &'static str {
        match self {
            Detected::Cli { .. } => "cli",
            Detected::ConfigDir => "config",
            Detected::Manual => "manual",
            Detected::NotDetected => "none",
        }
    }

    pub fn label(&self, locale: Locale) -> String {
        match self {
            Detected::Cli { version: Some(v) } => tr_connect_n(locale, K::DetectCliVersion, v),
            Detected::Cli { version: None } => tr_connect(locale, K::DetectCli).to_owned(),
            Detected::ConfigDir => tr_connect(locale, K::DetectConfig).to_owned(),
            Detected::Manual => tr_connect(locale, K::DetectManual).to_owned(),
            Detected::NotDetected => tr_connect(locale, K::DetectNone).to_owned(),
        }
    }
}

/// One client of `connect list`: detection and the scopes where the `nautaz` entry is
/// already Nautaz's current one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientFacts {
    pub host: Host,
    pub detected: Detected,
    pub configured: Vec<Scope>,
}

/// `connect list` body → clients (`None` when the call failed).
pub fn parse_list(body: &Value) -> Option<Vec<ClientFacts>> {
    if body["ok"] != json!(true) {
        return None;
    }
    let clients = body["clients"].as_array()?;
    Some(
        clients
            .iter()
            .filter_map(|client| {
                let host = Host::parse(client["client"].as_str()?)?;
                let detection = &client["detection"];
                let detected = match (detection["detected"].as_bool(), detection["how"].as_str()) {
                    (Some(true), Some("cli-on-path")) => Detected::Cli {
                        version: detection["version"].as_str().map(str::to_owned),
                    },
                    (Some(true), Some("config-dir")) => Detected::ConfigDir,
                    (Some(true), Some("manual")) => Detected::Manual,
                    _ if host == Host::Generic => Detected::Manual,
                    _ => Detected::NotDetected,
                };
                let configured = client["scopes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|scope| scope["state"] == "configured")
                    .filter_map(|scope| Scope::parse(scope["scope"].as_str()?))
                    .collect();
                Some(ClientFacts {
                    host,
                    detected,
                    configured,
                })
            })
            .collect(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    Create,
    Update,
    Unchanged,
    Conflict,
    /// Generic: nothing Nautaz can write.
    Manual,
}

impl Plan {
    fn parse(id: &str) -> Option<Plan> {
        Some(match id {
            "create" => Plan::Create,
            "update" => Plan::Update,
            "unchanged" => Plan::Unchanged,
            "conflict" => Plan::Conflict,
            "manual" => Plan::Manual,
            _ => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Plan::Create => "create",
            Plan::Update => "update",
            Plan::Unchanged => "unchanged",
            Plan::Conflict => "conflict",
            Plan::Manual => "manual",
        }
    }

    /// The status line above the proposed change.
    pub fn state_key(self) -> K {
        match self {
            Plan::Create => K::StateAbsent,
            Plan::Update => K::StateOutdated,
            Plan::Unchanged => K::StateConfigured,
            Plan::Conflict => K::StateForeign,
            Plan::Manual => K::StateManual,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    File,
    Cli,
    Manual,
}

impl Method {
    fn parse(id: &str) -> Option<Method> {
        Some(match id {
            "file" => Method::File,
            "cli" => Method::Cli,
            "manual" => Method::Manual,
            _ => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Method::File => "file",
            Method::Cli => "cli",
            Method::Manual => "manual",
        }
    }
}

/// The manual alternative: a command line, a JSON block, a TOML block (Codex).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Manual {
    pub command: Option<String>,
    pub json: Option<Value>,
    pub toml: Option<String>,
}

impl Manual {
    fn parse(value: &Value) -> Option<Manual> {
        let manual = Manual {
            command: value["command"].as_str().map(str::to_owned),
            json: value.get("json").filter(|j| j.is_object()).cloned(),
            toml: value["toml"].as_str().map(str::to_owned),
        };
        (manual != Manual::default()).then_some(manual)
    }

    /// What «Copiar alternativa manual» puts on the clipboard.
    pub fn clipboard(&self) -> String {
        let mut parts = Vec::new();
        if let Some(command) = &self.command {
            parts.push(command.clone());
        }
        if let Some(toml) = &self.toml {
            parts.push(toml.trim_end().to_owned());
        }
        if let Some(json) = &self.json {
            parts.push(serde_json::to_string_pretty(json).unwrap_or_default());
        }
        parts.join("\n\n")
    }
}

/// A failed connect/doctor step: its stable code (messages are translated here, the
/// English `message`/`action` of the CLI are never shown).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub code: String,
}

fn failure_of(body: &Value) -> Option<Failure> {
    (body["ok"] != json!(true)).then(|| Failure {
        code: body["error"]["code"]
            .as_str()
            .unwrap_or("UNKNOWN")
            .to_owned(),
    })
}

/// A parsed preview of one client + scope.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Preview {
    pub plan: Option<Plan>,
    pub method: Option<Method>,
    pub target: Option<String>,
    pub fingerprint: Option<String>,
    /// The entry Nautaz proposes.
    pub entry: Option<Value>,
    /// The current `nautaz` entry, only when it is Nautaz's own (never a foreign one).
    pub own_current: Option<Value>,
    pub owned: bool,
    pub other_servers: Option<u64>,
    pub manual: Option<Manual>,
    pub error: Option<Failure>,
}

/// `connect <client>` (preview) body → [`Preview`]. A failed preview still carries the
/// manual alternative when the CLI offered one.
pub fn parse_preview(body: &Value) -> Preview {
    let owned = body["ownedByNautaz"] == json!(true);
    let plan = body["plan"].as_str().and_then(Plan::parse);
    Preview {
        plan: if body["ok"] == json!(true) {
            plan
        } else {
            None
        },
        method: body["method"].as_str().and_then(Method::parse),
        target: body["target"].as_str().map(str::to_owned),
        fingerprint: body["fingerprint"].as_str().map(str::to_owned),
        entry: body.get("entry").filter(|e| e.is_object()).cloned(),
        own_current: if owned {
            body.get("current").filter(|e| e.is_object()).cloned()
        } else {
            None
        },
        owned,
        other_servers: body["otherServers"].as_u64(),
        manual: Manual::parse(&body["manual"]),
        error: failure_of(body),
    }
}

/// `--apply`/`--revert` body → the `result` (`create`, `remove`, …) or the failure.
pub fn parse_result(body: &Value) -> Result<String, Failure> {
    match failure_of(body) {
        Some(failure) => Err(failure),
        None => Ok(body["result"].as_str().unwrap_or("unchanged").to_owned()),
    }
}

/// Message for a finished apply/revert.
pub fn result_key(result: &str) -> K {
    match result {
        "create" => K::ResultCreate,
        "update" => K::ResultUpdate,
        "unchanged" => K::ResultUnchanged,
        "remove" => K::ResultRemove,
        _ => K::ResultNothing,
    }
}

/// Translated «what happened» and «what to do» for a failure code.
pub fn failure_text(locale: Locale, host: Option<Host>, failure: &Failure) -> (String, String) {
    let pair = |m: K, a: K| {
        (
            tr_connect(locale, m).to_owned(),
            tr_connect(locale, a).to_owned(),
        )
    };
    match failure.code.as_str() {
        "CONFLICT" => pair(K::ErrConflict, K::ErrConflictAction),
        "CONFIG_INVALID" => pair(K::ErrInvalid, K::ErrInvalidAction),
        "CONFIG_CHANGED" => pair(K::ErrChanged, K::ErrChangedAction),
        "REVERT_CONFLICT" => pair(K::ErrRevertConflict, K::ErrRevertConflictAction),
        "CLIENT_NOT_FOUND" => (
            tr_connect_n(
                locale,
                K::ErrCliMissing,
                host.and_then(Host::cli).unwrap_or("?"),
            ),
            tr_connect(locale, K::ErrCliMissingAction).to_owned(),
        ),
        "CLIENT_COMMAND_FAILED" => pair(K::ErrCliFailed, K::ErrCliFailedAction),
        "SCOPE_UNSUPPORTED" => pair(K::ErrScope, K::ErrScopeAction),
        "INVALID_ARGUMENT" => pair(K::ErrProject, K::ErrProjectAction),
        "WRITE_FAILED" => pair(K::ErrWrite, K::ErrWriteAction),
        "EXECUTABLE_NOT_FOUND" => pair(K::ErrExecutable, K::ErrExecutableAction),
        "ENDPOINT_UNREACHABLE" | "ENDPOINT_FAILED" => pair(K::ErrEndpoint, K::ErrEndpointAction),
        "MCP_START_FAILED" | "MCP_HANDSHAKE_FAILED" => pair(K::ErrMcp, K::ErrMcpAction),
        "MCP_TOOLS_MISSING" => pair(K::ErrMcpTools, K::ErrMcpToolsAction),
        "ISOLATED_CHECK_FAILED" => pair(K::ErrIsolated, K::ErrIsolatedAction),
        "PORT_UNAVAILABLE" => pair(K::ErrUnavailable, K::ErrUnavailableAction),
        other => (
            tr_connect_n(locale, K::ErrOther, other),
            tr_connect(locale, K::ErrOtherAction).to_owned(),
        ),
    }
}

/// One line of the proposed change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Same,
    Added,
    Removed,
}

impl DiffKind {
    pub fn sign(self) -> &'static str {
        match self {
            DiffKind::Same => " ",
            DiffKind::Added => "+",
            DiffKind::Removed => "-",
        }
    }
}

/// `"nautaz": { … }` as pretty JSON lines (the member as it appears in `mcpServers`).
pub fn entry_lines(entry: &Value) -> Vec<String> {
    let pretty = serde_json::to_string_pretty(&json!({ "nautaz": entry })).unwrap_or_default();
    let lines: Vec<&str> = pretty.lines().collect();
    if lines.len() < 2 {
        return Vec::new();
    }
    lines[1..lines.len() - 1]
        .iter()
        .map(|line| line.strip_prefix("  ").unwrap_or(line).to_owned())
        .collect()
}

/// Line diff (longest common subsequence; entries are a few lines).
pub fn diff_lines(old: &[String], new: &[String]) -> Vec<(DiffKind, String)> {
    let (n, m) = (old.len(), new.len());
    let mut lcs = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if old[i] == new[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n && j < m {
        if old[i] == new[j] {
            out.push((DiffKind::Same, old[i].clone()));
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            out.push((DiffKind::Removed, old[i].clone()));
            i += 1;
        } else {
            out.push((DiffKind::Added, new[j].clone()));
            j += 1;
        }
    }
    out.extend(old[i..].iter().map(|l| (DiffKind::Removed, l.clone())));
    out.extend(new[j..].iter().map(|l| (DiffKind::Added, l.clone())));
    out
}

impl Preview {
    /// The proposed change of the `nautaz` entry. A conflict shows only what Nautaz would
    /// write (nothing is written; the foreign entry is not shown).
    pub fn diff(&self) -> Vec<(DiffKind, String)> {
        let Some(entry) = &self.entry else {
            return Vec::new();
        };
        let new = entry_lines(entry);
        match self.plan {
            Some(Plan::Create) => new.into_iter().map(|l| (DiffKind::Added, l)).collect(),
            Some(Plan::Update) => match &self.own_current {
                Some(current) => diff_lines(&entry_lines(current), &new),
                None => new.into_iter().map(|l| (DiffKind::Added, l)).collect(),
            },
            _ => new.into_iter().map(|l| (DiffKind::Same, l)).collect(),
        }
    }
}

/// Whether an action button is shown, pressable, or why not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Hidden,
    Enabled,
    Disabled(K),
}

impl Availability {
    pub fn enabled(self) -> bool {
        self == Availability::Enabled
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actions {
    pub apply: Availability,
    pub revert: Availability,
    pub copy: Availability,
    pub back: bool,
    pub next: bool,
}

/// Work of the assistant running on a worker thread (one at a time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    Preview,
    Apply,
    Revert,
    Doctor,
}

impl Busy {
    pub fn id(self) -> &'static str {
        match self {
            Busy::Preview => "preview",
            Busy::Apply => "apply",
            Busy::Revert => "revert",
            Busy::Doctor => "doctor",
        }
    }
}

/// The last outcome shown under the actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    Done(K),
    Failed(Failure),
}

/// One doctor stage in the Verify checklist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageState {
    Waiting,
    Running,
    /// With a short technical detail (path, tool count, marker time).
    Pass(Option<String>),
    Fail(Failure),
    Skip(K),
}

impl StageState {
    pub fn id(&self) -> &'static str {
        match self {
            StageState::Waiting => "waiting",
            StageState::Running => "running",
            StageState::Pass(_) => "pass",
            StageState::Fail(_) => "fail",
            StageState::Skip(_) => "skip",
        }
    }

    pub fn label(&self) -> K {
        match self {
            StageState::Waiting => K::StageWaiting,
            StageState::Running => K::StageRunning,
            StageState::Pass(_) => K::StagePass,
            StageState::Fail(_) => K::StageFail,
            StageState::Skip(_) => K::StageSkip,
        }
    }
}

/// Doctor stages in report order, with their titles.
pub const STAGES: [(&str, K); 4] = [
    ("executable", K::StageExecutable),
    ("endpoint", K::StageEndpoint),
    ("mcp", K::StageMcp),
    ("isolated", K::StageIsolated),
];

/// A doctor stage result (`{"status": "pass"|"fail"|"skip", …}`) → [`StageState`].
pub fn stage_state(locale: Locale, stage: &str, value: &Value) -> StageState {
    match value["status"].as_str() {
        Some("pass") => StageState::Pass(match stage {
            "executable" => value["path"].as_str().map(str::to_owned),
            "endpoint" => value["socket"].as_str().map(|socket| {
                if value["warning"]["code"] == "ENDPOINT_ENV_DEPENDENT" {
                    format!("{socket} · {}", tr_connect(locale, K::DetailEndpointEnv))
                } else {
                    socket.to_owned()
                }
            }),
            "mcp" => value["tools"]
                .as_array()
                .map(|tools| tr_connect_n(locale, K::DetailTools, tools.len())),
            "isolated" => value["markerMs"].as_u64().map(|ms| {
                if value["closed"] == json!(true) {
                    tr_connect_n(locale, K::DetailMarkerClosed, ms)
                } else {
                    tr_connect_n(locale, K::DetailMarker, ms)
                }
            }),
            _ => None,
        }),
        Some("fail") => StageState::Fail(Failure {
            code: value["code"].as_str().unwrap_or("UNKNOWN").to_owned(),
        }),
        _ => {
            let reason = value["reason"].as_str().unwrap_or_default();
            StageState::Skip(if reason.contains("no browser engine") {
                K::SkipNoBrowser
            } else if reason.contains("not reachable") {
                K::SkipEndpoint
            } else {
                K::SkipEarlier
            })
        }
    }
}

/// One of the three levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Yes,
    No,
    /// Server: doctor not run yet in this session.
    NotChecked,
    /// Agent: configured, no call from the host since.
    Waiting,
    /// Generic: Nautaz cannot read the client's configuration nor its name.
    NotApplicable,
}

impl Level {
    pub fn id(self) -> &'static str {
        match self {
            Level::Yes => "yes",
            Level::No => "no",
            Level::NotChecked => "not-checked",
            Level::Waiting => "waiting",
            Level::NotApplicable => "n/a",
        }
    }

    pub fn label(self) -> K {
        match self {
            Level::Yes => K::LevelYes,
            Level::No => K::LevelNo,
            Level::NotChecked => K::LevelNotChecked,
            Level::Waiting => K::LevelWaiting,
            Level::NotApplicable => K::LevelNa,
        }
    }
}

/// «configurado» / «servidor comprobado» / «agente conectado».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Levels {
    pub configured: Level,
    pub server: Level,
    pub agent: Level,
}

impl Levels {
    pub fn to_json(self) -> Value {
        json!({
            "configured": self.configured.id(),
            "server": self.server.id(),
            "agent": self.agent.id(),
        })
    }
}

/// A host observed calling `nautaz mcp`, per adapter, and Nautaz's last write for it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Observed {
    pub host_name: Option<String>,
    pub version: Option<String>,
    pub last_seen_at: Option<u64>,
    pub written_at: Option<u64>,
}

/// `observed` body → per host.
pub fn parse_observed(body: &Value) -> Vec<(Host, Observed)> {
    body["clients"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|client| {
            Some((
                Host::parse(client["client"].as_str()?)?,
                Observed {
                    host_name: client["host"].as_str().map(str::to_owned),
                    version: client["version"].as_str().map(str::to_owned),
                    last_seen_at: client["lastSeenAt"].as_u64(),
                    written_at: client["writtenAt"].as_u64(),
                },
            ))
        })
        .collect()
}

/// The three levels. «agente conectado» needs a call observed from the host after the
/// entry was configured (after this assistant's own write, and after Nautaz's last write
/// recorded in the ledger); it never comes from the doctor's own MCP session.
pub fn levels(
    host: Host,
    configured: bool,
    mcp_passed: Option<bool>,
    observed: Option<&Observed>,
    applied_at: Option<u64>,
) -> Levels {
    if host == Host::Generic {
        return Levels {
            configured: Level::NotApplicable,
            server: match mcp_passed {
                None => Level::NotChecked,
                Some(true) => Level::Yes,
                Some(false) => Level::No,
            },
            agent: Level::NotApplicable,
        };
    }
    let since = observed
        .and_then(|o| o.written_at)
        .unwrap_or(0)
        .max(applied_at.unwrap_or(0));
    let seen = observed
        .and_then(|o| o.last_seen_at)
        .is_some_and(|at| at > since);
    Levels {
        configured: if configured { Level::Yes } else { Level::No },
        // The doctor checks Nautaz itself, whatever the client: its result stands.
        server: match mcp_passed {
            None => Level::NotChecked,
            Some(true) => Level::Yes,
            Some(false) => Level::No,
        },
        agent: match (configured, seen) {
            (false, _) => Level::NotApplicable,
            (true, true) => Level::Yes,
            (true, false) => Level::Waiting,
        },
    }
}

/// One row of the «Agentes» summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryRow {
    pub host: Host,
    pub detected: Detected,
    pub levels: Levels,
    pub seen: Option<String>,
}

pub fn summary(
    clients: &[ClientFacts],
    mcp_passed: Option<bool>,
    observed: &[(Host, Observed)],
) -> Vec<SummaryRow> {
    clients
        .iter()
        .map(|client| {
            let seen = observed
                .iter()
                .find(|(host, _)| *host == client.host)
                .map(|(_, o)| o);
            SummaryRow {
                host: client.host,
                detected: client.detected.clone(),
                levels: levels(
                    client.host,
                    !client.configured.is_empty(),
                    mcp_passed,
                    seen,
                    None,
                ),
                seen: seen.and_then(seen_label),
            }
        })
        .collect()
}

fn seen_label(observed: &Observed) -> Option<String> {
    let name = observed.host_name.as_deref()?;
    Some(match &observed.version {
        Some(version) => format!("{name} {version}"),
        None => name.to_owned(),
    })
}

/// The assistant's state (memory only).
#[derive(Debug, Clone, Default)]
pub struct Wizard {
    pub open: bool,
    pub step: Step,
    pub host: Option<Host>,
    pub scope: Scope,
    /// Project folder as typed or chosen (paths with spaces are kept as they are).
    pub project: String,
    pub clients: Option<Vec<ClientFacts>>,
    pub listing: bool,
    pub preview: Option<Preview>,
    /// The preview no longer matches host/scope/project (fetch again).
    pub stale: bool,
    pub busy: Option<Busy>,
    pub notice: Option<Notice>,
    /// Code of the last failure (test hook).
    pub last_error: Option<String>,
    /// When this assistant last wrote an entry (ms since the epoch).
    pub applied_at: Option<u64>,
    pub copied: bool,
    /// Doctor checklist of the Verify step (`None` before the first run).
    pub stages: Option<Vec<StageState>>,
    /// Whether the doctor's MCP stage passed in this window session.
    pub mcp_passed: Option<bool>,
    pub observed: Vec<(Host, Observed)>,
    /// Bumped when host/scope/project change: older worker answers are dropped.
    pub generation: u64,
}

impl Wizard {
    /// Opens on the first step (detection and session facts are kept).
    pub fn open(&mut self) {
        self.open = true;
        self.step = Step::Choose;
        self.notice = None;
        self.copied = false;
    }

    /// Esc, ✕ or «Listo»: nothing pending is written (writes only happen on «Aplicar»).
    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn detected(&self, host: Host) -> Option<&Detected> {
        self.clients
            .as_ref()?
            .iter()
            .find(|c| c.host == host)
            .map(|c| &c.detected)
    }

    /// Host, scope and project can change unless a write or the doctor is running (a
    /// preview in flight is simply superseded: its answer is dropped by generation).
    pub fn editable(&self) -> bool {
        matches!(self.busy, None | Some(Busy::Preview))
    }

    fn invalidate(&mut self) {
        self.preview = None;
        self.stale = true;
        self.notice = None;
        self.copied = false;
        self.generation += 1;
    }

    pub fn choose(&mut self, host: Host) {
        if !self.editable() {
            return;
        }
        if self.host != Some(host) {
            self.stages = None;
        }
        self.host = Some(host);
        self.scope = host.default_scope(self.detected(host));
        self.invalidate();
    }

    /// Only the scopes the host offers.
    pub fn set_scope(&mut self, scope: Scope) -> bool {
        let Some(host) = self.host else {
            return false;
        };
        if !self.editable() || !host.scopes().contains(&scope) {
            return false;
        }
        if self.scope != scope {
            self.scope = scope;
            self.invalidate();
        }
        true
    }

    pub fn set_project(&mut self, project: &str) {
        if !self.editable() || self.project == project {
            return;
        }
        self.project = project.to_owned();
        if self.scope == Scope::Project {
            self.invalidate();
        }
    }

    /// Project scope without a folder yet.
    pub fn needs_project(&self) -> bool {
        self.scope == Scope::Project && self.project.trim().is_empty()
    }

    /// Fetch the preview now (Configure step, nothing running, inputs complete).
    pub fn wants_preview(&self) -> bool {
        self.open
            && self.step == Step::Configure
            && self.host.is_some()
            && self.stale
            && self.busy.is_none()
            && !self.needs_project()
    }

    /// The `connect` call for `mode` (apply/revert carry the previewed fingerprint).
    pub fn request(&self, mode: ConnectMode) -> Option<ConnectRequest> {
        let host = self.host?;
        let expect = self.preview.as_ref().and_then(|p| p.fingerprint.clone());
        let mode = match mode {
            ConnectMode::Apply { .. } => ConnectMode::Apply { expect },
            ConnectMode::Revert { .. } => ConnectMode::Revert { expect },
            other => other,
        };
        Some(ConnectRequest {
            client: host.id().to_owned(),
            scope: self.scope.id().to_owned(),
            project: (self.scope == Scope::Project).then(|| PathBuf::from(self.project.trim())),
            mode,
        })
    }

    pub fn start(&mut self, busy: Busy) {
        self.busy = Some(busy);
        if busy == Busy::Preview {
            self.stale = false;
        } else {
            self.notice = None;
        }
        if busy == Busy::Doctor {
            self.stages = Some(
                STAGES
                    .iter()
                    .enumerate()
                    .map(|(i, _)| {
                        if i == 0 {
                            StageState::Running
                        } else {
                            StageState::Waiting
                        }
                    })
                    .collect(),
            );
        }
    }

    fn fail(&mut self, failure: Failure) {
        self.last_error = Some(failure.code.clone());
        self.notice = Some(Notice::Failed(failure));
    }

    pub fn on_preview(&mut self, body: &Value) {
        self.busy = None;
        let preview = parse_preview(body);
        if let Some(failure) = &preview.error {
            self.last_error = Some(failure.code.clone());
        }
        self.preview = Some(preview);
    }

    /// Apply finished: the message, and the preview is fetched again (new fingerprint,
    /// «configurado»).
    pub fn on_apply(&mut self, body: &Value, now_ms: u64) {
        self.busy = None;
        match parse_result(body) {
            Ok(result) => {
                if result == "create" || result == "update" {
                    self.applied_at = Some(now_ms);
                }
                self.notice = Some(Notice::Done(result_key(&result)));
            }
            Err(failure) => self.fail(failure),
        }
        self.stale = true;
    }

    pub fn on_revert(&mut self, body: &Value) {
        self.busy = None;
        match parse_result(body) {
            Ok(result) => {
                if result == "remove" {
                    self.applied_at = None;
                }
                self.notice = Some(Notice::Done(result_key(&result)));
            }
            Err(failure) => self.fail(failure),
        }
        self.stale = true;
    }

    pub fn on_list(&mut self, body: &Value) {
        self.listing = false;
        if let Some(clients) = parse_list(body) {
            self.clients = Some(clients);
        }
    }

    pub fn on_stage(&mut self, locale: Locale, stage: &str, value: &Value) {
        let Some(index) = STAGES.iter().position(|(id, _)| *id == stage) else {
            return;
        };
        let state = stage_state(locale, stage, value);
        if stage == "mcp" {
            self.mcp_passed = Some(matches!(state, StageState::Pass(_)));
        }
        if let Some(stages) = self.stages.as_mut() {
            stages[index] = state;
            if let Some(next) = stages.get_mut(index + 1)
                && *next == StageState::Waiting
            {
                *next = StageState::Running;
            }
        }
    }

    pub fn on_doctor(&mut self, locale: Locale, report: &Value) {
        self.busy = None;
        for (stage, _) in STAGES {
            if let Some(value) = report["stages"].get(stage) {
                self.on_stage(locale, stage, value);
            }
        }
        if report["ok"] != json!(true)
            && let Some(code) = STAGES
                .iter()
                .find_map(|(stage, _)| report["stages"][stage]["code"].as_str())
        {
            self.last_error = Some(code.to_owned());
        }
    }

    pub fn on_observed(&mut self, body: &Value) {
        self.observed = parse_observed(body);
    }

    /// The configured state the Configure step reached.
    pub fn configured(&self) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|p| p.plan == Some(Plan::Unchanged))
    }

    pub fn levels(&self) -> Option<Levels> {
        let host = self.host?;
        let observed = self
            .observed
            .iter()
            .find(|(h, _)| *h == host)
            .map(|(_, o)| o);
        Some(levels(
            host,
            self.configured(),
            self.mcp_passed,
            observed,
            self.applied_at,
        ))
    }

    /// Host name and version seen for the chosen client.
    pub fn seen(&self) -> Option<String> {
        let host = self.host?;
        self.observed
            .iter()
            .find(|(h, _)| *h == host)
            .and_then(|(_, o)| seen_label(o))
    }

    pub fn actions(&self) -> Actions {
        let idle = self.busy.is_none();
        let preview = self.preview.as_ref();
        let manual = preview.and_then(|p| p.manual.as_ref()).is_some();
        let (apply, revert) = match (self.host, preview) {
            (Some(Host::Generic), _) => (Availability::Hidden, Availability::Hidden),
            (_, None) => (
                Availability::Disabled(if self.needs_project() {
                    K::ProjectHint
                } else {
                    K::PreviewLoading
                }),
                Availability::Disabled(K::RevertDisabled),
            ),
            (_, Some(p)) => {
                let apply = match (p.error.is_some(), p.plan) {
                    (true, _) | (false, None) => Availability::Disabled(K::ApplyDisabledError),
                    (false, Some(Plan::Create | Plan::Update)) if idle => Availability::Enabled,
                    (false, Some(Plan::Create | Plan::Update)) => {
                        Availability::Disabled(K::PreviewLoading)
                    }
                    (false, Some(Plan::Unchanged)) => {
                        Availability::Disabled(K::ApplyDisabledUnchanged)
                    }
                    (false, Some(Plan::Conflict)) => {
                        Availability::Disabled(K::ApplyDisabledConflict)
                    }
                    (false, Some(Plan::Manual)) => Availability::Hidden,
                };
                let revert = if p.owned && p.error.is_none() && idle {
                    Availability::Enabled
                } else {
                    Availability::Disabled(K::RevertDisabled)
                };
                (apply, revert)
            }
        };
        Actions {
            apply,
            revert,
            copy: if manual {
                Availability::Enabled
            } else {
                Availability::Disabled(K::PreviewLoading)
            },
            back: idle && self.step != Step::Choose,
            next: idle
                && match self.step {
                    Step::Choose => self.host.is_some(),
                    Step::Configure => true,
                    Step::Verify => false,
                },
        }
    }

    pub fn advance(&mut self) -> bool {
        if !self.actions().next {
            return false;
        }
        match self.step {
            Step::Choose => {
                self.step = Step::Configure;
                self.stale = self.stale || self.preview.is_none();
            }
            Step::Configure => self.step = Step::Verify,
            Step::Verify => return false,
        }
        self.notice = None;
        true
    }

    pub fn back(&mut self) -> bool {
        if !self.actions().back {
            return false;
        }
        self.step = match self.step {
            Step::Choose | Step::Configure => Step::Choose,
            Step::Verify => Step::Configure,
        };
        self.notice = None;
        true
    }

    /// Text of «Copiar alternativa manual».
    pub fn clipboard(&self) -> Option<String> {
        self.preview
            .as_ref()?
            .manual
            .as_ref()
            .map(Manual::clipboard)
    }

    /// State for the `ui.connect` hook: only the `nautaz` entry Nautaz proposes or wrote,
    /// counts of other servers, never their contents.
    pub fn report(&self, locale: Locale) -> Value {
        let preview = self.preview.as_ref().map(|p| {
            json!({
                "plan": p.plan.map(Plan::id),
                "method": p.method.map(Method::id),
                "target": p.target,
                "fingerprint": p.fingerprint,
                "owned": p.owned,
                "otherServers": p.other_servers,
                "entry": p.entry,
                "diff": p.diff().iter().map(|(k, l)| format!("{}{}", k.sign(), l)).collect::<Vec<_>>(),
                "manual": p.manual.as_ref().map(|m| json!({
                    "command": m.command, "json": m.json, "toml": m.toml,
                })),
                "error": p.error.as_ref().map(|f| f.code.clone()),
            })
        });
        let notice = self.notice.as_ref().map(|notice| match notice {
            Notice::Done(key) => json!({"kind": "done", "text": tr_connect(locale, *key)}),
            Notice::Failed(failure) => {
                let (message, action) = failure_text(locale, self.host, failure);
                json!({"kind": "error", "code": failure.code, "text": message, "action": action})
            }
        });
        let actions = self.actions();
        let availability = |a: Availability| match a {
            Availability::Hidden => json!("hidden"),
            Availability::Enabled => json!("enabled"),
            Availability::Disabled(key) => json!({"disabled": tr_connect(locale, key)}),
        };
        json!({
            "open": self.open,
            "step": self.step.id(),
            "host": self.host.map(Host::id),
            "scope": self.scope.id(),
            "scopes": self.host.map(|h| h.scopes().iter().map(|s| s.id()).collect::<Vec<_>>()),
            "project": self.project,
            "needsProject": self.needs_project(),
            "listing": self.listing,
            "clients": self.clients.as_ref().map(|clients| clients.iter().map(|c| json!({
                "client": c.host.id(),
                "detected": c.detected.id(),
                "label": c.detected.label(locale),
                "configured": c.configured.iter().map(|s| s.id()).collect::<Vec<_>>(),
            })).collect::<Vec<_>>()),
            "preview": preview,
            "busy": self.busy.map(Busy::id),
            "notice": notice,
            "lastError": self.last_error,
            "appliedAt": self.applied_at,
            "copied": self.copied,
            "actions": {
                "apply": availability(actions.apply),
                "revert": availability(actions.revert),
                "copy": availability(actions.copy),
                "back": actions.back,
                "next": actions.next,
            },
            "stages": self.stages.as_ref().map(|stages| {
                STAGES.iter().zip(stages).map(|((id, _), state)| {
                    let mut v = json!({"stage": id, "status": state.id()});
                    if let StageState::Fail(f) = state {
                        v["code"] = json!(f.code);
                    }
                    if let StageState::Pass(Some(detail)) = state {
                        v["detail"] = json!(detail);
                    }
                    v
                }).collect::<Vec<_>>()
            }),
            "mcpPassed": self.mcp_passed,
            "levels": self.levels().map(Levels::to_json),
            "seen": self.seen(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "sk-secret-of-another-server";

    fn list_body() -> Value {
        json!({"ok": true, "executable": {"path": "/usr/bin/nautaz"}, "clients": [
            {"client": "claude-code", "detection": {"detected": true, "how": "cli-on-path", "version": "2.1.3 (Claude Code)"},
             "scopes": [{"scope": "user", "state": "configured"}, {"scope": "project", "state": "absent"}]},
            {"client": "codex", "detection": {"detected": false, "how": null, "version": null},
             "scopes": [{"scope": "user", "error": {"code": "CLIENT_NOT_FOUND"}}]},
            {"client": "cursor", "detection": {"detected": true, "how": "config-dir", "version": null},
             "scopes": [{"scope": "user", "state": "absent"}, {"scope": "project", "state": "foreign"}]},
            {"client": "generic", "detection": {"detected": true, "how": "manual", "version": null},
             "scopes": [{"scope": "user", "state": "manual"}]},
        ]})
    }

    fn entry() -> Value {
        json!({"command": "/opt/Mis Apps/nautaz", "args": ["mcp"]})
    }

    fn preview_body(plan: &str, owned: bool, current: Option<Value>) -> Value {
        json!({"ok": true, "client": "cursor", "scope": "project", "method": "file",
               "target": "/home/ana/Mis proyectos/web/.cursor/mcp.json", "state": "x", "plan": plan,
               "ownedByNautaz": owned, "current": current, "entry": entry(),
               "fingerprint": "abc123", "otherServers": 2,
               "manual": {"text": "Add …", "json": {"mcpServers": {"nautaz": entry()}}}})
    }

    fn wizard_on(host: Host) -> Wizard {
        let mut w = Wizard::default();
        w.open();
        w.on_list(&list_body());
        w.choose(host);
        w.advance();
        w
    }

    #[test]
    fn s042_cards_carry_the_mark_of_their_host() {
        use crate::agent_identity::{AgentKind, agent_kind};
        assert_eq!(Host::ClaudeCode.agent_kind(), AgentKind::Claude);
        assert_eq!(Host::Codex.agent_kind(), AgentKind::Codex);
        assert_eq!(Host::Cursor.agent_kind(), AgentKind::Cursor);
        assert_eq!(Host::Generic.agent_kind(), AgentKind::Mcp);
        // The card and the observed clientInfo of the same host share a mark.
        for (host, observed) in [
            (Host::ClaudeCode, "claude-code"),
            (Host::Codex, "codex-mcp-client"),
            (Host::Cursor, "cursor-vscode"),
        ] {
            assert_eq!(host.agent_kind(), agent_kind(observed, None));
        }
    }

    #[test]
    fn s042_c01_detection_from_connect_list() {
        let clients = parse_list(&list_body()).unwrap();
        assert_eq!(clients.len(), 4);
        assert_eq!(
            clients[0].detected,
            Detected::Cli {
                version: Some("2.1.3 (Claude Code)".into())
            }
        );
        assert_eq!(clients[0].configured, vec![Scope::User]);
        assert_eq!(clients[1].detected, Detected::NotDetected);
        assert_eq!(clients[2].detected, Detected::ConfigDir);
        assert!(
            clients[2].configured.is_empty(),
            "foreign is not configured"
        );
        assert_eq!(clients[3].detected, Detected::Manual);
        assert_eq!(
            parse_list(&json!({"ok": false, "error": {"code": "X"}})),
            None
        );
        assert_eq!(
            clients[0].detected.label(Locale::Es),
            "CLI encontrada · 2.1.3 (Claude Code)"
        );
        assert_eq!(clients[1].detected.label(Locale::En), "Not detected");
    }

    #[test]
    fn s042_c02_scopes_per_host() {
        assert_eq!(Host::ClaudeCode.scopes(), &[Scope::User, Scope::Project]);
        assert_eq!(Host::Codex.scopes(), &[Scope::User]);
        assert_eq!(Host::Cursor.scopes(), &[Scope::User, Scope::Project]);
        assert_eq!(Host::Generic.scopes(), &[Scope::User]);
        // Claude Code without its CLI can only be written per project.
        assert_eq!(
            Host::ClaudeCode.default_scope(Some(&Detected::NotDetected)),
            Scope::Project
        );
        assert_eq!(
            Host::ClaudeCode.default_scope(Some(&Detected::Cli { version: None })),
            Scope::User
        );
        let mut w = wizard_on(Host::Codex);
        assert!(
            !w.set_scope(Scope::Project),
            "Codex has no project scope here"
        );
        assert_eq!(w.scope, Scope::User);
        for host in Host::ALL {
            assert_eq!(Host::parse(host.id()), Some(host));
        }
    }

    #[test]
    fn s042_c01_steps_and_transitions() {
        let mut w = Wizard::default();
        w.open();
        assert_eq!(w.step, Step::Choose);
        assert!(!w.actions().next, "a host must be chosen first");
        assert!(!w.actions().back);
        assert!(!w.advance());
        w.choose(Host::Cursor);
        assert!(w.advance());
        assert_eq!(w.step, Step::Configure);
        assert!(w.wants_preview());
        w.start(Busy::Preview);
        assert!(!w.wants_preview());
        assert!(!w.actions().next && !w.actions().back, "busy blocks moving");
        w.on_preview(&preview_body("create", false, None));
        assert!(w.advance());
        assert_eq!(w.step, Step::Verify);
        assert!(!w.actions().next);
        assert!(w.back());
        assert_eq!(w.step, Step::Configure);
        assert!(w.back());
        assert_eq!(w.step, Step::Choose);
        assert_eq!(Step::Verify.number(), 3);
        w.close();
        assert!(!w.open && !w.wants_preview());
    }

    #[test]
    fn s042_c01_project_scope_waits_for_a_folder_with_spaces() {
        let mut w = wizard_on(Host::Cursor);
        assert!(w.set_scope(Scope::Project));
        assert!(w.needs_project() && !w.wants_preview());
        assert_eq!(w.actions().apply, Availability::Disabled(K::ProjectHint));
        let generation = w.generation;
        w.set_project("/home/ana/Mis proyectos/web ñ");
        assert!(w.generation > generation, "older answers are dropped");
        assert!(w.wants_preview());
        let request = w.request(ConnectMode::Preview).unwrap();
        assert_eq!(request.client, "cursor");
        assert_eq!(request.scope, "project");
        assert_eq!(
            request.project,
            Some(PathBuf::from("/home/ana/Mis proyectos/web ñ"))
        );
        // User scope never sends the project.
        w.set_scope(Scope::User);
        assert_eq!(w.request(ConnectMode::Preview).unwrap().project, None);
    }

    #[test]
    fn s042_c02_apply_carries_the_preview_fingerprint() {
        let mut w = wizard_on(Host::Cursor);
        w.start(Busy::Preview);
        w.on_preview(&preview_body("create", false, None));
        assert_eq!(w.actions().apply, Availability::Enabled);
        assert_eq!(
            w.request(ConnectMode::Apply { expect: None }).unwrap().mode,
            ConnectMode::Apply {
                expect: Some("abc123".into())
            }
        );
        assert_eq!(
            w.request(ConnectMode::Revert { expect: None })
                .unwrap()
                .mode,
            ConnectMode::Revert {
                expect: Some("abc123".into())
            }
        );
        w.start(Busy::Apply);
        assert_eq!(w.actions().apply, Availability::Disabled(K::PreviewLoading));
        w.on_apply(&json!({"ok": true, "result": "create"}), 1_000);
        assert_eq!(w.applied_at, Some(1_000));
        assert_eq!(w.notice, Some(Notice::Done(K::ResultCreate)));
        assert!(w.stale, "the preview is read again after applying");
        w.start(Busy::Preview);
        w.on_preview(&preview_body("unchanged", true, Some(entry())));
        assert!(w.configured());
        assert_eq!(
            w.actions().apply,
            Availability::Disabled(K::ApplyDisabledUnchanged)
        );
        assert_eq!(w.actions().revert, Availability::Enabled);
        // A second apply that writes nothing keeps the first apply time.
        w.on_apply(&json!({"ok": true, "result": "unchanged"}), 5_000);
        assert_eq!(w.applied_at, Some(1_000));
        assert_eq!(w.notice, Some(Notice::Done(K::ResultUnchanged)));
    }

    #[test]
    fn s042_c02_failures_map_to_translated_messages() {
        let mut w = wizard_on(Host::Cursor);
        w.start(Busy::Apply);
        w.on_apply(
            &json!({"ok": false, "error": {"code": "CONFIG_CHANGED", "message": "m", "action": "a"}}),
            1,
        );
        assert_eq!(w.last_error.as_deref(), Some("CONFIG_CHANGED"));
        assert_eq!(w.applied_at, None);
        let Some(Notice::Failed(failure)) = &w.notice else {
            panic!("failure notice")
        };
        let (message, action) = failure_text(Locale::Es, w.host, failure);
        assert!(message.contains("cambió"), "{message}");
        assert!(!action.is_empty());
        for (code, es) in [
            ("CONFLICT", "no escribió Nautaz"),
            ("CONFIG_INVALID", "JSON válido"),
            ("REVERT_CONFLICT", "ya no es la que escribió"),
            ("INVALID_ARGUMENT", "carpeta"),
        ] {
            let (message, _) = failure_text(Locale::Es, None, &Failure { code: code.into() });
            assert!(message.contains(es), "{code}: {message}");
        }
        let (message, _) = failure_text(
            Locale::En,
            Some(Host::Codex),
            &Failure {
                code: "CLIENT_NOT_FOUND".into(),
            },
        );
        assert!(message.contains("codex"), "{message}");
        let (message, _) = failure_text(
            Locale::En,
            None,
            &Failure {
                code: "SOMETHING_NEW".into(),
            },
        );
        assert!(message.contains("SOMETHING_NEW"));
    }

    #[test]
    fn s042_c02_conflict_and_invalid_json_disable_apply_and_keep_the_manual_copy() {
        let mut w = wizard_on(Host::Cursor);
        w.start(Busy::Preview);
        let mut foreign = preview_body(
            "conflict",
            false,
            Some(json!({"command": "npx", "env": {"TOKEN": SECRET}})),
        );
        foreign["state"] = json!("foreign");
        w.on_preview(&foreign);
        assert_eq!(
            w.actions().apply,
            Availability::Disabled(K::ApplyDisabledConflict)
        );
        assert_eq!(
            w.actions().revert,
            Availability::Disabled(K::RevertDisabled)
        );
        assert_eq!(w.actions().copy, Availability::Enabled);
        // The foreign entry never enters the model, its report or its diff.
        assert_eq!(w.preview.as_ref().unwrap().own_current, None);
        assert!(!format!("{:?}", w.preview).contains(SECRET));
        assert!(!w.report(Locale::En).to_string().contains(SECRET));
        assert!(
            w.preview
                .as_ref()
                .unwrap()
                .diff()
                .iter()
                .all(|(k, _)| *k == DiffKind::Same)
        );

        w.start(Busy::Preview);
        w.on_preview(&json!({"ok": false, "client": "cursor", "scope": "project",
            "error": {"code": "CONFIG_INVALID", "message": "m", "action": "a"},
            "manual": {"text": "t", "json": {"mcpServers": {"nautaz": entry()}}}}));
        assert_eq!(w.last_error.as_deref(), Some("CONFIG_INVALID"));
        assert_eq!(
            w.actions().apply,
            Availability::Disabled(K::ApplyDisabledError)
        );
        assert_eq!(w.actions().copy, Availability::Enabled);
        assert!(w.clipboard().unwrap().contains("\"nautaz\""));
    }

    #[test]
    fn s042_c02_diff_of_the_nautaz_entry() {
        let create = parse_preview(&preview_body("create", false, None));
        let diff = create.diff();
        assert_eq!(diff[0], (DiffKind::Added, "\"nautaz\": {".into()));
        assert!(diff.iter().all(|(k, _)| *k == DiffKind::Added));
        assert!(diff.iter().any(|(_, l)| l.contains("/opt/Mis Apps/nautaz")));
        let old = json!({"command": "/old/nautaz", "args": ["mcp"]});
        let update = parse_preview(&preview_body("update", true, Some(old)));
        let diff = update.diff();
        assert!(diff.contains(&(DiffKind::Removed, "  \"command\": \"/old/nautaz\"".into())));
        assert!(diff.contains(&(
            DiffKind::Added,
            "  \"command\": \"/opt/Mis Apps/nautaz\"".into()
        )));
        assert!(diff.contains(&(DiffKind::Same, "\"nautaz\": {".into())));
        assert_eq!(
            diff_lines(&["a".into(), "b".into()], &["a".into(), "c".into()]),
            vec![
                (DiffKind::Same, "a".into()),
                (DiffKind::Removed, "b".into()),
                (DiffKind::Added, "c".into())
            ]
        );
        assert_eq!(create.other_servers, Some(2));
    }

    #[test]
    fn s042_c02_manual_clipboard_for_each_host() {
        let codex = Manual {
            command: Some("codex mcp add nautaz -- /usr/bin/nautaz mcp".into()),
            json: None,
            toml: Some("[mcp_servers.nautaz]\ncommand = \"/usr/bin/nautaz\"\n".into()),
        };
        assert_eq!(
            codex.clipboard(),
            "codex mcp add nautaz -- /usr/bin/nautaz mcp\n\n[mcp_servers.nautaz]\ncommand = \"/usr/bin/nautaz\""
        );
        let file = Manual {
            command: None,
            json: Some(json!({"mcpServers": {"nautaz": {"command": "c"}}})),
            toml: None,
        };
        assert!(file.clipboard().starts_with("{\n  \"mcpServers\""));
        assert_eq!(Manual::parse(&json!({"text": "only prose"})), None);
    }

    #[test]
    fn s042_c02_generic_is_manual_only() {
        let mut w = wizard_on(Host::Generic);
        w.start(Busy::Preview);
        w.on_preview(
            &json!({"ok": true, "client": "generic", "scope": "user", "method": "manual",
            "plan": "manual", "entry": entry(), "fingerprint": "absent",
            "manual": {"command": "/opt/nautaz mcp", "json": {"mcpServers": {"nautaz": entry()}}}}),
        );
        let actions = w.actions();
        assert_eq!(actions.apply, Availability::Hidden);
        assert_eq!(actions.revert, Availability::Hidden);
        assert_eq!(actions.copy, Availability::Enabled);
        assert!(w.clipboard().unwrap().starts_with("/opt/nautaz mcp\n\n{"));
        let levels = w.levels().unwrap();
        assert_eq!(levels.configured, Level::NotApplicable);
        assert_eq!(levels.agent, Level::NotApplicable);
    }

    #[test]
    fn s042_c03_doctor_stages_progress() {
        let mut w = wizard_on(Host::Cursor);
        w.advance();
        w.start(Busy::Doctor);
        let ids = |w: &Wizard| {
            w.stages
                .as_ref()
                .unwrap()
                .iter()
                .map(StageState::id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&w), ["running", "waiting", "waiting", "waiting"]);
        w.on_stage(
            Locale::En,
            "executable",
            &json!({"status": "pass", "path": "/usr/bin/nautaz"}),
        );
        assert_eq!(ids(&w), ["pass", "running", "waiting", "waiting"]);
        w.on_stage(
            Locale::En,
            "endpoint",
            &json!({"status": "fail", "code": "ENDPOINT_UNREACHABLE"}),
        );
        w.on_stage(
            Locale::En,
            "mcp",
            &json!({"status": "pass", "tools": ["a", "b", "c", "d", "e"]}),
        );
        w.on_stage(
            Locale::En,
            "isolated",
            &json!({"status": "skip", "reason": "Nautaz is not reachable on the socket"}),
        );
        assert_eq!(ids(&w), ["pass", "fail", "pass", "skip"]);
        assert_eq!(w.mcp_passed, Some(true));
        let stages = w.stages.clone().unwrap();
        assert_eq!(stages[3], StageState::Skip(K::SkipEndpoint));
        assert_eq!(stages[2], StageState::Pass(Some("5 tools".into())));
        let report = json!({"ok": false, "stages": {
            "executable": {"status": "pass", "path": "/usr/bin/nautaz"},
            "endpoint": {"status": "fail", "code": "ENDPOINT_UNREACHABLE"},
            "mcp": {"status": "fail", "code": "MCP_HANDSHAKE_FAILED"},
            "isolated": {"status": "skip", "reason": "the mcp stage failed"}}});
        w.on_doctor(Locale::En, &report);
        assert!(w.busy.is_none());
        assert_eq!(w.mcp_passed, Some(false));
        assert_eq!(w.last_error.as_deref(), Some("ENDPOINT_UNREACHABLE"));
        let isolated = stage_state(
            Locale::Es,
            "isolated",
            &json!({"status": "pass", "markerMs": 339, "closed": true}),
        );
        assert_eq!(
            isolated,
            StageState::Pass(Some(
                "Marcador leído en 339 ms; espacio de prueba cerrado.".into()
            ))
        );
        // Spec 042: a host with a scrubbed environment would look elsewhere.
        let endpoint = stage_state(
            Locale::Es,
            "endpoint",
            &json!({"status": "pass", "socket": "/rt/nautaz/nautaz.sock",
                "warning": {"code": "ENDPOINT_ENV_DEPENDENT"}}),
        );
        let StageState::Pass(Some(detail)) = endpoint else {
            panic!("endpoint detail")
        };
        assert!(detail.starts_with("/rt/nautaz/nautaz.sock"));
        assert!(detail.contains("XDG_RUNTIME_DIR"));
    }

    #[test]
    fn s042_c03_agent_connected_only_after_an_observation_newer_than_apply() {
        let host = Host::Cursor;
        let seen = |at: u64, written: Option<u64>| Observed {
            host_name: Some("cursor".into()),
            version: Some("1.0".into()),
            last_seen_at: Some(at),
            written_at: written,
        };
        // Not configured: nothing else counts.
        // Not configured: the server level is the doctor's (it checks Nautaz, not the
        // client), and «agente conectado» does not apply yet — never a red «No» for a
        // server that passed.
        let l = levels(host, false, Some(true), Some(&seen(10, None)), None);
        assert_eq!(
            (l.configured, l.server, l.agent),
            (Level::No, Level::Yes, Level::NotApplicable)
        );
        let l = levels(host, false, None, None, None);
        assert_eq!(
            (l.server, l.agent),
            (Level::NotChecked, Level::NotApplicable)
        );
        let l = levels(host, false, Some(false), None, None);
        assert_eq!(l.server, Level::No);
        // Configured, doctor not run, no observation yet.
        let l = levels(host, true, None, None, Some(100));
        assert_eq!(
            (l.configured, l.server, l.agent),
            (Level::Yes, Level::NotChecked, Level::Waiting)
        );
        // An observation older than this assistant's write does not count…
        let l = levels(host, true, Some(true), Some(&seen(90, Some(50))), Some(100));
        assert_eq!((l.server, l.agent), (Level::Yes, Level::Waiting));
        // …nor one older than Nautaz's last recorded write.
        let l = levels(
            host,
            true,
            Some(true),
            Some(&seen(120, Some(150))),
            Some(100),
        );
        assert_eq!(l.agent, Level::Waiting);
        // A call after the write does.
        let l = levels(
            host,
            true,
            Some(true),
            Some(&seen(160, Some(150))),
            Some(100),
        );
        assert_eq!(l.agent, Level::Yes);
        let l = levels(host, true, Some(false), Some(&seen(160, None)), None);
        assert_eq!((l.server, l.agent), (Level::No, Level::Yes));

        let mut w = wizard_on(host);
        w.start(Busy::Preview);
        w.on_preview(&preview_body("unchanged", true, Some(entry())));
        w.applied_at = Some(1_000);
        w.on_observed(
            &json!({"clients": [{"client": "cursor", "host": "cursor", "version": "1.2",
            "lastSeenAt": 900, "writtenAt": 1_000}]}),
        );
        assert_eq!(w.levels().unwrap().agent, Level::Waiting);
        w.on_observed(
            &json!({"clients": [{"client": "cursor", "host": "cursor", "version": "1.2",
            "lastSeenAt": 1_500, "writtenAt": 1_000}]}),
        );
        assert_eq!(w.levels().unwrap().agent, Level::Yes);
        assert_eq!(w.seen().as_deref(), Some("cursor 1.2"));
    }

    #[test]
    fn s042_c03_agents_summary_per_host() {
        let clients = parse_list(&list_body()).unwrap();
        let observed = parse_observed(&json!({"clients": [
            {"client": "claude-code", "host": "claude-code", "version": "2.1", "lastSeenAt": 20, "writtenAt": 10},
            {"client": "codex", "host": null, "lastSeenAt": null, "writtenAt": null}]}));
        let rows = summary(&clients, Some(true), &observed);
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[0].levels.to_json(),
            json!({"configured": "yes", "server": "yes", "agent": "yes"})
        );
        assert_eq!(rows[0].seen.as_deref(), Some("claude-code 2.1"));
        assert_eq!(rows[1].levels.configured, Level::No);
        assert_eq!(rows[2].levels.agent, Level::NotApplicable);
        assert_eq!(
            rows[2].levels.server,
            Level::Yes,
            "the doctor result stands"
        );
        assert_eq!(rows[3].levels.configured, Level::NotApplicable);
        let rows = summary(&clients, None, &observed);
        assert_eq!(rows[0].levels.server, Level::NotChecked);
    }

    #[test]
    fn s042_c01_changing_host_scope_or_project_drops_the_preview() {
        let mut w = wizard_on(Host::ClaudeCode);
        w.start(Busy::Apply);
        // While a write runs nothing changes (its answer belongs to these inputs).
        w.choose(Host::Codex);
        assert!(!w.set_scope(Scope::Project));
        assert_eq!(w.host, Some(Host::ClaudeCode));
        w.busy = None;
        // A preview in flight is superseded: a new generation, its answer is dropped.
        w.start(Busy::Preview);
        let generation = w.generation;
        assert!(w.set_scope(Scope::Project));
        assert!(w.generation > generation);
        w.set_scope(Scope::User);
        w.busy = None;
        w.on_preview(&preview_body("create", false, None));
        w.copied = true;
        w.set_scope(Scope::Project);
        assert!(w.preview.is_none() && w.stale && !w.copied);
        w.set_project("/tmp/a b");
        w.start(Busy::Preview);
        w.on_preview(&preview_body("create", false, None));
        w.choose(Host::Cursor);
        assert!(w.preview.is_none());
        assert_eq!(w.scope, Scope::User);
        assert_eq!(
            w.project, "/tmp/a b",
            "the folder is kept for the next host"
        );
    }
}
