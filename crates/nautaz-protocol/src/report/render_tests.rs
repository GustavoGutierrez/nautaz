use super::super::fixture::*;
use super::*;
use serde_json::json;

const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89,
];

fn prepared(locale: ReportLocale) -> (Value, Value, ResolvedBrand) {
    let mut report = build_report(&inputs());
    apply_report_profile(&mut report, ReportProfile::Share);
    let request: ReportExportRequest = serde_json::from_value(json!({})).unwrap();
    let options = parse_report_export_options("export", &request).unwrap();
    let (selected, items) = select_report(&report, &options).unwrap();
    let brand = ResolvedBrand::nautaz(crate::brand_fixture(), Some(crate::brand_fixture()));
    let manifest = report_manifest(&selected, &items, &options, locale, &brand);
    (selected, manifest, brand)
}

fn render(locale: ReportLocale, assets: ReportAssets<'_>) -> String {
    let (selected, manifest, brand) = prepared(locale);
    render_report_html(&ReportRender {
        report: &selected,
        manifest: &manifest,
        brand: &brand,
        locale,
        assets,
    })
    .unwrap()
}

fn images() -> BTreeMap<String, Vec<u8>> {
    ["frame-000001", "baseline-000006", "actual-000006"]
        .iter()
        .map(|id| ((*id).to_string(), PNG_1X1.to_vec()))
        .collect()
}

/// Golden files: the page without the embedded fonts (they are fixed bytes and would make
/// the golden 260 KB). `NAUTAZ_UPDATE_GOLDEN=1 cargo test -p nautaz-protocol report::render`
/// rewrites them after an intended change.
fn check_golden(name: &str, html: &str) {
    let start = html.find("@font-face").expect("fonts");
    let tail = "format(\"truetype\")}";
    let end = html[start..].rfind(tail).unwrap() + start + tail.len();
    let stripped = format!("{}/* fonts */{}", &html[..start], &html[end..]);
    let path = format!("{}/src/report/golden/{name}", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("NAUTAZ_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &stripped).unwrap();
    }
    let golden = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        golden == stripped,
        "{name} differs from the golden (see check_golden)"
    );
}

#[test]
fn e01_render_is_byte_identical_and_matches_the_goldens() {
    let images = images();
    for (locale, golden) in [
        (ReportLocale::En, "report_en.html"),
        (ReportLocale::Es, "report_es.html"),
    ] {
        let a = render(locale, ReportAssets::Inline(&images));
        let b = render(locale, ReportAssets::Inline(&images));
        assert_eq!(a, b);
        check_golden(golden, &a);
    }
}

#[test]
fn e01_page_has_lang_csp_with_script_hash_and_no_network() {
    let images = images();
    let en = render(ReportLocale::En, ReportAssets::Inline(&images));
    let es = render(ReportLocale::Es, ReportAssets::Inline(&images));
    assert!(en.contains("<html lang=\"en\">"));
    assert!(es.contains("<html lang=\"es\">"));
    let hash = report_script_hash();
    assert!(
        en.contains(&format!("script-src &#39;{hash}&#39;")),
        "CSP with the script hash"
    );
    assert!(en.contains("default-src &#39;none&#39;"));
    // The script in the page is exactly the hashed one.
    assert!(en.contains(&format!("<script>{REPORT_SCRIPT}</script>")));
    assert_eq!(en.matches("<script").count(), 1);
    // Nothing loads from the network: no http(s) in src/href attributes, no links out.
    for attr in ["src=\"http", "href=\"http", "url(http", "src=\"//"] {
        assert!(!en.contains(attr), "{attr}");
    }
    assert!(!en.contains("<a href=\"http"));
    // URLs only as text.
    assert!(en.contains("http://127.0.0.1:8080/login"));
    // Images inline, missing ones flagged.
    assert!(en.contains("src=\"data:image/png;base64,"));
    assert!(en.contains("Redaction applied:"));
    assert!(es.contains("Redacción aplicada:"));
    // The dark palette (and the negative symbol) come after the base stylesheet, so the
    // media query wins over `.brand .sym-dark{display:none}` at equal specificity.
    let hide = en.find(".brand .sym-dark{display:none}").unwrap();
    let dark = en.find("@media (prefers-color-scheme: dark)").unwrap();
    assert!(hide < dark, "dark rules must follow the base stylesheet");
}

