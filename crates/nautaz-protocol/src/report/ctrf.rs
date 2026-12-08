//! Spec 044-A: CTRF 0.3.0 JSON (`ctrf-report.json`) from the same report view as the HTML.
//!
//! CTRF is strict: only its own keys at each level. Everything Nautaz-specific (frames,
//! navigation ids, findings, coverage, viewport/DPR, emulation, redaction, branding) goes
//! under `extra` with `nautaz.`-prefixed keys. [`validate_ctrf`] is a minimal in-repo
//! checker of those rules (no JSON-schema crate).

use super::super::*;

use serde_json::{Map, Value, json};

pub const CTRF_SPEC_VERSION: &str = "0.3.0";
pub const CTRF_FILE_NAME: &str = "ctrf-report.json";

/// Where CTRF attachment paths point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CtrfAssets {
    /// Single HTML file: the anchor of the inline image (`index.html#att-<id>`).
    SingleFile,
    /// ZIP: the relative file (`data/<id>.png`).
    Zip,
}

/// Relative path of an attachment inside the ZIP.
pub fn report_asset_path(id: &str, content_type: &str) -> String {
    let ext = match content_type {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => "bin",
    };
    format!("data/{id}.{ext}")
}

/// Deterministic report id: UUIDv5 (URL namespace) of `urn:nautaz:run:<runId>`.
pub fn report_uuid(run_id: &str) -> String {
    uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_URL,
        format!("urn:nautaz:run:{run_id}").as_bytes(),
    )
    .to_string()
}

fn attachment_ref(selected: &Value, id: &str, assets: CtrfAssets) -> Option<Value> {
    let attachment = selected["attachments"]
        .as_array()?
        .iter()
        .find(|a| a["id"] == id)?;
    let content_type = attachment["contentType"]
        .as_str()
        .unwrap_or("application/octet-stream");
    let path = match assets {
        CtrfAssets::SingleFile => format!("index.html#att-{id}"),
        CtrfAssets::Zip => report_asset_path(id, content_type),
    };
    Some(json!({"name": id, "contentType": content_type, "path": path}))
}

