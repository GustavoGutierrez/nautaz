//! Spec 026: network interception (`route`), network/CPU/geolocation/permission
//! emulation, `har` and `trace`. The decisions are pure in `nautaz-protocol`; this module
//! only applies them through CEF: `RequestHandler`/`ResourceHandler` for routes, the page
//! DevTools session for throttling and geolocation, the space's `RequestContext` content
//! settings for permissions (`Browser.grantPermissions` cannot reach a per-space
//! in-memory context: spike in the spec) and DevTools `Tracing` for traces.

use super::devtools::DevTools;
use super::*;
use nautaz_protocol::{
    EnvironmentPatch, HarContext, HarQuery, MAX_TRACE_BYTES, MAX_TRACE_DURATION_MS,
    PermissionSetting, ResolvedEnvironment, RouteAction, RouteDecision, RouteMark, RoutePolicy,
    RouteQuery, RouteRequest, TraceQuery, build_har, check_geolocation_grant, decode_base64,
    emulation_throttled, merge_environment, permission_setting, route_event, summarize_trace,
    trace_events,
};
use std::collections::BTreeSet;
use std::io::Write as _;
use std::time::Instant;

// ---------------------------------------------------------------------------------------
// Interception
// ---------------------------------------------------------------------------------------

/// Decide the route of one request (first matching rule) and record the event. `None`
/// unless `policy.routes` is `allow` and a rule matches.
pub(super) fn route_request(
    surface: &mut Surface,
    url: &str,
    method: &str,
    resource_type: &str,
    is_navigation: bool,
) -> Option<RouteDecision> {
    if surface.state.policies.routes != RoutePolicy::Allow || surface.state.routes.is_empty() {
        return None;
    }
    let decision = surface.state.routes.decide(RouteRequest {
        url,
        method,
        resource_type,
        is_navigation,
    })?;
    let mut event = route_event(&decision, url, method, unix_time_ms());
    event.url = surface.state.secrets.scrub(&event.url);
    surface.state.route_events.push(event);
    Some(decision)
}

pub(super) fn route_mark(decision: &RouteDecision) -> RouteMark {
    RouteMark {
        id: decision.rule.clone(),
        action: decision.action.name().to_string(),
    }
}

/// `continue`: add/override request headers before the request is sent.
pub(super) fn apply_continue_headers(action: &Option<RouteAction>, request: &mut cef::Request) {
    if let Some(RouteAction::Continue { headers }) = action {
        for (name, value) in headers {
            request.set_header_by_name(
                Some(&CefString::from(name.as_str())),
                Some(&CefString::from(value.as_str())),
                1,
            );
        }
    }
}

/// `fulfill`/`abort` are answered by our own resource handler; `continue` is not.
pub(super) fn route_resource_handler(action: &Option<RouteAction>) -> Option<ResourceHandler> {
    match action {
        Some(action @ (RouteAction::Fulfill { .. } | RouteAction::Abort { .. })) => {
            Some(RouteResponse::new(action.clone(), Arc::new(Mutex::new(0))))
        }
        _ => None,
    }
}

fn abort_error(reason: &str) -> Errorcode {
    match reason {
        "aborted" => Errorcode::ABORTED,
        "timedout" => Errorcode::TIMED_OUT,
        "accessdenied" => Errorcode::ACCESS_DENIED,
        "connectionrefused" => Errorcode::CONNECTION_REFUSED,
        "connectionreset" => Errorcode::CONNECTION_RESET,
        "internetdisconnected" => Errorcode::INTERNET_DISCONNECTED,
        "namenotresolved" => Errorcode::NAME_NOT_RESOLVED,
        "blockedbyclient" => Errorcode::BLOCKED_BY_CLIENT,
        _ => Errorcode::FAILED,
    }
}

