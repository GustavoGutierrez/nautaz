use super::*;
use serde_json::json;

const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn code<T: std::fmt::Debug>(r: Result<T, CommandError>) -> String {
    r.unwrap_err().code
}

/// Patch with logo sources already replaced by stored names (what the runtime does).
fn patch(value: Value) -> BrandPatch {
    parse_brand_patch(&value).unwrap()
}

fn acme() -> BrandPatch {
    patch(json!({
        "name": "Acme QA",
        "issuer": {"name": "Acme", "url": "https://acme.example", "logo": format!("{SHA_A}.png")},
        "colors": {"primary": "#0055AA"},
        "locale": "es"
    }))
}

#[test]
fn e01_brand_ids_are_slugs_and_nautaz_is_reserved() {
    for good in ["acme", "globex-2", "a", &"x".repeat(40)] {
        validate_brand_id(good).unwrap();
    }
    for bad in [
        "",
        "Acme",
        "acme_qa",
        "acme qa",
        "á",
        &"x".repeat(41),
        "../x",
    ] {
        assert_eq!(code(validate_brand_id(bad)), "INVALID_ARGUMENT", "{bad:?}");
    }
    let mut store = ReportBrandStore::default();
    assert_eq!(code(store.set("nautaz", acme())), "BRAND_READ_ONLY");
    assert_eq!(code(store.delete("nautaz")), "BRAND_READ_ONLY");
    assert_eq!(code(store.reset("nautaz", None)), "BRAND_READ_ONLY");
}

#[test]
fn e01_set_creates_then_merges_partially_and_null_removes() {
    let mut store = ReportBrandStore::default();
    assert!(store.set("acme", acme()).unwrap());
    assert!(
        !store
            .set(
                "acme",
                patch(json!({"colors": {"accent": "#FFAA00"}, "footer": "Confidential"}))
            )
            .unwrap()
    );
    let brand = &store.brands["acme"];
    assert_eq!(brand.name, "Acme QA");
    assert_eq!(brand.colors.len(), 2);
    assert_eq!(
        brand.issuer.as_ref().unwrap().url.as_deref(),
        Some("https://acme.example")
    );
    store
        .set(
            "acme",
            patch(json!({"issuer": {"url": null}, "colors": {"primary": null}, "footer": null})),
        )
        .unwrap();
    let brand = &store.brands["acme"];
    assert_eq!(brand.issuer.as_ref().unwrap().url, None);
    assert_eq!(brand.issuer.as_ref().unwrap().name, "Acme");
    assert!(!brand.colors.contains_key("primary"));
    assert_eq!(brand.footer, None);
    // A new brand without name takes its id; a new party needs a name.
    store.set("globex", patch(json!({}))).unwrap();
    assert_eq!(store.brands["globex"].name, "globex");
    assert_eq!(
        code(store.set("globex", patch(json!({"recipient": {"url": "https://x"}})))),
        "INVALID_BRAND"
    );
    // Round trip through the file format.
    let again = ReportBrandStore::parse(&store.to_json()).unwrap();
    assert_eq!(again, store);
    assert_eq!(store.to_json()["schema"], REPORT_BRANDS_SCHEMA);
}

#[test]
fn e01_patches_are_validated() {
    for bad in [
        json!({"colors": {"primary": "blue"}}),
        json!({"colors": {"danger": "#000000"}}),
        json!({"name": ""}),
        json!({"issuer": {"name": "A", "logo": "/abs/logo.png"}}),
        json!({"unknown": 1}),
        json!({"locale": "fr"}),
    ] {
        let parsed = parse_brand_patch(&bad).and_then(|p| {
            let mut store = ReportBrandStore::default();
            store.set("x", p).map(|_| ())
        });
        assert!(parsed.is_err(), "{bad}");
    }
    // Logo sources are mapped by the runtime before `set`.
    let mut raw =
        parse_brand_patch(&json!({"issuer": {"name": "A", "logo": "/tmp/a.png"}})).unwrap();
    assert_eq!(raw.logo_sources(), vec!["/tmp/a.png".to_string()]);
    raw.map_logos(|_| Ok(format!("{SHA_B}.svg"))).unwrap();
    let mut store = ReportBrandStore::default();
    store.set("a", raw).unwrap();
    assert_eq!(
        store.brands["a"].issuer.as_ref().unwrap().logo.as_deref(),
        Some(&*format!("{SHA_B}.svg"))
    );
}

#[test]
fn e01_limit_of_saved_brands() {
    let mut store = ReportBrandStore::default();
    for i in 0..MAX_SAVED_BRANDS {
        store.set(&format!("b{i}"), patch(json!({}))).unwrap();
    }
    assert_eq!(code(store.set("one-more", patch(json!({})))), "BRAND_LIMIT");
    // Updating an existing one still works at the limit.
    store.set("b0", patch(json!({"footer": "x"}))).unwrap();
}

#[test]
fn e01_default_handling_and_deleting_the_default() {
    let mut store = ReportBrandStore::default();
    store.set("acme", acme()).unwrap();
    store
        .set("globex", patch(json!({"name": "Globex"})))
        .unwrap();
    assert_eq!(code(store.set_default(Some("initech"))), "BRAND_NOT_FOUND");
    store.set_default(Some("acme")).unwrap();
    assert_eq!(store.default.as_deref(), Some("acme"));
    store.set_default(Some("nautaz")).unwrap();
    assert_eq!(store.default, None);
    store.set_default(Some("globex")).unwrap();
    store.set_default(None).unwrap();
    assert_eq!(store.default, None);
    store.set_default(Some("globex")).unwrap();
    assert!(store.delete("globex").unwrap(), "default cleared");
    assert_eq!(store.default, None);
    assert!(!store.delete("acme").unwrap());
    assert_eq!(code(store.delete("acme")), "BRAND_NOT_FOUND");
}

