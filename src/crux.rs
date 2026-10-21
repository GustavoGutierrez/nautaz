//! CrUX field-data queries. Tests intentionally target pure normalization,
//! validation and cache behavior; the HTTP boundary is exercised by E2E.

use crate::CommandError;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use url::{Host, Url};

pub const DEFAULT_CRUX_ENDPOINT: &str =
    "https://chromeuxreport.googleapis.com/v1/records:queryRecord";
pub const CRUX_API_KEY_ENV: &str = "NAUTAZ_CRUX_API_KEY";
pub const CRUX_ENDPOINT_ENV: &str = "NAUTAZ_CRUX_URL";
pub const CRUX_CACHE_TTL_MS: u64 = 60 * 60 * 1000;
pub const CRUX_CACHE_CAPACITY: usize = 64;
pub const CRUX_TIMEOUT_SECS: u64 = 10;
pub const MAX_CRUX_METRICS: usize = 20;
pub const MAX_CRUX_HISTOGRAM_BUCKETS: usize = 20;
pub const MAX_CRUX_PERCENTILES: usize = 8;
pub const MAX_CRUX_RESPONSE_BYTES: u64 = 256 * 1024;
pub const MAX_CRUX_TARGET_BYTES: usize = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormFactor {
    Phone,
    Desktop,
    Tablet,
}
impl Default for FormFactor {
    fn default() -> Self {
        Self::Phone
    }
}
impl FormFactor {
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value.trim().to_ascii_uppercase().as_str() {
            "" | "PHONE" => Ok(Self::Phone),
            "DESKTOP" => Ok(Self::Desktop),
            "TABLET" => Ok(Self::Tablet),
            _ => Err(CommandError::invalid_argument(
                "formFactor must be PHONE, DESKTOP or TABLET",
            )),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Phone => "PHONE",
            Self::Desktop => "DESKTOP",
            Self::Tablet => "TABLET",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CruxTarget {
    Url(String),
    Origin(String),
}
impl CruxTarget {
    fn kind(&self) -> &'static str {
        match self {
            Self::Url(_) => "url",
            Self::Origin(_) => "origin",
        }
    }
    fn value(&self) -> &str {
        match self {
            Self::Url(value) | Self::Origin(value) => value,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CruxRequest {
    pub target: CruxTarget,
    pub form_factor: FormFactor,
    pub metrics: Vec<String>,
}

impl CruxRequest {
    pub fn new(
        url: Option<String>,
        origin: Option<String>,
        form_factor: &str,
        metrics: Vec<String>,
        allow_internal: bool,
    ) -> Result<Self, CommandError> {
        let target = match (url, origin) {
            (Some(url), None) => {
                CruxTarget::Url(validate_target(&url, TargetKind::Url, allow_internal)?)
            }
            (None, Some(origin)) => CruxTarget::Origin(validate_target(
                &origin,
                TargetKind::Origin,
                allow_internal,
            )?),
            (None, None) => {
                return Err(CommandError::invalid_argument(
                    "crux requires exactly one of url or origin",
                ));
            }
            (Some(_), Some(_)) => {
                return Err(CommandError::invalid_argument(
                    "crux requires exactly one of url or origin",
                ));
            }
        };
        Ok(Self {
            target,
            form_factor: FormFactor::parse(form_factor)?,
            metrics: validate_metrics(metrics)?,
        })
    }

    pub fn body(&self) -> Value {
        let mut body = Map::new();
        body.insert(
            self.target.kind().into(),
            Value::String(self.target.value().into()),
        );
        body.insert(
            "formFactor".into(),
            Value::String(self.form_factor.as_str().into()),
        );
        if !self.metrics.is_empty() {
            body.insert("metrics".into(), json!(self.metrics));
        }
        Value::Object(body)
    }

    pub fn cache_key(&self, endpoint: &str) -> String {
        format!(
            "{endpoint}\n{}\n{}\n{}\n{}",
            self.target.kind(),
            self.target.value(),
            self.form_factor.as_str(),
            self.metrics.join(",")
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetKind {
    Url,
    Origin,
}

fn validate_target(
    raw: &str,
    kind: TargetKind,
    allow_internal: bool,
) -> Result<String, CommandError> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > MAX_CRUX_TARGET_BYTES {
        return Err(CommandError::invalid_argument(
            "CrUX target must be a non-empty HTTP(S) URL or origin",
        ));
    }
    let parsed = Url::parse(raw)
        .map_err(|_| CommandError::invalid_argument("CrUX target is not a valid URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(internal_guard());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(CommandError::invalid_argument(
            "CrUX target must not include credentials",
        ));
    }
    let Some(host) = parsed.host() else {
        return Err(CommandError::invalid_argument(
            "CrUX target must include a host",
        ));
    };
    if kind == TargetKind::Origin
        && (parsed.path() != "/" || parsed.query().is_some() || parsed.fragment().is_some())
    {
        return Err(CommandError::invalid_argument(
            "origin must not include a path, query or fragment",
        ));
    }
    if !allow_internal && host_is_internal(host) {
        return Err(internal_guard());
    }
    if kind == TargetKind::Origin {
        Ok(parsed.origin().ascii_serialization())
    } else {
        Ok(raw.to_string())
    }
}

fn internal_guard() -> CommandError {
    CommandError::new(
        "CRUX_INTERNAL_URL",
        "internal or non-HTTP(S) targets are rejected; set allowInternal:true only if you accept sending the URL to Google",
    )
}

fn host_is_internal(host: Host<&str>) -> bool {
    match host {
        Host::Domain(domain) => {
            let domain = domain.trim_end_matches('.').to_ascii_lowercase();
            domain == "localhost"
                || domain.ends_with(".localhost")
                || domain == "local"
                || domain.ends_with(".local")
        }
        Host::Ipv4(ip) => ipv4_is_internal(ip),
        Host::Ipv6(ip) => ipv6_is_internal(ip),
    }
}

fn ipv4_is_internal(ip: std::net::Ipv4Addr) -> bool {
    let octets = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || octets[0] == 0
        || (octets[0] == 100 && (64..=127).contains(&octets[1]))
}

fn ipv6_is_internal(ip: std::net::Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return ipv4_is_internal(mapped);
    }
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_unique_local()
        || ip.is_unicast_link_local()
}

fn validate_metrics(metrics: Vec<String>) -> Result<Vec<String>, CommandError> {
    if metrics.len() > MAX_CRUX_METRICS {
        return Err(CommandError::invalid_argument(format!(
            "metrics must contain at most {MAX_CRUX_METRICS} names"
        )));
    }
    let mut result = Vec::new();
    for metric in metrics {
        let metric = metric.trim().to_ascii_lowercase();
        if metric.is_empty()
            || metric.len() > 64
            || !metric.chars().all(|character| {
                character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
            })
            || !metric
                .chars()
                .next()
                .is_some_and(|character| character.is_ascii_lowercase())
        {
            return Err(CommandError::invalid_argument(
                "metrics names must be lowercase snake_case identifiers",
            ));
        }
        if !result.contains(&metric) {
            result.push(metric);
        }
    }
    Ok(result)
}

pub fn require_api_key(raw: Option<String>) -> Result<String, CommandError> {
    let key = raw.unwrap_or_default();
    let key = key.trim();
    if key.is_empty() || key.contains(['\r', '\n']) {
        return Err(CommandError::new(
            "CRUX_NO_API_KEY",
            format!("set {CRUX_API_KEY_ENV} to query CrUX; the key is never returned"),
        ));
    }
    Ok(key.to_string())
}

pub fn endpoint_from_env() -> Result<String, CommandError> {
    let endpoint =
        std::env::var(CRUX_ENDPOINT_ENV).unwrap_or_else(|_| DEFAULT_CRUX_ENDPOINT.into());
    let parsed = Url::parse(&endpoint).map_err(|_| {
        CommandError::new(
            "CRUX_UNAVAILABLE",
            format!("{CRUX_ENDPOINT_ENV} is not a valid HTTP(S) URL"),
        )
    })?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err(CommandError::new(
            "CRUX_UNAVAILABLE",
            format!("{CRUX_ENDPOINT_ENV} must be an HTTP(S) URL without credentials"),
        ));
    }
    Ok(endpoint)
}

fn invalid_response(message: &str) -> CommandError {
    CommandError::new("CRUX_INVALID_RESPONSE", message)
}

fn no_data() -> CommandError {
    CommandError::new("CRUX_NO_DATA", "CrUX has no field data for this query")
}

pub fn status_error(status: u16) -> CommandError {
    match status {
        404 => no_data(),
        429 => CommandError::new(
            "CRUX_QUOTA",
            "CrUX quota exhausted; retry later or check API quota",
        ),
        500..=599 => CommandError::new(
            "CRUX_UNAVAILABLE",
            format!("CrUX service unavailable (HTTP {status})"),
        ),
        _ => CommandError::new(
            "CRUX_INVALID_RESPONSE",
            format!("CrUX rejected the query (HTTP {status})"),
        ),
    }
}

fn normalize_fraction_map(value: &Value) -> Result<Value, CommandError> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid_response("CrUX fractions must be an object"))?;
    let mut normalized = Map::new();
    for (key, value) in object.iter().take(MAX_CRUX_PERCENTILES) {
        if !value.is_number() {
            return Err(invalid_response("CrUX fraction must be numeric"));
        }
        normalized.insert(key.clone(), value.clone());
    }
    if normalized.is_empty() {
        return Err(invalid_response("CrUX fractions are empty"));
    }
    Ok(Value::Object(normalized))
}

fn normalize_metric(metric: &Value) -> Result<Value, CommandError> {
    let metric = metric
        .as_object()
        .ok_or_else(|| invalid_response("CrUX metric must be an object"))?;
    let mut normalized = Map::new();
    if let Some(percentiles) = metric.get("percentiles") {
        normalized.insert("percentiles".into(), normalize_fraction_map(percentiles)?);
    }
    if let Some(fractions) = metric.get("fractions") {
        normalized.insert("fractions".into(), normalize_fraction_map(fractions)?);
    }
    if let Some(histogram) = metric.get("histogram") {
        let histogram = histogram
            .as_array()
            .ok_or_else(|| invalid_response("CrUX histogram must be an array"))?;
        let mut buckets = Vec::new();
        for bucket in histogram.iter().take(MAX_CRUX_HISTOGRAM_BUCKETS) {
            let bucket = bucket
                .as_object()
                .ok_or_else(|| invalid_response("CrUX histogram bucket must be an object"))?;
            let start = bucket
                .get("start")
                .filter(|value| value.is_number())
                .ok_or_else(|| invalid_response("CrUX histogram bucket has no numeric start"))?;
            let density = bucket
                .get("density")
                .filter(|value| value.is_number())
                .ok_or_else(|| invalid_response("CrUX histogram bucket has no numeric density"))?;
            let mut output = Map::new();
            output.insert("start".into(), start.clone());
            if let Some(end) = bucket.get("end").filter(|value| value.is_number()) {
                output.insert("end".into(), end.clone());
            }
            output.insert("density".into(), density.clone());
            buckets.push(Value::Object(output));
        }
        normalized.insert("histogram".into(), Value::Array(buckets));
    }
    if let Some(category) = metric.get("category").and_then(Value::as_str) {
        normalized.insert("category".into(), json!(category));
    }
    if normalized.is_empty() {
        return Err(invalid_response(
            "CrUX metric has no percentiles, fractions or histogram",
        ));
    }
    Ok(Value::Object(normalized))
}

pub fn parse_crux_response(body: &str, cached: bool) -> Result<Value, CommandError> {
    let root: Value = serde_json::from_str(body)
        .map_err(|_| invalid_response("CrUX response is not valid JSON"))?;
    let root = root
        .as_object()
        .ok_or_else(|| invalid_response("CrUX response must be an object"))?;
    let record = root
        .get("record")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_response("CrUX response has no record"))?;
    let collection_period = record
        .get("collectionPeriod")
        .or_else(|| root.get("collectionPeriod"))
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_response("CrUX response has no collectionPeriod"))?;
    let metrics = record
        .get("metrics")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_response("CrUX response has no metrics"))?;
    if metrics.is_empty() {
        return Err(no_data());
    }
    let mut normalized_metrics = Map::new();
    let mut truncated = false;
    for (name, metric) in metrics.iter() {
        if normalized_metrics.len() >= MAX_CRUX_METRICS {
            truncated = true;
            break;
        }
        normalized_metrics.insert(name.clone(), normalize_metric(metric)?);
    }
    let mut normalized_record = Map::new();
    normalized_record.insert("metrics".into(), Value::Object(normalized_metrics));
    normalized_record.insert(
        "collectionPeriod".into(),
        Value::Object(collection_period.clone()),
    );
    if let Some(key) = record.get("key").and_then(Value::as_object) {
        normalized_record.insert("key".into(), Value::Object(key.clone()));
    }
    let mut output = Map::new();
    output.insert("fieldData".into(), json!(true));
    output.insert("source".into(), json!("crux"));
    output.insert("cached".into(), json!(cached));
    output.insert(
        "collectionPeriod".into(),
        Value::Object(collection_period.clone()),
    );
    output.insert("record".into(), Value::Object(normalized_record));
    if let Some(details) = root
        .get("urlNormalizationDetails")
        .and_then(Value::as_object)
    {
        output.insert(
            "urlNormalizationDetails".into(),
            Value::Object(details.clone()),
        );
    }
    if truncated {
        output.insert("truncated".into(), json!(true));
    }
    Ok(Value::Object(output))
}