fn status_text(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

wrap_resource_handler! {
    struct RouteResponse {
        action: RouteAction,
        offset: Arc<Mutex<usize>>,
    }
    impl ResourceHandler {
        fn open(&self, _request: Option<&mut cef::Request>, handle_request: Option<&mut i32>, _callback: Option<&mut Callback>) -> i32 {
            if let Some(handle) = handle_request {
                *handle = 1;
            }
            1
        }
        fn response_headers(&self, response: Option<&mut Response>, response_length: Option<&mut i64>, _redirect_url: Option<&mut CefString>) {
            let Some(response) = response else { return };
            match &self.action {
                RouteAction::Abort { reason } => {
                    response.set_error(abort_error(reason));
                    if let Some(length) = response_length {
                        *length = 0;
                    }
                }
                RouteAction::Fulfill { status, headers, body } => {
                    response.set_status(i32::from(*status));
                    response.set_status_text(Some(&CefString::from(status_text(*status))));
                    let content_type = headers
                        .iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
                        .map(|(_, value)| value.as_str());
                    let mime = content_type
                        .and_then(|value| value.split(';').next())
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .unwrap_or("application/octet-stream");
                    response.set_mime_type(Some(&CefString::from(mime)));
                    if let Some(charset) = content_type
                        .and_then(|value| value.split(';').find_map(|part| part.trim().strip_prefix("charset=")))
                    {
                        response.set_charset(Some(&CefString::from(charset)));
                    }
                    for (name, value) in headers {
                        response.set_header_by_name(
                            Some(&CefString::from(name.as_str())),
                            Some(&CefString::from(value.as_str())),
                            1,
                        );
                    }
                    if let Some(length) = response_length {
                        *length = body.len() as i64;
                    }
                }
                RouteAction::Continue { .. } => {}
            }
        }
        fn read(&self, data_out: *mut u8, bytes_to_read: i32, bytes_read: Option<&mut i32>, _callback: Option<&mut ResourceReadCallback>) -> i32 {
            let RouteAction::Fulfill { body, .. } = &self.action else {
                if let Some(read) = bytes_read {
                    *read = 0;
                }
                return 0;
            };
            let mut offset = self.offset.lock().unwrap();
            let remaining = body.len().saturating_sub(*offset);
            let count = remaining.min(bytes_to_read.max(0) as usize);
            if count == 0 || data_out.is_null() {
                if let Some(read) = bytes_read {
                    *read = 0;
                }
                return 0;
            }
            // SAFETY: CEF hands a writable buffer of `bytes_to_read` bytes; `count` fits.
            unsafe { std::ptr::copy_nonoverlapping(body[*offset..].as_ptr(), data_out, count) };
            *offset += count;
            if let Some(read) = bytes_read {
                *read = count as i32;
            }
            1
        }
        fn cancel(&self) {}
    }
}

// ---------------------------------------------------------------------------------------
// Permissions (per-space content settings)
// ---------------------------------------------------------------------------------------

fn content_type(permission: &str) -> Option<ContentSettingTypes> {
    Some(match permission {
        "geolocation" => ContentSettingTypes::GEOLOCATION,
        "notifications" => ContentSettingTypes::NOTIFICATIONS,
        "camera" => ContentSettingTypes::MEDIASTREAM_CAMERA,
        "microphone" => ContentSettingTypes::MEDIASTREAM_MIC,
        "clipboard" => ContentSettingTypes::CLIPBOARD_READ_WRITE,
        _ => return None,
    })
}

fn origin_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    Some(format!("{}/", parsed.origin().ascii_serialization()))
}

/// Apply the space's permission decisions to one (requesting, top-level) origin pair of
/// its own request context. `grant` = allow, explicit `deny` = block, absent = default
/// (our prompt handler denies it).
fn apply_permissions_to(
    context: &RequestContext,
    surface: &mut Surface,
    requesting: &str,
    top_level: &str,
) {
    let has_any = surface.state.emulation.permissions.is_some();
    let key = (requesting.to_string(), top_level.to_string());
    if !has_any && !surface.permission_origins.contains(&key) {
        return;
    }
    for name in nautaz_protocol::EMULATION_PERMISSIONS {
        let Some(kind) = content_type(name) else {
            continue;
        };
        let explicit = surface
            .state
            .emulation
            .permissions
            .as_ref()
            .and_then(|map| map.get(name).copied());
        let value = match explicit {
            Some(PermissionSetting::Grant) => ContentSettingValues::ALLOW,
            Some(PermissionSetting::Deny) => ContentSettingValues::BLOCK,
            None => ContentSettingValues::DEFAULT,
        };
        context.set_content_setting(
            Some(&CefString::from(requesting)),
            Some(&CefString::from(top_level)),
            kind,
            value,
        );
    }
    surface.permission_origins.insert(key);
}

/// `on_before_browse`: a frame is about to load `url`; give its origin the space's
/// permissions before any script can ask.
pub(super) fn permissions_for_navigation(
    shared: &Shared,
    browser: &mut Browser,
    frame: &cef::Frame,
    url: &str,
) {
    let Some(requesting) = origin_url(url) else {
        return;
    };
    let top_level = if frame.is_main() != 0 {
        requesting.clone()
    } else {
        browser
            .main_frame()
            .and_then(|main| origin_url(&CefString::from(&main.url()).to_string()))
            .unwrap_or_else(|| requesting.clone())
    };
    let Some(context) = browser.host().and_then(|host| host.request_context()) else {
        return;
    };
    let mut surface = shared.lock().unwrap();
    apply_permissions_to(&context, &mut surface, &requesting, &top_level);
}

fn apply_permissions_now(page: &Page) {
    let url = CefString::from(
        &page
            .browser
            .main_frame()
            .map(|frame| frame.url())
            .unwrap_or_default(),
    )
    .to_string();
    let mut surface = page.shared.lock().unwrap();
    let mut pairs: BTreeSet<(String, String)> = surface.permission_origins.clone();
    if let Some(origin) = origin_url(&url) {
        pairs.insert((origin.clone(), origin));
    }
    for (requesting, top_level) in pairs {
        apply_permissions_to(&page.context, &mut surface, &requesting, &top_level);
    }
}

