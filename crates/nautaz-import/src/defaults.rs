//! Which browser profile an import reads when the call does not say (spec 017).
//!
//! Precedence: explicit `from` > `--cookie-source` > `NAUTAZ_COOKIE_SOURCE` /
//! `NAUTAZ_COOKIE_SOURCE_DIR` > saved default (`<config>/cookies.json`) > auto-detection
//! (system default browser if supported and installed, else the first installed of
//! chrome, brave, chromium, edge, vivaldi). A partial `from` fills its gaps: only `profile`
//! keeps the default browser (or dir); only `browser` takes that browser's default profile
//! (the configured profile when the configured default is the same browser).
//!
//! A browser's default profile: `Local State` `profile.last_used` > `Default` > the only
//! profile.

use crate::source::{Catalog, Installation, display_name};
use nautaz_protocol::{BrowserKind, CommandError, ImportSource, ResolvedFrom, SourceVia};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const ENV_SOURCE: &str = "NAUTAZ_COOKIE_SOURCE";
pub const ENV_SOURCE_DIR: &str = "NAUTAZ_COOKIE_SOURCE_DIR";
pub const FLAG: &str = "--cookie-source";
pub const CONFIG_FILE: &str = "cookies.json";

/// `<browser>[:<profile>]` (flag and env). With `allow_profile_only`, `:<profile>` is
/// accepted (env, combined with `NAUTAZ_COOKIE_SOURCE_DIR`).
pub fn parse_source_spec(
    spec: &str,
    allow_profile_only: bool,
) -> Result<ImportSource, CommandError> {
    let invalid = || {
        CommandError::invalid_argument(format!(
            "cookie source {spec:?} must be <browser>[:<profile>] with browser one of chrome, brave, chromium, edge, vivaldi"
        ))
    };
    let (browser, profile) = match spec.trim().split_once(':') {
        Some((browser, profile)) => (browser.trim(), Some(profile.trim())),
        None => (spec.trim(), None),
    };
    let browser = if browser.is_empty() && allow_profile_only && profile.is_some() {
        None
    } else {
        Some(BrowserKind::parse(&browser.to_ascii_lowercase()).ok_or_else(invalid)?)
    };
    let profile = match profile {
        Some(profile) => {
            nautaz_protocol::validate_profile_name(profile)?;
            Some(profile.to_string())
        }
        None => None,
    };
    Ok(ImportSource {
        browser,
        profile,
        user_data_dir: None,
    })
}

/// A default source and where it was configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredDefault {
    pub source: ImportSource,
    pub via: SourceVia,
}

/// The configured inputs, read once per command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DefaultInputs {
    pub flag: Option<ImportSource>,
    pub env_source: Option<String>,
    pub env_dir: Option<String>,
    pub saved: Option<ImportSource>,
}
impl DefaultInputs {
    /// Highest-precedence configured default (flag > env > config). Invalid env values are
    /// an error (the user set them); a corrupt saved file was already ignored on load.
    pub fn configured(&self) -> Result<Option<ConfiguredDefault>, CommandError> {
        if let Some(flag) = &self.flag {
            return Ok(Some(ConfiguredDefault {
                source: flag.clone(),
                via: SourceVia::Flag,
            }));
        }
        let env_source = self.env_source.as_deref().filter(|v| !v.trim().is_empty());
        let env_dir = self.env_dir.as_deref().filter(|v| !v.trim().is_empty());
        if let Some(dir) = env_dir {
            nautaz_protocol::validate_user_data_dir(dir)?;
            let profile = match env_source {
                Some(spec) => parse_source_spec(spec, true)?.profile,
                None => None,
            };
            return Ok(Some(ConfiguredDefault {
                source: ImportSource {
                    browser: None,
                    profile,
                    user_data_dir: Some(dir.to_string()),
                },
                via: SourceVia::Env,
            }));
        }
        if let Some(spec) = env_source {
            return Ok(Some(ConfiguredDefault {
                source: parse_source_spec(spec, false)?,
                via: SourceVia::Env,
            }));
        }
        Ok(self.saved.clone().map(|source| ConfiguredDefault {
            source,
            via: SourceVia::Config,
        }))
    }
}