#[derive(Debug)]
struct CacheEntry {
    expires_at_ms: u64,
    value: Value,
}

#[derive(Debug)]
pub struct CruxCache {
    entries: HashMap<String, CacheEntry>,
    order: VecDeque<String>,
    capacity: usize,
}

impl CruxCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }
    pub fn get(&mut self, key: &str, now_ms: u64) -> Option<Value> {
        let expired = self
            .entries
            .get(key)
            .is_some_and(|entry| entry.expires_at_ms <= now_ms);
        if expired {
            self.entries.remove(key);
            self.order.retain(|item| item != key);
            return None;
        }
        self.entries.get(key).map(|entry| entry.value.clone())
    }
    pub fn put(&mut self, key: String, value: Value, now_ms: u64, ttl_ms: u64) {
        self.entries.remove(&key);
        self.order.retain(|item| item != &key);
        self.entries.insert(
            key.clone(),
            CacheEntry {
                expires_at_ms: now_ms.saturating_add(ttl_ms),
                value,
            },
        );
        self.order.push_back(key);
        while self.entries.len() > self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
    }
}

fn cache() -> &'static Mutex<CruxCache> {
    static CACHE: OnceLock<Mutex<CruxCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(CruxCache::new(CRUX_CACHE_CAPACITY)))
}

