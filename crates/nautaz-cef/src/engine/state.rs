//! Spec 027 (D2): `state save`/`state load` — a portable `nautaz.state/v1` file with the
//! cookies and the `localStorage` of a space, filtered by domain with the spec 017 policy.
//!
//! Save reads the jar (with values) and the `localStorage` of the origins loaded in the
//! space; load only goes into a fresh space (no navigation yet), sets the cookies like
//! `cookies import` (a `cookieSessions` entry with `source:"stateFile"`) and writes each
//! origin's `localStorage` from a seed document served by Nautaz itself
//! (`<origin>/__nautaz_state__`, spike P3): no request leaves the process while seeding.
//! File I/O runs on a worker (`cooperative::offload`). Format, path rules and the domain
//! policy are pure in `nautaz-protocol/src/state.rs`.

use super::devtools::DevTools;
use super::storage::{read_entries, remove_entry, space_origins, write_entry};
use super::*;
use nautaz_protocol::{
    MAX_STATE_FILE_BYTES, STATE_SEED_PATH, StateAction, StateDocument, StateFile, StateItem,
    StateOrigin, StatePolicy, StateQuery, StorageArea, check_state_path, parse_state_document,
    select_state, state_cookie_session, state_name_path, storage_entry_is_sensitive,
};
use std::io::Write as _;

/// How long one seed document may take to load.
const SEED_LOAD_TIMEOUT: Duration = Duration::from_secs(5);

/// The seed document: empty, no favicon request, no script.
pub(super) const SEED_DOCUMENT: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><link rel=\"icon\" href=\"data:,\"><title>Nautaz</title></head><body></body></html>";

fn state_failed(message: impl Into<String>) -> CommandError {
    CommandError::new("STATE_FAILED", message)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Write `bytes` to `path` with mode 0600 through a temporary file in the same folder and
/// a rename (never a half-written state file).
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        uuid::Uuid::new_v4().simple()
    ));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut file = options.open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

impl Engine {
    /// Folders a state file must stay out of.
    fn state_forbidden_roots(&self) -> Vec<PathBuf> {
        let mut roots = nautaz_runtime::artifact_dirs::protected_roots();
        roots.push(self.files.downloads.clone());
        roots
    }

