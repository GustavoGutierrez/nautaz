use super::*;
use serde_json::json;

const T0: u64 = 1_796_724_903_000;

fn metric(name: &str, value: Option<f64>, reason: Option<&str>) -> Value {
    json!({"name": name, "value": value, "unit": "ms", "available": value.is_some(),
           "valid": value.is_some(), "reason": reason})
}

fn metrics_entry(seq: u64, lcp: f64, timings: Value) -> Value {
    json!({"seq": seq, "tMs": seq * 100, "atMs": T0 + seq * 100, "kind": "command", "op": "metrics",
           "args": {}, "ok": true, "code": "OK", "durationMs": 300, "navigationId": 1,
           "data": {"metrics": [metric("ttfb", Some(12.0), None), metric("lcp", Some(lcp), None),
                                metric("inp", None, Some("no interaction"))],
                    "timeOrigin": T0 as f64, "resourceTiming": timings}})
}

/// A session: navigate (0–400 ms) that loads a slow script, click (1000–1050 ms) that logs
/// a JS error, then a metrics call with Resource Timing for the script.
fn timeline() -> Value {
    json!({
        "session": "run-a", "startedAt": T0, "space": "s1",
        "entries": [
            {"seq": 1, "tMs": 0, "atMs": T0, "kind": "command", "op": "navigate", "args": {},
             "ok": true, "code": "OK", "durationMs": 400, "navigationId": 1},
            {"seq": 2, "tMs": 1000, "atMs": T0 + 1000, "kind": "command", "op": "click", "args": {},
             "ok": true, "code": "OK", "durationMs": 50, "navigationId": 1},
            {"seq": 3, "tMs": 1060, "atMs": 0, "kind": "console",
             "data": {"level": "error", "message": "TypeError: boom"}},
            metrics_entry(4, 900.0, json!([
                {"name": "http://127.0.0.1:8765/slow.js", "startTime": 30.0, "domainLookupStart": 31.0,
                 "connectStart": 31.0, "connectEnd": 35.0, "requestStart": 36.0, "responseStart": 836.0,
                 "responseEnd": 840.0, "duration": 810.0},
                {"name": "http://cdn.test/font.woff2", "startTime": 60.0, "requestStart": 0.0,
                 "responseStart": 0.0, "responseEnd": 90.0, "duration": 30.0}
            ]))
        ]
    })
}

fn network() -> Value {
    json!({"records": [
        {"id": 1, "url": "http://127.0.0.1:8765/slow", "method": "GET", "resourceType": "main_frame",
         "status": 200, "error": null, "startedAtMs": T0 + 5, "durationMs": 20},
        {"id": 2, "url": "http://127.0.0.1:8765/slow.js", "method": "GET", "resourceType": "script",
         "status": 200, "error": null, "startedAtMs": T0 + 31, "durationMs": 812},
        {"id": 3, "url": "http://cdn.test/font.woff2", "method": "GET", "resourceType": "font",
         "status": 200, "error": null, "startedAtMs": T0 + 61, "durationMs": 30},
        {"id": 4, "url": "http://127.0.0.1:8765/api/missing", "method": "GET", "resourceType": "xhr",
         "status": 404, "error": null, "startedAtMs": T0 + 1010, "durationMs": 3},
        {"id": 5, "url": "http://127.0.0.1:8765/late.png", "method": "GET", "resourceType": "image",
         "status": null, "error": null, "startedAtMs": T0 + 1500, "durationMs": null}
    ]})
}

