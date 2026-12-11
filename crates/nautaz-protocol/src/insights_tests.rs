//! Spec 051 (I01–I06): tests of the performance insights (attribution, rules, crux block,
//! before/after verdicts and the query).

use super::*;
use serde_json::{Value, json};

fn input(value: Value) -> InsightsInput {
    serde_json::from_value(value).unwrap()
}

fn hero() -> Value {
    json!({"ref": "r5", "role": "img", "name": "Hero", "selector": "img.hero"})
}

fn lcp_input(lcp_ms: f64, resource: Option<Value>, url: Option<&str>) -> InsightsInput {
    input(json!({
        "url": "https://shop.test/",
        "navigation": {"responseStart": 300.0},
        "lcp": {"startTime": lcp_ms, "url": url, "element": hero()},
        "resources": resource.into_iter().collect::<Vec<_>>(),
    }))
}

fn phases_sum(phases: &LcpPhases) -> f64 {
    phases.ttfb_ms + phases.load_delay_ms + phases.load_time_ms + phases.render_delay_ms
}

// ---------- I01 ----------

#[test]
fn i01_lcp_phases_sum_to_lcp() {
    let resource = json!({
        "name": "https://shop.test/hero.jpg", "startTime": 350.0, "requestStart": 400.0,
        "responseStart": 900.0, "responseEnd": 2100.0, "transferSize": 500000,
        "decodedBodySize": 499000, "initiatorType": "img"
    });
    let data = lcp_input(2600.0, Some(resource), Some("https://shop.test/hero.jpg"));
    let lcp = lcp_attribution(&data).unwrap();
    assert_eq!(lcp.kind, LcpKind::Image);
    assert_eq!(lcp.phases.ttfb_ms, 300.0);
    assert_eq!(lcp.phases.load_delay_ms, 100.0);
    assert_eq!(lcp.phases.load_time_ms, 1700.0);
    assert_eq!(lcp.phases.render_delay_ms, 500.0);
    assert!((phases_sum(&lcp.phases) - 2600.0).abs() <= 1.0);
    assert_eq!(
        lcp.element.as_ref().unwrap().reference.as_deref(),
        Some("r5")
    );
    assert_eq!(lcp.url.as_deref(), Some("https://shop.test/hero.jpg"));
    assert!(!lcp.cached);
    assert_eq!(lcp.dominant_phase(), "loadTime");
    let json = serde_json::to_value(&lcp).unwrap();
    assert_eq!(json["element"]["ref"], "r5");
    assert_eq!(json["phases"]["loadTimeMs"], 1700.0);
}

#[test]
fn i01_cached_image_still_sums_and_is_marked() {
    let resource = json!({
        "name": "https://shop.test/hero.jpg", "startTime": 350.0, "requestStart": 351.0,
        "responseStart": 355.0, "responseEnd": 360.0, "transferSize": 0,
        "decodedBodySize": 499000, "initiatorType": "img"
    });
    let data = lcp_input(800.0, Some(resource), Some("https://shop.test/hero.jpg"));
    let lcp = lcp_attribution(&data).unwrap();
    assert!(lcp.cached);
    assert!((phases_sum(&lcp.phases) - 800.0).abs() <= 1.0);
    assert_eq!(lcp.phases.load_time_ms, 9.0);
}

#[test]
fn i01_text_lcp_has_no_resource_phases() {
    let data = lcp_input(1200.0, None, None);
    let lcp = lcp_attribution(&data).unwrap();
    assert_eq!(lcp.kind, LcpKind::Text);
    assert_eq!(
        (lcp.phases.load_delay_ms, lcp.phases.load_time_ms),
        (0.0, 0.0)
    );
    assert_eq!(lcp.phases.render_delay_ms, 900.0);
    assert!((phases_sum(&lcp.phases) - 1200.0).abs() <= 1.0);
}

