//! Spec 019: configurable output folders (screenshots, recordings, pdf, evidence; spec 032
//! adds har and traces, protocol and CLI only) and the
//! default recording format, changed at runtime without a restart.
//!
//! Precedence per kind (pure, [`resolve_kind_dir`]): `--<kind>-dir` flag >
//! `NAUTAZ_<KIND>_DIR` > saved setting (`<config>/artifacts.json`) > under
//! `NAUTAZ_ARTIFACTS` > the preconfigured layout (`./artifacts` for Cargo builds, else
//! `$XDG_DATA_HOME/nautaz/artifacts`). A saved folder is validated before it is used
//! ([`check_dir`]): absolute, not a symlink, outside system folders and the browser
//! profile, created 0700 when missing and writable. Agents never pass an output path per
//! command: they can only write into these folders.
//!
//! The process keeps one [`ArtifactRegistry`] (startup flags, the profile, the saved
//! file); the `artifacts` command reads and changes it through [`execute`].
//!
//! The same file keeps the upload size limits (key `uploads`, omitted while they are the
//! defaults); `NAUTAZ_UPLOAD_MAX_{FILE,TOTAL}_BYTES` win per limit
//! ([`nautaz_protocol::resolve_upload_limits`]). The engine reads [`upload_limits`] at
//! upload time, so `artifacts setUploadLimits` applies without a restart.

use crate::retention::{Category, Layout, artifacts_dir, create_private_dir};
use nautaz_protocol::{
    ArtifactKind, ArtifactsAction, ArtifactsQuery, CommandError, DirVia, ENV_UPLOAD_MAX_FILE_BYTES,
    ENV_UPLOAD_MAX_TOTAL_BYTES, MAX_UPLOAD_LIMIT_BYTES, MIN_UPLOAD_LIMIT_BYTES, RecordDefaults,
    ResolvedUploadLimits, UploadLimits, resolve_upload_limits, validate_dir_syntax,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::{OnceLock, RwLock};

pub const CONFIG_FILE: &str = "artifacts.json";
pub const ENV_CONFIG_DIR: &str = "NAUTAZ_CONFIG_DIR";

/// Retention category of a kind; `None` for the visual references (never pruned).
pub fn category(kind: ArtifactKind) -> Option<Category> {
    match kind {
        ArtifactKind::Screenshots => Some(Category::Screenshots),
        ArtifactKind::Recordings => Some(Category::Recordings),
        ArtifactKind::Pdf => Some(Category::Pdf),
        ArtifactKind::Evidence => Some(Category::Evidence),
        ArtifactKind::Baselines => None,
        ArtifactKind::Har => Some(Category::Har),
        ArtifactKind::Traces => Some(Category::Traces),
        // Spec 033: state files are credentials the user keeps; never pruned.
        ArtifactKind::State => None,
        ArtifactKind::Heap => Some(Category::Heap),
    }
}

/// `<config>/artifacts.json`: `$NAUTAZ_CONFIG_DIR`, `$XDG_CONFIG_HOME/nautaz` (absolute
/// only), `~/.config/nautaz`, `%APPDATA%\nautaz` (Windows); `None` without any of them.
pub fn config_path(get: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let non_empty = |name: &str| get(name).filter(|value| !value.is_empty());
    if let Some(dir) = non_empty(ENV_CONFIG_DIR) {
        return Some(PathBuf::from(dir).join(CONFIG_FILE));
    }
    if let Some(xdg) = non_empty("XDG_CONFIG_HOME").map(PathBuf::from)
        && xdg.is_absolute()
    {
        return Some(xdg.join("nautaz").join(CONFIG_FILE));
    }
    if let Some(home) = non_empty("HOME") {
        return Some(PathBuf::from(home).join(".config/nautaz").join(CONFIG_FILE));
    }
    non_empty("APPDATA").map(|dir| PathBuf::from(dir).join("nautaz").join(CONFIG_FILE))
}

/// The saved file. Unknown kinds and invalid values are dropped on load.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedArtifacts {
    #[serde(default)]
    pub version: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dirs: BTreeMap<ArtifactKind, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<RecordDefaults>,
    /// Upload size limits; `None` while they are the defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uploads: Option<UploadLimits>,
}

impl SavedArtifacts {
    /// Parse the file; a corrupt file is `Err` (the caller warns and keeps defaults).
    pub fn parse(text: &str) -> Result<Self, String> {
        let raw: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
        let mut saved = Self {
            version: 1,
            ..Default::default()
        };
        if let Some(dirs) = raw.get("dirs").and_then(Value::as_object) {
            for (name, value) in dirs {
                if let (Some(kind), Some(dir)) = (ArtifactKind::parse(name), value.as_str())
                    && validate_dir_syntax(kind, dir).is_ok()
                {
                    saved.dirs.insert(kind, dir.to_string());
                }
            }
        }
        if let Some(recording) = raw.get("recording") {
            saved.recording = RecordDefaults::from_parts(
                recording.get("format").and_then(Value::as_str),
                recording.get("codec").and_then(Value::as_str),
            )
            .ok();
        }
        if let Some(uploads) = raw.get("uploads") {
            let field = |name: &str| uploads.get(name).and_then(Value::as_u64);
            saved.uploads = match (field("maxFileBytes"), field("maxTotalBytes")) {
                (Some(file), Some(total)) => UploadLimits::new(file, total)
                    .ok()
                    .filter(|limits| !limits.is_default()),
                _ => None,
            };
        }
        Ok(saved)
    }

    pub fn is_empty(&self) -> bool {
        self.dirs.is_empty() && self.recording.is_none() && self.uploads.is_none()
    }
}

/// Inputs of one kind's folder, highest first.
#[derive(Debug, Clone, Copy)]
pub struct DirSources<'a> {
    pub flag: Option<&'a Path>,
    pub env: Option<&'a std::ffi::OsStr>,
    pub saved: Option<&'a str>,
    /// `NAUTAZ_ARTIFACTS` is set (the base comes from it).
    pub artifacts_env: bool,
    /// The artifacts base (`resolve_artifacts_dir`).
    pub base: &'a Path,
}

/// Effective folder of `kind` and where it comes from. Relative flag/env values are made
/// absolute against the working directory by the caller ([`absolute`]).
pub fn resolve_kind_dir(kind: ArtifactKind, sources: DirSources<'_>) -> (PathBuf, DirVia) {
    if let Some(flag) = sources.flag.filter(|flag| !flag.as_os_str().is_empty()) {
        return (flag.to_path_buf(), DirVia::Flag);
    }
    if let Some(env) = sources.env.filter(|env| !env.is_empty()) {
        return (PathBuf::from(env), DirVia::Env);
    }
    if let Some(saved) = sources.saved.filter(|saved| !saved.is_empty()) {
        return (PathBuf::from(saved), DirVia::Config);
    }
    let sub = kind.default_subdir();
    let dir = if sub.is_empty() {
        sources.base.to_path_buf()
    } else {
        sources.base.join(sub)
    };
    let via = if sources.artifacts_env {
        DirVia::Artifacts
    } else {
        DirVia::Default
    };
    (dir, via)
}