/// Camera/microphone `getUserMedia`: only what the space granted.
pub(super) fn media_access_mask(shared: &Shared, requested: u32) -> u32 {
    let state = &shared.lock().unwrap().state.emulation;
    // CEF bitflag enums are `i32` on windows-msvc and `u32` elsewhere.
    #[allow(clippy::unnecessary_cast)]
    let audio = MediaAccessPermissionTypes::DEVICE_AUDIO_CAPTURE.get_raw() as u32;
    #[allow(clippy::unnecessary_cast)]
    let video = MediaAccessPermissionTypes::DEVICE_VIDEO_CAPTURE.get_raw() as u32;
    let mut allowed = 0;
    if permission_setting(state, "microphone") == PermissionSetting::Grant {
        allowed |= audio;
    }
    if permission_setting(state, "camera") == PermissionSetting::Grant {
        allowed |= video;
    }
    requested & allowed
}

// ---------------------------------------------------------------------------------------
// Emulation (network, CPU, geolocation, permissions)
// ---------------------------------------------------------------------------------------

fn devtools_error(field: &str, error: String) -> CommandError {
    CommandError::new(
        "UNSUPPORTED_EMULATION",
        format!("{field}: DevTools refused the override: {error}"),
    )
}

fn set_network(
    devtools: &mut DevTools,
    network: Option<&nautaz_protocol::NetworkEmulation>,
) -> Result<(), CommandError> {
    let params = match network {
        Some(network) => json!({
            "offline": network.offline,
            "latency": network.latency_ms,
            "downloadThroughput": network.download_bytes_per_sec(),
            "uploadThroughput": network.upload_bytes_per_sec(),
        }),
        None => {
            json!({"offline": false, "latency": 0, "downloadThroughput": -1, "uploadThroughput": -1})
        }
    };
    devtools
        .call("Network.enable", json!({}))
        .map_err(|error| devtools_error("network", error))?;
    devtools
        .call("Network.emulateNetworkConditions", params)
        .map_err(|error| devtools_error("network", error))?;
    Ok(())
}

/// The spec 026 part of `emulation` (after the F29 fields were applied).
pub(super) fn apply_environment(
    page: &Page,
    environment: EnvironmentPatch,
) -> Result<(), CommandError> {
    if environment.is_empty() {
        return Ok(());
    }
    let resolved: ResolvedEnvironment = nautaz_protocol::validate_emulation_request(
        &EmulationState::default(),
        &environment,
        false,
    )?;
    check_geolocation_grant(&page.shared.lock().unwrap().state.emulation, &resolved)?;
    let mut devtools = DevTools::open_shared(&page.browser).map_err(CommandError::from)?;
    if let Some(network) = &resolved.network {
        set_network(&mut devtools, network.as_ref())?;
    }
    if let Some(rate) = resolved.cpu_throttling {
        devtools
            .call("Emulation.setCPUThrottlingRate", json!({"rate": rate}))
            .map_err(|error| devtools_error("cpuThrottling", error))?;
    }
    if let Some(location) = resolved.geolocation {
        devtools
                .call(
                    "Emulation.setGeolocationOverride",
                    json!({
                        "latitude": location.latitude,
                        "longitude": location.longitude,
                        "accuracy": location.accuracy.unwrap_or(nautaz_protocol::DEFAULT_GEOLOCATION_ACCURACY),
                    }),
                )
                .map_err(|error| devtools_error("geolocation", error))?;
    }
    merge_environment(&mut page.shared.lock().unwrap().state.emulation, &resolved);
    if resolved.permissions.is_some() {
        apply_permissions_now(page);
    }
    Ok(())
}

/// `emulation reset`: real network and CPU, no location, permissions back to default.
pub(super) fn reset_environment(page: &Page) -> Result<(), CommandError> {
    let had = {
        let state = &page.shared.lock().unwrap().state.emulation;
        state.network.is_some()
            || state.cpu_throttling.is_some()
            || state.geolocation.is_some()
            || state.permissions.is_some()
    };
    {
        let mut surface = page.shared.lock().unwrap();
        surface.state.emulation.permissions = None;
        let pairs = surface.permission_origins.clone();
        for (requesting, top_level) in pairs {
            apply_permissions_to(&page.context, &mut surface, &requesting, &top_level);
        }
        surface.permission_origins.clear();
    }
    if !had {
        return Ok(());
    }
    let mut devtools = DevTools::open_shared(&page.browser).map_err(CommandError::from)?;
    set_network(&mut devtools, None)?;
    let _ = devtools.call("Emulation.setCPUThrottlingRate", json!({"rate": 1}));
    let _ = devtools.call("Emulation.clearGeolocationOverride", json!({}));
    Ok(())
}

