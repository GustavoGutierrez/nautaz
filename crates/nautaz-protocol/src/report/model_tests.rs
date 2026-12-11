use super::super::fixture::*;
use super::*;
use serde_json::json;

fn share(report: &mut Value) {
    apply_report_profile(report, ReportProfile::Share);
}

fn options(request: Value) -> ReportExportOptions {
    let request: ReportExportRequest = serde_json::from_value(request).unwrap();
    parse_report_export_options("export", &request).unwrap()
}

#[test]
fn e01_attachment_sources_from_frames_and_visual_assertions() {
    let sources = report_attachment_sources(&timeline());
    let ids: Vec<&str> = sources.iter().map(|s| s.id.as_str()).collect();
    // The unsafe frame path of seq 8 is never a source.
    assert_eq!(
        ids,
        vec![
            "frame-000001",
            "baseline-000006",
            "actual-000006",
            "diff-000006"
        ]
    );
    assert_eq!(
        sources[0].location,
        ReportAttachmentLocation::Bundle("frames/000001.png".into())
    );
    assert!(
        matches!(&sources[3].location, ReportAttachmentLocation::File(p) if p.ends_with("x-diff.png"))
    );
    for bad in [
        "../x.png",
        "/abs.png",
        "frames/../x.png",
        "frames\\x.png",
        "",
        "frames/x y.png",
    ] {
        assert!(!is_safe_bundle_path(bad), "{bad}");
    }
    assert!(is_safe_bundle_path("frames/000001.png"));
}

#[test]
fn e01_report_view_correlates_rows_by_run_space_navigation_and_time() {
    let report = build_report(&inputs());
    assert_eq!(report["schema"], REPORT_SCHEMA);
    assert_eq!(report["runId"], "11111111-2222-3333-4444-555555555555");
    assert_eq!(report["spaces"], json!(["s1"]));
    assert_eq!(report["time"]["durationMs"], 9_000);
    let steps = report["steps"].as_array().unwrap();
    // Spec 051: the insights reading (seq 10) is a step too.
    assert_eq!(steps.len(), 7);
    assert_eq!(steps[0]["frame"], "frame-000001");
    assert_eq!(steps[0]["status"], "pass");
    // The unsafe frame path is dropped, the click failed.
    assert!(steps[5].get("frame").is_none());
    assert_eq!(steps[5]["status"], "fail");
    // Console rows inherit the navigation that was current at their seq.
    let console = &report["console"][0];
    assert_eq!(console["navigationId"], 1);
    assert_eq!(console["spaceId"], "s1");
    assert_eq!(console["level"], "error");
    // Assertions lose local paths and point at attachment ids.
    let assertion = &report["assertions"][0];
    assert_eq!(assertion["status"], "fail");
    // The missing diff is not linked; the actual capture is.
    assert!(assertion["attachments"].get("diff").is_none());
    assert_eq!(assertion["attachments"]["actual"], "actual-000006");
    assert_eq!(assertion["attachments"]["baseline"], "baseline-000006");
    assert!(!assertion.to_string().contains("/home/u"));
    // Findings shaped like axe-core results with WCAG metadata.
    let finding = &report["findings"][0];
    assert_eq!(finding["ruleId"], "img.alt");
    assert_eq!(finding["impact"], "serious");
    assert_eq!(finding["status"], "fail");
    assert_eq!(finding["wcagVersion"], "2.2");
    assert_eq!(finding["tags"], json!(["wcag111", "wcag2a"]));
    assert_eq!(
        finding["nodes"][0]["target"],
        json!(["iframe#a", "img.hero"])
    );
    assert_eq!(finding["nodes"][0]["failureSummary"], "no alt attribute");
    // Stable ordering: findings by severity rank then status.
    assert_eq!(report["findings"][1]["status"], "review");
    // Failed requests only, by start time.
    let failed = report["network"]["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 2);
    assert_eq!(failed[0]["status"], 404);
    // Outcome counts over the tests (session + assertion + findings).
    let outcome = &report["summary"]["outcome"];
    assert_eq!(outcome["fail"], 3);
    assert_eq!(outcome["review"], 1);
    assert_eq!(report["tests"].as_array().unwrap().len(), 4);
    let codes: Vec<&str> = report["coverage"]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["code"].as_str().unwrap())
        .collect();
    for code in [
        "framesDropped",
        "missingAttachment",
        "findingsTruncated",
        "auditPartial",
        "videosNotEmbedded",
    ] {
        assert!(codes.contains(&code), "{code} in {codes:?}");
    }
}