    /// Spec 033 (R3): the file of a query: `path` as given, or `name` inside the state
    /// folder (created 0700 on save). Returns the path text and the state folder.
    fn state_target(query: &StateQuery) -> Result<(String, PathBuf), CommandError> {
        let state_dir = nautaz_runtime::artifact_dirs::dir(nautaz_protocol::ArtifactKind::State);
        let path = match (&query.path, &query.name) {
            (Some(path), _) => path.clone(),
            (None, Some(name)) => {
                if query.action == StateAction::Save && !state_dir.exists() {
                    let mut builder = std::fs::DirBuilder::new();
                    builder.recursive(true);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::DirBuilderExt;
                        builder.mode(0o700);
                    }
                    builder.create(&state_dir).map_err(|error| {
                        CommandError::new(
                            "STATE_PATH_INVALID",
                            format!(
                                "cannot create the state folder {}: {error}",
                                state_dir.display()
                            ),
                        )
                    })?;
                }
                state_name_path(&state_dir, name)?
            }
            (None, None) => {
                return Err(CommandError::invalid_argument("state takes path or name"));
            }
        };
        Ok((path, state_dir))
    }

    pub(super) fn execute_state(&mut self, query: StateQuery) -> Result<Value, CommandError> {
        // Spec 039 (R2): key management is about the user's keyring, not a space. The
        // D-Bus calls run on a worker.
        match query.action {
            StateAction::KeyStatus => {
                return nautaz_runtime::cooperative::offload(|| {
                    let (store, source) = nautaz_import::state_key::default_store();
                    Ok(nautaz_import::state_key::key_status(store.as_ref(), source))
                });
            }
            StateAction::KeyDelete => {
                let key_id = query.key_id.clone().unwrap_or_default();
                return nautaz_runtime::cooperative::offload(move || {
                    let (store, source) = nautaz_import::state_key::default_store();
                    nautaz_import::state_key::delete_key(store.as_ref(), source, &key_id)
                });
            }
            StateAction::Save | StateAction::Load => {}
        }
        let page = self.pages.get(query.space_id()).ok_or("Unknown space")?;
        {
            let mut surface = page.shared.lock().unwrap();
            surface
                .state
                .check_lease(query.lease.as_deref(), unix_time_ms())?;
            if surface.state.policies.state == StatePolicy::Deny {
                return Err(CommandError::new(
                    "POLICY_DENY",
                    "state is denied in this space (policy state:deny)",
                ));
            }
            if let Some(error) = surface.state.renderer_crashed() {
                return Err(error);
            }
        }
        match query.action {
            StateAction::Save => self.state_save(&query),
            _ => self.state_load(&query),
        }
    }

    fn state_save(&mut self, query: &StateQuery) -> Result<Value, CommandError> {
        let forbidden = self.state_forbidden_roots();
        let path = nautaz_runtime::cooperative::offload(|| {
            let (target, state_dir) = Self::state_target(query)?;
            check_state_path(
                &target,
                StateAction::Save,
                query.overwrite(),
                &forbidden,
                Some(&state_dir),
            )
        })?;
        let cookies = self.state_read_jar(query.space_id())?;
        let page = self.pages.get(query.space_id()).ok_or("Unknown space")?;
        let mut origins = Vec::new();
        let loaded = space_origins(page);
        if !loaded.is_empty() {
            let mut devtools = DevTools::open_shared(&page.browser).map_err(CommandError::from)?;
            for origin in loaded {
                let entries = read_entries(&mut devtools, &origin, StorageArea::Local)?;
                origins.push(StateOrigin {
                    origin,
                    local_storage: entries
                        .into_iter()
                        .map(|(name, value)| StateItem { name, value })
                        .collect(),
                });
            }
        }
        let now = unix_time_ms();
        let selection = select_state(cookies, origins, query, now)?;
        let file = StateFile::new(
            now,
            env!("CARGO_PKG_VERSION"),
            selection.cookies.clone(),
            selection.origins.clone(),
        );
        // Spec 033 (R2): optional encryption with the user's Secret Service key. The key
        // lookup and the D-Bus calls run on a worker.
        let encrypt = query.encrypt();
        let (bytes, key_id, key_source) = if encrypt {
            let (bytes, key_id, source) = nautaz_runtime::cooperative::offload(move || {
                let (store, source) = nautaz_import::state_key::default_store();
                nautaz_import::state_key::encrypt_state(
                    &file,
                    store.as_ref(),
                    now,
                    env!("CARGO_PKG_VERSION"),
                )
                .map(|(bytes, key_id)| (bytes, key_id, source))
            })?;
            (bytes, Some(key_id), Some(source))
        } else {
            (file.to_bytes(), None, None)
        };
        let target = path.clone();
        let written = nautaz_runtime::cooperative::offload(move || {
            write_private(&target, &bytes).map(|_| bytes)
        });
        let bytes = written
            .map_err(|error| state_failed(format!("cannot write the state file: {error}")))?;
        let mut report = selection.report();
        report["action"] = json!("save");
        report["path"] = json!(path.display().to_string());
        report["bytes"] = json!(bytes.len());
        report["sha256"] = json!(sha256_hex(&bytes));
        report["mode"] = json!("0600");
        report["name"] = json!(query.name);
        report["encrypted"] = json!(encrypt);
        if encrypt {
            report["format"] = json!(nautaz_protocol::STATE_FORMAT_ENCRYPTED);
            report["keyId"] = json!(key_id);
            report["keySource"] = json!(key_source);
        } else {
            report["format"] = json!(nautaz_protocol::STATE_FORMAT);
        }
        Ok(report)
    }

    fn state_load(&mut self, query: &StateQuery) -> Result<Value, CommandError> {
        let page = self.pages.get(query.space_id()).ok_or("Unknown space")?;
        {
            let surface = page.shared.lock().unwrap();
            if !surface.is_fresh() {
                return Err(CommandError::new(
                    "STATE_SPACE_NOT_FRESH",
                    "state load only goes into a fresh space (no navigation yet): create a new space and load before navigating",
                ));
            }
        }
        let forbidden = self.state_forbidden_roots();
        let (path, bytes) = nautaz_runtime::cooperative::offload(|| {
            let (target, state_dir) = Self::state_target(query)?;
            let path = check_state_path(
                &target,
                StateAction::Load,
                false,
                &forbidden,
                Some(&state_dir),
            )?;
            let size = std::fs::metadata(&path)
                .map_err(|error| state_failed(format!("cannot read the state file: {error}")))?
                .len();
            if size > MAX_STATE_FILE_BYTES {
                return Err(CommandError::new(
                    "STATE_FORMAT",
                    format!("the state file is {size} bytes; the limit is {MAX_STATE_FILE_BYTES}"),
                ));
            }
            let bytes = std::fs::read(&path)
                .map_err(|error| state_failed(format!("cannot read the state file: {error}")))?;
            Ok::<_, CommandError>((path, bytes))
        })?;
        let (file, key_id) = match parse_state_document(&bytes)? {
            StateDocument::Plain(file) => (file, None),
            StateDocument::Encrypted(envelope) => {
                let key_id = envelope.encryption.key_id.clone();
                let file = nautaz_runtime::cooperative::offload(move || {
                    let (store, _) = nautaz_import::state_key::default_store();
                    nautaz_import::state_key::decrypt_state(&envelope, store.as_ref())
                })?;
                (file, Some(key_id))
            }
        };
        let now = unix_time_ms();
        let selection = select_state(file.cookies, file.origins, query, now)?;
        {
            let surface = page.shared.lock().unwrap();
            surface
                .state
                .cookie_sessions
                .check_capacity(&nautaz_protocol::ResolvedFrom {
                    browser: None,
                    user_data_dir: path.parent().map(|dir| dir.display().to_string()),
                    profile: path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    via: nautaz_protocol::SourceVia::StateFile,
                })?;
        }
        let (keys, failed) = self.state_set_cookies(query.space_id(), &selection.cookies)?;
        let session = (!keys.is_empty()).then(|| {
            state_cookie_session(uuid::Uuid::new_v4().to_string(), &path, query, keys, now)
        });
        let page = self.pages.get(query.space_id()).ok_or("Unknown space")?;
        if let Some(session) = &session {
            page.shared
                .lock()
                .unwrap()
                .state
                .cookie_sessions
                .upsert(session.clone())?;
        }
        let seeded = seed_local_storage(page, &selection.origins);
        let mut report = selection.report();
        report["action"] = json!("load");
        report["path"] = json!(path.display().to_string());
        report["bytes"] = json!(bytes.len());
        report["sha256"] = json!(sha256_hex(&bytes));
        report["cookieSession"] = json!(session.as_ref().map(|session| session.id.clone()));
        report["failed"] = json!({"cookies": failed});
        report["name"] = json!(query.name);
        report["encrypted"] = json!(key_id.is_some());
        if key_id.is_some() {
            report["keyId"] = json!(key_id);
        }
        if let Err(error) = seeded {
            return Err(error.with_details(json!({
                "effectsMayHaveApplied": true,
                "cookieSession": session.map(|session| session.id),
            })));
        }
        Ok(report)
    }
}

