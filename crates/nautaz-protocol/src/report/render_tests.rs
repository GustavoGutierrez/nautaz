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
