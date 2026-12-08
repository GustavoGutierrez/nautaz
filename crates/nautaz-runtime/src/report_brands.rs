//! Spec 044-A: saved report brands on disk and the `artifacts` brand actions.
//!
//! `<config>/report-brands.json` (`nautaz.report-brands/v1`, atomic 0600 write) holds the
//! named brands and the default; logos are copied once by content into
//! `<config>/report-brand/<sha256>.<ext>` (0600) and removed when no brand references them.
//! `<config>` is the folder of `artifacts.json` (`NAUTAZ_CONFIG_DIR` >
//! `$XDG_CONFIG_HOME/nautaz` > `~/.config/nautaz`). Rules (ids, merge, default, reset,
//! precedence) are pure in `nautaz_protocol::brand_store`; this module only does I/O.
//!
//! Logo paths: absolute paths from the CLI/socket; with `logoRoot:"uploads"` (MCP always
//! sets it) a name under the uploads folder, resolved like `upload` (F35).

use nautaz_protocol::{
    ArtifactsAction, ArtifactsQuery, BUILTIN_BRAND_ID, BrandLogo, CommandError,
    REPORT_BRAND_LOGO_DIR, REPORT_BRANDS_FILE, ReportBrandStore, ReportLocale, ReportPalette,
    ResolvedBrand, SavedBrand, UploadLimits, is_stored_logo_name, parse_brand_patch,
    parse_report_brand, report_brand_view, resolve_report_brand, resolve_upload_files,
    sniff_brand_logo, stored_logo_name, validate_brand_logo_path,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};

/// The default report palettes (from `nautaz-theme`, installed at startup).
static PALETTES: OnceLock<(ReportPalette, ReportPalette)> = OnceLock::new();
static UPLOADS: RwLock<Option<PathBuf>> = RwLock::new(None);
static LOCK: Mutex<()> = Mutex::new(());

/// Install the Nautaz light/dark report palettes (`nautaz_theme::report_palette`).
pub fn set_default_palettes(light: ReportPalette, dark: ReportPalette) {
    let _ = PALETTES.set((light, dark));
}

/// The engine's uploads folder (F35), for `logoRoot:"uploads"`.
pub fn set_uploads_dir(dir: PathBuf) {
    *UPLOADS.write().unwrap() = Some(dir);
}

fn palettes() -> Result<(ReportPalette, ReportPalette), CommandError> {
    PALETTES.get().copied().ok_or_else(|| {
        CommandError::new(
            "ENGINE_UNAVAILABLE",
            "report palettes are not installed in this build",
        )
    })
}

fn io_error(what: &str, path: &Path, error: impl std::fmt::Display) -> CommandError {
    CommandError::new(
        "BRAND_STORE_FAILED",
        format!("{what} {}: {error}", path.display()),
    )
}

/// Brands on disk for one config folder and uploads folder.
pub struct BrandFiles {
    pub config_dir: PathBuf,
    pub uploads: Option<PathBuf>,
    pub light: ReportPalette,
    pub dark: ReportPalette,
}

