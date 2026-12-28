//! Spec 042-B (C04): who acts on a space, and pausing or revoking a connection.
//!
//! A socket client may tag each request with `client` (`{id, kind, name?, version?}`):
//! `nautaz mcp` sends one id per server process (an MCP session) and the host's
//! `clientInfo`, `nautaz cli` and `nautaz gherkin` their own kind. The host keeps a bounded
//! registry of those connections and derives a **provenance** for every command: a label
//! (`claude-code`, `local`, `user`), the channel (`mcp`, `cli`, `gherkin`, `socket`,
//! `stdin`, `ui`) and the connection id.
//!
//! The tag is self-reported and spoofable: it is attribution and a convenience to stop an
//! agent, never authority. Leases stay the only authorization; a label never skips one,
//! and the reserved labels (`user`, `local`) cannot be claimed by a client.
//!
//! Pausing a connection rejects its new mutations with `CONNECTION_PAUSED` before they
//! reach the engine (reads still work); resuming is an explicit `connections resume`.
//! Revoking rejects every new request of that connection with `CONNECTION_REVOKED` until
//! the client reconnects (a new MCP session is a new connection). A command already
//! running is never interrupted: it ends, or `cancel` stops it as always.
//!
//! Spec 058 (C6): pauses and revocations are kept across restarts (`agent_stops`).

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Connections kept at once (the least recently seen active one is evicted first).
pub const MAX_CONNECTIONS: usize = 64;
/// Spaces remembered per connection (most recent last).
pub const MAX_CONNECTION_SPACES: usize = 8;
pub const CLIENT_ID_MAX: usize = 64;
const CLIENT_NAME_MAX: usize = 64;
const CLIENT_VERSION_MAX: usize = 32;
/// Labels only the host gives: the person at the window and an unidentified client.
pub const LABEL_USER: &str = "user";
pub const LABEL_LOCAL: &str = "local";
/// Spec 043-A: what a review group's own synchronization did (no client asked for it).
pub const LABEL_GROUP: &str = "group";
/// Client names that map to [`LABEL_LOCAL`] (never impersonate the window or the host).
pub const RESERVED_CLIENT_NAMES: [&str; 7] =
    ["user", "local", "ui", "stdin", "window", "nautaz", "group"];
pub const CONNECTION_ACTIONS: [&str; 4] = ["list", "pause", "resume", "revoke"];

/// The `client` member of a request envelope, as sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientTag {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// How a command reached the host, with the client kind when it said one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    Mcp,
    Cli,
    Gherkin,
    /// A socket client that did not tag its requests.
    Socket,
    Stdin,
    Ui,
    /// Spec 043-A: a review group's synchronization, with no request behind it.
    Group,
}

impl Via {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mcp => "mcp",
            Self::Cli => "cli",
            Self::Gherkin => "gherkin",
            Self::Socket => "socket",
            Self::Stdin => "stdin",
            Self::Ui => "ui",
            Self::Group => "group",
        }
    }
}

/// A validated, sanitized client tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    pub id: String,
    pub via: Via,
    /// Sanitized name; `None` when absent, empty or reserved.
    pub name: Option<String>,
    pub version: Option<String>,
}

/// Who sent one command: label, channel and connection (tagged clients only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Provenance {
    /// `user` (the window), the client's name, or `local`.
    pub client: String,
    pub via: Via,
    pub connection: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionState {
    Active,
    Paused,
    Revoked,
}

impl ConnectionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Revoked => "revoked",
        }
    }
}

fn sanitize(raw: &str, max: usize) -> Option<String> {
    let kept: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ' ' | '-'))
        .take(max)
        .collect();
    let trimmed = kept.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

impl ClientTag {
    /// Checks the id and kind and sanitizes the name and version (`[A-Za-z0-9._ -]`).
    pub fn sanitize(&self) -> Result<Client, CommandError> {
        let id_ok = !self.id.is_empty()
            && self.id.len() <= CLIENT_ID_MAX
            && self
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if !id_ok {
            return Err(CommandError::invalid_argument(format!(
                "client.id must be 1..={CLIENT_ID_MAX} characters of [A-Za-z0-9._-]"
            )));
        }
        let via = match self.kind.as_str() {
            "mcp" => Via::Mcp,
            "cli" => Via::Cli,
            "gherkin" => Via::Gherkin,
            other => {
                return Err(CommandError::invalid_argument(format!(
                    "client.kind {other:?} is not mcp, cli or gherkin"
                )));
            }
        };
        let name = self
            .name
            .as_deref()
            .and_then(|raw| sanitize(raw, CLIENT_NAME_MAX))
            .filter(|name| {
                !RESERVED_CLIENT_NAMES
                    .iter()
                    .any(|reserved| name.eq_ignore_ascii_case(reserved))
            });
        Ok(Client {
            id: self.id.clone(),
            via,
            name,
            version: self
                .version
                .as_deref()
                .and_then(|raw| sanitize(raw, CLIENT_VERSION_MAX)),
        })
    }
}

/// Provenance of a command from its source and (socket) client.
pub fn provenance(source: ActivitySource, client: Option<&Client>) -> Provenance {
    let local = |via| Provenance {
        client: LABEL_LOCAL.into(),
        via,
        connection: None,
    };
    match (source, client) {
        (_, Some(client)) => Provenance {
            client: client.name.clone().unwrap_or_else(|| LABEL_LOCAL.into()),
            via: client.via,
            connection: Some(client.id.clone()),
        },
        (ActivitySource::Ui, None) => Provenance {
            client: LABEL_USER.into(),
            via: Via::Ui,
            connection: None,
        },
        (ActivitySource::Stdin, None) => local(Via::Stdin),
        (ActivitySource::Socket, None) => local(Via::Socket),
        // Spec 043-A: the group's sync (tick) acting with no request behind it. A member
        // command of a request keeps the provenance of that request instead.
        (ActivitySource::Group, None) => Provenance {
            client: LABEL_GROUP.into(),
            via: Via::Group,
            connection: None,
        },
    }
}