#[test]
fn e01_old_evidence_exports_still_load() {
    let mut inputs = inputs();
    inputs.timeline = json!({"session": "old", "space": "s", "entries": [
        {"seq": 1, "tMs": 0, "atMs": 5, "kind": "command", "op": "navigate", "ok": true}
    ]});
    inputs.network = None;
    inputs.attachments.clear();
    let report = build_report(&inputs);
    assert_eq!(report["runId"], "old");
    assert_eq!(report["steps"][0]["op"], "navigate");
    assert_eq!(report["findings"], json!([]));
    assert!(
        report["coverage"]["notes"]
            .to_string()
            .contains("oldSchema")
    );
    let empty = build_report(&ReportInputs {
        timeline: json!({}),
        ..inputs
    });
    assert_eq!(empty["runId"], "unknown");
    assert_eq!(empty["steps"], json!([]));
}

#[test]
fn e02_share_profile_redacts_file_names_paths_and_source_urls() {
    let mut report = build_report(&inputs());
    share(&mut report);
    let text = report.to_string();
    assert!(!text.contains("contrato-secreto"), "{text}");
    assert!(!text.contains("key=abc"));
    assert_eq!(report["profile"], "share");
    assert!(text.contains("fileNamesRedacted"));
    let mut full = build_report(&inputs());
    apply_report_profile(&mut full, ReportProfile::Full);
    assert!(full.to_string().contains("contrato-secreto"));
}

#[test]
fn e02_export_options_validation() {
    let ok = options(json!({"format": "zip", "profile": "full", "locale": "es",
        "exclude": ["frame-000001"], "sections": {"network": false}, "maxHtmlBytes": 65536,
        "expect": "ab".repeat(32)}));
    assert_eq!(ok.format, ReportFormat::Zip);
    assert_eq!(ok.profile, ReportProfile::Full);
    assert_eq!(ok.locale, Some(ReportLocale::Es));
    assert!(ok.hidden.contains("network"));
    let defaults = options(json!({}));
    assert_eq!(defaults.format, ReportFormat::Auto);
    assert_eq!(defaults.profile, ReportProfile::Share);
    assert_eq!(defaults.max_html_bytes, DEFAULT_REPORT_MAX_HTML_BYTES);
    for bad in [
        json!({"format": "pdf"}),
        json!({"profile": "public"}),
        json!({"locale": "de"}),
        json!({"sections": {"summary": false}}),
        json!({"sections": {"coverage": false}}),
        json!({"sections": {"bogus": false}}),
        json!({"sections": {"steps": "no"}}),
        json!({"maxHtmlBytes": 10}),
        json!({"brand": "Not An Id"}),
        json!({"brand": {"colors": {"text": "black"}}}),
        json!({"exclude": [""]}),
    ] {
        let request: ReportExportRequest = serde_json::from_value(bad.clone()).unwrap();
        assert!(
            parse_report_export_options("export", &request).is_err(),
            "{bad}"
        );
    }
    let request: ReportExportRequest = serde_json::from_value(json!({"expect": "x"})).unwrap();
    assert!(parse_report_export_options("exportPreview", &request).is_err());
}

