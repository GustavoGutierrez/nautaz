//! Host decorator around any [`BrowserEngine`]: F47 disk quotas before artifact
//! writes and F42/F43 host facts in `capabilities` (display mode, quotas).
//!
//! It wraps the engine instead of living inside it, so every transport (stdin,
//! socket, desktop) gets the same checks and the CEF adapter stays unchanged.

use crate::BrowserEngine;
use crate::engine::{ScrollFollow, SyncSample};
use crate::groups::GroupHost;
use crate::retention::{
    Category, Layout, QuotaPolicy, Usage, check_quota, record_budget, scan_layout,
};
use nautaz_protocol::{
    ActivityLog, ActivityQuery, ActivitySource, Assertion, ClientTag, Command, CommandError,
    ConnectionRegistry, DEFAULT_RECORD_MAX_BYTES, GroupMember, GroupRegistry, GroupRequest,
    MAX_ACTIVITY_LIMIT, MAX_SPACES, PlanStep, PresetSet, ProfileClaims, Provenance, ScrollApply,
    ScrollDiscard, SpaceActor, check_group_capacity, group_capability, is_mutation, monotonic_ms,
    resolve_members,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The artifact category a command may write to disk, and the bytes it reserves.
pub fn artifact_write(command: &Command) -> Option<(Category, u64)> {
    match command {
        Command::Screenshot { .. } => Some((Category::Screenshots, 0)),
        Command::Act { include, .. } if include.screenshot => Some((Category::Screenshots, 0)),
        Command::Record {
            action, max_bytes, ..
        } if action == "start" => Some((
            Category::Recordings,
            max_bytes.unwrap_or(DEFAULT_RECORD_MAX_BYTES),
        )),
        Command::Evidence {
            action,
            capture_frames,
            ..
        } if action == "export" || (action == "start" && *capture_frames) => {
            Some((Category::Evidence, 0))
        }
        Command::Pdf(_) => Some((Category::Pdf, 0)),
        // Spec 032: HAR exports and finished traces have their own folders and quotas.
        Command::Har(_) => Some((Category::Har, 0)),
        Command::Trace(query) if query.action == "stop" => Some((Category::Traces, 0)),
        // Spec 051: a heap snapshot is written to its own folder and quota.
        Command::Heap(query) if query.action == nautaz_protocol::HeapAction::Snapshot => {
            Some((Category::Heap, 0))
        }
        // Spec 023: a visual assertion writes its baseline or the actual/diff PNGs.
        Command::Expect(query) if matches!(query.assertion, Assertion::Screenshot { .. }) => {
            Some((Category::Screenshots, 0))
        }
        Command::Plan { steps, .. } => {
            // Every artifact category counts towards the global quota; report the first.
            if steps.iter().any(|step| {
                matches!(step, PlanStep::Screenshot { .. })
                    || matches!(step, PlanStep::Expect(query)
                        if matches!(query.assertion, Assertion::Screenshot { .. }))
            }) {
                Some((Category::Screenshots, 0))
            } else if steps.iter().any(|step| matches!(step, PlanStep::Pdf(_))) {
                Some((Category::Pdf, 0))
            } else {
                None
            }
        }
        _ => None,
    }
}

pub struct HostEngine<E> {
    inner: E,
    quotas: QuotaPolicy,
    artifacts: PathBuf,
    /// Extra `capabilities` fields (for example `display`).
    facts: serde_json::Map<String, Value>,
    /// Spec 014: commands answered and page events per space (`activity`).
    activity: ActivityLog,
    /// Spec 019: measure and answer `artifacts` with the process folders
    /// (`artifact_dirs`) instead of the preconfigured layout under `artifacts`.
    live_dirs: bool,
    /// Spec 043-A: review groups, viewport presets and the sync clock.
    groups: GroupHost,
    /// Spec 042-B: tagged connections and the last actor of each space. Shared with the
    /// desktop (chips, «Agentes» section, side-lane admission).
    connections: Arc<Mutex<ConnectionRegistry>>,
    /// Spec 042-B: QA profiles open in this process (one space each) and their locks.
    profile_claims: ProfileClaims,
    open_profiles: HashMap<String, crate::qa_profiles::OpenProfile>,
    qa_store: Option<crate::qa_profiles::QaStore>,
    browser_root: Option<PathBuf>,
    /// Spec 042-B: `shutdown` or `close_all` ran; open QA profiles are saved once closed.
    shutting_down: bool,
    /// Spec 053: handoffs of the open spaces. Shared with the window, which takes and
    /// returns control on it even while a command task holds the host.
    handoffs: Arc<Mutex<nautaz_protocol::HandoffBoard>>,
    /// Spec 053 (N01): names of the open spaces.
    names: nautaz_protocol::SpaceNames,
    /// Spec 053 (H04): `cancel` generations, so a handoff wait stops on `cancel`.
    cancel: Option<Arc<crate::cancel::CancelRegistry>>,
    /// Spec 053 (H04): handoff waits parked by the transports, by ticket.
    parked: BTreeMap<u64, handoff::ParkedWait>,
    next_parked: u64,
    /// Spec 056 (M16): commands running in other processes, by ticket: the engine's ticket.
    apart: BTreeMap<u64, (u64, ApartCommand)>,
    /// Spec 053 (D3): handoff waits running per space (a waiting agent keeps its request).
    waiting: BTreeMap<String, usize>,
    last_lease_check_ms: u64,
}

#[path = "host_handoff.rs"]
mod handoff;

/// A command the engine is running, with what the host needs once it answers.
struct RunningCommand {
    method: String,
    space: Option<String>,
    mutation: bool,
    profile: Option<String>,
    started: std::time::Instant,
    reached_engine: bool,
    plan_steps: Option<usize>,
    flight: Option<u64>,
    source: ActivitySource,
    provenance: Provenance,
}

/// Spec 056 (M16): a command running in the process of another engine.
struct ApartCommand {
    running: RunningCommand,
    /// Name the space gets when it opens.
    name: Option<String>,
}

/// Wire method and target space of a command (`navigate` + `params.space`).
fn method_and_space(command: &Command) -> (String, Option<String>) {
    let value = serde_json::to_value(command).unwrap_or_default();
    let method = value["method"].as_str().unwrap_or("unknown").to_owned();
    let space = value["params"]["space"].as_str().map(str::to_owned);
    (method, space)
}

impl<E: BrowserEngine> HostEngine<E> {
    pub fn new(inner: E, quotas: QuotaPolicy, artifacts: PathBuf) -> Self {
        Self {
            inner,
            quotas,
            artifacts,
            facts: serde_json::Map::new(),
            activity: ActivityLog::default(),
            live_dirs: false,
            groups: GroupHost::default(),
            connections: Arc::new(Mutex::new(ConnectionRegistry::default())),
            profile_claims: ProfileClaims::default(),
            open_profiles: HashMap::new(),
            qa_store: None,
            browser_root: None,
            shutting_down: false,
            handoffs: Arc::new(Mutex::new(nautaz_protocol::HandoffBoard::default())),
            names: nautaz_protocol::SpaceNames::default(),
            cancel: None,
            parked: BTreeMap::new(),
            next_parked: 0,
            apart: BTreeMap::new(),
            waiting: BTreeMap::new(),
            last_lease_check_ms: 0,
        }
    }

    /// Spec 043-A: load the user's saved viewport presets and persist edits next to
    /// `artifacts.json`. Without it the presets are the defaults, kept in memory.
    pub fn with_saved_presets(mut self) -> Self {
        let registry = std::mem::take(&mut self.groups.registry);
        self.groups = GroupHost::with_saved_presets();
        self.groups.registry = registry;
        self
    }

    /// Spec 058 (C6): starts with the agents the person paused or revoked in an earlier run
    /// and keeps the next changes in `<config>/agent-stops.json`.
    pub fn with_saved_stops(self) -> Self {
        match crate::agent_stops::stops_path(&|name| std::env::var_os(name)) {
            Some(path) => self.with_stops_file(path),
            None => self,
        }
    }

    /// Spec 058 (C6): the same, in `path` (tests and custom setups).
    pub fn with_stops_file(self, path: PathBuf) -> Self {
        let (saved, saver) = crate::agent_stops::open(path);
        self.connections
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .restore(saved, saver);
        self
    }

    /// Spec 043-A: persist preset edits to `path` (tests and custom setups).
    pub fn with_presets_file(mut self, path: PathBuf) -> Self {
        let (presets, _) = crate::groups::load_presets(&path);
        self.groups.presets = presets;
        self.groups.presets_path = Some(path);
        self
    }

    /// Spec 043-A: the review groups (the desktop draws them).
    pub fn groups(&self) -> &GroupRegistry {
        &self.groups.registry
    }

    /// Spec 043-A: the effective viewport presets.
    pub fn presets(&self) -> &PresetSet {
        &self.groups.presets
    }

    /// Spec 043-A: drop group members that are no longer open (the desktop closes spaces
    /// on the engine directly).
    pub fn retain_group_spaces(&mut self, live: &[String]) {
        let gone: Vec<String> = self
            .groups
            .registry
            .groups()
            .iter()
            .flat_map(|group| group.spaces())
            .filter(|space| !live.contains(space))
            .collect();
        for space in gone {
            self.groups.registry.remove_space(&space);
        }
    }

    /// Spec 042-B: use this QA profile store instead of the user's default one.
    pub fn with_qa_store(mut self, store: crate::qa_profiles::QaStore) -> Self {
        self.qa_store = Some(store);
        self
    }

    /// Spec 042-B: the browser root the QA profile links live in (default: the one the
    /// engine bootstrap set, `qa_profiles::browser_root`).
    pub fn with_browser_root(mut self, root: PathBuf) -> Self {
        self.browser_root = Some(root);
        self
    }

    /// Spec 042-B: the connection registry (shared with the desktop).
    pub fn connections_handle(&self) -> Arc<Mutex<ConnectionRegistry>> {
        self.connections.clone()
    }

    /// Spec 042-B: who last changed `space` (a copy; `None` before any mutation).
    pub fn space_actor(&self, space: &str) -> Option<SpaceActor> {
        self.connections.lock().ok()?.actor(space).cloned()
    }

    /// Spec 042-B: the QA profile a live space was opened on.
    pub fn space_profile(&self, space: &str) -> Option<&str> {
        self.profile_claims.profile_of(space)
    }

    fn qa_store(&self) -> Result<crate::qa_profiles::QaStore, CommandError> {
        match &self.qa_store {
            Some(store) => Ok(store.clone()),
            None => crate::qa_profiles::default_store(),
        }
    }

    fn open_here(&self) -> Vec<(String, String)> {
        self.open_profiles
            .keys()
            .filter_map(|name| Some((name.clone(), self.profile_claims.holder(name)?.to_owned())))
            .collect()
    }

    /// Opens the QA profile of a `space.create` before the engine sees it: in use here or
    /// by another process → `PROFILE_BUSY`, without reaching the engine.
    fn open_profile(&mut self, name: &str) -> Result<(), CommandError> {
        if let Some(holder) = self.profile_claims.holder(name) {
            return Err(nautaz_protocol::profile_busy(
                name,
                &format!("space {holder}"),
            ));
        }
        let root = self
            .browser_root
            .clone()
            .or_else(|| crate::qa_profiles::browser_root().map(PathBuf::from))
            .ok_or_else(|| {
                CommandError::new(
                    "PROFILE_UNAVAILABLE",
                    "QA profiles need the browser engine (build with cef-engine)",
                )
            })?;
        let open = self
            .qa_store()?
            .open(name, &root, nautaz_protocol::unix_time_ms())?;
        self.open_profiles.insert(name.to_owned(), open);
        Ok(())
    }

    /// Frees the QA profile of a closed space (its lock goes with it).
    fn close_profile(&mut self, space: &str) {
        if let Some(name) = self.profile_claims.release_space(space) {
            self.open_profiles.remove(&name);
        }
    }

    /// Spec 019: use the process folders (`artifact_dirs`) for quotas, `capabilities` and
    /// the `artifacts` command. Without it the layout under `artifacts` is measured and
    /// `artifacts` is answered by the same process registry.
    pub fn with_live_dirs(mut self) -> Self {
        self.live_dirs = true;
        self
    }

    fn layout(&self) -> Layout {
        if self.live_dirs {
            crate::artifact_dirs::layout()
        } else {
            Layout::under(&self.artifacts)
        }
    }

    pub fn with_fact(mut self, key: &str, value: Value) -> Self {
        self.facts.insert(key.to_string(), value);
        self
    }

    /// Merges the fields of `fields` (an object) into the object fact `key`, creating it
    /// when missing or not an object. Spec 013: the desktop adds the monitor facts to
    /// `window` once it knows them.
    pub fn merge_fact(&mut self, key: &str, fields: Value) {
        let Value::Object(fields) = fields else {
            return;
        };
        let entry = self
            .facts
            .entry(key.to_string())
            .or_insert_with(|| Value::Object(serde_json::Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(serde_json::Map::new());
        }
        if let Some(object) = entry.as_object_mut() {
            object.extend(fields);
        }
    }

    pub fn inner(&self) -> &E {
        &self.inner
    }

    pub fn inner_mut(&mut self) -> &mut E {
        &mut self.inner
    }

    pub fn into_inner(self) -> E {
        self.inner
    }

    fn usage(&self) -> Usage {
        Usage::of(&scan_layout(&self.layout()))
    }

    /// Spec 014: the activity log (the desktop inspector reads it).
    pub fn activity_log(&self) -> &ActivityLog {
        &self.activity
    }

    /// Spec 014: `activity` result for `space` after harvesting its latest page events.
    pub fn activity(&mut self, space: &str, query: &ActivityQuery) -> Result<Value, CommandError> {
        self.harvest(space)?;
        Ok(self.activity.query(space, query))
    }

    /// Spec 014: typed entries for the desktop inspector (same source as `activity`).
    pub fn activity_entries(
        &mut self,
        space: &str,
        query: &ActivityQuery,
    ) -> Result<(Vec<nautaz_protocol::ActivityEntry>, bool), CommandError> {
        self.harvest(space)?;
        Ok(self.activity.entries(space, query))
    }

    /// Harvests the page events of `space`; an unknown space drops its log.
    fn harvest(&mut self, space: &str) -> Result<(), CommandError> {
        match self.inner.observe_status(space) {
            Ok(status) => {
                self.activity.harvest(
                    space,
                    &status,
                    nautaz_protocol::monotonic_ms(),
                    nautaz_protocol::unix_time_ms(),
                );
                Ok(())
            }
            Err(error) => {
                self.activity.remove(space);
                Err(error)
            }
        }
    }

    /// Spec 014: records a command the caller ran on the engine itself (the desktop's own
    /// layout actions go through `Engine::execute_user`).
    pub fn record_external(
        &mut self,
        space: &str,
        method: &str,
        source: ActivitySource,
        result: &Result<Value, CommandError>,
        duration_ms: f64,
    ) {
        // The window's own actions (layout, input of the manual control) change the space.
        let provenance = nautaz_protocol::provenance(source, None);
        let mutation = source == ActivitySource::Ui && method != "status";
        self.record(
            space,
            method,
            source,
            &provenance,
            mutation,
            result,
            duration_ms,
            true,
        );
    }

    /// Spec 042-B: [`Self::record_external`] for a tagged socket request the desktop ran in
    /// its side lane (cloned page handles, never the host).
    pub fn record_external_tagged(
        &mut self,
        space: &str,
        command: &Command,
        client: Option<&ClientTag>,
        result: &Result<Value, CommandError>,
        duration_ms: f64,
    ) {
        let client = client.and_then(|tag| tag.sanitize().ok());
        let provenance = nautaz_protocol::provenance(ActivitySource::Socket, client.as_ref());
        let (method, _) = method_and_space(command);
        self.record(
            space,
            &method,
            ActivitySource::Socket,
            &provenance,
            is_mutation(command),
            result,
            duration_ms,
            true,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        space: &str,
        method: &str,
        source: ActivitySource,
        provenance: &Provenance,
        mutation: bool,
        result: &Result<Value, CommandError>,
        duration_ms: f64,
        reached_engine: bool,
    ) {
        let code = result.as_ref().err().map(|e| e.code.as_str());
        let now = nautaz_protocol::unix_time_ms();
        self.activity.record_command_from(
            space,
            now,
            source,
            provenance,
            method,
            result.is_ok(),
            code,
            duration_ms,
        );
        // Spec 052 (C13): which credential, where and with what result (never a value).
        if method == "login" {
            self.activity.record_login(space, now, result);
        }
        if method == "space.close" && result.is_ok() {
            self.activity.remove(space);
            if let Ok(mut connections) = self.connections.lock() {
                connections.forget_space(space);
            }
            self.close_profile(space);
        } else {
            if let Ok(mut connections) = self.connections.lock() {
                connections.note_space(space, provenance, mutation && result.is_ok(), now);
            }
            if reached_engine {
                let _ = self.harvest(space);
            }
        }
    }

    /// The quota check, before the engine sees a disk writer. Spec 019: a `record start`
    /// without `maxBytes` gets the default size lowered to what is left of the quotas.
    fn check(&self, command: &mut Command) -> Result<(), CommandError> {
        if let Command::Record {
            action, max_bytes, ..
        } = command
            && action == "start"
        {
            if let Some(budget) = record_budget(&self.quotas, &self.usage(), *max_bytes)? {
                *max_bytes = Some(budget);
            }
            return Ok(());
        }
        if let Some((category, reserve)) = artifact_write(command) {
            check_quota(&self.quotas, &self.usage(), category, reserve)?;
        }
        Ok(())
    }

    /// Spec 057 (N04): without an engine, a command that needs one is refused before the
    /// host opens a profile, resolves a name or parks a wait. The connection is admitted
    /// first: it stays visible in `connections` and a revoked one keeps its own error.
    fn engine_gate(
        &mut self,
        command: &Command,
        client: Option<&nautaz_protocol::Client>,
        source: ActivitySource,
        provenance: &Provenance,
    ) -> Result<(), CommandError> {
        if self.inner.browser_available() || !nautaz_protocol::needs_engine(command) {
            return Ok(());
        }
        command.validate()?;
        self.admit(client, command, source, provenance)?;
        Err(nautaz_protocol::engine_not_installed_for(command))
    }

    fn execute_checked(&mut self, command: Command) -> Result<Value, CommandError> {
        let capabilities = matches!(command, Command::Capabilities);
        let browser = self.inner.browser_available();
        let mut result = self.inner.execute(command)?;
        if capabilities && let Some(object) = result.as_object_mut() {
            for (key, value) in &self.facts {
                object.insert(key.clone(), value.clone());
            }
            object.insert(
                "artifacts".into(),
                json!({
                    "dir": self.artifacts.display().to_string(),
                    "quotas": self.quotas.to_json(),
                    "usage": self.usage().to_json(),
                    "retention": {"mode": "opt-in", "command": "nautaz artifacts prune", "inUseGuardMs": crate::retention::IN_USE_GUARD.as_millis() as u64},
                    "quotaError": "QUOTA_EXCEEDED",
                    // Spec 019: effective folder per kind and the `artifacts` command.
                    "folders": if self.live_dirs { crate::artifact_dirs::view() } else { Value::Null },
                    "command": "artifacts",
                    "actions": ["dirs", "setDirs", "reset", "setDefaults", "uploadLimits", "setUploadLimits"],
                }),
            );
            // Without an engine the list is already complete ([`crate::no_engine`]):
            // `activity` and `handoff` need a space.
            if browser
                && let Some(commands) = object.get_mut("commands").and_then(Value::as_array_mut)
            {
                commands.push(json!("activity"));
                commands.push(json!("artifacts"));
                commands.push(json!("group"));
                commands.push(json!("connections"));
                commands.push(json!("profiles"));
                commands.push(json!("handoff"));
            }
            object.insert(
                "handoff".into(),
                nautaz_protocol::handoff_capability(self.window_present()),
            );
            object.insert(
                "spaceNames".into(),
                nautaz_protocol::space_names_capability(),
            );
            object.insert("activity".into(), activity_capability());
            object.insert("update".into(), crate::update_notice::capability());
            object.insert("group".into(), group_capability());
            object.insert(
                "connections".into(),
                nautaz_protocol::connections_capability(),
            );
            object.insert(
                "profiles".into(),
                json!({
                    "command": "profiles",
                    "actions": nautaz_protocol::PROFILE_ACTIONS,
                    "assign": "space.create {profile}",
                    // Over MCP: `workspace profiles` lists, `workspace create {profile}`
                    // opens one; creating and deleting stay with the user.
                    "mcp": ["list"],
                    "max": nautaz_protocol::MAX_QA_PROFILES,
                    "nameRule": "[a-z0-9][a-z0-9_-]{0,39}",
                    "oneSpaceAtATime": "PROFILE_BUSY",
                    "persistent": true,
                    "env": crate::qa_profiles::ENV_QA_PROFILES_DIR,
                    "available": self.browser_root.is_some() || crate::qa_profiles::browser_root().is_some(),
                }),
            );
        }
        Ok(result)
    }
}

/// Spec 014: `capabilities.activity`.
pub fn activity_capability() -> Value {
    json!({
        "kinds": nautaz_protocol::ACTIVITY_KINDS,
        "sources": ["socket", "stdin", "ui", "group"],
        // Spec 042-B: every command entry says who sent it; `from` filters by it. A member
        // command of a `group` request keeps the request's client; the group's own sync
        // is `client:"group"`, `via:"group"`.
        "provenance": ["client", "via", "connection"],
        "via": ["mcp", "cli", "gherkin", "socket", "stdin", "ui", "group"],
        "from": "labels, channels or connection ids",
        "maxCommands": nautaz_protocol::MAX_ACTIVITY_COMMANDS,
        "maxEvents": nautaz_protocol::MAX_ACTIVITY_EVENTS,
        "defaultLimit": nautaz_protocol::DEFAULT_ACTIVITY_LIMIT,
        "maxLimit": MAX_ACTIVITY_LIMIT,
        "cursor": "seq",
        "parameters": false,
        "unrecorded": ["activity", "cancel"],
    })
}

/// A command built from its wire shape (the host only builds valid ones).
fn wire(value: Value) -> Command {
    serde_json::from_value(value).expect("host-built command")
}

fn member_outcome(space: &str, result: &Result<Value, CommandError>) -> Value {
    match result {
        Ok(value) => json!({
            "space": space,
            "ok": true,
            "navigationId": value.get("navigationId").cloned().unwrap_or(Value::Null),
        }),
        Err(error) => json!({
            "space": space,
            "ok": false,
            "error": {"code": error.code, "message": error.message},
        }),
    }
}

fn is_unknown_space(error: &CommandError) -> bool {
    error.code == "UNKNOWN_SPACE" || error.message.contains("Unknown space")
}

impl<E: BrowserEngine> HostEngine<E> {
    /// Spec 043-A: `group`. Every member command goes through [`Self::execute_plain`], so it
    /// is checked and recorded like any other command but never re-propagated. Spec 042-B:
    /// the members carry the provenance of the request (its client, if tagged); creating and
    /// closing keep the request's source, navigations are recorded with source `group`.
    fn execute_group(
        &mut self,
        request: GroupRequest,
        source: ActivitySource,
        provenance: &Provenance,
    ) -> Result<Value, CommandError> {
        match request {
            GroupRequest::Create {
                presets,
                url,
                name,
                sync,
            } => {
                let specs = resolve_members(&presets, &self.groups.presets)?;
                // R01: refuse what does not fit before creating any space.
                let open = self
                    .inner
                    .execute(Command::List)?
                    .as_array()
                    .map_or(0, Vec::len);
                check_group_capacity(open, specs.len(), MAX_SPACES)?;
                let mut members: Vec<GroupMember> = Vec::with_capacity(specs.len());
                for spec in specs {
                    let created = self.execute_plain(
                        wire(json!({"method": "space.create", "params": {"viewport": {
                            "width": spec.values.width, "height": spec.values.height}}})),
                        source,
                        provenance,
                    );
                    let space = match created {
                        Ok(value) => value
                            .get("space")
                            .or_else(|| value.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        Err(error) => {
                            return Err(self.rollback(members, error, source, provenance));
                        }
                    };
                    let emulated = self.execute_plain(
                        wire(json!({"method": "emulation", "params": {
                            "space": space, "dpr": spec.values.dpr, "touch": spec.values.touch}})),
                        source,
                        provenance,
                    );
                    members.push(GroupMember { space, spec });
                    if let Err(error) = emulated {
                        return Err(self.rollback(members, error, source, provenance));
                    }
                }
                let id = self.groups.registry.create(members, name, sync)?.id.clone();
                let mut result = json!({});
                if let Some(url) = url {
                    result["navigation"] =
                        json!(self.navigate_members(&id, &url, &BTreeMap::new(), None, provenance));
                }
                result["group"] = self.group_view(&id)?;
                Ok(result)
            }
            GroupRequest::List => Ok(json!({
                "groups": self.groups.registry.groups().iter().map(|g| g.view()).collect::<Vec<_>>(),
                "presets": self.groups.presets.view(),
            })),
            GroupRequest::Status { group } => {
                let view = self.group_view(&group)?;
                let spaces = self
                    .groups
                    .registry
                    .get(&group)
                    .map(|g| g.spaces())
                    .unwrap_or_default();
                let mut members = Vec::new();
                for space in spaces {
                    let status = self.inner.observe_status(&space);
                    members.push(match status {
                        Ok(status) => json!({
                            "space": space,
                            "url": status["url"],
                            "title": status["title"],
                            "phase": status["phase"],
                            "navigationId": status["navigationId"],
                            "viewport": status["viewport"],
                            "dpr": status["emulation"]["dpr"],
                            "touch": status["emulation"]["touch"],
                            "leaseOwner": status["leaseOwner"],
                        }),
                        Err(error) => json!({"space": space, "error": {"code": error.code, "message": error.message}}),
                    });
                }
                Ok(json!({"group": view, "members": members}))
            }
            GroupRequest::Update {
                group,
                leader,
                name,
            } => {
                if let Some(leader) = leader {
                    self.groups.registry.set_leader(&group, &leader)?;
                }
                if let Some(name) = name {
                    self.groups.registry.set_name(&group, &name)?;
                }
                Ok(json!({"group": self.group_view(&group)?}))
            }
            GroupRequest::Sync {
                group,
                scroll,
                navigation,
            } => {
                self.groups.registry.set_sync(&group, scroll, navigation)?;
                Ok(json!({"group": self.group_view(&group)?}))
            }
            GroupRequest::Navigate { group, url, leases } => {
                self.group_view(&group)?;
                let members = self.navigate_members(&group, &url, &leases, None, provenance);
                let failed = members.iter().filter(|m| m["ok"] == false).count();
                Ok(json!({
                    "group": self.group_view(&group)?,
                    "members": members,
                    "succeeded": members.len() - failed,
                    "failed": failed,
                }))
            }
            GroupRequest::Dissolve { group, close } => {
                let dissolved = self.groups.registry.dissolve(&group)?;
                let mut result = json!({"dissolved": dissolved.id, "spaces": dissolved.spaces()});
                if close {
                    let closed: Vec<Value> = dissolved
                        .spaces()
                        .iter()
                        .map(|space| {
                            let outcome = self.execute_plain(
                                wire(json!({"method": "space.close", "params": {"space": space}})),
                                source,
                                provenance,
                            );
                            member_outcome(space, &outcome)
                        })
                        .collect();
                    result["closed"] = json!(closed);
                }
                Ok(result)
            }
            GroupRequest::Presets => Ok(json!({"presets": self.groups.presets.view()})),
            GroupRequest::SetPreset { id, preset } => {
                let previous = self.groups.presets.clone();
                self.groups.presets.set(&id, preset)?;
                if let Err(error) = self.groups.persist() {
                    self.groups.presets = previous;
                    return Err(error);
                }
                Ok(json!({"presets": self.groups.presets.view(), "changed": [id]}))
            }
            GroupRequest::ResetPresets { ids } => {
                let previous = self.groups.presets.clone();
                self.groups.presets.reset(&ids)?;
                if let Err(error) = self.groups.persist() {
                    self.groups.presets = previous;
                    return Err(error);
                }
                Ok(json!({"presets": self.groups.presets.view()}))
            }
        }
    }

    fn group_view(&self, group: &str) -> Result<Value, CommandError> {
        self.groups
            .registry
            .get(group)
            .map(|g| g.view())
            .ok_or_else(|| CommandError::new("UNKNOWN_GROUP", format!("unknown group {group:?}")))
    }

    /// Close what a failed `group create` already opened and return the original error.
    fn rollback(
        &mut self,
        members: Vec<GroupMember>,
        error: CommandError,
        source: ActivitySource,
        provenance: &Provenance,
    ) -> CommandError {
        let closed = members.len();
        for member in members {
            let _ = self.execute_plain(
                wire(json!({"method": "space.close", "params": {"space": member.space}})),
                source,
                provenance,
            );
        }
        let mut details = error.details.clone().unwrap_or_else(|| json!({}));
        if details.is_object() {
            details["groupRolledBack"] = json!(closed);
        }
        error.with_details(details)
    }

    /// Navigate the members of `group` (but `skip`), each with its own lease, and report
    /// every outcome. Navigated members stay quiet for the navigation synchronizer. Each one
    /// is recorded with source `group` and the provenance of the request behind it.
    fn navigate_members(
        &mut self,
        group: &str,
        url: &str,
        leases: &BTreeMap<String, String>,
        skip: Option<&str>,
        provenance: &Provenance,
    ) -> Vec<Value> {
        let spaces = self
            .groups
            .registry
            .get(group)
            .map(|g| g.spaces())
            .unwrap_or_default();
        let mut outcomes = Vec::new();
        for space in spaces {
            if Some(space.as_str()) == skip {
                continue;
            }
            let mut params = json!({"space": space, "url": url});
            if let Some(lease) = leases.get(&space) {
                params["lease"] = json!(lease);
            }
            let result = self.execute_plain(
                wire(json!({"method": "navigate", "params": params})),
                ActivitySource::Group,
                provenance,
            );
            if let Some(entry) = self.groups.registry.get_mut(group) {
                entry.note_navigated(&space, monotonic_ms());
                if result.is_ok() {
                    entry.navigation_stats.succeeded += 1;
                } else {
                    entry.navigation_stats.failed += 1;
                    entry.release_quiet(&space);
                }
            }
            outcomes.push(member_outcome(&space, &result));
        }
        outcomes
    }

    /// Spec 043-A: one poll of every synced group (navigation first, then scroll). No
    /// request is behind it: its navigations are `client:"group"`, `via:"group"`.
    fn sync_groups(&mut self) {
        if !self.groups.poll_due(std::time::Instant::now()) {
            return;
        }
        let provenance = nautaz_protocol::provenance(ActivitySource::Group, None);
        let ids: Vec<String> = self
            .groups
            .registry
            .groups()
            .iter()
            .filter(|g| g.sync.scroll || g.sync.navigation)
            .map(|g| g.id.clone())
            .collect();
        for id in ids {
            let Some(group) = self.groups.registry.get(&id) else {
                continue;
            };
            let (spaces, scroll, navigation) =
                (group.spaces(), group.sync.scroll, group.sync.navigation);
            let mut samples: Vec<(String, SyncSample)> = Vec::new();
            for space in spaces {
                match self.inner.sync_sample(&space, scroll) {
                    Ok(sample) => samples.push((space, sample)),
                    Err(error) if is_unknown_space(&error) => {
                        self.groups.registry.remove_space(&space);
                    }
                    Err(_) => {}
                }
            }
            if navigation {
                let urls: Vec<(String, u64, String)> = samples
                    .iter()
                    .map(|(space, s)| (space.clone(), s.navigation_id, s.url.clone()))
                    .collect();
                let propagation = self
                    .groups
                    .registry
                    .get_mut(&id)
                    .and_then(|g| g.observe_navigation(&urls, monotonic_ms()));
                if let Some(propagation) = propagation {
                    for target in &propagation.targets {
                        let result = self.execute_plain(
                            wire(json!({"method": "navigate", "params": {"space": target, "url": propagation.url}})),
                            ActivitySource::Group,
                            &provenance,
                        );
                        if let Some(entry) = self.groups.registry.get_mut(&id) {
                            entry.note_navigated(target, monotonic_ms());
                            if result.is_ok() {
                                entry.navigation_stats.succeeded += 1;
                            } else {
                                entry.navigation_stats.failed += 1;
                                entry.release_quiet(target);
                            }
                        }
                    }
                    // A navigation resets the scroll: the next poll takes new baselines.
                    continue;
                }
            }
            if scroll {
                let scrolls: Vec<(String, nautaz_protocol::ScrollSample)> = samples
                    .into_iter()
                    .filter_map(|(space, s)| s.scroll.map(|scroll| (space, scroll)))
                    .collect();
                let Some(decision) = self
                    .groups
                    .registry
                    .get_mut(&id)
                    .map(|g| g.observe_scroll(&scrolls))
                else {
                    continue;
                };
                for apply in decision.applies {
                    self.follow(&id, &apply);
                }
            }
        }
    }

    fn follow(&mut self, group: &str, apply: &ScrollApply) {
        let current = self.groups.registry.get(group).map(|g| g.generation);
        if current != Some(apply.group_generation) {
            if let Some(entry) = self.groups.registry.get_mut(group) {
                entry.scroll_stats.discarded_group += 1;
            }
            return;
        }
        let outcome = self.inner.scroll_follow(apply);
        let Some(entry) = self.groups.registry.get_mut(group) else {
            return;
        };
        match outcome {
            Ok(ScrollFollow::Applied { top, method }) => entry.record_applied(apply, top, method),
            Ok(ScrollFollow::Discarded(ScrollDiscard::NavigationChanged)) => {
                entry.scroll_stats.discarded_navigation += 1
            }
            Ok(ScrollFollow::Discarded(ScrollDiscard::GroupChanged)) => {
                entry.scroll_stats.discarded_group += 1
            }
            Err(error) if error.code.starts_with("LEASE_") => {
                entry.scroll_stats.skipped_leased += 1
            }
            Err(_) => entry.scroll_stats.failed += 1,
        }
    }

    /// What every request goes through before it reaches an engine: the client, names,
    /// admission, a pending handoff and the lent lease.
    fn prepare(
        &mut self,
        command: Command,
        source: ActivitySource,
        client: Option<&ClientTag>,
    ) -> Result<(Command, Provenance), CommandError> {
        // Spec 042-B: a malformed tag is a bad request; a known one is checked (paused,
        // revoked) before anything runs, `group` included. The tag only ever restricts,
        // never grants.
        let client = client.map(ClientTag::sanitize).transpose()?;
        let provenance = nautaz_protocol::provenance(source, client.as_ref());
        self.engine_gate(&command, client.as_ref(), source, &provenance)?;
        // Spec 053 (N03): a `@name` reference becomes the id before admission or leases.
        let command = self.names.resolve_command(command)?;
        let (method, space) = method_and_space(&command);
        if matches!(command, Command::Shutdown) {
            self.shutting_down = true;
        }
        self.admit(client.as_ref(), &command, source, &provenance)?;
        // Spec 053: withdraw requests whose lease ended, then H02: a space waiting for a
        // person refuses what would act on it (`HANDOFF_PENDING`), reads still answer.
        self.refresh_handoffs();
        if let Some(space) = &space {
            self.handoff_guard(space, &command, &method, source, &provenance)?;
        }
        // H07: the person who took control acts under the agent's lease.
        let command = self.lend_lease(command, &provenance)?;
        // Spec 056 (M04): a command its engine lacks is refused before the host acts on it.
        // `space.create` is checked once its name is decided.
        if !matches!(command, Command::Create { .. }) {
            self.inner.admits(&command)?;
        }
        Ok((command, provenance))
    }

    /// Spec 056 (M16): the command goes to the process of its engine and the caller polls for
    /// the answer. `None`: it does not run apart (or only reuses a space), execute it.
    fn park_apart(
        &mut self,
        command: &Command,
        source: ActivitySource,
        client: Option<&ClientTag>,
    ) -> Option<Result<u64, CommandError>> {
        let named = self.names.resolve_command(command.clone()).ok()?;
        if !self.inner.runs_apart(&named) {
            return None;
        }
        let name = match &named {
            // Taken, or reused: answered at once.
            Command::Create {
                name: Some(name), ..
            } if self.names.lookup(name).is_some() => {
                return None;
            }
            Command::Create { name, .. } => name.clone(),
            _ => None,
        };
        Some(self.start_apart(named, name, source, client))
    }

    fn start_apart(
        &mut self,
        command: Command,
        name: Option<String>,
        source: ActivitySource,
        client: Option<&ClientTag>,
    ) -> Result<u64, CommandError> {
        let (mut command, provenance) = self.prepare(command, source, client)?;
        command.validate()?;
        if let Some(name) = &name {
            self.check_opening(name)?;
        }
        let (running, checked) = self.begin_plain(&mut command, source, &provenance)?;
        let parked = match checked {
            Ok(()) => self
                .inner
                .try_park(&command, source, client)
                .unwrap_or_else(|| Err(CommandError::new("INTERNAL", "the command was not taken"))),
            Err(error) => Err(error),
        };
        match parked {
            Ok(ticket) => {
                self.next_parked += 1;
                let apart = ApartCommand { running, name };
                self.apart.insert(self.next_parked, (ticket, apart));
                Ok(self.next_parked)
            }
            Err(error) => Err(self
                .finish_plain(running, Err(error))
                .expect_err("an error stays one")),
        }
    }

    /// A name whose space is still starting is taken, whatever `reuse` says.
    fn check_opening(&self, name: &str) -> Result<(), CommandError> {
        let opening = |(_, apart): &(u64, ApartCommand)| apart.name.as_deref() == Some(name);
        if self.apart.values().any(opening) {
            return Err(CommandError::new(
                "SPACE_NAME_TAKEN",
                format!("a space named {name:?} is still opening"),
            ));
        }
        Ok(())
    }

    fn poll_apart(&mut self, id: u64) -> Option<Result<Value, CommandError>> {
        let ticket = self.apart.get(&id)?.0;
        let result = self.inner.poll_parked(ticket)?;
        let (_, apart) = self.apart.remove(&id)?;
        let mut result = self.finish_plain(apart.running, result);
        if let (Some(name), Ok(value)) = (apart.name, &mut result)
            && let Some(space) = value["space"].as_str().map(str::to_owned)
        {
            self.names.assign(&name, &space);
            value["name"] = json!(name);
            value["reused"] = json!(false);
        }
        Some(result)
    }

    /// The command path without group hooks: QA profile, quota, engine, activity (with the
    /// provenance of the request, already admitted).
    fn execute_plain(
        &mut self,
        mut command: Command,
        source: ActivitySource,
        provenance: &Provenance,
    ) -> Result<Value, CommandError> {
        let (running, checked) = self.begin_plain(&mut command, source, provenance)?;
        let result = checked.and_then(|()| self.execute_checked(command));
        self.finish_plain(running, result)
    }

    /// What the host does before the engine runs a command. The second result is the quota:
    /// a refusal still goes through [`Self::finish_plain`].
    fn begin_plain(
        &mut self,
        command: &mut Command,
        source: ActivitySource,
        provenance: &Provenance,
    ) -> Result<(RunningCommand, Result<(), CommandError>), CommandError> {
        // Spec 056 (M04/M06): the engine of the space, before any side effect of ours.
        self.inner.admits(command)?;
        let (method, space) = method_and_space(command);
        let mutation = is_mutation(command);
        // Spec 042-B: a `space.create {profile}` opens the profile before the engine sees
        // it (in use → `PROFILE_BUSY`, nothing created).
        let profile = match command {
            Command::Create {
                profile: Some(name),
                ..
            } => {
                let name = name.clone();
                command.validate()?;
                self.open_profile(&name)?;
                Some(name)
            }
            _ => None,
        };
        let started = std::time::Instant::now();
        let checked = self.check(command);
        let reached_engine = checked.is_ok();
        // Spec 042-B: a mutation of a tagged connection is in flight until it ends; if the
        // person pauses or revokes the connection meanwhile, it still ends (never
        // interrupted) and the registry keeps what it applied, for the window to show.
        let plan_steps = match command {
            Command::Plan { steps, .. } => Some(steps.len()),
            _ => None,
        };
        let flight = match (&provenance.connection, mutation && reached_engine) {
            (Some(id), true) => self.connections.lock().ok().and_then(|mut registry| {
                registry.begin(
                    id,
                    &method,
                    space.as_deref(),
                    nautaz_protocol::unix_time_ms(),
                )
            }),
            _ => None,
        };
        let running = RunningCommand {
            method,
            space,
            mutation,
            profile,
            started,
            reached_engine,
            plan_steps,
            flight,
            source,
            provenance: provenance.clone(),
        };
        Ok((running, checked))
    }

    /// What the host does with the answer: connection, QA profile and activity.
    fn finish_plain(
        &mut self,
        running: RunningCommand,
        mut result: Result<Value, CommandError>,
    ) -> Result<Value, CommandError> {
        let RunningCommand {
            method,
            space,
            mutation,
            profile,
            started,
            reached_engine,
            plan_steps,
            flight,
            source,
            provenance,
        } = running;
        if let Some(token) = flight
            && let Ok(mut registry) = self.connections.lock()
        {
            let outcome = nautaz_protocol::applied_outcome(&method, plan_steps, &result);
            registry.finish(token, outcome, nautaz_protocol::unix_time_ms());
        }
        let duration_ms = started.elapsed().as_secs_f64() * 1000.0;
        // `space.create` names its space in the result.
        let space = space.or_else(|| {
            (method == "space.create")
                .then(|| result.as_ref().ok())
                .flatten()
                .and_then(|r| r.get("id").or_else(|| r.get("space")))
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
        if let Some(name) = profile {
            match (&space, result.as_mut()) {
                (Some(space), Ok(value)) => {
                    self.profile_claims.claim(&name, space)?;
                    value["profile"] = json!(name);
                }
                // The engine refused the space: the profile is free again.
                _ => {
                    self.open_profiles.remove(&name);
                }
            }
        }
        if let Some(space) = space {
            self.record(
                &space,
                &method,
                source,
                &provenance,
                mutation,
                &result,
                duration_ms,
                reached_engine,
            );
        }
        result
    }
}

impl<E: BrowserEngine> BrowserEngine for HostEngine<E> {
    fn tick(&mut self) {
        self.inner.tick();
        self.sync_groups();
        // Spec 053 (D3): requests whose lease ended are withdrawn; transitions made on the
        // shared board (the window) reach the activity log and the evidence.
        self.refresh_handoffs();
        // Spec 042-B: once every space is closed (shutdown, SIGTERM, window closed), the
        // QA profiles still open are saved and unlocked before the process exits.
        if self.shutting_down && !self.open_profiles.is_empty() && self.inner.closing_done() {
            self.profile_claims.drain();
            self.open_profiles.clear();
        }
    }

    /// Without a source the command is taken as stdin (the JSONL transports).
    fn execute(&mut self, command: Command) -> Result<Value, CommandError> {
        self.execute_from(command, ActivitySource::Stdin)
    }

    fn execute_from(
        &mut self,
        command: Command,
        source: ActivitySource,
    ) -> Result<Value, CommandError> {
        self.execute_tagged(command, source, None)
    }

    fn execute_tagged(
        &mut self,
        command: Command,
        source: ActivitySource,
        client: Option<&ClientTag>,
    ) -> Result<Value, CommandError> {
        let (command, provenance) = self.prepare(command, source, client)?;
        if let Command::Handoff(query) = &command {
            command.validate()?;
            return self.execute_handoff(query, source, &provenance);
        }
        if nautaz_protocol::handoff_wait_timeout(&command).is_some() {
            return self.wait_handoff_blocking(command, source, &provenance);
        }
        if let Command::Plan { steps, .. } = &command
            && nautaz_protocol::first_handoff_step(steps).is_some()
        {
            command.validate()?;
            return self.execute_plan_handoff(command, source, &provenance);
        }
        if let Command::Create { name: Some(_), .. } = &command {
            command.validate()?;
            return self.execute_named_create(command, source, &provenance);
        }
        if let Command::Activity {
            space,
            limit,
            since,
            kinds,
            from,
        } = &command
        {
            command.validate()?;
            let query =
                ActivityQuery::new(*limit, *since, kinds.clone())?.with_from(from.clone())?;
            return self.activity(space, &query);
        }
        // Spec 019: output folders are host state, never the engine's.
        if let Command::Artifacts(query) = &command {
            return crate::artifact_dirs::execute(query);
        }
        // Spec 042-B: connections and QA profiles are host state too.
        if let Command::Connections(query) = &command {
            command.validate()?;
            return self
                .connections
                .lock()
                .map_err(|_| CommandError::new("INTERNAL", "connection registry poisoned"))?
                .execute(query, nautaz_protocol::unix_time_ms());
        }
        if let Command::Profiles(query) = &command {
            command.validate()?;
            let open = self.open_here();
            return self
                .qa_store()?
                .execute(query, &open, nautaz_protocol::unix_time_ms());
        }
        // Spec 043-A: review groups are host state too.
        if let Command::Group(query) = &command {
            command.validate()?;
            return self.execute_group(query.parse()?, source, &provenance);
        }
        let closed = match &command {
            Command::Close { space, .. } => Some(space.clone()),
            _ => None,
        };
        let status_of = match &command {
            Command::Status { space } => Some(space.clone()),
            _ => None,
        };
        let navigated = match &command {
            Command::Navigate { space, url, .. } => Some((space.clone(), url.clone())),
            _ => None,
        };
        let listing = matches!(command, Command::List);
        let mut result = self.execute_plain(command, source, &provenance);
        if let (Some(space), Ok(_)) = (&closed, &result) {
            // R02: a closed leader promotes the next member; one member left dissolves.
            self.groups.registry.remove_space(space);
            // Spec 053: the name is free again; a pending handoff is withdrawn.
            self.forget_space_handoff(space);
        }
        if let (Some(space), Ok(value)) = (&status_of, &mut result) {
            self.decorate_status(space, value);
        }
        if let (true, Ok(value)) = (listing, &mut result) {
            self.decorate_list(value);
        }
        if let (Some(space), Ok(value)) = (&status_of, &mut result)
            && let Some(group) = self.groups.registry.group_of(space)
            && let Some(object) = value.as_object_mut()
        {
            object.insert(
                "group".into(),
                json!({"id": group.id, "leader": group.leader == *space}),
            );
        }
        if let (Some((space, url)), Ok(value)) = (&navigated, &mut result)
            && let Some(group) = self.groups.registry.group_of(space)
            && group.sync.navigation
        {
            // R02: a URL navigation of a synced member is repeated in the others, each
            // with its own lease check; page input never is.
            let id = group.id.clone();
            if let Some(entry) = self.groups.registry.get_mut(&id) {
                entry.note_navigated(space, monotonic_ms());
            }
            let members =
                self.navigate_members(&id, url, &BTreeMap::new(), Some(space), &provenance);
            if let Some(object) = value.as_object_mut() {
                object.insert("group".into(), json!({"id": id, "members": members}));
            }
        }
        result
    }

    fn observe_status(&mut self, space: &str) -> Result<Value, CommandError> {
        let mut status = self.inner.observe_status(space)?;
        self.decorate_status(space, &mut status);
        Ok(status)
    }

    fn record_handoff_event(&mut self, space: &str, event: Value) {
        self.inner.record_handoff_event(space, event);
    }

    fn try_park(
        &mut self,
        command: &Command,
        source: ActivitySource,
        client: Option<&ClientTag>,
    ) -> Option<Result<u64, CommandError>> {
        if nautaz_protocol::handoff_wait_timeout(command).is_some() {
            return Some(self.park_handoff_wait(command.clone(), source, client));
        }
        self.park_apart(command, source, client)
    }

    fn poll_parked(&mut self, id: u64) -> Option<Result<Value, CommandError>> {
        if self.apart.contains_key(&id) {
            return self.poll_apart(id);
        }
        self.poll_parked_wait(id)
    }

    fn drop_parked(&mut self) -> Vec<(u64, CommandError)> {
        self.inner.drop_parked();
        let stopped = || CommandError::new("CANCELLED", "Nautaz is shutting down");
        let mut dropped = self.drop_parked_waits();
        for (id, (_, apart)) in std::mem::take(&mut self.apart) {
            let _ = self.finish_plain(apart.running, Err(stopped()));
            dropped.push((id, stopped()));
        }
        dropped
    }

    fn sync_sample(&mut self, space: &str, scroll: bool) -> Result<SyncSample, CommandError> {
        self.inner.sync_sample(space, scroll)
    }

    fn scroll_follow(
        &mut self,
        apply: &ScrollApply,
    ) -> Result<crate::engine::ScrollFollow, CommandError> {
        self.inner.scroll_follow(apply)
    }

    fn browser_available(&self) -> bool {
        self.inner.browser_available()
    }

    fn admits(&self, command: &Command) -> Result<(), CommandError> {
        self.inner.admits(command)
    }

    fn runs_apart(&self, command: &Command) -> bool {
        self.inner.runs_apart(command)
    }

    fn close_all(&mut self) {
        self.shutting_down = true;
        self.inner.close_all();
    }

    fn closing_done(&self) -> bool {
        self.inner.closing_done() && (!self.shutting_down || self.open_profiles.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::FakeEngine;

    fn command(value: Value) -> Command {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn f47_artifact_write_classifies_disk_writers() {
        let shot = command(json!({"method":"screenshot","params":{"space":"s"}}));
        assert_eq!(artifact_write(&shot), Some((Category::Screenshots, 0)));
        let rec = command(
            json!({"method":"record","params":{"space":"s","action":"start","maxBytes":1000}}),
        );
        assert_eq!(artifact_write(&rec), Some((Category::Recordings, 1000)));
        let rec = command(json!({"method":"record","params":{"space":"s","action":"start"}}));
        assert_eq!(
            artifact_write(&rec),
            Some((Category::Recordings, DEFAULT_RECORD_MAX_BYTES))
        );
        let stop = command(json!({"method":"record","params":{"space":"s","action":"stop"}}));
        assert_eq!(artifact_write(&stop), None);
        let export = command(json!({"method":"evidence","params":{"space":"s","action":"export"}}));
        assert_eq!(artifact_write(&export), Some((Category::Evidence, 0)));
        let start = command(json!({"method":"evidence","params":{"space":"s","action":"start"}}));
        assert_eq!(artifact_write(&start), None);
        let frames = command(
            json!({"method":"evidence","params":{"space":"s","action":"start","captureFrames":true}}),
        );
        assert_eq!(artifact_write(&frames), Some((Category::Evidence, 0)));
        let status = command(json!({"method":"status","params":{"space":"s"}}));
        assert_eq!(artifact_write(&status), None);
        let pdf = command(json!({"method":"pdf","params":{"space":"s"}}));
        assert_eq!(artifact_write(&pdf), Some((Category::Pdf, 0)));
        let plan_pdf =
            command(json!({"method":"plan","params":{"space":"s","steps":[{"op":"pdf"}]}}));
        assert_eq!(artifact_write(&plan_pdf), Some((Category::Pdf, 0)));
    }

    #[test]
    fn f47_host_engine_refuses_writes_over_quota_without_calling_the_engine() {
        let root = std::env::temp_dir().join(format!("nautaz-host-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.png"), [0u8; 64]).unwrap();
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = calls.clone();
        let fake = FakeEngine::new(move |command| {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            match command {
                Command::Capabilities => {
                    Ok(json!({"product": "fake", "headlessNativeValidated": false}))
                }
                _ => Ok(json!({})),
            }
        });
        let quotas = QuotaPolicy {
            artifacts: 64,
            recordings: 0,
            evidence: 0,
            har: 0,
            traces: 0,
            heap: 0,
        };
        let mut host = HostEngine::new(fake, quotas, root.clone())
            .with_fact("display", json!({"mode": "headless"}))
            .with_fact("headlessNativeValidated", json!(true));
        let error = host
            .execute(command(
                json!({"method":"screenshot","params":{"space":"s"}}),
            ))
            .unwrap_err();
        assert_eq!(error.code, "QUOTA_EXCEEDED");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
        // Non-writing commands still reach the engine.
        assert!(
            host.execute(command(json!({"method":"status","params":{"space":"s"}})))
                .is_ok()
        );
        let caps = host.execute(Command::Capabilities).unwrap();
        assert_eq!(caps["display"]["mode"], "headless");
        assert_eq!(caps["headlessNativeValidated"], true);
        assert_eq!(caps["artifacts"]["usage"]["screenshots"], 64);
        assert_eq!(caps["artifacts"]["quotas"]["artifactsBytes"], 64);
        // Spec 013: the desktop adds fields to an existing fact after launch.
        host.merge_fact("display", json!({"monitor": {"placed": "DP-1"}}));
        host.merge_fact("window", json!({"present": true}));
        let caps = host.execute(Command::Capabilities).unwrap();
        assert_eq!(caps["display"]["mode"], "headless");
        assert_eq!(caps["display"]["monitor"]["placed"], "DP-1");
        assert_eq!(caps["window"]["present"], true);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A fake engine with one space `s1` (`space.create` returns it) whose status carries
    /// a navigation and a dialog event.
    fn activity_host() -> HostEngine<FakeEngine> {
        let open = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let fake = FakeEngine::new(move |command| match command {
            Command::Create { .. } => {
                open.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(json!({"id": "s1"}))
            }
            Command::Close { .. } => {
                open.store(false, std::sync::atomic::Ordering::SeqCst);
                Ok(json!({"closed": true}))
            }
            Command::Status { space }
                if space == "s1" && open.load(std::sync::atomic::Ordering::SeqCst) =>
            {
                Ok(json!({
                    "navigationEvents": [{"atMs": 5, "navigationId": 1, "type": "start", "url": "https://a.test/?token=[redacted]"}],
                    "dialogEvents": [{"timestampMs": 7, "event": "opened", "type": "prompt", "message": "Your PIN?", "url": "https://a.test/", "policy": "manual"}],
                    "dialogEventsDropped": 0
                }))
            }
            Command::Status { .. } => Err(CommandError::new("INVALID_ARGUMENT", "Unknown space")),
            Command::Type { .. } => Err(CommandError::new(
                "NO_FOCUS",
                "nothing focused: typed hunter2",
            )),
            Command::Capabilities => Ok(json!({"commands": ["status"]})),
            _ => Ok(json!({})),
        });
        let root = std::env::temp_dir().join(format!("nautaz-host-{}", uuid::Uuid::new_v4()));
        HostEngine::new(fake, QuotaPolicy::default(), root)
    }

    #[test]
    fn spec014_host_records_commands_with_their_source_and_never_parameters() {
        let mut host = activity_host();
        host.execute_from(
            command(json!({"method":"space.create","params":{}})),
            ActivitySource::Socket,
        )
        .unwrap();
        host.execute_from(
            command(json!({"method":"navigate","params":{"space":"s1","url":"https://a.test/?token=abc"}})),
            ActivitySource::Stdin,
        )
        .unwrap();
        let typed = host.execute_from(
            command(json!({"method":"type","params":{"space":"s1","text":"hunter2"}})),
            ActivitySource::Socket,
        );
        assert_eq!(typed.unwrap_err().code, "NO_FOCUS");
        host.record_external("s1", "layout", ActivitySource::Ui, &Ok(json!({})), 0.5);
        let result = host
            .execute_from(
                command(json!({"method":"activity","params":{"space":"s1"}})),
                ActivitySource::Socket,
            )
            .unwrap();
        let entries = result["entries"].as_array().unwrap();
        let commands: Vec<(&str, &str, bool)> = entries
            .iter()
            .filter(|e| e["kind"] == "command")
            .map(|e| {
                (
                    e["method"].as_str().unwrap(),
                    e["source"].as_str().unwrap(),
                    e["ok"].as_bool().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            commands,
            vec![
                ("space.create", "socket", true),
                ("navigate", "stdin", true),
                ("type", "socket", false),
                ("layout", "ui", true)
            ]
        );
        let typed = entries.iter().find(|e| e["method"] == "type").unwrap();
        assert_eq!(typed["code"], "NO_FOCUS");
        // Events were harvested from status, once, with their own time.
        let kinds: Vec<&str> = entries
            .iter()
            .map(|e| e["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds.iter().filter(|k| **k == "navigation").count(), 1);
        assert_eq!(kinds.iter().filter(|k| **k == "dialog").count(), 1);
        // No parameters, typed text, error message or dialog text anywhere.
        let dumped = result.to_string();
        for secret in ["hunter2", "token=abc", "Your PIN", "nothing focused"] {
            assert!(!dumped.contains(secret), "{secret} leaked: {dumped}");
        }
        // Reading the log is not recorded.
        let again = host
            .execute_from(
                command(json!({"method":"activity","params":{"space":"s1","kinds":["command"]}})),
                ActivitySource::Socket,
            )
            .unwrap();
        assert_eq!(again["entries"].as_array().unwrap().len(), 4);
    }

    fn tag(id: &str, name: &str) -> nautaz_protocol::ClientTag {
        nautaz_protocol::ClientTag {
            id: id.into(),
            kind: "mcp".into(),
            name: Some(name.into()),
            version: Some("1.0".into()),
        }
    }

    /// A fake engine with spaces `s<n>` that counts the commands reaching it and refuses
    /// unleased mutations of a claimed space (like the real engine).
    fn counting_host() -> (
        HostEngine<FakeEngine>,
        std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
    ) {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let log = seen.clone();
        let next = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let claimed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let fake = FakeEngine::new(move |command| {
            log.lock()
                .unwrap()
                .push(serde_json::to_value(command).unwrap());
            match command {
                Command::Create { .. } => {
                    let n = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    Ok(json!({"space": format!("s{n}")}))
                }
                Command::Claim { .. } => {
                    claimed.store(true, std::sync::atomic::Ordering::SeqCst);
                    Ok(json!({"lease": "tok"}))
                }
                Command::Navigate { lease, .. }
                    if claimed.load(std::sync::atomic::Ordering::SeqCst)
                        && lease.as_deref() != Some("tok") =>
                {
                    Err(CommandError::lease_busy("agent-a"))
                }
                Command::Capabilities => Ok(json!({"commands": []})),
                _ => Ok(json!({})),
            }
        });
        let root = std::env::temp_dir().join(format!("nautaz-host-{}", uuid::Uuid::new_v4()));
        (HostEngine::new(fake, QuotaPolicy::default(), root), seen)
    }

    #[test]
    fn s042b_c04_host_reports_a_plan_running_when_its_connection_was_paused() {
        type Registry = std::sync::Arc<std::sync::Mutex<ConnectionRegistry>>;
        let handle: std::sync::Arc<std::sync::OnceLock<Registry>> = Default::default();
        let inner = handle.clone();
        let fake = FakeEngine::new(move |command| match command {
            Command::Create { .. } => Ok(json!({"space": "s1"})),
            Command::Plan { .. } => {
                // The person pauses the connection from the window while the plan runs.
                inner
                    .get()
                    .unwrap()
                    .lock()
                    .unwrap()
                    .set_state("m-a", "pause", 5)
                    .unwrap();
                Ok(json!({"completed": false, "stoppedAt": 1, "failedSteps": 1,
                    "steps": [{"ok": true}, {"ok": false}]}))
            }
            _ => Ok(json!({})),
        });
        let root = std::env::temp_dir().join(format!("nautaz-host-{}", uuid::Uuid::new_v4()));
        let mut host = HostEngine::new(fake, QuotaPolicy::default(), root);
        handle.set(host.connections_handle()).ok().unwrap();
        let a = tag("m-a", "claude-code");
        host.execute_tagged(
            command(json!({"method":"space.create","params":{}})),
            ActivitySource::Socket,
            Some(&a),
        )
        .unwrap();
        let plan = command(json!({"method":"plan","params":{"space":"s1","steps":[
            {"op":"navigate","url":"https://a.test/"},
            {"op":"click","x":10,"y":10},
            {"op":"press","key":"Enter"}]}}));
        // The plan was admitted before the pause: it ends and its result is unchanged.
        let result = host
            .execute_tagged(plan, ActivitySource::Socket, Some(&a))
            .unwrap();
        assert_eq!(result["stoppedAt"], 1);
        let registry = host.connections_handle();
        let registry = registry.lock().unwrap();
        let row = registry.get("m-a").unwrap().to_json();
        assert_eq!(row["state"], "paused");
        assert_eq!(row["inFlight"], json!([]));
        assert_eq!(row["afterPause"]["method"], "plan");
        assert_eq!(row["afterPause"]["applied"], "partial");
        assert_eq!(row["afterPause"]["completedSteps"], 1);
        assert_eq!(row["afterPause"]["totalSteps"], 3);
        assert_eq!(row["afterPause"]["space"], "s1");
    }

    #[test]
    fn c6_a_paused_agent_is_still_paused_in_the_next_host() {
        let dir = std::env::temp_dir().join(format!("nautaz-host-{}", uuid::Uuid::new_v4()));
        let file = dir.join("agent-stops.json");
        let nav = || {
            command(json!({"method":"navigate","params":{"space":"s1","url":"https://a.test/"}}))
        };
        let action = |action: &str, id: &str| {
            command(json!({"method":"connections","params":{"action":action,"connection":id}}))
        };
        let mut host = counting_host().0.with_stops_file(file.clone());
        let agent = tag("m-a", "claude-code");
        host.execute_tagged(nav(), ActivitySource::Socket, Some(&agent))
            .unwrap();
        host.execute_from(action("pause", "m-a"), ActivitySource::Socket)
            .unwrap();
        drop(host);
        let (host, seen) = counting_host();
        let mut host = host.with_stops_file(file);
        let again = tag("m-b", "claude-code");
        for agent in [&agent, &again] {
            let refused = host.execute_tagged(nav(), ActivitySource::Socket, Some(agent));
            assert_eq!(refused.unwrap_err().code, "CONNECTION_PAUSED");
        }
        assert!(seen.lock().unwrap().is_empty());
        host.execute_from(action("resume", "m-b"), ActivitySource::Socket)
            .unwrap();
        host.execute_tagged(nav(), ActivitySource::Socket, Some(&agent))
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn s042b_c04_host_attributes_commands_and_pause_stops_them_before_the_engine() {
        let (mut host, seen) = counting_host();
        let a = tag("m-a", "claude-code");
        let b = tag("m-b", "codex-mcp-client");
        host.execute_tagged(
            command(json!({"method":"space.create","params":{}})),
            ActivitySource::Socket,
            Some(&a),
        )
        .unwrap();
        let nav = || {
            command(json!({"method":"navigate","params":{"space":"s1","url":"https://a.test/"}}))
        };
        host.execute_tagged(nav(), ActivitySource::Socket, Some(&b))
            .unwrap();
        host.execute_from(nav(), ActivitySource::Ui).unwrap();
        host.execute_tagged(
            command(json!({"method":"connections","params":{"action":"pause","connection":"m-a"}})),
            ActivitySource::Socket,
            None,
        )
        .unwrap();
        let before = seen.lock().unwrap().len();
        let refused = host
            .execute_tagged(nav(), ActivitySource::Socket, Some(&a))
            .unwrap_err();
        assert_eq!(refused.code, "CONNECTION_PAUSED");
        // Nothing reached the engine: no side effect.
        assert_eq!(seen.lock().unwrap().len(), before);
        // Reads of a paused connection still run.
        host.execute_tagged(
            command(json!({"method":"status","params":{"space":"s1"}})),
            ActivitySource::Socket,
            Some(&a),
        )
        .unwrap();
        let activity = host
            .execute(command(
                json!({"method":"activity","params":{"space":"s1","kinds":["command"]}}),
            ))
            .unwrap();
        let rows: Vec<(String, String, Value)> = activity["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                (
                    e["method"].as_str().unwrap().to_owned(),
                    e["client"].as_str().unwrap().to_owned(),
                    e["code"].clone(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            vec![
                ("space.create".into(), "claude-code".into(), Value::Null),
                ("navigate".into(), "codex-mcp-client".into(), Value::Null),
                ("navigate".into(), "user".into(), Value::Null),
                (
                    "navigate".into(),
                    "claude-code".into(),
                    json!("CONNECTION_PAUSED")
                ),
                ("status".into(), "claude-code".into(), Value::Null),
            ]
        );
        let only_b = host
            .execute(command(
                json!({"method":"activity","params":{"space":"s1","from":["m-b"]}}),
            ))
            .unwrap();
        assert_eq!(only_b["entries"].as_array().unwrap().len(), 1);
        // The space shows its last actor (the person's navigate), and the paused state.
        let actor = host.space_actor("s1").unwrap();
        assert_eq!(actor.provenance.client, "user");
        let list = host
            .execute(command(json!({"method":"connections","params":{}})))
            .unwrap();
        let a_row = list["connections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == "m-a")
            .unwrap()
            .clone();
        assert_eq!(a_row["state"], "paused");
        assert_eq!(a_row["spaces"], json!(["s1"]));
        // Resume is explicit, then mutations run again.
        host.execute(command(
            json!({"method":"connections","params":{"action":"resume","connection":"m-a"}}),
        ))
        .unwrap();
        host.execute_tagged(nav(), ActivitySource::Socket, Some(&a))
            .unwrap();
        // Revoke refuses everything, reads included.
        host.execute(command(
            json!({"method":"connections","params":{"action":"revoke","connection":"m-b"}}),
        ))
        .unwrap();
        let revoked = host
            .execute_tagged(
                command(json!({"method":"status","params":{"space":"s1"}})),
                ActivitySource::Socket,
                Some(&b),
            )
            .unwrap_err();
        assert_eq!(revoked.code, "CONNECTION_REVOKED");
        // A malformed tag is refused as a bad request.
        let bad = nautaz_protocol::ClientTag {
            id: "has space".into(),
            kind: "mcp".into(),
            name: None,
            version: None,
        };
        assert_eq!(
            host.execute_tagged(nav(), ActivitySource::Socket, Some(&bad))
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        let caps = host.execute(Command::Capabilities).unwrap();
        assert_eq!(caps["connections"]["command"], "connections");
        assert!(
            caps["commands"]
                .as_array()
                .unwrap()
                .contains(&json!("connections"))
        );
        assert!(
            caps["commands"]
                .as_array()
                .unwrap()
                .contains(&json!("profiles"))
        );
    }

    #[test]
    fn s042b_c04_a_label_never_skips_a_lease() {
        let (mut host, _) = counting_host();
        let agent = tag("m-a", "claude-code");
        host.execute_tagged(
            command(json!({"method":"space.create","params":{}})),
            ActivitySource::Socket,
            Some(&agent),
        )
        .unwrap();
        host.execute_tagged(
            command(json!({"method":"space.claim","params":{"space":"s1","owner":"agent-a"}})),
            ActivitySource::Socket,
            Some(&agent),
        )
        .unwrap();
        let nav = || {
            command(json!({"method":"navigate","params":{"space":"s1","url":"https://b.test/"}}))
        };
        // Another client calling itself "user", "nautaz" or the lease owner gets no pass.
        for name in ["user", "nautaz", "agent-a", "claude-code"] {
            let other = tag("m-b", name);
            assert_eq!(
                host.execute_tagged(nav(), ActivitySource::Socket, Some(&other))
                    .unwrap_err()
                    .code,
                "LEASE_BUSY",
                "{name}"
            );
        }
        // Neither does the window.
        assert_eq!(
            host.execute_from(nav(), ActivitySource::Ui)
                .unwrap_err()
                .code,
            "LEASE_BUSY"
        );
    }

    #[test]
    fn s042b_c05_host_opens_a_qa_profile_in_one_space_at_a_time() {
        let (host, seen) = counting_host();
        let base = std::env::temp_dir().join(format!("nautaz-host-qa-{}", uuid::Uuid::new_v4()));
        let mut host = host
            .with_qa_store(crate::qa_profiles::QaStore::new(base.join("store")))
            .with_browser_root(base.join("root"));
        std::fs::create_dir_all(base.join("root")).unwrap();
        let created = host
            .execute(command(
                json!({"method":"profiles","params":{"action":"create","name":"qa"}}),
            ))
            .unwrap();
        assert_eq!(created["created"]["name"], "qa");
        let create = || command(json!({"method":"space.create","params":{"profile":"qa"}}));
        assert_eq!(
            host.execute(command(
                json!({"method":"space.create","params":{"profile":"nope"}})
            ))
            .unwrap_err()
            .code,
            "PROFILE_NOT_FOUND"
        );
        let first = host.execute(create()).unwrap();
        assert_eq!(first["space"], "s1");
        assert_eq!(first["profile"], "qa");
        let calls = seen.lock().unwrap().len();
        let busy = host.execute(create()).unwrap_err();
        assert_eq!(busy.code, "PROFILE_BUSY");
        assert_eq!(seen.lock().unwrap().len(), calls, "the engine never saw it");
        let listed = host
            .execute(command(json!({"method":"profiles","params":{}})))
            .unwrap();
        assert_eq!(listed["profiles"][0]["space"], "s1");
        assert_eq!(
            host.execute(command(
                json!({"method":"profiles","params":{"action":"delete","name":"qa","confirm":true}})
            ))
            .unwrap_err()
            .code,
            "PROFILE_BUSY"
        );
        // A plain space is ephemeral and unaffected.
        let plain = host
            .execute(command(json!({"method":"space.create","params":{}})))
            .unwrap();
        assert!(plain.get("profile").is_none());
        host.execute(command(
            json!({"method":"space.close","params":{"space":"s1"}}),
        ))
        .unwrap();
        let second = host.execute(create()).unwrap();
        assert_eq!(second["profile"], "qa");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn spec014_host_activity_validates_and_drops_closed_spaces() {
        let mut host = activity_host();
        host.execute(command(json!({"method":"space.create","params":{}})))
            .unwrap();
        let bad = host
            .execute(command(
                json!({"method":"activity","params":{"space":"s1","limit":0}}),
            ))
            .unwrap_err();
        assert_eq!(bad.code, "INVALID_ARGUMENT");
        let unknown = host
            .execute(command(
                json!({"method":"activity","params":{"space":"nope"}}),
            ))
            .unwrap_err();
        assert!(unknown.message.contains("Unknown space"), "{unknown:?}");
        host.execute(command(
            json!({"method":"space.close","params":{"space":"s1"}}),
        ))
        .unwrap();
        assert_eq!(host.activity_log().last_seq("s1"), 0);
        // Commands on unknown spaces leave no log behind.
        host.execute(command(
            json!({"method":"navigate","params":{"space":"ghost","url":"https://a.test/"}}),
        ))
        .unwrap();
        assert_eq!(host.activity_log().last_seq("ghost"), 0);
        let caps = host.execute(Command::Capabilities).unwrap();
        assert!(
            caps["commands"]
                .as_array()
                .unwrap()
                .contains(&json!("activity"))
        );
        assert_eq!(caps["activity"]["maxLimit"], MAX_ACTIVITY_LIMIT);
    }

    // --- Spec 043-A: review groups ------------------------------------------------------

    #[derive(Default)]
    struct FakeSpace {
        navigation_id: u64,
        url: String,
        top: f64,
        height: f64,
        lease: Option<String>,
    }

    #[derive(Default)]
    struct World {
        spaces: BTreeMap<String, FakeSpace>,
        next: u64,
        log: Vec<Value>,
        fail_emulation_after: Option<usize>,
        emulations: usize,
    }

    type Shared = std::sync::Arc<std::sync::Mutex<World>>;

    fn group_host(world: Shared) -> HostEngine<FakeEngine> {
        let handler_world = world.clone();
        let mut fake = FakeEngine::new(move |command| {
            let mut w = handler_world.lock().unwrap();
            let value = serde_json::to_value(command).unwrap();
            w.log.push(value.clone());
            let params = &value["params"];
            let space = params["space"].as_str().unwrap_or_default().to_string();
            match command {
                Command::List => Ok(json!(w.spaces.keys().collect::<Vec<_>>())),
                Command::Create { .. } => {
                    w.next += 1;
                    let id = format!("s{}", w.next);
                    w.spaces.insert(
                        id.clone(),
                        FakeSpace {
                            height: 3000.0,
                            ..Default::default()
                        },
                    );
                    Ok(json!({"space": id}))
                }
                Command::Emulation { .. } => {
                    w.emulations += 1;
                    if w.fail_emulation_after.is_some_and(|n| w.emulations > n) {
                        Err(CommandError::new("UNSUPPORTED_EMULATION", "boom"))
                    } else {
                        Ok(json!({}))
                    }
                }
                Command::Close { .. } => {
                    w.spaces.remove(&space);
                    Ok(json!({"closed": true}))
                }
                Command::Navigate { url, lease, .. } => {
                    let entry = w
                        .spaces
                        .get_mut(&space)
                        .ok_or_else(|| CommandError::new("UNKNOWN_SPACE", "Unknown space"))?;
                    if entry.lease.is_some() && entry.lease != *lease {
                        return Err(CommandError::lease_required());
                    }
                    entry.navigation_id += 1;
                    entry.url = url.clone();
                    entry.top = 0.0;
                    Ok(json!({"navigationId": entry.navigation_id}))
                }
                Command::Status { .. } => {
                    if w.spaces.contains_key(&space) {
                        Ok(json!({"url": "x", "viewport": {"width": 1, "height": 1}}))
                    } else {
                        Err(CommandError::new("UNKNOWN_SPACE", "Unknown space"))
                    }
                }
                Command::Capabilities => Ok(json!({"commands": ["status"]})),
                _ => Ok(json!({})),
            }
        });
        let sample_world = world.clone();
        fake.sampler = Some(Box::new(move |space, scroll| {
            let w = sample_world.lock().unwrap();
            let entry = w
                .spaces
                .get(space)
                .ok_or_else(|| CommandError::new("UNKNOWN_SPACE", "Unknown space"))?;
            Ok(SyncSample {
                navigation_id: entry.navigation_id,
                url: entry.url.clone(),
                scroll: scroll.then_some(nautaz_protocol::ScrollSample {
                    navigation_id: entry.navigation_id,
                    top: entry.top,
                    scroll_height: entry.height,
                    client_height: 800.0,
                    anchor: None,
                }),
            })
        }));
        let follow_world = world;
        fake.follower = Some(Box::new(move |apply| {
            let mut w = follow_world.lock().unwrap();
            let entry = w.spaces.get_mut(&apply.target).unwrap();
            if entry.lease.is_some() {
                return Err(CommandError::lease_required());
            }
            if let Err(reason) = apply.check(entry.navigation_id, apply.group_generation) {
                return Ok(ScrollFollow::Discarded(reason));
            }
            let (top, method) =
                nautaz_protocol::scroll_target_top(None, None, apply.fraction, entry.height, 800.0);
            entry.top = top;
            Ok(ScrollFollow::Applied { top, method })
        }));
        let root = std::env::temp_dir().join(format!("nautaz-host-{}", uuid::Uuid::new_v4()));
        HostEngine::new(fake, QuotaPolicy::default(), root)
    }

    fn group(host: &mut HostEngine<FakeEngine>, params: Value) -> Result<Value, CommandError> {
        let mut params = params;
        if params.get("action").is_none() {
            params["action"] = json!("create");
        }
        host.execute(command(json!({"method": "group", "params": params})))
    }

    /// Let the sync clock run one poll.
    fn poll(host: &mut HostEngine<FakeEngine>) {
        host.groups.last_poll = None;
        host.tick();
    }

    #[test]
    fn spec043_r01_create_opens_one_space_per_preset_with_its_emulation() {
        let world = Shared::default();
        let mut host = group_host(world.clone());
        let result = group(
            &mut host,
            json!({"presets": ["mobile", "tablet", "desktop"], "url": "http://127.0.0.1:9/a"}),
        )
        .unwrap();
        let view = &result["group"];
        assert_eq!(view["leader"], "s1");
        assert_eq!(view["members"].as_array().unwrap().len(), 3);
        assert_eq!(result["navigation"].as_array().unwrap().len(), 3);
        let log = world.lock().unwrap().log.clone();
        let creates: Vec<&Value> = log
            .iter()
            .filter(|c| c["method"] == "space.create")
            .collect();
        assert_eq!(
            creates[0]["params"]["viewport"],
            json!({"width": 390, "height": 844})
        );
        assert_eq!(
            creates[2]["params"]["viewport"],
            json!({"width": 1440, "height": 900})
        );
        let emulations: Vec<&Value> = log.iter().filter(|c| c["method"] == "emulation").collect();
        assert_eq!(emulations[0]["params"]["dpr"], 3.0);
        assert_eq!(emulations[0]["params"]["touch"], true);
        assert_eq!(emulations[2]["params"]["touch"], false);
        // Every member is annotated in its own status.
        let status = host
            .execute(command(
                json!({"method": "status", "params": {"space": "s2"}}),
            ))
            .unwrap();
        assert_eq!(status["group"], json!({"id": "g1", "leader": false}));
        let caps = host.execute(Command::Capabilities).unwrap();
        assert!(
            caps["commands"]
                .as_array()
                .unwrap()
                .contains(&json!("group"))
        );
        assert_eq!(caps["group"]["maxMembers"], 4);
        // Edited presets are what the next group gets.
        group(
            &mut host,
            json!({"action": "setPreset", "id": "mobile", "preset": {"width": 360, "height": 740, "dpr": 2.0, "touch": true}}),
        )
        .unwrap();
        group(&mut host, json!({"presets": ["mobile", "desktop"]})).unwrap();
        let log = world.lock().unwrap().log.clone();
        let last_create = log
            .iter()
            .rev()
            .filter(|c| c["method"] == "space.create")
            .nth(1)
            .unwrap();
        assert_eq!(
            last_create["params"]["viewport"],
            json!({"width": 360, "height": 740})
        );
    }

    #[test]
    fn spec043_r01_over_the_space_limit_nothing_is_created() {
        let world = Shared::default();
        let mut host = group_host(world.clone());
        for _ in 0..6 {
            host.execute(command(json!({"method": "space.create", "params": {}})))
                .unwrap();
        }
        world.lock().unwrap().log.clear();
        let error = group(
            &mut host,
            json!({"presets": ["mobile", "tablet", "desktop"]}),
        )
        .unwrap_err();
        assert_eq!(error.code, "SPACE_LIMIT");
        assert_eq!(error.details.unwrap()["fits"], 2);
        let log = world.lock().unwrap().log.clone();
        assert!(log.iter().all(|c| c["method"] != "space.create"), "{log:?}");
        assert!(host.groups().groups().is_empty());
        // A group of two fits.
        group(&mut host, json!({"presets": ["mobile", "tablet"]})).unwrap();
    }

    #[test]
    fn spec043_r01_a_failed_member_rolls_back_the_spaces_already_created() {
        let world = Shared::default();
        world.lock().unwrap().fail_emulation_after = Some(1);
        let mut host = group_host(world.clone());
        let error = group(
            &mut host,
            json!({"presets": ["mobile", "tablet", "desktop"]}),
        )
        .unwrap_err();
        assert_eq!(error.code, "UNSUPPORTED_EMULATION");
        assert_eq!(error.details.unwrap()["groupRolledBack"], 2);
        assert!(world.lock().unwrap().spaces.is_empty());
        assert!(host.groups().groups().is_empty());
    }

    #[test]
    fn spec043_r02_group_navigate_reports_each_member_and_respects_leases() {
        let world = Shared::default();
        let mut host = group_host(world.clone());
        group(
            &mut host,
            json!({"presets": ["mobile", "tablet", "desktop"]}),
        )
        .unwrap();
        world.lock().unwrap().spaces.get_mut("s2").unwrap().lease = Some("tok".into());
        let result = group(
            &mut host,
            json!({"action": "navigate", "group": "g1", "url": "http://127.0.0.1:9/b"}),
        )
        .unwrap();
        assert_eq!(result["succeeded"], 2);
        assert_eq!(result["failed"], 1);
        let s2 = &result["members"][1];
        assert_eq!(s2["space"], "s2");
        assert_eq!(s2["ok"], false);
        assert_eq!(s2["error"]["code"], "LEASE_REQUIRED");
        // With the member's lease it goes through.
        let result = group(
            &mut host,
            json!({"action": "navigate", "group": "g1", "url": "http://127.0.0.1:9/c", "leases": {"s2": "tok"}}),
        )
        .unwrap();
        assert_eq!(result["failed"], 0);
    }

    #[test]
    fn spec043_r02_navigation_sync_repeats_a_navigate_and_turning_it_off_is_independent() {
        let world = Shared::default();
        let mut host = group_host(world.clone());
        group(
            &mut host,
            json!({"presets": ["mobile", "desktop"], "navigation": true}),
        )
        .unwrap();
        let result = host
            .execute(command(json!({"method": "navigate", "params": {"space": "s1", "url": "http://127.0.0.1:9/n"}})))
            .unwrap();
        assert_eq!(result["group"]["members"][0]["space"], "s2");
        assert_eq!(result["group"]["members"][0]["ok"], true);
        assert_eq!(
            world.lock().unwrap().spaces["s2"].url,
            "http://127.0.0.1:9/n"
        );
        // A link followed in a member (seen by the poll) is repeated once, without echo.
        poll(&mut host);
        {
            let mut w = world.lock().unwrap();
            let s2 = w.spaces.get_mut("s2").unwrap();
            s2.navigation_id += 1;
            s2.url = "http://127.0.0.1:9/link".into();
        }
        // Outside the quiet window of our own navigation.
        for group in host.groups.registry.groups_mut() {
            group.release_quiet("s2");
        }
        poll(&mut host);
        assert_eq!(
            world.lock().unwrap().spaces["s1"].url,
            "http://127.0.0.1:9/link"
        );
        let navigations = |w: &World| w.log.iter().filter(|c| c["method"] == "navigate").count();
        let before = navigations(&world.lock().unwrap());
        poll(&mut host);
        poll(&mut host);
        assert_eq!(navigations(&world.lock().unwrap()), before, "no ping-pong");
        // Off: each member navigates alone.
        group(
            &mut host,
            json!({"action": "sync", "group": "g1", "navigation": false}),
        )
        .unwrap();
        let result = host
            .execute(command(json!({"method": "navigate", "params": {"space": "s1", "url": "http://127.0.0.1:9/solo"}})))
            .unwrap();
        assert!(result.get("group").is_none());
        assert_eq!(
            world.lock().unwrap().spaces["s2"].url,
            "http://127.0.0.1:9/link"
        );
        // Activity names the group as the source of the repeated navigation.
        let activity = host
            .execute(command(
                json!({"method": "activity", "params": {"space": "s1", "kinds": ["command"]}}),
            ))
            .unwrap();
        assert!(activity.to_string().contains("\"group\""), "{activity}");
    }

    #[test]
    fn spec043_r02_scroll_sync_follows_without_bounce_and_skips_leased_members() {
        let world = Shared::default();
        let mut host = group_host(world.clone());
        group(
            &mut host,
            json!({"presets": ["mobile", "tablet", "desktop"], "scroll": true}),
        )
        .unwrap();
        {
            let mut w = world.lock().unwrap();
            w.spaces.get_mut("s2").unwrap().height = 5000.0;
            w.spaces.get_mut("s3").unwrap().height = 1800.0;
        }
        poll(&mut host);
        world.lock().unwrap().spaces.get_mut("s1").unwrap().top = 1100.0;
        poll(&mut host);
        {
            let w = world.lock().unwrap();
            // Fraction 0.5 of each target's own range.
            assert_eq!(w.spaces["s2"].top, 2100.0);
            assert_eq!(w.spaces["s3"].top, 500.0);
        }
        poll(&mut host);
        poll(&mut host);
        assert_eq!(world.lock().unwrap().spaces["s1"].top, 1100.0, "no bounce");
        let stats = host.groups().get("g1").unwrap().scroll_stats.clone();
        assert_eq!(stats.applied, 2);
        assert_eq!(stats.echoes_suppressed, 2);
        // A leased member is skipped, the others follow.
        world.lock().unwrap().spaces.get_mut("s3").unwrap().lease = Some("t".into());
        world.lock().unwrap().spaces.get_mut("s1").unwrap().top = 0.0;
        poll(&mut host);
        assert_eq!(world.lock().unwrap().spaces["s2"].top, 0.0);
        assert_eq!(
            host.groups().get("g1").unwrap().scroll_stats.skipped_leased,
            1
        );
        // Sync off restores independent control.
        group(
            &mut host,
            json!({"action": "sync", "group": "g1", "scroll": false}),
        )
        .unwrap();
        world.lock().unwrap().spaces.get_mut("s1").unwrap().top = 900.0;
        poll(&mut host);
        assert_eq!(world.lock().unwrap().spaces["s2"].top, 0.0);
    }

    #[test]
    fn spec043_r02_closing_the_leader_promotes_and_closing_down_to_one_dissolves() {
        let world = Shared::default();
        let mut host = group_host(world.clone());
        group(
            &mut host,
            json!({"presets": ["mobile", "tablet", "desktop"]}),
        )
        .unwrap();
        host.execute(command(
            json!({"method": "space.close", "params": {"space": "s1"}}),
        ))
        .unwrap();
        assert_eq!(host.groups().get("g1").unwrap().leader, "s2");
        // A space that vanished without `space.close` (the window) is dropped too.
        host.retain_group_spaces(&["s2".to_string()]);
        assert!(host.groups().get("g1").is_none());
        // Dissolve keeps the spaces open unless asked to close them.
        group(&mut host, json!({"presets": ["mobile", "tablet"]})).unwrap();
        let result = group(&mut host, json!({"action": "dissolve", "group": "g2"})).unwrap();
        assert_eq!(result["spaces"], json!(["s4", "s5"]));
        assert!(world.lock().unwrap().spaces.contains_key("s4"));
        group(&mut host, json!({"presets": ["mobile", "tablet"]})).unwrap();
        let result = group(
            &mut host,
            json!({"action": "dissolve", "group": "g3", "close": true}),
        )
        .unwrap();
        assert_eq!(result["closed"].as_array().unwrap().len(), 2);
        assert!(!world.lock().unwrap().spaces.contains_key("s6"));
        let error = group(&mut host, json!({"action": "status", "group": "g3"})).unwrap_err();
        assert_eq!(error.code, "UNKNOWN_GROUP");
    }

    #[test]
    fn spec043_r01_preset_edits_persist_and_reload() {
        let root = std::env::temp_dir().join(format!("nautaz-host-{}", uuid::Uuid::new_v4()));
        let file = root.join(crate::groups::PRESETS_FILE);
        let mut host = group_host(Shared::default()).with_presets_file(file.clone());
        group(
            &mut host,
            json!({"action": "setPreset", "id": "tablet", "preset": {"width": 768, "height": 1024, "dpr": 2.0, "touch": true}}),
        )
        .unwrap();
        let reloaded = group_host(Shared::default()).with_presets_file(file.clone());
        assert_eq!(reloaded.presets().get("tablet").unwrap().width, 768);
        let presets = group(&mut host, json!({"action": "presets"})).unwrap();
        assert_eq!(presets["presets"][1]["saved"], true);
        group(&mut host, json!({"action": "resetPresets"})).unwrap();
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    // --- Spec 042-B × 043-A: connections and QA profiles through review groups ---------

    fn tagged(
        host: &mut HostEngine<FakeEngine>,
        value: Value,
        client: &nautaz_protocol::ClientTag,
    ) -> Result<Value, CommandError> {
        host.execute_tagged(command(value), ActivitySource::Socket, Some(client))
    }

    fn command_rows(host: &mut HostEngine<FakeEngine>, space: &str) -> Vec<Value> {
        host.execute(command(
            json!({"method": "activity", "params": {"space": space, "kinds": ["command"]}}),
        ))
        .unwrap()["entries"]
            .as_array()
            .unwrap()
            .clone()
    }

    #[test]
    fn s042b_043a_group_members_carry_the_client_and_a_paused_client_cannot_mutate_through_a_group()
    {
        let world = Shared::default();
        let mut host = group_host(world.clone());
        let agent = tag("m-a", "claude-code");
        tagged(
            &mut host,
            json!({"method": "group", "params": {"action": "create", "presets": ["mobile", "desktop"], "navigation": true}}),
            &agent,
        )
        .unwrap();
        tagged(
            &mut host,
            json!({"method": "group", "params": {"action": "navigate", "group": "g1", "url": "http://127.0.0.1:9/a"}}),
            &agent,
        )
        .unwrap();
        // Creating keeps the request's source; navigating a member is `group`, and both
        // name the client that asked.
        let rows = command_rows(&mut host, "s2");
        let summary: Vec<(String, String, String, String, Value)> = rows
            .iter()
            .map(|e| {
                (
                    e["method"].as_str().unwrap().to_owned(),
                    e["source"].as_str().unwrap().to_owned(),
                    e["client"].as_str().unwrap().to_owned(),
                    e["via"].as_str().unwrap().to_owned(),
                    e["connection"].clone(),
                )
            })
            .collect();
        let row = |method: &str, source: &str| {
            (
                method.to_owned(),
                source.to_owned(),
                "claude-code".to_owned(),
                "mcp".to_owned(),
                json!("m-a"),
            )
        };
        assert_eq!(
            summary,
            vec![
                row("space.create", "socket"),
                row("emulation", "socket"),
                row("navigate", "group"),
            ]
        );
        assert_eq!(
            host.space_actor("s2").unwrap().provenance.client,
            "claude-code"
        );
        // Paused: no group command with a side effect runs, and nothing reaches the engine.
        host.execute(command(
            json!({"method": "connections", "params": {"action": "pause", "connection": "m-a"}}),
        ))
        .unwrap();
        world.lock().unwrap().log.clear();
        for params in [
            json!({"action": "navigate", "group": "g1", "url": "http://127.0.0.1:9/b"}),
            json!({"action": "sync", "group": "g1", "scroll": true}),
            json!({"action": "update", "group": "g1", "leader": "s2"}),
            json!({"action": "dissolve", "group": "g1", "close": true}),
            json!({"action": "create", "presets": ["mobile", "tablet"]}),
            json!({"action": "resetPresets"}),
        ] {
            let error = tagged(
                &mut host,
                json!({"method": "group", "params": params.clone()}),
                &agent,
            )
            .unwrap_err();
            assert_eq!(error.code, "CONNECTION_PAUSED", "{params}");
        }
        // A plain navigate of a synced member is refused before it could propagate.
        let error = tagged(
            &mut host,
            json!({"method": "navigate", "params": {"space": "s1", "url": "http://127.0.0.1:9/c"}}),
            &agent,
        )
        .unwrap_err();
        assert_eq!(error.code, "CONNECTION_PAUSED");
        assert!(
            world.lock().unwrap().log.is_empty(),
            "{:?}",
            world.lock().unwrap().log
        );
        assert_eq!(host.groups().get("g1").unwrap().members.len(), 2);
        assert!(!host.groups().get("g1").unwrap().sync.scroll);
        // Reads still run.
        tagged(
            &mut host,
            json!({"method": "group", "params": {"action": "status", "group": "g1"}}),
            &agent,
        )
        .unwrap();
        // The group's own sync has no request behind it: `client:"group"`, `via:"group"`.
        poll(&mut host);
        {
            let mut w = world.lock().unwrap();
            let s2 = w.spaces.get_mut("s2").unwrap();
            s2.navigation_id += 1;
            s2.url = "http://127.0.0.1:9/link".into();
        }
        for group in host.groups.registry.groups_mut() {
            group.release_quiet("s1");
            group.release_quiet("s2");
        }
        poll(&mut host);
        assert_eq!(
            world.lock().unwrap().spaces["s1"].url,
            "http://127.0.0.1:9/link"
        );
        let rows = command_rows(&mut host, "s1");
        let last = rows.last().unwrap();
        assert_eq!(
            (
                &last["method"],
                &last["source"],
                &last["client"],
                &last["via"],
                &last["connection"]
            ),
            (
                &json!("navigate"),
                &json!("group"),
                &json!("group"),
                &json!("group"),
                &Value::Null
            )
        );
        assert_eq!(host.space_actor("s1").unwrap().provenance.client, "group");
        // `from` filters the group's own actions like any label.
        let only_group = host
            .execute(command(
                json!({"method": "activity", "params": {"space": "s1", "from": ["group"]}}),
            ))
            .unwrap();
        assert_eq!(only_group["entries"].as_array().unwrap().len(), 1);
        // Both capability blocks are there.
        let caps = host.execute(Command::Capabilities).unwrap();
        for name in ["group", "connections", "profiles"] {
            assert!(
                caps["commands"].as_array().unwrap().contains(&json!(name)),
                "{name}"
            );
            assert!(caps.get(name).is_some(), "{name}");
        }
        assert!(
            caps["activity"]["sources"]
                .as_array()
                .unwrap()
                .contains(&json!("group"))
        );
        assert!(
            caps["activity"]["via"]
                .as_array()
                .unwrap()
                .contains(&json!("group"))
        );
    }

    #[test]
    fn s042b_043a_closing_group_members_releases_their_qa_profile() {
        let world = Shared::default();
        let base = std::env::temp_dir().join(format!("nautaz-host-qa-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(base.join("root")).unwrap();
        let mut host = group_host(world.clone())
            .with_qa_store(crate::qa_profiles::QaStore::new(base.join("store")))
            .with_browser_root(base.join("root"));
        host.execute(command(
            json!({"method": "profiles", "params": {"action": "create", "name": "qa"}}),
        ))
        .unwrap();
        let with_profile =
            || command(json!({"method": "space.create", "params": {"profile": "qa"}}));
        assert_eq!(host.execute(with_profile()).unwrap()["profile"], "qa");
        host.execute(command(json!({"method": "space.create", "params": {}})))
            .unwrap();
        // A group over the profile's space and a plain one.
        let refs: Vec<nautaz_protocol::PresetRef> =
            serde_json::from_value(json!(["mobile", "desktop"])).unwrap();
        let specs = resolve_members(&refs, host.presets()).unwrap();
        let members = vec![
            GroupMember {
                space: "s1".into(),
                spec: specs[0].clone(),
            },
            GroupMember {
                space: "s2".into(),
                spec: specs[1].clone(),
            },
        ];
        host.groups
            .registry
            .create(members, None, Default::default())
            .unwrap();
        assert_eq!(host.space_profile("s1"), Some("qa"));
        assert_eq!(
            host.execute(with_profile()).unwrap_err().code,
            "PROFILE_BUSY"
        );
        let result = group(
            &mut host,
            json!({"action": "dissolve", "group": "g1", "close": true}),
        )
        .unwrap();
        assert_eq!(result["closed"].as_array().unwrap().len(), 2);
        assert_eq!(host.space_profile("s1"), None);
        let listed = host
            .execute(command(json!({"method": "profiles", "params": {}})))
            .unwrap();
        assert_eq!(listed["profiles"][0]["space"], Value::Null);
        // Free again: the next space opens on it.
        assert_eq!(host.execute(with_profile()).unwrap()["profile"], "qa");
        let _ = std::fs::remove_dir_all(&base);
    }
}