#[test]
fn i01_image_without_resource_timing_and_clamped_phases() {
    // The image is not in Resource Timing (memory cache): phases as text, with a note.
    let data = lcp_input(1000.0, None, Some("https://shop.test/hero.jpg"));
    let lcp = lcp_attribution(&data).unwrap();
    assert_eq!(lcp.kind, LcpKind::Image);
    assert_eq!(lcp.note.as_deref(), Some("notInResourceTiming"));
    assert!((phases_sum(&lcp.phases) - 1000.0).abs() <= 1.0);
    // Timings out of order never give negative phases and still sum to LCP.
    let resource = json!({"name": "https://shop.test/hero.jpg", "startTime": 100.0,
        "responseEnd": 5000.0, "initiatorType": "img"});
    let data = lcp_input(900.0, Some(resource), Some("https://shop.test/hero.jpg"));
    let lcp = lcp_attribution(&data).unwrap();
    for phase in [
        lcp.phases.ttfb_ms,
        lcp.phases.load_delay_ms,
        lcp.phases.load_time_ms,
        lcp.phases.render_delay_ms,
    ] {
        assert!(phase >= 0.0);
    }
    assert!((phases_sum(&lcp.phases) - 900.0).abs() <= 1.0);
    // No LCP entry: unavailable with a reason.
    let none = input(json!({"url": "https://shop.test/"}));
    assert_eq!(lcp_attribution(&none).unwrap_err(), "no LCP entry");
}

// ---------- I02 ----------

fn shift(start: f64, value: f64, recent: bool, sources: Value) -> Value {
    json!({"startTime": start, "value": value, "hadRecentInput": recent, "sources": sources})
}

fn main_source(dy: f64) -> Value {
    json!({"element": {"ref": "r2", "selector": "main", "role": "main"},
        "previousRect": {"x": 0, "y": 0, "width": 800, "height": 400},
        "currentRect": {"x": 0, "y": dy, "width": 800, "height": 400}})
}

#[test]
fn i02_cls_is_summed_per_element_without_recent_input() {
    let footer = json!({"element": {"ref": "r9", "selector": "footer"},
        "previousRect": {"x": 0, "y": 500, "width": 800, "height": 100},
        "currentRect": {"x": 0, "y": 540, "width": 800, "height": 100}});
    let data = input(json!({
        "url": "https://shop.test/",
        "layoutShifts": [
            shift(1000.0, 0.15, false, json!([main_source(100.0)])),
            shift(1200.0, 0.05, true, json!([main_source(150.0)])),
            shift(1500.0, 0.04, false, json!([main_source(140.0), footer])),
        ]
    }));
    let cls = cls_attribution(&data);
    assert!((cls.value - 0.19).abs() < 1e-9);
    assert_eq!(cls.elements[0].element.selector.as_deref(), Some("main"));
    assert!((cls.elements[0].score - 0.182).abs() < 1e-9);
    assert_eq!(cls.elements[0].shifts, 2);
    assert_eq!(cls.elements[0].element.reference.as_deref(), Some("r2"));
    assert!((cls.elements[1].score - 0.008).abs() < 1e-9);
    assert_eq!(cls.shift_count, 2);
}

#[test]
fn i02_cls_uses_the_largest_session_window() {
    // Two windows more than 1 s apart: the CLS is the larger one, not the sum.
    let data = input(json!({
        "url": "https://shop.test/",
        "layoutShifts": [
            shift(1000.0, 0.1, false, json!([main_source(10.0)])),
            shift(4000.0, 0.05, false, json!([main_source(20.0)])),
            shift(4300.0, 0.06, false, json!([main_source(30.0)])),
        ]
    }));
    let cls = cls_attribution(&data);
    assert!((cls.value - 0.11).abs() < 1e-9);
    assert!((cls.elements[0].score - 0.21).abs() < 1e-9);
    // Shifts without sources are counted in the value but attributed to no element.
    let data = input(
        json!({"url": "https://shop.test/", "layoutShifts": [shift(10.0, 0.2, false, json!([]))]}),
    );
    let cls = cls_attribution(&data);
    assert!((cls.value - 0.2).abs() < 1e-9);
    assert!(cls.elements.is_empty());
    assert!((cls.unattributed - 0.2).abs() < 1e-9);
}

// ---------- I03 ----------

fn event(name: &str, id: u64, start: f64, ps: f64, pe: f64, duration: f64) -> Value {
    json!({"name": name, "interactionId": id, "startTime": start, "processingStart": ps,
        "processingEnd": pe, "duration": duration,
        "target": {"ref": "r7", "role": "button", "name": "Pagar"}})
}