/// `metrics`/`trace`: say when the numbers are emulated, not real.
pub(super) fn throttling_view(state: &EmulationState) -> Value {
    json!({
        "throttled": emulation_throttled(state),
        "network": state.network,
        "cpuThrottling": state.cpu_throttling,
    })
}

// ---------------------------------------------------------------------------------------
// route / har
// ---------------------------------------------------------------------------------------

impl Engine {
    pub(super) fn execute_route(&mut self, query: RouteQuery) -> Result<Value, CommandError> {
        let page = self.pages.get(&query.space).ok_or("Unknown space")?;
        // Spec 032: a `fulfill.bodyFile` is read (≤ 1 MiB, F35 rules under <uploads>)
        // before the lock; the lease and the policy are still checked first below.
        let body_file = query
            .rule
            .as_ref()
            .and_then(|rule| rule.fulfill.as_ref())
            .and_then(|fulfill| fulfill.body_file.clone());
        let file_body = match (&body_file, query.action.as_str()) {
            (Some(file), "add") => {
                let uploads = {
                    let mut surface = page.shared.lock().unwrap();
                    surface
                        .state
                        .check_lease(query.lease.as_deref(), unix_time_ms())?;
                    if surface.state.policies.routes != RoutePolicy::Allow {
                        return Err(route_policy_deny());
                    }
                    surface.uploads_root.clone()
                };
                Some(nautaz_protocol::resolve_route_body_file(&uploads, file)?)
            }
            _ => None,
        };
        let mut surface = page.shared.lock().unwrap();
        if query.requires_lease() {
            surface
                .state
                .check_lease(query.lease.as_deref(), unix_time_ms())?;
        }
        let policy = surface.state.policies.routes;
        let mut response = match query.action.as_str() {
            "add" => {
                if policy != RoutePolicy::Allow {
                    return Err(route_policy_deny());
                }
                let rule = query.rule.clone().expect("validated");
                let id = surface.state.routes.add_with_body_file(rule, file_body)?;
                // Spec 032 R6: service worker fetches skip the RequestHandler; route them
                // through DevTools `Fetch` on the worker's auto-attached session.
                if !self.sw_routes.contains_key(&query.space)
                    && let Some(registration) =
                        intercept_service_workers(&page.browser, page.shared.clone())
                {
                    self.sw_routes.insert(query.space.clone(), registration);
                }
                json!({"added": id})
            }
            "remove" => {
                let id = query.id.as_deref().expect("validated");
                surface.state.routes.remove(id)?;
                json!({"removed": id})
            }
            "clear" => json!({"cleared": surface.state.routes.clear()}),
            _ => surface.state.routes.list(),
        };
        response["routes"] = json!(surface.state.routes.status(policy));
        if query.action != "list" {
            response["rules"] = surface.state.routes.list()["rules"].clone();
        }
        Ok(response)
    }

    pub(super) fn execute_har(&mut self, query: HarQuery) -> Result<Value, CommandError> {
        let page = self.pages.get(&query.space).ok_or("Unknown space")?;
        let document = {
            let surface = page.shared.lock().unwrap();
            let mut document = build_har(
                surface.state.resources.records(),
                surface.state.resources.dropped(),
                &query,
                HarContext {
                    version: env!("CARGO_PKG_VERSION"),
                    now_unix_ms: unix_time_ms(),
                    now_mono_ms: monotonic_ms(),
                },
            );
            // Value-based scrub of this space's tracked secrets, like every other output.
            let text = surface.state.secrets.scrub(&document.to_string());
            document = serde_json::from_str(&text).unwrap_or(document);
            document
        };
        let entries = document["log"]["entries"].as_array().map_or(0, Vec::len);
        let pages = document["log"]["pages"].as_array().map_or(0, Vec::len);
        let truncated = document["log"].get("comment").is_some();
        let path = write_artifact(
            nautaz_protocol::ArtifactKind::Har,
            "har",
            &serde_json::to_vec_pretty(&document).unwrap_or_default(),
        )?;
        let (bytes, sha256) = sha256_file(&path).map_err(|error| {
            CommandError::new("HAR_FAILED", format!("HAR was not written: {error}"))
        })?;
        Ok(json!({
            "path": path.display().to_string(),
            "entries": entries,
            "pages": pages,
            "truncated": truncated,
            "bodies": false,
            "bytes": bytes,
            "sha256": sha256,
            "format": "har/1.2",
        }))
    }
}

