//! Spec 017: `cookies` command — import cookies from an installed Chromium-based browser
//! into a space's (in-memory) request context, list them without values, clear them by
//! import session, domain or all, and manage the default source.
//!
//! Reading the browser profile (copy, SQLite, `os_crypt`, keyring) runs in `nautaz-import`
//! on a worker (`cooperative::offload`); only the CEF cookie-manager calls run here, on the
//! UI thread, awaited by pumping the message loop like the PDF callback. Imported cookies
//! live as long as the space: closing it drops the context and the session bookkeeping.

use super::{CancelContext, CommandError, Engine, unix_time_ms};
use cef::{
    Basetime, CefString, CompletionCallback, Cookie, CookieManager, CookiePriority, CookieSameSite,
    CookieVisitor, ImplCompletionCallback, ImplCookieManager, ImplCookieVisitor,
    ImplRequestContext, ImplSetCookieCallback, SetCookieCallback, WrapCompletionCallback,
    WrapCookieVisitor, WrapSetCookieCallback, rc::Rc as _, wrap_completion_callback,
    wrap_cookie_visitor, wrap_set_cookie_callback,
};
use nautaz_import::{ImportedCookie, Priority, SameSite, SystemCatalog, SystemKeyring};
use nautaz_protocol::{
    BrowserKind, COOKIE_COMMAND_TIMEOUT_MS, CookieKey, CookieSession, CookiesAction, CookiesQuery,
    ImportSource, MAX_COOKIE_DOMAINS, MAX_COOKIE_SESSIONS, MAX_IMPORT_COOKIES, MAX_IMPORTED_NAMES,
    StorageArea, StorageItemKey, WebStorageSelection, cookie_matches_any, extend_import_response,
    import_warnings, origin_host, policy_capabilities,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn set_failed(message: impl Into<String>) -> CommandError {
    CommandError::new("COOKIE_SET_FAILED", message)
}

type SetSlots = Arc<Mutex<Vec<Option<bool>>>>;

wrap_set_cookie_callback! {
    struct CookieSetDone {
        slots: SetSlots,
        index: usize,
    }
    impl SetCookieCallback {
        fn on_complete(&self, success: ::std::os::raw::c_int) {
            if let Some(slot) = self.slots.lock().unwrap().get_mut(self.index) {
                *slot = Some(success != 0);
            }
        }
    }
}

/// Metadata of one cookie in the jar (the value is never copied out of CEF).
#[derive(Debug, Clone)]
struct JarCookie {
    key: CookieKey,
    secure: bool,
    http_only: bool,
    same_site: &'static str,
    expires_ms: Option<i64>,
}

#[derive(Default)]
struct WalkState {
    seen: Vec<JarCookie>,
    deleted: u32,
    visits: i32,
    total: Option<i32>,
}

type DeletePredicate = Arc<dyn Fn(&CookieKey) -> bool + Send + Sync>;

/// Flags completion when CEF releases the visitor (it never calls `visit` on an empty jar).
struct ReleasedFlag(Arc<AtomicBool>);
impl Drop for ReleasedFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

wrap_cookie_visitor! {
    struct CookieWalk {
        state: Arc<Mutex<WalkState>>,
        delete: Option<DeletePredicate>,
        released: Arc<ReleasedFlag>,
    }
    impl CookieVisitor {
        fn visit(
            &self,
            cookie: Option<&Cookie>,
            count: ::std::os::raw::c_int,
            total: ::std::os::raw::c_int,
            delete_cookie: Option<&mut ::std::os::raw::c_int>
        ) -> ::std::os::raw::c_int {
            let _ = &self.released;
            let mut state = self.state.lock().unwrap();
            state.visits = state.visits.max(count + 1);
            state.total = Some(total);
            if let Some(cookie) = cookie {
                let jar = jar_cookie(cookie);
                if let Some(delete) = &self.delete
                    && delete(&jar.key)
                {
                    if let Some(flag) = delete_cookie {
                        *flag = 1;
                    }
                    state.deleted += 1;
                }
                state.seen.push(jar);
            }
            1
        }
    }
}

fn same_site_name(same_site: &CookieSameSite) -> &'static str {
    match same_site.get_raw() {
        1 => "none",
        2 => "lax",
        3 => "strict",
        _ => "unspecified",
    }
}

fn jar_cookie(cookie: &Cookie) -> JarCookie {
    JarCookie {
        key: CookieKey {
            name: cookie.name.to_string(),
            domain: cookie.domain.to_string(),
            path: cookie.path.to_string(),
        },
        secure: cookie.secure != 0,
        http_only: cookie.httponly != 0,
        same_site: same_site_name(&cookie.same_site),
        expires_ms: (cookie.has_expires != 0)
            .then(|| nautaz_import::cookies::chromium_to_unix_ms(cookie.expires.val)),
    }
}

fn cef_same_site(same_site: SameSite) -> CookieSameSite {
    match same_site {
        SameSite::Unspecified => CookieSameSite::UNSPECIFIED,
        SameSite::NoRestriction => CookieSameSite::NO_RESTRICTION,
        SameSite::Lax => CookieSameSite::LAX_MODE,
        SameSite::Strict => CookieSameSite::STRICT_MODE,
    }
}

