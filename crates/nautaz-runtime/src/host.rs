//! Host decorator around any [`BrowserEngine`]: F47 disk quotas before artifact
//! writes and F42/F43 host facts in `capabilities` (display mode, quotas).
//!
//! It wraps the engine instead of living inside it, so every transport (stdin,
//! socket, desktop) gets the same checks and the CEF adapter stays unchanged.

use crate::BrowserEngine;
use crate::retention::{Category, QuotaPolicy, Usage, check_quota, scan};
use nautaz_protocol::{Command, CommandError, DEFAULT_RECORD_MAX_BYTES, PlanStep};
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
        Command::Plan { steps, .. } => {
            // Every artifact category counts towards the global quota; report the first.
            if steps
                .iter()
                .any(|step| matches!(step, PlanStep::Screenshot { .. }))
            {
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
}

impl<E: BrowserEngine> HostEngine<E> {
    pub fn new(inner: E, quotas: QuotaPolicy, artifacts: PathBuf) -> Self {
        Self {
            inner,
            quotas,
            artifacts,
            facts: serde_json::Map::new(),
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
        Usage::of(&scan(&self.artifacts))
    }
}

impl<E: BrowserEngine> BrowserEngine for HostEngine<E> {
    fn tick(&mut self) {
        self.inner.tick();
    }

    fn execute(&mut self, command: Command) -> Result<Value, CommandError> {
        if let Some((category, reserve)) = artifact_write(&command) {
            check_quota(&self.quotas, &self.usage(), category, reserve)?;
        }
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
                }),
            );
        }
        Ok(result)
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
}