/// Commands a paused connection may not send: everything with a side effect. Reads,
/// `wait`, `cancel`, `space.release` and `connections` itself stay available.
pub fn is_mutation(command: &Command) -> bool {
    match command {
        Command::Connections(_) | Command::Release { .. } | Command::Cancel { .. } => false,
        Command::Create { .. } | Command::Claim { .. } | Command::Shutdown => true,
        Command::Profiles(query) => query.action != "list",
        // Spec 053: every handoff action but `status` changes the space's state.
        Command::Handoff(query) => query.action != HandoffAction::Status,
        // Spec 043-A: `group` has no lease of its own, but creating, navigating, syncing or
        // closing members (and editing presets) are side effects.
        Command::Group(query) => !matches!(query.action.as_str(), "list" | "status" | "presets"),
        // Host settings changed by a client count as side effects too.
        Command::Artifacts(query) => !matches!(
            query.action,
            ArtifactsAction::Dirs
                | ArtifactsAction::UploadLimits
                | ArtifactsAction::ReportBrands
                | ArtifactsAction::ReportBrand
                | ArtifactsAction::PreviewReportBrand
        ),
        Command::Cookies(query) => matches!(
            query.action,
            CookiesAction::SetDefault | CookiesAction::Import | CookiesAction::Clear
        ),
        other => other.requires_lease(),
    }
}

/// One connection seen by the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub id: String,
    pub via: Via,
    pub label: String,
    pub version: Option<String>,
    pub state: ConnectionState,
    pub first_seen_ms: u64,
    pub last_seen_ms: u64,
    pub requests: u64,
    pub rejected: u64,
    /// Spaces it sent commands to, most recent last.
    pub spaces: Vec<String>,
    pub changed_ms: Option<u64>,
    /// Mutations of this connection that the host is running now (a paused connection
    /// can still have one: pausing never interrupts a command already started).
    pub in_flight: Vec<InFlight>,
    /// The last command that was running when the connection was paused or revoked, and
    /// what it applied. Cleared when the person resumes the connection.
    pub after_pause: Option<AfterPause>,
    /// Bumped on every state change; a command that ends on another epoch saw one.
    pub epoch: u64,
    /// Spec 058 (C6): stopped before Nautaz restarted. It holds every connection of the
    /// agent, and only the person ends it (a revocation too).
    pub earlier_run: bool,
}

impl Connection {
    fn new(client: &Client, now_ms: u64) -> Self {
        Self {
            id: client.id.clone(),
            via: client.via,
            label: LABEL_LOCAL.into(),
            version: None,
            state: ConnectionState::Active,
            first_seen_ms: now_ms,
            last_seen_ms: now_ms,
            requests: 0,
            rejected: 0,
            spaces: Vec::new(),
            changed_ms: None,
            in_flight: Vec::new(),
            after_pause: None,
            epoch: 0,
            earlier_run: false,
        }
    }

    fn key(&self) -> String {
        agent_key(self.via, &self.label, &self.id)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "client": self.label,
            "via": self.via,
            "version": self.version,
            "state": self.state,
            "firstSeenAt": self.first_seen_ms,
            "lastSeenAt": self.last_seen_ms,
            "requests": self.requests,
            "rejected": self.rejected,
            "spaces": self.spaces,
            "changedAt": self.changed_ms,
            "earlierRun": self.earlier_run,
            "inFlight": self.in_flight.iter().map(|f| json!({
                "method": f.method,
                "space": f.space,
                "startedAt": f.started_ms,
            })).collect::<Vec<_>>(),
            "afterPause": self.after_pause.as_ref().map(AfterPause::to_json),
        })
    }
}

/// How much of a command took effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Applied {
    Full,
    Partial,
    None,
}

impl Applied {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Partial => "partial",
            Self::None => "none",
        }
    }
}

/// What a finished command applied (plans count their steps).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppliedOutcome {
    pub applied: Applied,
    pub completed_steps: Option<usize>,
    pub total_steps: Option<usize>,
}

impl AppliedOutcome {
    pub fn full() -> Self {
        Self {
            applied: Applied::Full,
            completed_steps: None,
            total_steps: None,
        }
    }
}

/// Reads what a command applied from its result: a plan by its steps (`steps[].ok`, or
/// `completedSteps` of a plan that failed as a whole), anything else by success or by
/// `actionApplied`/`effectsMayHaveApplied` of its error.
pub fn applied_outcome(
    method: &str,
    total_steps: Option<usize>,
    result: &Result<Value, CommandError>,
) -> AppliedOutcome {
    let plan = method == "plan";
    let completed = match result {
        Ok(value) if plan => value["steps"]
            .as_array()
            .map(|steps| steps.iter().filter(|s| s["ok"] == json!(true)).count()),
        Err(error) if plan => error
            .details
            .as_ref()
            .and_then(|d| d["completedSteps"].as_u64())
            .map(|n| n as usize),
        _ => None,
    };
    let applied = match (result, plan) {
        (Ok(value), true) => match completed {
            Some(0) => Applied::None,
            _ if value["completed"] == json!(true) => Applied::Full,
            _ => Applied::Partial,
        },
        (Err(_), true) => match completed {
            Some(n) if n > 0 => Applied::Partial,
            _ => Applied::None,
        },
        (Ok(_), false) => Applied::Full,
        (Err(error), false) => {
            let flag = |name: &str| {
                error
                    .details
                    .as_ref()
                    .is_some_and(|d| d[name] == json!(true))
            };
            if flag("actionApplied") || flag("effectsMayHaveApplied") {
                Applied::Partial
            } else {
                Applied::None
            }
        }
    };
    AppliedOutcome {
        applied,
        completed_steps: completed,
        total_steps: if plan { total_steps } else { None },
    }
}

/// A mutation the host is running for a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InFlight {
    pub token: u64,
    pub method: String,
    pub space: Option<String>,
    pub started_ms: u64,
    /// The connection's state epoch when it started.
    pub epoch: u64,
}