/// A source resolved to a concrete profile directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSource {
    pub installation: Installation,
    pub profile: String,
    pub from: ResolvedFrom,
}
impl ResolvedSource {
    pub fn profile_dir(&self) -> PathBuf {
        self.installation.user_data_dir.join(&self.profile)
    }
}

/// What auto-detection picks: the system default browser if installed with a resolvable
/// profile, else the first installed one in [`BrowserKind::ALL`] order.
pub fn auto_detect(catalog: &dyn Catalog) -> Option<(Installation, String)> {
    let order = catalog.system_default().into_iter().chain(BrowserKind::ALL);
    for browser in order {
        if let Some(installation) = catalog.installation(browser)
            && let Some(profile) = installation.default_profile()
        {
            return Some((installation, profile));
        }
    }
    None
}

/// Every installed browser (for `sources` and `COOKIE_NO_SOURCE` details).
pub fn detected(catalog: &dyn Catalog) -> Vec<Value> {
    BrowserKind::ALL
        .into_iter()
        .filter_map(|browser| catalog.installation(browser))
        .map(|installation| {
            json!({
                "browser": installation.browser,
                "profiles": installation.profile_dirs(),
                "lastUsed": installation.last_used,
            })
        })
        .collect()
}

fn source_not_found(what: String) -> CommandError {
    CommandError::new("COOKIE_SOURCE_NOT_FOUND", format!("{what} was not found"))
}

fn installation_of(
    catalog: &dyn Catalog,
    browser: Option<BrowserKind>,
    dir: Option<&str>,
) -> Result<Installation, CommandError> {
    match (dir, browser) {
        (Some(dir), _) => catalog
            .installation_at(Path::new(dir))
            .ok_or_else(|| source_not_found("the user data dir".into())),
        (None, Some(browser)) => catalog.installation(browser).ok_or_else(|| {
            source_not_found(format!(
                "{} (no user data dir for this user)",
                display_name(browser)
            ))
        }),
        (None, None) => unreachable!("callers pass a browser or a dir"),
    }
}

fn pick_profile(installation: &Installation, wanted: Option<&str>) -> Result<String, CommandError> {
    let profiles = json!({"profiles": installation.profile_dirs()});
    match wanted {
        Some(profile) if installation.has_profile(profile) => Ok(profile.to_string()),
        Some(profile) => Err(CommandError::new(
            "COOKIE_PROFILE_NOT_FOUND",
            format!("profile {profile:?} does not exist in this browser"),
        )
        .with_details(profiles)),
        None => installation.default_profile().ok_or_else(|| {
            CommandError::new(
                "COOKIE_PROFILE_NOT_FOUND",
                "several profiles and none marked as last used; pass from.profile",
            )
            .with_details(profiles)
        }),
    }
}

fn no_source(catalog: &dyn Catalog) -> CommandError {
    CommandError::new(
        "COOKIE_NO_SOURCE",
        "no Chromium-based browser profile was found; pass from or set a default (cookies setDefault, --cookie-source, NAUTAZ_COOKIE_SOURCE)",
    )
    .with_details(json!({"detected": detected(catalog)}))
}

