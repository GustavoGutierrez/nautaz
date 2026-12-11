//! Spec 019: the `artifacts` command (output folders and recording defaults).
//!
//! `dirs` reads the effective folder of each artifact kind and where it comes from;
//! `setDirs` saves new folders (applied at once, no restart); `reset` forgets saved
//! folders; `setDefaults` saves the default recording container/codec;
//! `uploadLimits`/`setUploadLimits` read and change the upload size limits
//! ([`UploadLimits`]). Only the wire
//! shape and the syntactic checks live here: the filesystem checks (system folders,
//! symlinks, writability, the profile) are in `nautaz_runtime::artifact_dirs`.

use super::*;

use serde::{Deserialize, Serialize};

/// Longest accepted folder path, in bytes.
pub const MAX_ARTIFACT_DIR_LEN: usize = 1024;

/// Artifact kinds with a configurable output folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum ArtifactKind {
    Screenshots,
    Recordings,
    Pdf,
    Evidence,
    /// Spec 029 (P7): references of `expect kind:"screenshot"`. Versioned with the user's
    /// project, never pruned; default `<screenshots>/baselines`.
    Baselines,
    /// Spec 032: `har` exports.
    Har,
    /// Spec 032: `trace stop` files.
    Traces,
    /// Spec 033 (R3): state files saved or loaded by `name` (the only form over MCP).
    /// Credentials: never pruned; default `<artifacts>/state`.
    State,
    /// Spec 051 (H01): `heap snapshot` files (`.heapsnapshot`, 0600; own quota).
    Heap,
}
impl ArtifactKind {
    pub const ALL: [ArtifactKind; 9] = [
        ArtifactKind::Screenshots,
        ArtifactKind::Recordings,
        ArtifactKind::Pdf,
        ArtifactKind::Evidence,
        ArtifactKind::Baselines,
        ArtifactKind::Har,
        ArtifactKind::Traces,
        ArtifactKind::State,
        ArtifactKind::Heap,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Screenshots => "screenshots",
            Self::Recordings => "recordings",
            Self::Pdf => "pdf",
            Self::Evidence => "evidence",
            Self::Baselines => "baselines",
            Self::Har => "har",
            Self::Traces => "traces",
            Self::State => "state",
            Self::Heap => "heap",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
    /// Startup flag (`--recordings-dir`).
    pub fn flag(self) -> &'static str {
        match self {
            Self::Screenshots => "--screenshots-dir",
            Self::Recordings => "--recordings-dir",
            Self::Pdf => "--pdf-dir",
            Self::Evidence => "--evidence-dir",
            Self::Baselines => "--baselines-dir",
            Self::Har => "--har-dir",
            Self::Traces => "--traces-dir",
            Self::State => "--state-dir",
            Self::Heap => "--heap-dir",
        }
    }
    /// Environment variable (`NAUTAZ_RECORDINGS_DIR`).
    pub fn env(self) -> &'static str {
        match self {
            Self::Screenshots => "NAUTAZ_SCREENSHOTS_DIR",
            Self::Recordings => "NAUTAZ_RECORDINGS_DIR",
            Self::Pdf => "NAUTAZ_PDF_DIR",
            Self::Evidence => "NAUTAZ_EVIDENCE_DIR",
            Self::Baselines => "NAUTAZ_BASELINES_DIR",
            Self::Har => "NAUTAZ_HAR_DIR",
            Self::Traces => "NAUTAZ_TRACES_DIR",
            Self::State => "NAUTAZ_STATE_DIR",
            Self::Heap => "NAUTAZ_HEAP_DIR",
        }
    }
    /// Sub-folder of the artifacts base in the preconfigured layout (`""` = the base), or
    /// of [`Self::default_parent`] when it has one.
    pub fn default_subdir(self) -> &'static str {
        match self {
            Self::Screenshots => "",
            Self::Recordings => "recordings",
            Self::Pdf => "pdf",
            Self::Evidence => "evidence",
            Self::Baselines => "baselines",
            Self::Har => "har",
            Self::Traces => "traces",
            Self::State => "state",
            Self::Heap => "heap",
        }
    }
    /// The kind whose effective folder holds this kind's default (baselines follow the
    /// screenshots folder, as in spec 023); `None` = under the artifacts base.
    pub fn default_parent(self) -> Option<Self> {
        match self {
            Self::Baselines => Some(Self::Screenshots),
            _ => None,
        }
    }
}

