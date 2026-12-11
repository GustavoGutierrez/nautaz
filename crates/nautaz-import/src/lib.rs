//! Spec 017: read state from installed Chromium-based browser profiles. Linux is verified;
//! spec 042-C adds the Windows and macOS layouts and keys ([`platform`]), offered only as a
//! preview until they are verified on real systems.
//!
//! Layers (designed so future stores plug in without touching the source layer):
//! - [`source`]: browsers, user data dirs, profiles, system default, private copies.
//! - [`defaults`]: default source precedence and the saved `cookies.json`.
//! - [`crypto`] + [`keyring`]: Chromium `os_crypt` (`v10`/`v11`) and the Secret Service.
//! - [`cookies`]: the cookie store reader (the only store implemented today).
//! - [`state_key`] (spec 033): encrypted state files with a key in the Secret Service.
//! - [`web_storage`] (spec 040): `localStorage`/`sessionStorage` (LevelDB) of a profile.
//!
//! No CEF here. No value of any cookie or key reaches `Debug`, errors or logs.

pub mod cookies;
pub mod credentials;
pub mod crypto;
pub mod defaults;
pub mod keyring;
pub mod platform;
pub mod source;
pub mod state_key;
pub mod web_storage;

pub use cookies::{ImportOptions, ImportReport, ImportedCookie, Priority, SameSite};
pub use defaults::{ConfiguredDefault, DefaultInputs, ResolvedSource};
pub use keyring::{Keyring, SecretService, SystemKeyring};
pub use source::{Catalog, SystemCatalog};

use nautaz_protocol::{
    BrowserKind, CommandError, CookiesQuery, ImportSource, ImportStore, ResolvedFrom, StorageArea,
    StorageBudget, WebStorageRules, WebStorageSelection, select_web_storage,
};
use serde_json::{Value, json};

/// Platforms where importing is verified (`capabilities.cookies.platforms`).
pub const PLATFORMS: [&str; 1] = ["linux"];
/// Spec 042-C: platforms whose readers are built but wait for the manual test; importing
/// there needs `NAUTAZ_COOKIE_IMPORT_PREVIEW=1`.
pub const PREVIEW_PLATFORMS: [&str; 2] = ["windows", "macos"];

fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Whether `cookies import` runs in this process (spec 042-C).
pub fn availability() -> platform::Availability {
    platform::current_availability(&process_env)
}

/// `cookies import` here: available, or `COOKIE_UNSUPPORTED_PLATFORM` with the reason and
/// the alternative (signing in by hand in a QA profile).
pub fn require_supported() -> Result<(), CommandError> {
    let availability = availability();
    if availability.import {
        return Ok(());
    }
    Err(CommandError::new(
        "COOKIE_UNSUPPORTED_PLATFORM",
        availability
            .message()
            .unwrap_or("importing is not available here"),
    )
    .with_details(availability.to_json()))
}

/// `cookies sources`/`default`/`setDefault` (discovery only, never a value) run wherever
/// the browser layout is known.
pub fn require_discovery() -> Result<(), CommandError> {
    match platform::Platform::current() {
        Some(_) => Ok(()),
        None => Err(CommandError::new(
            "COOKIE_UNSUPPORTED_PLATFORM",
            "browser profiles are not known on this system",
        )
        .with_details(availability().to_json())),
    }
}

/// Read the configured inputs (flag from startup, env, saved file).
pub fn inputs(flag: Option<&ImportSource>, get: &dyn Fn(&str) -> Option<String>) -> DefaultInputs {
    DefaultInputs {
        flag: flag.cloned(),
        env_source: get(defaults::ENV_SOURCE),
        env_dir: get(defaults::ENV_SOURCE_DIR),
        saved: defaults::config_path(get).and_then(|path| defaults::load_saved(&path)),
    }
}

/// Cookies (and, spec 040, web storage) of the resolved profile, ready to set (values only
/// inside `cookies` and the storage items).
#[derive(Debug)]
pub struct PreparedImport {
    pub cookies: Vec<ImportedCookie>,
    pub report: ImportReport,
    pub resolved: ResolvedFrom,
    /// Spec 040: selected `localStorage`, when `include` has it.
    pub local_storage: Option<WebStorageSelection>,
    /// Spec 040: selected `sessionStorage`, when `include` has it.
    pub session_storage: Option<WebStorageSelection>,
}