#[test]
fn i03_inp_is_the_worst_interaction_by_phases() {
    let data = input(json!({
        "url": "https://shop.test/",
        "eventTimings": [
            event("pointerdown", 11, 1000.0, 1004.0, 1008.0, 24.0),
            event("click", 11, 1000.0, 1010.0, 1310.0, 340.0),
            event("keydown", 12, 3000.0, 3001.0, 3010.0, 40.0),
            event("mousemove", 0, 3500.0, 3501.0, 3900.0, 400.0),
        ]
    }));
    let inp = inp_attribution(&data).unwrap();
    assert_eq!(inp.value_ms, 340.0);
    assert_eq!(inp.event, "click");
    assert_eq!(inp.input_delay_ms, 4.0);
    assert_eq!(inp.processing_ms, 306.0);
    assert_eq!(inp.presentation_ms, 30.0);
    assert_eq!(inp.dominant_phase(), "processing");
    assert_eq!(inp.target.as_ref().unwrap().name.as_deref(), Some("Pagar"));
    assert_eq!(inp.interactions, 2);
}

#[test]
fn i03_no_interaction_keeps_the_reason() {
    let data = input(json!({"url": "https://shop.test/",
        "eventTimings": [event("mousemove", 0, 1.0, 2.0, 3.0, 8.0)]}));
    assert_eq!(inp_attribution(&data).unwrap_err(), "no interaction");
    let report = build_insights(&data, &InsightsQuery::for_space("s")).unwrap();
    let json = report.to_json();
    assert_eq!(json["attribution"]["inp"]["available"], false);
    assert_eq!(json["attribution"]["inp"]["reason"], "no interaction");
}

// ---------- I04 ----------

fn broken() -> InsightsInput {
    input(json!({
        "url": "https://shop.test/?session=abc",
        "dpr": 1.0,
        "navigation": {"responseStart": 900.0, "redirectStart": 0.0, "redirectEnd": 200.0,
            "redirectCount": 1, "encodedBodySize": 50000, "decodedBodySize": 50000,
            "contentEncoding": "identity"},
        "fcp": 1500.0,
        "lcp": {"startTime": 3000.0, "url": "https://shop.test/hero.jpg", "element": hero()},
        "resources": [
            {"name": "https://shop.test/style.css", "startTime": 910.0, "responseEnd": 1400.0,
                "initiatorType": "link", "renderBlockingStatus": "blocking", "transferSize": 20000},
            {"name": "https://shop.test/hero.jpg", "startTime": 1000.0, "requestStart": 1000.0,
                "responseEnd": 2500.0, "initiatorType": "img", "transferSize": 900000},
            {"name": "https://cdn.ads.test/tag.js?uid=1", "startTime": 950.0, "responseEnd": 1200.0,
                "initiatorType": "script", "transferSize": 120000},
            {"name": "https://shop.test/app.js", "startTime": 920.0, "responseEnd": 1100.0,
                "initiatorType": "script", "transferSize": 30000,
                "cacheControl": "no-cache", "headersKnown": true}
        ],
        "images": [{"element": hero(), "url": "https://shop.test/hero.jpg",
            "naturalWidth": 4000, "naturalHeight": 3000, "displayWidth": 400.0, "displayHeight": 300.0,
            "transferSize": 900000}],
        "layoutShifts": [shift(1000.0, 0.2, false, json!([main_source(100.0)]))],
        "longTasks": [
            {"startMs": 1000.0, "durationMs": 250.0, "url": "https://cdn.ads.test/tag.js?uid=1", "function": "track"},
            {"startMs": 2000.0, "durationMs": 120.0, "url": "https://cdn.ads.test/tag.js", "function": "track"}
        ]
    }))
}