/// Write each origin's `localStorage` from a seed document Nautaz serves itself, then
/// leave the space on `about:blank`. Sensitive values become tracked secrets first.
fn seed_local_storage(page: &Page, origins: &[StateOrigin]) -> Result<(), CommandError> {
    let seeds: Vec<SeedOrigin<'_>> = origins
        .iter()
        .map(|origin| SeedOrigin {
            origin: &origin.origin,
            writes: origin
                .local_storage
                .iter()
                .map(|item| (StorageArea::Local, item.name.as_str(), item.value.as_str()))
                .collect(),
            removes: Vec::new(),
        })
        .collect();
    seed_storage(page, &seeds, state_failed)
}

/// What the seed writes into (and removes from) one origin's web storage.
pub(super) struct SeedOrigin<'a> {
    pub origin: &'a str,
    pub writes: Vec<(StorageArea, &'a str, &'a str)>,
    pub removes: Vec<(StorageArea, &'a str)>,
}

/// Spec 027/040: open each origin on a seed document Nautaz serves itself (every other
/// request aborted), write/remove its `localStorage`/`sessionStorage` entries over
/// DevTools, then leave the space on `about:blank` with no seed entry in its history.
/// Sensitive values become tracked secrets before they reach the page. `failure` names
/// the error of the calling command.
pub(super) fn seed_storage(
    page: &Page,
    origins: &[SeedOrigin<'_>],
    failure: fn(String) -> CommandError,
) -> Result<(), CommandError> {
    let origins: Vec<&SeedOrigin<'_>> = origins
        .iter()
        .filter(|origin| !origin.writes.is_empty() || !origin.removes.is_empty())
        .collect();
    if origins.is_empty() {
        return Ok(());
    }
    {
        let mut surface = page.shared.lock().unwrap();
        let secrets = surface.state.secrets.clone();
        for origin in &origins {
            for (_, key, value) in &origin.writes {
                if storage_entry_is_sensitive(key, value, &secrets) {
                    surface.state.secrets.remember(value);
                }
            }
        }
        surface.state_seed = true;
    }
    // Spec 033 (R1): the seed page must not stay as the space's URL, title or navigation
    // events (status, window, evidence); they are put back once about:blank settled.
    let facts = page.shared.lock().unwrap().state.navigation_facts();
    let result = (|| {
        let mut devtools = DevTools::open_shared(&page.browser).map_err(CommandError::from)?;
        for origin in &origins {
            let url = format!("{}{STATE_SEED_PATH}", origin.origin);
            page.browser
                .main_frame()
                .ok_or("Missing frame")?
                .load_url(Some(&url.as_str().into()));
            wait_seed_loaded(page, origin.origin, failure)?;
            devtools
                .call("DOMStorage.enable", json!({}))
                .map_err(|error| failure(format!("DevTools storage: {error}")))?;
            for (area, key) in &origin.removes {
                remove_entry(&mut devtools, origin.origin, *area, key)?;
            }
            for (area, key, value) in &origin.writes {
                write_entry(&mut devtools, origin.origin, *area, key, value)?;
            }
        }
        Ok(())
    })();
    if let Some(frame) = page.browser.main_frame() {
        frame.load_url(Some(&"about:blank".into()));
    }
    // Let about:blank commit before routing goes back to normal.
    let started = Instant::now();
    while started.elapsed() < SEED_LOAD_TIMEOUT {
        crate::pump::wait_pump();
        let url = page
            .browser
            .main_frame()
            .map(|frame| cef_text(&frame.url()))
            .unwrap_or_default();
        if url == "about:blank" && page.browser.is_loading() == 0 {
            break;
        }
        crate::pump::pause(Duration::from_millis(5));
    }
    // Spec 039 (R1): drop the seed entries from the history so `back` can never return to
    // `<origin>/__nautaz_state__` (nor ask a real server for it once routing is normal).
    // `Page.resetNavigationHistory` keeps only the committed about:blank entry.
    let history = forget_seed_history(page, failure);
    let mut surface = page.shared.lock().unwrap();
    surface.state.restore_navigation_facts(facts);
    if history.is_ok() {
        surface.state.can_go_back = false;
        surface.state.can_go_forward = false;
    }
    surface.state_seed = false;
    // Spec 040: the seed's navigations do not make the space "navigated".
    surface.seed_navigations_through = surface.state.navigation_id;
    drop(surface);
    // The seed is not done unless its history is gone: a failure here fails the load.
    result.and(history)
}

/// Spec 039 (R1): clear the back/forward list after seeding (only about:blank stays) and
/// check that Chromium has nothing to go back to.
fn forget_seed_history(
    page: &Page,
    failure: fn(String) -> CommandError,
) -> Result<(), CommandError> {
    let mut devtools = DevTools::open_shared(&page.browser).map_err(CommandError::from)?;
    devtools
        .call("Page.resetNavigationHistory", json!({}))
        .map_err(|error| failure(format!("cannot clear the seed history: {error}")))?;
    let history = devtools
        .call("Page.getNavigationHistory", json!({}))
        .map_err(|error| failure(format!("cannot read the history: {error}")))?;
    let entries = history["entries"].as_array().map_or(0, Vec::len);
    let seed_left = history["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|entry| {
            entry["url"]
                .as_str()
                .is_some_and(|url| url.contains(STATE_SEED_PATH))
        });
    if entries > 1 || seed_left {
        return Err(failure(format!(
            "the seed history was not cleared ({entries} entries left)"
        )));
    }
    Ok(())
}