/// A command that was running when its connection was paused or revoked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AfterPause {
    pub method: String,
    pub space: Option<String>,
    /// The connection state when the command ended.
    pub state: ConnectionState,
    pub applied: Applied,
    pub completed_steps: Option<usize>,
    pub total_steps: Option<usize>,
    pub started_ms: u64,
    pub finished_ms: u64,
}

impl AfterPause {
    pub fn to_json(&self) -> Value {
        json!({
            "method": self.method,
            "space": self.space,
            "state": self.state,
            "applied": self.applied,
            "completedSteps": self.completed_steps,
            "totalSteps": self.total_steps,
            "startedAt": self.started_ms,
            "finishedAt": self.finished_ms,
        })
    }
}

/// The last mutation of a space: who and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceActor {
    pub provenance: Provenance,
    pub at_ms: u64,
}

type SaveStop = dyn Fn(&str, Option<AgentStop>) -> Result<(), String> + Send + Sync;

/// Where the state of an agent (its key; `None` = resumed) is saved.
pub struct StopSaver(Box<SaveStop>);

impl StopSaver {
    pub fn new(
        save: impl Fn(&str, Option<AgentStop>) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        Self(Box::new(save))
    }
}

impl std::fmt::Debug for StopSaver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StopSaver")
    }
}

/// Connections and the last actor of each space, owned by the host.
#[derive(Debug, Default)]
pub struct ConnectionRegistry {
    /// Spec 058 (C6): `None` = stops live in memory only.
    saver: Option<StopSaver>,
    /// The last change could not be saved.
    save_failed: bool,
    /// The saved stops were lost: agents held unless the person resumed them.
    hold_all_except: Option<BTreeSet<String>>,
    connections: BTreeMap<String, Connection>,
    actors: BTreeMap<String, SpaceActor>,
    next_token: u64,
}

impl ConnectionRegistry {
    /// Notes a request of `client` and decides whether it may run: revoked → every request
    /// is refused; paused → mutations are refused. `connections` is never refused, so the
    /// person can always resume. A label never grants anything here or anywhere else.
    pub fn admit(
        &mut self,
        client: &Client,
        command: &Command,
        now_ms: u64,
    ) -> Result<(), CommandError> {
        if !self.connections.contains_key(&client.id) {
            self.evict_for_new();
        }
        let label = client.name.clone().unwrap_or_else(|| LABEL_LOCAL.into());
        let known = self.connections.get(&client.id);
        let held = known
            .is_none_or(|known| known.state == ConnectionState::Active && known.label != label)
            .then(|| self.held(&agent_key(client.via, &label, &client.id)))
            .flatten();
        let connection = self
            .connections
            .entry(client.id.clone())
            .or_insert_with(|| Connection::new(client, now_ms));
        if let Some((state, changed_ms)) = held {
            connection.state = state;
            connection.changed_ms = changed_ms;
            connection.earlier_run = true;
            connection.epoch += 1;
        }
        // The label follows the latest `clientInfo`; the state belongs to the session id.
        connection.label = label;
        if client.version.is_some() {
            connection.version = client.version.clone();
        }
        connection.via = client.via;
        connection.last_seen_ms = now_ms;
        connection.requests += 1;
        let kept = if connection.earlier_run {
            ". It was stopped before Nautaz restarted: the person resumes it in Settings > Agents or with `nautaz cli connections`"
        } else {
            ""
        };
        let refused = match connection.state {
            ConnectionState::Revoked if connection.earlier_run => Some(CommandError::new(
                "CONNECTION_REVOKED",
                format!(
                    "Connection {} is revoked in Nautaz; nothing was run{kept}",
                    connection.id
                ),
            )),
            ConnectionState::Revoked => Some(CommandError::new(
                "CONNECTION_REVOKED",
                format!(
                    "Connection {} was revoked in Nautaz; nothing was run. Reconnect the client to start a new session",
                    connection.id
                ),
            )),
            ConnectionState::Paused if is_mutation(command) => Some(CommandError::new(
                "CONNECTION_PAUSED",
                format!(
                    "Connection {} is paused in Nautaz; nothing was run. Reads still work; the person resumes it{kept}",
                    connection.id
                ),
            )),
            _ => None,
        };
        match refused {
            Some(error) => {
                connection.rejected += 1;
                Err(error)
            }
            None => Ok(()),
        }
    }

    /// Spec 058 (C6): what an earlier run left for the agent `key`: its strongest stop, or
    /// a pause when the saved stops were lost and the person has not resumed it.
    fn held(&self, key: &str) -> Option<(ConnectionState, Option<u64>)> {
        let stops = self
            .connections
            .values()
            .filter(|c| c.earlier_run && c.state != ConnectionState::Active && c.key() == key);
        let lost = || {
            let resumed = self.hold_all_except.as_ref()?;
            (!resumed.contains(key)).then_some((ConnectionState::Paused, None))
        };
        stops
            .map(|c| (c.state, c.changed_ms))
            .max_by_key(|(state, _)| *state == ConnectionState::Revoked)
            .or_else(lost)
    }

    /// Spec 058 (C6): starts with the stops an earlier run saved; `saver` keeps the next
    /// ones. They are listed at once, so the person can resume an agent that has not come
    /// back yet.
    pub fn restore(&mut self, saved: SavedStops, saver: StopSaver) {
        self.saver = Some(saver);
        self.hold_all_except = saved.hold_all_except;
        for stop in saved.stops.into_iter().take(MAX_CONNECTIONS) {
            let client = Client {
                id: stop.id,
                via: stop.via,
                name: None,
                version: None,
            };
            let mut connection = Connection::new(&client, stop.changed_at);
            connection.label = stop.client;
            connection.state = stop.state;
            connection.changed_ms = Some(stop.changed_at);
            connection.earlier_run = true;
            self.connections.insert(client.id, connection);
        }
    }

    /// Whether the current stops will still be there after a restart.
    pub fn stops_saved(&self) -> bool {
        self.saver.is_some() && !self.save_failed
    }

