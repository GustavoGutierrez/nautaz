use super::*;
use nautaz_protocol::Rgb;

fn palette() -> ReportPalette {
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

struct Env {
    root: PathBuf,
    files: BrandFiles,
}

fn env() -> Env {
    let root = std::env::temp_dir().join(format!("nautaz-brands-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(root.join("uploads")).unwrap();
    std::fs::create_dir_all(root.join("outside")).unwrap();
    let files = BrandFiles {
        config_dir: root.join("config"),
        uploads: Some(root.join("uploads")),
        light: palette(),
        dark: palette(),
    };
    Env { root, files }
}

fn png(seed: u8) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend([seed; 16]);
    bytes
}

fn q(value: Value) -> ArtifactsQuery {
    let query: ArtifactsQuery = serde_json::from_value(value).unwrap();
    query.validate().unwrap();
    query
}

fn logos(env: &Env) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(env.files.config_dir.join(REPORT_BRAND_LOGO_DIR))
            .map(|d| {
                d.filter_map(|e| e.ok()?.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn s044_set_copies_logos_by_content_and_shares_them() {
    let env = env();
    let logo = env.root.join("outside/acme.png");
    std::fs::write(&logo, png(1)).unwrap();
    let logo = logo.display().to_string();
    let out = env
        .files
        .execute(&q(json!({"action": "setReportBrand", "id": "acme",
            "brand": {"name": "Acme", "issuer": {"name": "Acme", "logo": logo}}})))
        .unwrap();
    assert_eq!(out["created"], true);
    assert_eq!(out["brand"]["fields"]["issuer"]["source"], "saved");
    env.files
        .execute(&q(json!({"action": "setReportBrand", "id": "globex",
            "brand": {"recipient": {"name": "Acme", "logo": logo}}})))
        .unwrap();
    let stored = logos(&env);
    assert_eq!(stored.len(), 1, "same bytes stored once: {stored:?}");
    // The file holds a 0600 copy; the brands file is 0600 too.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [
            env.files
                .config_dir
                .join(REPORT_BRAND_LOGO_DIR)
                .join(&stored[0]),
            env.files.config_dir.join(REPORT_BRANDS_FILE),
        ] {
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
    // Deleting one brand keeps the shared copy; deleting the other removes it.
    env.files
        .execute(&q(json!({"action": "deleteReportBrand", "id": "acme"})))
        .unwrap();
    assert_eq!(logos(&env).len(), 1);
    let out = env
        .files
        .execute(&q(json!({"action": "deleteReportBrand", "id": "globex"})))
        .unwrap();
    assert_eq!(out["removedLogos"].as_array().unwrap().len(), 1);
    assert!(logos(&env).is_empty());
    // Replacing a logo cleans the old copy.
    std::fs::write(env.root.join("outside/b.png"), png(2)).unwrap();
    env.files
        .execute(&q(json!({"action": "setReportBrand", "id": "acme", "brand": {"issuer": {"name": "A", "logo": logo}}})))
        .unwrap();
    env.files
        .execute(&q(json!({"action": "setReportBrand", "id": "acme",
            "brand": {"issuer": {"logo": env.root.join("outside/b.png").display().to_string()}}})))
        .unwrap();
    assert_eq!(logos(&env).len(), 1);
    env.files
        .execute(&q(
            json!({"action": "resetReportBrand", "id": "acme", "fields": ["issuer.logo"]}),
        ))
        .unwrap();
    assert!(logos(&env).is_empty());
}

#[test]
fn s044_uploads_root_only_accepts_files_of_the_uploads_folder() {
    let env = env();
    std::fs::write(env.root.join("uploads/logo.png"), png(3)).unwrap();
    std::fs::write(env.root.join("outside/logo.png"), png(4)).unwrap();
    env.files
        .execute(&q(
            json!({"action": "setReportBrand", "id": "acme", "logoRoot": "uploads",
            "brand": {"issuer": {"name": "Acme", "logo": "logo.png"}}}),
        ))
        .unwrap();
    for bad in [
        env.root.join("outside/logo.png").display().to_string(),
        "../outside/logo.png".to_string(),
    ] {
        let err = env
            .files
            .execute(&q(
                json!({"action": "setReportBrand", "id": "acme", "logoRoot": "uploads",
                "brand": {"issuer": {"logo": bad}}}),
            ))
            .unwrap_err();
        assert_eq!(err.code, "PATH_NOT_ALLOWED", "{bad}");
    }
    // Without uploads root a relative path is refused too (CLI paths are absolute).
    let err = env
        .files
        .execute(&q(json!({"action": "setReportBrand", "id": "acme", "brand": {"issuer": {"logo": "logo.png"}}})))
        .unwrap_err();
    assert_eq!(err.code, "INVALID_BRAND");
    // Nothing changed by the failures.
    assert_eq!(logos(&env).len(), 1);
}

#[test]
fn s044_invalid_logo_and_preview_write_nothing() {
    let env = env();
    std::fs::write(env.root.join("outside/x.gif"), b"GIF89a....").unwrap();
    let err = env
        .files
        .execute(&q(json!({"action": "setReportBrand", "id": "acme",
            "brand": {"issuer": {"name": "A", "logo": env.root.join("outside/x.gif").display().to_string()}}})))
        .unwrap_err();
    assert_eq!(err.code, "BRAND_LOGO_INVALID");
    std::fs::write(env.root.join("outside/ok.png"), png(5)).unwrap();
    let view = env
        .files
        .execute(&q(json!({"action": "previewReportBrand",
            "brand": {"issuer": {"name": "A", "logo": env.root.join("outside/ok.png").display().to_string()}, "colors": {"primary": "#AACCEE"}}})))
        .unwrap();
    assert_eq!(view["dryRun"], true);
    assert_eq!(view["warnings"][0]["code"], "brandingWarning");
    assert!(!env.files.config_dir.join(REPORT_BRANDS_FILE).exists());
    assert!(logos(&env).is_empty());
}

#[test]
fn s044_list_default_and_export_precedence() {
    let env = env();
    let list = env
        .files
        .execute(&q(json!({"action": "reportBrands"})))
        .unwrap();
    assert_eq!(list["default"], "nautaz");
    assert_eq!(list["brands"][0]["id"], "nautaz");
    let (brand, _) = env.files.for_export(None).unwrap();
    assert_eq!((brand.id.as_str(), brand.source), ("nautaz", "builtin"));
    env.files
        .execute(&q(json!({"action": "setReportBrand", "id": "acme", "brand": {"name": "Acme", "footer": "A", "locale": "es"}})))
        .unwrap();
    env.files
        .execute(&q(
            json!({"action": "setReportBrand", "id": "globex", "brand": {"name": "Globex"}}),
        ))
        .unwrap();
    env.files
        .execute(&q(json!({"action": "setDefaultReportBrand", "id": "acme"})))
        .unwrap();
    let (brand, locale) = env.files.for_export(None).unwrap();
    assert_eq!(
        (brand.id.as_str(), brand.source, locale),
        ("acme", "saved", Some(ReportLocale::Es))
    );
    let (brand, _) = env.files.for_export(Some(&json!("globex"))).unwrap();
    assert_eq!(brand.id, "globex");
    let (brand, _) = env.files.for_export(Some(&json!("nautaz"))).unwrap();
    assert_eq!(brand.id, "nautaz");
    let (brand, _) = env
        .files
        .for_export(Some(&json!({"footer": "inline"})))
        .unwrap();
    assert_eq!((brand.id.as_str(), brand.source), ("inline", "param"));
    assert_eq!(
        env.files
            .for_export(Some(&json!("initech")))
            .unwrap_err()
            .code,
        "BRAND_NOT_FOUND"
    );
    // Deleting the default falls back to the built-in brand.
    let out = env
        .files
        .execute(&q(json!({"action": "deleteReportBrand", "id": "acme"})))
        .unwrap();
    assert_eq!(out["defaultCleared"], true);
    assert_eq!(env.files.for_export(None).unwrap().0.id, "nautaz");
    assert_eq!(
        env.files
            .execute(&q(
                json!({"action": "setReportBrand", "id": "nautaz", "brand": {}})
            ))
            .unwrap_err()
            .code,
        "BRAND_READ_ONLY"
    );
    // A broken file is reported, never overwritten.
    std::fs::write(env.files.config_dir.join(REPORT_BRANDS_FILE), b"{oops").unwrap();
    assert_eq!(
        env.files
            .execute(&q(json!({"action": "reportBrands"})))
            .unwrap_err()
            .code,
        "BRAND_STORE_INVALID"
    );
}