fn cef_priority(priority: Priority) -> CookiePriority {
    match priority {
        Priority::Low => CookiePriority::LOW,
        Priority::Medium => CookiePriority::MEDIUM,
        Priority::High => CookiePriority::HIGH,
    }
}

/// The key the cookie will have in the jar once set (host-only and `__Host-` cookies are
/// set without a domain, so CEF stores the bare host).
fn jar_key(cookie: &ImportedCookie) -> CookieKey {
    let host_only = cookie.host_only() || cookie.host_prefixed();
    CookieKey {
        name: cookie.name.clone(),
        domain: if host_only {
            cookie.host().to_string()
        } else {
            cookie.domain.clone()
        },
        path: if cookie.host_prefixed() || !cookie.path.starts_with('/') {
            "/".into()
        } else {
            cookie.path.clone()
        },
    }
}

fn cef_cookie(cookie: &ImportedCookie) -> Cookie {
    let key = jar_key(cookie);
    let host_only = cookie.host_only() || cookie.host_prefixed();
    Cookie {
        name: CefString::from(cookie.name.as_str()),
        value: CefString::from(cookie.value.as_str()),
        domain: CefString::from(if host_only {
            ""
        } else {
            cookie.domain.as_str()
        }),
        path: CefString::from(key.path.as_str()),
        secure: (cookie.secure || cookie.host_prefixed()) as i32,
        httponly: cookie.http_only as i32,
        creation: Basetime {
            val: cookie.creation,
        },
        last_access: Basetime {
            val: cookie.last_access,
        },
        has_expires: cookie.expires.is_some() as i32,
        expires: Basetime {
            val: cookie.expires.unwrap_or(0),
        },
        same_site: cef_same_site(cookie.same_site),
        priority: cef_priority(cookie.priority),
        ..Default::default()
    }
}

/// Pump the UI loop until `done()` or the deadline/cancel.
fn pump_until(
    started: Instant,
    cancel: &CancelContext,
    effects: bool,
    mut done: impl FnMut() -> bool,
) -> Result<(), CommandError> {
    let timeout = Duration::from_millis(COOKIE_COMMAND_TIMEOUT_MS);
    loop {
        crate::pump::wait_pump();
        if done() {
            return Ok(());
        }
        cancel.check("cookies", effects)?;
        if started.elapsed() >= timeout {
            return Err(CommandError::new(
                "COOKIE_TIMEOUT",
                format!("the cookie manager did not answer within {COOKIE_COMMAND_TIMEOUT_MS} ms"),
            )
            .with_details(json!({"effectsMayHaveApplied": effects})));
        }
        crate::pump::pause(Duration::from_millis(2));
    }
}

/// Visit the whole jar, optionally deleting the cookies `delete` selects.
fn walk_jar(
    manager: &CookieManager,
    delete: Option<DeletePredicate>,
    cancel: &CancelContext,
) -> Result<WalkState, CommandError> {
    let state = Arc::new(Mutex::new(WalkState::default()));
    let released = Arc::new(AtomicBool::new(false));
    let effects = delete.is_some();
    let mut visitor = CookieWalk::new(
        state.clone(),
        delete,
        Arc::new(ReleasedFlag(released.clone())),
    );
    if manager.visit_all_cookies(Some(&mut visitor)) == 0 {
        return Err(set_failed(
            "the cookie manager of this space is not accessible",
        ));
    }
    drop(visitor);
    let started = Instant::now();
    pump_until(started, cancel, effects, || {
        if released.load(Ordering::SeqCst) {
            return true;
        }
        let state = state.lock().unwrap();
        state.total.is_some_and(|total| state.visits >= total)
    })?;
    // Deletions requested from the visitor are queued on the cookie store; give the
    // store one more turn so a following navigation sees them.
    if effects {
        crate::pump::wait_pump();
    }
    Ok(std::mem::take(&mut *state.lock().unwrap()))
}

fn delete_keys(
    manager: &CookieManager,
    keys: &[CookieKey],
    cancel: &CancelContext,
) -> Result<u32, CommandError> {
    if keys.is_empty() {
        return Ok(0);
    }
    let set: Arc<BTreeSet<CookieKey>> = Arc::new(keys.iter().cloned().collect());
    let predicate: DeletePredicate = Arc::new(move |key| set.contains(key));
    Ok(walk_jar(manager, Some(predicate), cancel)?.deleted)
}

fn session_ids(ids: Vec<String>) -> Value {
    json!(ids)
}

impl Engine {
    /// `--cookie-source` (parsed at startup); the highest configured default.
    pub fn set_cookie_source_flag(&mut self, flag: Option<ImportSource>) {
        self.cookie_flag = flag;
    }

