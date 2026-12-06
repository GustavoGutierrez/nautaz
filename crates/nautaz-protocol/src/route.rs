//! Spec 026 `route`: per-space network interception rules (abort, fulfill, continue with
//! headers). Pure: validation, glob/regex matching, first-match-wins with `times`, the
//! status/list views and the evidence event. The engine only applies a [`RouteDecision`].

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// Rules per space.
pub const MAX_ROUTE_RULES: usize = 32;
/// Largest `fulfill` body (decoded bytes).
pub const MAX_ROUTE_BODY_BYTES: usize = 1024 * 1024;
/// Headers per `fulfill`/`continue`.
pub const MAX_ROUTE_HEADERS: usize = 64;
/// Longest `url` glob or `urlRegex`.
pub const MAX_ROUTE_PATTERN_BYTES: usize = 2048;
/// Longest header value.
pub const MAX_ROUTE_HEADER_VALUE_BYTES: usize = 8192;
/// F26 resource type names a rule may filter on.
pub const ROUTE_RESOURCE_TYPES: [&str; 18] = [
    "main_frame",
    "sub_frame",
    "stylesheet",
    "script",
    "image",
    "font",
    "sub_resource",
    "object",
    "media",
    "xhr",
    "ping",
    "service_worker",
    "shared_worker",
    "worker",
    "prefetch",
    "favicon",
    "csp_report",
    "other",
];
/// `abort` reasons (Chromium net errors the engine maps them to).
pub const ROUTE_ABORT_REASONS: [&str; 9] = [
    "failed",
    "aborted",
    "timedout",
    "accessdenied",
    "connectionrefused",
    "connectionreset",
    "internetdisconnected",
    "namenotresolved",
    "blockedbyclient",
];
pub const ROUTE_ACTIONS: [&str; 4] = ["add", "list", "remove", "clear"];

/// `policy.routes`: interception is opt-in per space.
#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RoutePolicy {
    #[default]
    Deny,
    Allow,
}
impl RoutePolicy {
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value {
            "deny" => Ok(Self::Deny),
            "allow" => Ok(Self::Allow),
            other => Err(CommandError::invalid_argument(format!(
                "routes must be deny or allow, got {other:?}"
            ))),
        }
    }
}

/// `fulfill`: answer the request with our own status, headers and body.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RouteFulfill {
    #[serde(default)]
    pub status: Option<u16>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// UTF-8 body.
    #[serde(default)]
    pub body: Option<String>,
    /// Binary body (standard base64).
    #[serde(default)]
    pub body_base64: Option<String>,
    /// Spec 032: body read from a file under `<uploads>` (F35 path rules).
    #[serde(default)]
    pub body_file: Option<String>,
    /// Shorthand for the `content-type` header.
    #[serde(default)]
    pub content_type: Option<String>,
}

/// `continue`: let the request through with extra/overridden request headers.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RouteContinue {
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

/// One rule as sent by the agent.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RouteRuleSpec {
    /// Glob over the whole URL (fragment excluded): `*`/`**` match any run of characters.
    #[serde(default)]
    pub url: Option<String>,
    /// Regular expression searched in the URL (fragment excluded).
    #[serde(default)]
    pub url_regex: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub resource_type: Option<String>,
    /// Matches before the rule is exhausted; unlimited when absent.
    #[serde(default)]
    pub times: Option<u32>,
    #[serde(default)]
    pub abort: Option<String>,
    #[serde(default)]
    pub fulfill: Option<RouteFulfill>,
    #[serde(rename = "continue", default)]
    pub continue_with: Option<RouteContinue>,
}

/// The `route` command.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RouteQuery {
    /// Required by the command; plan steps (spec 032) leave it out and use the plan's.
    #[serde(default)]
    pub space: String,
    pub action: String,
    #[serde(default)]
    pub rule: Option<RouteRuleSpec>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub lease: Option<String>,
}
impl RouteQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if self.space.is_empty() {
            return Err(CommandError::invalid_argument("route requires space"));
        }
        match self.action.as_str() {
            "add" => {
                let rule = self
                    .rule
                    .as_ref()
                    .ok_or_else(|| CommandError::invalid_argument("route add requires rule"))?;
                if self.id.is_some() {
                    return Err(CommandError::invalid_argument("route add takes no id"));
                }
                validate_route_rule(rule)
            }
            "remove" => {
                if self.rule.is_some() {
                    return Err(CommandError::invalid_argument("route remove takes no rule"));
                }
                match self.id.as_deref() {
                    Some(id) if !id.is_empty() && id.len() <= 32 => Ok(()),
                    _ => Err(CommandError::invalid_argument("route remove requires id")),
                }
            }
            "list" | "clear" => {
                if self.rule.is_some() || self.id.is_some() {
                    return Err(CommandError::invalid_argument(format!(
                        "route {} takes no rule or id",
                        self.action
                    )));
                }
                Ok(())
            }
            other => Err(CommandError::invalid_argument(format!(
                "route action must be add, list, remove or clear, got {other:?}"
            ))),
        }
    }
    /// `list` is a read; `add`/`remove`/`clear` change the space.
    pub fn requires_lease(&self) -> bool {
        self.action != "list"
    }
}

