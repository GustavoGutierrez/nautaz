//! Spec 044-A: report view `nautaz.report/v1`, share profile, export options, selection
//! and the export manifest (see `report.rs`).

use super::super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const REPORT_SCHEMA: &str = "nautaz.report/v1";
pub const REPORT_SCHEMA_VERSION: u32 = 1;
pub const REPORT_EXPORT_SCHEMA: &str = "nautaz.report-export/v1";
pub const DEFAULT_REPORT_MAX_HTML_BYTES: u64 = 20 * 1024 * 1024;
pub const MIN_REPORT_MAX_HTML_BYTES: u64 = 64 * 1024;
pub const MAX_REPORT_MAX_HTML_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportFormat {
    Html,
    Zip,
    Auto,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportProfile {
    Share,
    Full,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportExportRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclude: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sections: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_html_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<Value>,
    /// Spec 044-C: id of an earlier exported evidence session to compare lab metrics with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compare: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReportExportOptions {
    pub format: ReportFormat,
    pub profile: ReportProfile,
    pub locale: Option<ReportLocale>,
    pub exclude: BTreeSet<String>,
    pub hidden: BTreeSet<String>,
    pub expect: Option<String>,
    pub max_html_bytes: u64,
    pub brand: Option<Value>,
    pub compare: Option<String>,
}

/// Sections the export can hide. The summary and the coverage notes always stay.
pub const REPORT_HIDEABLE_SECTIONS: [&str; 11] = [
    "conditions",
    "diagnostics",
    "charts",
    "steps",
    "replay",
    "case",
    "assertions",
    "findings",
    "console",
    "network",
    "frames",
];
pub const MAX_REPORT_EXCLUDES: usize = 1_000;
/// Failed requests listed in the report (the summary still counts all of them).
pub const MAX_REPORT_FAILED_REQUESTS: usize = 200;

impl ReportFormat {
    pub fn code(self) -> &'static str {
        match self {
            ReportFormat::Html => "html",
            ReportFormat::Zip => "zip",
            ReportFormat::Auto => "auto",
        }
    }
}
impl ReportProfile {
    pub fn code(self) -> &'static str {
        match self {
            ReportProfile::Share => "share",
            ReportProfile::Full => "full",
        }
    }
}
impl ReportExportRequest {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Validate the export parameters of `evidence` `export`/`exportPreview`.
pub fn parse_report_export_options(
    action: &str,
    request: &ReportExportRequest,
) -> Result<ReportExportOptions, CommandError> {
    let invalid = |message: String| CommandError::invalid_argument(message);
    let format = match request.format.as_deref() {
        None | Some("auto") => ReportFormat::Auto,
        Some("html") => ReportFormat::Html,
        Some("zip") => ReportFormat::Zip,
        Some(other) => {
            return Err(invalid(format!(
                "format must be html, zip or auto; got {other:?}"
            )));
        }
    };
    let profile = match request.profile.as_deref() {
        None | Some("share") => ReportProfile::Share,
        Some("full") => ReportProfile::Full,
        Some(other) => {
            return Err(invalid(format!(
                "profile must be share or full; got {other:?}"
            )));
        }
    };
    let locale = request
        .locale
        .as_deref()
        .map(ReportLocale::parse)
        .transpose()?;
    let mut exclude = BTreeSet::new();
    for id in request.exclude.iter().flatten() {
        if id.is_empty()
            || id.len() > 64
            || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(invalid(format!(
                "exclude ids look like frame-000003; got {id:?}"
            )));
        }
        exclude.insert(id.clone());
    }
    if exclude.len() > MAX_REPORT_EXCLUDES {
        return Err(invalid(format!(
            "exclude takes at most {MAX_REPORT_EXCLUDES} ids"
        )));
    }
    let mut hidden = BTreeSet::new();
    if let Some(sections) = &request.sections {
        let map = sections
            .as_object()
            .ok_or_else(|| invalid("sections must be an object of name: true|false".into()))?;
        for (name, visible) in map {
            if !REPORT_HIDEABLE_SECTIONS.contains(&name.as_str()) {
                return Err(invalid(format!(
                    "unknown section {name:?}; hideable: {} (summary and coverage always stay)",
                    REPORT_HIDEABLE_SECTIONS.join(", ")
                )));
            }
            match visible.as_bool() {
                Some(false) => {
                    hidden.insert(name.clone());
                }
                Some(true) => {}
                None => return Err(invalid(format!("sections.{name} must be true or false"))),
            }
        }
    }
    let max_html_bytes = request
        .max_html_bytes
        .unwrap_or(DEFAULT_REPORT_MAX_HTML_BYTES);
    if !(MIN_REPORT_MAX_HTML_BYTES..=MAX_REPORT_MAX_HTML_BYTES).contains(&max_html_bytes) {
        return Err(invalid(format!(
            "maxHtmlBytes must be {MIN_REPORT_MAX_HTML_BYTES}..={MAX_REPORT_MAX_HTML_BYTES}"
        )));
    }
    if request.expect.is_some() && action != "export" {
        return Err(invalid(
            "expect is only valid with export (pass the preview's manifestHash)".into(),
        ));
    }
    if let Some(expect) = &request.expect
        && (expect.len() != 64 || !expect.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(invalid(
            "expect must be the 64-hex manifestHash of exportPreview".into(),
        ));
    }
    match &request.brand {
        None => {}
        Some(Value::String(id)) => validate_brand_id(id)?,
        Some(value @ Value::Object(_)) => {
            parse_report_brand(value)?;
        }
        Some(_) => {
            return Err(invalid(
                "brand must be a saved brand id (or nautaz) or a brand object".into(),
            ));
        }
    }
    if let Some(id) = &request.compare
        && (id.is_empty()
            || id.len() > 64
            || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
    {
        return Err(invalid(format!(
            "compare takes the id of an exported evidence session; got {id:?}"
        )));
    }
    Ok(ReportExportOptions {
        format,
        profile,
        locale,
        exclude,
        hidden,
        expect: request.expect.clone(),
        max_html_bytes,
        brand: request.brand.clone(),
        compare: request.compare.clone(),
    })
}

/// Resolved report language: export param > the chosen brand's `locale` (inline object or
/// saved brand, including the saved default) > English.
pub fn resolve_report_locale(
    param: Option<ReportLocale>,
    brand: Option<&ReportBrandRequest>,
) -> ReportLocale {
    param
        .or_else(|| brand.and_then(|b| b.locale))
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportAttachmentLocation {
    Bundle(String),
    File(String),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportAttachmentSource {
    pub id: String,
    pub kind: &'static str,
    pub seq: u64,
    pub location: ReportAttachmentLocation,
}
/// A bundle-relative path the evidence wrote (`frames/000003.png`): relative, `/`
/// separated, no `..`/`.`/empty parts, a small ASCII set.
pub fn is_safe_bundle_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && path.len() <= 200
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Files a report may attach: evidence frames (bundle-relative) and the images of visual
/// assertions (absolute paths the engine verifies against its own folders). Unsafe frame
/// paths are never sources.
pub fn report_attachment_sources(timeline: &Value) -> Vec<ReportAttachmentSource> {
    let mut sources = Vec::new();
    for entry in timeline["entries"].as_array().into_iter().flatten() {
        let seq = entry["seq"].as_u64().unwrap_or(0);
        if let Some(frame) = entry["frame"].as_str().filter(|p| is_safe_bundle_path(p)) {
            sources.push(ReportAttachmentSource {
                id: format!("frame-{seq:06}"),
                kind: "frame",
                seq,
                location: ReportAttachmentLocation::Bundle(frame.to_string()),
            });
        }
        let assertion = &entry["data"]["assertion"];
        for (kind, path) in [
            ("baseline", &assertion["expected"]["baselinePath"]),
            ("actual", &assertion["actual"]["actualPath"]),
            ("diff", &assertion["actual"]["diffPath"]),
        ] {
            if let Some(path) = path.as_str().filter(|p| !p.is_empty()) {
                sources.push(ReportAttachmentSource {
                    id: format!("{kind}-{seq:06}"),
                    kind,
                    seq,
                    location: ReportAttachmentLocation::File(path.to_string()),
                });
            }
        }
    }
    sources
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportAttachment {
    pub id: String,
    pub kind: String,
    pub seq: u64,
    pub content_type: String,
    pub bytes: u64,
    pub sha256: Option<String>,
    pub missing: bool,
}
impl ReportAttachment {
    pub fn found(
        id: &str,
        kind: &str,
        seq: u64,
        content_type: &str,
        bytes: u64,
        sha256: &str,
    ) -> Self {
        Self {
            id: id.into(),
            kind: kind.into(),
            seq,
            content_type: content_type.into(),
            bytes,
            sha256: Some(sha256.into()),
            missing: false,
        }
    }
    pub fn missing(id: &str, kind: &str, seq: u64, content_type: &str) -> Self {
        Self {
            id: id.into(),
            kind: kind.into(),
            seq,
            content_type: content_type.into(),
            bytes: 0,
            sha256: None,
            missing: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReportInputs {
    pub timeline: Value,
    pub environment: Value,
    pub conditions: Value,
    pub network: Option<Value>,
    pub gherkin: Option<Value>,
    pub attachments: Vec<ReportAttachment>,
}

fn note(code: &str, count: u64) -> Value {
    json!({"code": code, "count": count})
}

fn scenario_status(status: &str) -> &'static str {
    match status {
        "passed" => "pass",
        "failed" | "undefined" | "ambiguous" => "fail",
        _ => "skipped",
    }
}

/// Keys whose values are local file names or paths (redacted by the share profile).
const PATH_KEYS: [&str; 10] = [
    "path",
    "dir",
    "file",
    "files",
    "fileName",
    "filename",
    "suggestedName",
    "bodyFile",
    "downloadPath",
    "finalPath",
];

fn strip_local_paths(value: &mut Value) {
    if let Value::Object(map) = value {
        for key in ["baselinePath", "actualPath", "diffPath"] {
            map.remove(key);
        }
    }
}

/// Build the report view from an evidence timeline plus what the engine adds
/// (environment, conditions, network summary, optional Gherkin results, attachments).
/// Older timelines load: missing fields give empty sections and an `oldSchema` note.
pub fn build_report(inputs: &ReportInputs) -> Value {
    let timeline = &inputs.timeline;
    let run_id = timeline["session"]
        .as_str()
        .unwrap_or("unknown")
        .to_string();
    let space = timeline["space"].as_str().unwrap_or("").to_string();
    let attachment = |id: &str| inputs.attachments.iter().find(|a| a.id == id);
    let present = |id: &str| attachment(id).is_some_and(|a| !a.missing);
    let mut steps = Vec::new();
    let mut assertions = Vec::new();
    let mut findings = Vec::new();
    let mut console = Vec::new();
    let mut events = Vec::new();
    let mut findings_omitted = 0u64;
    // Spec 051: the last `insights` reading of the session (findings, attribution).
    let mut insights: Option<Value> = None;
    let mut navigation: Option<u64> = None;
    let mut last_at = 0u64;
    let mut entries: Vec<&Value> = timeline["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    entries.sort_by_key(|e| e["seq"].as_u64().unwrap_or(0));
    for entry in entries {
        let seq = entry["seq"].as_u64().unwrap_or(0);
        let t_ms = entry["tMs"].as_u64().unwrap_or(0);
        let at_ms = entry["atMs"].as_u64().unwrap_or(0);
        last_at = last_at.max(at_ms);
        if let Some(id) = entry["navigationId"].as_u64() {
            navigation = Some(id);
        }
        let kind = entry["kind"].as_str().unwrap_or("");
        let base = json!({
            "seq": seq, "tMs": t_ms, "atMs": at_ms, "spaceId": space, "navigationId": navigation,
        });
        match kind {
            "command" => {
                let op = entry["op"].as_str().unwrap_or("");
                let code = entry["code"].as_str();
                let status = command_status(entry["ok"].as_bool(), code);
                let mut step = base.clone();
                step["op"] = json!(op);
                step["args"] = entry.get("args").cloned().unwrap_or(json!({}));
                step["status"] = json!(status);
                step["code"] = json!(code);
                step["durationMs"] = json!(entry["durationMs"].as_u64().unwrap_or(0));
                step["effects"] = entry.get("effects").cloned().unwrap_or(Value::Null);
                let frame_id = format!("frame-{seq:06}");
                if entry["frame"].as_str().is_some_and(is_safe_bundle_path) && present(&frame_id) {
                    step["frame"] = json!(frame_id);
                }
                // Spec 050 (V01): the page after the step (or why it was not kept).
                if entry["snapshot"].is_object() {
                    step["snapshot"] = entry["snapshot"].clone();
                }
                let data = &entry["data"];
                if let Some(assertion) = data.get("assertion") {
                    let mut expected = assertion["expected"].clone();
                    let mut actual = assertion["actual"].clone();
                    strip_local_paths(&mut expected);
                    strip_local_paths(&mut actual);
                    let mut files = serde_json::Map::new();
                    for kind in ["baseline", "actual", "diff"] {
                        let id = format!("{kind}-{seq:06}");
                        if present(&id) {
                            files.insert(kind.into(), json!(id));
                        }
                    }
                    let mut row = base.clone();
                    row["kind"] = assertion["kind"].clone();
                    row["not"] = assertion["not"].clone();
                    row["status"] = json!(if assertion["passed"] == true {
                        "pass"
                    } else {
                        "fail"
                    });
                    row["reason"] = assertion.get("reason").cloned().unwrap_or(Value::Null);
                    row["expected"] = expected;
                    row["actual"] = actual;
                    row["truncated"] = json!(assertion["truncated"] == true);
                    row["attachments"] = Value::Object(files);
                    row["durationMs"] = step["durationMs"].clone();
                    assertions.push(row);
                } else if op == "audit" {
                    findings_omitted += data["findingsOmitted"].as_u64().unwrap_or(0);
                    for finding in data["findings"].as_array().into_iter().flatten() {
                        findings.push(finding_row(&base, finding, &space));
                    }
                } else if op == "insights" {
                    if data.is_object() {
                        let mut reading = data.clone();
                        reading["seq"] = json!(seq);
                        insights = Some(reading);
                    }
                } else if !data.is_null() {
                    step["data"] = data.clone();
                }
                steps.push(step);
            }
            "console" => {
                let data = &entry["data"];
                let mut row = base.clone();
                row["level"] = data["level"].clone();
                row["message"] = data["message"].clone();
                row["source"] = data["source"].clone();
                row["line"] = data["line"].clone();
                row["truncated"] = json!(data["truncated"] == true);
                // Spec 051 (E01/E02): the stack with its original positions (the `share`
                // profile drops the source snippets).
                if data["stack"].is_object() {
                    row["stack"] = data["stack"].clone();
                }
                console.push(row);
            }
            "" => {}
            other => {
                let mut row = base.clone();
                row["kind"] = json!(other);
                row["data"] = entry.get("data").cloned().unwrap_or(Value::Null);
                events.push(row);
            }
        }
    }
    // Spec 044-C (E06): waterfall, step correlation and lab series.
    let mut diagnostics = build_diagnostics(timeline, inputs.network.as_ref());
    if let (Some(reading), Some(map)) = (insights, diagnostics.as_object_mut()) {
        map.insert("insights".into(), reading);
    }
    for row in console.iter_mut() {
        if let Some(link) = diagnostics["console"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| c["seq"] == row["seq"])
        {
            row["stepSeq"] = link["stepSeq"].clone();
        }
    }
    findings.sort_by(|a, b| {
        let key = |f: &Value| {
            let status = match f["status"].as_str() {
                Some("fail") => 0,
                Some("review") => 1,
                Some("unsupported") => 2,
                _ => 3,
            };
            (
                severity_rank(f["impact"].as_str().unwrap_or("info")),
                status,
                f["seq"].as_u64().unwrap_or(0),
                f["findingId"].as_str().unwrap_or("").to_string(),
            )
        };
        key(a).cmp(&key(b))
    });
    // Network: summary plus the failed requests, by start time.
    let (network, failed_total) = match &inputs.network {
        Some(network) => {
            let mut failed: Vec<Value> = network["records"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| r["status"].as_i64().is_some_and(|s| s >= 400) || !r["error"].is_null())
                .map(|r| {
                    json!({
                        "id": r["id"], "url": r["url"], "method": r["method"],
                        "type": r["resourceType"], "status": r["status"], "error": r["error"],
                        "startedAtMs": r["startedAtMs"], "durationMs": r["durationMs"],
                        "spaceId": space,
                    })
                })
                .collect();
            failed.sort_by_key(|r| {
                (
                    r["startedAtMs"].as_u64().unwrap_or(0),
                    r["id"].as_u64().unwrap_or(0),
                )
            });
            let total = failed.len();
            failed.truncate(MAX_REPORT_FAILED_REQUESTS);
            let unlisted = network["nextCursor"].as_u64().is_some();
            (
                json!({"available": true, "summary": network["summary"], "failed": failed,
                       "recordsTruncated": unlisted}),
                total,
            )
        }
        None => (
            json!({"available": false, "summary": null, "failed": []}),
            0,
        ),
    };
    // Gherkin scenarios, when the runner's JSON report (one feature, or a suite of them:
    // `{"runs": [...]}`) is part of the inputs. Spec 044-C: retries keep every failed attempt.
    let scenarios = inputs
        .gherkin
        .as_ref()
        .map(gherkin_scenarios)
        .unwrap_or_default();
    // Tests: the units CTRF and the outcome chart count.
    let mut tests = Vec::new();
    let failed_commands = steps
        .iter()
        .filter(|s| s["status"] == "fail" && s["op"] != "expect")
        .count();
    if !steps.is_empty() {
        let duration: u64 = steps
            .iter()
            .map(|s| s["durationMs"].as_u64().unwrap_or(0))
            .sum();
        tests.push(json!({
            "id": format!("session-{run_id}"),
            "kind": "session",
            "name": format!("Evidence session {run_id}"),
            "status": if failed_commands > 0 { "fail" } else { "pass" },
            "durationMs": duration,
            "seq": steps[0]["seq"],
            "flaky": false,
        }));
    }
    for assertion in &assertions {
        tests.push(json!({
            "id": format!("assertion-{:06}", assertion["seq"].as_u64().unwrap_or(0)),
            "kind": "assertion",
            "name": format!("expect {}", assertion["kind"].as_str().unwrap_or("")),
            "status": assertion["status"],
            "durationMs": assertion["durationMs"],
            "seq": assertion["seq"],
            "flaky": false,
        }));
    }
    for finding in &findings {
        tests.push(json!({
            "id": format!("finding-{}", finding["findingId"].as_str().unwrap_or("")),
            "kind": "finding",
            "name": format!("{}: {}", finding["ruleId"].as_str().unwrap_or(""), finding["summary"].as_str().unwrap_or("")),
            "status": finding["status"],
            "durationMs": 0,
            "seq": finding["seq"],
            "flaky": false,
        }));
    }
    for (index, scenario) in scenarios.iter().enumerate() {
        let cell = scenario["cell"]
            .as_str()
            .map(|c| format!("[{c}] "))
            .unwrap_or_default();
        tests.push(json!({
            "id": format!("scenario-{index:04}"),
            "kind": "scenario",
            "name": format!("{cell}{}: {}", scenario["feature"].as_str().unwrap_or(""), scenario["name"].as_str().unwrap_or("")),
            "status": scenario["status"],
            "durationMs": scenario["durationMs"],
            "seq": Value::Null,
            "flaky": scenario["flaky"],
            "retries": scenario["retries"].as_array().map_or(0, Vec::len),
        }));
    }
    let mut outcome = serde_json::Map::new();
    for status in REPORT_STATUSES {
        let count = tests.iter().filter(|t| t["status"] == status).count();
        outcome.insert(status.into(), json!(count));
    }
    let mut by_severity = serde_json::Map::new();
    for severity in REPORT_SEVERITIES {
        let count = findings
            .iter()
            .filter(|f| f["impact"] == severity && f["status"] != "pass")
            .count();
        by_severity.insert(severity.into(), json!(count));
    }
    // Coverage and truncation notes (codes; the renderer translates them).
    let counts = &timeline["counts"];
    let mut notes = Vec::new();
    if timeline["schema"] != EVIDENCE_SCHEMA {
        notes.push(note("oldSchema", 0));
    }
    for (code, key) in [
        ("entriesDropped", "droppedEntries"),
        ("framesDropped", "droppedFrames"),
        ("snapshotsDropped", "droppedSnapshots"),
        ("missedEvents", "missedEvents"),
    ] {
        if let Some(count) = counts[key].as_u64().filter(|n| *n > 0) {
            notes.push(note(code, count));
        }
    }
    let missing = inputs.attachments.iter().filter(|a| a.missing).count() as u64;
    if missing > 0 {
        notes.push(note("missingAttachment", missing));
    }
    if failed_total > MAX_REPORT_FAILED_REQUESTS {
        notes.push(note(
            "networkTruncated",
            (failed_total - MAX_REPORT_FAILED_REQUESTS) as u64,
        ));
    }
    if findings_omitted > 0 {
        notes.push(note("findingsTruncated", findings_omitted));
    }
    if !findings.is_empty() {
        notes.push(note("auditPartial", 0));
    }
    notes.push(note("consoleErrorsOnly", 0));
    notes.push(note("videosNotEmbedded", 0));
    notes.push(note("pageHtmlNotKept", 0));
    let started = timeline["startedAt"].as_u64().unwrap_or(0);
    let stopped = timeline["stoppedAt"].as_u64();
    let end = stopped.unwrap_or(last_at);
    let mut attachments = inputs.attachments.clone();
    attachments.sort_by(|a, b| (a.seq, &a.id).cmp(&(b.seq, &b.id)));
    json!({
        "schema": REPORT_SCHEMA,
        "schemaVersion": REPORT_SCHEMA_VERSION,
        "runId": run_id,
        "source": {"schema": timeline["schema"], "schemaVersion": timeline["schemaVersion"]},
        "spaces": if space.is_empty() { json!([]) } else { json!([space]) },
        "time": {
            "startedAtMs": started,
            "stoppedAtMs": stopped,
            "durationMs": end.saturating_sub(started),
            "active": timeline["active"] == true,
        },
        "environment": inputs.environment,
        "conditions": inputs.conditions,
        // Spec 050 (V03): what the session kept, so an empty step tab can say why.
        "capture": {
            "frames": timeline["config"]["captureFrames"] == true,
            "snapshots": timeline["config"]["captureSnapshots"] == true,
        },
        "summary": {
            "steps": steps.len(),
            "failedSteps": steps.iter().filter(|s| s["status"] == "fail").count(),
            "assertions": assertions.len(),
            "failedAssertions": assertions.iter().filter(|a| a["status"] == "fail").count(),
            "findings": findings.len(),
            "findingsBySeverity": by_severity,
            "consoleErrors": console.len(),
            "failedRequests": failed_total,
            "attachments": attachments.iter().filter(|a| !a.missing).count(),
            "outcome": outcome,
            "retries": scenarios.iter().map(|s| s["retries"].as_array().map_or(0, Vec::len)).sum::<usize>(),
            "flaky": scenarios.iter().filter(|s| s["flaky"] == true).count(),
        },
        "tests": tests,
        "steps": steps,
        "assertions": assertions,
        "findings": findings,
        "console": console,
        "events": events,
        "network": network,
        "scenarios": scenarios,
        "diagnostics": diagnostics,
        "attachments": attachments,
        // Spec 044-B (E03): the session promoted to a case (up to its first failure); the
        // renderer writes it as Gherkin in the report's language. Never run by the report.
        "case": promote_case(timeline, &PromoteOptions::default()).unwrap_or(Value::Null),
        "coverage": {"notes": notes, "truncated": timeline["truncated"] == true, "counts": counts},
    })
}

/// Scenarios of the runner's JSON report: one feature (`{feature, scenarios}`) or a suite
/// (`{runs: [{feature, cell?, scenarios}]}`). Spec 044-C: `retries` lists the failed
/// attempts before the final one (with their evidence report), `flaky` a later pass.
fn gherkin_scenarios(gherkin: &Value) -> Vec<Value> {
    let runs: Vec<&Value> = match gherkin["runs"].as_array() {
        Some(runs) => runs.iter().collect(),
        None => vec![gherkin],
    };
    let mut out = Vec::new();
    for run in runs {
        let feature = run["feature"].as_str().unwrap_or("");
        for scenario in run["scenarios"].as_array().into_iter().flatten() {
            let steps: Vec<Value> = scenario["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|step| {
                    json!({
                        "keyword": step["keyword"], "text": step["text"],
                        "status": scenario_status(step["status"].as_str().unwrap_or("")),
                        "code": step.get("code").cloned().unwrap_or(Value::Null),
                    })
                })
                .collect();
            let retries: Vec<Value> = scenario["attempts"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(i, a)| {
                    json!({
                        "attempt": i + 1, "failure": a["failure"], "error": a["error"],
                        "durationMs": a["durationMs"], "report": a["evidence"]["report"],
                    })
                })
                .collect();
            out.push(json!({
                "feature": feature,
                "cell": run.get("cell").cloned().unwrap_or(Value::Null),
                "name": scenario["name"],
                "status": scenario_status(scenario["status"].as_str().unwrap_or("")),
                "failure": scenario.get("failure").cloned().unwrap_or(Value::Null),
                "durationMs": scenario["durationMs"].as_u64().unwrap_or(0),
                "tags": scenario["tags"].clone(),
                "error": scenario.get("error").cloned().unwrap_or(Value::Null),
                "attempts": retries.len() + 1,
                "retries": retries,
                "flaky": scenario["flaky"] == true,
                "report": scenario["evidence"]["report"],
                "steps": steps,
            }));
        }
    }
    out
}

/// One 043 audit finding shaped like an axe-core result (plus our status/fingerprint).
fn finding_row(base: &Value, finding: &Value, space: &str) -> Value {
    let rule_id = finding["ruleId"].as_str().unwrap_or("");
    let rule = AUDIT_RULES.iter().find(|r| r.id == rule_id);
    let wcag = wcag_metadata(rule.map_or("", |r| r.wcag));
    let locator = &finding["locator"];
    let mut target = Vec::new();
    for key in ["frame", "shadowHost"] {
        if let Some(part) = locator[key].as_str() {
            target.push(json!(part));
        }
    }
    let element = match (
        locator["selector"].as_str(),
        locator["role"].as_str(),
        locator["name"].as_str(),
        locator["text"].as_str(),
    ) {
        (Some(selector), _, _, _) => selector.to_string(),
        (_, Some(role), Some(name), _) => format!("role={role}[name={name:?}]"),
        (_, _, _, Some(text)) => format!("text={text:?}"),
        _ => locator["ref"].as_str().unwrap_or("").to_string(),
    };
    target.push(json!(element));
    let mut row = base.clone();
    if let Some(space_id) = finding["spaceId"].as_str() {
        row["spaceId"] = json!(space_id);
    } else {
        row["spaceId"] = json!(space);
    }
    let impact = report_severity(finding["severity"].as_str().unwrap_or(""));
    row["findingId"] = finding["findingId"].clone();
    row["fingerprint"] = finding["fingerprint"].clone();
    row["ruleId"] = json!(rule_id);
    row["status"] = json!(finding_status(finding["status"].as_str().unwrap_or("")));
    row["impact"] = json!(impact);
    row["help"] = json!(rule.map_or("", |r| r.checks));
    row["helpUrl"] = wcag["helpUrl"].clone();
    row["tags"] = wcag["tags"].clone();
    row["wcagVersion"] = wcag["wcagVersion"].clone();
    row["successCriteria"] = wcag["successCriteria"].clone();
    row["summary"] = finding["summary"].clone();
    row["viewport"] = finding["viewport"].clone();
    row["coverage"] = finding["coverage"].clone();
    row["observed"] = finding["observed"].clone();
    row["expected"] = finding["expected"].clone();
    row["nodes"] = json!([{
        "target": target,
        // Raw page HTML is never kept; the locator is the element's identity.
        "html": Value::Null,
        "failureSummary": finding["reason"],
    }]);
    row
}

fn redact_path_keys(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if PATH_KEYS.contains(&key.as_str()) {
                    match child {
                        Value::String(text) => *text = REDACTED.to_string(),
                        Value::Array(items) => {
                            for item in items.iter_mut() {
                                if item.is_string() {
                                    *item = json!(REDACTED);
                                }
                            }
                        }
                        _ => redact_path_keys(child),
                    }
                } else {
                    redact_path_keys(child);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact_path_keys),
        _ => {}
    }
}

/// Spec 050 (V05): local file names of the session (values of [`PATH_KEYS`] in steps and
/// events): each base name and, when it is distinctive (4+ characters), its stem. Longest
/// first, so a name is redacted before its stem.
fn local_file_names(report: &Value) -> Vec<String> {
    fn collect(value: &Value, under_key: bool, out: &mut Vec<String>) {
        match value {
            Value::String(text) if under_key => {
                let base = text.rsplit(['/', '\\']).next().unwrap_or(text).trim();
                let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
                for name in [base, stem] {
                    if name.chars().count() >= 4 && name != REDACTED {
                        out.push(name.to_string());
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|i| collect(i, under_key, out)),
            Value::Object(map) => {
                for (key, child) in map {
                    collect(child, PATH_KEYS.contains(&key.as_str()), out);
                }
            }
            _ => {}
        }
    }
    let mut names = Vec::new();
    for section in ["steps", "events"] {
        for row in report[section].as_array().into_iter().flatten() {
            collect(&row["args"], false, &mut names);
            collect(&row["data"], false, &mut names);
        }
    }
    names.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    names.dedup();
    names
}

/// Spec 050 (V05): share profile over what the page showed: local file names (plus the
/// browser's `C:\fakepath\` prefix) out of every string — snapshot text and accessible
/// names, `expect` actual values, event data.
fn scrub_file_names(value: &mut Value, names: &[String]) {
    match value {
        Value::String(text) => {
            if text.contains("C:\\fakepath\\") || names.iter().any(|n| text.contains(n.as_str())) {
                let mut out = text.replace("C:\\fakepath\\", "");
                for name in names {
                    out = out.replace(name.as_str(), REDACTED);
                }
                *text = out;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| scrub_file_names(v, names)),
        Value::Object(map) => map.values_mut().for_each(|v| scrub_file_names(v, names)),
        _ => {}
    }
}

/// Share profile: `upload` steps of the case lose their Gherkin form (the file name is a
/// local name); the plan step keeps `files` redacted by [`redact_path_keys`].
fn redact_case_uploads(case: &mut Value) {
    let mut moved = Vec::new();
    for step in case["steps"].as_array_mut().into_iter().flatten() {
        if step["op"] == "upload" && !step["gherkin"].is_null() {
            step["gherkin"] = Value::Null;
            step["status"] = json!("unsupported");
            step["reason"] = json!("valueRedacted");
            moved.push(json!({"seq": step["seq"], "op": "upload", "reason": "valueRedacted"}));
        }
    }
    if moved.is_empty() {
        return;
    }
    if let Some(review) = case["review"].as_array_mut() {
        review.retain(|r| {
            !moved
                .iter()
                .any(|m| m["seq"] == r["seq"] && r["op"] == "upload")
        });
    }
    if let Some(list) = case["unsupported"].as_array_mut() {
        list.extend(moved);
        list.sort_by_key(|u| u["seq"].as_u64().unwrap_or(0));
    }
}

/// Spec 051: keys the `share` profile drops anywhere in a section (source snippets and
/// contents from source maps), and any string naming a heap snapshot file.
fn strip_share_private(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("snippet");
            map.remove("sourcesContent");
            map.values_mut().for_each(strip_share_private);
        }
        Value::Array(items) => items.iter_mut().for_each(strip_share_private),
        Value::String(text) if share_profile_excludes_file(text) => {
            *text = REDACTED.to_string();
        }
        _ => {}
    }
}

/// Apply an export profile. `share` (default) also redacts file names and local paths and
/// strips sensitive URL parts from console sources; `full` keeps them. Both keep what the
/// evidence already redacted (typed text, known secrets, sensitive URL parameters, header
/// values) — nothing un-redacts.
pub fn apply_report_profile(report: &mut Value, profile: ReportProfile) {
    report["profile"] = json!(profile.code());
    let mut notes = vec![note("secretsRedacted", 0)];
    if profile == ReportProfile::Share {
        // Spec 050 (V05): page snapshots show the names of the files the session handled
        // (the page lists what was attached); they go before the keys that hold them do.
        let names = local_file_names(report);
        for step in report["steps"].as_array_mut().into_iter().flatten() {
            if let Some(url) = step["snapshot"]["url"].as_str() {
                step["snapshot"]["url"] = json!(redact_display_url(url));
            }
        }
        for section in ["steps", "events", "assertions", "case"] {
            scrub_file_names(&mut report[section], &names);
        }
        for section in ["steps", "events", "assertions", "scenarios", "case"] {
            redact_path_keys(&mut report[section]);
        }
        // Spec 044-B: a file name in an `upload` step is a local name too.
        redact_case_uploads(&mut report["case"]);
        // Spec 051 (E03/H04): original source lines and source contents are the user's
        // code; heap snapshot files never travel either.
        for section in ["console", "steps", "events", "assertions"] {
            strip_share_private(&mut report[section]);
        }
        for row in report["console"].as_array_mut().into_iter().flatten() {
            if let Some(source) = row["source"].as_str() {
                row["source"] = json!(redact_display_url(source));
            }
        }
        notes.push(note("fileNamesRedacted", 0));
    }
    if let Some(list) = report["coverage"]["notes"].as_array_mut() {
        list.splice(0..0, notes);
    }
}

/// Count `[redacted]` markers in every string of a value.
pub fn count_redactions(value: &Value) -> u64 {
    match value {
        Value::String(text) => {
            text.matches(REDACTED).count() as u64 + text.matches("%5Bredacted%5D").count() as u64
        }
        Value::Array(items) => items.iter().map(count_redactions).sum(),
        Value::Object(map) => map.values().map(count_redactions).sum(),
        _ => 0,
    }
}

/// Apply the selection (hidden sections, excluded attachments) and list every attachment
/// with whether it is included and why not (`excluded`, `sectionHidden`, `missing`).
pub fn select_report(
    report: &Value,
    options: &ReportExportOptions,
) -> Result<(Value, Vec<Value>), CommandError> {
    let attachments: Vec<Value> = report["attachments"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for id in &options.exclude {
        if !attachments.iter().any(|a| a["id"] == id.as_str()) {
            return Err(CommandError::new(
                "UNKNOWN_REPORT_ITEM",
                format!("exclude: no attachment {id:?} in this report (see exportPreview items)"),
            ));
        }
    }
    let hidden = |section: &str| options.hidden.contains(section);
    let mut items = Vec::new();
    let mut included = Vec::new();
    for attachment in &attachments {
        let id = attachment["id"].as_str().unwrap_or("");
        let kind = attachment["kind"].as_str().unwrap_or("");
        let section_hidden = match kind {
            "frame" => hidden("frames"),
            _ => hidden("assertions"),
        };
        let reason = if attachment["missing"] == true {
            Some("missing")
        } else if options.exclude.contains(id) {
            Some("excluded")
        } else if section_hidden {
            Some("sectionHidden")
        } else {
            None
        };
        let mut item = json!({
            "id": id, "kind": kind, "seq": attachment["seq"],
            "contentType": attachment["contentType"], "bytes": attachment["bytes"],
            "sha256": attachment["sha256"], "included": reason.is_none(),
        });
        if let Some(reason) = reason {
            item["reason"] = json!(reason);
        }
        if kind == "frame" || matches!(kind, "actual" | "diff" | "baseline") {
            item["note"] = json!("visualContentNotRedacted");
        }
        if reason.is_none() {
            included.push(attachment.clone());
        }
        items.push(item);
    }
    let kept: BTreeSet<String> = included
        .iter()
        .filter_map(|a| a["id"].as_str().map(str::to_string))
        .collect();
    let mut selected = report.clone();
    selected["attachments"] = json!(included);
    for step in selected["steps"].as_array_mut().into_iter().flatten() {
        if step["frame"].as_str().is_some_and(|id| !kept.contains(id))
            && let Some(map) = step.as_object_mut()
        {
            map.remove("frame");
        }
    }
    for assertion in selected["assertions"].as_array_mut().into_iter().flatten() {
        if let Some(files) = assertion["attachments"].as_object_mut() {
            files.retain(|_, id| id.as_str().is_some_and(|id| kept.contains(id)));
        }
    }
    for section in &options.hidden {
        match section.as_str() {
            "network" => {
                selected["network"]["failed"] = json!([]);
                // Spec 044-C: the waterfall lists the same URLs.
                if selected["diagnostics"].is_object() {
                    selected["diagnostics"]["waterfall"]["requests"] = json!([]);
                }
            }
            "conditions" => selected["conditions"] = json!({}),
            "charts" | "frames" | "replay" => {}
            "case" => selected["case"] = Value::Null,
            "diagnostics" => selected["diagnostics"] = Value::Null,
            other => selected[other] = json!([]),
        }
    }
    selected["hiddenSections"] = json!(options.hidden.iter().collect::<Vec<_>>());
    let mut lines = String::new();
    for id in &kept {
        if let Some(a) = included.iter().find(|a| a["id"] == id.as_str()) {
            lines.push_str(&format!("{id} {}\n", a["sha256"].as_str().unwrap_or("")));
        }
    }
    selected["hashes"] = json!({"attachments": crate::sha256_hex(lines.as_bytes())});
    Ok((selected, items))
}

/// The export manifest the preview returns and the export checks. `manifestHash` covers
/// the selected report (already redacted), the items, the options that shape the output
/// (profile, sections, requested format, size limit, locale) and the resolved brand.
pub fn report_manifest(
    selected: &Value,
    items: &[Value],
    options: &ReportExportOptions,
    locale: ReportLocale,
    brand: &ResolvedBrand,
) -> Value {
    let sections: serde_json::Map<String, Value> = REPORT_HIDEABLE_SECTIONS
        .iter()
        .map(|s| ((*s).to_string(), json!(!options.hidden.contains(*s))))
        .collect();
    let mut manifest = json!({
        "schema": REPORT_EXPORT_SCHEMA,
        "runId": selected["runId"],
        "reportSchema": REPORT_SCHEMA,
        "locale": locale.code(),
        "profile": options.profile.code(),
        "format": options.format.code(),
        "maxHtmlBytes": options.max_html_bytes,
        "sections": sections,
        "items": items,
        "excluded": options.exclude.iter().collect::<Vec<_>>(),
        "brand": brand.summary(),
        "redaction": {
            "profile": options.profile.code(),
            "count": count_redactions(selected),
            "visualContent": "notRedacted",
        },
        "coverage": selected["coverage"]["notes"],
        "summary": selected["summary"],
        "attachmentsHash": selected["hashes"]["attachments"],
    });
    let material = json!({"report": selected, "manifest": manifest});
    let hash = crate::sha256_hex(&serde_json::to_vec(&material).unwrap_or_default());
    manifest["manifestHash"] = json!(hash);
    manifest
}

/// `EXPORT_CHANGED` when the preview the caller approved no longer matches.
pub fn check_report_expectation(
    manifest: &Value,
    expect: Option<&str>,
) -> Result<(), CommandError> {
    let actual = manifest["manifestHash"].as_str().unwrap_or("");
    match expect {
        Some(expected) if !expected.eq_ignore_ascii_case(actual) => Err(CommandError::new(
            "EXPORT_CHANGED",
            "The report changed since the preview (new evidence, files or options); preview again",
        )
        .with_details(json!({"expected": expected, "actual": actual}))),
        _ => Ok(()),
    }
}

/// Single HTML when it fits `max` (or was asked for and fits), ZIP otherwise.
pub fn resolve_report_format(
    requested: ReportFormat,
    html_bytes: u64,
    max: u64,
) -> Result<ReportFormat, CommandError> {
    match requested {
        ReportFormat::Zip => Ok(ReportFormat::Zip),
        _ if html_bytes <= max => Ok(ReportFormat::Html),
        ReportFormat::Auto => Ok(ReportFormat::Zip),
        ReportFormat::Html => Err(CommandError::new(
            "REPORT_TOO_LARGE",
            format!("the single-file report is {html_bytes} bytes, over maxHtmlBytes {max}; use format zip or auto"),
        )
        .with_details(json!({"bytes": html_bytes, "maxHtmlBytes": max}))),
    }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