    /// `capabilities.cookies` and the `cookies` command.
    pub(super) fn cookies_capabilities(&self, mut capabilities: Value) -> Value {
        if let Some(commands) = capabilities["commands"].as_array_mut() {
            commands.push(json!("cookies"));
        }
        let inputs = nautaz_import::inputs(self.cookie_flag.as_ref(), &env);
        let configured = match inputs.configured() {
            Ok(Some(configured)) => json!({"source": configured.source, "via": configured.via}),
            Ok(None) => json!({"source": null, "via": "auto"}),
            Err(error) => json!({"source": null, "via": null, "error": error.code}),
        };
        // Spec 042-C: import runs where it is verified (Linux) or as an opt-in preview;
        // `list`/`clear` of a space's sessions run everywhere.
        let availability = nautaz_import::availability();
        let platform = nautaz_import::platform::Platform::current();
        capabilities["cookies"] = json!({
            "import": availability.import,
            "importVerified": availability.verified,
            "importAvailability": availability.to_json(),
            "previewPlatforms": nautaz_import::PREVIEW_PLATFORMS,
            "previewEnv": nautaz_import::platform::ENV_IMPORT_PREVIEW,
            "actions": ["sources", "default", "setDefault", "import", "list", "clear"],
            "platforms": nautaz_import::PLATFORMS,
            "browsers": BrowserKind::ALL,
            "stores": ["cookies"],
            // Spec 040: `include` of `import`, and how web storage is imported.
            "include": nautaz_protocol::ImportStore::ALL,
            "webStorage": {
                "areas": ["localStorage", "sessionStorage"],
                "origins": "exact scheme://host[:port] under domains",
                "areaQuotaBytes": nautaz_protocol::STORAGE_AREA_QUOTA_BYTES,
                "maxStorageBytes": {
                    "default": nautaz_protocol::DEFAULT_MAX_STORAGE_BYTES,
                    "min": nautaz_protocol::MIN_MAX_STORAGE_BYTES,
                    "max": nautaz_protocol::MAX_MAX_STORAGE_BYTES,
                },
                "maxItems": nautaz_protocol::MAX_IMPORT_STORAGE_ITEMS,
                "loadInto": "fresh-space",
                "partitioned": "skipped",
                "sessionStorageConflicts": "skipped",
                "clearBySession": true,
                "values": "never-returned",
            },
            "values": "never-returned",
            "lifetime": "space",
            "domainsRequired": true,
            "maxDomains": MAX_COOKIE_DOMAINS,
            "maxImportCookies": MAX_IMPORT_COOKIES,
            "partitioned": "skipped",
            "sensitive": policy_capabilities(),
            "keyring": platform.map(|p| p.keyring()),
            "encryption": platform.map(|p| p.encryption()),
            // Windows app-bound cookies (`v20`) only open inside the browser: skipped.
            "unsupportedEncryption": {"v20": "appBound"},
            "sessions": {"status": "cookieSessions", "max": MAX_COOKIE_SESSIONS, "clearBySession": true, "replaceSameSource": true},
            "defaultSource": {
                "precedence": ["explicit", "flag", "env", "config", "auto"],
                "flag": nautaz_import::defaults::FLAG,
                "env": [nautaz_import::defaults::ENV_SOURCE, nautaz_import::defaults::ENV_SOURCE_DIR],
                "configFile": nautaz_import::defaults::CONFIG_FILE,
                "configured": configured,
            },
        });
        capabilities
    }

    pub(super) fn execute_cookies(&mut self, query: CookiesQuery) -> Result<Value, CommandError> {
        // Spec 042-C: discovery where the layout is known, import only where available,
        // a space's sessions (list/clear) everywhere.
        match query.action {
            CookiesAction::Import => nautaz_import::require_supported()?,
            CookiesAction::Sources | CookiesAction::Default | CookiesAction::SetDefault => {
                nautaz_import::require_discovery()?
            }
            CookiesAction::List | CookiesAction::Clear => {}
        }
        let flag = self.cookie_flag.clone();
        let inputs = move || nautaz_import::inputs(flag.as_ref(), &env);
        match query.action {
            CookiesAction::Sources => nautaz_runtime::cooperative::offload(|| {
                nautaz_import::sources_report(&inputs(), &SystemCatalog::process())
            }),
            CookiesAction::Default => nautaz_runtime::cooperative::offload(|| {
                nautaz_import::default_report(&inputs(), &SystemCatalog::process())
            }),
            CookiesAction::SetDefault => nautaz_runtime::cooperative::offload(|| {
                nautaz_import::set_default(&query, &inputs(), &SystemCatalog::process(), &env)
            }),
            CookiesAction::Import => {
                let space = query.space.clone().expect("validated");
                self.cookies_check_lease(&space, &query)?;
                if query.imports_web_storage() {
                    self.storage_import_check_fresh(&space)?;
                }
                let prepared = nautaz_runtime::cooperative::offload(|| {
                    nautaz_import::prepare_import(
                        &query,
                        &inputs(),
                        &SystemCatalog::process(),
                        &SystemKeyring,
                    )
                })?;
                self.cookies_import(&space, &query, prepared)
            }
            CookiesAction::List => {
                let space = query.space.clone().expect("validated");
                self.cookies_list(&space, &query)
            }
            CookiesAction::Clear => {
                let space = query.space.clone().expect("validated");
                self.cookies_check_lease(&space, &query)?;
                self.cookies_clear(&space, &query)
            }
        }
    }

    fn cookies_check_lease(&self, space: &str, query: &CookiesQuery) -> Result<(), CommandError> {
        let page = self.pages.get(space).ok_or("Unknown space")?;
        page.shared
            .lock()
            .unwrap()
            .state
            .check_lease(query.lease.as_deref(), unix_time_ms())
    }