/// The CTRF document of a selected (redacted) report.
pub fn ctrf_report(
    selected: &Value,
    brand: &ResolvedBrand,
    assets: CtrfAssets,
    redactions: u64,
) -> Value {
    let env = &selected["environment"];
    let version = env["product"]["version"].as_str().unwrap_or("");
    let chromium = env["engine"]["chromium"].as_str();
    let browser = chromium.map(|v| format!("chromium {v}"));
    let started = selected["time"]["startedAtMs"].as_u64().unwrap_or(0);
    let stop = started + selected["time"]["durationMs"].as_u64().unwrap_or(0);
    let mut tests = Vec::new();
    let steps = selected["steps"].as_array().cloned().unwrap_or_default();
    for test in selected["tests"].as_array().into_iter().flatten() {
        let raw = test["status"].as_str().unwrap_or("");
        let kind = test["kind"].as_str().unwrap_or("");
        let mut extra = Map::new();
        extra.insert("nautaz.kind".into(), json!(kind));
        extra.insert("nautaz.id".into(), test["id"].clone());
        let mut entry = json!({
            "name": test["name"],
            "status": ctrf_status(raw),
            "duration": test["durationMs"].as_u64().unwrap_or(0),
            "rawStatus": raw,
            "flaky": test["flaky"] == true,
        });
        // Spec 044-C: a retried scenario keeps how many attempts failed before.
        if let Some(retries) = test["retries"].as_u64().filter(|r| *r > 0) {
            entry["retries"] = json!(retries);
        }
        if let Some(browser) = &browser {
            entry["browser"] = json!(browser);
        }
        let mut attachments = Vec::new();
        match kind {
            "session" => {
                entry["steps"] = json!(steps
                    .iter()
                    .map(|s| json!({"name": s["op"], "status": ctrf_status(s["status"].as_str().unwrap_or(""))}))
                    .collect::<Vec<_>>());
                for step in &steps {
                    if let Some(id) = step["frame"].as_str() {
                        attachments.extend(attachment_ref(selected, id, assets));
                    }
                }
                extra.insert("nautaz.spaces".into(), selected["spaces"].clone());
            }
            "assertion" => {
                let seq = test["seq"].as_u64().unwrap_or(0);
                if let Some(a) = selected["assertions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|a| a["seq"].as_u64() == Some(seq))
                {
                    if let Some(reason) = a["reason"].as_str() {
                        entry["message"] = json!(reason);
                    }
                    for kind in ["baseline", "actual", "diff"] {
                        if let Some(id) = a["attachments"][kind].as_str() {
                            attachments.extend(attachment_ref(selected, id, assets));
                        }
                    }
                    extra.insert("nautaz.seq".into(), json!(seq));
                    extra.insert("nautaz.navigationId".into(), a["navigationId"].clone());
                    extra.insert(
                        "nautaz.assertion".into(),
                        json!({"kind": a["kind"], "expected": a["expected"], "actual": a["actual"]}),
                    );
                }
            }
            "finding" => {
                let id = test["id"]
                    .as_str()
                    .unwrap_or("")
                    .trim_start_matches("finding-");
                if let Some(f) = selected["findings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|f| f["findingId"] == id)
                {
                    entry["tags"] = f["tags"].clone();
                    entry["message"] = f["nodes"][0]["failureSummary"].clone();
                    extra.insert(
                        "nautaz.finding".into(),
                        json!({
                            "ruleId": f["ruleId"], "impact": f["impact"], "tags": f["tags"],
                            "help": f["help"], "helpUrl": f["helpUrl"], "nodes": f["nodes"],
                            "wcagVersion": f["wcagVersion"], "successCriteria": f["successCriteria"],
                            "fingerprint": f["fingerprint"], "viewport": f["viewport"],
                            "spaceId": f["spaceId"], "navigationId": f["navigationId"],
                        }),
                    );
                }
            }
            "scenario" => {
                let index = test["id"]
                    .as_str()
                    .and_then(|id| id.strip_prefix("scenario-"))
                    .and_then(|n| n.parse::<usize>().ok());
                if let Some(s) = index.and_then(|i| selected["scenarios"].get(i)) {
                    // Spec 044-C: the failed attempts of a retried scenario.
                    if s["retries"].as_array().is_some_and(|r| !r.is_empty()) {
                        extra.insert("nautaz.attempts".into(), s["retries"].clone());
                    }
                    entry["tags"] = s["tags"].clone();
                    entry["steps"] = json!(s["steps"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|step| json!({
                            "name": format!("{} {}", step["keyword"].as_str().unwrap_or("").trim_end(), step["text"].as_str().unwrap_or("")),
                            "status": ctrf_status(step["status"].as_str().unwrap_or("")),
                        }))
                        .collect::<Vec<_>>());
                }
            }
            _ => {}
        }
        if !attachments.is_empty() {
            entry["attachments"] = json!(attachments);
        }
        entry["extra"] = Value::Object(extra);
        tests.push(entry);
    }
    let count = |status: &str| tests.iter().filter(|t| t["status"] == status).count();
    let summary = json!({
        "tests": tests.len(),
        "passed": count("passed"),
        "failed": count("failed"),
        "skipped": count("skipped"),
        "pending": count("pending"),
        "other": count("other"),
        "flaky": tests.iter().filter(|t| t["flaky"] == true).count(),
        "start": started,
        "stop": stop,
    });
    let mut environment = Map::new();
    if let Some(platform) = env["os"]["platform"].as_str() {
        environment.insert("osPlatform".into(), json!(platform));
    }
    if let Some(release) = env["os"]["release"].as_str() {
        environment.insert("osRelease".into(), json!(release));
    }
    json!({
        "reportFormat": "CTRF",
        "specVersion": CTRF_SPEC_VERSION,
        "reportId": report_uuid(selected["runId"].as_str().unwrap_or("")),
        "timestamp": rfc3339_utc(stop),
        "generatedBy": format!("Nautaz Browser {version}"),
        "results": {
            "tool": {"name": "nautaz", "version": version},
            "summary": summary,
            "tests": tests,
            "environment": environment,
        },
        "extra": {
            "nautaz.report": {"schema": selected["schema"], "runId": selected["runId"], "profile": selected["profile"]},
            "nautaz.engine": env["engine"],
            "nautaz.conditions": selected["conditions"],
            "nautaz.coverage": selected["coverage"]["notes"],
            "nautaz.redaction": {"count": redactions, "profile": selected["profile"]},
            "nautaz.branding": {"custom": brand.custom, "warnings": brand.warnings},
            "nautaz.attachmentsHash": selected["hashes"]["attachments"],
        },
    })
}

fn check_keys(value: &Value, at: &str, allowed: &[&str], required: &[&str]) -> Result<(), String> {
    let map = value
        .as_object()
        .ok_or_else(|| format!("{at} must be an object"))?;
    for key in map.keys() {
        if key.starts_with("ctrf.") {
            return Err(format!("{at}.{key}: keys starting with ctrf. are reserved"));
        }
        if !allowed.contains(&key.as_str()) {
            return Err(format!(
                "{at}.{key} is not a CTRF field (use extra with nautaz. keys)"
            ));
        }
    }
    for key in required {
        if !map.contains_key(*key) {
            return Err(format!("{at}.{key} is required"));
        }
    }
    if let Some(extra) = map.get("extra") {
        let extra = extra
            .as_object()
            .ok_or_else(|| format!("{at}.extra must be an object"))?;
        if let Some(key) = extra.keys().find(|k| !k.starts_with("nautaz.")) {
            return Err(format!("{at}.extra.{key} must be prefixed nautaz."));
        }
    }
    Ok(())
}

const CTRF_STATUSES: [&str; 5] = ["passed", "failed", "skipped", "pending", "other"];

/// Minimal checker of the CTRF 0.3.0 rules this exporter relies on.
pub fn validate_ctrf(doc: &Value) -> Result<(), String> {
    check_keys(
        doc,
        "",
        &[
            "reportFormat",
            "specVersion",
            "reportId",
            "timestamp",
            "generatedBy",
            "results",
            "extra",
        ],
        &["reportFormat", "specVersion", "results"],
    )?;
    if doc["reportFormat"] != "CTRF" || doc["specVersion"] != CTRF_SPEC_VERSION {
        return Err("reportFormat must be CTRF and specVersion 0.3.0".into());
    }
    let results = &doc["results"];
    check_keys(
        results,
        "results",
        &["tool", "summary", "tests", "environment", "extra"],
        &["tool", "summary", "tests"],
    )?;
    check_keys(
        &results["tool"],
        "results.tool",
        &["name", "version", "extra"],
        &["name"],
    )?;
    check_keys(
        &results["summary"],
        "results.summary",
        &[
            "tests", "passed", "failed", "skipped", "pending", "other", "flaky", "suites", "start",
            "stop", "duration", "extra",
        ],
        &[
            "tests", "passed", "failed", "skipped", "pending", "other", "start", "stop",
        ],
    )?;
    for key in [
        "tests", "passed", "failed", "skipped", "pending", "other", "start", "stop",
    ] {
        if !results["summary"][key].is_u64() {
            return Err(format!("results.summary.{key} must be an integer"));
        }
    }
    if let Some(environment) = results.get("environment") {
        check_keys(
            environment,
            "results.environment",
            &[
                "reportName",
                "appName",
                "appVersion",
                "buildId",
                "buildName",
                "buildNumber",
                "buildUrl",
                "repositoryName",
                "repositoryUrl",
                "commit",
                "branchName",
                "osPlatform",
                "osRelease",
                "osVersion",
                "testEnvironment",
                "extra",
            ],
            &[],
        )?;
    }
    let tests = results["tests"]
        .as_array()
        .ok_or("results.tests must be an array")?;
    for (i, test) in tests.iter().enumerate() {
        let at = format!("results.tests[{i}]");
        check_keys(
            test,
            &at,
            &[
                "name",
                "status",
                "duration",
                "start",
                "stop",
                "suite",
                "message",
                "trace",
                "snippet",
                "ai",
                "line",
                "rawStatus",
                "tags",
                "type",
                "filePath",
                "retries",
                "flaky",
                "stdout",
                "stderr",
                "threadId",
                "browser",
                "device",
                "screenshot",
                "attachments",
                "parameters",
                "steps",
                "insights",
                "extra",
            ],
            &["name", "status", "duration"],
        )?;
        if !CTRF_STATUSES.contains(&test["status"].as_str().unwrap_or("")) {
            return Err(format!("{at}.status must be one of {CTRF_STATUSES:?}"));
        }
        if !test["duration"].is_u64() || !test["name"].is_string() {
            return Err(format!("{at}: name is a string and duration an integer"));
        }
        for (j, step) in test["steps"].as_array().into_iter().flatten().enumerate() {
            check_keys(
                step,
                &format!("{at}.steps[{j}]"),
                &["name", "status", "extra"],
                &["name", "status"],
            )?;
        }
        for (j, a) in test["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            check_keys(
                a,
                &format!("{at}.attachments[{j}]"),
                &["name", "contentType", "path", "extra"],
                &["name", "contentType", "path"],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "ctrf_tests.rs"]
mod tests;