#[test]
fn e02_selection_excludes_items_hides_sections_and_reports_why() {
    let mut report = build_report(&inputs());
    share(&mut report);
    let opts = options(json!({"exclude": ["actual-000006"], "sections": {"network": false}}));
    let (selected, items) = select_report(&report, &opts).unwrap();
    let by_id = |id: &str| items.iter().find(|i| i["id"] == id).unwrap().clone();
    assert_eq!(by_id("frame-000001")["included"], true);
    assert_eq!(by_id("actual-000006")["included"], false);
    assert_eq!(by_id("actual-000006")["reason"], "excluded");
    assert_eq!(by_id("diff-000006")["reason"], "missing");
    assert_eq!(selected["network"]["failed"], json!([]));
    assert_eq!(selected["hiddenSections"], json!(["network"]));
    let ids: Vec<&str> = selected["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["frame-000001", "baseline-000006"]);
    assert!(
        selected["assertions"][0]["attachments"]
            .get("actual")
            .is_none()
    );
    // Unknown ids are an error, not a silent no-op.
    let error = select_report(&report, &options(json!({"exclude": ["frame-999"]}))).unwrap_err();
    assert_eq!(error.code, "UNKNOWN_REPORT_ITEM");
    // Hiding frames removes frame attachments too.
    let (selected, items) =
        select_report(&report, &options(json!({"sections": {"frames": false}}))).unwrap();
    assert_eq!(by_id_in(&items, "frame-000001")["reason"], "sectionHidden");
    assert!(selected["steps"][0].get("frame").is_none());
}

fn by_id_in(items: &[Value], id: &str) -> Value {
    items.iter().find(|i| i["id"] == id).unwrap().clone()
}

#[test]
fn e02_manifest_hash_is_stable_and_changes_with_selection_locale_and_brand() {
    let mut report = build_report(&inputs());
    share(&mut report);
    let brand = ResolvedBrand::nautaz(super::super::brand_fixture(), None);
    let manifest = |opts: &ReportExportOptions, locale: ReportLocale, brand: &ResolvedBrand| {
        let (selected, items) = select_report(&report, opts).unwrap();
        report_manifest(&selected, &items, opts, locale, brand)
    };
    let base = options(json!({}));
    let a = manifest(&base, ReportLocale::En, &brand);
    let b = manifest(&base, ReportLocale::En, &brand);
    assert_eq!(a, b);
    let hash = a["manifestHash"].as_str().unwrap();
    assert_eq!(hash.len(), 64);
    assert_eq!(a["schema"], REPORT_EXPORT_SCHEMA);
    assert_eq!(a["locale"], "en");
    assert_eq!(a["profile"], "share");
    assert!(a["redaction"]["count"].as_u64().unwrap() >= 2);
    assert_ne!(
        manifest(&base, ReportLocale::Es, &brand)["manifestHash"],
        hash
    );
    assert_ne!(
        manifest(
            &options(json!({"exclude": ["frame-000001"]})),
            ReportLocale::En,
            &brand
        )["manifestHash"],
        hash
    );
    let mut custom = brand.clone();
    custom.custom = true;
    custom.footer = Some("Acme".into());
    assert_ne!(
        manifest(&base, ReportLocale::En, &custom)["manifestHash"],
        hash
    );
    // The stale-expectation check.
    check_report_expectation(&a, Some(hash)).unwrap();
    let error = check_report_expectation(&a, Some("0".repeat(64).as_str())).unwrap_err();
    assert_eq!(error.code, "EXPORT_CHANGED");
    assert_eq!(error.details.unwrap()["actual"], hash);
    check_report_expectation(&a, None).unwrap();
}

#[test]
fn e01_format_resolution_by_size_limit() {
    assert_eq!(
        resolve_report_format(ReportFormat::Auto, 100, 1_000).unwrap(),
        ReportFormat::Html
    );
    assert_eq!(
        resolve_report_format(ReportFormat::Auto, 1_001, 1_000).unwrap(),
        ReportFormat::Zip
    );
    assert_eq!(
        resolve_report_format(ReportFormat::Zip, 1, 1_000).unwrap(),
        ReportFormat::Zip
    );
    assert_eq!(
        resolve_report_format(ReportFormat::Html, 1_001, 1_000)
            .unwrap_err()
            .code,
        "REPORT_TOO_LARGE"
    );
}

#[test]
fn e01_gherkin_results_become_scenarios_and_tests() {
    let mut inputs = inputs();
    inputs.gherkin = Some(json!({"feature": "Login", "scenarios": [
        {"name": "ok", "status": "passed", "durationMs": 10, "tags": ["@smoke"],
         "steps": [{"keyword": "Given ", "text": "I open /", "status": "passed"}]},
        {"name": "bad", "status": "failed", "durationMs": 20, "tags": [], "error": "EXPECT_FAILED",
         "steps": [{"keyword": "Then ", "text": "I see X", "status": "failed"}]}
    ]}));
    let report = build_report(&inputs);
    assert_eq!(report["scenarios"][1]["status"], "fail");
    assert_eq!(report["scenarios"][0]["steps"][0]["status"], "pass");
    assert!(
        report["tests"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "Login: bad")
    );
}

#[test]
fn e01_audit_results_are_kept_bounded_in_the_timeline() {
    let findings: Vec<Value> = (0..60)
        .map(|i| json!({"findingId": format!("f{i}")}))
        .collect();
    let result = json!({"summary": {"fail": 60}, "viewport": {"width": 390}, "findings": findings,
        "eligible": 75, "rules": ["x"], "byRule": {}});
    let data = evidence_result_data("audit", &result).unwrap();
    assert_eq!(
        data["findings"].as_array().unwrap().len(),
        MAX_EVIDENCE_AUDIT_FINDINGS
    );
    assert_eq!(data["findingsOmitted"], 25);
    assert_eq!(data["viewport"]["width"], 390);
    assert!(data.get("rules").is_none());
}

#[test]
fn e03_share_profile_keeps_upload_file_names_out_of_the_case() {
    let mut inputs = inputs();
    inputs.timeline["entries"][3]["data"] =
        json!({"target": {"role": "button", "name": "Contract", "tag": "input"}});
    // Nothing fails: the case runs to the last command.
    inputs.timeline["entries"][5]["ok"] = json!(true);
    inputs.timeline["entries"][5]["data"]["assertion"]["passed"] = json!(true);
    inputs.timeline["entries"][7]["ok"] = json!(true);
    let mut full = build_report(&inputs);
    apply_report_profile(&mut full, ReportProfile::Full);
    let upload = |report: &Value| {
        report["case"]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["op"] == "upload")
            .cloned()
            .unwrap()
    };
    assert_eq!(upload(&full)["gherkin"]["id"], "upload");
    assert!(full["case"].to_string().contains("contrato-secreto.pdf"));
    let mut shared = build_report(&inputs);
    share(&mut shared);
    let step = upload(&shared);
    assert!(step["gherkin"].is_null());
    assert_eq!(step["reason"], "valueRedacted");
    assert!(!shared["case"].to_string().contains("contrato-secreto"));
    assert!(
        shared["case"]["unsupported"]
            .as_array()
            .unwrap()
            .iter()
            .any(|u| u["op"] == "upload")
    );
}