pub fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Folders a user folder may never be (or be inside, for the prefixes).
const SYSTEM_PREFIXES: &[&str] = &[
    "/etc",
    "/usr",
    "/bin",
    "/sbin",
    "/lib",
    "/lib32",
    "/lib64",
    "/libx32",
    "/proc",
    "/sys",
    "/dev",
    "/boot",
    "/run",
    "/var/lib",
    "/var/run",
    "/var/cache",
    "/var/log",
    "/var/spool",
    "/snap",
];
/// Shared roots: refused themselves, sub-folders are fine (`/home/<user>/...`, `/tmp/x`).
const SHARED_ROOTS: &[&str] = &[
    "/", "/home", "/tmp", "/var", "/var/tmp", "/opt", "/mnt", "/media", "/srv", "/root",
];

/// Lexically normalized absolute path (`.` removed; `..` must already be refused).
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Pure: why `path` (absolute, normalized) may not hold artifacts, if it may not.
pub fn refused_reason(path: &Path, profile: Option<&Path>) -> Option<&'static str> {
    // macOS canonicalizes /etc, /var and /tmp to /private/...: judge the alias it stands for.
    if let Ok(rest) = path.strip_prefix("/private")
        && !rest.as_os_str().is_empty()
        && let Some(reason) = refused_reason(&Path::new("/").join(rest), None)
    {
        return Some(reason);
    }
    let text = path.to_string_lossy();
    let trimmed = if text.len() > 1 {
        text.trim_end_matches('/')
    } else {
        &text
    };
    if SHARED_ROOTS.contains(&trimmed) {
        return Some("is a shared system folder; use a sub-folder");
    }
    if SYSTEM_PREFIXES
        .iter()
        .any(|prefix| path.starts_with(prefix))
    {
        return Some("is a system folder");
    }
    if let Some(profile) = profile
        && path.starts_with(profile)
    {
        return Some("is inside the browser profile");
    }
    None
}

/// The nearest existing ancestor canonicalized, with the missing tail re-attached.
fn canonical_target(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut current = path.to_path_buf();
    loop {
        if let Ok(real) = std::fs::canonicalize(&current) {
            let mut out = real;
            for part in missing.iter().rev() {
                out.push(part);
            }
            return out;
        }
        match (
            current.file_name().map(|n| n.to_os_string()),
            current.parent(),
        ) {
            (Some(name), Some(parent)) => {
                missing.push(name);
                current = parent.to_path_buf();
            }
            _ => return path.to_path_buf(),
        }
    }
}

fn dir_error(code: &str, kind: ArtifactKind, path: &Path, reason: &str) -> CommandError {
    CommandError::new(
        code,
        format!("{} folder {} {reason}", kind.as_str(), path.display()),
    )
    .with_details(
        json!({"kind": kind.as_str(), "path": path.display().to_string(), "reason": reason}),
    )
}

/// Validate a user folder and prepare it: syntax, refused folders (literal and through
/// symlinked parents), the folder itself not a symlink, created 0700 when missing, a
/// directory, writable. Returns the normalized path to save.
pub fn check_dir(
    kind: ArtifactKind,
    dir: &str,
    profile: Option<&Path>,
) -> Result<PathBuf, CommandError> {
    validate_dir_syntax(kind, dir)?;
    let path = normalize(Path::new(dir));
    let profile = profile.map(normalize);
    let profile_real = profile.as_deref().map(canonical_target);
    for candidate in [path.clone(), canonical_target(&path)] {
        let refused = refused_reason(&candidate, profile.as_deref())
            .or_else(|| refused_reason(&candidate, profile_real.as_deref()));
        if let Some(reason) = refused {
            return Err(dir_error("ARTIFACT_DIR_REFUSED", kind, &path, reason));
        }
    }
    if let Ok(meta) = std::fs::symlink_metadata(&path)
        && meta.file_type().is_symlink()
    {
        return Err(dir_error(
            "ARTIFACT_DIR_REFUSED",
            kind,
            &path,
            "is a symlink; give the real folder",
        ));
    }
    create_private_dir(&path).map_err(|error| {
        dir_error(
            "ARTIFACT_DIR_UNWRITABLE",
            kind,
            &path,
            &format!("cannot be created: {error}"),
        )
    })?;
    if !std::fs::metadata(&path).is_ok_and(|meta| meta.is_dir()) {
        return Err(dir_error(
            "ARTIFACT_DIR_REFUSED",
            kind,
            &path,
            "is not a folder",
        ));
    }
    let probe = path.join(format!(".nautaz-write-{}", uuid::Uuid::new_v4()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
        }
        Err(error) => {
            return Err(dir_error(
                "ARTIFACT_DIR_UNWRITABLE",
                kind,
                &path,
                &format!("is not writable: {error}"),
            ));
        }
    }
    Ok(path)
}

type EnvReader = Box<dyn Fn(&str) -> Option<OsString> + Send + Sync>;

/// Process state: startup flags, the profile, the saved file.
pub struct ArtifactRegistry {
    flags: BTreeMap<ArtifactKind, PathBuf>,
    profile: Option<PathBuf>,
    config: Option<PathBuf>,
    saved: SavedArtifacts,
    base: PathBuf,
    env: EnvReader,
    load_warning: Option<String>,
}

impl ArtifactRegistry {
    /// Registry over explicit inputs (tests); `base` is the artifacts base.
    pub fn new(
        flags: BTreeMap<ArtifactKind, PathBuf>,
        profile: Option<PathBuf>,
        config: Option<PathBuf>,
        base: PathBuf,
        env: EnvReader,
    ) -> Self {
        let (saved, load_warning) = match config.as_deref().map(std::fs::read_to_string) {
            Some(Ok(text)) => match SavedArtifacts::parse(&text) {
                Ok(saved) => (saved, None),
                Err(error) => (
                    SavedArtifacts::default(),
                    Some(format!("ignoring unreadable artifacts settings: {error}")),
                ),
            },
            _ => (SavedArtifacts::default(), None),
        };
        Self {
            flags: flags
                .into_iter()
                .map(|(kind, path)| (kind, absolute(&path)))
                .collect(),
            profile,
            config,
            saved,
            base,
            env,
            load_warning,
        }
    }