#[test]
fn e01_page_escapes_run_data() {
    let images = images();
    let (mut selected, manifest, brand) = prepared(ReportLocale::En);
    selected["console"][0]["message"] = json!("<img src=x onerror=alert(1)>");
    selected["steps"][0]["op"] = json!("</script><script>alert(2)</script>");
    let html = render_report_html(&ReportRender {
        report: &selected,
        manifest: &manifest,
        brand: &brand,
        locale: ReportLocale::En,
        assets: ReportAssets::Inline(&images),
    })
    .unwrap();
    assert!(!html.contains("<img src=x"));
    assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
    assert_eq!(html.matches("<script").count(), 1);
}

#[test]
fn e03_replay_lists_every_event_in_order_with_the_last_frame_and_never_fetches() {
    let images = images();
    let html = render(ReportLocale::En, ReportAssets::Inline(&images));
    let start = html.find("id=\"rp\"").expect("replay stage");
    let replay = &html[start..html[start..].find("</section>").unwrap() + start];
    // Steps 1,3,4,6,7,8, the navigation (2), the console error (5) and the file chooser (9).
    let order: Vec<usize> = (1..=9)
        .map(|seq| replay.find(&format!("id=\"rp-{seq}\"")).expect("item"))
        .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "items in seq order");
    // Frame 000001 (after step 1) is the frame of every later item; none before it.
    assert!(
        replay.contains("id=\"rp-1\" class=\"rp-step\" data-t=\"10\" data-frame=\"frame-000001\"")
    );
    assert!(
        replay
            .contains("id=\"rp-9\" class=\"rp-event\" data-t=\"2100\" data-frame=\"frame-000001\"")
    );
    // The end of the scrubber covers the last item (spec 053: the handoff event at 2300,
    // after the last step's 2200 + 40 ms).
    assert!(replay.contains("data-end=\"2300\""), "{replay}");
    // Controls, localized; the script only reads the page (no fetch, no navigation).
    assert!(replay.contains(">Play</button>") && replay.contains("data-pause=\"Pause\""));
    for forbidden in [
        "fetch(",
        "XMLHttpRequest",
        "location",
        "window.open",
        "eval(",
    ] {
        assert!(!REPORT_SCRIPT.contains(forbidden), "{forbidden}");
    }
    let es = render(ReportLocale::Es, ReportAssets::Inline(&images));
    assert!(es.contains(">Reproducir</button>") && es.contains("Evento siguiente"));
    // Hidden frames: the replay keeps the events but no frame.
    let (mut selected, manifest, brand) = prepared(ReportLocale::En);
    selected["hiddenSections"] = json!(["frames"]);
    let html = render_report_html(&ReportRender {
        report: &selected,
        manifest: &manifest,
        brand: &brand,
        locale: ReportLocale::En,
        assets: ReportAssets::Inline(&images),
    })
    .unwrap();
    assert!(html.contains("id=\"rp-9\" class=\"rp-event\" data-t=\"2100\" data-frame=\"\""));
}