fn request(d: &Value, id: u64) -> Value {
    d["waterfall"]["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .cloned()
        .unwrap()
}

#[test]
fn e06_requests_link_to_the_step_running_when_they_started_or_the_one_before() {
    let d = build_diagnostics(&timeline(), Some(&network()));
    assert_eq!(request(&d, 2)["stepSeq"], 1);
    assert_eq!(request(&d, 2)["link"], "during");
    assert_eq!(request(&d, 4)["stepSeq"], 2);
    assert_eq!(request(&d, 4)["failed"], true);
    // Started after the click ended and before the metrics call: «after» the click.
    assert_eq!(request(&d, 5)["stepSeq"], 2);
    assert_eq!(request(&d, 5)["link"], "after");
    assert_eq!(request(&d, 5)["complete"], false);
    assert_eq!(request(&d, 2)["startMs"], 31);
}

#[test]
fn e06_console_errors_link_to_the_step_before_them_and_steps_list_both() {
    let d = build_diagnostics(&timeline(), Some(&network()));
    assert_eq!(d["console"][0]["stepSeq"], 2);
    let click = d["correlation"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["seq"] == 2)
        .unwrap();
    assert_eq!(click["requests"], json!([4, 5]));
    assert_eq!(click["failedRequests"], 1);
    assert_eq!(click["console"], json!([3]));
}

#[test]
fn e06_phases_come_from_resource_timing_and_say_why_when_missing() {
    let d = build_diagnostics(&timeline(), Some(&network()));
    let script = request(&d, 2);
    assert_eq!(script["phaseSource"], "resource-timing");
    assert_eq!(
        script["phases"],
        json!([
            {"name": "connection", "startMs": 1.0, "durationMs": 4.0},
            {"name": "waiting", "startMs": 6.0, "durationMs": 800.0},
            {"name": "download", "startMs": 806.0, "durationMs": 4.0}
        ])
    );
    // Cross-origin without Timing-Allow-Origin: zeros, so no phases (the expected partial case).
    assert!(request(&d, 3)["phases"].is_null());
    assert_eq!(request(&d, 3)["phasesReason"], "crossOriginNoTiming");
    assert_eq!(
        request(&d, 1)["phasesReason"],
        "navigationNotInResourceTiming"
    );
    assert_eq!(request(&d, 4)["phasesReason"], "noResourceTiming");
    assert_eq!(d["waterfall"]["withPhases"], 1);
    assert_eq!(d["waterfall"]["resourceTiming"], true);
}

#[test]
fn e06_without_a_metrics_call_phases_are_not_measured() {
    let mut t = timeline();
    t["entries"].as_array_mut().unwrap().pop();
    let d = build_diagnostics(&t, Some(&network()));
    assert_eq!(request(&d, 2)["phasesReason"], "notMeasured");
    assert_eq!(d["lab"]["metrics"][0]["reason"], "notMeasured");
    let none = build_diagnostics(&t, None);
    assert_eq!(none["available"], false);
    assert_eq!(none["waterfall"]["requests"], json!([]));
}

#[test]
fn e06_lab_series_has_median_min_max_and_reasons() {
    let mut t = timeline();
    let entries = t["entries"].as_array_mut().unwrap();
    entries.push(metrics_entry(5, 1000.0, json!([])));
    entries.push(metrics_entry(6, 2000.0, json!([])));
    let lab = lab_series(&t);
    assert_eq!(lab["metricsCalls"], 3);
    let lcp = &lab["metrics"][2];
    assert_eq!(lcp["name"], "lcp");
    assert_eq!(lcp["samples"], 3);
    assert_eq!(lcp["median"], 1000.0);
    assert_eq!(lcp["min"], 900.0);
    assert_eq!(lcp["max"], 2000.0);
    let inp = lab["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "inp")
        .unwrap();
    assert_eq!(inp["available"], false);
    assert_eq!(inp["reason"], "no interaction");
    let tbt = lab["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "totalBlockingTime")
        .unwrap();
    assert_eq!(tbt["reason"], "noTrace");
    assert_eq!(median(&[3.0, 1.0, 2.0, 10.0]), Some(2.5));
    assert_eq!(median(&[]), None);
}

#[test]
fn e06_trace_stops_feed_blocking_time_and_long_tasks() {
    let mut t = timeline();
    t["entries"].as_array_mut().unwrap().push(json!({
        "seq": 7, "tMs": 2000, "atMs": T0 + 2000, "kind": "command", "op": "trace", "ok": true,
        "code": "OK", "durationMs": 10,
        "data": {"summary": {"longTaskCount": 2, "totalBlockingTimeMs": 140.0, "layoutShifts": 1}}
    }));
    let lab = lab_series(&t);
    assert_eq!(lab["traceCalls"], 1);
    let get = |n: &str| {
        lab["metrics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == n)
            .unwrap()
            .clone()
    };
    assert_eq!(get("totalBlockingTime")["median"], 140.0);
    assert_eq!(get("longTasks")["median"], 2.0);
}

#[test]
fn e06_comparison_gives_deltas_and_marks_partial_metrics() {
    let base = json!({"runId": "a", "conditions": {"viewport": {"width": 1280}},
                      "lab": lab_series(&timeline())});
    let mut slow = timeline();
    slow["entries"][3] = metrics_entry(4, 1500.0, json!([]));
    let change = json!({"runId": "b", "conditions": {"viewport": {"width": 1280}},
                        "lab": lab_series(&slow)});
    let cmp = compare_runs(&base, &change);
    let lcp = cmp["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "lcp")
        .unwrap();
    assert_eq!(lcp["status"], "compared");
    assert_eq!(lcp["delta"], 600.0);
    assert_eq!(lcp["deltaPct"], 66.7);
    let inp = cmp["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "inp")
        .unwrap();
    assert_eq!(inp["status"], "partial");
    assert_eq!(inp["missing"], "both");
    assert_eq!(inp["reason"], "no interaction");
    assert!(cmp["partial"].as_u64().unwrap() >= 1);
    assert_eq!(cmp["conditionsDiffer"], json!([]));
    assert_eq!(cmp["conditionsKnown"], true);
    let mut other = change.clone();
    other["conditions"]["viewport"]["width"] = json!(390);
    assert_eq!(
        compare_runs(&base, &other)["conditionsDiffer"],
        json!(["viewport"])
    );
}

#[test]
fn e06_an_old_timeline_compares_with_unknown_conditions() {
    let side = comparison_side(&timeline());
    assert_eq!(side["runId"], "run-a");
    assert!(side["conditions"].is_null());
    let doc = json!({"schema": DIAGNOSTICS_SCHEMA, "runId": "x", "conditions": {}, "lab": {}});
    assert_eq!(comparison_side(&doc), doc);
    let cmp = compare_runs(&side, &side);
    assert_eq!(cmp["conditionsKnown"], false);
}

#[test]
fn e06_evidence_keeps_metrics_samples_timings_and_trace_summaries_bounded() {
    let result = json!({
        "scope": "all", "lab": true,
        "metrics": [{"name": "lcp", "value": 900.0, "unit": "ms", "source": "x", "window": "page",
                     "available": true, "valid": true}],
        "resources": {"timeOrigin": 1.0e12, "entries": (0..250).map(|i| json!({
            "name": format!("http://a.test/{i}"), "startTime": i, "requestStart": 1.0,
            "responseStart": 2.0, "responseEnd": 3.0, "transferSize": 10, "initiatorType": "img"
        })).collect::<Vec<_>>()}
    });
    let data = crate::evidence_result_data("metrics", &result).unwrap();
    assert_eq!(data["metrics"][0]["name"], "lcp");
    assert!(data["metrics"][0].get("source").is_none());
    assert_eq!(
        data["resourceTiming"].as_array().unwrap().len(),
        crate::MAX_EVIDENCE_RESOURCE_TIMINGS
    );
    assert!(data["resourceTiming"][0].get("transferSize").is_none());
    assert_eq!(data["timeOrigin"], 1.0e12);
    // The sample feeds the lab series directly.
    let t = json!({"entries": [{"seq": 1, "kind": "command", "op": "metrics", "data": data}]});
    assert_eq!(lab_series(&t)["metrics"][2]["median"], 900.0);
    let trace = json!({"durationMs": 1200, "truncated": false, "path": "/tmp/x.json",
                       "summary": {"longTaskCount": 1, "totalBlockingTimeMs": 30.0, "layoutShifts": 0,
                                   "longTasks": [{"startMs": 1, "durationMs": 80, "url": "http://a.test/x.js"}]}});
    let kept = crate::evidence_result_data("trace", &trace).unwrap();
    assert_eq!(kept["summary"]["longTaskCount"], 1);
    assert!(kept.get("path").is_none());
    assert!(kept["summary"].get("longTasks").is_none());
    assert!(crate::evidence_result_data("trace", &json!({"state": "recording"})).is_none());
}