/// Resolve a source (`explicit` = the call's `from`) against the configured default and
/// auto-detection.
pub fn resolve(
    explicit: Option<&ImportSource>,
    configured: Option<&ConfiguredDefault>,
    catalog: &dyn Catalog,
) -> Result<ResolvedSource, CommandError> {
    // (source, via, hinted profile for an explicit browser equal to the configured one)
    let (source, via) = match explicit {
        Some(explicit) => (explicit.clone(), SourceVia::Explicit),
        None => match configured {
            Some(configured) => (configured.source.clone(), configured.via),
            None => {
                let (installation, profile) =
                    auto_detect(catalog).ok_or_else(|| no_source(catalog))?;
                return Ok(finish(installation, profile, SourceVia::Auto, false));
            }
        },
    };
    let explicit_dir = source.user_data_dir.is_some();
    if source.user_data_dir.is_some() || source.browser.is_some() {
        let installation =
            installation_of(catalog, source.browser, source.user_data_dir.as_deref())?;
        let hinted = match (&source.profile, configured, via) {
            (None, Some(configured), SourceVia::Explicit)
                if source.browser.is_some() && configured.source.browser == source.browser =>
            {
                configured.source.profile.clone()
            }
            _ => None,
        };
        let wanted = source.profile.clone().or(hinted);
        let profile = pick_profile(&installation, wanted.as_deref())?;
        return Ok(finish(installation, profile, via, explicit_dir));
    }
    // Only a profile: the browser (or dir) comes from the configured default, else auto.
    let base = match (via, configured) {
        (SourceVia::Explicit, Some(configured))
            if configured.source.browser.is_some() || configured.source.user_data_dir.is_some() =>
        {
            Some(&configured.source)
        }
        _ => None,
    };
    let (installation, explicit_dir) = match base {
        Some(base) => (
            installation_of(catalog, base.browser, base.user_data_dir.as_deref())?,
            base.user_data_dir.is_some(),
        ),
        None => (
            auto_detect(catalog)
                .map(|(installation, _)| installation)
                .ok_or_else(|| no_source(catalog))?,
            false,
        ),
    };
    let profile = pick_profile(&installation, source.profile.as_deref())?;
    Ok(finish(installation, profile, via, explicit_dir))
}

fn finish(
    installation: Installation,
    profile: String,
    via: SourceVia,
    explicit_dir: bool,
) -> ResolvedSource {
    let from = ResolvedFrom {
        browser: if explicit_dir {
            None
        } else {
            installation.browser
        },
        user_data_dir: explicit_dir.then(|| installation.user_data_dir.display().to_string()),
        profile: profile.clone(),
        via,
    };
    ResolvedSource {
        installation,
        profile,
        from,
    }
}

