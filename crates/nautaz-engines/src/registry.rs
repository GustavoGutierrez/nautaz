//! `registry.json` (`nautaz.engine-registry/v1`): installed builds and which one is active.
//! Replacing this file is what activates or forgets a build, so it is always written whole.
//! Fields this version does not know are kept.

use crate::{EngineError, Result, files};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

pub const REGISTRY_FILE: &str = "registry.json";
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Registry {
    pub schema_version: u32,
    #[serde(default)]
    pub engines: BTreeMap<String, EngineRecord>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineRecord {
    #[serde(default)]
    pub active: Option<String>,
    #[serde(default)]
    pub previous: Option<String>,
    #[serde(default)]
    pub builds: BTreeMap<String, BuildRecord>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildRecord {
    pub platform: String,
    pub version: String,
    pub nautaz_version: String,
    /// sha256 of the signed descriptor bytes: ties the folder to what was verified.
    pub descriptor_sha256: String,
    pub key_id: String,
    /// Folders in `components/` this build is made of; one nobody names is deleted.
    pub components: Vec<String>,
    pub size_bytes: u64,
    /// Unix seconds.
    pub installed_at: u64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            engines: BTreeMap::new(),
            extra: Map::new(),
        }
    }
}

impl Registry {
    /// A missing file is an empty registry; an unreadable or newer one is an error.
    pub fn load(path: &Path) -> Result<Self> {
        let invalid = |why: String| {
            EngineError::new(
                "ENGINE_REGISTRY_INVALID",
                format!(
                    "{}: {why}; move it aside and install the engine again",
                    path.display()
                ),
            )
        };
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(invalid(error.to_string())),
        };
        let registry: Self =
            serde_json::from_slice(&bytes).map_err(|error| invalid(error.to_string()))?;
        if registry.schema_version != SCHEMA_VERSION {
            return Err(invalid(format!(
                "schemaVersion {} is not {SCHEMA_VERSION}",
                registry.schema_version
            )));
        }
        Ok(registry)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self).expect("registry serializes");
        files::write_atomic(path, &bytes).map_err(|error| {
            EngineError::new("ENGINE_IO", format!("write {}: {error}", path.display()))
        })
    }

    /// Registers the build and makes it active; the one that was active becomes `previous`.
    pub fn activate(&mut self, engine: &str, build: &str, record: BuildRecord) {
        let entry = self.engines.entry(engine.into()).or_default();
        entry.builds.insert(build.into(), record);
        if entry.active.as_deref() != Some(build) {
            entry.previous = entry.active.replace(build.into());
        }
    }

    /// Forgets a build. The active one is replaced by `previous`, if there is one.
    pub fn forget(&mut self, engine: &str, build: &str) {
        let Some(entry) = self.engines.get_mut(engine) else {
            return;
        };
        entry.builds.remove(build);
        if entry.active.as_deref() == Some(build) {
            entry.active = entry.previous.take();
        }
        if entry.previous.as_deref() == Some(build) {
            entry.previous = None;
        }
        if entry.builds.is_empty() {
            self.engines.remove(engine);
        }
    }

    /// Whether any installed build is made of this component.
    pub fn needs(&self, component: &str) -> bool {
        self.engines
            .values()
            .flat_map(|engine| engine.builds.values())
            .any(|build| build.components.iter().any(|id| id == component))
    }

    /// Builds that are neither active nor previous.
    pub fn superseded(&self, engine: &str) -> Vec<String> {
        let Some(entry) = self.engines.get(engine) else {
            return Vec::new();
        };
        let kept = [&entry.active, &entry.previous];
        entry
            .builds
            .keys()
            .filter(|build| !kept.iter().any(|kept| kept.as_ref() == Some(*build)))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(version: &str) -> BuildRecord {
        BuildRecord {
            platform: "linux-x86_64".into(),
            version: version.into(),
            nautaz_version: "0.10.0".into(),
            descriptor_sha256: "ab".repeat(32),
            key_id: "k".into(),
            components: vec!["runtime-1".into(), format!("adapter-{version}")],
            size_bytes: 6,
            installed_at: 1,
            extra: Map::new(),
        }
    }

    #[test]
    fn e08_activating_keeps_the_previous_build_and_supersedes_older_ones() {
        let mut registry = Registry::default();
        registry.activate("chromium", "a", record("1"));
        registry.activate("chromium", "b", record("2"));
        let engine = &registry.engines["chromium"];
        assert_eq!(engine.active.as_deref(), Some("b"));
        assert_eq!(engine.previous.as_deref(), Some("a"));
        assert!(registry.superseded("chromium").is_empty());
        registry.activate("chromium", "c", record("3"));
        assert_eq!(registry.superseded("chromium"), ["a"]);
        // Installing the active one again changes nothing; the previous one swaps places.
        registry.activate("chromium", "c", record("3"));
        assert_eq!(registry.engines["chromium"].previous.as_deref(), Some("b"));
        registry.activate("chromium", "b", record("2"));
        let engine = &registry.engines["chromium"];
        assert_eq!(engine.active.as_deref(), Some("b"));
        assert_eq!(engine.previous.as_deref(), Some("c"));
    }

    #[test]
    fn m12_forgetting_the_active_build_falls_back_and_the_last_one_leaves_no_engine() {
        let mut registry = Registry::default();
        registry.activate("chromium", "a", record("1"));
        registry.activate("chromium", "b", record("2"));
        registry.forget("chromium", "b");
        let engine = &registry.engines["chromium"];
        assert_eq!(engine.active.as_deref(), Some("a"));
        assert_eq!(engine.previous, None);
        registry.forget("chromium", "a");
        assert!(registry.engines.is_empty());
        registry.forget("chromium", "a");
    }

    #[test]
    fn e08_a_component_is_needed_while_any_build_names_it() {
        let mut registry = Registry::default();
        registry.activate("chromium", "a", record("1"));
        registry.activate("chromium", "b", record("2"));
        registry.forget("chromium", "a");
        assert!(registry.needs("runtime-1") && registry.needs("adapter-2"));
        assert!(!registry.needs("adapter-1"));
        registry.forget("chromium", "b");
        assert!(!registry.needs("runtime-1"));
    }

    #[test]
    fn m09_unknown_fields_survive_a_rewrite_at_every_level() {
        let dir = nautaz_test_dir("registry");
        let path = dir.join(REGISTRY_FILE);
        let mut build = serde_json::to_value(record("1")).unwrap();
        build["receipt"] = json!("r");
        std::fs::write(
            &path,
            json!({"schemaVersion": 1, "catalog": {"revision": 7}, "engines": {
                "chromium": {"active": "a", "channel": "stable", "builds": {"a": build}},
                "servo": {"builds": {}, "note": 1}}})
            .to_string(),
        )
        .unwrap();
        let mut registry = Registry::load(&path).unwrap();
        registry.activate("chromium", "b", record("2"));
        registry.save(&path).unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["catalog"]["revision"], 7);
        assert_eq!(saved["engines"]["chromium"]["channel"], "stable");
        assert_eq!(saved["engines"]["chromium"]["builds"]["a"]["receipt"], "r");
        assert_eq!(saved["engines"]["servo"]["note"], 1);
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            1,
            "no temporary left"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn m09_missing_is_empty_but_corrupt_or_newer_is_an_error() {
        let dir = nautaz_test_dir("registry-bad");
        let path = dir.join(REGISTRY_FILE);
        assert_eq!(Registry::load(&path).unwrap(), Registry::default());
        for text in ["", "{", "[]", r#"{"schemaVersion": 2}"#] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(
                Registry::load(&path).unwrap_err().code,
                "ENGINE_REGISTRY_INVALID",
                "{text:?}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn nautaz_test_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nautaz-engines-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