/// Where an effective folder comes from, highest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DirVia {
    /// `--recordings-dir` at startup.
    Flag,
    /// `NAUTAZ_RECORDINGS_DIR`.
    Env,
    /// Saved with `artifacts setDirs` (`<config>/artifacts.json`).
    Config,
    /// Under `NAUTAZ_ARTIFACTS`.
    Artifacts,
    /// The preconfigured layout (`./artifacts` for Cargo builds, else the XDG data dir).
    Default,
}
impl DirVia {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flag => "flag",
            Self::Env => "env",
            Self::Config => "config",
            Self::Artifacts => "artifacts",
            Self::Default => "default",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtifactsAction {
    /// Effective folders, their origin, the saved ones and the recording defaults.
    Dirs,
    /// Save folders (absolute paths) and apply them at once.
    SetDirs,
    /// Forget saved folders (`kinds`, default all).
    Reset,
    /// Save the default recording container/codec (`format`/`codec`, or `reset:true`).
    SetDefaults,
    /// Effective upload size limits and where they come from (same view as `dirs`).
    UploadLimits,
    /// Save the upload size limits (`maxFileBytes`/`maxTotalBytes`, or `reset:true`).
    SetUploadLimits,
    /// Spec 044-A: saved report brands (the built-in `nautaz` first) and the default.
    ReportBrands,
    /// Spec 044-A: one brand resolved (`id`), with field sources, contrast and warnings.
    ReportBrand,
    /// Spec 044-A: validate a brand without saving (`brand`, optionally over `id`).
    PreviewReportBrand,
    /// Spec 044-A: create or update a saved brand (`id` + partial `brand`).
    SetReportBrand,
    /// Spec 044-A: delete a saved brand (if it was the default, the default is `nautaz`).
    DeleteReportBrand,
    /// Spec 044-A: choose the default brand (`id`; absent, `null` or `nautaz` = built-in).
    SetDefaultReportBrand,
    /// Spec 044-A: reset a saved brand (`id`, `fields` or everything but its name).
    ResetReportBrand,
}
impl ArtifactsAction {
    /// Spec 044-A: the report brand actions (served by `nautaz_runtime::report_brands`).
    pub fn is_report_brand(self) -> bool {
        matches!(
            self,
            Self::ReportBrands
                | Self::ReportBrand
                | Self::PreviewReportBrand
                | Self::SetReportBrand
                | Self::DeleteReportBrand
                | Self::SetDefaultReportBrand
                | Self::ResetReportBrand
        )
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dirs => "dirs",
            Self::SetDirs => "setDirs",
            Self::Reset => "reset",
            Self::SetDefaults => "setDefaults",
            Self::UploadLimits => "uploadLimits",
            Self::SetUploadLimits => "setUploadLimits",
            Self::ReportBrands => "reportBrands",
            Self::ReportBrand => "reportBrand",
            Self::PreviewReportBrand => "previewReportBrand",
            Self::SetReportBrand => "setReportBrand",
            Self::DeleteReportBrand => "deleteReportBrand",
            Self::SetDefaultReportBrand => "setDefaultReportBrand",
            Self::ResetReportBrand => "resetReportBrand",
        }
    }
}

/// `artifacts` parameters. Host-level: no space and no lease (like `cookies setDefault`);
/// only reachable through the protocol (socket, stdin, the window's own controls).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactsQuery {
    pub action: ArtifactsAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshots: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recordings: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    /// Spec 029: folder of the visual assertion references.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baselines: Option<String>,
    /// Spec 032: `setDirs` folder of `har` exports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub har: Option<String>,
    /// Spec 032: `setDirs` folder of `trace` files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub traces: Option<String>,
    /// Spec 033: folder of the state files (`state` by `name`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Spec 051: folder of the heap snapshots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heap: Option<String>,
    /// `reset`: kinds to forget (default all).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<ArtifactKind>>,
    /// `setDefaults`: container (`webm`/`mp4`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// `setDefaults`: codec (`vp8`/`vp9`/`h264`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
    /// `setDefaults`/`setUploadLimits`: forget the saved values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<bool>,
    /// `setUploadLimits`: per-file limit in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_file_bytes: Option<u64>,
    /// `setUploadLimits`: per-upload-set limit in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_total_bytes: Option<u64>,
    /// Spec 044-A: report brand id (`[a-z0-9-]{1,40}`; `nautaz` = built-in).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Spec 044-A: brand body or partial patch (`null` removes a field).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<serde_json::Value>,
    /// Spec 044-A: `resetReportBrand` fields (default: everything but the name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<String>>,
    /// Spec 044-A: `uploads` = logo paths are names under the uploads folder (MCP always
    /// sets it); absent = absolute paths (CLI, socket).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_root: Option<String>,
}

