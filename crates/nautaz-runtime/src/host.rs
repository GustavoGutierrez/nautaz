//! Host decorator around any [`BrowserEngine`]: F47 disk quotas before artifact
//! writes and F42/F43 host facts in `capabilities` (display mode, quotas).
//!
//! It wraps the engine instead of living inside it, so every transport (stdin,
//! socket, desktop) gets the same checks and the CEF adapter stays unchanged.

use crate::BrowserEngine;
use crate::retention::{
    Category, Layout, QuotaPolicy, Usage, check_quota, record_budget, scan_layout,
};
use nautaz_protocol::{
    ActivityLog, ActivityQuery, ActivitySource, Assertion, Command, CommandError,
    DEFAULT_RECORD_MAX_BYTES, MAX_ACTIVITY_LIMIT, PlanStep,
};
use serde_json::{Value, json};
use std::path::PathBuf;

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
        self.record(space, method, source, result, duration_ms, true);
    }

    fn record(
        &mut self,
        space: &str,
        method: &str,
        source: ActivitySource,
        result: &Result<Value, CommandError>,
        duration_ms: f64,
        reached_engine: bool,
    ) {
        let code = result.as_ref().err().map(|e| e.code.as_str());
        self.activity.record_command(
            space,
            nautaz_protocol::unix_time_ms(),
            source,
            method,
            result.is_ok(),
            code,
            duration_ms,
        );
        if method == "space.close" && result.is_ok() {
            self.activity.remove(space);
        } else if reached_engine {
            let _ = self.harvest(space);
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

    fn execute_checked(&mut self, command: Command) -> Result<Value, CommandError> {
        let capabilities = matches!(command, Command::Capabilities);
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
            if let Some(commands) = object.get_mut("commands").and_then(Value::as_array_mut) {
                commands.push(json!("activity"));
                commands.push(json!("artifacts"));
            }
            object.insert("activity".into(), activity_capability());
        }
        Ok(result)
    }
}

/// Spec 014: `capabilities.activity`.
pub fn activity_capability() -> Value {
    json!({
        "kinds": nautaz_protocol::ACTIVITY_KINDS,
        "sources": ["socket", "stdin", "ui"],
        "maxCommands": nautaz_protocol::MAX_ACTIVITY_COMMANDS,
        "maxEvents": nautaz_protocol::MAX_ACTIVITY_EVENTS,
        "defaultLimit": nautaz_protocol::DEFAULT_ACTIVITY_LIMIT,
        "maxLimit": MAX_ACTIVITY_LIMIT,
        "cursor": "seq",
        "parameters": false,
        "unrecorded": ["activity", "cancel"],
    })
}

impl<E: BrowserEngine> BrowserEngine for HostEngine<E> {
    fn tick(&mut self) {
        self.inner.tick();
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
        if let Command::Activity {
            space,
            limit,
            since,
            kinds,
        } = &command
        {
            command.validate()?;
            let query = ActivityQuery::new(*limit, *since, kinds.clone())?;
            return self.activity(space, &query);
        }
        // Spec 019: output folders are host state, never the engine's.
        if let Command::Artifacts(query) = &command {
            return crate::artifact_dirs::execute(query);
        }
        let (method, space) = method_and_space(&command);
        let started = std::time::Instant::now();
        let mut command = command;
        let checked = self.check(&mut command);
        let reached_engine = checked.is_ok();
        let result = checked.and_then(|()| self.execute_checked(command));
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
        if let Some(space) = space {
            self.record(
                &space,
                &method,
                source,
                &result,
                duration_ms,
                reached_engine,
            );
        }
        result
    }

    fn observe_status(&mut self, space: &str) -> Result<Value, CommandError> {
        self.inner.observe_status(space)
    }

    fn close_all(&mut self) {
        self.inner.close_all();
    }

    fn closing_done(&self) -> bool {
        self.inner.closing_done()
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
}