    fn cookie_manager(&self, space: &str) -> Result<CookieManager, CommandError> {
        let page = self.pages.get(space).ok_or("Unknown space")?;
        page.context
            .cookie_manager(None)
            .ok_or_else(|| set_failed("the request context of this space has no cookie manager"))
    }

    fn cookies_import(
        &mut self,
        space: &str,
        query: &CookiesQuery,
        prepared: nautaz_import::PreparedImport,
    ) -> Result<Value, CommandError> {
        let manager = self.cookie_manager(space)?;
        let cancel = CancelContext::new(self.cancel.clone(), space);
        let page = self.pages.get(space).ok_or("Unknown space")?;
        let replaced = {
            let surface = page.shared.lock().unwrap();
            let sessions = &surface.state.cookie_sessions;
            sessions.check_capacity(&prepared.resolved)?;
            sessions.find_source(&prepared.resolved).cloned()
        };
        // Re-importing the same source replaces its cookies: delete the old ones first.
        let replaced_deleted = match &replaced {
            Some(old) => delete_keys(&manager, &old.keys, &cancel)?,
            None => 0,
        };
        let cookies = &prepared.cookies;
        let slots: SetSlots = Arc::new(Mutex::new(vec![None; cookies.len()]));
        for (index, cookie) in cookies.iter().enumerate() {
            let url = CefString::from(cookie.set_url().as_str());
            let mut callback = CookieSetDone::new(slots.clone(), index);
            let accepted =
                manager.set_cookie(Some(&url), Some(&cef_cookie(cookie)), Some(&mut callback));
            if accepted == 0 {
                slots.lock().unwrap()[index] = Some(false);
            }
        }
        let started = Instant::now();
        let waited = pump_until(started, &cancel, true, || {
            slots.lock().unwrap().iter().all(Option::is_some)
        });
        let results = slots.lock().unwrap().clone();
        let mut keys = Vec::new();
        let mut imported_list = Vec::new();
        let mut per_domain: BTreeMap<String, u32> = BTreeMap::new();
        let mut failed = 0u32;
        for (cookie, result) in cookies.iter().zip(&results) {
            if *result == Some(true) {
                keys.push(jar_key(cookie));
                *per_domain.entry(cookie.host().to_string()).or_default() += 1;
                if imported_list.len() < MAX_IMPORTED_NAMES {
                    imported_list.push(json!({
                        "name": cookie.name,
                        "domain": cookie.domain,
                        "path": jar_key(cookie).path,
                        "session": cookie.expires.is_none(),
                        "secure": cookie.secure || cookie.host_prefixed(),
                        "httpOnly": cookie.http_only,
                    }));
                }
            } else if result.is_some() {
                failed += 1;
            }
        }
        let imported = keys.len() as u32;
        // Spec 040: the web storage this import writes (and the keys of the session it
        // replaces, removed in the same seed).
        let selections: Vec<&WebStorageSelection> =
            [&prepared.local_storage, &prepared.session_storage]
                .into_iter()
                .flatten()
                .collect();
        let storage_keys: Vec<StorageItemKey> = [
            (StorageArea::Local, &prepared.local_storage),
            (StorageArea::Session, &prepared.session_storage),
        ]
        .into_iter()
        .filter_map(|(area, selection)| selection.as_ref().map(|s| (area, s)))
        .flat_map(|(area, selection)| {
            selection.origins.iter().flat_map(move |origin| {
                origin.items.iter().map(move |item| StorageItemKey {
                    area,
                    origin: origin.origin.clone(),
                    key: item.key.clone(),
                })
            })
        })
        .collect();
        let old_storage_keys: Vec<StorageItemKey> = replaced
            .as_ref()
            .map(|old| old.storage_keys.clone())
            .unwrap_or_default();
        let session = CookieSession {
            id: uuid::Uuid::new_v4().to_string(),
            source: None,
            browser: prepared.resolved.browser,
            user_data_dir: prepared.resolved.user_data_dir.clone(),
            profile: prepared.resolved.profile.clone(),
            domains: (!query.all_domains()).then(|| query.domain_filters().unwrap_or_default()),
            all_domains: query.all_domains(),
            include_session: query.include_session.unwrap_or(true),
            imported_at: unix_time_ms(),
            imported,
            cookies: imported,
            resolved_from: prepared.resolved.clone(),
            keys,
            local_storage: None,
            session_storage: None,
            storage_keys: storage_keys.clone(),
        };
        let registered = {
            let page = self.pages.get(space).ok_or("Unknown space")?;
            let mut surface = page.shared.lock().unwrap();
            let sessions = &mut surface.state.cookie_sessions;
            if session.owns_anything() {
                sessions.upsert(session.clone())?;
                Some(session)
            } else {
                if let Some(old) = &replaced {
                    sessions.remove(&old.id);
                }
                None
            }
        };
        if let Err(error) = waited {
            // Cookies confirmed so far stay tracked by the session (clear can remove them).
            let details = json!({
                "effectsMayHaveApplied": true,
                "session": registered.as_ref().map(|s| s.id.clone()),
                "imported": imported,
            });
            return Err(error.with_details(details));
        }
        if !selections.is_empty() || !old_storage_keys.is_empty() {
            let page = self.pages.get(space).ok_or("Unknown space")?;
            let seeds = storage_seeds(&prepared, &old_storage_keys);
            if let Err(error) = super::state::seed_storage(page, &seeds, storage_import_failed) {
                // The session tracks every key it meant to write: clear session removes them.
                return Err(error.with_details(json!({
                    "effectsMayHaveApplied": true,
                    "session": registered.as_ref().map(|s| s.id.clone()),
                    "imported": imported,
                })));
            }
        }
        let registered = registered.map(|session| {
            // The counts as stored (recount happened in upsert).
            let page = self.pages.get(space);
            page.and_then(|page| {
                page.shared
                    .lock()
                    .unwrap()
                    .state
                    .cookie_sessions
                    .get(&session.id)
                    .cloned()
            })
            .unwrap_or(session)
        });
        // Non-blocking: agents and the window decide (spec 017 risks, spec 018 UI).
        let storage_hosts: Vec<String> = selections
            .iter()
            .flat_map(|selection| &selection.report.origins)
            .map(|origin| origin_host(origin))
            .collect();
        let warnings = import_warnings(
            cookies
                .iter()
                .zip(&results)
                .filter(|(_, result)| **result == Some(true))
                .map(|(cookie, _)| cookie.host())
                .chain(storage_hosts.iter().map(String::as_str)),
            &prepared.report.policy,
        );
        let allowed = query.sensitive_allowance().unwrap_or_default().categories();
        let mut skipped = prepared.report.skipped.clone();
        if failed > 0 {
            skipped.insert("setFailed".into(), failed);
        }
        let mut response = json!({
            "space": space,
            "session": registered,
            "replaced": replaced.as_ref().map(|old| json!({"id": old.id, "deleted": replaced_deleted})),
            "resolvedFrom": prepared.resolved,
            "found": prepared.report.found,
            "candidates": prepared.report.candidates,
            "imported": imported,
            "failed": failed,
            "skipped": skipped,
            "sensitiveSkipped": prepared.report.policy.sensitive_counts(),
            "allowSensitive": allowed,
            "perDomain": per_domain,
            "cookies": imported_list,
            "cookiesTruncated": imported as usize > MAX_IMPORTED_NAMES,
            "dbVersion": prepared.report.db_version,
            "schemes": prepared.report.schemes,
            "warnings": warnings,
            "lifetime": "space",
            "values": "never-returned",
        });
        // Spec 040: without `include` the response is exactly the spec 017 one.
        if query.include.is_some() {
            extend_import_response(
                &mut response,
                &query.import_stores()?,
                prepared.local_storage.as_ref().map(|s| &s.report),
                prepared.session_storage.as_ref().map(|s| &s.report),
            );
        }
        Ok(response)
    }