/// What the engine does with a matched request.
#[derive(Debug, Clone, PartialEq)]
pub enum RouteAction {
    /// Fail the request with this reason (one of [`ROUTE_ABORT_REASONS`]).
    Abort {
        reason: String,
    },
    Fulfill {
        status: u16,
        headers: Vec<(String, String)>,
        body: Arc<Vec<u8>>,
    },
    Continue {
        headers: Vec<(String, String)>,
    },
}
impl RouteAction {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Abort { .. } => "abort",
            Self::Fulfill { .. } => "fulfill",
            Self::Continue { .. } => "continue",
        }
    }
}

/// A request as seen by the engine before it is sent.
#[derive(Debug, Clone, Copy)]
pub struct RouteRequest<'a> {
    pub url: &'a str,
    pub method: &'a str,
    pub resource_type: &'a str,
    pub is_navigation: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RouteDecision {
    pub rule: String,
    pub action: RouteAction,
}

/// `route` mark on a `resources` record.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RouteMark {
    pub id: String,
    pub action: String,
}

/// One intercepted request in `status.routeEvents` and the evidence timeline. Never a body.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RouteEvent {
    pub timestamp_ms: u64,
    pub rule: String,
    pub action: String,
    pub url: String,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `status.routes`.
#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RouteStatus {
    pub policy: RoutePolicy,
    pub active: usize,
    pub hits: u64,
}

#[derive(Debug, Clone)]
struct RouteRule {
    id: String,
    spec: RouteRuleSpec,
    matcher: regex::Regex,
    method: Option<String>,
    remaining: Option<u32>,
    hits: u64,
    action: RouteAction,
    needs_content_type: bool,
    body_file: Option<String>,
}

/// Rules of one space, in order (first match wins).
#[derive(Debug, Clone, Default)]
pub struct RouteTable {
    rules: Vec<RouteRule>,
    next: u64,
    hits: u64,
}
impl RouteTable {
    pub fn add(&mut self, spec: RouteRuleSpec) -> Result<String, CommandError> {
        self.add_with_body_file(spec, None)
    }
    /// Spec 032: add a rule whose `fulfill.bodyFile` the engine already read (with
    /// [`resolve_route_body_file`]); `file_body` must be present exactly when it has one.
    pub fn add_with_body_file(
        &mut self,
        spec: RouteRuleSpec,
        file_body: Option<Vec<u8>>,
    ) -> Result<String, CommandError> {
        validate_route_rule(&spec)?;
        let body_file = spec
            .fulfill
            .as_ref()
            .and_then(|fulfill| fulfill.body_file.clone());
        if body_file.is_some() != file_body.is_some() {
            return Err(CommandError::invalid_argument(
                "fulfill bodyFile must be resolved under the uploads directory first",
            ));
        }
        if self.rules.len() >= MAX_ROUTE_RULES {
            return Err(CommandError::new(
                "ROUTE_LIMIT",
                format!("at most {MAX_ROUTE_RULES} route rules per space; remove or clear some"),
            ));
        }
        let matcher = compile_matcher(&spec)?;
        let action = build_action(&spec, file_body)?;
        let needs_content_type = matches!(&action, RouteAction::Fulfill { headers, .. }
            if !headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("content-type")));
        self.next += 1;
        let id = format!("rt{}", self.next);
        self.rules.push(RouteRule {
            id: id.clone(),
            method: spec.method.as_deref().map(str::to_ascii_uppercase),
            remaining: spec.times,
            matcher,
            spec,
            hits: 0,
            action,
            needs_content_type,
            body_file,
        });
        Ok(id)
    }
    pub fn remove(&mut self, id: &str) -> Result<(), CommandError> {
        let before = self.rules.len();
        self.rules.retain(|rule| rule.id != id);
        if self.rules.len() == before {
            return Err(CommandError::new(
                "ROUTE_NOT_FOUND",
                format!("no route rule {id:?} in this space"),
            ));
        }
        Ok(())
    }
    pub fn clear(&mut self) -> usize {
        let count = self.rules.len();
        self.rules.clear();
        count
    }
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
    /// Rules that can still match.
    pub fn active(&self) -> usize {
        self.rules
            .iter()
            .filter(|rule| rule.remaining != Some(0))
            .count()
    }
    pub fn status(&self, policy: RoutePolicy) -> RouteStatus {
        RouteStatus {
            policy,
            active: self.active(),
            hits: self.hits,
        }
    }
    /// `route list`: rules without bodies (only their size) or header values.
    pub fn list(&self) -> Value {
        let rules: Vec<Value> = self.rules.iter().map(rule_view).collect();
        json!({"rules": rules, "active": self.active(), "hits": self.hits, "max": MAX_ROUTE_RULES})
    }
    /// First matching rule wins; a match consumes one of its `times`.
    pub fn decide(&mut self, request: RouteRequest<'_>) -> Option<RouteDecision> {
        let url = strip_fragment(request.url);
        let rule = self.rules.iter_mut().find(|rule| {
            rule.remaining != Some(0)
                && rule
                    .method
                    .as_deref()
                    .is_none_or(|method| method.eq_ignore_ascii_case(request.method))
                && rule
                    .spec
                    .resource_type
                    .as_deref()
                    .is_none_or(|kind| kind == request.resource_type)
                // A navigation is only fulfilled with an explicit content type.
                && !(request.is_navigation && rule.needs_content_type)
                && rule.matcher.is_match(url)
        })?;
        if let Some(remaining) = rule.remaining.as_mut() {
            *remaining -= 1;
        }
        rule.hits += 1;
        self.hits += 1;
        Some(RouteDecision {
            rule: rule.id.clone(),
            action: rule.action.clone(),
        })
    }
}

