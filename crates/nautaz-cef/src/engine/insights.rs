//! Spec 051 (I01–I06): performance insights on the CEF engine. The `metrics` probe reads
//! Navigation/Resource Timing, the LCP entry with its element, `layout-shift` sources and
//! the session's Event Timing interactions (one observer per document); this module turns
//! that into an [`InsightsInput`] with the response headers the engine saw, and every
//! finding, attribution and verdict is pure (`nautaz_protocol::insights`). Read-only: no
//! lease, no page change beyond the ref registry the probes share.

use super::{CommandError, Engine, Page, metrics_probe, network};
use nautaz_protocol::{
    InsightsInput, InsightsQuery, LcpEntry, LongTaskInput, NavigationTiming, ResourceRecord,
    ResourceTiming, SavedInsights, attach_crux, build_insights, crux_block, insights_changes,
    redact_url,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Per-space state of `insights`: saved readings and the long tasks of the last trace.
#[derive(Default)]
pub(super) struct InsightsSpace {
    pub(super) saved: SavedInsights,
    /// Long tasks of the last `trace stop` of the space and the navigation they belong to.
    pub(super) long_tasks: Option<(u64, Vec<LongTaskInput>)>,
}

fn parse_list<T: serde::de::DeserializeOwned>(value: &Value) -> Vec<T> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| serde_json::from_value(item.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn positive(value: &Value) -> Option<f64> {
    value.as_f64().filter(|v| v.is_finite() && *v > 0.0)
}

/// The probe's LCP time (render time, else load time, else start time), as `metrics`.
pub(super) fn lcp_time(lcp: &Value) -> Option<f64> {
    positive(&lcp["renderTime"])
        .or_else(|| positive(&lcp["loadTime"]))
        .or_else(|| lcp["startTime"].as_f64())
}

/// An [`InsightsInput`] from the `metrics` probe and the space's resource buffer (cache
/// headers by redacted URL). Compression of the document is read from Navigation Timing:
/// an encoded body smaller than the decoded one was content-encoded.
pub(super) fn input_from_probe(
    value: &Value,
    url: &str,
    records: &[ResourceRecord],
) -> InsightsInput {
    let nav = &value["navigation"];
    let navigation = nav.is_object().then(|| {
        let encoded = nav["encodedBodySize"].as_u64();
        let decoded = nav["decodedBodySize"].as_u64();
        let content_encoding = match (encoded, decoded) {
            (Some(encoded), Some(decoded)) if encoded > 0 && decoded > 0 => {
                Some(if encoded < decoded { "compressed" } else { "" }.to_string())
            }
            _ => None,
        };
        NavigationTiming {
            response_start: nav["responseStart"].as_f64().unwrap_or(0.0),
            redirect_start: positive(&nav["redirectStart"]),
            redirect_end: positive(&nav["redirectEnd"]),
            redirect_count: nav["redirectCount"].as_u64().unwrap_or(0) as u32,
            encoded_body_size: encoded,
            decoded_body_size: decoded,
            content_encoding,
        }
    });
    let lcp = value["lcp"].is_object().then(|| {
        let raw = &value["lcp"];
        LcpEntry {
            start_time: lcp_time(raw).unwrap_or(0.0),
            url: raw["url"]
                .as_str()
                .filter(|u| !u.is_empty())
                .map(str::to_string),
            size: raw["size"].as_f64(),
            element: serde_json::from_value(raw["element"].clone()).ok(),
        }
    });
    // Last record per redacted URL (a reload re-requests it).
    let mut headers: HashMap<&str, &ResourceRecord> = HashMap::new();
    for record in records {
        headers.insert(record.url.as_str(), record);
    }
    let mut resources: Vec<ResourceTiming> = parse_list(&value["resource"]);
    for resource in &mut resources {
        if let Some(record) = headers.get(redact_url(&resource.name).as_str()) {
            resource.headers_known = record.status.is_some();
            resource.cache_control = record.cache_control.clone();
        }
    }
    InsightsInput {
        url: url.to_string(),
        dpr: value["environment"]["dpr"]
            .as_f64()
            .filter(|d| *d > 0.0)
            .unwrap_or(1.0),
        navigation,
        fcp: value["paint"]["fcp"].as_f64(),
        lcp,
        resources,
        images: parse_list(&value["images"]),
        layout_shifts: parse_list(&value["layoutShifts"]),
        event_timings: parse_list(&value["events"]),
        long_tasks: None,
    }
}

/// I01–I03 for `metrics`: the `attribution` block of an insights reading.
pub(super) fn attribution_view(input: &InsightsInput) -> Value {
    build_insights(input, &InsightsQuery::for_space("metrics"))
        .map(|report| report.to_json()["attribution"].clone())
        .unwrap_or(Value::Null)
}

/// I05: field data of the page URL, waited for while CEF keeps pumping. The test endpoint
/// (`NAUTAZ_CRUX_URL`) never reaches Google, so a local fixture URL is allowed with it.
fn crux_for(url: &str, form_factor: &str) -> Result<Value, CommandError> {
    let mock = std::env::var(nautaz_runtime::crux::CRUX_ENDPOINT_ENV).is_ok();
    let request = nautaz_runtime::crux::CruxRequest::new(
        Some(url.to_string()),
        None,
        form_factor,
        Vec::new(),
        mock,
    )?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(nautaz_runtime::crux::query_cached(&request));
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        crate::pump::wait_pump();
        match rx.try_recv() {
            Ok(result) => return result,
            Err(mpsc::TryRecvError::Disconnected) => {
                return Err(CommandError::new(
                    "CRUX_UNAVAILABLE",
                    "CrUX worker stopped without a response",
                ));
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if Instant::now() >= deadline {
            return Err(CommandError::new(
                "CRUX_UNAVAILABLE",
                "CrUX did not answer in time",
            ));
        }
        crate::pump::pause(Duration::from_millis(5));
    }
}

impl Engine {
    /// `insights` (spec 051 I04–I06).
    pub(super) fn execute_insights(&mut self, query: InsightsQuery) -> Result<Value, CommandError> {
        let page: &Page = self.pages.get(&query.space).ok_or("Unknown space")?;
        // Fail fast on an unknown `against` before probing the page.
        if let Some(against) = &query.against {
            match self.insights.get(&query.space) {
                Some(space) => {
                    space.saved.get(against)?;
                }
                None => {
                    SavedInsights::default().get(against)?;
                }
            }
        }
        let value = metrics_probe(page, true)?;
        let (url, navigation_id, throttling, mut input) = {
            let surface = page.shared.lock().unwrap();
            let url = surface.state.url.clone();
            let input = input_from_probe(&value, &url, surface.state.resources.records());
            (
                url,
                surface.state.navigation_id,
                network::throttling_view(&surface.state.emulation),
                input,
            )
        };
        let space = self.insights.entry(query.space.clone()).or_default();
        input.long_tasks = space
            .long_tasks
            .as_ref()
            .filter(|(navigation, _)| *navigation == navigation_id)
            .map(|(_, tasks)| tasks.clone());
        let report = build_insights(&input, &query)?;
        let mut json = report.to_json();
        let record = report.record();
        if let Some(against) = &query.against {
            let before = space.saved.get(against)?;
            let mut changes = insights_changes(before, &record);
            changes["name"] = json!(against);
            json["against"] = changes;
        }
        if let Some(name) = &query.save {
            space.saved.save(name, record);
            json["saved"] = json!(name);
        }
        if query.crux {
            let form_factor = query.form_factor.as_deref().unwrap_or("PHONE");
            let field = crux_for(&url, form_factor);
            attach_crux(&mut json, crux_block(&report, field.as_ref()));
        }
        json["space"] = json!(query.space);
        json["emulation"] = throttling;
        json["traced"] = json!(input.long_tasks.is_some());
        Ok(json)
    }

    /// `trace stop`: keep the long tasks for `insights longTaskAttribution`.
    pub(super) fn remember_trace_long_tasks(&mut self, space: &str, summary: &Value) {
        let Some(page) = self.pages.get(space) else {
            return;
        };
        let navigation_id = page.shared.lock().unwrap().state.navigation_id;
        let tasks: Vec<LongTaskInput> = parse_list(&summary["longTasks"]);
        self.insights
            .entry(space.to_string())
            .or_default()
            .long_tasks = Some((navigation_id, tasks));
    }
}