#[test]
fn e01_reset_whole_brand_or_fields() {
    let mut store = ReportBrandStore::default();
    store.set("acme", acme()).unwrap();
    store
        .set(
            "acme",
            patch(json!({"footer": "f", "colors": {"accent": "#FFAA00"}})),
        )
        .unwrap();
    store
        .reset(
            "acme",
            Some(&[
                "colors.primary".into(),
                "footer".into(),
                "issuer.logo".into(),
            ]),
        )
        .unwrap();
    let brand = &store.brands["acme"];
    assert_eq!(brand.colors.keys().collect::<Vec<_>>(), vec!["accent"]);
    assert_eq!(brand.footer, None);
    assert_eq!(brand.issuer.as_ref().unwrap().logo, None);
    assert_eq!(
        code(store.reset("acme", Some(&["nope".into()]))),
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        code(store.reset("acme", Some(&["name".into()]))),
        "INVALID_ARGUMENT"
    );
    store.reset("acme", None).unwrap();
    let brand = &store.brands["acme"];
    assert_eq!(brand.name, "Acme QA");
    assert_eq!(brand, &SavedBrand::named("Acme QA"));
    assert_eq!(code(store.reset("initech", None)), "BRAND_NOT_FOUND");
}

#[test]
fn e01_shared_logos_are_kept_while_any_brand_references_them() {
    let mut store = ReportBrandStore::default();
    store.set("acme", acme()).unwrap();
    store
        .set("globex", patch(json!({"recipient": {"name": "G", "logo": format!("{SHA_A}.png")}, "issuer": {"name": "I", "logo": format!("{SHA_B}.png")}})))
        .unwrap();
    let on_disk = vec![
        format!("{SHA_A}.png"),
        format!("{SHA_B}.png"),
        "stray.tmp".to_string(),
        format!("{SHA_B}.svg"),
    ];
    assert_eq!(
        store.unreferenced_logos(&on_disk),
        vec![format!("{SHA_B}.svg")]
    );
    store.delete("acme").unwrap();
    assert!(
        store.unreferenced_logos(&on_disk).len() == 1,
        "A still used by globex"
    );
    store.delete("globex").unwrap();
    assert_eq!(store.unreferenced_logos(&on_disk).len(), 3);
}

#[test]
fn e01_export_selection_precedence_and_unknown_id() {
    let mut store = ReportBrandStore::default();
    store.set("acme", acme()).unwrap();
    store
        .set("globex", patch(json!({"name": "Globex"})))
        .unwrap();
    // No param, no default: built-in.
    assert_eq!(store.select(None).unwrap().map(|(id, _)| id), None);
    store.set_default(Some("acme")).unwrap();
    assert_eq!(store.select(None).unwrap().map(|(id, _)| id), Some("acme"));
    assert_eq!(
        store.select(Some("globex")).unwrap().map(|(id, _)| id),
        Some("globex")
    );
    assert_eq!(
        store.select(Some("nautaz")).unwrap().map(|(id, _)| id),
        None
    );
    assert_eq!(code(store.select(Some("initech"))), "BRAND_NOT_FOUND");
}

#[test]
fn e01_saved_brand_becomes_a_request_with_stored_logo_names() {
    let mut store = ReportBrandStore::default();
    store.set("acme", acme()).unwrap();
    let request = store.brands["acme"].to_request();
    assert_eq!(request.locale, Some(ReportLocale::Es));
    assert_eq!(
        request.issuer.unwrap().logo.as_deref(),
        Some(&*format!("{SHA_A}.png"))
    );
    assert!(is_stored_logo_name(&format!("{SHA_A}.png")));
    for bad in ["x.png", "../a.png", &format!("{SHA_A}.gif"), SHA_A] {
        assert!(!is_stored_logo_name(bad), "{bad}");
    }
    assert_eq!(
        stored_logo_name(SHA_A, "image/svg+xml"),
        format!("{SHA_A}.svg")
    );
}

#[test]
fn e01_brand_view_shows_sources_contrast_and_adjustments() {
    let mut store = ReportBrandStore::default();
    store
        .set(
            "pale",
            patch(json!({"name": "Pale", "colors": {"primary": "#AACCEE"}})),
        )
        .unwrap();
    let saved = &store.brands["pale"];
    let light = crate::brand_fixture();
    let resolved = resolve_report_brand(
        &saved.to_request(),
        &light,
        Some(&light),
        |_| unreachable!(),
    )
    .unwrap();
    let view = report_brand_view("pale", Some(saved), &resolved, false);
    assert_eq!(view["id"], "pale");
    assert_eq!(view["readOnly"], false);
    assert_eq!(view["fields"]["colors"]["primary"]["source"], "saved");
    assert_eq!(view["fields"]["colors"]["primary"]["requested"], "#AACCEE");
    assert_ne!(view["fields"]["colors"]["primary"]["used"], "#AACCEE");
    assert_eq!(view["fields"]["colors"]["text"]["source"], "default");
    assert_eq!(view["fields"]["footer"]["source"], "default");
    assert_eq!(view["warnings"][0]["code"], "brandingWarning");
    assert!(
        view["contrast"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["pass"] == true)
    );
    let builtin = report_brand_view(
        BUILTIN_BRAND_ID,
        None,
        &ResolvedBrand::nautaz(light, Some(light)),
        true,
    );
    assert_eq!(builtin["readOnly"], true);
    assert_eq!(builtin["default"], true);
    assert_eq!(builtin["name"], "Nautaz");
}