/// Whole-URL glob match (fragment excluded).
pub fn route_glob_matches(pattern: &str, url: &str) -> bool {
    glob_regex(pattern).is_ok_and(|regex| regex.is_match(strip_fragment(url)))
}

fn strip_fragment(url: &str) -> &str {
    url.split_once('#').map_or(url, |(head, _)| head)
}

/// `*` (any run, so `**` too) matches any characters; everything else is literal.
fn glob_regex(pattern: &str) -> Result<regex::Regex, regex::Error> {
    let mut source = String::from("^");
    let mut literal = String::new();
    let mut previous_star = false;
    for ch in pattern.chars() {
        if ch == '*' {
            if !previous_star {
                source.push_str(&regex::escape(&literal));
                literal.clear();
                source.push_str(".*");
            }
            previous_star = true;
        } else {
            literal.push(ch);
            previous_star = false;
        }
    }
    source.push_str(&regex::escape(&literal));
    source.push('$');
    regex::Regex::new(&source)
}

fn compile_matcher(spec: &RouteRuleSpec) -> Result<regex::Regex, CommandError> {
    let result = match (&spec.url, &spec.url_regex) {
        (Some(glob), None) => glob_regex(glob),
        (None, Some(pattern)) => regex::RegexBuilder::new(pattern)
            .size_limit(1 << 20)
            .build(),
        _ => {
            return Err(CommandError::invalid_argument(
                "a route rule needs exactly one of url or urlRegex",
            ));
        }
    };
    result
        .map_err(|error| CommandError::invalid_argument(format!("invalid route pattern: {error}")))
}

fn rule_view(rule: &RouteRule) -> Value {
    let mut view = json!({
        "id": rule.id,
        "action": rule.action.name(),
        "hits": rule.hits,
        "remaining": rule.remaining,
        "exhausted": rule.remaining == Some(0),
    });
    for (key, value) in [
        ("url", rule.spec.url.as_deref()),
        ("urlRegex", rule.spec.url_regex.as_deref()),
        ("method", rule.method.as_deref()),
        ("resourceType", rule.spec.resource_type.as_deref()),
    ] {
        if let Some(value) = value {
            view[key] = json!(value);
        }
    }
    if let Some(times) = rule.spec.times {
        view["times"] = json!(times);
    }
    let names = |headers: &[(String, String)]| -> Vec<String> {
        headers.iter().map(|(name, _)| name.clone()).collect()
    };
    match &rule.action {
        RouteAction::Abort { reason } => view["abort"] = json!(reason),
        RouteAction::Fulfill {
            status,
            headers,
            body,
        } => {
            view["fulfill"] = json!({
                "status": status,
                "headers": names(headers),
                "bodyBytes": body.len(),
            });
            if let Some(file) = &rule.body_file {
                view["fulfill"]["bodyFile"] = json!(file);
            }
        }
        RouteAction::Continue { headers } => view["continue"] = json!({"headers": names(headers)}),
    }
    view
}

fn is_http_token(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn validate_headers(headers: &BTreeMap<String, String>) -> Result<(), CommandError> {
    if headers.len() > MAX_ROUTE_HEADERS {
        return Err(CommandError::invalid_argument(format!(
            "at most {MAX_ROUTE_HEADERS} headers per route rule"
        )));
    }
    for (name, value) in headers {
        if !is_http_token(name) {
            return Err(CommandError::invalid_argument(format!(
                "invalid header name {name:?}: must be an HTTP token"
            )));
        }
        if value.len() > MAX_ROUTE_HEADER_VALUE_BYTES
            || value.chars().any(|c| matches!(c, '\r' | '\n' | '\0'))
        {
            return Err(CommandError::invalid_argument(format!(
                "invalid value for header {name:?}: no CR, LF or NUL, at most {MAX_ROUTE_HEADER_VALUE_BYTES} bytes"
            )));
        }
    }
    Ok(())
}

/// Standard base64 (padding optional, ASCII whitespace ignored).
pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    let mut padding = false;
    for byte in input.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if byte == b'=' {
            padding = true;
            continue;
        }
        if padding {
            return None;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    (bits < 6).then_some(out)
}

/// Spec 032: the content type of a `bodyFile`, deduced from its extension.
pub fn content_type_for_path(path: &str) -> Option<&'static str> {
    let extension = path.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "pdf" => "application/pdf",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        _ => return None,
    })
}