/// Resolve the source of `query` (an `import`) and read its cookies.
pub fn prepare_import(
    query: &CookiesQuery,
    inputs: &DefaultInputs,
    catalog: &dyn Catalog,
    keyring: &dyn Keyring,
) -> Result<PreparedImport, CommandError> {
    require_supported()?;
    let configured = inputs.configured()?;
    let resolved = defaults::resolve(query.from.as_ref(), configured.as_ref(), catalog)?;
    let options = ImportOptions {
        domains: if query.all_domains() {
            None
        } else {
            Some(query.domain_filters()?)
        },
        include_session: query.include_session.unwrap_or(true),
        now: cookies::now_chromium_us(),
        browser: resolved.installation.browser,
        allowance: query.sensitive_allowance()?,
        platform: platform::Platform::current().expect("import is available"),
        user_data_dir: resolved.installation.user_data_dir.clone(),
    };
    let stores = query.import_stores()?;
    let profile_dir = resolved.profile_dir();
    // Spec 040: everything is read before anything is applied, so a store that cannot be
    // read fails the whole import with nothing changed in the space.
    let (cookies, mut report) = if stores.contains(&ImportStore::Cookies) {
        cookies::read_profile_cookies(&profile_dir, &options, keyring)?
    } else {
        (Vec::new(), ImportReport::default())
    };
    let wanted_origins = query.import_origins()?;
    let mut budget = StorageBudget::new(query.storage_budget_bytes());
    let mut select = |area: StorageArea| -> Result<Option<WebStorageSelection>, CommandError> {
        let store = match area {
            StorageArea::Local => ImportStore::LocalStorage,
            StorageArea::Session => ImportStore::SessionStorage,
        };
        if !stores.contains(&store) {
            return Ok(None);
        }
        let decoded = web_storage::read_area(&profile_dir, area)?;
        let rules = WebStorageRules {
            domains: options.domains.as_deref(),
            origins: wanted_origins.as_deref(),
            allowance: &options.allowance,
        };
        Ok(Some(select_web_storage(
            decoded,
            &rules,
            &mut budget,
            &mut report.policy,
        )))
    };
    let local_storage = select(StorageArea::Local)?;
    let session_storage = select(StorageArea::Session)?;
    Ok(PreparedImport {
        cookies,
        report,
        resolved: resolved.from,
        local_storage,
        session_storage,
    })
}

fn error_json(error: &CommandError) -> Value {
    json!({"code": error.code, "message": error.message})
}

/// `cookies sources`: installed browsers, profiles, last used and the effective default.
pub fn sources_report(
    inputs: &DefaultInputs,
    catalog: &dyn Catalog,
) -> Result<Value, CommandError> {
    require_discovery()?;
    let effective = inputs
        .configured()
        .and_then(|configured| defaults::resolve(None, configured.as_ref(), catalog));
    let browsers: Vec<Value> = BrowserKind::ALL
        .into_iter()
        .map(|browser| {
            let installation = catalog.installation(browser);
            let is_default = |profile: Option<&str>| {
                effective.as_ref().is_ok_and(|resolved| {
                    resolved.from.browser == Some(browser)
                        && resolved.from.user_data_dir.is_none()
                        && profile.is_none_or(|p| p == resolved.profile)
                })
            };
            let profiles: Vec<Value> = installation
                .iter()
                .flat_map(|installation| &installation.profiles)
                .map(|profile| {
                    json!({
                        "dir": profile.dir,
                        "name": profile.name,
                        "default": is_default(Some(&profile.dir)),
                    })
                })
                .collect();
            json!({
                "browser": browser,
                "name": source::display_name(browser),
                "installed": installation.is_some(),
                "lastUsed": installation.as_ref().and_then(|i| i.last_used.clone()),
                "default": is_default(None),
                "profiles": profiles,
            })
        })
        .collect();
    let mut report = json!({
        "platform": std::env::consts::OS,
        // Spec 042-C: whether `import` runs here, and the alternative when it does not.
        "import": availability().to_json(),
        "browsers": browsers,
        "systemDefaultBrowser": catalog.system_default(),
    });
    match effective {
        Ok(resolved) => report["default"] = json!(resolved.from),
        Err(error) => {
            report["default"] = Value::Null;
            report["defaultError"] = error_json(&error);
        }
    }
    Ok(report)
}