    fn cookies_list(&mut self, space: &str, query: &CookiesQuery) -> Result<Value, CommandError> {
        let manager = self.cookie_manager(space)?;
        let cancel = CancelContext::new(self.cancel.clone(), space);
        let filters = query.domain_filters()?;
        let walk = walk_jar(&manager, None, &cancel)?;
        let page = self.pages.get(space).ok_or("Unknown space")?;
        let sessions = page.shared.lock().unwrap().state.cookie_sessions.clone();
        let owner = |key: &CookieKey| {
            sessions
                .sessions()
                .iter()
                .find(|session| session.keys.contains(key))
                .map(|session| session.id.clone())
        };
        let matched: Vec<&JarCookie> = walk
            .seen
            .iter()
            .filter(|cookie| filters.is_empty() || cookie_matches_any(&cookie.key.domain, &filters))
            .collect();
        let limit = query.list_limit() as usize;
        let cookies: Vec<Value> = matched
            .iter()
            .take(limit)
            .map(|cookie| {
                json!({
                    "name": cookie.key.name,
                    "domain": cookie.key.domain,
                    "path": cookie.key.path,
                    "hostOnly": !cookie.key.domain.starts_with('.'),
                    "secure": cookie.secure,
                    "httpOnly": cookie.http_only,
                    "sameSite": cookie.same_site,
                    "session": cookie.expires_ms.is_none(),
                    "expires": cookie.expires_ms,
                    "importedBy": owner(&cookie.key),
                })
            })
            .collect();
        Ok(json!({
            "space": space,
            "total": walk.seen.len(),
            "matched": matched.len(),
            "cookies": cookies,
            "truncated": matched.len() > limit,
            "values": "never-returned",
        }))
    }