impl BrandFiles {
    /// This process: config folder from the environment, uploads from the engine (or
    /// `NAUTAZ_UPLOADS`, else `<artifacts>/uploads`).
    pub fn process() -> Result<Self, CommandError> {
        let config = crate::artifact_dirs::config_path(&|name| std::env::var_os(name))
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .ok_or_else(|| {
                CommandError::new(
                    "BRAND_STORE_FAILED",
                    "no configuration folder (set NAUTAZ_CONFIG_DIR or HOME)",
                )
            })?;
        let uploads = UPLOADS.read().unwrap().clone().or_else(|| {
            Some(
                std::env::var_os("NAUTAZ_UPLOADS")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| crate::retention::artifacts_dir().join("uploads")),
            )
        });
        let (light, dark) = palettes()?;
        Ok(Self {
            config_dir: config,
            uploads,
            light,
            dark,
        })
    }

    fn file(&self) -> PathBuf {
        self.config_dir.join(REPORT_BRANDS_FILE)
    }

    fn logo_dir(&self) -> PathBuf {
        self.config_dir.join(REPORT_BRAND_LOGO_DIR)
    }

    pub fn load(&self) -> Result<ReportBrandStore, CommandError> {
        let path = self.file();
        match std::fs::read(&path) {
            Ok(bytes) => {
                let value: Value = serde_json::from_slice(&bytes).map_err(|e| {
                    CommandError::new("BRAND_STORE_INVALID", format!("{}: {e}", path.display()))
                })?;
                ReportBrandStore::parse(&value)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ReportBrandStore::default()),
            Err(e) => Err(io_error("cannot read", &path, e)),
        }
    }

    fn save(&self, store: &ReportBrandStore) -> Result<(), CommandError> {
        let path = self.file();
        let text = serde_json::to_string_pretty(&store.to_json()).unwrap_or_default();
        write_private(&path, text.as_bytes()).map_err(|e| io_error("cannot write", &path, e))
    }

    /// Bytes of a logo source: an absolute path (no `..`, a regular file, not a link), or
    /// with `uploads` a file of the uploads folder.
    fn source_bytes(&self, source: &str, uploads_only: bool) -> Result<Vec<u8>, CommandError> {
        let path = if uploads_only {
            let root = self.uploads.as_ref().ok_or_else(|| {
                CommandError::new("UPLOADS_UNAVAILABLE", "no uploads folder in this process")
            })?;
            resolve_upload_files(root, &[source.to_string()], UploadLimits::default())?.remove(0)
        } else {
            validate_brand_logo_path(source)?;
            PathBuf::from(source)
        };
        let meta = std::fs::symlink_metadata(&path).map_err(|_| {
            CommandError::new("BRAND_LOGO_NOT_FOUND", format!("logo {source:?} not found"))
        })?;
        if !meta.is_file() {
            return Err(CommandError::new(
                "BRAND_LOGO_INVALID",
                format!("logo {source:?} must be a regular file (no links or folders)"),
            ));
        }
        if meta.len() > nautaz_protocol::MAX_BRAND_LOGO_BYTES {
            sniff_brand_logo(&vec![0; meta.len() as usize])?;
        }
        std::fs::read(&path).map_err(|e| io_error("cannot read logo", &path, e))
    }

    fn stored_logo(&self, name: &str) -> Result<Vec<u8>, CommandError> {
        if !is_stored_logo_name(name) {
            return Err(CommandError::new(
                "BRAND_LOGO_INVALID",
                format!("bad stored logo {name:?}"),
            ));
        }
        let path = self.logo_dir().join(name);
        std::fs::read(&path).map_err(|_| {
            CommandError::new(
                "BRAND_LOGO_NOT_FOUND",
                format!("stored logo {name} is missing; set the logo again"),
            )
        })
    }

    /// Resolve a saved brand (logos from the logo folder, plus `pending` not yet written).
    fn resolve_saved(
        &self,
        id: &str,
        brand: &SavedBrand,
        pending: &BTreeMap<String, Vec<u8>>,
    ) -> Result<ResolvedBrand, CommandError> {
        let mut resolved =
            resolve_report_brand(&brand.to_request(), &self.light, Some(&self.dark), |name| {
                match pending.get(name) {
                    Some(bytes) => Ok(bytes.clone()),
                    None => self.stored_logo(name),
                }
            })?;
        resolved.id = id.to_string();
        resolved.source = "saved";
        resolved.name = Some(brand.name.clone());
        Ok(resolved)
    }

    fn builtin(&self) -> ResolvedBrand {
        ResolvedBrand::nautaz(self.light, Some(self.dark))
    }

    /// Load the patch's logo sources and map them to stored names.
    fn prepare_patch(
        &self,
        query: &ArtifactsQuery,
    ) -> Result<(nautaz_protocol::BrandPatch, BTreeMap<String, Vec<u8>>), CommandError> {
        let mut patch = parse_brand_patch(query.brand.as_ref().unwrap_or(&Value::Null))?;
        let uploads_only = query.logo_root.as_deref() == Some("uploads");
        let mut pending = BTreeMap::new();
        patch.map_logos(|source| {
            let bytes = self.source_bytes(source, uploads_only)?;
            let logo = BrandLogo::from_bytes(bytes)?;
            let name = stored_logo_name(&logo.sha256, logo.mime);
            pending.insert(name.clone(), logo.data);
            Ok(name)
        })?;
        Ok((patch, pending))
    }

    fn write_logos(&self, pending: &BTreeMap<String, Vec<u8>>) -> Result<(), CommandError> {
        for (name, bytes) in pending {
            let path = self.logo_dir().join(name);
            if !path.exists() {
                write_private(&path, bytes).map_err(|e| io_error("cannot store logo", &path, e))?;
            }
        }
        Ok(())
    }

    /// Delete stored logos no brand references (other files are left alone).
    fn clean_logos(&self, store: &ReportBrandStore) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.logo_dir()) else {
            return Vec::new();
        };
        let names: Vec<String> = entries
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .collect();
        let mut removed = store.unreferenced_logos(&names);
        removed.retain(|name| std::fs::remove_file(self.logo_dir().join(name)).is_ok());
        removed
    }

    fn list(&self, store: &ReportBrandStore) -> Value {
        let mut brands = vec![json!({
            "id": BUILTIN_BRAND_ID, "name": nautaz_protocol::BUILTIN_BRAND_NAME,
            "readOnly": true, "default": store.default.is_none(), "logos": [], "warnings": [],
        })];
        for (id, brand) in &store.brands {
            let (logos, warnings, error) = match self.resolve_saved(id, brand, &BTreeMap::new()) {
                Ok(r) => {
                    let logos: Vec<&str> = [&r.issuer, &r.recipient]
                        .into_iter()
                        .filter_map(|p| p.as_ref()?.logo.as_ref().map(|l| l.sha256.as_str()))
                        .collect();
                    (json!(logos), json!(r.warnings), Value::Null)
                }
                Err(e) => (
                    json!([]),
                    json!([]),
                    json!({"code": e.code, "message": e.message}),
                ),
            };
            let mut row = json!({
                "id": id, "name": brand.name, "readOnly": false,
                "default": store.default.as_deref() == Some(id),
                "logos": logos, "warnings": warnings,
            });
            if !error.is_null() {
                row["error"] = error;
            }
            brands.push(row);
        }
        json!({
            "default": store.default.as_deref().unwrap_or(BUILTIN_BRAND_ID),
            "brands": brands,
            "file": self.file().display().to_string(),
        })
    }

    fn view(&self, store: &ReportBrandStore, id: &str) -> Result<Value, CommandError> {
        if id == BUILTIN_BRAND_ID {
            return Ok(report_brand_view(
                id,
                None,
                &self.builtin(),
                store.default.is_none(),
            ));
        }
        let (_, brand) = store.select(Some(id))?.expect("saved id");
        let resolved = self.resolve_saved(id, brand, &BTreeMap::new())?;
        Ok(report_brand_view(
            id,
            Some(brand),
            &resolved,
            store.default.as_deref() == Some(id),
        ))
    }

    /// The brand actions of `artifacts`.
    pub fn execute(&self, query: &ArtifactsQuery) -> Result<Value, CommandError> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut store = self.load()?;
        let id = query.id.as_deref();
        let mut out = match query.action {
            ArtifactsAction::ReportBrands => return Ok(self.list(&store)),
            ArtifactsAction::ReportBrand => return self.view(&store, id.unwrap_or_default()),
            ArtifactsAction::PreviewReportBrand => {
                let (patch, pending) = self.prepare_patch(query)?;
                let preview_id = id.unwrap_or("preview");
                let brand = store.preview(id, &patch)?;
                let resolved = self.resolve_saved(preview_id, &brand, &pending)?;
                let mut view = report_brand_view(preview_id, Some(&brand), &resolved, false);
                view["dryRun"] = json!(true);
                return Ok(view);
            }
            ArtifactsAction::SetReportBrand => {
                let id = id.unwrap_or_default();
                let (patch, pending) = self.prepare_patch(query)?;
                let created = store.set(id, patch)?;
                // Validate (contrast, logos) before anything is written.
                self.resolve_saved(id, &store.brands[id], &pending)?;
                self.write_logos(&pending)?;
                self.save(&store)?;
                json!({"created": created})
            }
            ArtifactsAction::DeleteReportBrand => {
                let was_default = store.delete(id.unwrap_or_default())?;
                self.save(&store)?;
                json!({"deleted": id, "defaultCleared": was_default})
            }
            ArtifactsAction::SetDefaultReportBrand => {
                store.set_default(id)?;
                self.save(&store)?;
                json!({})
            }
            ArtifactsAction::ResetReportBrand => {
                store.reset(id.unwrap_or_default(), query.fields.as_deref())?;
                self.save(&store)?;
                json!({})
            }
            _ => return Err(CommandError::invalid_argument("not a report brand action")),
        };
        let removed = self.clean_logos(&store);
        out["removedLogos"] = json!(removed);
        out["brands"] = self.list(&store);
        if let Some(id) = id.filter(|_| query.action != ArtifactsAction::DeleteReportBrand) {
            out["brand"] = self.view(&store, id)?;
        }
        Ok(out)
    }

    /// Brand of an export: param id or inline object > saved default > built-in. Returns
    /// the brand and its locale (for the report language).
    pub fn for_export(
        &self,
        param: Option<&Value>,
    ) -> Result<(ResolvedBrand, Option<ReportLocale>), CommandError> {
        if let Some(value @ Value::Object(_)) = param {
            let request = parse_report_brand(value)?;
            let resolved = resolve_report_brand(&request, &self.light, Some(&self.dark), |path| {
                self.source_bytes(path, false)
            })?;
            return Ok((resolved, request.locale));
        }
        let store = self.load()?;
        match store.select(param.and_then(Value::as_str))? {
            Some((id, brand)) => Ok((
                self.resolve_saved(id, brand, &BTreeMap::new())?,
                brand.locale,
            )),
            None => Ok((self.builtin(), None)),
        }
    }
}

/// `artifacts` brand actions in this process.
pub fn execute(query: &ArtifactsQuery) -> Result<Value, CommandError> {
    BrandFiles::process()?.execute(query)
}

/// Brand of an export in this process (see [`BrandFiles::for_export`]).
pub fn for_export(
    param: Option<&Value>,
) -> Result<(ResolvedBrand, Option<ReportLocale>), CommandError> {
    BrandFiles::process()?.for_export(param)
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?;
        }
        #[cfg(not(unix))]
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[cfg(test)]
#[path = "report_brands_tests.rs"]
mod tests;