/// `<config>/cookies.json`: `$NAUTAZ_CONFIG_DIR`, `$XDG_CONFIG_HOME/nautaz`, `~/.config/nautaz`,
/// `%APPDATA%\nautaz` (Windows, spec 042-C).
pub fn config_path(get: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let non_empty = |name: &str| get(name).filter(|v| !v.trim().is_empty());
    if let Some(dir) = non_empty("NAUTAZ_CONFIG_DIR") {
        return Some(PathBuf::from(dir).join(CONFIG_FILE));
    }
    if let Some(xdg) = non_empty("XDG_CONFIG_HOME").map(PathBuf::from)
        && xdg.is_absolute()
    {
        return Some(xdg.join("nautaz").join(CONFIG_FILE));
    }
    if let Some(home) = non_empty("HOME") {
        return Some(PathBuf::from(home).join(".config/nautaz").join(CONFIG_FILE));
    }
    non_empty("APPDATA").map(|dir| PathBuf::from(dir).join("nautaz").join(CONFIG_FILE))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigFile {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_source: Option<ImportSource>,
}

/// The saved default (`None` when missing, unreadable, corrupt or invalid).
pub fn load_saved(path: &Path) -> Option<ImportSource> {
    let file: ConfigFile = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let source = file.default_source?;
    (file.version == 1 && source.validate().is_ok()).then_some(source)
}

/// Write (or with `None`, forget) the saved default: atomic, file 0600, dir 0700.
pub fn save(path: &Path, source: Option<&ImportSource>) -> Result<(), CommandError> {
    let failed = |error: std::io::Error| {
        CommandError::new(
            "COOKIE_CONFIG_UNWRITABLE",
            format!("cannot write {}: {error}", path.display()),
        )
    };
    let Some(source) = source else {
        return match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(failed(error)),
        };
    };
    let dir = path
        .parent()
        .ok_or_else(|| failed(std::io::Error::other("no parent")))?;
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(failed)?;
    let bytes = serde_json::to_vec_pretty(&ConfigFile {
        version: 1,
        default_source: Some(source.clone()),
    })
    .expect("config serializes");
    let tmp = dir.join(format!(".{CONFIG_FILE}.tmp-{}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(&tmp).map_err(failed)?, &bytes).map_err(failed)?;
    std::fs::rename(&tmp, path).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::ProfileEntry;
    use std::collections::HashMap;

    struct Fake {
        browsers: HashMap<BrowserKind, Installation>,
        dirs: HashMap<PathBuf, Installation>,
        system: Option<BrowserKind>,
    }
    fn inst(
        browser: Option<BrowserKind>,
        dir: &str,
        profiles: &[&str],
        last: Option<&str>,
    ) -> Installation {
        Installation {
            browser,
            user_data_dir: dir.into(),
            profiles: profiles
                .iter()
                .map(|p| ProfileEntry {
                    dir: p.to_string(),
                    name: None,
                })
                .collect(),
            last_used: last.map(str::to_string),
        }
    }
    impl Fake {
        fn new() -> Self {
            let mut browsers = HashMap::new();
            browsers.insert(
                BrowserKind::Chrome,
                inst(
                    Some(BrowserKind::Chrome),
                    "/c",
                    &["Default", "Profile 1", "Profile 2"],
                    Some("Profile 1"),
                ),
            );
            browsers.insert(
                BrowserKind::Brave,
                inst(Some(BrowserKind::Brave), "/b", &["Default"], None),
            );
            let mut dirs = HashMap::new();
            dirs.insert(
                PathBuf::from("/syn"),
                inst(None, "/syn", &["Default", "Work"], None),
            );
            Self {
                browsers,
                dirs,
                system: None,
            }
        }
    }
    impl Catalog for Fake {
        fn installation(&self, browser: BrowserKind) -> Option<Installation> {
            self.browsers.get(&browser).cloned()
        }
        fn installation_at(&self, dir: &Path) -> Option<Installation> {
            self.dirs.get(dir).cloned()
        }
        fn system_default(&self) -> Option<BrowserKind> {
            self.system
        }
    }
    fn src(browser: Option<BrowserKind>, profile: Option<&str>, dir: Option<&str>) -> ImportSource {
        ImportSource {
            browser,
            profile: profile.map(str::to_string),
            user_data_dir: dir.map(str::to_string),
        }
    }
    fn conf(source: ImportSource, via: SourceVia) -> ConfiguredDefault {
        ConfiguredDefault { source, via }
    }
    fn short(r: &ResolvedSource) -> (Option<BrowserKind>, Option<String>, String, SourceVia) {
        (
            r.from.browser,
            r.from.user_data_dir.clone(),
            r.from.profile.clone(),
            r.from.via,
        )
    }
    use BrowserKind::*;

    // Unix paths ("/x" is not absolute on Windows); the crate reads Linux profiles.
    #[cfg(unix)]
    #[test]
    fn s017_r10_precedence_flag_env_config() {
        let flag = src(Some(Brave), None, None);
        let inputs = DefaultInputs {
            flag: Some(flag.clone()),
            env_source: Some("chrome:Profile 2".into()),
            env_dir: None,
            saved: Some(src(Some(Chromium), None, None)),
        };
        assert_eq!(
            inputs.configured().unwrap().unwrap(),
            conf(flag, SourceVia::Flag)
        );
        let inputs = DefaultInputs {
            flag: None,
            ..inputs
        };
        assert_eq!(
            inputs.configured().unwrap().unwrap(),
            conf(src(Some(Chrome), Some("Profile 2"), None), SourceVia::Env)
        );
        let inputs = DefaultInputs {
            env_source: None,
            ..inputs
        };
        assert_eq!(inputs.configured().unwrap().unwrap().via, SourceVia::Config);
        let inputs = DefaultInputs {
            saved: None,
            ..inputs
        };
        assert_eq!(inputs.configured().unwrap(), None);
        // Env dir (+ optional :profile from NAUTAZ_COOKIE_SOURCE) beats the env browser.
        let inputs = DefaultInputs {
            env_dir: Some("/syn".into()),
            env_source: Some(":Work".into()),
            ..Default::default()
        };
        assert_eq!(
            inputs.configured().unwrap().unwrap(),
            conf(src(None, Some("Work"), Some("/syn")), SourceVia::Env)
        );
        let bad = DefaultInputs {
            env_source: Some("firefox".into()),
            ..Default::default()
        };
        assert_eq!(bad.configured().unwrap_err().code, "INVALID_ARGUMENT");
        let bad = DefaultInputs {
            env_dir: Some("relative".into()),
            ..Default::default()
        };
        assert!(bad.configured().is_err());
    }

    #[test]
    fn s017_r10_source_specs() {
        assert_eq!(
            parse_source_spec("chrome", false).unwrap(),
            src(Some(Chrome), None, None)
        );
        assert_eq!(
            parse_source_spec("Brave:Profile 1", false).unwrap(),
            src(Some(Brave), Some("Profile 1"), None)
        );
        assert_eq!(
            parse_source_spec(":Default", true).unwrap(),
            src(None, Some("Default"), None)
        );
        assert!(parse_source_spec(":Default", false).is_err());
        assert!(parse_source_spec("opera", false).is_err());
        assert!(parse_source_spec("chrome:../x", false).is_err());
        assert!(parse_source_spec("", false).is_err());
    }

    #[test]
    fn s017_r10_explicit_beats_default_and_fills_gaps() {
        let fake = Fake::new();
        let brave_default = conf(src(Some(Brave), None, None), SourceVia::Config);
        // Full explicit source.
        let r = resolve(
            Some(&src(Some(Chrome), Some("Profile 2"), None)),
            Some(&brave_default),
            &fake,
        )
        .unwrap();
        assert_eq!(
            short(&r),
            (Some(Chrome), None, "Profile 2".into(), SourceVia::Explicit)
        );
        assert_eq!(r.profile_dir(), PathBuf::from("/c/Profile 2"));
        // Only browser: that browser's default profile (last used).
        let r = resolve(
            Some(&src(Some(Chrome), None, None)),
            Some(&brave_default),
            &fake,
        )
        .unwrap();
        assert_eq!(
            short(&r),
            (Some(Chrome), None, "Profile 1".into(), SourceVia::Explicit)
        );
        // Only browser, same as the configured one: the configured profile.
        let chrome_p2 = conf(src(Some(Chrome), Some("Profile 2"), None), SourceVia::Env);
        let r = resolve(
            Some(&src(Some(Chrome), None, None)),
            Some(&chrome_p2),
            &fake,
        )
        .unwrap();
        assert_eq!(r.from.profile, "Profile 2");
        // Only profile: the default browser.
        let r = resolve(
            Some(&src(None, Some("Default"), None)),
            Some(&chrome_p2),
            &fake,
        )
        .unwrap();
        assert_eq!(
            short(&r),
            (Some(Chrome), None, "Default".into(), SourceVia::Explicit)
        );
        // Only profile with a dir default: the same dir.
        let dir_default = conf(src(None, None, Some("/syn")), SourceVia::Env);
        let r = resolve(
            Some(&src(None, Some("Work"), None)),
            Some(&dir_default),
            &fake,
        )
        .unwrap();
        assert_eq!(
            short(&r),
            (
                None,
                Some("/syn".into()),
                "Work".into(),
                SourceVia::Explicit
            )
        );
        // Explicit dir: profile by the dir's rules, dir echoed.
        let r = resolve(Some(&src(None, None, Some("/syn"))), None, &fake).unwrap();
        assert_eq!(
            short(&r),
            (
                None,
                Some("/syn".into()),
                "Default".into(),
                SourceVia::Explicit
            )
        );
    }

    #[test]
    fn s017_r10_configured_and_auto() {
        let mut fake = Fake::new();
        let r = resolve(
            None,
            Some(&conf(src(Some(Brave), None, None), SourceVia::Flag)),
            &fake,
        )
        .unwrap();
        assert_eq!(
            short(&r),
            (Some(Brave), None, "Default".into(), SourceVia::Flag)
        );
        let r = resolve(
            None,
            Some(&conf(src(None, Some("Work"), Some("/syn")), SourceVia::Env)),
            &fake,
        )
        .unwrap();
        assert_eq!(
            short(&r),
            (None, Some("/syn".into()), "Work".into(), SourceVia::Env)
        );
        // Auto: first installed in order when the system default is unsupported.
        let r = resolve(None, None, &fake).unwrap();
        assert_eq!(
            short(&r),
            (Some(Chrome), None, "Profile 1".into(), SourceVia::Auto)
        );
        // Auto: the system default browser when installed.
        fake.system = Some(Brave);
        let r = resolve(None, None, &fake).unwrap();
        assert_eq!(
            short(&r),
            (Some(Brave), None, "Default".into(), SourceVia::Auto)
        );
        // System default not installed: fall back to the order.
        fake.system = Some(Vivaldi);
        assert_eq!(
            resolve(None, None, &fake).unwrap().from.browser,
            Some(Chrome)
        );
    }

    #[test]
    fn s017_r10_errors_name_what_is_missing() {
        let fake = Fake::new();
        let e = resolve(Some(&src(Some(Edge), None, None)), None, &fake).unwrap_err();
        assert_eq!(e.code, "COOKIE_SOURCE_NOT_FOUND");
        let e = resolve(Some(&src(None, None, Some("/nope"))), None, &fake).unwrap_err();
        assert_eq!(e.code, "COOKIE_SOURCE_NOT_FOUND");
        let e = resolve(
            Some(&src(Some(Chrome), Some("Profile 9"), None)),
            None,
            &fake,
        )
        .unwrap_err();
        assert_eq!(e.code, "COOKIE_PROFILE_NOT_FOUND");
        assert_eq!(
            e.details.unwrap()["profiles"],
            json!(["Default", "Profile 1", "Profile 2"])
        );
        let empty = Fake {
            browsers: HashMap::new(),
            dirs: HashMap::new(),
            system: Some(Chrome),
        };
        let e = resolve(None, None, &empty).unwrap_err();
        assert_eq!(e.code, "COOKIE_NO_SOURCE");
        assert_eq!(e.details.unwrap()["detected"], json!([]));
        let e = resolve(Some(&src(None, Some("Default"), None)), None, &empty).unwrap_err();
        assert_eq!(e.code, "COOKIE_NO_SOURCE");
        // A configured default that vanished is reported as such, not silently replaced.
        let e = resolve(
            None,
            Some(&conf(src(Some(Vivaldi), None, None), SourceVia::Config)),
            &fake,
        )
        .unwrap_err();
        assert_eq!(e.code, "COOKIE_SOURCE_NOT_FOUND");
    }

    // Unix paths ("/x" is not absolute on Windows); the crate reads Linux profiles.
    #[cfg(unix)]
    #[test]
    fn s017_r11_saved_default_round_trip() {
        let tmp = crate::source::testutil::TempDir::new("config");
        let get = |name: &str| {
            (name == "NAUTAZ_CONFIG_DIR").then(|| tmp.path().join("nz").display().to_string())
        };
        let path = config_path(&get).unwrap();
        assert!(path.ends_with("nz/cookies.json"));
        assert_eq!(load_saved(&path), None);
        let source = src(Some(Brave), Some("Profile 1"), None);
        save(&path, Some(&source)).unwrap();
        assert_eq!(load_saved(&path), Some(source));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        save(&path, None).unwrap();
        assert_eq!(load_saved(&path), None);
        save(&path, None).unwrap();
        std::fs::write(&path, b"{not json").unwrap();
        assert_eq!(load_saved(&path), None);
        let xdg = |name: &str| match name {
            "XDG_CONFIG_HOME" => Some("/x".to_string()),
            "HOME" => Some("/h".to_string()),
            _ => None,
        };
        assert_eq!(
            config_path(&xdg),
            Some(PathBuf::from("/x/nautaz/cookies.json"))
        );
        // Spec 042-C: Windows has no HOME or XDG; %APPDATA%\nautaz like the other files.
        let windows = |name: &str| (name == "APPDATA").then(|| "/ad".to_string());
        assert_eq!(
            config_path(&windows),
            Some(PathBuf::from("/ad/nautaz/cookies.json"))
        );
    }
}
