//! Spec 044-C (E06): inspectable diagnostics of a recorded session.
//!
//! Pure: the network waterfall (CEF start→end of every request, plus DNS/connection/TLS,
//! waiting and download phases when a `metrics` call recorded Resource Timing for it),
//! the correlation of steps with the requests they started and the console errors they
//! produced, the lab-metric series of the session (each `metrics`/`trace` call is one
//! sample: median, min and max) and the comparison of two runs. Nothing is guessed: a
//! phase or a metric without data says why (`reason`).

use serde_json::{Value, json};

/// Requests drawn on the waterfall (the table and the counts cover all of them).
pub const MAX_WATERFALL_ROWS: usize = 60;
/// Requests kept in the diagnostics (the network buffer holds 2 000).
pub const MAX_DIAGNOSTIC_REQUESTS: usize = 500;
/// Largest gap between a CEF request start and a Resource Timing entry of the same URL.
pub const RESOURCE_TIMING_MATCH_MS: f64 = 1_500.0;
/// Lab metrics compared between runs, in this order.
pub const LAB_METRICS: [(&str, &str); 10] = [
    ("ttfb", "ms"),
    ("fcp", "ms"),
    ("lcp", "ms"),
    ("cls", "score"),
    ("domContentLoaded", "ms"),
    ("load", "ms"),
    ("inp", "ms"),
    ("totalBlockingTime", "ms"),
    ("longTasks", "count"),
    ("layoutShifts", "count"),
];
/// Lab metrics that come from a `trace` (the rest from `metrics`).
const TRACE_METRICS: [&str; 3] = ["totalBlockingTime", "longTasks", "layoutShifts"];

/// Network phases drawn inside a waterfall bar, in time order.
pub const WATERFALL_PHASES: [&str; 3] = ["connection", "waiting", "download"];

fn f(value: &Value) -> Option<f64> {
    value.as_f64().filter(|v| v.is_finite())
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// Median of a non-empty sample (mean of the two middle values when even).
pub fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    Some(if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    } else {
        sorted[mid]
    })
}

/// Commands of the timeline: `(seq, op, status, startAtMs, durationMs, navigationId)`.
struct Command<'a> {
    seq: u64,
    op: &'a str,
    status: &'static str,
    at: u64,
    duration: u64,
    navigation: Option<u64>,
}

fn commands(timeline: &Value) -> Vec<Command<'_>> {
    let mut out: Vec<Command> = timeline["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["kind"] == "command")
        .map(|e| Command {
            seq: e["seq"].as_u64().unwrap_or(0),
            op: e["op"].as_str().unwrap_or(""),
            status: crate::command_status(e["ok"].as_bool(), e["code"].as_str()),
            at: e["atMs"].as_u64().unwrap_or(0),
            duration: e["durationMs"].as_u64().unwrap_or(0),
            navigation: e["navigationId"].as_u64(),
        })
        .collect();
    out.sort_by_key(|c| c.seq);
    out
}

/// The step a request belongs to: the command running when it started (`during`), else
/// the last command that started before it (`after`). Wall-clock times.
fn step_for_time(commands: &[Command], at_ms: u64) -> Option<(u64, &'static str)> {
    let latest = |during: bool| {
        commands
            .iter()
            .filter(|c| c.at > 0 && c.at <= at_ms && (!during || at_ms <= c.at + c.duration))
            .max_by_key(|c| (c.at, c.seq))
            .map(|c| c.seq)
    };
    latest(true)
        .map(|seq| (seq, "during"))
        .or_else(|| latest(false).map(|seq| (seq, "after")))
}

/// The step a console error belongs to: errors are harvested after each command, so it
/// is the last command recorded before it.
fn step_for_seq(commands: &[Command], seq: u64) -> Option<u64> {
    commands.iter().rev().find(|c| c.seq < seq).map(|c| c.seq)
}

/// Resource Timing entries of the latest `metrics` sample that has them.
fn resource_timing(timeline: &Value) -> (bool, Option<f64>, Vec<Value>) {
    let mut measured = false;
    let mut found: (Option<f64>, Vec<Value>) = (None, Vec::new());
    for entry in timeline["entries"].as_array().into_iter().flatten() {
        if entry["kind"] != "command" || entry["op"] != "metrics" {
            continue;
        }
        let data = &entry["data"];
        if let Some(entries) = data["resourceTiming"].as_array() {
            measured = true;
            found = (f(&data["timeOrigin"]), entries.clone());
        }
    }
    (measured, found.0, found.1)
}