/// The forms a secret could leak in: raw, URL-encoded (form and percent), JSON-escaped
/// and base64 at the three byte alignments (the 044-A battery).
fn leak_forms(secret: &str) -> Vec<String> {
    let mut forms = vec![secret.to_string()];
    let form: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
    forms.push(form.replace('+', "%20"));
    forms.push(form);
    let json = serde_json::to_string(secret).unwrap();
    forms.push(json[1..json.len() - 1].to_string());
    for shift in 0..3 {
        let mut data = vec![0u8; shift];
        data.extend_from_slice(secret.as_bytes());
        let encoded = crate::base64_encode(&data);
        // Skip the characters that depend on the padding bytes.
        let start = (shift * 4).div_ceil(3);
        forms.push(encoded[start..encoded.len().saturating_sub(4)].to_string());
    }
    forms.retain(|f| f.len() >= 4);
    forms
}

fn with_snapshots(secret: &str) -> ReportInputs {
    let mut inputs = inputs();
    let encoded: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
    inputs.timeline["config"] = json!({"captureFrames": true, "captureSnapshots": true});
    inputs.timeline["entries"][0]["snapshot"] = json!({
        "url": format!("http://127.0.0.1:8080/login?token={encoded}&q=ok"),
        "title": "Sign in",
        "text": format!("Welcome\nYour code is {secret}"),
        "ax": [{"ref": "r1", "role": "textbox", "name": "Email"},
               {"ref": "r2", "role": "link", "name": format!("reset?k={encoded}")}]
    });
    inputs.timeline["entries"][3]["snapshot"] = json!({
        "url": "http://127.0.0.1:8080/upload",
        "text": "Attached: contrato-secreto.pdf (12 KB)\nC:\\fakepath\\contrato-secreto.pdf",
        "ax": [{"ref": "r4", "role": "button", "name": "Remove contrato-secreto.pdf"},
               {"ref": "r5", "role": "button",
                "name": format!("Send {}", serde_json::to_string(secret).unwrap())}]
    });
    // An `expect` reads the same page: its actual text shows the file name too.
    inputs.timeline["entries"][5]["data"]["assertion"]["actual"]["text"] =
        json!("Attached: contrato-secreto.pdf");
    inputs
}

#[test]
fn v05_report_steps_carry_the_page_snapshot_and_the_capture_flag() {
    let report = build_report(&with_snapshots("Zq7-Secret!x"));
    assert_eq!(report["capture"]["snapshots"], true);
    assert_eq!(report["steps"][0]["snapshot"]["title"], "Sign in");
    assert_eq!(report["steps"][0]["snapshot"]["ax"][0]["name"], "Email");
    assert!(report["steps"][1].get("snapshot").is_none());
    // A snapshot that was not kept says why on its step.
    let mut inputs = inputs();
    inputs.timeline["config"] = json!({"captureFrames": true});
    inputs.timeline["entries"][0]["snapshot"] = json!({"dropped": "maxSnapshots"});
    inputs.timeline["counts"]["droppedSnapshots"] = json!(1);
    let report = build_report(&inputs);
    assert_eq!(report["steps"][0]["snapshot"]["dropped"], "maxSnapshots");
    assert_eq!(report["capture"]["snapshots"], false);
    assert!(
        report["coverage"]["notes"]
            .to_string()
            .contains("snapshotsDropped")
    );
}