/// Spec 032: `<effective har/traces folder>/<uuid>.<ext>`, 0600, in a 0700 directory.
fn write_artifact(
    kind: nautaz_protocol::ArtifactKind,
    ext: &str,
    bytes: &[u8],
) -> Result<PathBuf, CommandError> {
    let dir = nautaz_runtime::artifact_dirs::dir(kind);
    nautaz_runtime::retention::create_private_dir(&dir).map_err(|error| {
        CommandError::new(
            "ARTIFACT_WRITE_FAILED",
            format!("cannot create {}: {error}", dir.display()),
        )
    })?;
    let dir = std::path::absolute(&dir).unwrap_or(dir);
    let path = dir.join(format!("{}.{ext}", uuid::Uuid::new_v4()));
    let mut file = private_file(&path)?;
    file.write_all(bytes).map_err(|error| {
        CommandError::new(
            "ARTIFACT_WRITE_FAILED",
            format!("{}: {error}", path.display()),
        )
    })?;
    Ok(path)
}

pub(super) fn private_file(path: &Path) -> Result<std::fs::File, CommandError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map_err(|error| {
        CommandError::new(
            "ARTIFACT_WRITE_FAILED",
            format!("{}: {error}", path.display()),
        )
    })
}

// ---------------------------------------------------------------------------------------
// Service workers (spec 032 R6)
// ---------------------------------------------------------------------------------------

/// Message ids of the service worker interception, below the other DevTools ranges
/// (whose observers keep only ids from `DEVTOOLS_ID_BASE` up).
const SW_ID_BASE: i32 = 1_200_000;
static SW_NEXT_ID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

fn sw_send(host: &cef::BrowserHost, session: Option<&str>, method: &str, params: Value) {
    let id = SW_ID_BASE + SW_NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 200_000;
    let mut message = json!({"id": id, "method": method, "params": params});
    if let Some(session) = session {
        message["sessionId"] = json!(session);
    }
    host.send_dev_tools_message(Some(message.to_string().as_bytes()));
}

/// DevTools `Fetch` resource types to the F26 names rules filter on.
fn fetch_resource_type(kind: &str) -> &'static str {
    match kind {
        "Document" => "main_frame",
        "Stylesheet" => "stylesheet",
        "Image" => "image",
        "Media" => "media",
        "Font" => "font",
        "Script" => "script",
        "XHR" | "Fetch" | "EventSource" => "xhr",
        "Ping" => "ping",
        "Prefetch" => "prefetch",
        "CSPViolationReport" => "csp_report",
        _ => "other",
    }
}

/// `abort` reasons as DevTools `Network.ErrorReason`.
fn fetch_error_reason(reason: &str) -> &'static str {
    match reason {
        "aborted" => "Aborted",
        "timedout" => "TimedOut",
        "accessdenied" => "AccessDenied",
        "connectionrefused" => "ConnectionRefused",
        "connectionreset" => "ConnectionReset",
        "internetdisconnected" => "InternetDisconnected",
        "namenotresolved" => "NameNotResolved",
        "blockedbyclient" => "BlockedByClient",
        _ => "Failed",
    }
}

wrap_dev_tools_message_observer! {
    struct ServiceWorkerRoutes {
        shared: Shared,
    }
    impl DevToolsMessageObserver {
        fn on_dev_tools_message(&self, browser: Option<&mut Browser>, message: Option<&[u8]>) -> i32 {
            let Some(message) = message.filter(|bytes| {
                // Only events of child sessions concern us; skip everything else unparsed.
                bytes.windows(9).any(|w| w == b"sessionId")
                    || bytes.windows(22).any(|w| w == b"Target.attachedToTarget")
            }) else {
                return 0;
            };
            let Some(host) = browser.and_then(|browser| browser.host()) else {
                return 0;
            };
            let Ok(message) = serde_json::from_slice::<Value>(message) else {
                return 0;
            };
            match message["method"].as_str() {
                Some("Target.attachedToTarget")
                    if message["params"]["targetInfo"]["type"] == "service_worker" =>
                {
                    if let Some(session) = message["params"]["sessionId"].as_str() {
                        sw_send(&host, Some(session), "Fetch.enable",
                            json!({"patterns": [{"urlPattern": "*", "requestStage": "Request"}]}));
                    }
                }
                Some("Fetch.requestPaused") => {
                    let session = message["sessionId"].as_str();
                    let params = &message["params"];
                    let request_id = params["requestId"].clone();
                    let url = params["request"]["url"].as_str().unwrap_or_default();
                    let method = params["request"]["method"].as_str().unwrap_or("GET");
                    let kind = fetch_resource_type(params["resourceType"].as_str().unwrap_or_default());
                    let decision = {
                        let mut surface = self.shared.lock().unwrap();
                        route_request(&mut surface, url, method, kind, false)
                    };
                    let (verb, reply) = match decision.map(|decision| decision.action) {
                        Some(RouteAction::Abort { reason }) => ("Fetch.failRequest",
                            json!({"requestId": request_id, "errorReason": fetch_error_reason(&reason)})),
                        Some(RouteAction::Fulfill { status, headers, body }) => ("Fetch.fulfillRequest",
                            json!({"requestId": request_id, "responseCode": status,
                                   "responseHeaders": headers.iter().map(|(name, value)| json!({"name": name, "value": value})).collect::<Vec<_>>(),
                                   "body": encode_base64(&body)})),
                        Some(RouteAction::Continue { headers }) => {
                            let mut merged: Vec<(String, String)> = params["request"]["headers"]
                                .as_object()
                                .map(|object| object.iter()
                                    .filter(|(name, _)| !headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)))
                                    .map(|(name, value)| (name.clone(), value.as_str().unwrap_or_default().to_string()))
                                    .collect())
                                .unwrap_or_default();
                            merged.extend(headers);
                            ("Fetch.continueRequest", json!({"requestId": request_id,
                                "headers": merged.iter().map(|(name, value)| json!({"name": name, "value": value})).collect::<Vec<_>>()}))
                        }
                        None => ("Fetch.continueRequest", json!({"requestId": request_id})),
                    };
                    sw_send(&host, session, verb, reply);
                }
                _ => {}
            }
            0
        }
    }
}