#[test]
fn e03_case_section_shows_localized_gherkin_plan_and_review_list() {
    let images = images();
    let en = render(ReportLocale::En, ReportAssets::Inline(&images));
    assert!(en.contains("id=\"case\""));
    assert!(
        en.contains("Feature: Evidence 11111111 1–6"),
        "case up to the failed expect"
    );
    assert!(en.contains("# UNSUPPORTED #1 navigate: the URL was redacted"));
    assert!(
        en.contains("&quot;${secret_URL_1}&quot;"),
        "plan keeps the URL as a secret"
    );
    assert!(en.contains("nautaz gherkin promote timeline.json --until 6 --locale en"));
    let es = render(ReportLocale::Es, ReportAssets::Inline(&images));
    assert!(es.contains("# language: es"));
    assert!(es.contains("Caso repetible"));
    // The share profile keeps the uploaded file name out of the case.
    assert!(!en.contains("contrato-secreto"));
    // Hidden case section: no case anywhere.
    let request: ReportExportRequest =
        serde_json::from_value(json!({"sections": {"case": false, "replay": false}})).unwrap();
    let options = parse_report_export_options("export", &request).unwrap();
    let mut report = build_report(&inputs());
    apply_report_profile(&mut report, ReportProfile::Share);
    let (selected, items) = select_report(&report, &options).unwrap();
    let brand = ResolvedBrand::nautaz(crate::brand_fixture(), None);
    let manifest = report_manifest(&selected, &items, &options, ReportLocale::En, &brand);
    assert_eq!(manifest["sections"]["case"], false);
    let html = render_report_html(&ReportRender {
        report: &selected,
        manifest: &manifest,
        brand: &brand,
        locale: ReportLocale::En,
        assets: ReportAssets::Inline(&images),
    })
    .unwrap();
    assert!(!html.contains("id=\"case\"") && !html.contains("id=\"rp\""));
    assert!(selected["case"].is_null());
}

#[test]
fn e01_relative_assets_point_into_data_and_allow_self() {
    let html = render(ReportLocale::En, ReportAssets::Relative);
    assert!(html.contains("src=\"data/frame-000001.png\""));
    assert!(html.contains("img-src data: &#39;self&#39; file:"));
}

#[test]
fn e01_hidden_charts_and_empty_sections_render_no_empty_charts() {
    let (mut selected, manifest, brand) = prepared(ReportLocale::Es);
    selected["findings"] = json!([]);
    selected["steps"] = json!([]);
    selected["network"]["available"] = json!(false);
    selected["diagnostics"]["available"] = json!(false);
    selected["summary"]["outcome"] = json!({});
    let html = render_report_html(&ReportRender {
        report: &selected,
        manifest: &manifest,
        brand: &brand,
        locale: ReportLocale::Es,
        assets: ReportAssets::Relative,
    })
    .unwrap();
    assert!(!html.contains("<svg"));
    assert!(!html.contains("id=\"charts\""));
    assert!(html.contains(ReportLocale::Es.text(ReportKey::NoFindings)));
}

#[test]
fn e06_diagnostics_render_waterfall_correlation_lab_and_partial_comparison() {
    let (mut selected, manifest, brand) = prepared(ReportLocale::En);
    let base = json!({"runId": "base-run", "conditions": selected["conditions"].clone(),
                      "lab": {"metrics": [{"name": "lcp", "median": 900.0, "samples": 3, "available": true}]}});
    let change = json!({"runId": "this-run", "conditions": selected["conditions"].clone(),
                        "lab": {"metrics": [{"name": "lcp", "median": 1500.0, "samples": 3, "available": true}]}});
    selected["diagnostics"]["comparison"] = compare_runs(&base, &change);
    let html = render_report_html(&ReportRender {
        report: &selected,
        manifest: &manifest,
        brand: &brand,
        locale: ReportLocale::En,
        assets: ReportAssets::Relative,
    })
    .unwrap();
    assert!(html.contains("id=\"diagnostics\""));
    assert!(html.contains("class=\"waterfall\""));
    assert!(html.contains("href=\"#diagnostics\""));
    // The 404 links to the step that was running (navigate, #1).
    assert!(html.contains("id=\"wf-2\""));
    assert!(html.contains("<a href=\"#step-1\">#1</a>"));
    // The console error links back to its step (#4 upload, the last command before it).
    assert!(html.contains("<a href=\"#step-4\">#4</a>"));
    // Lab: no metrics call → not measured, said in words.
    assert!(html.contains(ReportLocale::En.text(ReportKey::ReasonNotMeasured)));
    // Comparison: LCP compared with its difference, INP partial with the reason.
    assert!(html.contains("+600 ms (+66.7 %)"));
    assert!(html.contains("partial · no data in either run"));
    assert!(html.contains("id=\"f-text\""));
}

