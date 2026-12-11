use super::*;

use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, collections::BTreeSet, sync::OnceLock, time::Instant};

static MONOTONIC_START: OnceLock<Instant> = OnceLock::new();

/// Milliseconds since the first call in this process. Resource/console timestamps use
/// this monotonic base instead of wall-clock time.
pub fn monotonic_ms() -> u64 {
    MONOTONIC_START
        .get_or_init(Instant::now)
        .elapsed()
        .as_millis() as u64
}

/// B05 per-space network activity for `wait networkQuiet`, fed by the CEF resource
/// callbacks. A request is pending from its start until response headers or completion:
/// body transfer after the headers is not observed, because this CEF build does not always
/// deliver `on_resource_load_complete` for XHR/fetch. Any start/response/finish (also for
/// unknown ids) counts as activity and restarts the quiet window.
#[derive(Debug, Clone, Default)]
pub struct NetworkActivity {
    pending: BTreeMap<u64, u64>,
    last_activity_ms: u64,
    evicted: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkQuietState {
    pub quiet: bool,
    pub inflight: usize,
    pub idle_for_ms: u64,
}

impl NetworkActivity {
    /// New main-frame navigation: forget the previous document's pending requests.
    pub fn reset(&mut self, now_ms: u64) {
        self.pending.clear();
        self.touch(now_ms);
    }
    pub fn start(&mut self, id: u64, now_ms: u64) {
        if !self.pending.contains_key(&id) && self.pending.len() >= MAX_TRACKED_INFLIGHT {
            let oldest = self
                .pending
                .iter()
                .min_by_key(|(id, started)| (**started, **id))
                .map(|(id, _)| *id);
            if let Some(oldest) = oldest {
                self.pending.remove(&oldest);
                self.evicted += 1;
            }
        }
        self.pending.insert(id, now_ms);
        self.touch(now_ms);
    }
    pub fn responded(&mut self, id: u64, now_ms: u64) {
        self.pending.remove(&id);
        self.touch(now_ms);
    }
    pub fn finish(&mut self, id: u64, now_ms: u64) {
        self.pending.remove(&id);
        self.touch(now_ms);
    }
    pub fn inflight(&self) -> usize {
        self.pending.len()
    }
    pub fn evicted(&self) -> u64 {
        self.evicted
    }
    pub fn quiet(&self, now_ms: u64, idle_ms: u64, max_inflight: usize) -> NetworkQuietState {
        let idle_for_ms = now_ms.saturating_sub(self.last_activity_ms);
        let inflight = self.pending.len();
        NetworkQuietState {
            quiet: inflight <= max_inflight && idle_for_ms >= idle_ms,
            inflight,
            idle_for_ms,
        }
    }
    fn touch(&mut self, now_ms: u64) {
        self.last_activity_ms = self.last_activity_ms.max(now_ms);
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResourceRecord {
    pub id: u64,
    pub url: String,
    pub method: String,
    pub resource_type: String,
    pub mime: Option<String>,
    pub status: Option<i32>,
    pub error: Option<String>,
    pub initiator: Option<String>,
    pub started_at_ms: u64,
    pub duration_ms: Option<u64>,
    pub received_bytes: Option<i64>,
    pub cache_control: Option<String>,
    pub expires: Option<String>,
    pub age: Option<String>,
    pub redirects: Vec<String>,
    pub main_frame: Option<bool>,
    /// `X-Robots-Tag` response header (read by `meta`), when present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x_robots_tag: Option<String>,
    pub is_navigation: bool,
    pub completed: bool,
    /// Spec 026: the `route` rule that intercepted this request, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<RouteMark>,
}

#[derive(Debug, Clone, Default)]
pub struct ResourceQuery {
    pub since: Option<u64>,
    pub cursor: u32,
    pub limit: u32,
    pub resource_type: Option<String>,
    pub status: Option<i32>,
    pub url_contains: Option<String>,
    pub summary_only: bool,
}

/// Optional HTTP metadata reported for a resource response.
#[derive(Debug, Default)]
pub struct ResourceResponse {
    pub status: Option<i32>,
    pub mime: Option<String>,
    pub cache_control: Option<String>,
    pub expires: Option<String>,
    pub age: Option<String>,
    pub error: Option<String>,
    pub x_robots_tag: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ResourceBuffer {
    records: Vec<ResourceRecord>,
    dropped: u64,
}
impl ResourceBuffer {
    pub fn records(&self) -> &[ResourceRecord] {
        &self.records
    }
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
    pub fn start(&mut self, mut record: ResourceRecord) {
        record.url = truncate_text(&redact_url(&record.url), MAX_RESOURCE_URL_BYTES);
        record.initiator = record
            .initiator
            .as_deref()
            .map(|url| truncate_text(&redact_url(url), MAX_RESOURCE_URL_BYTES));
        record.redirects = record
            .redirects
            .iter()
            .map(|url| truncate_text(&redact_url(url), MAX_RESOURCE_URL_BYTES))
            .take(MAX_RESOURCE_REDIRECTS)
            .collect();
        if let Some(existing) = self.records.iter_mut().find(|item| item.id == record.id) {
            *existing = record;
            return;
        }
        if self.records.len() >= MAX_RESOURCES {
            self.records.remove(0);
            self.dropped += 1;
        }
        self.records.push(record);
    }
    pub fn redirect(&mut self, id: u64, url: &str) {
        if let Some(record) = self.records.iter_mut().find(|item| item.id == id)
            && record.redirects.len() < MAX_RESOURCE_REDIRECTS
        {
            record
                .redirects
                .push(truncate_text(&redact_url(url), MAX_RESOURCE_URL_BYTES));
        }
    }
    pub fn response(&mut self, id: u64, meta: ResourceResponse) {
        if let Some(record) = self.records.iter_mut().find(|item| item.id == id) {
            if meta.status.is_some() {
                record.status = meta.status;
            }
            if meta.mime.is_some() {
                record.mime = meta.mime;
            }
            if let Some(value) = meta.cache_control {
                record.cache_control = Some(truncate_text(&value, MAX_RESOURCE_HEADER_BYTES));
            }
            if let Some(value) = meta.expires {
                record.expires = Some(truncate_text(&value, MAX_RESOURCE_HEADER_BYTES));
            }
            if let Some(value) = meta.age {
                record.age = Some(truncate_text(&value, MAX_RESOURCE_HEADER_BYTES));
            }
            if meta.error.is_some() {
                record.error = meta.error;
            }
            if let Some(value) = meta.x_robots_tag {
                record.x_robots_tag = Some(truncate_text(&value, MAX_RESOURCE_HEADER_BYTES));
            }
        }
    }
    pub fn complete_at(
        &mut self,
        id: u64,
        now_ms: u64,
        received_bytes: Option<i64>,
        error: Option<String>,
    ) {
        let duration = self
            .records
            .iter()
            .find(|record| record.id == id)
            .map(|record| now_ms.saturating_sub(record.started_at_ms))
            .unwrap_or(0);
        self.complete(id, duration, received_bytes, error);
    }
    pub fn complete(
        &mut self,
        id: u64,
        duration_ms: u64,
        received_bytes: Option<i64>,
        error: Option<String>,
    ) {
        if let Some(record) = self.records.iter_mut().find(|item| item.id == id) {
            record.duration_ms = Some(duration_ms);
            record.received_bytes = received_bytes;
            if error.is_some() {
                record.error = error;
            }
            record.completed = true;
        }
    }
    pub fn query(&self, query: &ResourceQuery) -> Value {
        let needle = query
            .url_contains
            .as_ref()
            .map(|value| value.to_lowercase());
        let filtered: Vec<&ResourceRecord> = self
            .records
            .iter()
            .filter(|record| {
                query
                    .since
                    .is_none_or(|since| record.started_at_ms >= since)
                    && query
                        .resource_type
                        .as_deref()
                        .is_none_or(|kind| record.resource_type.eq_ignore_ascii_case(kind))
                    && query
                        .status
                        .is_none_or(|status| record.status == Some(status))
                    && needle
                        .as_deref()
                        .is_none_or(|needle| record.url.to_lowercase().contains(needle))
            })
            .collect();
        let total = filtered.len();
        let limit = query.limit.clamp(1, MAX_RESOURCE_LIMIT) as usize;
        let start = (query.cursor as usize).min(total);
        let page: Vec<ResourceRecord> = filtered
            .iter()
            .skip(start)
            .take(limit)
            .map(|record| (*record).clone())
            .collect();
        let next_cursor = (start + page.len() < total).then_some((start + page.len()) as u32);
        let unique_urls: BTreeSet<&str> =
            filtered.iter().map(|record| record.url.as_str()).collect();
        let mut by_type: BTreeMap<String, u64> = BTreeMap::new();
        let mut by_mime: BTreeMap<String, u64> = BTreeMap::new();
        let mut by_status: BTreeMap<String, u64> = BTreeMap::new();
        let mut errors = 0u64;
        let mut received_bytes = 0i64;
        let mut duration_ms = 0u64;
        let mut cache_headers = 0u64;
        for record in &filtered {
            *by_type.entry(record.resource_type.clone()).or_default() += 1;
            let mime = record.mime.as_deref().map(mime_family).unwrap_or("unknown");
            *by_mime.entry(mime.to_string()).or_default() += 1;
            let class = match record.status {
                Some(200..=299) => "2xx",
                Some(300..=399) => "3xx",
                Some(400..=499) => "4xx",
                Some(500..=599) => "5xx",
                Some(_) => "other",
                None => "unknown",
            };
            *by_status.entry(class.into()).or_default() += 1;
            if record.error.is_some() {
                errors += 1;
            }
            received_bytes += record.received_bytes.unwrap_or(0);
            duration_ms += record.duration_ms.unwrap_or(0);
            if record.cache_control.is_some() || record.expires.is_some() || record.age.is_some() {
                cache_headers += 1;
            }
        }
        let summary = json!({
            "total": total,
            "uniqueUrls": unique_urls.len(),
            "dropped": self.dropped,
            "byType": by_type,
            "byMime": by_mime,
            "byStatus": by_status,
            "errors": errors,
            "receivedBytes": received_bytes,
            "durationMs": duration_ms,
            "cacheHeaders": cache_headers
        });
        let mut response = json!({
            "count": page.len(),
            "total": total,
            "uniqueUrls": unique_urls.len(),
            "dropped": self.dropped,
            "nextCursor": next_cursor,
            "truncated": next_cursor.is_some()
        });
        if query.summary_only {
            response["summary"] = summary;
        } else {
            response["records"] = json!(page);
            response["summary"] = summary;
        }
        response
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleMessage {
    pub level: String,
    pub source: Option<String>,
    pub line: Option<i32>,
    pub message: String,
    pub timestamp_ms: u64,
    pub truncated: bool,
    /// Spec 051 (E01): the stack trace of an uncaught exception or unhandled rejection
    /// (CDP-shaped `exceptionDetails` from the renderer), redacted; frames resolved by source maps (E02).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack: Option<ExceptionReport>,
    /// The raw script URL of each frame of `stack` (never serialized: it is what the
    /// engine fetches the source map for; the frames carry the redacted form).
    #[serde(skip)]
    pub stack_urls: Vec<String>,
    /// Source map resolution was attempted (same origin / inline only).
    #[serde(skip)]
    pub stack_resolved: bool,
}

/// Spec 051 (E01): an exception report waiting for its console message (DevTools and the
/// console handler deliver them in either order).
#[derive(Debug, Clone)]
struct PendingStack {
    report: ExceptionReport,
    urls: Vec<String>,
    at_ms: u64,
}

/// How long an exception report waits for its console message before it is kept as its
/// own `error` entry.
pub const STACK_PAIRING_WINDOW_MS: u64 = 2_000;
/// Recent console records an exception report may attach to.
const STACK_PAIRING_RECENT: usize = 16;
const MAX_PENDING_STACKS: usize = 16;

/// The text of an exception without the console's `Uncaught ` prefixes.
fn uncaught_text(message: &str) -> &str {
    let message = message.trim_start();
    message
        .strip_prefix("Uncaught (in promise) ")
        .or_else(|| message.strip_prefix("Uncaught "))
        .unwrap_or(message)
}

fn stack_matches(message: &ConsoleMessage, report: &ExceptionReport) -> bool {
    message.stack.is_none()
        && matches!(message.level.as_str(), "error" | "fatal")
        && message.message.trim_start().starts_with("Uncaught")
        && (report.message.is_empty()
            || uncaught_text(&message.message).starts_with(report.message.trim_end_matches('…')))
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ConsoleBuffer {
    records: Vec<ConsoleMessage>,
    dropped: u64,
    #[serde(skip)]
    pending: Vec<PendingStack>,
}
impl ConsoleBuffer {
    /// Spec 051 (E01): attach an exception report to its console message (the newest
    /// matching `Uncaught …` error without a stack), or keep it until that message
    /// arrives (see [`ConsoleBuffer::flush_stacks`]).
    pub fn attach_stack(&mut self, report: ExceptionReport, urls: Vec<String>, now_ms: u64) {
        let start = self.records.len().saturating_sub(STACK_PAIRING_RECENT);
        if let Some(record) = self.records[start..]
            .iter_mut()
            .rev()
            .find(|record| stack_matches(record, &report))
        {
            record.stack = Some(report);
            record.stack_urls = urls;
            return;
        }
        if self.pending.len() >= MAX_PENDING_STACKS {
            self.pending.remove(0);
        }
        self.pending.push(PendingStack {
            report,
            urls,
            at_ms: now_ms,
        });
    }
    /// Reports that waited longer than [`STACK_PAIRING_WINDOW_MS`] become their own
    /// `error` entries (`Uncaught <message>`), so a stack is never lost.
    pub fn flush_stacks(&mut self, now_ms: u64) {
        let (old, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|p| now_ms.saturating_sub(p.at_ms) >= STACK_PAIRING_WINDOW_MS);
        self.pending = keep;
        for pending in old {
            // A rejection is seen before the page's own `unhandledrejection` listeners run;
            // without its console message the page handled it (`preventDefault`): drop it.
            if pending.report.kind == ExceptionKind::UnhandledRejection {
                continue;
            }
            let text = format!("Uncaught {}", pending.report.message);
            let source = pending.report.frames.first().map(|f| f.url.clone());
            let line = pending.report.frames.first().map(|f| f.line as i32);
            self.push("error", source.as_deref(), line, &text, pending.at_ms);
            if let Some(record) = self.records.last_mut() {
                record.stack = Some(pending.report);
                record.stack_urls = pending.urls;
            }
        }
    }
    /// Records that carry a stack (for source map resolution), oldest first.
    pub fn stacks_mut(&mut self) -> impl Iterator<Item = &mut ConsoleMessage> {
        self.records.iter_mut().filter(|r| r.stack.is_some())
    }
    pub fn messages(&self) -> &[ConsoleMessage] {
        &self.records
    }
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
    pub fn push(
        &mut self,
        level: &str,
        source: Option<&str>,
        line: Option<i32>,
        message: &str,
        timestamp_ms: u64,
    ) {
        let (message, truncated) = sanitize_console_message(message);
        let message = ConsoleMessage {
            level: level.to_lowercase(),
            source: source.map(|value| truncate_text(&redact_url(value), MAX_RESOURCE_URL_BYTES)),
            line,
            message,
            timestamp_ms,
            truncated,
            ..ConsoleMessage::default()
        };
        if self.records.len() >= MAX_CONSOLE_MESSAGES {
            self.records.remove(0);
            self.dropped += 1;
        }
        self.records.push(message);
        // Spec 051: an exception report that arrived first joins its message now.
        if let Some(record) = self.records.last_mut()
            && let Some(index) = self
                .pending
                .iter()
                .position(|p| stack_matches(record, &p.report))
        {
            let pending = self.pending.remove(index);
            record.stack = Some(pending.report);
            record.stack_urls = pending.urls;
        }
    }
    pub fn query(&self, level: Option<&str>, since: Option<u64>, limit: u32) -> Value {
        let level = level.map(str::to_lowercase);
        let filtered: Vec<&ConsoleMessage> = self
            .records
            .iter()
            .filter(|message| {
                level.as_deref().is_none_or(|level| message.level == level)
                    && since.is_none_or(|since| message.timestamp_ms >= since)
            })
            .collect();
        let total = filtered.len();
        let limit = limit.clamp(1, MAX_CONSOLE_MESSAGES as u32) as usize;
        let page: Vec<ConsoleMessage> = filtered
            .iter()
            .take(limit)
            .map(|message| (*message).clone())
            .collect();
        json!({
            "records": page,
            "count": page.len(),
            "total": total,
            "dropped": self.dropped,
            "truncated": total > page.len()
        })
    }
    pub fn clear(&mut self) -> usize {
        let count = self.records.len();
        self.records.clear();
        self.pending.clear();
        self.dropped = 0;
        count
    }
}

/// Query/fragment parameter names whose values are always redacted. Long needles match as
/// substrings (`apitoken`, `x-auth`); short ones (`pin`, `otp`, `pwd`, `pass`, `sid`, `jwt`)
/// only as the start of a name segment, so `shipping` or `spinner` stay readable.
pub fn sensitive_query_key(key: &str) -> bool {
    let key = key.trim().to_ascii_lowercase();
    if [
        "token",
        "key",
        "password",
        "passwd",
        "secret",
        "auth",
        "email",
        "session",
        "code",
        "cookie",
        "credential",
        "signature",
    ]
    .iter()
    .any(|needle| key.contains(needle))
    {
        return true;
    }
    key.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|segment| !segment.is_empty())
        .any(|segment| {
            [
                "pin", "otp", "pwd", "pass", "sid", "jwt", "cvv", "cvc", "ssn",
            ]
            .iter()
            .any(|needle| segment.starts_with(needle))
        })
}

fn redact_pairs(raw: &str) -> String {
    url::form_urlencoded::parse(raw.as_bytes())
        .fold(
            url::form_urlencoded::Serializer::new(String::new()),
            |mut out, (key, value)| {
                if sensitive_query_key(&key) {
                    out.append_pair(&key, "[redacted]");
                } else {
                    out.append_pair(&key, &value);
                }
                out
            },
        )
        .finish()
}

/// Redact sensitive query (and `key=value` fragment) values. The path, scheme and
/// non-sensitive params are preserved.
pub fn redact_url(input: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(input) else {
        return redact_query_fallback(input);
    };
    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(key, value)| {
            if sensitive_query_key(&key) {
                (key.into_owned(), "[redacted]".into())
            } else {
                (key.into_owned(), value.into_owned())
            }
        })
        .collect();
    if !pairs.is_empty() {
        parsed.set_query(None);
        {
            let mut query = parsed.query_pairs_mut();
            for (key, value) in pairs {
                query.append_pair(&key, &value);
            }
        }
    }
    if let Some(fragment) = parsed.fragment().map(str::to_string)
        && fragment.contains('=')
    {
        let redacted = redact_pairs(&fragment);
        parsed.set_fragment(Some(&redacted));
    }
    if parsed.password().is_some() {
        let _ = parsed.set_password(Some("[redacted]"));
    }
    parsed.to_string()
}

/// `redact_url` for display surfaces (`status`, `space.list`, events): a URL without a
/// query, fragment or userinfo is returned byte-identical (no normalization).
pub fn redact_display_url(input: &str) -> String {
    if input.contains(['?', '#', '@']) {
        redact_url(input)
    } else {
        input.to_string()
    }
}

/// Values shorter than this are not value-tracked (too likely to collide with page text);
/// key-name redaction still applies to them.
pub const MIN_SECRET_BYTES: usize = 4;
/// Longest value tracked; longer input is tracked by its prefix.
pub const MAX_SECRET_BYTES: usize = 4096;
/// Values tracked per space; the oldest is dropped first.
pub const MAX_SECRET_VALUES: usize = 32;

/// B4: values the host knows are secret (typed/filled into sensitive fields, sensitive plan
/// variables). They live only in memory, per space, and are scrubbed from every output by
/// value, in raw, URL-encoded and JSON-escaped forms. `Debug` never prints them.
#[derive(Clone, Default)]
pub struct SecretValues {
    /// Each secret with its encoded variants, longest first.
    values: Vec<Vec<String>>,
}
impl std::fmt::Debug for SecretValues {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SecretValues({} tracked)", self.values.len())
    }
}
impl SecretValues {
    pub fn len(&self) -> usize {
        self.values.len()
    }
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
    pub fn clear(&mut self) {
        self.values.clear();
    }
    pub fn remember(&mut self, value: &str) {
        let mut end = value.len().min(MAX_SECRET_BYTES);
        while !value.is_char_boundary(end) {
            end -= 1;
        }
        let value = &value[..end];
        if value.trim().len() < MIN_SECRET_BYTES || self.values.iter().any(|v| v[0] == value) {
            return;
        }
        let form: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
        let percent = form.replace('+', "%20");
        let json = serde_json::to_string(value).unwrap_or_default();
        let json = json[1..json.len() - 1].to_string();
        let mut variants = vec![value.to_string()];
        for variant in [form, percent, json] {
            if !variants.contains(&variant) {
                variants.push(variant);
            }
        }
        if self.values.len() >= MAX_SECRET_VALUES {
            self.values.remove(0);
        }
        self.values.push(variants);
    }
    pub fn scrub(&self, input: &str) -> String {
        let mut output = input.to_string();
        for variants in &self.values {
            for variant in variants {
                if output.contains(variant.as_str()) {
                    output = output.replace(variant.as_str(), "[redacted]");
                }
            }
        }
        output
    }
    pub fn scrub_value(&self, value: &mut Value) {
        if self.values.is_empty() {
            return;
        }
        match value {
            Value::String(text) => {
                if self
                    .values
                    .iter()
                    .flatten()
                    .any(|v| text.contains(v.as_str()))
                {
                    *text = self.scrub(text);
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|item| self.scrub_value(item)),
            Value::Object(map) => map.values_mut().for_each(|item| self.scrub_value(item)),
            _ => {}
        }
    }
    /// Merge another space's tracked values (for multi-space outputs such as `space.list`).
    pub fn extend_from(&mut self, other: &SecretValues) {
        for variants in &other.values {
            if !self.values.iter().any(|v| v[0] == variants[0]) {
                self.values.push(variants.clone());
            }
        }
    }
}

fn redact_query_fallback(input: &str) -> String {
    let Some((base, query)) = input.split_once('?') else {
        return input.to_string();
    };
    let pairs: Vec<String> = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((key, _)) if sensitive_query_key(key) => format!("{key}=[redacted]"),
            _ => pair.to_string(),
        })
        .collect();
    format!("{base}?{}", pairs.join("&"))
}

fn redact_bearer(input: &str) -> String {
    let mut output = String::new();
    let mut rest = input;
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(index) = lower.find("bearer ") else {
            output.push_str(rest);
            break;
        };
        output.push_str(&rest[..index]);
        output.push_str("Bearer [redacted]");
        let after = &rest[index + 7..];
        rest = after
            .find(char::is_whitespace)
            .map(|end| &after[end..])
            .unwrap_or("");
    }
    output
}

/// Redact obvious credentials in a console message without trying to be a DLP scanner.
pub fn redact_console_message(input: &str) -> String {
    let input = redact_bearer(input);
    let mut output = Vec::new();
    let mut redact_next = false;
    for token in input.split_whitespace() {
        if redact_next {
            output.push("[redacted]".to_string());
            redact_next = false;
            continue;
        }
        if let Some((key, _)) = token.split_once('=')
            && sensitive_query_key(key)
        {
            output.push(format!("{}=[redacted]", key.trim()));
            continue;
        }
        if let Some(key) = token.strip_suffix(':')
            && sensitive_query_key(key)
        {
            output.push(token.to_string());
            redact_next = true;
            continue;
        }
        if token.starts_with("http://") || token.starts_with("https://") {
            output.push(redact_url(token));
        } else {
            output.push(token.to_string());
        }
    }
    output.join(" ")
}

fn truncate_text(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_string();
    }
    let marker = "[truncated]";
    let budget = max_bytes.saturating_sub(marker.len());
    let mut end = budget;
    while !input.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{}", &input[..end], marker)
}

pub fn sanitize_console_message(input: &str) -> (String, bool) {
    let redacted = redact_console_message(input);
    if redacted.len() <= MAX_CONSOLE_MESSAGE_BYTES {
        return (redacted, false);
    }
    let marker = "[truncated]";
    let budget = MAX_CONSOLE_MESSAGE_BYTES.saturating_sub(marker.len());
    let mut end = budget;
    while !redacted.is_char_boundary(end) {
        end -= 1;
    }
    (format!("{}{}", &redacted[..end], marker), true)
}

pub fn mime_family(mime: &str) -> &'static str {
    let mime = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if mime == "text/css" || mime == "text/x-css" {
        "stylesheet"
    } else if mime.contains("javascript") || mime == "application/ecmascript" {
        "script"
    } else if mime.starts_with("image/") {
        "image"
    } else if mime.starts_with("font/") || mime.contains("woff") {
        "font"
    } else if mime.contains("json") {
        "json"
    } else if mime == "text/html" || mime == "application/xhtml+xml" {
        "document"
    } else if mime.starts_with("video/") || mime.starts_with("audio/") || mime == "application/ogg"
    {
        "media"
    } else {
        "other"
    }
}