    /// Saves the strongest stop left among the connections of the agent `key`.
    fn save_agent(&mut self, key: &str) -> bool {
        let stop = self
            .connections
            .values()
            .filter(|c| c.state != ConnectionState::Active && c.key() == key)
            .max_by_key(|c| (c.state == ConnectionState::Revoked, c.changed_ms))
            .map(|c| AgentStop {
                id: c.id.clone(),
                via: c.via,
                client: c.label.clone(),
                state: c.state,
                changed_at: c.changed_ms.unwrap_or_default(),
            });
        let Some(saver) = &self.saver else {
            return false;
        };
        let result = (saver.0)(key, stop);
        self.save_failed = result.is_err();
        !self.save_failed
    }

    /// Makes room for one more connection: the least recently seen active one goes first,
    /// then paused, then revoked (a revoked session is kept as long as possible).
    fn evict_for_new(&mut self) {
        if self.connections.len() < MAX_CONNECTIONS {
            return;
        }
        let rank = |state: ConnectionState| match state {
            ConnectionState::Active => 0,
            ConnectionState::Paused => 1,
            ConnectionState::Revoked => 2,
        };
        if let Some(victim) = self
            .connections
            .values()
            .min_by_key(|c| (rank(c.state), c.last_seen_ms))
            .map(|c| c.id.clone())
        {
            self.connections.remove(&victim);
        }
    }

    /// Records that `provenance` sent a command to `space` (its actor when `mutation`).
    pub fn note_space(
        &mut self,
        space: &str,
        provenance: &Provenance,
        mutation: bool,
        now_ms: u64,
    ) {
        if let Some(id) = &provenance.connection
            && let Some(connection) = self.connections.get_mut(id)
        {
            connection.spaces.retain(|s| s != space);
            connection.spaces.push(space.to_owned());
            if connection.spaces.len() > MAX_CONNECTION_SPACES {
                connection.spaces.remove(0);
            }
        }
        if mutation {
            self.actors.insert(
                space.to_owned(),
                SpaceActor {
                    provenance: provenance.clone(),
                    at_ms: now_ms,
                },
            );
        }
    }

    pub fn forget_space(&mut self, space: &str) {
        self.actors.remove(space);
    }

    pub fn actor(&self, space: &str) -> Option<&SpaceActor> {
        self.actors.get(space)
    }

    pub fn get(&self, id: &str) -> Option<&Connection> {
        self.connections.get(id)
    }

    pub fn state(&self, id: &str) -> Option<ConnectionState> {
        self.connections.get(id).map(|c| c.state)
    }

    /// Connections, most recently seen first.
    pub fn connections(&self) -> Vec<&Connection> {
        let mut all: Vec<&Connection> = self.connections.values().collect();
        all.sort_by(|a, b| b.last_seen_ms.cmp(&a.last_seen_ms).then(a.id.cmp(&b.id)));
        all
    }

    /// `pause`, `resume` or `revoke` one connection.
    pub fn set_state(
        &mut self,
        id: &str,
        action: &str,
        now_ms: u64,
    ) -> Result<Value, CommandError> {
        let Some(connection) = self.connections.get_mut(id) else {
            return Err(CommandError::new(
                "CONNECTION_NOT_FOUND",
                format!("No connection {id:?}; list them with connections"),
            ));
        };
        if connection.state == ConnectionState::Revoked
            && !(connection.earlier_run && action == "resume")
        {
            return Err(CommandError::new(
                "CONNECTION_REVOKED",
                format!("Connection {id} was revoked; the client reconnects as a new session"),
            ));
        }
        let next = match action {
            "pause" => ConnectionState::Paused,
            "resume" => ConnectionState::Active,
            "revoke" => ConnectionState::Revoked,
            other => {
                return Err(CommandError::invalid_argument(format!(
                    "unknown connections action {other:?}"
                )));
            }
        };
        let (key, resumes_agent) = (
            connection.key(),
            connection.earlier_run && next == ConnectionState::Active,
        );
        if connection.state != next {
            connection.earlier_run = false;
            connection.state = next;
            connection.changed_ms = Some(now_ms);
            connection.epoch += 1;
            if next == ConnectionState::Active {
                // The person resumed it: the notice of what ran during the pause is read.
                connection.after_pause = None;
            }
        }
        if resumes_agent {
            // The stop was the agent's, not of one session.
            self.connections.retain(|other, c| {
                other == id || !c.earlier_run || c.requests > 0 || c.key() != key
            });
            for c in self.connections.values_mut() {
                if c.earlier_run && c.key() == key {
                    c.earlier_run = false;
                    c.state = ConnectionState::Active;
                    c.changed_ms = Some(now_ms);
                    c.epoch += 1;
                    c.after_pause = None;
                }
            }
        }
        if next == ConnectionState::Active
            && let Some(resumed) = &mut self.hold_all_except
            && resumed.len() < MAX_RESUMED_AGENTS
        {
            resumed.insert(key.clone());
        }
        let mut saved = self.save_agent(&key);
        // Stopped before it said its name: saved by its id.
        let unnamed = format!("id/{id}");
        if next == ConnectionState::Active && key != unnamed {
            saved &= self.save_agent(&unnamed);
        }
        let mut result = self.connections[id].to_json();
        result["saved"] = json!(saved);
        Ok(result)
    }

    /// Notes that the host starts running a mutation of connection `id` (admitted).
    /// Returns a token for [`Self::finish`]; `None` for an unknown connection.
    pub fn begin(
        &mut self,
        id: &str,
        method: &str,
        space: Option<&str>,
        now_ms: u64,
    ) -> Option<u64> {
        let connection = self.connections.get_mut(id)?;
        self.next_token += 1;
        let token = self.next_token;
        connection.in_flight.push(InFlight {
            token,
            method: method.to_owned(),
            space: space.map(str::to_owned),
            started_ms: now_ms,
            epoch: connection.epoch,
        });
        Some(token)
    }