    /// This process: real environment, `<config>/artifacts.json`, `artifacts_dir()`.
    pub fn process(flags: BTreeMap<ArtifactKind, PathBuf>, profile: Option<PathBuf>) -> Self {
        let config = config_path(&|name| std::env::var_os(name));
        Self::new(
            flags,
            profile,
            config,
            artifacts_dir(),
            Box::new(|name| std::env::var_os(name)),
        )
    }

    pub fn load_warning(&self) -> Option<&str> {
        self.load_warning.as_deref()
    }

    fn artifacts_env(&self) -> bool {
        (self.env)(crate::retention::ENV_ARTIFACTS).is_some_and(|value| !value.is_empty())
    }

    /// Effective folder of `kind` and its origin. A kind with a
    /// [`ArtifactKind::default_parent`] (baselines) defaults to a sub-folder of its
    /// parent's effective folder, reported as `default`.
    pub fn resolve(&self, kind: ArtifactKind) -> (PathBuf, DirVia) {
        let env = (self.env)(kind.env());
        let parent = kind.default_parent().map(|parent| self.dir(parent));
        let (dir, via) = resolve_kind_dir(
            kind,
            DirSources {
                flag: self.flags.get(&kind).map(PathBuf::as_path),
                env: env.as_deref(),
                saved: self.saved.dirs.get(&kind).map(String::as_str),
                artifacts_env: parent.is_none() && self.artifacts_env(),
                base: parent.as_deref().unwrap_or(&self.base),
            },
        );
        (absolute(&dir), via)
    }

    /// The folder of `kind` without flag, env or saved setting.
    fn default_dir(&self, kind: ArtifactKind) -> PathBuf {
        let parent = kind.default_parent().map(|parent| self.dir(parent));
        let (dir, _) = resolve_kind_dir(
            kind,
            DirSources {
                flag: None,
                env: None,
                saved: None,
                artifacts_env: parent.is_none() && self.artifacts_env(),
                base: parent.as_deref().unwrap_or(&self.base),
            },
        );
        absolute(&dir)
    }

    pub fn dir(&self, kind: ArtifactKind) -> PathBuf {
        self.resolve(kind).0
    }

    /// The retention layout of the effective folders (strict when the user chose them);
    /// the baselines and state folders are protected, never a category.
    pub fn layout(&self) -> Layout {
        Layout {
            dirs: ArtifactKind::ALL
                .iter()
                .filter_map(|kind| {
                    let category = category(*kind)?;
                    let (dir, via) = self.resolve(*kind);
                    let strict = matches!(via, DirVia::Flag | DirVia::Env | DirVia::Config);
                    Some((category, dir, strict))
                })
                .collect(),
            protected: vec![
                self.dir(ArtifactKind::Baselines),
                self.dir(ArtifactKind::State),
            ],
        }
    }

    /// Default container/codec of `record start` and where it comes from.
    pub fn recording_defaults(&self) -> (RecordDefaults, DirVia) {
        match self.saved.recording {
            Some(defaults) => (defaults, DirVia::Config),
            None => (RecordDefaults::default(), DirVia::Default),
        }
    }

    pub fn base(&self) -> &Path {
        &self.base
    }

    /// Spec 027: folders a state file must stay out of (artifacts base, every effective
    /// artifact folder and the profile).
    pub fn protected_roots(&self) -> Vec<PathBuf> {
        let mut roots = vec![self.base.clone()];
        roots.extend(ArtifactKind::ALL.iter().map(|kind| self.dir(*kind)));
        roots.extend(self.profile.clone());
        roots
    }

    /// Effective upload limits, where each comes from and ignored variables.
    pub fn resolve_upload_limits(&self) -> ResolvedUploadLimits {
        let file = (self.env)(ENV_UPLOAD_MAX_FILE_BYTES);
        let total = (self.env)(ENV_UPLOAD_MAX_TOTAL_BYTES);
        resolve_upload_limits(
            file.as_deref().map(|v| v.to_string_lossy()).as_deref(),
            total.as_deref().map(|v| v.to_string_lossy()).as_deref(),
            self.saved.uploads,
        )
    }

    /// Effective upload limits (read at upload time).
    pub fn upload_limits(&self) -> UploadLimits {
        self.resolve_upload_limits().limits
    }

    fn upload_limits_view(&self) -> Value {
        let resolved = self.resolve_upload_limits();
        json!({
            "maxFileBytes": resolved.limits.max_file_bytes,
            "maxTotalBytes": resolved.limits.max_total_bytes,
            "via": {"maxFileBytes": resolved.file_via, "maxTotalBytes": resolved.total_via},
            "saved": self.saved.uploads,
            "default": UploadLimits::default(),
            "env": {"maxFileBytes": ENV_UPLOAD_MAX_FILE_BYTES, "maxTotalBytes": ENV_UPLOAD_MAX_TOTAL_BYTES},
            "ignoredEnv": resolved.ignored_env,
            "totalRaised": resolved.total_raised,
            "min": MIN_UPLOAD_LIMIT_BYTES,
            "max": MAX_UPLOAD_LIMIT_BYTES,
        })
    }

    /// `artifacts dirs` payload.
    pub fn view(&self) -> Value {
        let mut dirs = serde_json::Map::new();
        for kind in ArtifactKind::ALL {
            let (dir, via) = self.resolve(kind);
            let saved = self.saved.dirs.get(&kind);
            let overridden = saved.is_some() && matches!(via, DirVia::Flag | DirVia::Env);
            dirs.insert(
                kind.as_str().into(),
                json!({
                    "path": dir.display().to_string(),
                    "via": via,
                    "saved": saved,
                    "overriddenBy": if overridden { json!(via) } else { Value::Null },
                    "flag": kind.flag(),
                    "env": kind.env(),
                    "default": self.default_dir(kind).display().to_string(),
                    "defaultUnder": kind.default_parent().map(ArtifactKind::as_str),
                }),
            );
        }
        let (defaults, via) = self.recording_defaults();
        json!({
            "dirs": dirs,
            "base": self.base.display().to_string(),
            "config": self.config.as_ref().map(|path| path.display().to_string()),
            "recordingDefaults": {"format": defaults.format, "codec": defaults.codec, "via": via},
            "uploadLimits": self.upload_limits_view(),
            "perCommandPaths": false,
        })
    }

    fn persist(&self, saved: &SavedArtifacts) -> Result<(), CommandError> {
        let path = self.config.as_ref().ok_or_else(|| {
            CommandError::new(
                "CONFIG_UNAVAILABLE",
                "no NAUTAZ_CONFIG_DIR, XDG_CONFIG_HOME or HOME to store the artifacts settings",
            )
        })?;
        write_private(path, saved).map_err(|error| {
            CommandError::new(
                "CONFIG_UNAVAILABLE",
                format!("cannot save {}: {error}", path.display()),
            )
        })
    }