    fn cookies_clear(&mut self, space: &str, query: &CookiesQuery) -> Result<Value, CommandError> {
        let manager = self.cookie_manager(space)?;
        let cancel = CancelContext::new(self.cancel.clone(), space);
        let page = self.pages.get(space).ok_or("Unknown space")?;
        if let Some(id) = &query.session {
            let session = page
                .shared
                .lock()
                .unwrap()
                .state
                .cookie_sessions
                .get(id)
                .cloned()
                .ok_or_else(|| {
                    CommandError::new(
                        "COOKIE_SESSION_NOT_FOUND",
                        "no cookie import session with this id in the space (see status.cookieSessions)",
                    )
                })?;
            let deleted = delete_keys(&manager, &session.keys, &cancel)?;
            let (storage, pending) = self.remove_storage_keys(space, &session.storage_keys)?;
            let page = self.pages.get(space).ok_or("Unknown space")?;
            let removed = {
                let mut surface = page.shared.lock().unwrap();
                let sessions = &mut surface.state.cookie_sessions;
                let removed = sessions.remove(id);
                // Spec 040: keys DevTools could not reach (origin without a frame in a
                // navigated space) stay with the session for a later clear.
                if let Some(mut left) = removed.clone().filter(|_| !pending.is_empty()) {
                    left.keys.clear();
                    left.storage_keys = pending.clone();
                    left.recount();
                    let _ = sessions.upsert(left);
                }
                removed.is_some() && pending.is_empty()
            };
            let mut response = json!({
                "space": space,
                "deleted": deleted,
                "sessionsRemoved": session_ids(if removed { vec![id.clone()] } else { Vec::new() }),
            });
            if !session.storage_keys.is_empty() {
                response["storageRemoved"] = storage;
            }
            return Ok(response);
        }
        let (predicate, filters): (DeletePredicate, Option<Vec<String>>) = if query.all_domains() {
            (Arc::new(|_: &CookieKey| true), None)
        } else {
            let filters = query.domain_filters()?;
            let captured = filters.clone();
            (
                Arc::new(move |key: &CookieKey| cookie_matches_any(&key.domain, &captured)),
                Some(filters),
            )
        };
        let deleted = walk_jar(&manager, Some(predicate), &cancel)?.deleted;
        let page = self.pages.get(space).ok_or("Unknown space")?;
        let mut surface = page.shared.lock().unwrap();
        let sessions = &mut surface.state.cookie_sessions;
        let removed = match &filters {
            None => sessions.clear(),
            Some(filters) => sessions.prune(|key| cookie_matches_any(&key.domain, filters)),
        };
        Ok(json!({
            "space": space,
            "deleted": deleted,
            "sessionsRemoved": session_ids(removed),
        }))
    }
}

// ---- Spec 040: web storage of a cookies import ----

fn storage_import_failed(message: String) -> CommandError {
    CommandError::new("STORAGE_IMPORT_FAILED", message)
}

fn seed_slot<'a>(seeds: &mut Vec<super::state::SeedOrigin<'a>>, origin: &'a str) -> usize {
    if let Some(index) = seeds.iter().position(|seed| seed.origin == origin) {
        return index;
    }
    seeds.push(super::state::SeedOrigin {
        origin,
        writes: Vec::new(),
        removes: Vec::new(),
    });
    seeds.len() - 1
}

/// The seed of an import: per origin, the old session's keys to remove and the new items.
fn storage_seeds<'a>(
    prepared: &'a nautaz_import::PreparedImport,
    removes: &'a [StorageItemKey],
) -> Vec<super::state::SeedOrigin<'a>> {
    let mut seeds = Vec::new();
    for key in removes {
        let index = seed_slot(&mut seeds, &key.origin);
        seeds[index].removes.push((key.area, key.key.as_str()));
    }
    for (area, selection) in [
        (StorageArea::Local, &prepared.local_storage),
        (StorageArea::Session, &prepared.session_storage),
    ] {
        for origin in selection.iter().flat_map(|selection| &selection.origins) {
            let index = seed_slot(&mut seeds, &origin.origin);
            for item in &origin.items {
                seeds[index]
                    .writes
                    .push((area, item.key.as_str(), item.value.as_str()));
            }
        }
    }
    seeds
}

impl Engine {
    /// Spec 040 (D3): web storage goes only into a fresh space (no navigation yet), like
    /// `state load`, so the items are in place before any page script of the origin runs.
    fn storage_import_check_fresh(&self, space: &str) -> Result<(), CommandError> {
        let page = self.pages.get(space).ok_or("Unknown space")?;
        let surface = page.shared.lock().unwrap();
        if !surface.is_fresh() {
            return Err(CommandError::new(
                "STORAGE_SPACE_NOT_FRESH",
                "importing localStorage/sessionStorage needs a fresh space (no navigation yet): create a new space and import before navigating",
            ));
        }
        if let Some(error) = surface.state.renderer_crashed() {
            return Err(error);
        }
        Ok(())
    }