fn fixed() -> InsightsInput {
    input(json!({
        "url": "https://shop.test/",
        "dpr": 2.0,
        "navigation": {"responseStart": 200.0, "encodedBodySize": 9000, "decodedBodySize": 50000,
            "contentEncoding": "br"},
        "fcp": 600.0,
        "lcp": {"startTime": 1200.0, "url": "https://shop.test/hero.jpg", "element": hero()},
        "resources": [
            {"name": "https://shop.test/style.css", "startTime": 210.0, "responseEnd": 400.0,
                "initiatorType": "link", "renderBlockingStatus": "non-blocking", "transferSize": 20000},
            {"name": "https://shop.test/hero.jpg", "startTime": 250.0, "requestStart": 250.0,
                "responseEnd": 700.0, "initiatorType": "img", "transferSize": 90000},
            {"name": "https://shop.test/app.js", "startTime": 220.0, "responseEnd": 300.0,
                "initiatorType": "script", "transferSize": 30000,
                "cacheControl": "public, max-age=31536000, immutable", "headersKnown": true}
        ],
        "images": [{"element": hero(), "url": "https://shop.test/hero.jpg",
            "naturalWidth": 800, "naturalHeight": 600, "displayWidth": 400.0, "displayHeight": 300.0,
            "transferSize": 90000}],
        "layoutShifts": [],
        "longTasks": []
    }))
}

fn report(data: &InsightsInput) -> InsightsReport {
    build_insights(data, &InsightsQuery::for_space("s")).unwrap()
}

fn rule_findings<'a>(report: &'a InsightsReport, rule: &str) -> Vec<&'a InsightFinding> {
    report.findings.iter().filter(|f| f.rule == rule).collect()
}

#[test]
fn i04_every_rule_fires_on_the_broken_page_and_not_on_the_fixed_one() {
    let bad = report(&broken());
    let good = report(&fixed());
    for rule in INSIGHT_RULES.iter().map(|r| r.id) {
        assert!(!rule_findings(&bad, rule).is_empty(), "{rule} should fire");
        assert!(
            rule_findings(&good, rule).is_empty(),
            "{rule} should not fire: {:?}",
            rule_findings(&good, rule)
        );
    }
    assert_eq!(
        INSIGHT_RULES.iter().map(|r| r.id).collect::<Vec<_>>(),
        [
            "lcpBreakdown",
            "renderBlocking",
            "documentLatency",
            "imageDelivery",
            "clsCulprits",
            "longTaskAttribution",
            "thirdParties",
            "cacheHeaders"
        ]
    );
}

#[test]
fn i04_findings_have_stable_ids_metric_evidence_and_hint() {
    let a = report(&broken());
    let b = report(&broken());
    assert_eq!(
        a.findings.iter().map(|f| &f.id).collect::<Vec<_>>(),
        b.findings.iter().map(|f| &f.id).collect::<Vec<_>>()
    );
    for finding in &a.findings {
        assert!(
            finding.id.starts_with(&format!("{}:", finding.rule)),
            "{}",
            finding.id
        );
        assert!(!finding.metric.is_empty());
        assert!(!finding.hint.is_empty());
        assert!(finding.evidence.is_object());
        // The hint is keyed by rule (and LCP phase) so presentation layers can translate it.
        let key = insight_hint(&finding.rule, finding.evidence["dominantPhase"].as_str())
            .expect("every rule has a hint key");
        assert_eq!(finding.hint, key.en());
    }
    // Refs are not part of the identity: the same element with another ref keeps its id.
    let mut other = broken();
    other
        .lcp
        .as_mut()
        .unwrap()
        .element
        .as_mut()
        .unwrap()
        .reference = Some("r99".into());
    other.images[0].element.as_mut().unwrap().reference = Some("r99".into());
    let c = report(&other);
    assert_eq!(
        rule_findings(&a, "imageDelivery")[0].id,
        rule_findings(&c, "imageDelivery")[0].id
    );
    assert_eq!(
        rule_findings(&a, "lcpBreakdown")[0].id,
        rule_findings(&c, "lcpBreakdown")[0].id
    );
}

#[test]
fn i04_lcp_breakdown_names_the_dominant_phase() {
    let r = report(&broken());
    let f = rule_findings(&r, "lcpBreakdown")[0];
    assert_eq!(f.metric, "lcp");
    assert_eq!(f.evidence["lcpMs"], 3000.0);
    assert_eq!(f.evidence["dominantPhase"], "loadTime");
    assert_eq!(f.estimated_savings_ms, None);
    assert_eq!(f.element.as_ref().unwrap().reference.as_deref(), Some("r5"));
}