    /// Run one `artifacts` command. Validation of every folder happens before anything is
    /// saved: a request either applies completely or not at all.
    pub fn execute(&mut self, query: &ArtifactsQuery) -> Result<Value, CommandError> {
        query.validate()?;
        let mut next = self.saved.clone();
        next.version = 1;
        let changed = match query.action {
            ArtifactsAction::Dirs | ArtifactsAction::UploadLimits => return Ok(self.view()),
            ArtifactsAction::ReportBrands
            | ArtifactsAction::ReportBrand
            | ArtifactsAction::PreviewReportBrand
            | ArtifactsAction::SetReportBrand
            | ArtifactsAction::DeleteReportBrand
            | ArtifactsAction::SetDefaultReportBrand
            | ArtifactsAction::ResetReportBrand => {
                return crate::report_brands::execute(query);
            }
            ArtifactsAction::SetDirs => {
                let mut checked = Vec::new();
                for (kind, dir) in query.dirs() {
                    checked.push((kind, check_dir(kind, dir, self.profile.as_deref())?));
                }
                for (kind, path) in &checked {
                    next.dirs.insert(*kind, path.display().to_string());
                }
                checked
                    .iter()
                    .map(|(kind, _)| kind.as_str())
                    .collect::<Vec<_>>()
            }
            ArtifactsAction::Reset => {
                let kinds = query.reset_kinds();
                for kind in &kinds {
                    next.dirs.remove(kind);
                }
                kinds.iter().map(|kind| kind.as_str()).collect()
            }
            ArtifactsAction::SetDefaults => {
                next.recording = query.defaults()?;
                vec!["recordingDefaults"]
            }
            ArtifactsAction::SetUploadLimits => {
                next.uploads = match query.upload_limits_change() {
                    None => None,
                    Some((file, total)) => {
                        let current = self.saved.uploads.unwrap_or_default();
                        Some(UploadLimits::merged(current, file, total)?)
                            .filter(|limits| !limits.is_default())
                    }
                };
                vec!["uploadLimits"]
            }
        };
        if next != self.saved {
            self.persist(&next)?;
            self.saved = next;
        }
        let mut view = self.view();
        view["changed"] = json!(changed);
        Ok(view)
    }
}

fn write_private(path: &Path, saved: &SavedArtifacts) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        create_private_dir(parent)?;
    }
    let tmp = path.with_extension(format!("json.{}.tmp", uuid::Uuid::new_v4()));
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(serde_json::to_string_pretty(saved)?.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

static REGISTRY: OnceLock<RwLock<ArtifactRegistry>> = OnceLock::new();

/// Install the process registry once (startup: flags and the profile). Later calls are
/// ignored. Returns a warning when the saved file could not be read.
pub fn init(flags: BTreeMap<ArtifactKind, PathBuf>, profile: Option<PathBuf>) -> Option<String> {
    let registry = ArtifactRegistry::process(flags, profile);
    let warning = registry.load_warning().map(str::to_string);
    let _ = REGISTRY.set(RwLock::new(registry));
    warning
}

fn registry() -> &'static RwLock<ArtifactRegistry> {
    REGISTRY.get_or_init(|| RwLock::new(ArtifactRegistry::process(BTreeMap::new(), None)))
}

/// Effective folder of `kind` for this process.
pub fn dir(kind: ArtifactKind) -> PathBuf {
    registry().read().unwrap().dir(kind)
}

/// Retention layout of this process.
pub fn layout() -> Layout {
    registry().read().unwrap().layout()
}

/// Default recording container/codec of this process.
pub fn recording_defaults() -> RecordDefaults {
    registry().read().unwrap().recording_defaults().0
}

/// Effective upload limits of this process (read at upload time: changes apply at once).
pub fn upload_limits() -> UploadLimits {
    registry().read().unwrap().upload_limits()
}

/// Spec 027: folders of this process a state file must stay out of.
pub fn protected_roots() -> Vec<PathBuf> {
    registry().read().unwrap().protected_roots()
}

/// `artifacts dirs` payload of this process.
pub fn view() -> Value {
    registry().read().unwrap().view()
}