/// `cookies default`: the effective default, how it was configured and the auto pick.
pub fn default_report(
    inputs: &DefaultInputs,
    catalog: &dyn Catalog,
) -> Result<Value, CommandError> {
    require_discovery()?;
    let configured = inputs.configured();
    let auto = defaults::auto_detect(catalog).map(
        |(installation, profile)| json!({"browser": installation.browser, "profile": profile}),
    );
    let mut report = json!({
        "saved": inputs.saved,
        "auto": auto,
        "precedence": ["explicit", "flag", "env", "config", "auto"],
    });
    match configured {
        Ok(configured) => {
            report["configured"] = configured
                .as_ref()
                .map_or(Value::Null, |c| json!({"source": c.source, "via": c.via}));
            match defaults::resolve(None, configured.as_ref(), catalog) {
                Ok(resolved) => report["effective"] = json!(resolved.from),
                Err(error) => {
                    report["effective"] = Value::Null;
                    report["error"] = error_json(&error);
                }
            }
        }
        Err(error) => {
            report["configured"] = Value::Null;
            report["effective"] = Value::Null;
            report["error"] = error_json(&error);
        }
    }
    Ok(report)
}

/// `cookies setDefault`: validate that `from` resolves, then persist it as given (a saved
/// browser without profile keeps following that browser's last used profile).
pub fn set_default(
    query: &CookiesQuery,
    inputs: &DefaultInputs,
    catalog: &dyn Catalog,
    get: &dyn Fn(&str) -> Option<String>,
) -> Result<Value, CommandError> {
    require_discovery()?;
    let path = defaults::config_path(get).ok_or_else(|| {
        CommandError::new(
            "COOKIE_CONFIG_UNWRITABLE",
            "no NAUTAZ_CONFIG_DIR, XDG_CONFIG_HOME or HOME to store the default",
        )
    })?;
    let saved = if query.reset == Some(true) {
        None
    } else {
        let source = query.from.clone().expect("validated: from or reset");
        // Profile-only defaults complete with auto-detection; must resolve now.
        defaults::resolve(Some(&source), None, catalog)?;
        Some(source)
    };
    defaults::save(&path, saved.as_ref())?;
    let after = DefaultInputs {
        saved: saved.clone(),
        ..inputs.clone()
    };
    let mut report = default_report(&after, catalog)?;
    report["saved"] = json!(saved);
    report["reset"] = json!(saved.is_none());
    let overridden = [
        (after.flag.is_some(), "flag"),
        (
            after
                .env_dir
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
                || after
                    .env_source
                    .as_deref()
                    .is_some_and(|v| !v.trim().is_empty()),
            "env",
        ),
    ]
    .into_iter()
    .find(|(set, _)| *set)
    .map(|(_, via)| via);
    report["overriddenBy"] = json!(overridden);
    Ok(report)
}

// The import test reads a Linux profile layout through the verified path.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    struct NoKeyring;
    impl Keyring for NoKeyring {
        fn password(
            &self,
            _browser: BrowserKind,
            _user_data_dir: &std::path::Path,
        ) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, CommandError> {
            panic!("a web-storage-only import never asks the keyring")
        }
    }

    fn query(params: Value) -> CookiesQuery {
        let query: CookiesQuery = serde_json::from_value(params).unwrap();
        query.validate().unwrap();
        query
    }

    fn fixture_root() -> String {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/web-storage")
            .display()
            .to_string()
    }

    #[test]
    fn s040_r10_prepare_reads_web_storage_without_cookies_or_keyring() {
        let catalog = SystemCatalog::from_env(&|_| None);
        let prepared = prepare_import(
            &query(
                json!({"action":"import","space":"s","domains":["localhost"],
                "include":["localStorage","sessionStorage"],
                "origins":["http://localhost:47801"],
                "from":{"userDataDir": fixture_root(), "profile":"Default"}}),
            ),
            &DefaultInputs::default(),
            &catalog,
            &NoKeyring,
        )
        .unwrap();
        assert!(prepared.cookies.is_empty());
        let local = prepared.local_storage.unwrap();
        assert_eq!(local.report.origins, vec!["http://localhost:47801"]);
        assert_eq!(local.report.items, 3);
        assert_eq!(local.report.skipped.get("filtered"), Some(&1));
        let session = prepared.session_storage.unwrap();
        assert_eq!(session.report.items, 2);
        // The import budget is shared by both areas.
        let small = prepare_import(
            &query(json!({"action":"import","space":"s","allDomains":true,
                "include":["localStorage"],"maxStorageBytes":1048576,
                "from":{"userDataDir": fixture_root(), "profile":"Default"}})),
            &DefaultInputs::default(),
            &catalog,
            &NoKeyring,
        )
        .unwrap();
        assert!(small.session_storage.is_none());
        assert_eq!(small.local_storage.unwrap().report.origins.len(), 2);
    }
}
