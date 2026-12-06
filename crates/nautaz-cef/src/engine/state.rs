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
use super::storage::{read_entries, space_origins, write_entry};
use super::*;
use nautaz_protocol::{
    MAX_STATE_FILE_BYTES, STATE_SEED_PATH, StateAction, StateFile, StateItem, StateOrigin,
    StatePolicy, StateQuery, StorageArea, check_state_path, parse_state_file, select_state,
    state_cookie_session, storage_entry_is_sensitive,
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

    pub(super) fn execute_state(&mut self, query: StateQuery) -> Result<Value, CommandError> {
        let page = self.pages.get(&query.space).ok_or("Unknown space")?;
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
            StateAction::Load => self.state_load(&query),
        }
    }

    fn state_save(&mut self, query: &StateQuery) -> Result<Value, CommandError> {
        let forbidden = self.state_forbidden_roots();
        let path = nautaz_runtime::cooperative::offload(|| {
            check_state_path(
                &query.path,
                StateAction::Save,
                query.overwrite(),
                &forbidden,
            )
        })?;
        let cookies = self.state_read_jar(&query.space)?;
        let page = self.pages.get(&query.space).ok_or("Unknown space")?;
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
        let bytes = file.to_bytes();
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
        Ok(report)
    }

    fn state_load(&mut self, query: &StateQuery) -> Result<Value, CommandError> {
        let page = self.pages.get(&query.space).ok_or("Unknown space")?;
        {
            let surface = page.shared.lock().unwrap();
            if surface.state.navigation_id != 0 {
                return Err(CommandError::new(
                    "STATE_SPACE_NOT_FRESH",
                    "state load only goes into a fresh space (no navigation yet): create a new space and load before navigating",
                ));
            }
        }
        let forbidden = self.state_forbidden_roots();
        let (path, bytes) = nautaz_runtime::cooperative::offload(|| {
            let path = check_state_path(&query.path, StateAction::Load, false, &forbidden)?;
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
        let file = parse_state_file(&bytes)?;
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
        let (keys, failed) = self.state_set_cookies(&query.space, &selection.cookies)?;
        let session = (!keys.is_empty()).then(|| {
            state_cookie_session(uuid::Uuid::new_v4().to_string(), &path, query, keys, now)
        });
        let page = self.pages.get(&query.space).ok_or("Unknown space")?;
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
    let origins: Vec<&StateOrigin> = origins
        .iter()
        .filter(|origin| !origin.local_storage.is_empty())
        .collect();
    if origins.is_empty() {
        return Ok(());
    }
    {
        let mut surface = page.shared.lock().unwrap();
        let secrets = surface.state.secrets.clone();
        for origin in &origins {
            for item in &origin.local_storage {
                if storage_entry_is_sensitive(&item.name, &item.value, &secrets) {
                    surface.state.secrets.remember(&item.value);
                }
            }
        }
        surface.state_seed = true;
    }
    let result = (|| {
        let mut devtools = DevTools::open_shared(&page.browser).map_err(CommandError::from)?;
        for origin in &origins {
            let url = format!("{}{STATE_SEED_PATH}", origin.origin);
            page.browser
                .main_frame()
                .ok_or("Missing frame")?
                .load_url(Some(&url.as_str().into()));
            wait_seed_loaded(page, &origin.origin)?;
            devtools
                .call("DOMStorage.enable", json!({}))
                .map_err(|error| state_failed(format!("DevTools storage: {error}")))?;
            for item in &origin.local_storage {
                write_entry(
                    &mut devtools,
                    &origin.origin,
                    StorageArea::Local,
                    &item.name,
                    &item.value,
                )?;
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
        if url == "about:blank" {
            break;
        }
        crate::pump::pause(Duration::from_millis(5));
    }
    page.shared.lock().unwrap().state_seed = false;
    result
}

fn wait_seed_loaded(page: &Page, origin: &str) -> Result<(), CommandError> {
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
                return Err(state_failed(format!(
                    "could not open {origin} to write its localStorage"
                )));
            }
        }
        if started.elapsed() >= SEED_LOAD_TIMEOUT {
            return Err(state_failed(format!(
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
    /// `--allow-evaluate` / `NAUTAZ_ALLOW_EVALUATE` (startup only).
    pub fn set_allow_evaluate(&mut self, enabled: bool) {
        self.allow_evaluate = enabled;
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
            "actions": ["save", "load"],
            "contents": ["cookies", "localStorage"],
            "domainsRequired": true,
            "path": "absolute, explicit, outside Nautaz folders",
            "fileMode": "0600",
            "loadInto": "fresh-space",
            "cookieSession": "stateFile",
            "sensitive": nautaz_protocol::policy_capabilities(),
            "maxFileBytes": nautaz_protocol::MAX_STATE_FILE_BYTES,
            "policy": {"default": "allow", "values": ["allow", "deny"]},
            "evidence": "path-counts-sha256",
            "mcp": false,
        });
        capabilities["evaluate"] = nautaz_protocol::evaluate_capability(self.allow_evaluate);
        capabilities
    }
}