/// Spec 032: read a `fulfill.bodyFile` with the F35 rules (relative to `uploads` or an
/// absolute path inside it; no `..`, backslash or symlink leaving it) and at most
/// [`MAX_ROUTE_BODY_BYTES`].
pub fn resolve_route_body_file(uploads: &Path, file: &str) -> Result<Vec<u8>, CommandError> {
    let unlimited = UploadLimits {
        max_file_bytes: u64::MAX,
        max_total_bytes: u64::MAX,
    };
    let path = resolve_upload_files(uploads, &[file.to_string()], unlimited)?
        .pop()
        .ok_or_else(|| CommandError::new("UPLOAD_NOT_FOUND", format!("{file:?} not found")))?;
    let too_large = |bytes: u64| {
        CommandError::new(
            "ROUTE_BODY_TOO_LARGE",
            format!(
                "{file:?} is {bytes} bytes; fulfill bodies are at most {MAX_ROUTE_BODY_BYTES} bytes"
            ),
        )
    };
    let size = std::fs::metadata(&path)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    if size > MAX_ROUTE_BODY_BYTES as u64 {
        return Err(too_large(size));
    }
    let bytes = std::fs::read(&path)
        .map_err(|error| CommandError::new("UPLOAD_NOT_FOUND", format!("{file:?}: {error}")))?;
    if bytes.len() > MAX_ROUTE_BODY_BYTES {
        return Err(too_large(bytes.len() as u64));
    }
    Ok(bytes)
}

fn fulfill_body(fulfill: &RouteFulfill) -> Result<Vec<u8>, CommandError> {
    if let Some(file) = &fulfill.body_file {
        if fulfill.body.is_some() || fulfill.body_base64.is_some() {
            return Err(CommandError::invalid_argument(
                "fulfill takes one of body, bodyBase64 or bodyFile",
            ));
        }
        if file.is_empty() || file.len() > MAX_UPLOAD_PATH_BYTES || file.contains('\0') {
            return Err(CommandError::invalid_argument(format!(
                "fulfill bodyFile must be 1..={MAX_UPLOAD_PATH_BYTES} bytes without NUL"
            )));
        }
        return Ok(Vec::new());
    }
    let body = match (&fulfill.body, &fulfill.body_base64) {
        (Some(_), Some(_)) => {
            return Err(CommandError::invalid_argument(
                "fulfill takes body or bodyBase64, not both",
            ));
        }
        (Some(text), None) => text.as_bytes().to_vec(),
        (None, Some(encoded)) => decode_base64(encoded).ok_or_else(|| {
            CommandError::invalid_argument("fulfill bodyBase64 is not valid base64")
        })?,
        (None, None) => Vec::new(),
    };
    if body.len() > MAX_ROUTE_BODY_BYTES {
        return Err(CommandError::invalid_argument(format!(
            "fulfill body exceeds {MAX_ROUTE_BODY_BYTES} bytes"
        )));
    }
    Ok(body)
}

fn build_action(
    spec: &RouteRuleSpec,
    file_body: Option<Vec<u8>>,
) -> Result<RouteAction, CommandError> {
    if let Some(reason) = &spec.abort {
        return Ok(RouteAction::Abort {
            reason: reason.clone(),
        });
    }
    if let Some(fulfill) = &spec.fulfill {
        let mut headers: Vec<(String, String)> = fulfill
            .headers
            .iter()
            .filter(|(name, _)| {
                !(fulfill.content_type.is_some() && name.eq_ignore_ascii_case("content-type"))
            })
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        if let Some(content_type) = &fulfill.content_type {
            headers.push(("content-type".into(), content_type.clone()));
        } else if let Some(content_type) =
            fulfill.body_file.as_deref().and_then(content_type_for_path)
            && !headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        {
            headers.push(("content-type".into(), content_type.to_string()));
        }
        let body = match file_body {
            Some(bytes) => bytes,
            None => fulfill_body(fulfill)?,
        };
        return Ok(RouteAction::Fulfill {
            status: fulfill.status.unwrap_or(200),
            headers,
            body: Arc::new(body),
        });
    }
    if let Some(next) = &spec.continue_with {
        return Ok(RouteAction::Continue {
            headers: next
                .headers
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
        });
    }
    Err(CommandError::invalid_argument(
        "a route rule needs one of abort, fulfill or continue",
    ))
}