fn wait_seed_loaded(
    page: &Page,
    origin: &str,
    failure: fn(String) -> CommandError,
) -> Result<(), CommandError> {
    let started = Instant::now();
    loop {
        crate::pump::wait_pump();
        {
            let surface = page.shared.lock().unwrap();
            let url = page
                .browser
                .main_frame()
                .map(|frame| cef_text(&frame.url()))
                .unwrap_or_default();
            if url.starts_with(origin)
                && url.contains(STATE_SEED_PATH)
                && surface.state.phase == Phase::Loaded
                && page.browser.is_loading() == 0
            {
                return Ok(());
            }
            if surface.state.phase == Phase::Failed && url.contains(STATE_SEED_PATH) {
                return Err(failure(format!(
                    "could not open {origin} to write its web storage"
                )));
            }
        }
        if started.elapsed() >= SEED_LOAD_TIMEOUT {
            return Err(failure(format!(
                "seeding {origin} did not load within {} ms",
                SEED_LOAD_TIMEOUT.as_millis()
            )));
        }
        crate::pump::pause(Duration::from_millis(5));
    }
}

/// The route of one request while seeding: the seed document for `/__nautaz_state__`,
/// an abort for anything else (favicon, prefetch, extensions of the page).
pub(super) fn seed_route(url: &str) -> nautaz_protocol::RouteDecision {
    let seed = url::Url::parse(url)
        .map(|url| url.path() == STATE_SEED_PATH)
        .unwrap_or(false);
    let action = if seed {
        nautaz_protocol::RouteAction::Fulfill {
            status: 200,
            headers: vec![("Content-Type".into(), "text/html; charset=utf-8".into())],
            body: std::sync::Arc::new(SEED_DOCUMENT.as_bytes().to_vec()),
        }
    } else {
        nautaz_protocol::RouteAction::Abort {
            reason: "blockedbyclient".into(),
        }
    };
    nautaz_protocol::RouteDecision {
        rule: "state-seed".into(),
        action,
    }
}

