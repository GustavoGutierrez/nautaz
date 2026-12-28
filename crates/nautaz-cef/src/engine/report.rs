//! Spec 044-A (E01–E02): portable report of an evidence session on the CEF engine.
//!
//! `evidence exportPreview` returns the export manifest without writing; `evidence export`
//! with report options (and the plain `export`, next to its 038 files) writes
//! `report.html` + `ctrf-report.json`, or `report.zip` above `maxHtmlBytes`. Everything
//! that decides the contents is pure (`nautaz_protocol::report`); this module only gathers
//! inputs (timeline, files, conditions, resources) and writes the outputs.

use super::{CommandError, Engine, evidence_dir, unix_time_ms};
use nautaz_protocol::{
    ArtifactKind, CTRF_FILE_NAME, CtrfAssets, ReportAssets, ReportAttachment,
    ReportAttachmentLocation, ReportExportRequest, ReportFormat, ReportInputs, ReportLocale,
    ReportRender, ResourceQuery, SARIF_FILE_NAME, apply_report_profile, build_report,
    check_report_expectation, compare_runs, comparison_side, ctrf_report, diagnostics_document,
    parse_report_export_options, render_report_html, report_asset_path, report_attachment_sources,
    report_manifest, resolve_report_format, sarif_report, select_report, sha256_hex,
    write_stored_zip,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Largest attachment read into a report (frames and diffs are far smaller).
const MAX_REPORT_ATTACHMENT_BYTES: u64 = 64 * 1024 * 1024;
/// Resource records read for the network summary (the buffer keeps 2 000).
const REPORT_RESOURCE_PAGE: u32 = 500;

static PRODUCT_VERSION: OnceLock<String> = OnceLock::new();

/// Product version shown in reports (the root crate's version; set once at startup).
pub fn set_product_version(version: &str) {
    let _ = PRODUCT_VERSION.set(version.to_string());
}

pub(crate) fn product_version() -> &'static str {
    PRODUCT_VERSION
        .get()
        .map_or(env!("CARGO_PKG_VERSION"), String::as_str)
}

fn chromium_version() -> String {
    format!(
        "{}.{}.{}.{}",
        cef::sys::CHROME_VERSION_MAJOR,
        cef::sys::CHROME_VERSION_MINOR,
        cef::sys::CHROME_VERSION_BUILD,
        cef::sys::CHROME_VERSION_PATCH
    )
}

fn environment() -> Value {
    let (major, minor, patch) = crate::CEF_VERSION;
    let release = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|s| s.trim().to_string());
    json!({
        "product": {"name": "Nautaz Browser", "version": product_version()},
        "engine": {"name": "cef", "cef": format!("{major}.{minor}.{patch}"), "chromium": chromium_version(), "build": crate::bootstrap::engine_identity().build},
        "os": {"platform": std::env::consts::OS, "arch": std::env::consts::ARCH, "release": release},
    })
}

/// Canonical `path` when it is a regular file inside one of `roots` (never a link).
fn file_under(path: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_REPORT_ATTACHMENT_BYTES {
        return None;
    }
    let canonical = path.canonicalize().ok()?;
    roots
        .iter()
        .filter_map(|root| root.canonicalize().ok())
        .any(|root| canonical.starts_with(root))
        .then_some(canonical)
}

fn read_png(path: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    bytes.starts_with(b"\x89PNG\r\n\x1a\n").then_some(bytes)
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), CommandError> {
    use std::io::Write;
    let fail = |error: std::io::Error| {
        CommandError::new(
            "REPORT_EXPORT_FAILED",
            format!("cannot write {}: {error}", path.display()),
        )
    };
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp).map_err(fail)?;
    file.write_all(bytes).map_err(fail)?;
    file.sync_all().map_err(fail)?;
    drop(file);
    std::fs::rename(&tmp, path).map_err(|error| {
        let _ = std::fs::remove_file(&tmp);
        fail(error)
    })
}

/// What one export would write.
struct Prepared {
    selected: Value,
    manifest: Value,
    brand: nautaz_protocol::ResolvedBrand,
    locale: ReportLocale,
    options: nautaz_protocol::ReportExportOptions,
    images: BTreeMap<String, Vec<u8>>,
    dir: PathBuf,
}

