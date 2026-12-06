//! Spec 026 `har`: HAR 1.2 export of a space's `resources` buffer (F26). Pure; no bodies,
//! URLs redacted like `resources`. Fields the buffer does not record (full headers,
//! cookies, per-phase timings) are empty or `-1`, as HAR 1.2 allows.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The `har` command.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HarQuery {
    pub space: String,
    /// Only records started at or after this monotonic ms (same clock as `resources`).
    #[serde(default)]
    pub since: Option<u64>,
    #[serde(default)]
    pub url_contains: Option<String>,
    #[serde(default)]
    pub resource_type: Option<String>,
}
impl HarQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if let Some(needle) = &self.url_contains
            && (needle.is_empty() || needle.len() > 2048)
        {
            return Err(CommandError::invalid_argument(
                "urlContains must be 1..=2048 bytes",
            ));
        }
        if let Some(kind) = &self.resource_type
            && !ROUTE_RESOURCE_TYPES.contains(&kind.as_str())
        {
            return Err(CommandError::invalid_argument(format!(
                "resourceType must be one of {}",
                ROUTE_RESOURCE_TYPES.join(", ")
            )));
        }
        Ok(())
    }
}

/// Clock and creator data for one export.
#[derive(Debug, Clone, Copy)]
pub struct HarContext<'a> {
    pub version: &'a str,
    /// Wall clock now (Unix ms) and the monotonic clock now: maps `startedAtMs` to dates.
    pub now_unix_ms: u64,
    pub now_mono_ms: u64,
}

/// Build the HAR 1.2 document.
pub fn build_har(
    records: &[ResourceRecord],
    dropped: u64,
    query: &HarQuery,
    context: HarContext<'_>,
) -> Value {
    let wall = |mono: u64| {
        context
            .now_unix_ms
            .saturating_sub(context.now_mono_ms.saturating_sub(mono))
    };
    let needle = query.url_contains.as_ref().map(|n| n.to_lowercase());
    let selected: Vec<&ResourceRecord> = records
        .iter()
        .filter(|record| {
            query
                .since
                .is_none_or(|since| record.started_at_ms >= since)
                && query
                    .resource_type
                    .as_deref()
                    .is_none_or(|kind| record.resource_type == kind)
                && needle
                    .as_deref()
                    .is_none_or(|needle| record.url.to_lowercase().contains(needle))
        })
        .collect();
    // Pages: main-frame navigations, in order; an entry belongs to the latest page that
    // started before it.
    let navigations: Vec<&ResourceRecord> = selected
        .iter()
        .copied()
        .filter(|record| record.is_navigation && record.main_frame != Some(false))
        .collect();
    let pages: Vec<Value> = navigations
        .iter()
        .enumerate()
        .map(|(index, record)| {
            json!({
                "startedDateTime": iso8601_utc(wall(record.started_at_ms)),
                "id": format!("page_{}", index + 1),
                "title": redact_url(&record.url),
                "pageTimings": {"onContentLoad": -1, "onLoad": -1},
            })
        })
        .collect();
    let entries: Vec<Value> = selected
        .iter()
        .map(|record| {
            let page = navigations
                .iter()
                .rposition(|nav| nav.started_at_ms <= record.started_at_ms);
            let mut entry = har_entry(record, wall(record.started_at_ms));
            if let Some(index) = page {
                entry["pageref"] = json!(format!("page_{}", index + 1));
            }
            entry
        })
        .collect();
    let mut log = json!({
        "version": "1.2",
        "creator": {"name": "Nautaz", "version": context.version},
        "browser": {"name": "Chromium (CEF)", "version": ""},
        "pages": pages,
        "entries": entries,
    });
    if dropped > 0 {
        log["comment"] = json!(format!(
            "{dropped} older requests were dropped from the bounded resources buffer before export"
        ));
    }
    json!({"log": log})
}