    /// The command of `token` ended. When its connection was paused or revoked while it
    /// ran, the connection keeps what it applied (`afterPause`) and it is returned.
    pub fn finish(
        &mut self,
        token: u64,
        outcome: AppliedOutcome,
        now_ms: u64,
    ) -> Option<AfterPause> {
        let connection = self
            .connections
            .values_mut()
            .find(|c| c.in_flight.iter().any(|f| f.token == token))?;
        let index = connection.in_flight.iter().position(|f| f.token == token)?;
        let flight = connection.in_flight.remove(index);
        if flight.epoch == connection.epoch || connection.state == ConnectionState::Active {
            return None;
        }
        let after = AfterPause {
            method: flight.method,
            space: flight.space,
            state: connection.state,
            applied: outcome.applied,
            completed_steps: outcome.completed_steps,
            total_steps: outcome.total_steps,
            started_ms: flight.started_ms,
            finished_ms: now_ms,
        };
        connection.after_pause = Some(after.clone());
        Some(after)
    }

    /// `connections` result.
    pub fn execute(
        &mut self,
        query: &ConnectionsQuery,
        now_ms: u64,
    ) -> Result<Value, CommandError> {
        query.validate()?;
        let mut result = match (query.action.as_str(), &query.connection) {
            (_, Some(id)) => json!({"connection": self.set_state(id, &query.action, now_ms)?}),
            _ => json!({
                "connections": self.connections().iter().map(|c| c.to_json()).collect::<Vec<_>>(),
            }),
        };
        result["authority"] = json!("attribution only; leases are the only authorization");
        Ok(result)
    }
}

/// `connections` parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionsQuery {
    #[serde(default = "default_connections_action")]
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
}

fn default_connections_action() -> String {
    "list".into()
}

impl ConnectionsQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if !CONNECTION_ACTIONS.contains(&self.action.as_str()) {
            return Err(CommandError::invalid_argument(format!(
                "connections action must be one of {}",
                CONNECTION_ACTIONS.join(", ")
            )));
        }
        match (self.action.as_str(), &self.connection) {
            ("list", Some(_)) => Err(CommandError::invalid_argument(
                "connections list takes no connection",
            )),
            ("list", None) => Ok(()),
            (_, None) => Err(CommandError::invalid_argument(
                "connection is required (an id from connections list)",
            )),
            (_, Some(id)) if id.is_empty() || id.len() > CLIENT_ID_MAX => Err(
                CommandError::invalid_argument("connection must be a connection id"),
            ),
            _ => Ok(()),
        }
    }
}