/// Phases of one Resource Timing entry, relative to its own start, or the reason there
/// are none (`crossOriginNoTiming`: a cross-origin response without
/// `Timing-Allow-Origin` reports zeros).
fn rt_phases(entry: &Value) -> Result<Vec<Value>, &'static str> {
    let g = |k: &str| f(&entry[k]).unwrap_or(0.0);
    let start = g("startTime");
    let (request, response, end) = (g("requestStart"), g("responseStart"), g("responseEnd"));
    if request <= 0.0 || response <= 0.0 {
        return Err("crossOriginNoTiming");
    }
    let dns_start = g("domainLookupStart");
    let connect_end = g("connectEnd");
    let setup_start = if dns_start > 0.0 { dns_start } else { request };
    let setup_end = connect_end.max(setup_start).min(request);
    let mut phases = Vec::new();
    let mut push = |name: &str, from: f64, to: f64| {
        if to > from {
            phases.push(json!({
                "name": name,
                "startMs": round1((from - start).max(0.0)),
                "durationMs": round1(to - from),
            }));
        }
    };
    push("connection", setup_start, setup_end);
    push("waiting", request, response);
    push("download", response, end.max(response));
    Ok(phases)
}

/// Diagnostics of a session: waterfall, correlation and lab metrics.
pub fn build_diagnostics(timeline: &Value, network: Option<&Value>) -> Value {
    let origin = timeline["startedAt"].as_u64().unwrap_or(0);
    let commands = commands(timeline);
    let (measured, time_origin, timings) = resource_timing(timeline);
    let mut requests: Vec<Value> = Vec::new();
    let mut total_requests = 0usize;
    if let Some(network) = network {
        let mut records: Vec<&Value> = network["records"]
            .as_array()
            .into_iter()
            .flatten()
            .collect();
        records.sort_by_key(|r| {
            (
                r["startedAtMs"].as_u64().unwrap_or(0),
                r["id"].as_u64().unwrap_or(0),
            )
        });
        total_requests = records.len();
        let mut used = vec![false; timings.len()];
        for r in records.into_iter().take(MAX_DIAGNOSTIC_REQUESTS) {
            let started = r["startedAtMs"].as_u64().unwrap_or(0);
            let url = r["url"].as_str().unwrap_or("");
            let failed = r["status"].as_i64().is_some_and(|s| s >= 400) || !r["error"].is_null();
            let mut row = json!({
                "id": r["id"], "url": url, "method": r["method"], "type": r["resourceType"],
                "status": r["status"], "error": r["error"],
                "startMs": started.saturating_sub(origin),
                "durationMs": r["durationMs"],
                "complete": !r["durationMs"].is_null(),
                "failed": failed,
                "stepSeq": Value::Null, "link": Value::Null,
                "phases": Value::Null, "phasesReason": Value::Null,
            });
            if let Some((seq, link)) = step_for_time(&commands, started) {
                row["stepSeq"] = json!(seq);
                row["link"] = json!(link);
            }
            // Phases: the closest unused Resource Timing entry of the same URL.
            let best = time_origin.and_then(|origin_ms| {
                timings
                    .iter()
                    .enumerate()
                    .filter(|(i, t)| !used[*i] && t["name"] == url)
                    .map(|(i, t)| {
                        let at = origin_ms + f(&t["startTime"]).unwrap_or(0.0);
                        (i, (at - started as f64).abs())
                    })
                    .filter(|(_, gap)| *gap <= RESOURCE_TIMING_MATCH_MS)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i)
            });
            let reason = match best {
                Some(i) => {
                    used[i] = true;
                    match rt_phases(&timings[i]) {
                        Ok(phases) => {
                            row["phases"] = json!(phases);
                            row["phaseSource"] = json!("resource-timing");
                            None
                        }
                        Err(reason) => Some(reason),
                    }
                }
                None if !measured => Some("notMeasured"),
                None if r["resourceType"] == "main_frame" || r["resourceType"] == "sub_frame" => {
                    Some("navigationNotInResourceTiming")
                }
                None => Some("noResourceTiming"),
            };
            if let Some(reason) = reason {
                row["phasesReason"] = json!(reason);
            }
            requests.push(row);
        }
    }
    // Console errors and their step.
    let mut console = Vec::new();
    for entry in timeline["entries"].as_array().into_iter().flatten() {
        if entry["kind"] == "console" {
            let seq = entry["seq"].as_u64().unwrap_or(0);
            console.push(json!({"seq": seq, "stepSeq": step_for_seq(&commands, seq)}));
        }
    }
    // Per-step correlation: what each command started and produced.
    let correlation: Vec<Value> = commands
        .iter()
        .map(|c| {
            let ids: Vec<&Value> = requests
                .iter()
                .filter(|r| r["stepSeq"] == c.seq)
                .collect();
            json!({
                "seq": c.seq, "op": c.op, "status": c.status, "navigationId": c.navigation,
                "requests": ids.iter().map(|r| r["id"].clone()).collect::<Vec<_>>(),
                "failedRequests": ids.iter().filter(|r| r["failed"] == true).count(),
                "console": console.iter().filter(|e| e["stepSeq"] == c.seq).map(|e| e["seq"].clone()).collect::<Vec<_>>(),
            })
        })
        .filter(|row| {
            row["requests"].as_array().is_some_and(|a| !a.is_empty())
                || row["console"].as_array().is_some_and(|a| !a.is_empty())
                || row["status"] == "fail"
        })
        .collect();
    let with_phases = requests.iter().filter(|r| r["phases"].is_array()).count();
    json!({
        "available": network.is_some(),
        "waterfall": {
            "requests": requests,
            "total": total_requests,
            "drawn": total_requests.min(MAX_WATERFALL_ROWS),
            "withPhases": with_phases,
            "resourceTiming": measured,
        },
        "console": console,
        "correlation": correlation,
        "lab": lab_series(timeline),
    })
}