fn har_entry(record: &ResourceRecord, started_unix_ms: u64) -> Value {
    let url = redact_url(&record.url);
    let query_string: Vec<Value> = url::Url::parse(&url)
        .map(|parsed| {
            parsed
                .query_pairs()
                .map(|(name, value)| json!({"name": name, "value": value}))
                .collect()
        })
        .unwrap_or_default();
    let mut response_headers = Vec::new();
    for (name, value) in [
        ("cache-control", &record.cache_control),
        ("expires", &record.expires),
        ("age", &record.age),
        ("x-robots-tag", &record.x_robots_tag),
    ] {
        if let Some(value) = value {
            response_headers.push(json!({"name": name, "value": value}));
        }
    }
    let time = record.duration_ms.unwrap_or(0);
    let mut nautaz = json!({
        "resourceType": record.resource_type,
        "completed": record.completed,
        "isNavigation": record.is_navigation,
        "mainFrame": record.main_frame,
    });
    if let Some(route) = &record.route {
        nautaz["route"] = json!(route);
    }
    if let Some(error) = &record.error {
        nautaz["error"] = json!(error);
    }
    if let Some(initiator) = &record.initiator {
        nautaz["initiator"] = json!(redact_url(initiator));
    }
    json!({
        "startedDateTime": iso8601_utc(started_unix_ms),
        "time": time,
        "request": {
            "method": record.method,
            "url": url,
            "httpVersion": "",
            "cookies": [],
            "headers": [],
            "queryString": query_string,
            "headersSize": -1,
            "bodySize": -1,
        },
        "response": {
            "status": record.status.unwrap_or(0),
            "statusText": "",
            "httpVersion": "",
            "cookies": [],
            "headers": response_headers,
            "content": {
                "size": record.received_bytes.unwrap_or(0).max(0),
                "mimeType": record.mime.as_deref().unwrap_or("x-unknown"),
            },
            "redirectURL": record.redirects.last().map(|u| redact_url(u)).unwrap_or_default(),
            "headersSize": -1,
            "bodySize": record.received_bytes.unwrap_or(-1),
        },
        "cache": {},
        "timings": {
            "blocked": -1,
            "dns": -1,
            "connect": -1,
            "send": 0,
            "wait": time,
            "receive": 0,
            "ssl": -1,
        },
        "_nautaz": nautaz,
    })
}