fn query_with_key(request: &CruxRequest, key: &str, endpoint: &str) -> Result<Value, CommandError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(CRUX_TIMEOUT_SECS)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = agent
        .post(endpoint)
        .header("X-Goog-Api-Key", key)
        .header("Content-Type", "application/json")
        .send_json(request.body())
        .map_err(|error| {
            CommandError::new(
                "CRUX_UNAVAILABLE",
                format!("CrUX request failed before a response: {error}"),
            )
        })?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_CRUX_RESPONSE_BYTES)
        .read_to_string()
        .map_err(|error| {
            CommandError::new(
                "CRUX_UNAVAILABLE",
                format!("CrUX response could not be read: {error}"),
            )
        })?;
    if status != 200 {
        return Err(status_error(status));
    }
    parse_crux_response(&body, false)
}

pub fn query_cached(request: &CruxRequest) -> Result<Value, CommandError> {
    let key = require_api_key(std::env::var(CRUX_API_KEY_ENV).ok())?;
    let endpoint = endpoint_from_env()?;
    let cache_key = request.cache_key(&endpoint);
    let now = crate::unix_time_ms();
    if let Some(mut value) = cache().lock().unwrap().get(&cache_key, now) {
        value["cached"] = json!(true);
        return Ok(value);
    }
    let mut value = query_with_key(request, &key, &endpoint)?;
    value["cached"] = json!(false);
    cache()
        .lock()
        .unwrap()
        .put(cache_key, value.clone(), now, CRUX_CACHE_TTL_MS);
    Ok(value)
}

