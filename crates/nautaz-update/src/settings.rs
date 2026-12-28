//! Spec 059: `<config>/updates.json`, what the user decided about updates and the newest
//! version this copy has seen; and when Nautaz may look for updates by itself.

use crate::version::Version;
use crate::{Result, UpdateError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const SETTINGS_FILE: &str = "updates.json";
pub const ENV_NO_CHECK: &str = "NAUTAZ_NO_UPDATE_CHECK";
/// Between two automatic checks of a process that stays open.
pub const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub auto_check: bool,
    /// The version the user does not want to hear about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
    /// Newest version a signed release named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub newest_seen: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_check: true,
            skipped: None,
            newest_seen: None,
            extra: Map::new(),
        }
    }
}

/// `$NAUTAZ_CONFIG_DIR`, `$XDG_CONFIG_HOME/nautaz` or `~/.config/nautaz`, as for the other
/// settings.
pub fn path(get: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let non_empty = |name: &str| get(name).filter(|value| !value.trim().is_empty());
    if let Some(dir) = non_empty("NAUTAZ_CONFIG_DIR") {
        return Some(PathBuf::from(dir).join(SETTINGS_FILE));
    }
    let base = non_empty("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| non_empty("HOME").map(|home| PathBuf::from(home).join(".config")))
        .or_else(|| non_empty("APPDATA").map(PathBuf::from))?;
    Some(base.join("nautaz").join(SETTINGS_FILE))
}

impl Settings {
    /// A missing file means the defaults; one that cannot be read is an error, so a broken
    /// file never turns the checks on again by itself.
    pub fn load(path: &Path) -> Result<Self> {
        let invalid = |why: String| {
            UpdateError::new(
                "UPDATE_SETTINGS_INVALID",
                format!("{}: {why}", path.display()),
            )
        };
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| invalid(error.to_string())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(invalid(error.to_string())),
        }
    }

    /// Written whole: a reader sees the old file or the new one.
    pub fn save(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self).expect("settings serialize");
        let write = || {
            let dir = path.parent().unwrap_or(Path::new("."));
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder.create(dir)?;
            let tmp = dir.join(format!(".{SETTINGS_FILE}.tmp-{}", std::process::id()));
            std::fs::write(&tmp, &bytes)?;
            std::fs::rename(&tmp, path)
        };
        write().map_err(|error| {
            UpdateError::new("UPDATE_IO", format!("write {}: {error}", path.display()))
        })
    }

    pub fn seen(&self) -> Option<Version> {
        Version::parse(self.newest_seen.as_deref()?).ok()
    }

    /// Remembers the newest version seen; `true` if it changed.
    pub fn remember(&mut self, version: &Version) -> bool {
        let newer = self.seen().is_none_or(|seen| *version > seen);
        if newer {
            self.newest_seen = Some(version.to_string());
        }
        newer
    }
}

/// Why Nautaz does not look for updates by itself; `None` if it does. A check the user asks
/// for ignores all of this.
pub fn why_not_automatic(
    settings: &Settings,
    executable: Option<&Path>,
    get: &dyn Fn(&str) -> Option<String>,
) -> Option<&'static str> {
    let on = |name: &str| {
        get(name).is_some_and(|value| !matches!(value.trim(), "" | "0" | "false" | "no"))
    };
    if on(ENV_NO_CHECK) {
        return Some("environment");
    }
    if on("CI") {
        return Some("ci");
    }
    if !settings.auto_check {
        return Some("setting");
    }
    if executable.is_none_or(is_development) {
        return Some("development");
    }
    None
}

/// Run straight from Cargo's `target/`.
pub fn is_development(executable: &Path) -> bool {
    executable
        .ancestors()
        .skip(1)
        .take(5)
        .any(|dir| dir.file_name().is_some_and(|name| name == "target"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    const INSTALLED: &str = "/opt/nautaz/lib/nautaz/nautaz";

    fn why(settings: &Settings, exe: &str, env: &[(&str, &str)]) -> Option<&'static str> {
        why_not_automatic(settings, Some(Path::new(exe)), &|name| {
            env.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    }

    #[test]
    fn a02_when_nautaz_checks_by_itself() {
        let on = Settings::default();
        assert_eq!(why(&on, INSTALLED, &[]), None);
        assert_eq!(why(&on, INSTALLED, &[("CI", "")]), None);
        assert_eq!(why(&on, INSTALLED, &[("CI", "true")]), Some("ci"));
        assert_eq!(
            why(&on, INSTALLED, &[(ENV_NO_CHECK, "1")]),
            Some("environment")
        );
        assert_eq!(why(&on, INSTALLED, &[(ENV_NO_CHECK, "0")]), None);
        let off = Settings {
            auto_check: false,
            ..Settings::default()
        };
        assert_eq!(why(&off, INSTALLED, &[]), Some("setting"));
        for exe in ["/src/target/debug/nautaz", "/src/target/x86/release/nautaz"] {
            assert_eq!(why(&on, exe, &[]), Some("development"));
        }
    }

    #[test]
    fn a02_settings_survive_and_a_broken_file_is_not_the_defaults() {
        let temp = TempDir::new("settings");
        let path = temp.path().join("c").join(SETTINGS_FILE);
        assert_eq!(Settings::load(&path).unwrap(), Settings::default());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"autoCheck":false,"later":7}"#).unwrap();
        let mut settings = Settings::load(&path).unwrap();
        settings.skipped = Some("0.12.0".into());
        settings.save(&path).unwrap();
        let read = Settings::load(&path).unwrap();
        assert_eq!(read, settings);
        assert_eq!(read.extra["later"], 7);
        std::fs::write(&path, "{").unwrap();
        assert_eq!(
            Settings::load(&path).unwrap_err().code,
            "UPDATE_SETTINGS_INVALID"
        );
    }

    #[test]
    fn a01_the_newest_version_seen_only_goes_up() {
        let v = |text| Version::parse(text).unwrap();
        let mut settings = Settings::default();
        assert!(settings.remember(&v("0.12.0")));
        assert!(!settings.remember(&v("0.11.0")));
        assert!(!settings.remember(&v("0.12.0")));
        assert_eq!(settings.seen(), Some(v("0.12.0")));
    }
}