/// RFC 3339 UTC date with milliseconds for a Unix-ms instant.
pub fn iso8601_utc(unix_ms: u64) -> String {
    let days = (unix_ms / 86_400_000) as i64;
    let rest = unix_ms % 86_400_000;
    let (hour, minute, second, millis) = (
        rest / 3_600_000,
        rest / 60_000 % 60,
        rest / 1000 % 60,
        rest % 1000,
    );
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: u64, url: &str, kind: &str, started: u64) -> ResourceRecord {
        ResourceRecord {
            id,
            url: url.into(),
            method: "GET".into(),
            resource_type: kind.into(),
            mime: Some("text/html".into()),
            status: Some(200),
            error: None,
            initiator: None,
            started_at_ms: started,
            duration_ms: Some(40),
            received_bytes: Some(1234),
            cache_control: Some("no-store".into()),
            expires: None,
            age: None,
            redirects: Vec::new(),
            main_frame: Some(true),
            x_robots_tag: None,
            is_navigation: kind == "main_frame",
            completed: true,
            route: None,
        }
    }
    fn query() -> HarQuery {
        HarQuery {
            space: "s".into(),
            since: None,
            url_contains: None,
            resource_type: None,
        }
    }
    const CONTEXT: HarContext<'static> = HarContext {
        version: "9.9.9",
        now_unix_ms: 1_700_000_010_123,
        now_mono_ms: 20_000,
    };

    #[test]
    fn s026_r10_har_shape_redaction_and_missing_fields() {
        assert_eq!(iso8601_utc(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
        assert_eq!(iso8601_utc(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso8601_utc(951_782_400_000), "2000-02-29T00:00:00.000Z");

        let mut page = record(1, "https://a.test/home?q=1", "main_frame", 10_000);
        page.redirects = vec!["https://a.test/final".into()];
        let mut api = record(2, "https://a.test/api?token=abc123&q=ok", "xhr", 10_050);
        api.mime = Some("application/json".into());
        api.route = Some(RouteMark {
            id: "rt1".into(),
            action: "fulfill".into(),
        });
        let mut pending = record(3, "https://cdn.test/a.js", "script", 10_060);
        pending.completed = false;
        pending.duration_ms = None;
        pending.received_bytes = None;
        pending.status = None;
        pending.mime = None;
        pending.error = Some("ERR_ABORTED".into());
        pending.main_frame = Some(true);
        let doc = build_har(&[page, api, pending], 3, &query(), CONTEXT);

        let log = &doc["log"];
        assert_eq!(log["version"], "1.2");
        assert_eq!(log["creator"], json!({"name":"Nautaz","version":"9.9.9"}));
        assert_eq!(log["pages"].as_array().unwrap().len(), 1);
        assert_eq!(log["pages"][0]["id"], "page_1");
        assert_eq!(
            log["pages"][0]["startedDateTime"],
            "2023-11-14T22:13:20.123Z"
        );
        assert_eq!(
            log["pages"][0]["pageTimings"],
            json!({"onContentLoad":-1,"onLoad":-1})
        );
        let entries = log["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 3);
        // Dropped records are reported, never invented.
        assert!(log["comment"].as_str().unwrap().contains("3"));

        let first = &entries[0];
        assert_eq!(first["pageref"], "page_1");
        assert_eq!(first["startedDateTime"], "2023-11-14T22:13:20.123Z");
        assert_eq!(first["time"], 40);
        assert_eq!(first["request"]["method"], "GET");
        assert_eq!(first["request"]["httpVersion"], "");
        assert_eq!(first["request"]["headers"], json!([]));
        assert_eq!(first["request"]["cookies"], json!([]));
        assert_eq!(
            first["request"]["queryString"],
            json!([{"name":"q","value":"1"}])
        );
        assert_eq!(first["request"]["headersSize"], -1);
        assert_eq!(first["request"]["bodySize"], -1);
        assert_eq!(first["response"]["status"], 200);
        assert_eq!(first["response"]["statusText"], "");
        assert_eq!(first["response"]["redirectURL"], "https://a.test/final");
        assert_eq!(first["response"]["content"]["mimeType"], "text/html");
        assert_eq!(first["response"]["content"]["size"], 1234);
        assert_eq!(first["response"]["bodySize"], 1234);
        assert!(
            first["response"]["content"].get("text").is_none(),
            "no bodies"
        );
        // The response headers the buffer does record are kept.
        assert_eq!(
            first["response"]["headers"],
            json!([{"name":"cache-control","value":"no-store"}])
        );
        assert_eq!(first["cache"], json!({}));
        let timings = &first["timings"];
        assert_eq!(timings["blocked"], -1);
        assert_eq!(timings["dns"], -1);
        assert_eq!(timings["connect"], -1);
        assert_eq!(timings["ssl"], -1);
        assert_eq!(timings["send"], 0);
        assert_eq!(timings["wait"], 40);
        assert_eq!(timings["receive"], 0);
        assert_eq!(first["_nautaz"]["resourceType"], "main_frame");

        // Redaction: the token never leaves; the route mark is kept.
        let text = doc.to_string();
        assert!(!text.contains("abc123"), "{text}");
        assert!(
            entries[1]["request"]["url"]
                .as_str()
                .unwrap()
                .contains("q=ok")
        );
        assert_eq!(
            entries[1]["_nautaz"]["route"],
            json!({"id":"rt1","action":"fulfill"})
        );

        // Missing data stays missing: status 0, size -1 bodySize, unknown mime.
        let third = &entries[2];
        assert_eq!(third["time"], 0);
        assert_eq!(third["response"]["status"], 0);
        assert_eq!(third["response"]["content"]["size"], 0);
        assert_eq!(third["response"]["content"]["mimeType"], "x-unknown");
        assert_eq!(third["response"]["bodySize"], -1);
        assert_eq!(third["_nautaz"]["error"], "ERR_ABORTED");
        assert_eq!(third["_nautaz"]["completed"], false);

        // Filters: since, urlContains, resourceType.
        let only_api = build_har(
            &[
                record(1, "https://a.test/", "main_frame", 10_000),
                record(2, "https://a.test/api/x", "xhr", 10_050),
            ],
            0,
            &HarQuery {
                url_contains: Some("/API/".into()),
                ..query()
            },
            CONTEXT,
        );
        assert_eq!(only_api["log"]["entries"].as_array().unwrap().len(), 1);
        assert!(only_api["log"].get("comment").is_none());
        let since = build_har(
            &[
                record(1, "https://a.test/", "main_frame", 10_000),
                record(2, "https://a.test/x", "xhr", 10_050),
            ],
            0,
            &HarQuery {
                since: Some(10_010),
                resource_type: Some("xhr".into()),
                ..query()
            },
            CONTEXT,
        );
        assert_eq!(since["log"]["entries"].as_array().unwrap().len(), 1);
        // An entry before any page navigation has no pageref.
        assert!(since["log"]["entries"][0].get("pageref").is_none());

        assert!(
            HarQuery {
                url_contains: Some(String::new()),
                ..query()
            }
            .validate()
            .is_err()
        );
        assert!(
            HarQuery {
                resource_type: Some("websocket".into()),
                ..query()
            }
            .validate()
            .is_err()
        );
        assert!(query().validate().is_ok());
    }
}