impl Engine {
    fn prepare_report(
        &mut self,
        space: &str,
        action: &str,
        request: &ReportExportRequest,
    ) -> Result<Prepared, CommandError> {
        let options = parse_report_export_options(action, request)?;
        self.harvest_evidence(space);
        let recorder = self.evidence.get(space).ok_or_else(|| {
            CommandError::new(
                "NO_EVIDENCE",
                "No evidence session in this space; start one with action start",
            )
        })?;
        let dir = evidence_dir(&recorder.id);
        let (mono_start, unix_start) = recorder.clocks();
        let mut timeline = recorder.timeline_document();
        let page = self.pages.get(space).ok_or("Unknown space")?;
        let (conditions, network) = {
            let surface = page.shared.lock().unwrap();
            let state = &surface.state;
            state.secrets.scrub_value(&mut timeline);
            let emulation = serde_json::to_value(&state.emulation).unwrap_or(Value::Null);
            let mut kept = serde_json::Map::new();
            for (key, value) in emulation.as_object().into_iter().flatten() {
                if !matches!(key.as_str(), "network" | "cpuThrottling" | "dpr") && !value.is_null()
                {
                    kept.insert(key.clone(), value.clone());
                }
            }
            let conditions = json!({
                "viewport": {"width": state.viewport.width, "height": state.viewport.height,
                             "dpr": state.emulation.dpr.unwrap_or(1.0)},
                "emulation": kept,
                "network": emulation["network"],
                "cpuThrottling": emulation["cpuThrottling"],
            });
            // Resource records use the process-monotonic clock (spec 044-C fix: the
            // session start on that clock, then wall clock for the report's time axis).
            let since = Some(mono_start);
            let mut records = Vec::new();
            let mut cursor = 0u32;
            let mut summary = Value::Null;
            let mut next = Value::Null;
            loop {
                let mut page = state.resources.query(&ResourceQuery {
                    since,
                    cursor,
                    limit: REPORT_RESOURCE_PAGE,
                    resource_type: None,
                    status: None,
                    url_contains: None,
                    summary_only: false,
                });
                if summary.is_null() {
                    summary = page["summary"].take();
                }
                records.extend(page["records"].as_array().cloned().unwrap_or_default());
                match page["nextCursor"].as_u64() {
                    Some(c) if records.len() < nautaz_protocol::MAX_RESOURCES => cursor = c as u32,
                    Some(_) => {
                        next = json!(cursor);
                        break;
                    }
                    None => break,
                }
            }
            for record in &mut records {
                if let Some(mono) = record["startedAtMs"].as_u64() {
                    record["startedAtMs"] = json!(unix_start + mono.saturating_sub(mono_start));
                }
            }
            let mut network = json!({"summary": summary, "records": records, "nextCursor": next});
            state.secrets.scrub_value(&mut network);
            (conditions, network)
        };
        // Attachments: frames inside the bundle; expect images only from Nautaz's folders.
        let image_roots = [
            nautaz_runtime::artifact_dirs::dir(ArtifactKind::Screenshots),
            nautaz_runtime::artifact_dirs::dir(ArtifactKind::Baselines),
        ];
        let mut attachments = Vec::new();
        let mut images = BTreeMap::new();
        for source in report_attachment_sources(&timeline) {
            let path = match &source.location {
                ReportAttachmentLocation::Bundle(rel) => {
                    file_under(&dir.join(rel), std::slice::from_ref(&dir))
                }
                ReportAttachmentLocation::File(abs) => file_under(Path::new(abs), &image_roots),
            };
            match path.as_deref().and_then(read_png) {
                Some(bytes) => {
                    attachments.push(ReportAttachment::found(
                        &source.id,
                        source.kind,
                        source.seq,
                        "image/png",
                        bytes.len() as u64,
                        &sha256_hex(&bytes),
                    ));
                    images.insert(source.id.clone(), bytes);
                }
                None => attachments.push(ReportAttachment::missing(
                    &source.id,
                    source.kind,
                    source.seq,
                    "image/png",
                )),
            }
        }
        let inputs = ReportInputs {
            timeline,
            environment: environment(),
            conditions,
            network: Some(network),
            gherkin: None,
            attachments,
        };
        let mut report = build_report(&inputs);
        // Spec 044-C (E06): compare the lab metrics with an earlier exported session.
        if let Some(id) = &options.compare {
            let base_dir = evidence_dir(id);
            let read = |name: &str| -> Option<Value> {
                let bytes = std::fs::read(base_dir.join(name)).ok()?;
                serde_json::from_slice(&bytes).ok()
            };
            let base = read("diagnostics.json")
                .or_else(|| read("timeline.json"))
                .ok_or_else(|| {
                    CommandError::new(
                        "COMPARE_NOT_FOUND",
                        format!(
                            "no exported evidence session {id:?} to compare with (export it first)"
                        ),
                    )
                })?;
            let change = json!({
                "runId": report["runId"],
                "conditions": report["conditions"],
                "lab": report["diagnostics"]["lab"],
            });
            report["diagnostics"]["comparison"] = compare_runs(&comparison_side(&base), &change);
        }
        apply_report_profile(&mut report, options.profile);
        let (mut selected, items) = select_report(&report, &options)?;
        page.shared
            .lock()
            .unwrap()
            .state
            .secrets
            .scrub_value(&mut selected);
        let (brand, brand_locale) =
            nautaz_runtime::report_brands::for_export(options.brand.as_ref())?;
        let locale = options.locale.or(brand_locale).unwrap_or_default();
        let manifest = report_manifest(&selected, &items, &options, locale, &brand);
        images.retain(|id, _| {
            items
                .iter()
                .any(|i| i["id"] == id.as_str() && i["included"] == true)
        });
        Ok(Prepared {
            selected,
            manifest,
            brand,
            locale,
            options,
            images,
            dir,
        })
    }