/// Standard base64 with padding (DevTools `Fetch.fulfillRequest` body).
fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for (index, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if index <= chunk.len() {
                out.push(TABLE[((n >> shift) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Spec 032 R6: auto-attach the page's DevTools session to its service workers and route
/// their fetches with the space's rules (measured in `e2e_s3_network.py`). The observer
/// lives until the space closes: a worker with `Fetch` enabled waits for our answer.
fn intercept_service_workers(browser: &Browser, shared: Shared) -> Option<cef::Registration> {
    let host = browser.host()?;
    let mut observer = ServiceWorkerRoutes::new(shared);
    let registration = host.add_dev_tools_message_observer(Some(&mut observer))?;
    sw_send(
        &host,
        None,
        "Target.setAutoAttach",
        json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}),
    );
    Some(registration)
}

// ---------------------------------------------------------------------------------------
// trace
// ---------------------------------------------------------------------------------------

type TraceEvents = Arc<Mutex<Option<Value>>>;

wrap_dev_tools_message_observer! {
    struct TraceObserver {
        complete: TraceEvents,
    }
    impl DevToolsMessageObserver {
        fn on_dev_tools_event(&self, _browser: Option<&mut Browser>, method: Option<&CefString>, params: Option<&[u8]>) {
            if method.is_some_and(|m| m.to_string() == "Tracing.tracingComplete") {
                let value = params
                    .and_then(|bytes| serde_json::from_slice(bytes).ok())
                    .unwrap_or(Value::Null);
                *self.complete.lock().unwrap() = Some(value);
            }
        }
    }
}

/// The one trace of the process (Chromium traces the whole browser: `TRACE_BUSY`).
pub(super) struct TraceSession {
    space: String,
    started: Instant,
    started_unix_ms: u64,
    categories: Vec<String>,
    complete: TraceEvents,
    _registration: cef::Registration,
    /// `Tracing.end` was sent (by `stop` or by the 60 s limit).
    ended: Option<&'static str>,
}

impl Engine {
    pub(super) fn execute_trace(&mut self, query: TraceQuery) -> Result<Value, CommandError> {
        let page = self.pages.get(&query.space).ok_or("Unknown space")?;
        if query.requires_lease() {
            page.shared
                .lock()
                .unwrap()
                .state
                .check_lease(query.lease.as_deref(), unix_time_ms())?;
        }
        match query.action.as_str() {
            "start" => self.trace_start(&query),
            "stop" => self.trace_stop(&query.space),
            _ => Ok(self.trace_status(&query.space)),
        }
    }

    fn trace_status(&self, space: &str) -> Value {
        match &self.trace {
            Some(session) if session.space == space => json!({
                "active": session.ended.is_none(),
                "ended": session.ended,
                "elapsedMs": session.started.elapsed().as_millis() as u64,
                "categories": session.categories,
                "maxDurationMs": MAX_TRACE_DURATION_MS,
            }),
            Some(session) => json!({"active": false, "busyBy": session.space}),
            None => json!({"active": false}),
        }
    }

    fn trace_start(&mut self, query: &TraceQuery) -> Result<Value, CommandError> {
        if let Some(session) = &self.trace {
            return Err(CommandError::new(
                "TRACE_BUSY",
                format!(
                    "a trace is already running in space {} (one per process: Chromium traces the whole browser)",
                    session.space
                ),
            ));
        }
        let page = self.pages.get(&query.space).ok_or("Unknown space")?;
        let host = page.browser.host().ok_or("Missing host")?;
        let complete: TraceEvents = Arc::new(Mutex::new(None));
        let mut observer = TraceObserver::new(complete.clone());
        let registration = host
            .add_dev_tools_message_observer(Some(&mut observer))
            .ok_or_else(|| CommandError::new("TRACE_FAILED", "DevTools observer was rejected"))?;
        let categories = query.category_list();
        let mut devtools = DevTools::open_shared(&page.browser).map_err(CommandError::from)?;
        devtools
            .call(
                "Tracing.start",
                json!({
                    "transferMode": "ReturnAsStream",
                    "streamFormat": "json",
                    "traceConfig": {"recordMode": "recordUntilFull", "includedCategories": categories},
                }),
            )
            .map_err(|error| CommandError::new("TRACE_FAILED", format!("Tracing.start: {error}")))?;
        let throttling = throttling_view(&page.shared.lock().unwrap().state.emulation);
        self.trace = Some(TraceSession {
            space: query.space.clone(),
            started: Instant::now(),
            started_unix_ms: unix_time_ms(),
            categories: categories.clone(),
            complete,
            _registration: registration,
            ended: None,
        });
        Ok(json!({
            "tracing": true,
            "categories": categories,
            "maxDurationMs": MAX_TRACE_DURATION_MS,
            "maxBytes": MAX_TRACE_BYTES,
            "emulation": throttling,
        }))
    }

    fn trace_stop(&mut self, space: &str) -> Result<Value, CommandError> {
        if self
            .trace
            .as_ref()
            .is_none_or(|session| session.space != space)
        {
            return Err(CommandError::new(
                "TRACE_NOT_STARTED",
                "no trace is running in this space; use trace start first",
            ));
        }
        let page = self.pages.get(space).ok_or("Unknown space")?;
        let mut devtools = DevTools::open_shared(&page.browser).map_err(CommandError::from)?;
        let session = self.trace.take().expect("checked");
        let stop_reason = session.ended.unwrap_or("stop");
        if session.ended.is_none() {
            devtools.call("Tracing.end", json!({})).map_err(|error| {
                CommandError::new("TRACE_FAILED", format!("Tracing.end: {error}"))
            })?;
        }
        let duration_ms = session.started.elapsed().as_millis() as u64;
        // Chromium flushes every process before `tracingComplete`.
        let deadline = Instant::now() + Duration::from_secs(30);
        let complete = loop {
            if let Some(value) = session.complete.lock().unwrap().take() {
                break value;
            }
            if Instant::now() >= deadline {
                return Err(CommandError::new(
                    "TRACE_FAILED",
                    "Tracing.tracingComplete did not arrive within 30 s",
                ));
            }
            crate::pump::wait_pump();
            crate::pump::pause(Duration::from_millis(5));
        };
        let handle = complete["stream"].as_str().ok_or_else(|| {
            CommandError::new("TRACE_FAILED", "tracingComplete carried no stream")
        })?;
        let dir_bytes: Vec<u8> = Vec::new();
        let path = write_artifact(nautaz_protocol::ArtifactKind::Traces, "json", &dir_bytes)?;
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .map_err(|error| CommandError::new("TRACE_FAILED", error.to_string()))?;
        let mut written: u64 = 0;
        let mut truncated = false;
        loop {
            let chunk = devtools
                .call("IO.read", json!({"handle": handle, "size": 1 << 20}))
                .map_err(|error| CommandError::new("TRACE_FAILED", format!("IO.read: {error}")))?;
            let data = chunk["data"].as_str().unwrap_or_default();
            let bytes = if chunk["base64Encoded"].as_bool() == Some(true) {
                decode_base64(data).unwrap_or_default()
            } else {
                data.as_bytes().to_vec()
            };
            if written + bytes.len() as u64 > MAX_TRACE_BYTES {
                truncated = true;
                break;
            }
            file.write_all(&bytes)
                .map_err(|error| CommandError::new("TRACE_FAILED", error.to_string()))?;
            written += bytes.len() as u64;
            if chunk["eof"].as_bool() != Some(false) {
                break;
            }
        }
        let _ = devtools.call("IO.close", json!({"handle": handle}));
        drop(file);
        let summary = if truncated {
            Value::Null
        } else {
            let parsed = nautaz_runtime::cooperative::offload(|| -> Result<Value, CommandError> {
                let bytes = std::fs::read(&path)
                    .map_err(|error| CommandError::new("TRACE_FAILED", error.to_string()))?;
                let document: Value = serde_json::from_slice(&bytes).map_err(|error| {
                    CommandError::new("TRACE_FAILED", format!("trace is not JSON: {error}"))
                })?;
                Ok(json!(summarize_trace(trace_events(&document))))
            });
            parsed.unwrap_or(Value::Null)
        };
        let (bytes, sha256) = sha256_file(&path)
            .map_err(|error| CommandError::new("TRACE_FAILED", error.to_string()))?;
        let throttling = throttling_view(&page.shared.lock().unwrap().state.emulation);
        // Spec 051 (I04): `insights longTaskAttribution` reads the last trace's tasks.
        if !summary.is_null() {
            self.remember_trace_long_tasks(space, &summary);
        }
        Ok(json!({
            "path": path.display().to_string(),
            "bytes": bytes,
            "sha256": sha256,
            "durationMs": duration_ms,
            "startedAt": session.started_unix_ms,
            "stopReason": stop_reason,
            "truncated": truncated,
            "dataLoss": complete["dataLossOccurred"].as_bool().unwrap_or(false),
            "categories": session.categories,
            "summary": summary,
            "emulation": throttling,
            "viewer": "Chrome DevTools > Performance > Load profile, or https://ui.perfetto.dev",
        }))
    }

    /// `tick`: end a trace that reached the 60 s limit (data kept for `stop`).
    pub(super) fn trace_tick(&mut self) {
        let Some(session) = self.trace.as_mut() else {
            return;
        };
        if session.ended.is_some()
            || session.started.elapsed() < Duration::from_millis(MAX_TRACE_DURATION_MS)
        {
            return;
        }
        session.ended = Some("maxDuration");
        if let Some(host) = self
            .pages
            .get(&session.space)
            .and_then(|page| page.browser.host())
        {
            let _ = devtools_execute(&host, "Tracing.end", None);
        }
    }

    /// A closing space ends its trace; the data is discarded.
    pub(super) fn trace_space_closed(&mut self, space: &str) {
        if self
            .trace
            .as_ref()
            .is_some_and(|session| session.space == space)
        {
            let session = self.trace.take().expect("checked");
            if session.ended.is_none()
                && let Some(host) = self.pages.get(space).and_then(|page| page.browser.host())
            {
                let _ = devtools_execute(&host, "Tracing.end", None);
            }
        }
    }
}

fn route_policy_deny() -> CommandError {
    CommandError::new(
        "POLICY_DENY",
        "network interception is off for this space: set policy routes:\"allow\" first",
    )
}

/// Spec 026 capabilities.
pub(super) fn with_capabilities(mut capabilities: Value) -> Value {
    if let Some(commands) = capabilities["commands"].as_array_mut() {
        for command in ["route", "har", "trace"] {
            commands.push(json!(command));
        }
    }
    if let Some(supported) = capabilities["emulation"]["supported"].as_array_mut() {
        for field in nautaz_protocol::ENVIRONMENT_FIELDS {
            supported.push(json!(field));
        }
    }
    capabilities["network"] = json!({
        "routes": {
            "default": "deny",
            "policy": "routes",
            "actions": ["abort", "fulfill", "continue"],
            "abortReasons": nautaz_protocol::ROUTE_ABORT_REASONS,
            "maxRules": nautaz_protocol::MAX_ROUTE_RULES,
            "maxBodyBytes": nautaz_protocol::MAX_ROUTE_BODY_BYTES,
            "patterns": ["glob", "regex"],
            "notIntercepted": ["websocket", "webrtc"],
            "serviceWorkers": true,
            "bodyFile": {"root": "uploads", "maxBytes": nautaz_protocol::MAX_ROUTE_BODY_BYTES},
        },
        "emulation": {
            "network": true,
            "profiles": nautaz_protocol::NETWORK_PROFILES,
            "cpu": true,
            "maxCpuThrottling": nautaz_protocol::MAX_CPU_THROTTLING,
            "geolocation": "override-only",
            "permissions": nautaz_protocol::EMULATION_PERMISSIONS,
            "permissionsDefault": "deny",
        },
        "har": {"version": "1.2", "bodies": false, "headers": "cache-only", "source": "resources"},
        "trace": {
            "perSpace": false,
            "concurrent": 1,
            "maxDurationMs": MAX_TRACE_DURATION_MS,
            "maxBytes": MAX_TRACE_BYTES,
            "defaultCategories": nautaz_protocol::TRACE_DEFAULT_CATEGORIES,
            "summary": ["longTasks", "mainThreadMs", "layoutShifts", "totalBlockingTimeMs"],
        },
    });
    capabilities
}

/// `acceptLanguage` without `userAgent`: F29 only set the header and the `Intl` locale, so
/// `navigator.language` kept the real one and gave the override away (spec 026, coherent
/// location). Keep the browser's own user agent and override the language with it.
pub(super) fn align_navigator_language(page: &Page, language: &str) -> Result<(), CommandError> {
    let mut devtools = DevTools::open_shared(&page.browser).map_err(CommandError::from)?;
    let version = devtools
        .call("Browser.getVersion", json!({}))
        .map_err(|error| devtools_error("acceptLanguage", error))?;
    let Some(user_agent) = version["userAgent"].as_str().filter(|ua| !ua.is_empty()) else {
        return Ok(());
    };
    devtools
        .call(
            "Emulation.setUserAgentOverride",
            json!({"userAgent": user_agent, "acceptLanguage": language}),
        )
        .map_err(|error| devtools_error("acceptLanguage", error))?;
    Ok(())
}