/// Validate one rule.
pub fn validate_route_rule(spec: &RouteRuleSpec) -> Result<(), CommandError> {
    for pattern in [&spec.url, &spec.url_regex].into_iter().flatten() {
        if pattern.is_empty() || pattern.len() > MAX_ROUTE_PATTERN_BYTES {
            return Err(CommandError::invalid_argument(format!(
                "route pattern must be 1..={MAX_ROUTE_PATTERN_BYTES} bytes"
            )));
        }
    }
    compile_matcher(spec)?;
    let actions = usize::from(spec.abort.is_some())
        + usize::from(spec.fulfill.is_some())
        + usize::from(spec.continue_with.is_some());
    if actions != 1 {
        return Err(CommandError::invalid_argument(
            "a route rule needs exactly one of abort, fulfill or continue",
        ));
    }
    if let Some(method) = &spec.method
        && (!is_http_token(method) || method.len() > 16)
    {
        return Err(CommandError::invalid_argument(format!(
            "invalid route method {method:?}"
        )));
    }
    if let Some(kind) = &spec.resource_type
        && !ROUTE_RESOURCE_TYPES.contains(&kind.as_str())
    {
        return Err(CommandError::invalid_argument(format!(
            "resourceType must be one of {}",
            ROUTE_RESOURCE_TYPES.join(", ")
        )));
    }
    if spec.times == Some(0) {
        return Err(CommandError::invalid_argument("times must be >= 1"));
    }
    if let Some(reason) = &spec.abort
        && !ROUTE_ABORT_REASONS.contains(&reason.as_str())
    {
        return Err(CommandError::invalid_argument(format!(
            "abort must be one of {}",
            ROUTE_ABORT_REASONS.join(", ")
        )));
    }
    if let Some(fulfill) = &spec.fulfill {
        if let Some(status) = fulfill.status
            && !(100..=599).contains(&status)
        {
            return Err(CommandError::invalid_argument(
                "fulfill status must be 100..=599",
            ));
        }
        validate_headers(&fulfill.headers)?;
        if let Some(content_type) = &fulfill.content_type {
            validate_headers(&BTreeMap::from([(
                "content-type".to_string(),
                content_type.clone(),
            )]))?;
        }
        fulfill_body(fulfill)?;
        let has_content_type = fulfill.content_type.is_some()
            || fulfill
                .body_file
                .as_deref()
                .and_then(content_type_for_path)
                .is_some()
            || fulfill
                .headers
                .keys()
                .any(|name| name.eq_ignore_ascii_case("content-type"));
        if matches!(
            spec.resource_type.as_deref(),
            Some("main_frame" | "sub_frame")
        ) && !has_content_type
        {
            return Err(CommandError::invalid_argument(
                "fulfilling a document (main_frame/sub_frame) requires contentType",
            ));
        }
    }
    if let Some(next) = &spec.continue_with {
        // Spec 033 (R5): no headers = pass the request through unchanged.
        validate_headers(&next.headers)?;
    }
    Ok(())
}

