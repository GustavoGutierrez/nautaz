//! Spec 043-A: host side of the review groups. The pure model (presets, validation,
//! registry, synchronizers) lives in `nautaz_protocol::group`; this module keeps the saved
//! presets on disk (`<config>/viewports.json`, 0600, atomic) and the poll clock.

use nautaz_protocol::{CommandError, GROUP_SYNC_POLL_MS, GroupRegistry, PresetSet, ViewportPreset};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const PRESETS_FILE: &str = "viewports.json";

/// `<config>/viewports.json`, next to `artifacts.json` (same folder rules).
pub fn presets_path(get: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    crate::artifact_dirs::config_path(get).map(|path| path.with_file_name(PRESETS_FILE))
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedPresets {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    presets: BTreeMap<String, ViewportPreset>,
}

/// Reads the saved presets; a missing file is the defaults, an unreadable one is the
/// defaults plus a warning (never an error at startup).
pub fn load_presets(path: &Path) -> (PresetSet, Option<String>) {
    match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<SavedPresets>(&bytes) {
            Ok(saved) => (PresetSet::from_saved(saved.presets), None),
            Err(error) => (
                PresetSet::default(),
                Some(format!(
                    "{}: {error}; using the default presets",
                    path.display()
                )),
            ),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (PresetSet::default(), None),
        Err(error) => (
            PresetSet::default(),
            Some(format!(
                "{}: {error}; using the default presets",
                path.display()
            )),
        ),
    }
}

/// Writes the overrides (0600, atomic). No overrides = the file is removed.
pub fn save_presets(path: &Path, presets: &PresetSet) -> Result<(), CommandError> {
    let failed = |error: std::io::Error| {
        CommandError::new(
            "PRESETS_NOT_SAVED",
            format!("could not save {}: {error}", path.display()),
        )
    };
    if presets.saved().is_empty() {
        return match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failed(error)),
            _ => Ok(()),
        };
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    let saved = SavedPresets {
        version: 1,
        presets: presets.saved().clone(),
    };
    let tmp = path.with_extension(format!("json.{}.tmp", uuid::Uuid::new_v4()));
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(serde_json::to_string_pretty(&saved)?.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write().map_err(|error| {
        let _ = std::fs::remove_file(&tmp);
        failed(error)
    })
}

/// Groups, presets and the sync clock of one host.
#[derive(Debug, Default)]
pub struct GroupHost {
    pub registry: GroupRegistry,
    pub presets: PresetSet,
    /// Where `setPreset`/`resetPresets` persist (`None` = memory only, tests).
    pub presets_path: Option<PathBuf>,
    pub(crate) last_poll: Option<Instant>,
}

impl GroupHost {
    /// The presets saved for this user (`NAUTAZ_CONFIG_DIR`, XDG, HOME).
    pub fn with_saved_presets() -> Self {
        let path = presets_path(&|name| std::env::var_os(name));
        let mut host = Self::default();
        if let Some(path) = path {
            let (presets, warning) = load_presets(&path);
            if let Some(warning) = warning {
                tracing::warn!("{warning}");
            }
            host.presets = presets;
            host.presets_path = Some(path);
        }
        host
    }

    pub fn persist(&self) -> Result<(), CommandError> {
        match &self.presets_path {
            Some(path) => save_presets(path, &self.presets),
            None => Ok(()),
        }
    }

    /// `true` once per poll interval while some group syncs.
    pub fn poll_due(&mut self, now: Instant) -> bool {
        if !self.registry.any_sync() {
            self.last_poll = None;
            return false;
        }
        let due = self.last_poll.is_none_or(|last| {
            now.duration_since(last) >= Duration::from_millis(GROUP_SYNC_POLL_MS)
        });
        if due {
            self.last_poll = Some(now);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nautaz_protocol::default_preset;

    #[test]
    fn spec043_r01_presets_survive_a_restart_and_reset_removes_the_file() {
        let root = std::env::temp_dir().join(format!("nautaz-presets-{}", uuid::Uuid::new_v4()));
        let path = root.join("cfg").join(PRESETS_FILE);
        let (presets, warning) = load_presets(&path);
        assert!(warning.is_none());
        assert_eq!(presets, PresetSet::default());
        let mut presets = PresetSet::default();
        let phone = ViewportPreset {
            width: 412,
            height: 915,
            dpr: 2.625,
            touch: true,
        };
        presets.set("mobile", phone).unwrap();
        save_presets(&path, &presets).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let (loaded, _) = load_presets(&path);
        assert_eq!(loaded.get("mobile"), Some(phone));
        assert_eq!(loaded.get("tablet"), default_preset("tablet"));
        presets.reset(&[]).unwrap();
        save_presets(&path, &presets).unwrap();
        assert!(!path.exists());
        // A broken file is the defaults plus a warning, never a startup error.
        std::fs::write(&path, b"{not json").unwrap();
        let (loaded, warning) = load_presets(&path);
        assert_eq!(loaded, PresetSet::default());
        assert!(warning.unwrap().contains("default presets"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn spec043_presets_file_lives_next_to_the_artifacts_settings() {
        let get = |name: &str| (name == "NAUTAZ_CONFIG_DIR").then(|| OsString::from("/t/c"));
        assert_eq!(
            presets_path(&get),
            Some(PathBuf::from("/t/c").join(PRESETS_FILE))
        );
    }
}