    /// Spec 040: remove the web storage keys of one import session. Origins with a live
    /// frame are reached directly over DevTools; in a fresh space the others go through
    /// the seed document. In a navigated space DevTools cannot reach an origin without a
    /// frame (CEF 154): those keys are returned as pending, with their origins in
    /// `pendingOrigins`, so a clear from a page of that origin finishes the job.
    fn remove_storage_keys(
        &mut self,
        space: &str,
        keys: &[StorageItemKey],
    ) -> Result<(Value, Vec<StorageItemKey>), CommandError> {
        if keys.is_empty() {
            return Ok((
                json!({"localStorage": 0, "sessionStorage": 0, "failed": 0}),
                Vec::new(),
            ));
        }
        let page = self.pages.get(space).ok_or("Unknown space")?;
        let fresh = page.shared.lock().unwrap().is_fresh();
        let live = super::storage::space_origins(page);
        let count = |area: StorageArea, keys: &[&StorageItemKey]| {
            keys.iter().filter(|key| key.area == area).count()
        };
        let (direct, seeded): (Vec<&StorageItemKey>, Vec<&StorageItemKey>) = keys
            .iter()
            .partition(|key| live.contains(&key.origin) || !fresh);
        let mut removed: Vec<&StorageItemKey> = Vec::new();
        let mut pending: Vec<StorageItemKey> = Vec::new();
        if !direct.is_empty() {
            let mut devtools = super::devtools::DevTools::open_shared(&page.browser)
                .map_err(CommandError::from)?;
            let _ = devtools.call("DOMStorage.enable", json!({}));
            for key in direct {
                let reachable = live.contains(&key.origin);
                match reachable.then(|| {
                    super::storage::remove_entry(&mut devtools, &key.origin, key.area, &key.key)
                }) {
                    Some(Ok(())) => removed.push(key),
                    _ => pending.push(key.clone()),
                }
            }
        }
        if !seeded.is_empty() {
            let mut seeds: Vec<super::state::SeedOrigin<'_>> = Vec::new();
            for key in &seeded {
                match seeds.iter_mut().find(|seed| seed.origin == key.origin) {
                    Some(seed) => seed.removes.push((key.area, &key.key)),
                    None => seeds.push(super::state::SeedOrigin {
                        origin: &key.origin,
                        writes: Vec::new(),
                        removes: vec![(key.area, &key.key)],
                    }),
                }
            }
            super::state::seed_storage(page, &seeds, storage_import_failed)?;
            removed.extend(seeded);
        }
        let mut pending_origins: Vec<&str> =
            pending.iter().map(|key| key.origin.as_str()).collect();
        pending_origins.sort_unstable();
        pending_origins.dedup();
        let mut report = json!({
            "localStorage": count(StorageArea::Local, &removed),
            "sessionStorage": count(StorageArea::Session, &removed),
            "failed": pending.len(),
        });
        if !pending.is_empty() {
            report["pendingOrigins"] = json!(pending_origins);
        }
        Ok((report, pending))
    }
}

// ---- Spec 027: the jar with values, for `state save`/`state load` only ----

/// Microseconds between 1601-01-01 and 1970-01-01 (Chromium's cookie time base).
const CHROMIUM_EPOCH_OFFSET_US: i64 = 11_644_473_600_000_000;

#[derive(Default)]
struct ValueWalkState {
    seen: Vec<nautaz_protocol::StateCookie>,
    visits: i32,
    total: Option<i32>,
}

wrap_cookie_visitor! {
    struct CookieValueWalk {
        state: Arc<Mutex<ValueWalkState>>,
        released: Arc<ReleasedFlag>,
    }
    impl CookieVisitor {
        fn visit(
            &self,
            cookie: Option<&Cookie>,
            count: ::std::os::raw::c_int,
            total: ::std::os::raw::c_int,
            _delete_cookie: Option<&mut ::std::os::raw::c_int>
        ) -> ::std::os::raw::c_int {
            let _ = &self.released;
            let mut state = self.state.lock().unwrap();
            state.visits = state.visits.max(count + 1);
            state.total = Some(total);
            if let Some(cookie) = cookie {
                state.seen.push(state_cookie(cookie));
            }
            1
        }
    }
}

fn state_cookie(cookie: &Cookie) -> nautaz_protocol::StateCookie {
    use nautaz_protocol::StateSameSite;
    nautaz_protocol::StateCookie {
        name: cookie.name.to_string(),
        value: cookie.value.to_string(),
        domain: cookie.domain.to_string(),
        path: cookie.path.to_string(),
        expires: (cookie.has_expires != 0)
            .then(|| (cookie.expires.val - CHROMIUM_EPOCH_OFFSET_US) as f64 / 1_000_000.0),
        http_only: cookie.httponly != 0,
        secure: cookie.secure != 0,
        same_site: match same_site_name(&cookie.same_site) {
            "none" => StateSameSite::None,
            "lax" => StateSameSite::Lax,
            "strict" => StateSameSite::Strict,
            _ => StateSameSite::Unspecified,
        },
    }
}

/// A state cookie as an import record, so `state load` sets it exactly like `cookies import`.
fn imported_from_state(cookie: &nautaz_protocol::StateCookie, now_us: i64) -> ImportedCookie {
    use nautaz_protocol::StateSameSite;
    ImportedCookie {
        name: cookie.name.clone(),
        value: cookie.value.clone(),
        domain: cookie.domain.clone(),
        path: cookie.path.clone(),
        secure: cookie.secure,
        http_only: cookie.http_only,
        same_site: match cookie.same_site {
            StateSameSite::Unspecified => SameSite::Unspecified,
            StateSameSite::None => SameSite::NoRestriction,
            StateSameSite::Lax => SameSite::Lax,
            StateSameSite::Strict => SameSite::Strict,
        },
        priority: Priority::Medium,
        expires: cookie
            .expires
            .filter(|expires| *expires >= 0.0)
            .map(|expires| (expires * 1_000_000.0) as i64 + CHROMIUM_EPOCH_OFFSET_US),
        creation: now_us,
        last_access: now_us,
        source_scheme: if cookie.secure { 2 } else { 0 },
    }
}