#[test]
fn v05_share_profile_redacts_snapshot_content() {
    let secret = "Zq7-Secret!x";
    let mut inputs = with_snapshots(secret);
    // The engine scrubs the known secrets of the space before building the report.
    let mut secrets = SecretValues::default();
    secrets.remember(secret);
    secrets.scrub_value(&mut inputs.timeline);
    let mut shared = build_report(&inputs);
    share(&mut shared);
    let text = shared.to_string();
    assert!(!text.contains("contrato-secreto"), "{text}");
    assert!(!text.contains("fakepath"), "{text}");
    for form in leak_forms(secret) {
        assert!(!text.contains(&form), "{form} in {text}");
    }
    let url = shared["steps"][0]["snapshot"]["url"].as_str().unwrap();
    assert!(url.contains("q=ok") && !url.contains("Zq7"), "{url}");
    assert_eq!(shared["steps"][0]["snapshot"]["ax"][0]["name"], "Email");
    assert!(
        text.contains("Attached: [redacted]"),
        "expect actual scrubbed"
    );
    // The rendered page (with its single script) leaks none of them either.
    let request: ReportExportRequest = serde_json::from_value(json!({})).unwrap();
    let options = parse_report_export_options("export", &request).unwrap();
    let (selected, items) = select_report(&shared, &options).unwrap();
    let brand = ResolvedBrand::nautaz(crate::brand_fixture(), Some(crate::brand_fixture()));
    let manifest = report_manifest(&selected, &items, &options, ReportLocale::En, &brand);
    let images = std::collections::BTreeMap::new();
    let html = render_report_html(&ReportRender {
        report: &selected,
        manifest: &manifest,
        brand: &brand,
        locale: ReportLocale::En,
        assets: ReportAssets::Inline(&images),
    })
    .unwrap();
    assert!(
        html.contains("Your code is [redacted]"),
        "the page tab shows the text"
    );
    assert!(!html.contains("contrato-secreto"));
    for form in leak_forms(secret) {
        assert!(!html.contains(&form), "{form} in the page");
    }
    // The full profile keeps file names (never secrets).
    let mut full = build_report(&inputs);
    apply_report_profile(&mut full, ReportProfile::Full);
    let text = full.to_string();
    assert!(text.contains("contrato-secreto.pdf"));
    assert!(!text.contains(secret));
}

#[test]
fn s051_report_carries_the_last_insights_reading_and_console_stacks() {
    let report = build_report(&inputs());
    let insights = &report["diagnostics"]["insights"];
    assert_eq!(insights["seq"], 10);
    assert_eq!(insights["findings"].as_array().unwrap().len(), 2);
    assert_eq!(
        insights["attribution"]["lcp"]["element"]["selector"],
        "img.hero"
    );
    // The insights step itself carries no data copy (the diagnostics section has it).
    let step = report["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["op"] == "insights")
        .unwrap();
    assert!(step.get("data").is_none());
    let console = &report["console"][0];
    assert_eq!(
        console["stack"]["frames"][0]["original"]["source"],
        "src/cart/total.ts"
    );

    // Full keeps the source lines; share drops them, keeps the original position.
    let mut full = report.clone();
    apply_report_profile(&mut full, ReportProfile::Full);
    assert!(full.to_string().contains("PRIVATE-SOURCE"));
    let mut share = report.clone();
    apply_report_profile(&mut share, ReportProfile::Share);
    let text = share.to_string();
    assert!(!text.contains("PRIVATE-SOURCE"), "{text}");
    assert_eq!(
        share["console"][0]["stack"]["frames"][0]["original"]["line"],
        42
    );
}

#[test]
fn s051_share_profile_never_names_a_heap_snapshot_file() {
    let mut timeline = timeline();
    timeline["entries"].as_array_mut().unwrap().push(json!(
        {"seq": 11, "tMs": 2_300, "atMs": 1_000, "kind": "command", "op": "heap",
         "args": {"action": "snapshot", "name": "a"}, "ok": true, "code": "OK", "durationMs": 900,
         "effects": false, "navigationId": 2,
         "data": {"path": "/home/u/.local/share/nautaz/artifacts/heap/0f.heapsnapshot"}}
    ));
    let mut report = build_report(&ReportInputs {
        timeline,
        ..inputs()
    });
    apply_report_profile(&mut report, ReportProfile::Share);
    let text = report.to_string();
    assert!(!text.contains(".heapsnapshot"), "{text}");
}