impl ArtifactsQuery {
    pub fn new(action: ArtifactsAction) -> Self {
        Self {
            action,
            screenshots: None,
            recordings: None,
            pdf: None,
            evidence: None,
            baselines: None,
            har: None,
            traces: None,
            state: None,
            heap: None,
            kinds: None,
            format: None,
            codec: None,
            reset: None,
            max_file_bytes: None,
            max_total_bytes: None,
            id: None,
            brand: None,
            fields: None,
            logo_root: None,
        }
    }

    /// `setUploadLimits`: the limits given (`None` for `reset:true`).
    pub fn upload_limits_change(&self) -> Option<(Option<u64>, Option<u64>)> {
        if self.reset == Some(true) {
            return None;
        }
        Some((self.max_file_bytes, self.max_total_bytes))
    }

    /// Folders given to `setDirs`, in kind order.
    pub fn dirs(&self) -> Vec<(ArtifactKind, &str)> {
        let mut dirs = Vec::new();
        for (kind, value) in [
            (ArtifactKind::Screenshots, &self.screenshots),
            (ArtifactKind::Recordings, &self.recordings),
            (ArtifactKind::Pdf, &self.pdf),
            (ArtifactKind::Evidence, &self.evidence),
            (ArtifactKind::Baselines, &self.baselines),
            (ArtifactKind::Har, &self.har),
            (ArtifactKind::Traces, &self.traces),
            (ArtifactKind::State, &self.state),
            (ArtifactKind::Heap, &self.heap),
        ] {
            if let Some(value) = value {
                dirs.push((kind, value.as_str()));
            }
        }
        dirs
    }

    /// `reset`: the kinds to forget (all when omitted).
    pub fn reset_kinds(&self) -> Vec<ArtifactKind> {
        match &self.kinds {
            Some(kinds) => {
                let mut kinds = kinds.clone();
                kinds.sort();
                kinds.dedup();
                kinds
            }
            None => ArtifactKind::ALL.to_vec(),
        }
    }

    /// `setDefaults`: the new defaults, or `None` for `reset:true`.
    pub fn defaults(&self) -> Result<Option<RecordDefaults>, CommandError> {
        if self.reset == Some(true) {
            return Ok(None);
        }
        RecordDefaults::from_parts(self.format.as_deref(), self.codec.as_deref()).map(Some)
    }