#[test]
fn e06_suite_scenarios_show_cells_retries_and_only_relative_report_links() {
    let mut inputs = inputs();
    inputs.gherkin = Some(json!({"runs": [{
        "feature": "Shop smoke", "cell": "smoke-mobile",
        "scenarios": [{
            "name": "Sign in", "status": "passed", "durationMs": 1200, "flaky": true,
            "evidence": {"report": "smoke-mobile/evidence/01-sign-in/report.html"},
            "attempts": [{"failure": "assertion", "error": "expected Welcome", "durationMs": 900,
                          "evidence": {"report": "/abs/elsewhere/report.html"}}],
            "steps": []
        }]
    }]}));
    let mut report = build_report(&inputs);
    assert_eq!(report["summary"]["flaky"], 1);
    assert_eq!(report["summary"]["retries"], 1);
    assert_eq!(report["scenarios"][0]["attempts"], 2);
    apply_report_profile(&mut report, ReportProfile::Share);
    let options = parse_report_export_options("export", &ReportExportRequest::default()).unwrap();
    let (selected, items) = select_report(&report, &options).unwrap();
    let brand = ResolvedBrand::nautaz(crate::brand_fixture(), None);
    let manifest = report_manifest(&selected, &items, &options, ReportLocale::Es, &brand);
    let html = render_report_html(&ReportRender {
        report: &selected,
        manifest: &manifest,
        brand: &brand,
        locale: ReportLocale::Es,
        assets: ReportAssets::Relative,
    })
    .unwrap();
    assert!(html.contains("smoke-mobile"));
    assert!(html.contains("<a href=\"smoke-mobile/evidence/01-sign-in/report.html\">Abrir</a>"));
    assert!(html.contains("Intento 1 · assertion · expected Welcome"));
    assert!(!html.contains("href=\"/abs"));
    assert!(html.contains("intermitente"));
}

fn render_selected(selected: &Value, manifest: &Value, locale: ReportLocale) -> String {
    let brand = ResolvedBrand::nautaz(crate::brand_fixture(), Some(crate::brand_fixture()));
    let images = images();
    render_report_html(&ReportRender {
        report: selected,
        manifest,
        brand: &brand,
        locale,
        assets: ReportAssets::Inline(&images),
    })
    .unwrap()
}

fn replay_part(html: &str) -> &str {
    let start = html.find("id=\"rp\"").expect("replay stage");
    &html[start..html[start..].find("</section>").unwrap() + start]
}

/// The `data-…` attribute of the replay item `rp-<seq>`.
fn item_attr<'h>(replay: &'h str, seq: u64, attr: &str) -> &'h str {
    let start = replay.find(&format!("id=\"rp-{seq}\"")).expect("item");
    let item = &replay[start..start + replay[start..].find('>').unwrap()];
    let key = format!("{attr}=\"");
    let at = item
        .find(&key)
        .unwrap_or_else(|| panic!("{attr} on rp-{seq}"))
        + key.len();
    &item[at..at + item[at..].find('"').unwrap()]
}

#[test]
fn v02_every_event_names_the_frame_before_it_and_the_pair_is_drawn() {
    let html = render(ReportLocale::En, ReportAssets::Inline(&images()));
    let replay = replay_part(&html);
    assert!(replay.contains("id=\"rp-before-img\"") && replay.contains("id=\"rp-img\""));
    assert!(replay.contains(">Before</div>") && replay.contains(">After</div>"));
    // Step 1 recorded the first frame: nothing before it; later events have it before.
    assert_eq!(item_attr(replay, 1, "data-before"), "");
    assert_eq!(item_attr(replay, 1, "data-frame"), "frame-000001");
    assert_eq!(item_attr(replay, 3, "data-before"), "frame-000001");
    assert_eq!(
        item_attr(replay, 3, "data-before-caption"),
        "After step #1 · navigate"
    );
    let es = render(ReportLocale::Es, ReportAssets::Inline(&images()));
    assert!(es.contains(">Antes</div>") && es.contains(">Después</div>"));
    // The CSS stacks the pair below 600 px.
    assert!(html.contains("@media (max-width:600px){.rp-pair{grid-template-columns:1fr}}"));
}