#[test]
fn i04_render_blocking_savings_are_the_blocked_window() {
    let r = report(&broken());
    let f = rule_findings(&r, "renderBlocking");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].evidence["url"], "https://shop.test/style.css");
    assert_eq!(f[0].estimated_savings_ms, Some(490.0));
    assert_eq!(f[0].metric, "fcp");
    // Without FCP the window cannot be computed: the finding stays, without savings.
    let mut data = broken();
    data.fcp = None;
    let r = report(&data);
    assert_eq!(
        rule_findings(&r, "renderBlocking")[0].estimated_savings_ms,
        None
    );
}

#[test]
fn i04_document_latency_checks_and_savings_only_when_measured() {
    let r = report(&broken());
    let f = rule_findings(&r, "documentLatency")[0];
    assert_eq!(f.evidence["ttfbMs"], 900.0);
    assert_eq!(f.evidence["redirectMs"], 200.0);
    assert_eq!(f.evidence["compressed"], false);
    assert_eq!(
        f.evidence["failed"],
        json!(["redirects", "serverResponse", "compression"])
    );
    assert_eq!(f.estimated_savings_ms, Some(200.0));
    // Slow server only: no measurable savings, never an invented 0.
    let mut data = broken();
    let nav = data.navigation.as_mut().unwrap();
    nav.redirect_count = 0;
    nav.redirect_end = None;
    nav.content_encoding = None;
    let r = report(&data);
    let f = rule_findings(&r, "documentLatency")[0];
    assert_eq!(f.evidence["failed"], json!(["serverResponse"]));
    assert_eq!(f.estimated_savings_ms, None);
    assert_eq!(f.evidence["compressed"], Value::Null);
    let json = serde_json::to_value(f).unwrap();
    assert!(json.get("estimatedSavingsMs").is_none());
}

#[test]
fn i04_image_delivery_wasted_bytes() {
    let r = report(&broken());
    let f = rule_findings(&r, "imageDelivery")[0];
    assert_eq!(f.estimated_savings_bytes, Some(891_000));
    assert_eq!(f.estimated_savings_ms, None);
    assert_eq!(f.evidence["naturalWidth"], 4000);
    // Unknown transfer size (cross-origin without TAO): still a finding, no byte figure.
    let mut data = broken();
    data.images[0].transfer_size = None;
    let r = report(&data);
    assert_eq!(
        rule_findings(&r, "imageDelivery")[0].estimated_savings_bytes,
        None
    );
}

#[test]
fn i04_cls_culprits_and_long_tasks_and_third_parties() {
    let r = report(&broken());
    let cls = rule_findings(&r, "clsCulprits")[0];
    assert_eq!(
        cls.element.as_ref().unwrap().selector.as_deref(),
        Some("main")
    );
    assert_eq!(cls.evidence["score"], 0.2);
    let tasks = rule_findings(&r, "longTaskAttribution");
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].evidence["count"], 2);
    assert_eq!(tasks[0].evidence["function"], "track");
    assert_eq!(tasks[0].evidence["url"], "https://cdn.ads.test/tag.js");
    assert_eq!(tasks[0].estimated_savings_ms, Some(270.0));
    let third = rule_findings(&r, "thirdParties");
    assert_eq!(third.len(), 1);
    assert_eq!(third[0].evidence["domain"], "ads.test");
    assert_eq!(third[0].evidence["transferBytes"], 120000);
    assert_eq!(third[0].evidence["mainThreadMs"], 370.0);
    assert_eq!(third[0].estimated_savings_ms, Some(270.0));
    let cache = rule_findings(&r, "cacheHeaders");
    assert_eq!(cache.len(), 1);
    assert_eq!(cache[0].evidence["url"], "https://shop.test/app.js");
    assert_eq!(cache[0].evidence["ttlSeconds"], 0);
    assert_eq!(cache[0].estimated_savings_bytes, Some(30000));
}