    pub fn validate(&self) -> Result<(), CommandError> {
        let action = self.action.as_str();
        let refuse = |field: &str| {
            Err(CommandError::invalid_argument(format!(
                "artifacts {action} does not take {field}"
            )))
        };
        let has_dirs = !self.dirs().is_empty();
        let has_defaults = self.format.is_some() || self.codec.is_some();
        let has_limits = self.max_file_bytes.is_some() || self.max_total_bytes.is_some();
        if has_limits && self.action != ArtifactsAction::SetUploadLimits {
            return refuse("maxFileBytes/maxTotalBytes");
        }
        if has_dirs && self.action != ArtifactsAction::SetDirs {
            return refuse(
                "folders (screenshots/recordings/pdf/evidence/baselines/har/traces/state/heap)",
            );
        }
        if self.kinds.is_some() && self.action != ArtifactsAction::Reset {
            return refuse("kinds");
        }
        if has_defaults && self.action != ArtifactsAction::SetDefaults {
            return refuse("format/codec");
        }
        if self.reset.is_some()
            && !matches!(
                self.action,
                ArtifactsAction::SetDefaults | ArtifactsAction::SetUploadLimits
            )
        {
            return refuse("reset");
        }
        self.validate_brand_fields()?;
        match self.action {
            ArtifactsAction::Dirs | ArtifactsAction::UploadLimits => Ok(()),
            ArtifactsAction::ReportBrands
            | ArtifactsAction::ReportBrand
            | ArtifactsAction::PreviewReportBrand
            | ArtifactsAction::SetReportBrand
            | ArtifactsAction::DeleteReportBrand
            | ArtifactsAction::SetDefaultReportBrand
            | ArtifactsAction::ResetReportBrand => Ok(()),
            ArtifactsAction::SetDirs => {
                if !has_dirs {
                    return Err(CommandError::invalid_argument(
                        "artifacts setDirs needs at least one of screenshots, recordings, pdf, evidence, baselines, har, traces, state, heap",
                    ));
                }
                for (kind, dir) in self.dirs() {
                    validate_dir_syntax(kind, dir)?;
                }
                Ok(())
            }
            ArtifactsAction::Reset => match &self.kinds {
                Some(kinds) if kinds.is_empty() => Err(CommandError::invalid_argument(
                    "artifacts reset kinds must not be empty (omit it to reset all)",
                )),
                _ => Ok(()),
            },
            ArtifactsAction::SetDefaults => match (self.reset, has_defaults) {
                (Some(true), false) => Ok(()),
                (Some(true), true) => Err(CommandError::invalid_argument(
                    "artifacts setDefaults takes format/codec or reset:true, not both",
                )),
                (Some(false), _) => Err(CommandError::invalid_argument(
                    "artifacts setDefaults reset must be true when given",
                )),
                (None, _) => self.defaults().map(|_| ()),
            },
            ArtifactsAction::SetUploadLimits => match (self.reset, has_limits) {
                (Some(true), false) => Ok(()),
                (Some(true), true) => Err(CommandError::invalid_argument(
                    "artifacts setUploadLimits takes maxFileBytes/maxTotalBytes or reset:true, not both",
                )),
                (Some(false), _) => Err(CommandError::invalid_argument(
                    "artifacts setUploadLimits reset must be true when given",
                )),
                (None, false) => Err(CommandError::invalid_argument(
                    "artifacts setUploadLimits needs maxFileBytes, maxTotalBytes or reset:true",
                )),
                (None, true) => {
                    // Each value in range now; the pair against the current limits in the
                    // runtime (a missing field keeps its saved or default value).
                    let fallback = UploadLimits::default();
                    match (self.max_file_bytes, self.max_total_bytes) {
                        (Some(file), Some(total)) => UploadLimits::new(file, total).map(|_| ()),
                        (Some(file), None) => {
                            UploadLimits::new(file, file.max(fallback.max_total_bytes)).map(|_| ())
                        }
                        (None, Some(total)) => {
                            UploadLimits::new(total.min(MIN_UPLOAD_LIMIT_BYTES), total).map(|_| ())
                        }
                        (None, None) => Ok(()),
                    }
                }
            },
        }
    }
}

impl ArtifactsQuery {
    /// Spec 044-A: which brand fields each brand action takes.
    fn validate_brand_fields(&self) -> Result<(), CommandError> {
        use ArtifactsAction as A;
        let action = self.action.as_str();
        let refuse = |field: &str| {
            Err(CommandError::invalid_argument(format!(
                "artifacts {action} does not take {field}"
            )))
        };
        let need = |field: &str| {
            Err(CommandError::invalid_argument(format!(
                "artifacts {action} needs {field}"
            )))
        };
        let takes_id = matches!(
            self.action,
            A::ReportBrand
                | A::PreviewReportBrand
                | A::SetReportBrand
                | A::DeleteReportBrand
                | A::SetDefaultReportBrand
                | A::ResetReportBrand
        );
        let takes_brand = matches!(self.action, A::PreviewReportBrand | A::SetReportBrand);
        if self.id.is_some() && !takes_id {
            return refuse("id");
        }
        if self.brand.is_some() && !takes_brand {
            return refuse("brand");
        }
        if self.fields.is_some() && self.action != A::ResetReportBrand {
            return refuse("fields");
        }
        if self.logo_root.is_some() && !takes_brand {
            return refuse("logoRoot");
        }
        if let Some(root) = &self.logo_root
            && root != "uploads"
        {
            return Err(CommandError::invalid_argument(
                "logoRoot must be \"uploads\"",
            ));
        }
        if let Some(id) = &self.id {
            crate::validate_brand_id(id)?;
        }
        match self.action {
            A::ReportBrand | A::SetReportBrand | A::DeleteReportBrand | A::ResetReportBrand
                if self.id.is_none() =>
            {
                need("id")
            }
            A::PreviewReportBrand | A::SetReportBrand if self.brand.is_none() => need("brand"),
            A::ResetReportBrand if self.fields.as_ref().is_some_and(Vec::is_empty) => {
                Err(CommandError::invalid_argument(
                    "artifacts resetReportBrand fields must not be empty (omit it to reset all)",
                ))
            }
            _ => Ok(()),
        }
    }
}