pub fn execute(
    url: Option<String>,
    origin: Option<String>,
    form_factor: &str,
    metrics: Vec<String>,
    allow_internal: bool,
) -> Result<Value, CommandError> {
    let request = CruxRequest::new(url, origin, form_factor, metrics, allow_internal)?;
    query_cached(&request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn f34_target_validation_and_internal_guard() {
        let request = CruxRequest::new(
            Some("https://example.com/page?q=1".into()),
            None,
            "PHONE",
            vec![],
            false,
        )
        .unwrap();
        assert_eq!(
            request.body(),
            json!({"url":"https://example.com/page?q=1","formFactor":"PHONE"})
        );

        let bare = CruxRequest::new(
            Some("https://example.com".into()),
            None,
            "PHONE",
            vec![],
            false,
        )
        .unwrap();
        assert_eq!(bare.body()["url"], "https://example.com");

        let origin = CruxRequest::new(
            None,
            Some("https://example.com/".into()),
            "DESKTOP",
            vec![],
            false,
        )
        .unwrap();
        assert_eq!(
            origin.body(),
            json!({"origin":"https://example.com","formFactor":"DESKTOP"})
        );

        for (url, origin, code) in [
            (None::<String>, None::<String>, "INVALID_ARGUMENT"),
            (
                Some("https://example.com".into()),
                Some("https://example.com".into()),
                "INVALID_ARGUMENT",
            ),
            (Some("example.com/page".into()), None, "INVALID_ARGUMENT"),
            (
                Some("https://user:pass@example.com/".into()),
                None,
                "INVALID_ARGUMENT",
            ),
            (
                None,
                Some("https://example.com/path".into()),
                "INVALID_ARGUMENT",
            ),
        ] {
            assert_eq!(
                CruxRequest::new(url, origin, "PHONE", vec![], false)
                    .unwrap_err()
                    .code,
                code
            );
        }

        for target in [
            "http://localhost:3000/",
            "http://127.0.0.1/",
            "http://10.0.0.1/",
            "http://172.16.0.1/",
            "http://192.168.1.1/",
            "http://169.254.1.1/",
            "http://0.0.0.0/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://foo.local/",
            "http://foo.localhost/",
            "ftp://example.com/file",
        ] {
            let error =
                CruxRequest::new(Some(target.into()), None, "PHONE", vec![], false).unwrap_err();
            assert_eq!(error.code, "CRUX_INTERNAL_URL", "{target}");
        }

        assert!(
            CruxRequest::new(
                Some("http://127.0.0.1:1234/".into()),
                None,
                "PHONE",
                vec![],
                true
            )
            .is_ok()
        );
        assert_eq!(
            CruxRequest::new(
                Some("ftp://example.com/file".into()),
                None,
                "PHONE",
                vec![],
                true
            )
            .unwrap_err()
            .code,
            "CRUX_INTERNAL_URL"
        );
        assert!(
            CruxRequest::new(Some("http://8.8.8.8/".into()), None, "PHONE", vec![], false).is_ok()
        );
    }

    #[test]
    fn f34_request_body_and_metric_bounds() {
        let request = CruxRequest::new(
            Some("https://example.com/".into()),
            None,
            "desktop",
            vec![
                "largest_contentful_paint".into(),
                "cumulative_layout_shift".into(),
            ],
            false,
        )
        .unwrap();
        assert_eq!(
            request.body(),
            json!({
                "url":"https://example.com/",
                "formFactor":"DESKTOP",
                "metrics":["largest_contentful_paint","cumulative_layout_shift"]
            })
        );

        assert_eq!(
            CruxRequest::new(
                Some("https://example.com/".into()),
                None,
                "watch",
                vec![],
                false
            )
            .unwrap_err()
            .code,
            "INVALID_ARGUMENT"
        );
        let too_many: Vec<String> = (0..21).map(|index| format!("metric_{index}")).collect();
        assert_eq!(
            CruxRequest::new(
                Some("https://example.com/".into()),
                None,
                "PHONE",
                too_many,
                false
            )
            .unwrap_err()
            .code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            CruxRequest::new(
                Some("https://example.com/".into()),
                None,
                "PHONE",
                vec!["Bad Metric".into()],
                false
            )
            .unwrap_err()
            .code,
            "INVALID_ARGUMENT"
        );

        let first = CruxRequest::new(
            Some("https://example.com/".into()),
            None,
            "PHONE",
            vec!["largest_contentful_paint".into()],
            false,
        )
        .unwrap();
        let second = CruxRequest::new(
            Some("https://example.com/".into()),
            None,
            "DESKTOP",
            vec!["largest_contentful_paint".into()],
            false,
        )
        .unwrap();
        assert_ne!(
            first.cache_key("https://endpoint"),
            second.cache_key("https://endpoint")
        );
    }

    #[test]
    fn f34_response_parsing_and_errors() {
        let body = r#"{
          "record": {
            "key": {"origin": "https://example.com"},
            "metrics": {
              "largest_contentful_paint": {
                "percentiles": {"p75": 2500},
                "histogram": [{"start": 0, "end": 1000, "density": 0.5}]
              }
            },
            "collectionPeriod": {
              "firstDate": {"year": 2026, "month": 9, "day": 1},
              "lastDate": {"year": 2026, "month": 9, "day": 28}
            }
          }
        }"#;
        let parsed = parse_crux_response(body, false).unwrap();
        assert_eq!(parsed["fieldData"], true);
        assert_eq!(parsed["source"], "crux");
        assert_eq!(parsed["cached"], false);
        assert_eq!(parsed["collectionPeriod"]["lastDate"]["day"], 28);
        assert_eq!(
            parsed["record"]["metrics"]["largest_contentful_paint"]["percentiles"]["p75"],
            2500
        );
        assert_eq!(
            parsed["record"]["metrics"]["largest_contentful_paint"]["histogram"]
                .as_array()
                .unwrap()
                .len(),
            1
        );

        let cached = parse_crux_response(body, true).unwrap();
        assert_eq!(cached["cached"], true);

        assert_eq!(
            parse_crux_response("{", false).unwrap_err().code,
            "CRUX_INVALID_RESPONSE"
        );
        assert_eq!(
            parse_crux_response(r#"{"nope":true}"#, false)
                .unwrap_err()
                .code,
            "CRUX_INVALID_RESPONSE"
        );
        assert_eq!(
            parse_crux_response(r#"{"record":{"collectionPeriod":{},"metrics":{}}}"#, false)
                .unwrap_err()
                .code,
            "CRUX_NO_DATA"
        );
        assert_eq!(
            parse_crux_response(
                r#"{"record":{"metrics":{"lcp":{"percentiles":{"p75":1}}}}}"#,
                false
            )
            .unwrap_err()
            .code,
            "CRUX_INVALID_RESPONSE"
        );
    }

    #[test]
    fn f34_cache_ttl_and_capacity() {
        let mut cache = CruxCache::new(2);
        cache.put("a".into(), json!({"value":"a"}), 100, 50);
        assert_eq!(cache.get("a", 149), Some(json!({"value":"a"})));
        assert_eq!(cache.get("a", 150), None);

        cache.put("a".into(), json!({"value":"a"}), 200, 50);
        cache.put("b".into(), json!({"value":"b"}), 200, 50);
        cache.put("c".into(), json!({"value":"c"}), 200, 50);
        assert_eq!(cache.get("a", 201), None);
        assert_eq!(cache.get("b", 201), Some(json!({"value":"b"})));
        assert_eq!(cache.get("c", 201), Some(json!({"value":"c"})));

        cache.put("b".into(), json!({"value":"b2"}), 300, 50);
        assert_eq!(cache.get("b", 301), Some(json!({"value":"b2"})));

        assert_eq!(
            require_api_key(None::<String>).unwrap_err().code,
            "CRUX_NO_API_KEY"
        );
        assert_eq!(
            require_api_key(Some(String::new())).unwrap_err().code,
            "CRUX_NO_API_KEY"
        );
        assert_eq!(
            require_api_key(Some("  test-key  ".into())).unwrap(),
            "test-key"
        );
        assert_eq!(status_error(404).code, "CRUX_NO_DATA");
        assert_eq!(status_error(429).code, "CRUX_QUOTA");
        assert_eq!(status_error(500).code, "CRUX_UNAVAILABLE");
        assert_eq!(status_error(503).code, "CRUX_UNAVAILABLE");
        assert_eq!(status_error(400).code, "CRUX_INVALID_RESPONSE");
    }
}
