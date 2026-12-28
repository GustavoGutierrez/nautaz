//! `<config>/engines.json`: the user's default engine for each mode. Unknown fields are
//! kept. A corrupt file is reported, never replaced silently.

use crate::{EngineError, Mode, Result, files};
use nautaz_protocol::EngineName;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const PREFERENCES_FILE: &str = "engines.json";
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    pub schema_version: u32,
    /// Mode name to engine name, as text: a later version may know more of both.
    #[serde(default)]
    pub defaults: BTreeMap<String, String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            defaults: BTreeMap::new(),
            extra: Map::new(),
        }
    }
}

/// `$NAUTAZ_CONFIG_DIR`, `$XDG_CONFIG_HOME/nautaz` or `~/.config/nautaz`, as for the other
/// settings.
pub fn path(get: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let non_empty = |name: &str| get(name).filter(|value| !value.trim().is_empty());
    if let Some(dir) = non_empty("NAUTAZ_CONFIG_DIR") {
        return Some(PathBuf::from(dir).join(PREFERENCES_FILE));
    }
    let base = non_empty("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| non_empty("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("nautaz").join(PREFERENCES_FILE))
}

impl Preferences {
    /// A missing file means no preference.
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(invalid(format!("{}: {error}", path.display()))),
        };
        let preferences: Self = serde_json::from_slice(&bytes)
            .map_err(|error| invalid(format!("{}: {error}", path.display())))?;
        if preferences.schema_version != SCHEMA_VERSION {
            return Err(invalid(format!(
                "{}: schemaVersion {} is not {SCHEMA_VERSION}",
                path.display(),
                preferences.schema_version
            )));
        }
        Ok(preferences)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self).expect("preferences serialize");
        let write = || {
            let dir = path.parent().unwrap_or(Path::new("."));
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder.create(dir)?;
            files::write_atomic(path, &bytes)
        };
        write().map_err(|error| {
            EngineError::new("ENGINE_IO", format!("write {}: {error}", path.display()))
        })
    }

    /// The engine chosen for `mode`; a name this version does not know is an error.
    pub fn engine(&self, mode: Mode) -> Result<Option<EngineName>> {
        let Some(name) = self.defaults.get(mode.as_str()) else {
            return Ok(None);
        };
        EngineName::parse(name).map(Some).ok_or_else(|| {
            invalid(format!(
                "the default engine for {} is {name:?}, which this Nautaz does not know",
                mode.as_str()
            ))
        })
    }

    pub fn set(&mut self, mode: Mode, engine: EngineName) {
        self.defaults
            .insert(mode.as_str().into(), engine.as_str().into());
    }

    /// Clears `engine` wherever it is the default; returns the modes left without one.
    pub fn clear(&mut self, engine: EngineName) -> Vec<String> {
        let modes: Vec<String> = self
            .defaults
            .iter()
            .filter(|(_, name)| name.as_str() == engine.as_str())
            .map(|(mode, _)| mode.clone())
            .collect();
        self.defaults.retain(|mode, _| !modes.contains(mode));
        modes
    }
}

fn invalid(why: String) -> EngineError {
    EngineError::new(
        "ENGINE_PREFERENCES_INVALID",
        format!("{why}; choose one with `nautaz engines default <engine>`"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn m12_defaults_per_mode_round_trip_and_keep_unknown_fields() {
        let dir = std::env::temp_dir().join(format!("nautaz-engines-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // The folder does not exist yet: a first `default` creates it.
        let path = dir.join("nautaz").join(PREFERENCES_FILE);
        let mut prefs = Preferences::load(&path).unwrap();
        assert_eq!(prefs.engine(Mode::Headless).unwrap(), None);
        prefs
            .extra
            .insert("downloads".into(), json!({"offline": true}));
        prefs.defaults.insert("kiosk".into(), "servo".into());
        prefs.set(Mode::Headless, EngineName::Chromium);
        prefs.save(&path).unwrap();
        let mut again = Preferences::load(&path).unwrap();
        assert_eq!(again, prefs);
        assert_eq!(
            again.engine(Mode::Headless).unwrap(),
            Some(EngineName::Chromium)
        );
        assert_eq!(again.engine(Mode::Desktop).unwrap(), None);
        assert_eq!(again.clear(EngineName::Chromium), ["headless"]);
        assert_eq!(again.defaults.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn m03_a_corrupt_file_or_unknown_engine_is_reported() {
        let dir =
            std::env::temp_dir().join(format!("nautaz-engines-prefs2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(PREFERENCES_FILE);
        for text in ["{", "[]", r#"{"schemaVersion": 9}"#] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(
                Preferences::load(&path).unwrap_err().code,
                "ENGINE_PREFERENCES_INVALID",
                "{text}"
            );
        }
        std::fs::write(
            &path,
            r#"{"schemaVersion":1,"defaults":{"headless":"gecko"}}"#,
        )
        .unwrap();
        let prefs = Preferences::load(&path).unwrap();
        assert_eq!(
            prefs.engine(Mode::Headless).unwrap_err().code,
            "ENGINE_PREFERENCES_INVALID"
        );
        assert_eq!(prefs.engine(Mode::Desktop).unwrap(), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    // Linux paths, which are not absolute on Windows.
    #[cfg(unix)]
    #[test]
    fn m12_the_file_lives_with_the_other_settings() {
        let at = |pairs: &[(&str, &str)]| {
            let pairs: Vec<(String, String)> = pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            path(&move |name| {
                pairs
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.clone())
            })
        };
        let home = ("HOME", "/h");
        assert_eq!(at(&[home]), Some("/h/.config/nautaz/engines.json".into()));
        assert_eq!(
            at(&[home, ("XDG_CONFIG_HOME", "/x")]),
            Some("/x/nautaz/engines.json".into())
        );
        assert_eq!(
            at(&[home, ("NAUTAZ_CONFIG_DIR", "/c")]),
            Some("/c/engines.json".into())
        );
        assert_eq!(at(&[]), None);
    }
}