impl Engine {
    /// `--allow-evaluate` / `NAUTAZ_ALLOW_EVALUATE` and (spec 033)
    /// `--allow-evaluate-main-world` (startup only).
    pub fn set_evaluate_switches(&mut self, switches: nautaz_protocol::EvaluateSwitches) {
        self.evaluate_switches = switches;
    }

    /// `capabilities.storage`/`state`/`evaluate` and their commands.
    pub(super) fn storage_state_capabilities(&self, mut capabilities: Value) -> Value {
        if let Some(commands) = capabilities["commands"].as_array_mut() {
            for command in ["storage", "state", "evaluate"] {
                commands.push(json!(command));
            }
        }
        capabilities["storage"] = super::storage::storage_capability();
        capabilities["state"] = json!({
            "format": nautaz_protocol::STATE_FORMAT,
            "actions": ["save", "load", "keyStatus", "keyDelete"],
            "contents": ["cookies", "localStorage"],
            "domainsRequired": true,
            "path": "absolute, explicit, outside Nautaz folders",
            "name": "file name in the state folder (artifacts kind state)",
            "stateDir": nautaz_runtime::artifact_dirs::dir(nautaz_protocol::ArtifactKind::State).display().to_string(),
            "encryption": {
                "format": nautaz_protocol::STATE_FORMAT_ENCRYPTED,
                "cipher": nautaz_protocol::STATE_CIPHER,
                "keySource": nautaz_protocol::STATE_KEY_SOURCE,
                "default": false,
                "portable": false,
                // Spec 039 (R2): ids only; delete needs keyId + confirm:true; never over MCP.
                "key": {
                    "label": nautaz_protocol::STATE_KEY_LABEL,
                    "actions": ["keyStatus", "keyDelete"],
                    "deleteNeedsConfirm": true,
                    "rotation": false,
                    "mcp": false,
                },
            },
            "fileMode": "0600",
            "loadInto": "fresh-space",
            "cookieSession": "stateFile",
            "sensitive": nautaz_protocol::policy_capabilities(),
            "maxFileBytes": nautaz_protocol::MAX_STATE_FILE_BYTES,
            "policy": {"default": "allow", "values": ["allow", "deny"]},
            "evidence": "path-counts-sha256",
            "mcp": "act, name only",
        });
        capabilities["evaluate"] =
            nautaz_protocol::evaluate_capability_with(self.evaluate_switches);
        capabilities
    }
}