/// Syntactic folder checks shared by the protocol, the flags and the saved file: an
/// absolute path without `..`, NUL or control characters, at most
/// [`MAX_ARTIFACT_DIR_LEN`] bytes.
pub fn validate_dir_syntax(kind: ArtifactKind, dir: &str) -> Result<(), CommandError> {
    let fail = |reason: &str| {
        Err(
            CommandError::invalid_argument(format!("{} folder {dir:?} {reason}", kind.as_str()))
                .with_details(serde_json::json!({"kind": kind.as_str(), "reason": reason})),
        )
    };
    if dir.is_empty() {
        return fail("is empty");
    }
    if dir.len() > MAX_ARTIFACT_DIR_LEN {
        return fail("is too long");
    }
    if dir.chars().any(char::is_control) {
        return fail("contains control characters");
    }
    if !std::path::Path::new(dir).is_absolute() {
        return fail("must be an absolute path");
    }
    if std::path::Path::new(dir)
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return fail("must not contain `..`");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn query(value: serde_json::Value) -> Result<ArtifactsQuery, CommandError> {
        let query: ArtifactsQuery = serde_json::from_value(value)
            .map_err(|error| CommandError::invalid_argument(error.to_string()))?;
        query.validate()?;
        Ok(query)
    }

    #[test]
    fn s044_brand_actions_take_only_their_fields() {
        for good in [
            json!({"action": "reportBrands"}),
            json!({"action": "reportBrand", "id": "nautaz"}),
            json!({"action": "previewReportBrand", "brand": {}}),
            json!({"action": "previewReportBrand", "id": "acme", "brand": {}, "logoRoot": "uploads"}),
            json!({"action": "setReportBrand", "id": "acme", "brand": {"name": "Acme"}}),
            json!({"action": "deleteReportBrand", "id": "acme"}),
            json!({"action": "setDefaultReportBrand", "id": "acme"}),
            json!({"action": "setDefaultReportBrand"}),
            json!({"action": "resetReportBrand", "id": "acme", "fields": ["footer"]}),
        ] {
            query(good.clone()).unwrap_or_else(|e| panic!("{good}: {e:?}"));
        }
        for bad in [
            json!({"action": "reportBrands", "id": "acme"}),
            json!({"action": "reportBrand"}),
            json!({"action": "setReportBrand", "id": "acme"}),
            json!({"action": "setReportBrand", "brand": {}}),
            json!({"action": "setReportBrand", "id": "Acme!", "brand": {}}),
            json!({"action": "deleteReportBrand", "id": "acme", "brand": {}}),
            json!({"action": "resetReportBrand", "id": "acme", "fields": []}),
            json!({"action": "setReportBrand", "id": "a", "brand": {}, "logoRoot": "/tmp"}),
            json!({"action": "dirs", "fields": ["x"]}),
        ] {
            assert_eq!(
                query(bad.clone()).unwrap_err().code,
                "INVALID_ARGUMENT",
                "{bad}"
            );
        }
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s019_artifacts_actions_take_only_their_fields() {
        assert!(query(json!({"action":"dirs"})).is_ok());
        assert!(query(json!({"action":"setDirs","recordings":"/home/u/Videos/nautaz"})).is_ok());
        let both = query(json!({"action":"setDirs","recordings":"/r","screenshots":"/s"})).unwrap();
        assert_eq!(
            both.dirs(),
            vec![
                (ArtifactKind::Screenshots, "/s"),
                (ArtifactKind::Recordings, "/r")
            ]
        );
        assert!(query(json!({"action":"setDirs"})).is_err());
        assert!(query(json!({"action":"dirs","recordings":"/r"})).is_err());
        assert!(
            query(json!({"action":"reset"}))
                .unwrap()
                .reset_kinds()
                .len()
                == ArtifactKind::ALL.len()
        );
        let some = query(json!({"action":"reset","kinds":["recordings","recordings"]})).unwrap();
        assert_eq!(some.reset_kinds(), vec![ArtifactKind::Recordings]);
        assert!(query(json!({"action":"reset","kinds":[]})).is_err());
        assert!(query(json!({"action":"reset","kinds":["downloads"]})).is_err());
        assert!(query(json!({"action":"dirs","kinds":["pdf"]})).is_err());
        // Host-level: never a space, a lease or an arbitrary output path field.
        assert!(query(json!({"action":"dirs","space":"s"})).is_err());
        assert!(query(json!({"action":"dirs","lease":"t"})).is_err());
        assert!(query(json!({"action":"setDirs","downloads":"/d"})).is_err());
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s019_set_dirs_requires_clean_absolute_paths() {
        for bad in [
            "",
            "videos",
            "./videos",
            "/home/u/../../etc",
            "/home/u/a\nb",
        ] {
            let error = query(json!({"action":"setDirs","recordings":bad})).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{bad:?}");
        }
        let long = format!("/{}", "a".repeat(MAX_ARTIFACT_DIR_LEN));
        assert!(query(json!({"action":"setDirs","screenshots":long})).is_err());
        assert!(query(json!({"action":"setDirs","screenshots":"/home/u/Imágenes/nautaz"})).is_ok());
    }

    #[test]
    fn s019_set_defaults_validates_the_pair() {
        let mp4 = query(json!({"action":"setDefaults","format":"mp4"})).unwrap();
        assert_eq!(
            mp4.defaults().unwrap(),
            Some(RecordDefaults {
                format: RecordFormat::Mp4,
                codec: RecordCodec::Vp9
            })
        );
        let reset = query(json!({"action":"setDefaults","reset":true})).unwrap();
        assert_eq!(reset.defaults().unwrap(), None);
        assert!(query(json!({"action":"setDefaults"})).is_err());
        assert!(query(json!({"action":"setDefaults","format":"mp4","codec":"vp8"})).is_err());
        assert!(query(json!({"action":"setDefaults","reset":true,"codec":"vp9"})).is_err());
        assert!(query(json!({"action":"setDefaults","reset":false})).is_err());
        assert!(query(json!({"action":"dirs","codec":"vp9"})).is_err());
        assert!(query(json!({"action":"reset","reset":true})).is_err());
    }

    #[test]
    fn upload_limit_actions_take_only_their_fields() {
        const MIB: u64 = 1024 * 1024;
        assert!(query(json!({"action":"uploadLimits"})).is_ok());
        let set = query(json!({"action":"setUploadLimits","maxFileBytes":500 * MIB})).unwrap();
        assert_eq!(set.upload_limits_change(), Some((Some(500 * MIB), None)));
        let both =
            query(json!({"action":"setUploadLimits","maxFileBytes":MIB,"maxTotalBytes":2 * MIB}))
                .unwrap();
        assert_eq!(
            both.upload_limits_change(),
            Some((Some(MIB), Some(2 * MIB)))
        );
        let reset = query(json!({"action":"setUploadLimits","reset":true})).unwrap();
        assert_eq!(reset.upload_limits_change(), None);
        // Needs a limit or reset, never both; each value in range; pair checked when both.
        assert!(query(json!({"action":"setUploadLimits"})).is_err());
        assert!(
            query(json!({"action":"setUploadLimits","reset":true,"maxFileBytes":MIB})).is_err()
        );
        assert!(query(json!({"action":"setUploadLimits","reset":false})).is_err());
        assert!(query(json!({"action":"setUploadLimits","maxFileBytes":10})).is_err());
        assert!(
            query(json!({"action":"setUploadLimits","maxTotalBytes":65u64 * 1024 * MIB})).is_err()
        );
        assert!(
            query(
                json!({"action":"setUploadLimits","maxFileBytes":4 * MIB,"maxTotalBytes":2 * MIB})
            )
            .is_err()
        );
        assert!(query(json!({"action":"setUploadLimits","maxFileBytes":-1})).is_err());
        // The limits belong to setUploadLimits only.
        assert!(query(json!({"action":"dirs","maxFileBytes":MIB})).is_err());
        assert!(query(json!({"action":"uploadLimits","maxTotalBytes":MIB})).is_err());
        assert!(query(json!({"action":"setDefaults","maxFileBytes":MIB})).is_err());
        assert!(query(json!({"action":"uploadLimits","reset":true})).is_err());
        assert!(query(json!({"action":"uploadLimits","space":"s"})).is_err());
        assert_eq!(
            serde_json::to_value(ArtifactsQuery::new(ArtifactsAction::SetUploadLimits)).unwrap(),
            json!({"action":"setUploadLimits"})
        );
    }

    #[test]
    fn s019_kinds_have_flags_envs_and_default_layout() {
        assert_eq!(ArtifactKind::Recordings.flag(), "--recordings-dir");
        assert_eq!(ArtifactKind::Screenshots.env(), "NAUTAZ_SCREENSHOTS_DIR");
        assert_eq!(ArtifactKind::Screenshots.default_subdir(), "");
        assert_eq!(ArtifactKind::Recordings.default_subdir(), "recordings");
        for kind in ArtifactKind::ALL {
            assert_eq!(ArtifactKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(
            serde_json::to_value(DirVia::Artifacts).unwrap(),
            "artifacts"
        );
    }

    // Unix paths; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s033_r3_state_is_a_configurable_kind() {
        let kind = ArtifactKind::State;
        assert_eq!(kind.as_str(), "state");
        assert_eq!(ArtifactKind::parse("state"), Some(kind));
        assert_eq!(kind.flag(), "--state-dir");
        assert_eq!(kind.env(), "NAUTAZ_STATE_DIR");
        assert_eq!(kind.default_subdir(), "state");
        assert_eq!(kind.default_parent(), None);
        assert!(ArtifactKind::ALL.contains(&kind));
        let set = query(json!({"action":"setDirs","state":"/home/me/project/.auth"})).unwrap();
        assert_eq!(
            set.dirs(),
            vec![(ArtifactKind::State, "/home/me/project/.auth")]
        );
        assert!(query(json!({"action":"setDirs","state":"relative/dir"})).is_err());
        assert!(query(json!({"action":"dirs","state":"/x"})).is_err());
        let reset = query(json!({"action":"reset","kinds":["state"]})).unwrap();
        assert_eq!(reset.reset_kinds(), vec![ArtifactKind::State]);
    }

    // Unix paths; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s029_r5_baselines_is_a_configurable_kind() {
        let kind = ArtifactKind::Baselines;
        assert!(ArtifactKind::ALL.contains(&kind));
        assert_eq!(kind.as_str(), "baselines");
        assert_eq!(ArtifactKind::parse("baselines"), Some(kind));
        assert_eq!(kind.flag(), "--baselines-dir");
        assert_eq!(kind.env(), "NAUTAZ_BASELINES_DIR");
        // Its default lives under the screenshots folder, not the artifacts base.
        assert_eq!(kind.default_subdir(), "baselines");
        assert_eq!(kind.default_parent(), Some(ArtifactKind::Screenshots));
        assert_eq!(ArtifactKind::Screenshots.default_parent(), None);
        // `setDirs` and `reset` accept it like the other kinds.
        let set =
            query(json!({"action":"setDirs","baselines":"/home/me/project/baselines"})).unwrap();
        assert_eq!(
            set.dirs(),
            vec![(ArtifactKind::Baselines, "/home/me/project/baselines")]
        );
        assert!(query(json!({"action":"setDirs","baselines":"relative/dir"})).is_err());
        assert!(query(json!({"action":"dirs","baselines":"/x"})).is_err());
        let reset = query(json!({"action":"reset","kinds":["baselines"]})).unwrap();
        assert_eq!(reset.reset_kinds(), vec![ArtifactKind::Baselines]);
    }
}