/// The evidence/status event of one intercepted request (URL redacted, never a body or
/// a header value).
pub fn route_event(decision: &RouteDecision, url: &str, method: &str, now_ms: u64) -> RouteEvent {
    let (status, reason) = match &decision.action {
        RouteAction::Fulfill { status, .. } => (Some(*status), None),
        RouteAction::Abort { reason } => (None, Some(reason.clone())),
        RouteAction::Continue { .. } => (None, None),
    };
    RouteEvent {
        timestamp_ms: now_ms,
        rule: decision.rule.clone(),
        action: decision.action.name().to_string(),
        url: redact_url(strip_fragment(url)),
        method: method.to_string(),
        status,
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(value: Value) -> RouteRuleSpec {
        serde_json::from_value(value).expect("rule spec")
    }
    fn req<'a>(url: &'a str, method: &'a str, kind: &'a str) -> RouteRequest<'a> {
        RouteRequest {
            url,
            method,
            resource_type: kind,
            is_navigation: kind == "main_frame",
        }
    }
    fn query(value: Value) -> Result<RouteQuery, serde_json::Error> {
        serde_json::from_value(value)
    }

    #[test]
    fn s026_r1_routes_policy_default_deny() {
        assert_eq!(RoutePolicy::default(), RoutePolicy::Deny);
        assert_eq!(PagePolicies::default().routes, RoutePolicy::Deny);
        assert_eq!(RoutePolicy::parse("allow").unwrap(), RoutePolicy::Allow);
        assert!(RoutePolicy::parse("yes").is_err());
        let status = RouteTable::default().status(RoutePolicy::default());
        assert_eq!(
            serde_json::to_value(status).unwrap(),
            json!({"policy":"deny","active":0,"hits":0})
        );
        // Reads never need a lease; changes do.
        let list = query(json!({"space":"s","action":"list"})).unwrap();
        assert!(list.validate().is_ok() && !list.requires_lease());
        let clear = query(json!({"space":"s","action":"clear"})).unwrap();
        assert!(clear.validate().is_ok() && clear.requires_lease());
    }

    #[test]
    fn s026_r2_rule_validation() {
        let bad = |value: Value| validate_route_rule(&spec(value)).unwrap_err().code;
        // Pattern: one of url/urlRegex, non-empty, valid regex.
        assert_eq!(bad(json!({"abort":"failed"})), "INVALID_ARGUMENT");
        assert_eq!(bad(json!({"url":"","abort":"failed"})), "INVALID_ARGUMENT");
        assert_eq!(
            bad(json!({"url":"*","urlRegex":".*","abort":"failed"})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"urlRegex":"(","abort":"failed"})),
            "INVALID_ARGUMENT"
        );
        let long = "a".repeat(MAX_ROUTE_PATTERN_BYTES + 1);
        assert_eq!(
            bad(json!({"url":long,"abort":"failed"})),
            "INVALID_ARGUMENT"
        );
        // Exactly one action.
        assert_eq!(bad(json!({"url":"*"})), "INVALID_ARGUMENT");
        assert_eq!(
            bad(json!({"url":"*","abort":"failed","fulfill":{}})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(bad(json!({"url":"*","abort":"boom"})), "INVALID_ARGUMENT");
        // Status 100..=599.
        assert_eq!(
            bad(json!({"url":"*","fulfill":{"status":99}})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"url":"*","fulfill":{"status":600}})),
            "INVALID_ARGUMENT"
        );
        assert!(validate_route_rule(&spec(json!({"url":"*","fulfill":{"status":100}}))).is_ok());
        assert!(validate_route_rule(&spec(json!({"url":"*","fulfill":{"status":599}}))).is_ok());
        // Headers: HTTP token names, no CR/LF/NUL in values.
        assert_eq!(
            bad(json!({"url":"*","fulfill":{"headers":{"x-a":"1\r\nSet-Cookie: a=b"}}})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"url":"*","continue":{"headers":{"bad name":"1"}}})),
            "INVALID_ARGUMENT"
        );
        // Spec 033 (R5): an empty continue is a plain pass-through, the allow rule of a
        // "only my origin" list placed before a catch-all abort.
        assert!(validate_route_rule(&spec(json!({"url":"*","continue":{"headers":{}}}))).is_ok());
        assert!(validate_route_rule(&spec(json!({"url":"*","continue":{}}))).is_ok());
        // Body: text xor base64, <= 1 MiB decoded, valid base64.
        let big = "x".repeat(MAX_ROUTE_BODY_BYTES + 1);
        assert_eq!(
            bad(json!({"url":"*","fulfill":{"body":big}})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"url":"*","fulfill":{"body":"a","bodyBase64":"YQ=="}})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"url":"*","fulfill":{"bodyBase64":"!!"}})),
            "INVALID_ARGUMENT"
        );
        // Method and resource type.
        assert_eq!(
            bad(json!({"url":"*","method":"GE T","abort":"failed"})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"url":"*","resourceType":"websocket","abort":"failed"})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"url":"*","times":0,"abort":"failed"})),
            "INVALID_ARGUMENT"
        );
        // A document fulfill needs an explicit content type.
        assert_eq!(
            bad(json!({"url":"*","resourceType":"main_frame","fulfill":{"body":"<p>x"}})),
            "INVALID_ARGUMENT"
        );
        assert!(validate_route_rule(&spec(json!({"url":"*","resourceType":"main_frame","fulfill":{"body":"<p>x","contentType":"text/html"}}))).is_ok());
        // Unknown fields are rejected by the wire type.
        assert!(serde_json::from_value::<RouteRuleSpec>(json!({"url":"*","bogus":1})).is_err());
        // Query shape: add needs a rule, remove an id, list/clear nothing.
        assert!(
            query(json!({"space":"s","action":"add"}))
                .unwrap()
                .validate()
                .is_err()
        );
        assert!(
            query(json!({"space":"s","action":"remove"}))
                .unwrap()
                .validate()
                .is_err()
        );
        assert!(
            query(json!({"space":"s","action":"list","id":"rt1"}))
                .unwrap()
                .validate()
                .is_err()
        );
        assert!(
            query(json!({"space":"s","action":"zap"}))
                .unwrap()
                .validate()
                .is_err()
        );
        // Rule 33 is refused.
        let mut table = RouteTable::default();
        for _ in 0..MAX_ROUTE_RULES {
            table
                .add(spec(json!({"url":"*","abort":"failed"})))
                .unwrap();
        }
        let error = table
            .add(spec(json!({"url":"*","abort":"failed"})))
            .unwrap_err();
        assert_eq!(error.code, "ROUTE_LIMIT");
    }

    #[test]
    fn s026_r4_first_matching_rule_wins_and_times_decrements() {
        let mut table = RouteTable::default();
        let once = table
            .add(spec(
                json!({"url":"*/api/cart","times":1,"fulfill":{"status":500,"body":"{}"}}),
            ))
            .unwrap();
        let always = table
            .add(spec(
                json!({"url":"*/api/*","method":"get","abort":"failed"}),
            ))
            .unwrap();
        assert_ne!(once, always);
        let first = table
            .decide(req("http://h.test/api/cart", "GET", "xhr"))
            .unwrap();
        assert_eq!(first.rule, once);
        assert!(matches!(
            first.action,
            RouteAction::Fulfill { status: 500, .. }
        ));
        // The `times:1` rule is exhausted: the next request falls to the second rule.
        let second = table
            .decide(req("http://h.test/api/cart", "GET", "xhr"))
            .unwrap();
        assert_eq!(second.rule, always);
        assert_eq!(
            second.action,
            RouteAction::Abort {
                reason: "failed".into()
            }
        );
        // Method filter is case-insensitive; POST does not match the second rule.
        assert!(
            table
                .decide(req("http://h.test/api/cart", "POST", "xhr"))
                .is_none()
        );
        assert_eq!(table.active(), 1);
        assert_eq!(table.status(RoutePolicy::Allow).hits, 2);
        let list = table.list();
        assert_eq!(list["rules"][0]["remaining"], 0);
        assert_eq!(list["rules"][0]["hits"], 1);
        assert_eq!(list["rules"][0]["exhausted"], true);
        assert_eq!(list["rules"][1]["hits"], 1);
        // Bodies are never listed, only their size.
        assert!(!list.to_string().contains("\"body\""));
        assert_eq!(list["rules"][0]["fulfill"]["bodyBytes"], 2);
        // Resource type filter and continue headers.
        let mut typed = RouteTable::default();
        let id = typed
            .add(spec(
                json!({"url":"**","resourceType":"image","continue":{"headers":{"X-Test":"1"}}}),
            ))
            .unwrap();
        assert!(
            typed
                .decide(req("http://h.test/a.png", "GET", "script"))
                .is_none()
        );
        let hit = typed
            .decide(req("http://h.test/a.png", "GET", "image"))
            .unwrap();
        assert_eq!(hit.rule, id);
        assert_eq!(
            hit.action,
            RouteAction::Continue {
                headers: vec![("X-Test".into(), "1".into())]
            }
        );
        // remove / clear.
        assert!(typed.remove("rt999").is_err());
        assert_eq!(typed.remove("rt999").unwrap_err().code, "ROUTE_NOT_FOUND");
        typed.remove(&id).unwrap();
        assert!(typed.is_empty());
        assert_eq!(table.clear(), 2);
        assert!(
            table
                .decide(req("http://h.test/api/cart", "GET", "xhr"))
                .is_none()
        );
        // Base64 body is decoded; contentType becomes a header.
        let mut bin = RouteTable::default();
        bin.add(spec(
            json!({"url":"*","fulfill":{"bodyBase64":"aGk=","contentType":"text/plain"}}),
        ))
        .unwrap();
        match bin
            .decide(req("http://h.test/x", "GET", "xhr"))
            .unwrap()
            .action
        {
            RouteAction::Fulfill {
                status,
                headers,
                body,
            } => {
                assert_eq!(status, 200);
                assert_eq!(body.as_slice(), b"hi");
                assert!(headers.contains(&("content-type".into(), "text/plain".into())));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn s026_glob_matching_matrix() {
        // `*` and `**` match any run of characters, `/` included; the rest is literal.
        assert!(route_glob_matches("*", "https://a.test/x"));
        assert!(route_glob_matches("**", "https://a.test/x/y?z=1"));
        assert!(route_glob_matches(
            "https://api.example.test/orders*",
            "https://api.example.test/orders?id=7"
        ));
        assert!(route_glob_matches(
            "https://api.example.test/orders*",
            "https://api.example.test/orders/7"
        ));
        assert!(!route_glob_matches(
            "https://api.example.test/orders*",
            "https://api.example.test/order"
        ));
        assert!(route_glob_matches(
            "*/api/cart",
            "http://127.0.0.1:8080/api/cart"
        ));
        assert!(!route_glob_matches(
            "*/api/cart",
            "http://127.0.0.1:8080/api/cart?x=1"
        ));
        assert!(route_glob_matches("**/*.png", "https://cdn.test/img/a.png"));
        assert!(!route_glob_matches(
            "**/*.png",
            "https://cdn.test/img/a.png.html"
        ));
        // Whole-URL: no implicit prefix/suffix.
        assert!(!route_glob_matches(
            "api.example.test",
            "https://api.example.test/"
        ));
        // `.`, `?` and `+` are literal.
        assert!(route_glob_matches(
            "https://a.test/q?x=1",
            "https://a.test/q?x=1"
        ));
        assert!(!route_glob_matches(
            "https://a.test/q?x=1",
            "https://a.test/qax=1"
        ));
        assert!(!route_glob_matches(
            "https://a.test/a.b",
            "https://a.test/aXb"
        ));
        // The fragment never takes part.
        assert!(route_glob_matches(
            "https://a.test/page",
            "https://a.test/page#top"
        ));
        assert!(!route_glob_matches("*#top", "https://a.test/page#top"));
        // Regex rules search the URL without the fragment.
        let mut table = RouteTable::default();
        table
            .add(spec(json!({"urlRegex":"/api/v[0-9]+/","abort":"failed"})))
            .unwrap();
        assert!(
            table
                .decide(req("https://a.test/api/v2/x#frag", "GET", "xhr"))
                .is_some()
        );
        assert!(
            table
                .decide(req("https://a.test/x#/api/v2/", "GET", "xhr"))
                .is_none()
        );
    }

    #[test]
    fn s026_evidence_route_event_never_contains_body() {
        let mut table = RouteTable::default();
        table
            .add(spec(json!({"url":"*","fulfill":{"status":503,"body":"TOP-SECRET-BODY","headers":{"x-k":"HEADER-VALUE"}}})))
            .unwrap();
        let decision = table
            .decide(req("https://a.test/api?token=abc123&q=ok", "GET", "xhr"))
            .unwrap();
        let event = route_event(&decision, "https://a.test/api?token=abc123&q=ok", "GET", 42);
        let text = serde_json::to_string(&event).unwrap();
        assert!(!text.contains("TOP-SECRET-BODY"), "{text}");
        assert!(!text.contains("HEADER-VALUE"), "{text}");
        assert!(!text.contains("abc123"), "{text}");
        assert_eq!(event.action, "fulfill");
        assert_eq!(event.status, Some(503));
        assert_eq!(event.rule, decision.rule);
        assert!(event.url.contains("q=ok"));
        let mut abort = RouteTable::default();
        abort
            .add(spec(json!({"url":"*","abort":"timedout"})))
            .unwrap();
        let decision = abort.decide(req("https://a.test/", "GET", "xhr")).unwrap();
        let event = route_event(&decision, "https://a.test/", "GET", 1);
        assert_eq!(event.reason.as_deref(), Some("timedout"));
        assert_eq!(event.status, None);
        // Route args in the evidence timeline drop the body too.
        let args = redact_evidence_args(
            "route",
            &json!({"space":"s","action":"add","rule":{"url":"*","fulfill":{"body":"TOP-SECRET-BODY","bodyBase64":"QUJD"}}}),
        );
        let text = args.to_string();
        assert!(
            !text.contains("TOP-SECRET-BODY") && !text.contains("QUJD"),
            "{text}"
        );
    }
}

#[cfg(test)]
mod s032_tests {
    use super::*;

    fn spec(value: Value) -> RouteRuleSpec {
        serde_json::from_value(value).expect("rule spec")
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nautaz-s032-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn s032_r3_fulfill_body_file_path_rules_and_exclusivity() {
        // Shape: bodyFile is exclusive with body/bodyBase64 and must be a usable path.
        assert!(
            validate_route_rule(&spec(json!({"url":"*","fulfill":{"bodyFile":"a.png"}}))).is_ok()
        );
        for bad in [
            json!({"url":"*","fulfill":{"bodyFile":"a.png","body":"x"}}),
            json!({"url":"*","fulfill":{"bodyFile":"a.png","bodyBase64":"YQ=="}}),
            json!({"url":"*","fulfill":{"bodyFile":""}}),
            json!({"url":"*","fulfill":{"bodyFile":"a\u{0}b"}}),
        ] {
            assert!(validate_route_rule(&spec(bad.clone())).is_err(), "{bad}");
        }
        // A document needs a content type: explicit or deduced from the file name.
        assert!(
            validate_route_rule(&spec(json!({"url":"*","resourceType":"main_frame",
                "fulfill":{"bodyFile":"page.html"}})))
            .is_ok()
        );
        assert!(
            validate_route_rule(&spec(json!({"url":"*","resourceType":"main_frame",
                "fulfill":{"bodyFile":"page.bin"}})))
            .is_err()
        );
        assert_eq!(content_type_for_path("x/logo.PNG"), Some("image/png"));
        assert_eq!(content_type_for_path("data.json"), Some("application/json"));
        assert_eq!(content_type_for_path("blob"), None);

        // Path rules: the F35 resolver under <uploads>.
        let root = scratch("uploads");
        std::fs::write(root.join("logo.png"), [0x89, b'P', b'N', b'G', 0, 1, 2]).unwrap();
        std::fs::write(root.join("big.bin"), vec![7u8; MAX_ROUTE_BODY_BYTES + 1]).unwrap();
        assert_eq!(
            resolve_route_body_file(&root, "logo.png").unwrap(),
            vec![0x89, b'P', b'N', b'G', 0, 1, 2]
        );
        let code = |file: &str| resolve_route_body_file(&root, file).unwrap_err().code;
        assert_eq!(code("../etc/passwd"), "PATH_NOT_ALLOWED");
        let outside = scratch("outside");
        std::fs::write(outside.join("secret.txt"), b"s").unwrap();
        assert_eq!(
            code(outside.join("secret.txt").to_str().unwrap()),
            "PATH_NOT_ALLOWED"
        );
        assert_eq!(code("missing.png"), "UPLOAD_NOT_FOUND");
        assert_eq!(code("big.bin"), "ROUTE_BODY_TOO_LARGE");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.join("secret.txt"), root.join("link.txt")).unwrap();
            assert_eq!(code("link.txt"), "PATH_NOT_ALLOWED");
        }

        // The table needs the resolved bytes; the content type is deduced.
        let mut table = RouteTable::default();
        let rule = spec(json!({"url":"*/logo.png","fulfill":{"bodyFile":"logo.png"}}));
        assert!(
            table.add(rule.clone()).is_err(),
            "bodyFile must be resolved first"
        );
        let id = table
            .add_with_body_file(rule, Some(b"PNGDATA".to_vec()))
            .unwrap();
        let decision = table
            .decide(RouteRequest {
                url: "https://a.test/logo.png",
                method: "GET",
                resource_type: "image",
                is_navigation: false,
            })
            .unwrap();
        assert_eq!(decision.rule, id);
        match decision.action {
            RouteAction::Fulfill { body, headers, .. } => {
                assert_eq!(body.as_slice(), b"PNGDATA");
                assert!(headers.contains(&("content-type".into(), "image/png".into())));
            }
            other => panic!("{other:?}"),
        }
        // Inline bodies never take resolved file bytes.
        assert!(
            RouteTable::default()
                .add_with_body_file(
                    spec(json!({"url":"*","fulfill":{"body":"x"}})),
                    Some(vec![1])
                )
                .is_err()
        );
        // list and evidence keep the path, never the bytes.
        let list = table.list().to_string();
        assert!(list.contains("\"bodyFile\":\"logo.png\""), "{list}");
        assert!(!list.contains("PNGDATA"), "{list}");
        let args = redact_evidence_args(
            "route",
            &json!({"space":"s","action":"add","rule":{"url":"*","fulfill":{"bodyFile":"logo.png"}}}),
        );
        assert_eq!(args["rule"]["fulfill"]["bodyFile"], "logo.png");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }
}