/// Lab metric series of a timeline: one sample per `metrics` (page metrics) or `trace`
/// stop (long tasks, blocking time, layout shifts).
pub fn lab_series(timeline: &Value) -> Value {
    let mut samples: Vec<(String, Option<f64>, Option<String>)> = Vec::new();
    let (mut metric_calls, mut trace_calls) = (0u64, 0u64);
    for entry in timeline["entries"].as_array().into_iter().flatten() {
        if entry["kind"] != "command" {
            continue;
        }
        let data = &entry["data"];
        match entry["op"].as_str() {
            Some("metrics") if data["metrics"].is_array() => {
                metric_calls += 1;
                for m in data["metrics"].as_array().into_iter().flatten() {
                    let value = if m["available"] == true && m["valid"] != false {
                        f(&m["value"])
                    } else {
                        None
                    };
                    samples.push((
                        m["name"].as_str().unwrap_or("").to_string(),
                        value,
                        m["reason"].as_str().map(str::to_string),
                    ));
                }
            }
            Some("trace") if data["summary"].is_object() => {
                trace_calls += 1;
                let s = &data["summary"];
                for (name, value) in [
                    ("totalBlockingTime", f(&s["totalBlockingTimeMs"])),
                    ("longTasks", f(&s["longTaskCount"])),
                    ("layoutShifts", f(&s["layoutShifts"])),
                ] {
                    samples.push((name.to_string(), value, None));
                }
            }
            _ => {}
        }
    }
    let metrics: Vec<Value> = LAB_METRICS
        .iter()
        .map(|(name, unit)| {
            let mine: Vec<&(String, Option<f64>, Option<String>)> =
                samples.iter().filter(|(n, _, _)| n == name).collect();
            let values: Vec<f64> = mine.iter().filter_map(|(_, v, _)| *v).collect();
            let calls = if TRACE_METRICS.contains(name) {
                trace_calls
            } else {
                metric_calls
            };
            let reason = if !values.is_empty() {
                None
            } else if calls == 0 {
                Some(
                    if TRACE_METRICS.contains(name) {
                        "noTrace"
                    } else {
                        "notMeasured"
                    }
                    .to_string(),
                )
            } else {
                Some(
                    mine.iter()
                        .rev()
                        .find_map(|(_, _, r)| r.clone())
                        .unwrap_or_else(|| "notReported".into()),
                )
            };
            let (min, max) = values
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(*v), hi.max(*v))
                });
            json!({
                "name": name, "unit": unit,
                "samples": values.len(),
                "values": values.iter().map(|v| round_metric(*v, unit)).collect::<Vec<_>>(),
                "median": median(&values).map(|m| round_metric(m, unit)),
                "min": (!values.is_empty()).then(|| round_metric(min, unit)),
                "max": (!values.is_empty()).then(|| round_metric(max, unit)),
                "available": !values.is_empty(),
                "reason": reason,
            })
        })
        .collect();
    json!({"metricsCalls": metric_calls, "traceCalls": trace_calls, "metrics": metrics, "lab": true})
}