#[test]
fn i04_registrable_domains() {
    assert_eq!(registrable_domain("cdn.ads.test"), "ads.test");
    assert_eq!(registrable_domain("www.example.co.uk"), "example.co.uk");
    assert_eq!(registrable_domain("localhost"), "localhost");
    assert_eq!(registrable_domain("127.0.0.1"), "127.0.0.1");
    assert_eq!(cache_ttl_seconds("public, max-age=600"), Some(600));
    assert_eq!(cache_ttl_seconds("no-store"), Some(0));
    assert_eq!(cache_ttl_seconds("s-maxage=10, max-age=20"), Some(20));
    assert_eq!(cache_ttl_seconds(""), None);
}

#[test]
fn i04_missing_data_is_reported_in_coverage() {
    let data = input(json!({"url": "https://shop.test/"}));
    let r = report(&data);
    assert!(r.findings.is_empty());
    let json = r.to_json();
    let coverage = |rule: &str| {
        json["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["rule"] == rule)
            .cloned()
            .unwrap()
    };
    assert_eq!(coverage("lcpBreakdown")["status"], "noData");
    assert_eq!(coverage("longTaskAttribution")["status"], "noData");
    assert!(
        coverage("longTaskAttribution")["reason"]
            .as_str()
            .unwrap()
            .contains("trace")
    );
    assert_eq!(coverage("cacheHeaders")["status"], "noData");
    assert_eq!(coverage("documentLatency")["status"], "noData");
    let full = report(&broken()).to_json();
    assert!(
        full["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["status"] == "evaluated")
    );
}

#[test]
fn i04_report_json_is_redacted_sorted_and_bounded() {
    let mut query = InsightsQuery::for_space("s");
    query.limit = Some(2);
    let r = build_insights(&broken(), &query).unwrap();
    let json = r.to_json();
    assert_eq!(json["url"], "https://shop.test/?session=%5Bredacted%5D");
    assert_eq!(json["findings"].as_array().unwrap().len(), 2);
    assert_eq!(json["truncated"], true);
    assert_eq!(json["findingsTotal"], json!(r.findings.len()));
    assert_eq!(json["lab"], true);
    // Biggest measured savings first.
    let first = &json["findings"][0];
    assert_eq!(first["rule"], "renderBlocking");
    // Third-party URLs lose their query (uid=1).
    let text = json.to_string();
    assert!(!text.contains("uid=1"), "{text}");
    let mut query = InsightsQuery::for_space("s");
    query.rules = Some(vec!["clsCulprits".into()]);
    let only = build_insights(&broken(), &query).unwrap();
    assert!(only.findings.iter().all(|f| f.rule == "clsCulprits"));
    assert_eq!(only.to_json()["coverage"].as_array().unwrap().len(), 1);
}

#[test]
fn i04_query_validation() {
    let parse = |v: Value| {
        serde_json::from_value::<InsightsQuery>(v)
            .map_err(|e| CommandError::invalid_argument(e.to_string()))
            .and_then(|q| q.validate().map(|_| q))
    };
    let ok = parse(json!({"space":"s","crux":true,"formFactor":"DESKTOP","save":"before","rules":["lcpBreakdown"],"limit":10})).unwrap();
    assert!(ok.crux);
    for bad in [
        json!({"space":""}),
        json!({"space":"s","rules":["lighthouse"]}),
        json!({"space":"s","rules":[]}),
        json!({"space":"s","save":"a b"}),
        json!({"space":"s","against":"../x"}),
        json!({"space":"s","limit":0}),
        json!({"space":"s","limit":MAX_INSIGHTS_LIMIT + 1}),
        json!({"space":"s","formFactor":"WATCH","crux":true}),
        json!({"space":"s","formFactor":"PHONE"}),
        json!({"space":"s","lease":"t"}),
    ] {
        assert!(parse(bad.clone()).is_err(), "{bad}");
    }
    let command: Command =
        serde_json::from_value(json!({"method":"insights","params":{"space":"s"}})).unwrap();
    command.validate().unwrap();
    assert!(!command.requires_lease());
    assert_eq!(content_command_space(&command), Some("s"));
    let capability = insights_capability();
    assert_eq!(
        capability["rules"].as_array().unwrap().len(),
        INSIGHT_RULES.len()
    );
    assert_eq!(capability["lighthouse"], false);
}

// ---------- I05 ----------

fn crux_result() -> Value {
    json!({"record": {"key": {"url": "https://shop.test/"}, "metrics": {
        "largest_contentful_paint": {"percentiles": {"p75": 2100}},
        "cumulative_layout_shift": {"percentiles": {"p75": "0.02"}},
        "interaction_to_next_paint": {"percentiles": {"p75": 180}}
    }, "collectionPeriod": {"firstDate": "2026-11-01", "lastDate": "2026-11-28"}}})
}

#[test]
fn i05_crux_block_merges_field_with_lab_and_marks_it() {
    let r = report(&broken());
    let block = crux_block(&r, Ok(&crux_result()));
    assert_eq!(block["kind"], "field");
    assert_eq!(block["source"], "crux");
    assert_eq!(block["available"], true);
    let lcp = block["vitals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["vital"] == "lcp")
        .unwrap();
    assert_eq!(lcp["field"]["p75"], 2100.0);
    assert_eq!(lcp["field"]["rating"], "good");
    assert_eq!(lcp["lab"]["value"], 3000.0);
    assert_eq!(lcp["lab"]["rating"], "needs-improvement");
    assert_eq!(block["collectionPeriod"]["lastDate"], "2026-11-28");
}

#[test]
fn i05_crux_error_stays_in_its_block() {
    let r = report(&broken());
    let error = CommandError::new("CRUX_NO_API_KEY", "set NAUTAZ_CRUX_API_KEY");
    let block = crux_block(&r, Err(&error));
    assert_eq!(block["available"], false);
    assert_eq!(block["error"]["code"], "CRUX_NO_API_KEY");
    let mut json = r.to_json();
    attach_crux(&mut json, block);
    assert_eq!(json["crux"]["error"]["code"], "CRUX_NO_API_KEY");
    assert!(!json["findings"].as_array().unwrap().is_empty());
}

// ---------- I06 ----------

#[test]
fn i06_before_after_verdicts_per_finding() {
    let before = report(&broken());
    let after = report(&fixed());
    let changes = insights_changes(&before.record(), &after.record());
    assert_eq!(changes["verdict"], "fixed");
    assert!(
        changes["findings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["verdict"] == "fixed")
    );
    assert_eq!(
        changes["fixed"].as_array().unwrap().len(),
        before.findings.len()
    );
    assert_eq!(
        insights_changes(&after.record(), &after.record())["verdict"],
        "clean"
    );
    assert_eq!(
        insights_changes(&before.record(), &before.record())["verdict"],
        "unchanged"
    );
    assert_eq!(
        insights_changes(&after.record(), &before.record())["verdict"],
        "regressed"
    );
}

#[test]
fn i06_improved_and_regressed_by_magnitude() {
    let before = report(&broken());
    let mut better = broken();
    better.lcp.as_mut().unwrap().start_time = 2700.0; // still > 2500, 10 % better
    better.layout_shifts[0].value = 0.3; // worse
    let after = report(&better);
    let changes = insights_changes(&before.record(), &after.record());
    let verdict = |rule: &str| {
        changes["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["rule"] == rule)
            .unwrap()["verdict"]
            .clone()
    };
    assert_eq!(verdict("lcpBreakdown"), "improved");
    assert_eq!(verdict("clsCulprits"), "regressed");
    assert_eq!(verdict("thirdParties"), "unchanged");
    assert_eq!(changes["verdict"], "regressed");
    let lcp = changes["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["rule"] == "lcpBreakdown")
        .unwrap();
    assert_eq!(lcp["before"], 3000.0);
    assert_eq!(lcp["after"], 2700.0);
}

#[test]
fn i06_saved_records_by_name() {
    let mut saved = SavedInsights::default();
    assert_eq!(saved.get("before").unwrap_err().code, "INSIGHTS_NOT_FOUND");
    saved.save("before", report(&broken()).record());
    assert!(saved.get("before").is_ok());
    for i in 0..MAX_SAVED_INSIGHTS + 2 {
        saved.save(&format!("n{i}"), InsightsRecord::default());
    }
    assert_eq!(saved.names().len(), MAX_SAVED_INSIGHTS);
    assert!(saved.get("before").is_err());
}

#[test]
fn s051_insights_is_a_read_plan_step_with_save_and_against() {
    let step: PlanStep = serde_json::from_value(
        json!({"op":"insights","rules":["lcpBreakdown"],"save":"before","as":"perf"}),
    )
    .unwrap();
    step.validate().unwrap();
    assert_eq!(step.op_name(), "insights");
    assert_eq!(step.as_var(), Some("perf"));
    assert!(!plan_step_has_effects(&step));
    let Command::Insights(query) = step.to_command("s1", Some("L"), 5_000).unwrap() else {
        panic!("insights step must become the insights command");
    };
    assert_eq!(query.space, "s1");
    assert_eq!(query.as_var, None);
    assert_eq!(query.save.as_deref(), Some("before"));
    // The plan's space only; a wrong rule or name fails at validation.
    for bad in [
        json!({"op":"insights","space":"x"}),
        json!({"op":"insights","rules":["nope"]}),
        json!({"op":"insights","against":"../x"}),
    ] {
        let step: PlanStep = serde_json::from_value(bad.clone()).unwrap();
        assert!(step.validate().is_err(), "{bad}");
    }
    // The command still needs a space.
    let command: Command =
        serde_json::from_value(json!({"method":"insights","params":{}})).unwrap();
    assert!(command.validate().is_err());
}

#[test]
fn s051_evidence_keeps_bounded_insights_and_never_replays_heap() {
    let result = json!({
        "space": "s", "lab": true, "url": "https://shop.test/",
        "findings": (0..60).map(|i| json!({"id": format!("f{i}"), "rule": "cacheHeaders",
            "metric": "repeatVisit", "evidence": {"bytes": i}, "hint": "cache it"}))
            .collect::<Vec<_>>(),
        "attribution": {"lcp": {"available": false, "reason": "no lcp"}},
        "against": {"verdict": "fixed"},
        "coverage": [], "traced": false,
    });
    let data = evidence_result_data("insights", &result).unwrap();
    assert_eq!(
        data["findings"].as_array().unwrap().len(),
        MAX_EVIDENCE_AUDIT_FINDINGS
    );
    assert_eq!(data["findingsOmitted"], 10);
    assert_eq!(data["against"]["verdict"], "fixed");
    assert_eq!(data["attribution"]["lcp"]["reason"], "no lcp");
    assert!(data.get("url").is_none());
    assert!(!evidence_op_has_effects("insights"));
    assert!(!evidence_op_has_effects("heap"));

    let mut recorder = EvidenceRecorder::new(
        "e1".into(),
        "s".into(),
        EvidenceConfig::new(false, None, None, None),
        1_000,
        10,
    );
    let insights = json!({"space":"s","save":"before"});
    let heap = json!({"space":"s","lease":"L","action":"snapshot","name":"a"});
    recorder.record_command("insights", &insights, Ok(()), 1, None, 11, 1_001);
    recorder.record_command("heap", &heap, Ok(()), 1, None, 12, 1_002);
    let plan = derive_reexecution_plan(recorder.entries());
    assert!(
        plan["plan"]["steps"].as_array().unwrap().is_empty(),
        "{plan}"
    );
    assert_eq!(plan["skipped"][0]["op"], "heap", "{plan}");
}

#[test]
fn i04_hint_keys_cover_every_rule_and_lcp_phase() {
    for rule in INSIGHT_RULES.iter().map(|r| r.id) {
        assert!(insight_hint(rule, None).is_some(), "{rule}");
    }
    assert_eq!(
        insight_hint("lcpBreakdown", Some("ttfb")),
        Some(InsightHint::LcpTtfb)
    );
    assert_eq!(
        insight_hint("lcpBreakdown", Some("loadDelay")),
        Some(InsightHint::LcpLoadDelay)
    );
    assert_eq!(
        insight_hint("lcpBreakdown", Some("loadTime")),
        Some(InsightHint::LcpLoadTime)
    );
    assert_eq!(
        insight_hint("lcpBreakdown", Some("renderDelay")),
        Some(InsightHint::LcpRenderDelay)
    );
    assert_eq!(insight_hint("nope", None), None);
}