/// `artifacts` command on this process.
pub fn execute(query: &ArtifactsQuery) -> Result<Value, CommandError> {
    // Spec 044-A: brand actions never touch the folder registry (or its lock).
    if query.action.is_report_brand() {
        query.validate()?;
        return crate::report_brands::execute(query);
    }
    registry().write().unwrap().execute(query)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nautaz-dirs-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn env_of(pairs: &[(&str, &str)]) -> EnvReader {
        let pairs: Vec<(String, OsString)> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        Box::new(move |name| {
            pairs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        })
    }

    #[test]
    fn s019_precedence_flag_env_config_artifacts_default() {
        let base = Path::new("/base/artifacts");
        let kind = ArtifactKind::Recordings;
        let all = DirSources {
            flag: Some(Path::new("/flag")),
            env: Some(OsStr::new("/env")),
            saved: Some("/saved"),
            artifacts_env: true,
            base,
        };
        assert_eq!(
            resolve_kind_dir(kind, all),
            (PathBuf::from("/flag"), DirVia::Flag)
        );
        let no_flag = DirSources { flag: None, ..all };
        assert_eq!(
            resolve_kind_dir(kind, no_flag),
            (PathBuf::from("/env"), DirVia::Env)
        );
        let no_env = DirSources {
            env: Some(OsStr::new("")),
            ..no_flag
        };
        assert_eq!(
            resolve_kind_dir(kind, no_env),
            (PathBuf::from("/saved"), DirVia::Config)
        );
        let none = DirSources {
            saved: None,
            ..no_env
        };
        assert_eq!(
            resolve_kind_dir(kind, none),
            (
                PathBuf::from("/base/artifacts/recordings"),
                DirVia::Artifacts
            )
        );
        let default = DirSources {
            artifacts_env: false,
            ..none
        };
        assert_eq!(
            resolve_kind_dir(ArtifactKind::Screenshots, default),
            (PathBuf::from("/base/artifacts"), DirVia::Default)
        );
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s019_config_path_follows_nautaz_then_xdg_then_home() {
        let get = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| OsString::from(*v))
            }
        };
        assert_eq!(
            config_path(&get(&[("NAUTAZ_CONFIG_DIR", "/t/c"), ("HOME", "/h")])),
            Some(PathBuf::from("/t/c/artifacts.json"))
        );
        assert_eq!(
            config_path(&get(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")])),
            Some(PathBuf::from("/x/nautaz/artifacts.json"))
        );
        assert_eq!(
            config_path(&get(&[("XDG_CONFIG_HOME", "rel"), ("HOME", "/h")])),
            Some(PathBuf::from("/h/.config/nautaz/artifacts.json"))
        );
        // Spec 034: Windows has no HOME; the settings go to %APPDATA%\nautaz, as desktop.json.
        assert_eq!(
            config_path(&get(&[("APPDATA", "/ad")])),
            Some(PathBuf::from("/ad/nautaz/artifacts.json"))
        );
        assert_eq!(
            config_path(&get(&[("HOME", "/h"), ("APPDATA", "/ad")])),
            Some(PathBuf::from("/h/.config/nautaz/artifacts.json"))
        );
        assert_eq!(config_path(&get(&[])), None);
    }

    #[test]
    fn s019_system_profile_and_shared_roots_are_refused() {
        let profile = Path::new("/home/u/.local/share/nautaz-profile");
        for refused in [
            "/",
            "/etc",
            "/etc/nautaz",
            "/usr/share/x",
            "/proc/1",
            "/sys",
            "/dev/shm/x",
            "/boot",
            "/var/lib/x",
            "/home",
            "/tmp",
            "/run/user/1000",
        ] {
            assert!(
                refused_reason(Path::new(refused), Some(profile)).is_some(),
                "{refused}"
            );
        }
        assert!(refused_reason(profile, Some(profile)).is_some());
        assert!(refused_reason(&profile.join("Default"), Some(profile)).is_some());
        for fine in [
            "/home/u/Videos/nautaz",
            "/tmp/claude/x",
            "/media/u/disk/rec",
            "/var/tmp/n",
        ] {
            assert_eq!(
                refused_reason(Path::new(fine), Some(profile)),
                None,
                "{fine}"
            );
        }
    }

    #[test]
    fn s019_macos_private_aliases_are_refused_like_their_targets() {
        // macOS resolves /etc, /var and /tmp to /private/...: a canonicalized path must be
        // judged like the path it aliases.
        for (refused, reason) in [
            ("/private/etc/nautaz", "is a system folder"),
            ("/private/var/log/x", "is a system folder"),
            (
                "/private/tmp",
                "is a shared system folder; use a sub-folder",
            ),
            (
                "/private/var",
                "is a shared system folder; use a sub-folder",
            ),
        ] {
            assert_eq!(
                refused_reason(Path::new(refused), None),
                Some(reason),
                "{refused}"
            );
        }
        for fine in [
            "/private/tmp/claude/x",
            "/private/var/tmp/n",
            "/private/var/folders/ab/T/x",
        ] {
            assert_eq!(refused_reason(Path::new(fine), None), None, "{fine}");
        }
    }

    #[test]
    fn s019_check_dir_creates_private_and_refuses_symlinks() {
        let root = temp("check");
        let target = root.join("Videos/nautaz");
        let path = check_dir(ArtifactKind::Recordings, target.to_str().unwrap(), None).unwrap();
        assert_eq!(path, target);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
            std::os::unix::fs::symlink(&target, root.join("link")).unwrap();
            let error = check_dir(
                ArtifactKind::Recordings,
                root.join("link").to_str().unwrap(),
                None,
            )
            .unwrap_err();
            assert_eq!(error.code, "ARTIFACT_DIR_REFUSED");
            // A symlinked parent that resolves into a system folder is refused too.
            std::os::unix::fs::symlink("/etc", root.join("etc-link")).unwrap();
            let error = check_dir(
                ArtifactKind::Screenshots,
                root.join("etc-link/nautaz").to_str().unwrap(),
                None,
            )
            .unwrap_err();
            assert_eq!(error.code, "ARTIFACT_DIR_REFUSED");
            assert_eq!(error.details.unwrap()["reason"], "is a system folder");
        }
        let file = root.join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(check_dir(ArtifactKind::Pdf, file.to_str().unwrap(), None).is_err());
        let profile = root.join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        let error = check_dir(
            ArtifactKind::Pdf,
            profile.join("out").to_str().unwrap(),
            Some(&profile),
        )
        .unwrap_err();
        assert_eq!(error.code, "ARTIFACT_DIR_REFUSED");
        assert_eq!(
            check_dir(ArtifactKind::Pdf, "relative", None)
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s019_registry_set_reset_and_defaults_persist_and_apply_at_once() {
        let root = temp("registry");
        let config = root.join("cfg/artifacts.json");
        let base = root.join("artifacts");
        let make = |env: EnvReader| {
            ArtifactRegistry::new(
                BTreeMap::new(),
                None,
                Some(config.clone()),
                base.clone(),
                env,
            )
        };
        let mut registry = make(env_of(&[]));
        assert_eq!(
            registry.resolve(ArtifactKind::Recordings),
            (base.join("recordings"), DirVia::Default)
        );
        let videos = root.join("Videos");
        let mut set = ArtifactsQuery::new(ArtifactsAction::SetDirs);
        set.recordings = Some(videos.display().to_string());
        let view = registry.execute(&set).unwrap();
        assert_eq!(view["dirs"]["recordings"]["via"], "config");
        assert_eq!(view["changed"], json!(["recordings"]));
        assert_eq!(registry.dir(ArtifactKind::Recordings), videos);
        let layout = registry.layout();
        assert!(
            layout
                .dirs
                .contains(&(Category::Recordings, videos.clone(), true))
        );
        assert!(
            layout
                .dirs
                .contains(&(Category::Screenshots, base.clone(), false))
        );
        // Saved: a new registry (a restart) reads it back.
        assert_eq!(make(env_of(&[])).dir(ArtifactKind::Recordings), videos);
        // An env override wins and is reported.
        let env = root.join("env");
        let overridden = make(env_of(&[("NAUTAZ_RECORDINGS_DIR", env.to_str().unwrap())]));
        let view = overridden.view();
        assert_eq!(view["dirs"]["recordings"]["via"], "env");
        assert_eq!(view["dirs"]["recordings"]["overriddenBy"], "env");
        // A refused folder changes nothing (all or nothing).
        let mut bad = ArtifactsQuery::new(ArtifactsAction::SetDirs);
        bad.screenshots = Some(root.join("Pictures").display().to_string());
        bad.pdf = Some("/etc/nautaz".into());
        assert_eq!(
            registry.execute(&bad).unwrap_err().code,
            "ARTIFACT_DIR_REFUSED"
        );
        assert_eq!(
            registry.resolve(ArtifactKind::Screenshots).1,
            DirVia::Default
        );
        // Defaults.
        let mut defaults = ArtifactsQuery::new(ArtifactsAction::SetDefaults);
        defaults.format = Some("mp4".into());
        let view = registry.execute(&defaults).unwrap();
        assert_eq!(
            view["recordingDefaults"],
            json!({"format":"mp4","codec":"vp9","via":"config"})
        );
        // Reset one kind, then the defaults.
        let mut reset = ArtifactsQuery::new(ArtifactsAction::Reset);
        reset.kinds = Some(vec![ArtifactKind::Recordings]);
        registry.execute(&reset).unwrap();
        assert_eq!(
            registry.resolve(ArtifactKind::Recordings).1,
            DirVia::Default
        );
        let mut forget = ArtifactsQuery::new(ArtifactsAction::SetDefaults);
        forget.reset = Some(true);
        registry.execute(&forget).unwrap();
        assert_eq!(
            registry.recording_defaults(),
            (RecordDefaults::default(), DirVia::Default)
        );
        let saved = std::fs::read_to_string(&config).unwrap();
        assert!(SavedArtifacts::parse(&saved).unwrap().is_empty(), "{saved}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&config).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s019_saved_file_drops_invalid_entries_and_survives_corruption() {
        let saved = SavedArtifacts::parse(
            r#"{"dirs":{"recordings":"/r","screenshots":"rel","downloads":"/d"},"recording":{"format":"mp4","codec":"vp8"}}"#,
        )
        .unwrap();
        assert_eq!(saved.dirs.len(), 1);
        assert_eq!(saved.recording, None);
        assert!(SavedArtifacts::parse("{not json").is_err());
        let root = temp("corrupt");
        let config = root.join("artifacts.json");
        std::fs::write(&config, "{not json").unwrap();
        let registry = ArtifactRegistry::new(
            BTreeMap::new(),
            None,
            Some(config),
            root.clone(),
            env_of(&[]),
        );
        assert!(registry.load_warning().is_some());
        assert_eq!(registry.resolve(ArtifactKind::Pdf).1, DirVia::Default);
        let none = ArtifactRegistry::new(BTreeMap::new(), None, None, root.clone(), env_of(&[]));
        let mut set = ArtifactsQuery::new(ArtifactsAction::SetDefaults);
        set.codec = Some("vp9".into());
        let mut none = none;
        assert_eq!(none.execute(&set).unwrap_err().code, "CONFIG_UNAVAILABLE");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn upload_limits_persist_apply_at_once_and_report_the_source() {
        const MIB: u64 = 1024 * 1024;
        let root = temp("uploads");
        let config = root.join("cfg/artifacts.json");
        let make = |env: EnvReader| {
            ArtifactRegistry::new(
                BTreeMap::new(),
                None,
                Some(config.clone()),
                root.clone(),
                env,
            )
        };
        let mut registry = make(env_of(&[]));
        assert_eq!(registry.upload_limits(), UploadLimits::default());
        let view = registry
            .execute(&ArtifactsQuery::new(ArtifactsAction::UploadLimits))
            .unwrap();
        let limits = &view["uploadLimits"];
        assert_eq!(
            limits["maxFileBytes"],
            UploadLimits::default().max_file_bytes
        );
        assert_eq!(
            limits["via"],
            json!({"maxFileBytes": "default", "maxTotalBytes": "default"})
        );
        assert_eq!(limits["saved"], Value::Null);
        assert_eq!(limits["default"], json!(UploadLimits::default()));
        assert_eq!(
            limits["env"],
            json!({"maxFileBytes": "NAUTAZ_UPLOAD_MAX_FILE_BYTES", "maxTotalBytes": "NAUTAZ_UPLOAD_MAX_TOTAL_BYTES"})
        );
        assert_eq!(limits["min"], MIN_UPLOAD_LIMIT_BYTES);
        assert_eq!(limits["max"], MAX_UPLOAD_LIMIT_BYTES);
        // Partial set: the missing field keeps the default; applied at once and saved.
        let mut set = ArtifactsQuery::new(ArtifactsAction::SetUploadLimits);
        set.max_file_bytes = Some(10 * MIB);
        let view = registry.execute(&set).unwrap();
        assert_eq!(view["changed"], json!(["uploadLimits"]));
        let expected =
            UploadLimits::new(10 * MIB, UploadLimits::default().max_total_bytes).unwrap();
        assert_eq!(registry.upload_limits(), expected);
        assert_eq!(view["uploadLimits"]["via"]["maxFileBytes"], "config");
        assert_eq!(make(env_of(&[])).upload_limits(), expected);
        let text = std::fs::read_to_string(&config).unwrap();
        assert!(text.contains("\"uploads\""), "{text}");
        // The pair is checked against the current limits: nothing changes on error.
        let mut bad = ArtifactsQuery::new(ArtifactsAction::SetUploadLimits);
        bad.max_total_bytes = Some(5 * MIB);
        assert_eq!(registry.execute(&bad).unwrap_err().code, "INVALID_ARGUMENT");
        assert_eq!(registry.upload_limits(), expected);
        // An env variable wins per limit and is reported; an invalid one is ignored.
        let overridden = make(env_of(&[
            ("NAUTAZ_UPLOAD_MAX_TOTAL_BYTES", "20971520"),
            ("NAUTAZ_UPLOAD_MAX_FILE_BYTES", "huge"),
        ]));
        assert_eq!(
            overridden.upload_limits(),
            UploadLimits::new(10 * MIB, 20 * MIB).unwrap()
        );
        let view = overridden.view();
        assert_eq!(view["uploadLimits"]["via"]["maxTotalBytes"], "env");
        assert_eq!(view["uploadLimits"]["via"]["maxFileBytes"], "config");
        assert_eq!(
            view["uploadLimits"]["ignoredEnv"],
            json!(["NAUTAZ_UPLOAD_MAX_FILE_BYTES"])
        );
        // Setting the defaults back, or reset, removes the key.
        let mut default = ArtifactsQuery::new(ArtifactsAction::SetUploadLimits);
        default.max_file_bytes = Some(UploadLimits::default().max_file_bytes);
        registry.execute(&default).unwrap();
        assert!(
            !std::fs::read_to_string(&config)
                .unwrap()
                .contains("uploads")
        );
        registry.execute(&set).unwrap();
        let mut reset = ArtifactsQuery::new(ArtifactsAction::SetUploadLimits);
        reset.reset = Some(true);
        let view = registry.execute(&reset).unwrap();
        assert_eq!(view["uploadLimits"]["saved"], Value::Null);
        assert_eq!(registry.upload_limits(), UploadLimits::default());
        let saved = std::fs::read_to_string(&config).unwrap();
        assert!(SavedArtifacts::parse(&saved).unwrap().is_empty(), "{saved}");
        // A broken saved pair is dropped on load.
        let parsed =
            SavedArtifacts::parse(r#"{"uploads":{"maxFileBytes":10,"maxTotalBytes":20}}"#).unwrap();
        assert_eq!(parsed.uploads, None);
        let parsed = SavedArtifacts::parse(
            r#"{"uploads":{"maxFileBytes":1048576,"maxTotalBytes":2097152}}"#,
        )
        .unwrap();
        assert_eq!(
            parsed.uploads,
            Some(UploadLimits::new(MIB, 2 * MIB).unwrap())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn s019_flags_win_and_are_absolute() {
        let root = temp("flags");
        let mut flags = BTreeMap::new();
        flags.insert(ArtifactKind::Screenshots, PathBuf::from("shots"));
        let registry = ArtifactRegistry::new(
            flags,
            None,
            None,
            root.clone(),
            env_of(&[("NAUTAZ_SCREENSHOTS_DIR", "/env")]),
        );
        let (dir, via) = registry.resolve(ArtifactKind::Screenshots);
        assert_eq!(via, DirVia::Flag);
        assert!(dir.is_absolute() && dir.ends_with("shots"));
        let _ = std::fs::remove_dir_all(&root);
    }

    // Unix paths; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s033_r3_state_folder_precedence_and_never_pruned() {
        // Same precedence as spec 019; default `<artifacts>/state`; no retention category.
        assert_eq!(category(ArtifactKind::State), None);
        let root = temp("s033");
        let config = root.join("cfg/artifacts.json");
        let base = root.join("artifacts");
        let make = |flags: BTreeMap<ArtifactKind, PathBuf>, env: EnvReader| {
            ArtifactRegistry::new(flags, None, Some(config.clone()), base.clone(), env)
        };
        let mut registry = make(BTreeMap::new(), env_of(&[]));
        assert_eq!(
            registry.resolve(ArtifactKind::State),
            (base.join("state"), DirVia::Default)
        );
        let chosen = root.join("auth");
        let mut set = ArtifactsQuery::new(ArtifactsAction::SetDirs);
        set.state = Some(chosen.display().to_string());
        let view = registry.execute(&set).unwrap();
        assert_eq!(view["dirs"]["state"]["via"], "config");
        assert_eq!(view["dirs"]["state"]["flag"], "--state-dir");
        assert_eq!(registry.dir(ArtifactKind::State), chosen);
        let env = root.join("env-state");
        let overridden = make(
            BTreeMap::new(),
            env_of(&[("NAUTAZ_STATE_DIR", env.to_str().unwrap())]),
        );
        assert_eq!(overridden.resolve(ArtifactKind::State), (env, DirVia::Env));
        // Never a retention unit, even when it is the screenshots folder's sub-folder.
        let layout = registry.layout();
        assert!(layout.dirs.iter().all(|(_, dir, _)| *dir != chosen));
        assert!(layout.protected.contains(&chosen));
        // System folders are refused for the state folder too.
        let mut bad = ArtifactsQuery::new(ArtifactsAction::SetDirs);
        bad.state = Some("/etc/nautaz".into());
        assert_eq!(
            registry.execute(&bad).unwrap_err().code,
            "ARTIFACT_DIR_REFUSED"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    // Unix paths; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s029_r5_baselines_follow_screenshots_unless_configured() {
        let root = temp("baselines");
        let config = root.join("cfg/artifacts.json");
        let base = root.join("artifacts");
        let make = |flags: BTreeMap<ArtifactKind, PathBuf>, env: EnvReader| {
            ArtifactRegistry::new(flags, None, Some(config.clone()), base.clone(), env)
        };
        let baselines = ArtifactKind::Baselines;
        // Default: `<screenshots>/baselines`, so nothing moves for existing users.
        let mut registry = make(BTreeMap::new(), env_of(&[]));
        assert_eq!(
            registry.resolve(baselines),
            (base.join("baselines"), DirVia::Default)
        );
        // It follows a moved screenshots folder.
        let shots = root.join("Pictures");
        let mut set = ArtifactsQuery::new(ArtifactsAction::SetDirs);
        set.screenshots = Some(shots.display().to_string());
        registry.execute(&set).unwrap();
        assert_eq!(
            registry.resolve(baselines),
            (shots.join("baselines"), DirVia::Default)
        );
        let view = registry.view();
        assert_eq!(
            view["dirs"]["baselines"]["default"],
            shots.join("baselines").display().to_string()
        );
        assert_eq!(view["dirs"]["baselines"]["defaultUnder"], "screenshots");
        // Saved folder (e.g. inside the user's repository).
        let repo = root.join("repo/visual-baselines");
        let mut set = ArtifactsQuery::new(ArtifactsAction::SetDirs);
        set.baselines = Some(repo.display().to_string());
        let view = registry.execute(&set).unwrap();
        assert_eq!(view["dirs"]["baselines"]["via"], "config");
        assert_eq!(registry.dir(baselines), repo);
        assert_eq!(make(BTreeMap::new(), env_of(&[])).dir(baselines), repo);
        // Env beats saved, the flag beats env.
        let env = make(
            BTreeMap::new(),
            env_of(&[("NAUTAZ_BASELINES_DIR", "/srv/ci/baselines")]),
        );
        assert_eq!(
            env.resolve(baselines),
            (PathBuf::from("/srv/ci/baselines"), DirVia::Env)
        );
        let mut flags = BTreeMap::new();
        flags.insert(baselines, PathBuf::from("/flag/baselines"));
        let flagged = make(flags, env_of(&[("NAUTAZ_BASELINES_DIR", "/env")]));
        assert_eq!(flagged.resolve(baselines).1, DirVia::Flag);
        // Retention never measures or prunes it: it is protected, not a category.
        let layout = registry.layout();
        assert!(layout.dirs.iter().all(|(_, dir, _)| dir != &repo));
        assert!(layout.protected.contains(&repo));
        // Reset brings back the default under screenshots.
        let mut reset = ArtifactsQuery::new(ArtifactsAction::Reset);
        reset.kinds = Some(vec![baselines]);
        registry.execute(&reset).unwrap();
        assert_eq!(
            registry.resolve(baselines),
            (shots.join("baselines"), DirVia::Default)
        );
        assert!(
            registry
                .layout()
                .protected
                .contains(&shots.join("baselines"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    // Unix paths; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s032_r5_har_and_traces_dir_precedence_and_quota() {
        use crate::retention::{QuotaPolicy, Usage, check_quota, scan_layout};
        // Wire names, flags and variables of the two new kinds.
        assert_eq!(ArtifactKind::parse("har"), Some(ArtifactKind::Har));
        assert_eq!(ArtifactKind::parse("traces"), Some(ArtifactKind::Traces));
        assert_eq!(ArtifactKind::Har.flag(), "--har-dir");
        assert_eq!(ArtifactKind::Traces.env(), "NAUTAZ_TRACES_DIR");
        assert_eq!(category(ArtifactKind::Har), Some(Category::Har));
        assert_eq!(category(ArtifactKind::Traces), Some(Category::Traces));

        // Same precedence as spec 019: flag > env > saved > NAUTAZ_ARTIFACTS > default.
        let root = temp("s032");
        let config = root.join("cfg/artifacts.json");
        let base = root.join("artifacts");
        let flag = root.join("flag-traces");
        let make = |flags: BTreeMap<ArtifactKind, PathBuf>, env: EnvReader| {
            ArtifactRegistry::new(flags, None, Some(config.clone()), base.clone(), env)
        };
        let mut registry = make(BTreeMap::new(), env_of(&[]));
        assert_eq!(
            registry.resolve(ArtifactKind::Har),
            (base.join("har"), DirVia::Default)
        );
        assert_eq!(
            registry.resolve(ArtifactKind::Traces),
            (base.join("traces"), DirVia::Default)
        );
        let har = root.join("Har");
        let mut set = ArtifactsQuery::new(ArtifactsAction::SetDirs);
        set.har = Some(har.display().to_string());
        let view = registry.execute(&set).unwrap();
        assert_eq!(view["dirs"]["har"]["via"], "config");
        assert_eq!(view["dirs"]["traces"]["flag"], "--traces-dir");
        assert_eq!(registry.dir(ArtifactKind::Har), har);
        let env = root.join("env-har");
        let overridden = make(
            BTreeMap::from([(ArtifactKind::Traces, flag.clone())]),
            env_of(&[("NAUTAZ_HAR_DIR", env.to_str().unwrap())]),
        );
        assert_eq!(overridden.resolve(ArtifactKind::Har), (env, DirVia::Env));
        assert_eq!(
            overridden.resolve(ArtifactKind::Traces),
            (flag, DirVia::Flag)
        );
        // System folders are refused for the new kinds too.
        let mut bad = ArtifactsQuery::new(ArtifactsAction::SetDirs);
        bad.traces = Some("/etc/nautaz".into());
        assert_eq!(
            registry.execute(&bad).unwrap_err().code,
            "ARTIFACT_DIR_REFUSED"
        );
        // reset forgets only the kinds given.
        let mut reset = ArtifactsQuery::new(ArtifactsAction::Reset);
        reset.kinds = Some(vec![ArtifactKind::Har]);
        registry.execute(&reset).unwrap();
        assert_eq!(registry.resolve(ArtifactKind::Har).1, DirVia::Default);

        // Retention: own categories in the layout, own quotas, Nautaz names only in a
        // folder the user chose.
        let traces = root.join("Traces");
        let mut set = ArtifactsQuery::new(ArtifactsAction::SetDirs);
        set.traces = Some(traces.display().to_string());
        registry.execute(&set).unwrap();
        let layout = registry.layout();
        assert!(
            layout
                .dirs
                .contains(&(Category::Har, base.join("har"), false))
        );
        assert!(
            layout
                .dirs
                .contains(&(Category::Traces, traces.clone(), true))
        );
        std::fs::create_dir_all(base.join("har")).unwrap();
        let id = uuid::Uuid::new_v4();
        std::fs::write(base.join("har").join(format!("{id}.har")), [0u8; 10]).unwrap();
        std::fs::write(traces.join(format!("{id}.json")), [0u8; 30]).unwrap();
        std::fs::write(traces.join("user-notes.json"), [0u8; 99]).unwrap();
        let usage = Usage::of(&scan_layout(&layout));
        assert_eq!((usage.har, usage.traces), (10, 30));
        assert_eq!(Usage::of(&scan_layout(&layout)).to_json()["traces"], 30);

        let policy = QuotaPolicy::from_env_values(None, None, None, Some("20"), Some("0")).unwrap();
        assert_eq!((policy.har, policy.traces), (20, 0));
        assert!(check_quota(&policy, &usage, Category::Har, 0).is_ok());
        assert!(check_quota(&policy, &usage, Category::Traces, 0).is_ok());
        let full = Usage { har: 20, ..usage };
        let error = check_quota(&policy, &full, Category::Har, 0).unwrap_err();
        assert_eq!(error.code, "QUOTA_EXCEEDED");
        assert_eq!(error.details.unwrap()["scope"], "har");
        assert!(QuotaPolicy::from_env_values(None, None, None, Some("x"), None).is_err());
        let defaults = QuotaPolicy::default().to_json();
        assert!(defaults["harBytes"].is_u64() && defaults["tracesBytes"].is_u64());
        let _ = std::fs::remove_dir_all(&root);
    }

    // Unix paths; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s051_h01_heap_folder_category_and_quota() {
        use crate::retention::{ENV_QUOTA_HEAP, QuotaPolicy, Usage, check_quota, scan_layout};
        assert_eq!(category(ArtifactKind::Heap), Some(Category::Heap));
        assert_eq!(Category::parse("heap"), Some(Category::Heap));
        let root = temp("s051");
        let config = root.join("cfg/artifacts.json");
        let base = root.join("artifacts");
        let registry = ArtifactRegistry::new(
            BTreeMap::new(),
            None,
            Some(config.clone()),
            base.clone(),
            env_of(&[]),
        );
        assert_eq!(
            registry.resolve(ArtifactKind::Heap),
            (base.join("heap"), DirVia::Default)
        );
        let layout = registry.layout();
        assert!(
            layout
                .dirs
                .contains(&(Category::Heap, base.join("heap"), false))
        );
        std::fs::create_dir_all(base.join("heap")).unwrap();
        let id = uuid::Uuid::new_v4();
        std::fs::write(
            base.join("heap")
                .join(nautaz_protocol::heap_snapshot_file_name(&id.to_string())),
            [0u8; 40],
        )
        .unwrap();
        let usage = Usage::of(&scan_layout(&layout));
        assert_eq!(usage.heap, 40);
        assert_eq!(usage.to_json()["heap"], 40);
        assert_eq!(usage.total(), 40);
        let policy = QuotaPolicy::default().with_heap_env(Some("40")).unwrap();
        assert_eq!(policy.heap, 40);
        let error = check_quota(&policy, &usage, Category::Heap, 0).unwrap_err();
        assert_eq!(error.details.unwrap()["scope"], "heap");
        assert!(QuotaPolicy::default().with_heap_env(Some("x")).is_err());
        assert!(QuotaPolicy::default().to_json()["heapBytes"].is_u64());
        assert_eq!(ENV_QUOTA_HEAP, "NAUTAZ_QUOTA_HEAP_BYTES");
        let _ = std::fs::remove_dir_all(&root);
    }
}