fn round_metric(value: f64, unit: &str) -> f64 {
    if unit == "score" {
        (value * 10_000.0).round() / 10_000.0
    } else {
        round1(value)
    }
}

/// Compare the lab series of two runs (`base` → `change`): medians, the difference and,
/// when a side has no data, the reason. `conditions` of both runs are compared too: a
/// comparison under different conditions says so (`conditionsDiffer`).
pub fn compare_runs(base: &Value, change: &Value) -> Value {
    let lab = |run: &Value, name: &str| -> Value {
        run["lab"]["metrics"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|m| m["name"] == name)
            .cloned()
            .unwrap_or(json!({"available": false, "samples": 0, "reason": "notMeasured"}))
    };
    let mut rows = Vec::new();
    let mut partial = 0usize;
    for (name, unit) in LAB_METRICS {
        let (b, c) = (lab(base, name), lab(change, name));
        let (bm, cm) = (f(&b["median"]), f(&c["median"]));
        let mut row = json!({
            "name": name, "unit": unit,
            "base": {"median": b["median"], "samples": b["samples"], "min": b["min"], "max": b["max"]},
            "change": {"median": c["median"], "samples": c["samples"], "min": c["min"], "max": c["max"]},
            "delta": Value::Null, "deltaPct": Value::Null, "status": "partial",
            "reason": Value::Null,
        });
        match (bm, cm) {
            (Some(bm), Some(cm)) => {
                row["delta"] = json!(round_metric(cm - bm, unit));
                if bm != 0.0 {
                    row["deltaPct"] = json!(round1((cm - bm) / bm.abs() * 100.0));
                }
                row["status"] = json!("compared");
            }
            _ => {
                partial += 1;
                let (side, missing) = if bm.is_none() {
                    ("base", &b)
                } else {
                    ("change", &c)
                };
                row["reason"] = json!(missing["reason"].as_str().unwrap_or("notMeasured"));
                row["missing"] = json!(if bm.is_none() && cm.is_none() {
                    "both"
                } else {
                    side
                });
            }
        }
        rows.push(row);
    }
    let mut differ = Vec::new();
    for key in ["viewport", "network", "cpuThrottling", "emulation"] {
        let (b, c) = (&base["conditions"][key], &change["conditions"][key]);
        if !base["conditions"].is_null() && !change["conditions"].is_null() && b != c {
            differ.push(key);
        }
    }
    json!({
        "base": {"runId": base["runId"], "metricsCalls": base["lab"]["metricsCalls"], "traceCalls": base["lab"]["traceCalls"]},
        "change": {"runId": change["runId"], "metricsCalls": change["lab"]["metricsCalls"], "traceCalls": change["lab"]["traceCalls"]},
        "metrics": rows,
        "partial": partial,
        "conditionsKnown": !base["conditions"].is_null() && !change["conditions"].is_null(),
        "conditionsDiffer": differ,
        "lab": true,
    })
}

/// What `evidence export` keeps next to the timeline so a later run can compare against
/// it (`diagnostics.json`, `nautaz.diagnostics/v1`).
pub const DIAGNOSTICS_SCHEMA: &str = "nautaz.diagnostics/v1";
pub fn diagnostics_document(report: &Value) -> Value {
    json!({
        "schema": DIAGNOSTICS_SCHEMA,
        "runId": report["runId"],
        "conditions": report["conditions"],
        "lab": report["diagnostics"]["lab"],
    })
}

/// A base run read back from disk: `diagnostics.json`, or a bare `timeline.json` of an
/// older export (its conditions are unknown then).
pub fn comparison_side(document: &Value) -> Value {
    if document["schema"] == DIAGNOSTICS_SCHEMA {
        return document.clone();
    }
    json!({
        "runId": document["session"],
        "conditions": Value::Null,
        "lab": lab_series(document),
    })
}

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod tests;