#[test]
fn v03_step_tabs_show_page_network_and_console_or_say_why_not() {
    let html = render(ReportLocale::En, ReportAssets::Inline(&images()));
    let replay = replay_part(&html);
    for tab in ["Page", "Network", "Console"] {
        assert!(replay.contains(&format!(">{tab}</button>")), "{tab} tab");
    }
    // Page: step 1 kept its snapshot; page content is escaped text, never markup.
    assert_eq!(item_attr(replay, 1, "data-page"), "1");
    assert!(replay.contains("&lt;img src=x onerror=alert(1)&gt;"));
    assert!(!replay.contains("<img src=x"));
    assert!(replay.contains("button &quot;Sign in&quot; disabled  [r2]"));
    // Step 3 (fill) has no snapshot of its own: the page step 1 left, with a note.
    assert_eq!(item_attr(replay, 3, "data-page"), "1");
    assert!(item_attr(replay, 3, "data-page-note").contains("step #1"));
    assert_eq!(
        replay.matches("data-key=\"1\"").count(),
        2,
        "page and network blocks of step 1, once"
    );
    // Step 4 (upload): the snapshot was dropped and the tab says why.
    assert_eq!(item_attr(replay, 4, "data-page"), "drop-maxSnapshotBytes");
    assert!(replay.contains("The page content after this step was not kept: maxSnapshotBytes"));
    // Network: the three requests started during step 1; step 3 started none.
    assert_eq!(item_attr(replay, 1, "data-net"), "1");
    assert!(replay.contains("ERR_CONNECTION_REFUSED"));
    assert_eq!(item_attr(replay, 3, "data-net"), "none");
    assert!(replay.contains("No request started during or after this step."));
    // Console: the error (seq 5) belongs to step 4.
    assert_eq!(item_attr(replay, 4, "data-con"), "4");
    assert_eq!(item_attr(replay, 1, "data-con"), "none");
    assert!(replay.contains("the evidence keeps errors only"));
    // Without captureSnapshots, a hidden network and a hidden console, each tab says why.
    let mut inputs = inputs();
    inputs.timeline["config"] = json!({"captureFrames": true});
    for entry in inputs.timeline["entries"].as_array_mut().unwrap() {
        entry.as_object_mut().unwrap().remove("snapshot");
    }
    let mut report = build_report(&inputs);
    apply_report_profile(&mut report, ReportProfile::Share);
    let request: ReportExportRequest =
        serde_json::from_value(json!({"sections": {"network": false, "console": false}})).unwrap();
    let options = parse_report_export_options("export", &request).unwrap();
    let (selected, items) = select_report(&report, &options).unwrap();
    let brand = ResolvedBrand::nautaz(crate::brand_fixture(), Some(crate::brand_fixture()));
    let manifest = report_manifest(&selected, &items, &options, ReportLocale::Es, &brand);
    let es = render_selected(&selected, &manifest, ReportLocale::Es);
    let replay = replay_part(&es);
    assert_eq!(item_attr(replay, 1, "data-page"), "off");
    assert!(replay.contains("captureSnapshots:true"));
    assert_eq!(item_attr(replay, 1, "data-net"), "off");
    assert!(replay.contains("El registro de red no forma parte de este informe"));
    assert_eq!(item_attr(replay, 4, "data-con"), "off");
    assert!(replay.contains("La consola no forma parte de este informe"));
}