    /// `evidence exportPreview`: the manifest, nothing written.
    pub(super) fn evidence_export_preview(
        &mut self,
        space: &str,
        request: &ReportExportRequest,
    ) -> Result<Value, CommandError> {
        let prepared = self.prepare_report(space, "exportPreview", request)?;
        let mut manifest = prepared.manifest;
        manifest["preview"] = json!(true);
        Ok(manifest)
    }

    /// Write the report of `evidence export`; returns its summary.
    pub(super) fn evidence_export_report(
        &mut self,
        space: &str,
        request: &ReportExportRequest,
    ) -> Result<Value, CommandError> {
        let p = self.prepare_report(space, "export", request)?;
        check_report_expectation(&p.manifest, p.options.expect.as_deref())?;
        let redactions = p.manifest["redaction"]["count"].as_u64().unwrap_or(0);
        let html = render_report_html(&ReportRender {
            report: &p.selected,
            manifest: &p.manifest,
            brand: &p.brand,
            locale: p.locale,
            assets: ReportAssets::Inline(&p.images),
        })?;
        let format = resolve_report_format(
            p.options.format,
            html.len() as u64,
            p.options.max_html_bytes,
        )?;
        let has_findings = p.selected["findings"]
            .as_array()
            .is_some_and(|f| !f.is_empty());
        std::fs::create_dir_all(&p.dir)
            .map_err(|e| CommandError::new("REPORT_EXPORT_FAILED", e.to_string()))?;
        let mut out = json!({
            "format": format.code(),
            "locale": p.locale.code(),
            "profile": p.options.profile.code(),
            "brand": {"id": p.brand.id, "source": p.brand.source, "warnings": p.brand.warnings},
            "manifestHash": p.manifest["manifestHash"],
            "redactions": redactions,
            "attachments": p.images.len(),
            "generatedAt": unix_time_ms(),
        });
        match format {
            ReportFormat::Zip => {
                let html = render_report_html(&ReportRender {
                    report: &p.selected,
                    manifest: &p.manifest,
                    brand: &p.brand,
                    locale: p.locale,
                    assets: ReportAssets::Relative,
                })?;
                let ctrf = ctrf_report(&p.selected, &p.brand, CtrfAssets::Zip, redactions);
                let mut entries = vec![("index.html".to_string(), html.into_bytes())];
                for (id, bytes) in &p.images {
                    entries.push((report_asset_path(id, "image/png"), bytes.clone()));
                }
                entries.push((
                    CTRF_FILE_NAME.to_string(),
                    serde_json::to_vec_pretty(&ctrf).unwrap_or_default(),
                ));
                if has_findings {
                    entries.push((
                        SARIF_FILE_NAME.to_string(),
                        serde_json::to_vec_pretty(&sarif_report(&p.selected)).unwrap_or_default(),
                    ));
                }
                let zip = write_stored_zip(&entries)?;
                let path = p.dir.join("report.zip");
                write_private(&path, &zip)?;
                out["path"] = json!(path);
                out["bytes"] = json!(zip.len());
                out["sha256"] = json!(sha256_hex(&zip));
                out["entries"] = json!(entries.iter().map(|(n, _)| n).collect::<Vec<_>>());
            }
            _ => {
                let ctrf = ctrf_report(&p.selected, &p.brand, CtrfAssets::SingleFile, redactions);
                let path = p.dir.join("report.html");
                write_private(&path, html.as_bytes())?;
                let ctrf_path = p.dir.join(CTRF_FILE_NAME);
                let ctrf_bytes = serde_json::to_vec_pretty(&ctrf).unwrap_or_default();
                write_private(&ctrf_path, &ctrf_bytes)?;
                out["path"] = json!(path);
                out["bytes"] = json!(html.len());
                out["sha256"] = json!(sha256_hex(html.as_bytes()));
                out["ctrf"] = json!(ctrf_path);
                if has_findings {
                    let sarif_path = p.dir.join(SARIF_FILE_NAME);
                    let bytes =
                        serde_json::to_vec_pretty(&sarif_report(&p.selected)).unwrap_or_default();
                    write_private(&sarif_path, &bytes)?;
                    out["sarif"] = json!(sarif_path);
                }
            }
        }
        // Spec 044-C: what a later export compares against (`compare`).
        let diagnostics = diagnostics_document(&p.selected);
        if diagnostics["lab"].is_object() {
            write_private(
                &p.dir.join("diagnostics.json"),
                &serde_json::to_vec_pretty(&diagnostics).unwrap_or_default(),
            )?;
        }
        out["diagnostics"] = json!({
            "requests": p.selected["diagnostics"]["waterfall"]["total"],
            "withPhases": p.selected["diagnostics"]["waterfall"]["withPhases"],
            "compared": p.selected["diagnostics"]["comparison"].is_object(),
        });
        Ok(out)
    }
}
