use super::*;
use serde_json::json;

fn nautaz_like() -> ReportPalette {
    // Test fixture with the Nautaz light roles (the real defaults come from nautaz-theme).
    ReportPalette {
        primary: Rgb::new(0x23, 0x6F, 0x7A),
        on_primary: Rgb::new(0xF6, 0xF8, 0xF7),
        accent: Rgb::new(0xD6, 0xAE, 0x60),
        text: Rgb::new(0x17, 0x2A, 0x30),
        text_muted: Rgb::new(0x49, 0x63, 0x6C),
        background: Rgb::new(0xF6, 0xF8, 0xF7),
        surface: Rgb::new(0xFF, 0xFF, 0xFF),
        surface_muted: Rgb::new(0xE7, 0xEE, 0xF0),
        border: Rgb::new(0xCB, 0xD7, 0xDB),
        danger: Rgb::new(0xB2, 0x3C, 0x35),
        warning: Rgb::new(0x85, 0x5A, 0x16),
        info: Rgb::new(0x28, 0x5F, 0x99),
        series: Rgb::new(0x10, 0x3E, 0x48),
        pass: Rgb::new(0x23, 0x6F, 0x7A),
    }
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

fn no_logos(_: &str) -> Result<Vec<u8>, CommandError> {
    panic!("no logo expected")
}

#[test]
fn e01_brand_parses_a_full_file_and_rejects_unknown_keys() {
    let request = parse_report_brand(&json!({
        "schema": "nautaz.report-brand/v1",
        "issuer": {"name": "Acme QA", "logo": "/srv/brand/acme.png", "url": "https://acme.example"},
        "recipient": {"name": "Cliente S.A."},
        "colors": {"primary": "#0B4F8A", "background": "#FFFFFF"},
        "footer": "Confidential",
        "locale": "es"
    }))
    .unwrap();
    assert_eq!(request.issuer.as_ref().unwrap().name, "Acme QA");
    assert_eq!(
        request.issuer.as_ref().unwrap().logo.as_deref(),
        Some("/srv/brand/acme.png")
    );
    assert_eq!(request.recipient.as_ref().unwrap().logo, None);
    assert_eq!(request.colors["primary"], Rgb::new(0x0B, 0x4F, 0x8A));
    assert_eq!(request.locale, Some(ReportLocale::Es));
    for bad in [
        json!({"schema": "nautaz.report-brand/v2"}),
        json!({"issuer": {"name": "A"}, "extra": 1}),
        json!({"issuer": {"name": ""}}),
        json!({"issuer": {"name": "A", "logo": "relative.png"}}),
        json!({"issuer": {"name": "A", "logo": "/a/../etc/passwd"}}),
        json!({"colors": {"primary": "red"}}),
        json!({"colors": {"primary": "#12345"}}),
        json!({"colors": {"primary": "#GG0000"}}),
        json!({"colors": {"link": "#000000"}}),
        json!({"footer": "x".repeat(MAX_BRAND_TEXT_CHARS + 1)}),
        json!({"locale": "fr"}),
    ] {
        assert!(parse_report_brand(&bad).is_err(), "{bad}");
    }
}

#[test]
fn e01_brand_low_contrast_is_adjusted_to_the_nearest_passing_shade_with_a_warning() {
    let request = parse_report_brand(
        &json!({"colors": {"text": "#999999", "background": "#FFFFFF", "surface": "#FFFFFF"}}),
    )
    .unwrap();
    let brand = resolve_report_brand(&request, &nautaz_like(), None, no_logos).unwrap();
    assert!(brand.light.text.contrast(Rgb::new(0xFF, 0xFF, 0xFF)) >= 4.5);
    // Nearest passing shade: darker gray, not black.
    assert_ne!(brand.light.text, Rgb::new(0, 0, 0));
    assert_eq!(brand.warnings.len(), 1, "{:?}", brand.warnings);
    assert_eq!(brand.warnings[0]["pair"], "text/background");
    assert_eq!(brand.warnings[0]["given"], "#999999");
    assert!(brand.warnings[0]["ratio"].as_f64().unwrap() < 4.5);
    assert!(brand.warnings[0]["adjustedRatio"].as_f64().unwrap() >= 4.5);
    assert_eq!(brand.summary()["warnings"][0]["pair"], "text/background");

    let request = parse_report_brand(&json!({"colors": {"primary": "#F0F0F0"}})).unwrap();
    let brand = resolve_report_brand(&request, &nautaz_like(), None, no_logos).unwrap();
    assert_eq!(brand.warnings[0]["pair"], "primary/background");
    assert!(brand.light.primary.contrast(brand.light.background) >= 4.5);
    // No shade can pass against two clashing backgrounds: rejected, naming the pair.
    let request =
        parse_report_brand(&json!({"colors": {"surface": "#B23C35", "background": "#FFFFFF"}}))
            .unwrap();
    let error = resolve_report_brand(&request, &nautaz_like(), None, no_logos).unwrap_err();
    assert_eq!(error.code, "INVALID_BRAND");
    assert!(
        error.details.unwrap()["pair"]
            .as_str()
            .unwrap()
            .contains('/')
    );
    // A passing brand has no warnings.
    let request = parse_report_brand(&json!({"colors": {"primary": "#0B4F8A"}})).unwrap();
    assert!(
        resolve_report_brand(&request, &nautaz_like(), None, no_logos)
            .unwrap()
            .warnings
            .is_empty()
    );
}

#[test]
fn e01_status_pass_is_reserved_and_never_follows_the_brand_primary() {
    let request = parse_report_brand(&json!({"colors": {"primary": "#0055AA"}})).unwrap();
    let brand = resolve_report_brand(&request, &nautaz_like(), None, no_logos).unwrap();
    assert_eq!(brand.light.primary, Rgb::new(0x00, 0x55, 0xAA));
    assert_eq!(brand.light.pass, nautaz_like().pass);
    assert!(brand.light.css_vars().contains("--pass:#236F7A;"));
    // A pale surface still keeps the status mark visible (3:1 for graphics).
    let pale = parse_report_brand(&json!({"colors": {"surface": "#2A7F8A"}})).unwrap();
    let brand = resolve_report_brand(&pale, &nautaz_like(), None, no_logos).unwrap();
    assert!(brand.light.pass.contrast(brand.light.surface) >= 3.0);
}

#[test]
fn e01_brand_on_primary_is_black_or_white_by_contrast() {
    let dark = parse_report_brand(&json!({"colors": {"primary": "#0B4F8A"}})).unwrap();
    let brand =
        resolve_report_brand(&dark, &nautaz_like(), Some(&nautaz_like()), no_logos).unwrap();
    assert!(brand.custom);
    assert_eq!(brand.light.on_primary, Rgb::new(0xFF, 0xFF, 0xFF));
    // A custom palette has no dark variant (the company colors are light-only).
    assert!(brand.dark.is_none());
    let request = parse_report_brand(&json!({
        "colors": {"primary": "#7A4B00", "background": "#FFFFFF", "text": "#000000", "surface": "#FFFFFF"}
    }))
    .unwrap();
    let brand = resolve_report_brand(&request, &nautaz_like(), None, no_logos).unwrap();
    assert_eq!(brand.light.on_primary, Rgb::new(0xFF, 0xFF, 0xFF));
    assert_eq!(brand.light.text_muted, brand.light.text);
}

#[test]
fn e01_brand_without_colors_keeps_nautaz_palettes_and_names_logos() {
    let request = parse_report_brand(&json!({
        "issuer": {"name": "Acme", "logo": "/l/acme.png"},
        "recipient": {"name": "Client", "logo": "/l/client.png"}
    }))
    .unwrap();
    let mut asked = Vec::new();
    let brand = resolve_report_brand(&request, &nautaz_like(), Some(&nautaz_like()), |path| {
        asked.push(path.to_string());
        Ok(PNG.to_vec())
    })
    .unwrap();
    assert_eq!(asked, vec!["/l/acme.png", "/l/client.png"]);
    assert!(brand.custom);
    assert_eq!(brand.light, nautaz_like());
    assert!(brand.dark.is_some());
    let logo = brand.issuer.as_ref().unwrap().logo.as_ref().unwrap();
    assert_eq!(logo.mime, "image/png");
    assert_eq!(logo.sha256, crate::sha256_hex(PNG));
    let summary = brand.summary();
    assert_eq!(summary["custom"], true);
    assert_eq!(summary["issuer"]["logo"]["sha256"], crate::sha256_hex(PNG));
    assert_eq!(summary["colors"]["primary"], "#236F7A");
}

#[test]
fn e01_logo_sniffing_by_magic_bytes_and_size() {
    assert_eq!(sniff_brand_logo(PNG).unwrap(), "image/png");
    assert_eq!(
        sniff_brand_logo(b"\xFF\xD8\xFF\xE0rest").unwrap(),
        "image/jpeg"
    );
    assert_eq!(
        sniff_brand_logo(b"RIFF\0\0\0\0WEBPVP8 ").unwrap(),
        "image/webp"
    );
    assert_eq!(
        sniff_brand_logo(
            b"\xEF\xBB\xBF<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>"
        )
        .unwrap(),
        "image/svg+xml"
    );
    assert_eq!(
        sniff_brand_logo(b"<svg viewBox='0 0 1 1'/>").unwrap(),
        "image/svg+xml"
    );
    assert_eq!(
        sniff_brand_logo(b"<html><body>no</body></html>")
            .unwrap_err()
            .code,
        "BRAND_LOGO_INVALID"
    );
    assert_eq!(
        sniff_brand_logo(b"GIF89a").unwrap_err().code,
        "BRAND_LOGO_INVALID"
    );
    let mut big = PNG.to_vec();
    big.resize(MAX_BRAND_LOGO_BYTES as usize + 1, 0);
    assert_eq!(
        sniff_brand_logo(&big).unwrap_err().code,
        "BRAND_LOGO_TOO_LARGE"
    );
    assert_eq!(
        sniff_brand_logo(b"").unwrap_err().code,
        "BRAND_LOGO_INVALID"
    );
}

#[test]
fn e01_nautaz_default_brand_summary_and_symbol() {
    let brand = ResolvedBrand::nautaz(nautaz_like(), Some(nautaz_like()));
    assert!(!brand.custom);
    assert!(brand.issuer.is_none());
    assert_eq!(brand.summary()["custom"], false);
    // The master symbol, unaltered (brand rule: never redraw it).
    assert!(
        NAUTAZ_SYMBOL_SVG.contains("M18 70 V36 Q18 18 36 18 H70 L58 34 H44 Q34 34 34 44 V58 Z")
    );
    assert!(NAUTAZ_SYMBOL_INVERSE_SVG.contains("#F6F8F7"));
    validate_report_palette(&nautaz_like()).unwrap();
}

#[test]
fn e01_palette_css_uses_validated_hex_only() {
    let css = nautaz_like().css_vars();
    assert!(css.contains("--primary:#236F7A;"));
    assert!(css.contains("--on-primary:#F6F8F7;"));
    assert!(!css.contains('<'));
}

#[test]
fn e01_the_skill_brand_example_parses() {
    let example: Value = serde_json::from_str(include_str!(
        "../../../../skills/nautaz-browser/assets/report-brand.example.json"
    ))
    .unwrap();
    let request = parse_report_brand(&example).unwrap();
    assert_eq!(request.issuer.unwrap().name, "Acme QA");
    assert_eq!(request.locale, Some(ReportLocale::En));
}