#[test]
fn v04_steps_link_by_hash_and_the_single_script_moves_by_keyboard() {
    let html = render(ReportLocale::En, ReportAssets::Inline(&images()));
    let replay = replay_part(&html);
    for seq in [1, 3, 4, 6, 7, 8] {
        assert!(
            replay.contains(&format!("id=\"paso-{seq}\" href=\"#paso-{seq}\"")),
            "link of step {seq}"
        );
        assert_eq!(item_attr(replay, seq, "data-kind"), "step");
    }
    // Events and console rows are not steps and have no link.
    assert!(!replay.contains("id=\"paso-2\"") && !replay.contains("id=\"paso-5\""));
    assert_eq!(item_attr(replay, 2, "data-kind"), "event");
    // Still exactly one script, the hashed one; it reads the page and never navigates.
    assert_eq!(html.matches("<script").count(), 1);
    assert!(html.contains(&format!("<script>{REPORT_SCRIPT}</script>")));
    for needed in ["ArrowLeft", "ArrowRight", ":target", "hashchange"] {
        assert!(REPORT_SCRIPT.contains(needed), "{needed}");
    }
    for forbidden in [
        "fetch(",
        "XMLHttpRequest",
        "location",
        "window.open",
        "eval(",
        "innerHTML",
        "insertAdjacentHTML",
        "new Function",
        "import(",
    ] {
        assert!(!REPORT_SCRIPT.contains(forbidden), "{forbidden}");
    }
}

#[test]
fn d3_case_section_shows_the_playwright_file_with_copy_or_says_why_not() {
    let (selected, manifest, _) = prepared(ReportLocale::En);
    let html = render_selected(&selected, &manifest, ReportLocale::En);
    let case = &html[html.find("id=\"case\"").unwrap()..];
    assert!(case.contains("Playwright test (.spec.ts)"));
    assert!(case.contains("<code id=\"case-spec\">"));
    assert!(case.contains("import { test, expect } from &#39;@playwright/test&#39;;"));
    assert!(case.contains("data-copy=\"case-spec\"") && case.contains(">Copy</button>"));
    // Over maxHtmlBytes the file is left out with a note (the rest of the page stays).
    let mut small = manifest.clone();
    small["maxHtmlBytes"] = json!(1024);
    let es = render_selected(&selected, &small, ReportLocale::Es);
    assert!(!es.contains("id=\"case-spec\""));
    assert!(es.contains("El archivo de Playwright se omitió"));
    assert!(es.contains("id=\"replay\""));
}

#[test]
fn s051_diagnostics_show_insights_and_console_shows_the_original_frame_without_source_in_share() {
    for locale in ReportLocale::ALL {
        let html = render(locale, ReportAssets::Relative);
        // Rule titles and hints in the report language, keyed by rule (spec 051).
        assert!(html.contains(locale.text(ReportKey::InsightRuleLcpBreakdown)));
        assert!(html.contains(locale.text(ReportKey::InsightRuleImageDelivery)));
        assert!(html.contains(locale.text(ReportKey::HintLcpLoadTime)));
        assert!(html.contains(locale.text(ReportKey::HintImageDelivery)));
        assert!(html.contains("img.hero") && html.contains("div.promo"));
        assert!(html.contains(locale.text(ReportKey::InsightsTitle)));
        assert!(
            html.contains("Lighthouse"),
            "the note says it is not a Lighthouse score"
        );
        assert!(html.contains("cartTotal \u{2014} src/cart/total.ts:42:9"));
        assert!(html.contains("[notFound]"));
        let anonymous = format!("{} \u{2014} ", locale.text(ReportKey::AnonymousFunction));
        assert!(html.contains(&anonymous), "{anonymous}");
        assert!(!html.contains("PRIVATE-SOURCE"), "share drops source lines");
    }
}

#[test]
fn h11_steps_show_a_handoff_with_its_reason_who_returned_it_and_its_duration() {
    let images = images();
    let html = render(ReportLocale::En, ReportAssets::Inline(&images));
    let row = html
        .split("id=\"event-11\"")
        .nth(1)
        .and_then(|rest| rest.split("</tr>").next())
        .expect("handoff row");
    assert!(row.contains("handoff · returned"), "{row}");
    assert!(
        row.contains("Solve the CAPTCHA and press «Devolver al agente»"),
        "{row}"
    );
    assert!(row.contains("user · ui"), "{row}");
    assert!(row.contains("42"), "{row}");
    assert!(html.contains("class=\"event handoff\""));
}