/// `capabilities.connections`.
pub fn connections_capability() -> Value {
    json!({
        "command": "connections",
        "actions": CONNECTION_ACTIONS,
        "envelope": "client {id, kind: mcp|cli|gherkin, name?, version?}",
        "labels": {"window": LABEL_USER, "unidentified": LABEL_LOCAL, "reserved": RESERVED_CLIENT_NAMES},
        "maxConnections": MAX_CONNECTIONS,
        "paused": "CONNECTION_PAUSED on mutations; reads, wait, cancel, space.release and connections still run",
        "revoked": "CONNECTION_REVOKED on every request until the client reconnects",
        "restart": "kept per agent (client name) until the person resumes it",
        "authority": "attribution only; leases are the only authorization",
        // Over MCP only the list: an agent never pauses or revokes another agent.
        "mcp": ["list"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(id: &str, kind: &str, name: Option<&str>) -> ClientTag {
        ClientTag {
            id: id.into(),
            kind: kind.into(),
            name: name.map(str::to_owned),
            version: Some("2.1.0".into()),
        }
    }

    fn command(value: Value) -> Command {
        serde_json::from_value(value).unwrap()
    }

    fn navigate() -> Command {
        command(json!({"method":"navigate","params":{"space":"s1","url":"https://a.test/"}}))
    }

    fn status() -> Command {
        command(json!({"method":"status","params":{"space":"s1"}}))
    }

    #[test]
    fn s042b_c04_client_tags_are_validated_and_sanitized() {
        let client = tag("m-1a2b", "mcp", Some("claude-code\u{1b}[31m"))
            .sanitize()
            .unwrap();
        assert_eq!(client.via, Via::Mcp);
        assert_eq!(client.name.as_deref(), Some("claude-code31m"));
        assert_eq!(client.version.as_deref(), Some("2.1.0"));
        for kind in ["cli", "gherkin"] {
            assert!(tag("x", kind, None).sanitize().is_ok());
        }
        // The window and stdin are host channels, never a client kind.
        for kind in ["ui", "stdin", "socket", "", "MCP"] {
            assert_eq!(
                tag("x", kind, None).sanitize().unwrap_err().code,
                "INVALID_ARGUMENT",
                "{kind}"
            );
        }
        let long = "a".repeat(CLIENT_ID_MAX + 1);
        for id in ["", "has space", "a/b", long.as_str()] {
            assert_eq!(
                tag(id, "mcp", None).sanitize().unwrap_err().code,
                "INVALID_ARGUMENT",
                "{id:?}"
            );
        }
        assert!(
            tag(&"a".repeat(CLIENT_ID_MAX), "mcp", None)
                .sanitize()
                .is_ok()
        );
        // Reserved or empty names are no name: the client shows as `local`.
        for name in ["user", "USER", " local ", "nautaz", "ui", "", "\u{1b}"] {
            assert_eq!(
                tag("x", "mcp", Some(name)).sanitize().unwrap().name,
                None,
                "{name:?}"
            );
        }
        let unknown =
            serde_json::from_value::<ClientTag>(json!({"id":"x","kind":"mcp","admin":true}));
        assert!(unknown.is_err());
    }

    #[test]
    fn s042b_c04_request_envelope_carries_an_optional_client_tag() {
        let tagged: Request = serde_json::from_value(json!({
            "id": "1", "method": "status", "params": {"space": "s"},
            "client": {"id": "m-1", "kind": "mcp", "name": "claude-code", "version": "2.1"}
        }))
        .unwrap();
        assert_eq!(tagged.client.unwrap().name.as_deref(), Some("claude-code"));
        assert!(matches!(tagged.command, Command::Status { .. }));
        let plain: Request =
            serde_json::from_value(json!({"id": "2", "method": "capabilities"})).unwrap();
        assert!(plain.client.is_none());
        // Unknown members stay rejected, in the envelope and in the tag.
        assert!(
            serde_json::from_value::<Request>(
                json!({"id": "3", "method": "capabilities", "owner": "x"})
            )
            .is_err()
        );
        assert!(
            serde_json::from_value::<Request>(json!({
                "id": "4", "method": "capabilities", "client": {"id": "m", "kind": "mcp", "role": "admin"}
            }))
            .is_err()
        );
    }

    #[test]
    fn s042b_c04_provenance_labels_three_distinct_origins() {
        let claude = tag("m-1", "mcp", Some("claude-code")).sanitize().unwrap();
        let anon = tag("m-2", "mcp", None).sanitize().unwrap();
        let cli = tag("cli", "cli", None).sanitize().unwrap();
        let p = provenance(ActivitySource::Socket, Some(&claude));
        assert_eq!(
            (p.client.as_str(), p.via, p.connection.as_deref()),
            ("claude-code", Via::Mcp, Some("m-1"))
        );
        let p = provenance(ActivitySource::Socket, Some(&anon));
        assert_eq!((p.client.as_str(), p.via), (LABEL_LOCAL, Via::Mcp));
        let p = provenance(ActivitySource::Socket, Some(&cli));
        assert_eq!((p.client.as_str(), p.via), (LABEL_LOCAL, Via::Cli));
        let p = provenance(ActivitySource::Socket, None);
        assert_eq!(
            (p.client.as_str(), p.via, p.connection),
            (LABEL_LOCAL, Via::Socket, None)
        );
        let p = provenance(ActivitySource::Stdin, None);
        assert_eq!((p.client.as_str(), p.via), (LABEL_LOCAL, Via::Stdin));
        let p = provenance(ActivitySource::Ui, None);
        assert_eq!((p.client.as_str(), p.via), (LABEL_USER, Via::Ui));
        // A client tag never turns into the window, even on the stdin/ui channels.
        let fake_user = tag("m-3", "mcp", Some("user")).sanitize().unwrap();
        assert_eq!(
            provenance(ActivitySource::Socket, Some(&fake_user)).client,
            LABEL_LOCAL
        );
        // Spec 043-A: the group's own sync has its label; a request through a group keeps
        // the request's client, and no client can call itself `group`.
        let p = provenance(ActivitySource::Group, None);
        assert_eq!(
            (p.client.as_str(), p.via, p.connection),
            (LABEL_GROUP, Via::Group, None)
        );
        let p = provenance(ActivitySource::Group, Some(&claude));
        assert_eq!((p.client.as_str(), p.via), ("claude-code", Via::Mcp));
        let fake_group = tag("m-4", "mcp", Some("Group")).sanitize().unwrap();
        assert_eq!(fake_group.name, None);
    }

    #[test]
    fn s042b_c04_mutations_are_classified() {
        for value in [
            json!({"method":"navigate","params":{"space":"s","url":"https://a.test/"}}),
            json!({"method":"click","params":{"space":"s","x":1,"y":1}}),
            json!({"method":"space.create","params":{}}),
            json!({"method":"space.close","params":{"space":"s"}}),
            json!({"method":"space.claim","params":{"space":"s","owner":"a"}}),
            json!({"method":"shutdown"}),
            json!({"method":"plan","params":{"space":"s","steps":[{"op":"navigate","url":"https://a.test/"}]}}),
            json!({"method":"artifacts","params":{"action":"setDirs","pdf":"/tmp/x"}}),
            json!({"method":"cookies","params":{"action":"setDefault","reset":true}}),
            json!({"method":"group","params":{"action":"create","presets":["mobile","desktop"]}}),
            json!({"method":"group","params":{"action":"navigate","group":"g1","url":"https://a.test/"}}),
            json!({"method":"group","params":{"action":"sync","group":"g1","scroll":true}}),
            json!({"method":"group","params":{"action":"dissolve","group":"g1","close":true}}),
            json!({"method":"group","params":{"action":"resetPresets"}}),
        ] {
            assert!(is_mutation(&command(value.clone())), "{value}");
        }
        for value in [
            json!({"method":"status","params":{"space":"s"}}),
            json!({"method":"capabilities"}),
            json!({"method":"space.list"}),
            json!({"method":"snapshot","params":{"space":"s"}}),
            json!({"method":"wait","params":{"space":"s","condition":{"kind":"load"}}}),
            json!({"method":"cancel","params":{}}),
            json!({"method":"space.release","params":{"space":"s","lease":"t"}}),
            json!({"method":"activity","params":{"space":"s"}}),
            json!({"method":"artifacts","params":{"action":"dirs"}}),
            json!({"method":"connections","params":{"action":"resume","connection":"m-1"}}),
            json!({"method":"group","params":{"action":"list"}}),
            json!({"method":"group","params":{"action":"status","group":"g1"}}),
            json!({"method":"group","params":{"action":"presets"}}),
        ] {
            assert!(!is_mutation(&command(value.clone())), "{value}");
        }
    }

    #[test]
    fn s042b_c04_pause_refuses_mutations_without_side_effects_and_resume_is_explicit() {
        let mut registry = ConnectionRegistry::default();
        let a = tag("m-a", "mcp", Some("claude-code")).sanitize().unwrap();
        assert!(registry.admit(&a, &navigate(), 10).is_ok());
        assert_eq!(registry.state("m-a"), Some(ConnectionState::Active));
        let paused = registry.set_state("m-a", "pause", 20).unwrap();
        assert_eq!(paused["state"], "paused");
        let error = registry.admit(&a, &navigate(), 30).unwrap_err();
        assert_eq!(error.code, "CONNECTION_PAUSED");
        // Reads still run while paused; so does `connections`.
        assert!(registry.admit(&a, &status(), 31).is_ok());
        let resume = command(
            json!({"method":"connections","params":{"action":"resume","connection":"m-a"}}),
        );
        assert!(registry.admit(&a, &resume, 32).is_ok());
        let seen = registry.get("m-a").unwrap();
        assert_eq!((seen.requests, seen.rejected), (4, 1));
        // Pausing twice is idempotent; resuming brings mutations back.
        assert_eq!(
            registry.set_state("m-a", "pause", 40).unwrap()["state"],
            "paused"
        );
        assert_eq!(
            registry.set_state("m-a", "resume", 41).unwrap()["state"],
            "active"
        );
        assert!(registry.admit(&a, &navigate(), 42).is_ok());
        // Another connection is not affected by A's pause.
        registry.set_state("m-a", "pause", 50).unwrap();
        let b = tag("m-b", "mcp", Some("codex-mcp-client"))
            .sanitize()
            .unwrap();
        assert!(registry.admit(&b, &navigate(), 51).is_ok());
        assert_eq!(
            registry.set_state("nope", "pause", 52).unwrap_err().code,
            "CONNECTION_NOT_FOUND"
        );
    }

    fn ok(value: Value) -> Result<Value, CommandError> {
        Ok(value)
    }

    #[test]
    fn s042b_c04_applied_outcome_classifies_plan_and_command_results() {
        let full = applied_outcome(
            "plan",
            Some(3),
            &ok(json!({"completed":true,
            "steps":[{"ok":true},{"ok":true},{"ok":true}],"failedSteps":0})),
        );
        assert_eq!(
            (full.applied, full.completed_steps, full.total_steps),
            (Applied::Full, Some(3), Some(3))
        );
        let partial = applied_outcome(
            "plan",
            Some(5),
            &ok(json!({"completed":false,
            "stoppedAt":2,"steps":[{"ok":true},{"ok":true},{"ok":false}],"failedSteps":1})),
        );
        assert_eq!(
            (
                partial.applied,
                partial.completed_steps,
                partial.total_steps
            ),
            (Applied::Partial, Some(2), Some(5))
        );
        let none = applied_outcome(
            "plan",
            Some(2),
            &ok(json!({"completed":false,
            "stoppedAt":0,"steps":[{"ok":false}],"failedSteps":1})),
        );
        assert_eq!(none.applied, Applied::None);
        // A plan that failed as a whole after some steps (deadline, cancel) is partial.
        let timed_out = applied_outcome(
            "plan",
            Some(4),
            &Err(CommandError::new("PLAN_TIMEOUT", "t")
                .with_details(json!({"completedSteps":1,"effectsMayHaveApplied":true}))),
        );
        assert_eq!(
            (timed_out.applied, timed_out.completed_steps),
            (Applied::Partial, Some(1))
        );
        assert_eq!(
            applied_outcome("plan", Some(4), &Err(CommandError::new("LEASE_BUSY", "x"))).applied,
            Applied::None
        );
        assert_eq!(
            applied_outcome("navigate", None, &ok(json!({}))).applied,
            Applied::Full
        );
        let mut after_input = CommandError::new("ACT_TIMEOUT", "x");
        after_input = after_input.with_details(json!({"actionApplied": true}));
        assert_eq!(
            applied_outcome("act", None, &Err(after_input)).applied,
            Applied::Partial
        );
        assert_eq!(
            applied_outcome("click", None, &Err(CommandError::new("NO_TARGET", "x"))).applied,
            Applied::None
        );
    }

    #[test]
    fn s042b_c04_a_command_in_flight_when_paused_reports_what_it_applied() {
        let mut registry = ConnectionRegistry::default();
        let a = tag("m-a", "mcp", Some("claude-code")).sanitize().unwrap();
        registry.admit(&a, &navigate(), 10).unwrap();
        // Finished with no state change in between: nothing to report.
        let quiet = registry.begin("m-a", "navigate", Some("s1"), 11).unwrap();
        assert!(registry.finish(quiet, AppliedOutcome::full(), 12).is_none());
        assert!(registry.get("m-a").unwrap().to_json()["afterPause"].is_null());
        // A plan starts, the person pauses, the plan ends half applied.
        let token = registry.begin("m-a", "plan", Some("s1"), 20).unwrap();
        let running = registry.get("m-a").unwrap().to_json();
        assert_eq!(
            running["inFlight"],
            json!([{"method":"plan","space":"s1","startedAt":20}])
        );
        registry.set_state("m-a", "pause", 21).unwrap();
        let outcome = AppliedOutcome {
            applied: Applied::Partial,
            completed_steps: Some(3),
            total_steps: Some(5),
        };
        let after = registry.finish(token, outcome, 30).unwrap();
        assert_eq!(after.state, ConnectionState::Paused);
        let row = registry.get("m-a").unwrap().to_json();
        assert_eq!(row["inFlight"], json!([]));
        assert_eq!(
            row["afterPause"],
            json!({"method":"plan","space":"s1","state":"paused","applied":"partial",
                   "completedSteps":3,"totalSteps":5,"startedAt":20,"finishedAt":30})
        );
        // Resuming clears the notice: the person has seen it and acted.
        registry.set_state("m-a", "resume", 40).unwrap();
        assert!(registry.get("m-a").unwrap().to_json()["afterPause"].is_null());
        // A revoke during a command is reported the same way.
        let token = registry.begin("m-a", "navigate", Some("s2"), 50).unwrap();
        registry.set_state("m-a", "revoke", 51).unwrap();
        let after = registry.finish(token, AppliedOutcome::full(), 52).unwrap();
        assert_eq!(
            (after.state, after.applied),
            (ConnectionState::Revoked, Applied::Full)
        );
        // Unknown connections and stale tokens are ignored.
        assert!(registry.begin("nope", "plan", None, 60).is_none());
        assert!(registry.finish(token, AppliedOutcome::full(), 61).is_none());
    }

    #[test]
    fn s042b_c04_revoke_refuses_everything_until_a_new_session() {
        let mut registry = ConnectionRegistry::default();
        let a = tag("m-a", "mcp", Some("claude-code")).sanitize().unwrap();
        registry.admit(&a, &navigate(), 1).unwrap();
        registry.set_state("m-a", "revoke", 2).unwrap();
        assert_eq!(
            registry.admit(&a, &navigate(), 3).unwrap_err().code,
            "CONNECTION_REVOKED"
        );
        assert_eq!(
            registry.admit(&a, &status(), 4).unwrap_err().code,
            "CONNECTION_REVOKED"
        );
        // Revocation is final for the session: no resume.
        assert_eq!(
            registry.set_state("m-a", "resume", 5).unwrap_err().code,
            "CONNECTION_REVOKED"
        );
        assert_eq!(
            registry.set_state("m-a", "pause", 6).unwrap_err().code,
            "CONNECTION_REVOKED"
        );
        // The same host reconnecting is a new session with a new id.
        let again = tag("m-a2", "mcp", Some("claude-code")).sanitize().unwrap();
        assert!(registry.admit(&again, &navigate(), 7).is_ok());
    }

    #[test]
    fn s042b_c04_a_label_never_grants_a_pass() {
        let mut registry = ConnectionRegistry::default();
        // A client pretending to be the window is still a tagged connection: pausable,
        // labelled `local`, and nothing in the registry depends on its name.
        let fake = tag("m-x", "mcp", Some("user")).sanitize().unwrap();
        registry.admit(&fake, &navigate(), 1).unwrap();
        registry.set_state("m-x", "pause", 2).unwrap();
        assert_eq!(
            registry.admit(&fake, &navigate(), 3).unwrap_err().code,
            "CONNECTION_PAUSED"
        );
        assert_eq!(registry.get("m-x").unwrap().label, LABEL_LOCAL);
        // Changing the name mid-session does not escape the pause either.
        let renamed = tag("m-x", "mcp", Some("claude-code")).sanitize().unwrap();
        assert_eq!(
            registry.admit(&renamed, &navigate(), 4).unwrap_err().code,
            "CONNECTION_PAUSED"
        );
        assert_eq!(registry.get("m-x").unwrap().label, "claude-code");
    }

    #[test]
    fn s042b_c04_registry_is_bounded_and_keeps_paused_and_revoked_longest() {
        let mut registry = ConnectionRegistry::default();
        let first = tag("keep-paused", "mcp", None).sanitize().unwrap();
        registry.admit(&first, &status(), 0).unwrap();
        registry.set_state("keep-paused", "pause", 0).unwrap();
        for i in 0..(MAX_CONNECTIONS + 5) {
            let client = tag(&format!("c{i}"), "cli", None).sanitize().unwrap();
            registry.admit(&client, &status(), 10 + i as u64).unwrap();
        }
        assert_eq!(registry.connections().len(), MAX_CONNECTIONS);
        assert_eq!(registry.state("keep-paused"), Some(ConnectionState::Paused));
        assert!(registry.get("c0").is_none());
        assert!(registry.get(&format!("c{}", MAX_CONNECTIONS + 4)).is_some());
        // Most recently seen first.
        assert_eq!(
            registry.connections()[0].id,
            format!("c{}", MAX_CONNECTIONS + 4)
        );
    }

    #[test]
    fn s042b_c04_space_actor_follows_mutations_and_connections_remember_spaces() {
        let mut registry = ConnectionRegistry::default();
        let a = tag("m-a", "mcp", Some("claude-code")).sanitize().unwrap();
        let pa = provenance(ActivitySource::Socket, Some(&a));
        registry.admit(&a, &navigate(), 1).unwrap();
        registry.note_space("s1", &pa, true, 1);
        assert_eq!(
            registry.actor("s1").unwrap().provenance.client,
            "claude-code"
        );
        // A read does not take the space over.
        let user = provenance(ActivitySource::Ui, None);
        registry.note_space("s1", &user, false, 2);
        assert_eq!(
            registry.actor("s1").unwrap().provenance.client,
            "claude-code"
        );
        registry.note_space("s1", &user, true, 3);
        let actor = registry.actor("s1").unwrap();
        assert_eq!(
            (actor.provenance.client.as_str(), actor.at_ms),
            (LABEL_USER, 3)
        );
        for i in 0..(MAX_CONNECTION_SPACES + 2) {
            registry.note_space(&format!("x{i}"), &pa, false, 4);
        }
        registry.note_space("x0", &pa, false, 5);
        let spaces = &registry.get("m-a").unwrap().spaces;
        assert_eq!(spaces.len(), MAX_CONNECTION_SPACES);
        assert_eq!(spaces.last().map(String::as_str), Some("x0"));
        registry.forget_space("s1");
        assert!(registry.actor("s1").is_none());
    }

    #[test]
    fn s042b_c04_connections_query_validates_and_lists() {
        let ok = |v: Value| {
            serde_json::from_value::<ConnectionsQuery>(v)
                .unwrap()
                .validate()
        };
        assert!(ok(json!({})).is_ok());
        assert!(ok(json!({"action":"list"})).is_ok());
        assert!(ok(json!({"action":"pause","connection":"m-1"})).is_ok());
        assert_eq!(
            ok(json!({"action":"pause"})).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            ok(json!({"action":"list","connection":"m-1"}))
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            ok(json!({"action":"kick","connection":"m"}))
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        let mut registry = ConnectionRegistry::default();
        let a = tag("m-a", "mcp", Some("claude-code")).sanitize().unwrap();
        registry.admit(&a, &navigate(), 1).unwrap();
        let list = registry
            .execute(&serde_json::from_value(json!({})).unwrap(), 2)
            .unwrap();
        let first = &list["connections"][0];
        assert_eq!(first["id"], "m-a");
        assert_eq!(first["client"], "claude-code");
        assert_eq!(first["via"], "mcp");
        assert_eq!(first["state"], "active");
        assert_eq!(
            list["authority"],
            "attribution only; leases are the only authorization"
        );
        let paused = registry
            .execute(
                &serde_json::from_value(json!({"action":"pause","connection":"m-a"})).unwrap(),
                3,
            )
            .unwrap();
        assert_eq!(paused["connection"]["state"], "paused");
        assert_eq!(paused["connection"]["changedAt"], 3);
    }
}