impl Engine {
    /// Every cookie of the space with its value (`state save`; never returned to callers).
    pub(super) fn state_read_jar(
        &self,
        space: &str,
    ) -> Result<Vec<nautaz_protocol::StateCookie>, CommandError> {
        let manager = self.cookie_manager(space)?;
        let cancel = CancelContext::new(self.cancel.clone(), space);
        let state = Arc::new(Mutex::new(ValueWalkState::default()));
        let released = Arc::new(AtomicBool::new(false));
        let mut visitor =
            CookieValueWalk::new(state.clone(), Arc::new(ReleasedFlag(released.clone())));
        if manager.visit_all_cookies(Some(&mut visitor)) == 0 {
            return Err(set_failed(
                "the cookie manager of this space is not accessible",
            ));
        }
        drop(visitor);
        pump_until(Instant::now(), &cancel, false, || {
            if released.load(Ordering::SeqCst) {
                return true;
            }
            let state = state.lock().unwrap();
            state.total.is_some_and(|total| state.visits >= total)
        })?;
        Ok(std::mem::take(&mut state.lock().unwrap().seen))
    }

    /// Set the cookies of a state file; returns the jar keys of the ones CEF accepted and
    /// how many it refused.
    pub(super) fn state_set_cookies(
        &self,
        space: &str,
        cookies: &[nautaz_protocol::StateCookie],
    ) -> Result<(Vec<CookieKey>, u32), CommandError> {
        let manager = self.cookie_manager(space)?;
        let cancel = CancelContext::new(self.cancel.clone(), space);
        let now_us = unix_time_ms() as i64 * 1_000 + CHROMIUM_EPOCH_OFFSET_US;
        let cookies: Vec<ImportedCookie> = cookies
            .iter()
            .map(|cookie| imported_from_state(cookie, now_us))
            .collect();
        let slots: SetSlots = Arc::new(Mutex::new(vec![None; cookies.len()]));
        for (index, cookie) in cookies.iter().enumerate() {
            let url = CefString::from(cookie.set_url().as_str());
            let mut callback = CookieSetDone::new(slots.clone(), index);
            if manager.set_cookie(Some(&url), Some(&cef_cookie(cookie)), Some(&mut callback)) == 0 {
                slots.lock().unwrap()[index] = Some(false);
            }
        }
        pump_until(Instant::now(), &cancel, true, || {
            slots.lock().unwrap().iter().all(Option::is_some)
        })?;
        let results = slots.lock().unwrap().clone();
        let mut keys = Vec::new();
        let mut failed = 0;
        for (cookie, result) in cookies.iter().zip(results) {
            if result == Some(true) {
                keys.push(jar_key(cookie));
            } else {
                failed += 1;
            }
        }
        Ok((keys, failed))
    }
}

/// How long a session cookie of a QA profile is kept after its space closes.
const PROFILE_SESSION_COOKIE_DAYS: f64 = 30.0;

wrap_completion_callback! {
    struct FlushDone {
        done: Arc<AtomicBool>,
    }
    impl CompletionCallback {
        fn on_complete(&self) {
            self.done.store(true, Ordering::SeqCst);
        }
    }
}

impl Engine {
    /// Spec 042-B: writes the cookies of a QA profile space to its folder before the space
    /// closes (Chromium batches cookie writes), so the host can save the profile. Bounded:
    /// a manager that never answers costs at most two seconds.
    ///
    /// Chromium drops session cookies (no expiry) when it loads a cookie store outside a
    /// session restore, even with `persist_session_cookies`, so the sign-in of a site that
    /// uses them would be lost at the next opening. They are kept as cookies that expire
    /// [`PROFILE_SESSION_COOKIE_DAYS`] after the space closes (values stay in memory).
    pub(super) fn flush_profile_cookies(&self, space: &str) {
        let Some(page) = self.pages.get(space) else {
            return;
        };
        if page.shared.lock().unwrap().state.profile.is_none() {
            return;
        }
        if let Ok(jar) = self.state_read_jar(space) {
            let until = unix_time_ms() as f64 / 1000.0 + PROFILE_SESSION_COOKIE_DAYS * 86_400.0;
            let session: Vec<_> = jar
                .into_iter()
                .filter(|cookie| cookie.expires.is_none())
                .map(|mut cookie| {
                    cookie.expires = Some(until);
                    cookie
                })
                .collect();
            if !session.is_empty() {
                let _ = self.state_set_cookies(space, &session);
            }
        }
        let Some(manager) = page.context.cookie_manager(None) else {
            return;
        };
        let done = Arc::new(AtomicBool::new(false));
        let mut callback = FlushDone::new(done.clone());
        if manager.flush_store(Some(&mut callback)) == 0 {
            return;
        }
        let started = Instant::now();
        while !done.load(Ordering::SeqCst) && started.elapsed() < Duration::from_secs(2) {
            crate::pump::wait_pump();
            crate::pump::pause(Duration::from_millis(2));
        }
    }
}
