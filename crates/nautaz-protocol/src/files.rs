//! F35: controlled downloads and uploads.
//!
//! Pure model only: per-space download policy and quotas, filename sanitization, upload
//! path containment, file chooser decisions and bounded records. The CEF engine owns the
//! `DownloadHandler`/`DialogHandler` callbacks and never shows a native dialog.

use super::*;

use serde::Serialize;
use std::path::{Component, Path, PathBuf};

/// What to do with a page-initiated download. `deny` is the safe default.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum DownloadPolicy {
    #[default]
    Deny,
    Allow,
}
impl DownloadPolicy {
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value {
            "deny" => Ok(Self::Deny),
            "allow" => Ok(Self::Allow),
            other => Err(CommandError::invalid_argument(format!(
                "downloads must be deny or allow, got {other:?}"
            ))),
        }
    }
}

/// Validate the F35 part of a `policy` patch (byte limits).
pub fn validate_download_limits(
    downloads: Option<&str>,
    max_bytes: Option<u64>,
    quota_bytes: Option<u64>,
) -> Result<(), CommandError> {
    if let Some(downloads) = downloads {
        DownloadPolicy::parse(downloads)?;
    }
    for (name, value) in [
        ("downloadMaxBytes", max_bytes),
        ("downloadQuotaBytes", quota_bytes),
    ] {
        if let Some(value) = value
            && !(1..=MAX_DOWNLOAD_BYTES_LIMIT).contains(&value)
        {
            return Err(CommandError::invalid_argument(format!(
                "{name} must be 1..={MAX_DOWNLOAD_BYTES_LIMIT}"
            )));
        }
    }
    Ok(())
}

/// Why a download was refused or stopped (`reason` in the record).
pub const REASON_POLICY_DENY: &str = "POLICY_DENY";
pub const REASON_FILE_TOO_LARGE: &str = "FILE_TOO_LARGE";
pub const REASON_QUOTA_EXCEEDED: &str = "QUOTA_EXCEEDED";

/// Decide whether a download may run (or keep running).
///
/// `bytes` is the known total at start or the received count during progress;
/// `used_by_others` is what the space already holds on disk plus other in-progress
/// downloads. Unknown sizes (`None`) are only checked as bytes arrive.
pub fn check_download(
    policies: &PagePolicies,
    bytes: Option<u64>,
    used_by_others: u64,
) -> Result<(), &'static str> {
    if policies.downloads == DownloadPolicy::Deny {
        return Err(REASON_POLICY_DENY);
    }
    let Some(bytes) = bytes else { return Ok(()) };
    if bytes > policies.download_max_bytes {
        return Err(REASON_FILE_TOO_LARGE);
    }
    if used_by_others.saturating_add(bytes) > policies.download_quota_bytes {
        return Err(REASON_QUOTA_EXCEEDED);
    }
    Ok(())
}

const WINDOWS_RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Reduce an untrusted suggested filename to one safe path component.
///
/// Keeps only the last `/` or `\` segment, drops control characters, replaces
/// characters reserved on Windows, strips leading dots (no hidden files, no `..`) and
/// trailing dots/spaces, avoids Windows device names and bounds the length while
/// keeping a short extension. Never returns an empty name.
pub fn sanitize_download_name(suggested: &str) -> String {
    let last = suggested.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = last
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            other => other,
        })
        .collect();
    let trimmed = cleaned
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .trim();
    let mut name = if trimmed.is_empty() {
        "download".to_string()
    } else {
        trimmed.to_string()
    };
    let stem_upper = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if WINDOWS_RESERVED.contains(&stem_upper.as_str()) {
        name.insert(0, '_');
    }
    bound_name(&name, MAX_DOWNLOAD_NAME_BYTES)
}

fn truncate_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn bound_name(name: &str, max: usize) -> String {
    if name.len() <= max {
        return name.to_string();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 16 => {
            format!("{}.{ext}", truncate_bytes(stem, max - ext.len() - 1))
        }
        _ => truncate_bytes(name, max).to_string(),
    }
}

/// Pick a free path for `name` inside `dir`: `name`, then `stem (1).ext` … `(999)`.
/// `taken` reports paths that exist on disk or are reserved by in-progress downloads.
pub fn unique_download_path(
    dir: &Path,
    name: &str,
    taken: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let first = dir.join(name);
    if !taken(&first) {
        return Some(first);
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, Some(ext)),
        _ => (name, None),
    };
    (1..=999)
        .map(|n| {
            let candidate = match ext {
                Some(ext) => format!("{stem} ({n}).{ext}"),
                None => format!("{stem} ({n})"),
            };
            dir.join(candidate)
        })
        .find(|path| !taken(path))
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DownloadState {
    InProgress,
    Complete,
    Cancelled,
    Failed,
}

/// One download, visible in `status.downloads`. `id` is CEF's download id; downloads
/// refused before CEF assigned one (`POLICY_DENY`) have `id: null`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRecord {
    pub id: Option<u32>,
    pub url: String,
    pub filename: Option<String>,
    pub path: Option<String>,
    pub mime: Option<String>,
    pub state: DownloadState,
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
    pub sha256: Option<String>,
    pub reason: Option<String>,
    pub started_at: u64,
    pub finished_at: Option<u64>,
}
impl DownloadRecord {
    pub fn new(url: &str) -> Self {
        Self {
            id: None,
            url: truncate_bytes(&redact_url(url), MAX_RESOURCE_URL_BYTES).to_string(),
            filename: None,
            path: None,
            mime: None,
            state: DownloadState::InProgress,
            received_bytes: 0,
            total_bytes: None,
            sha256: None,
            reason: None,
            started_at: unix_time_ms(),
            finished_at: None,
        }
    }
    pub fn finish(&mut self, state: DownloadState, reason: Option<&str>) {
        self.state = state;
        self.reason = reason.map(str::to_string);
        self.finished_at = Some(unix_time_ms());
    }
}

/// Bounded download records plus quota accounting that survives record eviction.
#[derive(Debug, Clone, Default)]
pub struct DownloadLedger {
    records: Vec<DownloadRecord>,
    dropped: u64,
    completed_bytes: u64,
}
impl DownloadLedger {
    pub fn records(&self) -> &[DownloadRecord] {
        &self.records
    }
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
    /// Bytes kept on disk by completed downloads plus bytes of in-progress ones.
    pub fn used_bytes(&self) -> u64 {
        self.completed_bytes + self.in_progress_bytes(None)
    }
    /// `used_bytes` without download `id` (the one being checked).
    pub fn used_by_others(&self, id: u32) -> u64 {
        self.completed_bytes + self.in_progress_bytes(Some(id))
    }
    fn in_progress_bytes(&self, except: Option<u32>) -> u64 {
        self.records
            .iter()
            .filter(|r| r.state == DownloadState::InProgress && r.id != except)
            .map(|r| r.received_bytes)
            .sum()
    }
    pub fn push(&mut self, record: DownloadRecord) {
        if self.records.len() >= MAX_DOWNLOAD_RECORDS {
            // Evict the oldest finished record; in-progress ones keep quota accounting.
            let index = self
                .records
                .iter()
                .position(|r| r.state != DownloadState::InProgress)
                .unwrap_or(0);
            self.records.remove(index);
            self.dropped += 1;
        }
        self.records.push(record);
    }
    pub fn get_mut(&mut self, id: u32) -> Option<&mut DownloadRecord> {
        self.records.iter_mut().rev().find(|r| r.id == Some(id))
    }
    /// Mark `id` complete with its final size and hash; counts towards the quota.
    pub fn complete(&mut self, id: u32, bytes: u64, sha256: String) {
        if let Some(record) = self.get_mut(id) {
            record.received_bytes = bytes;
            record.sha256 = Some(sha256);
            record.finish(DownloadState::Complete, None);
            self.completed_bytes += bytes;
        }
    }
    /// Paths reserved by in-progress downloads (collision avoidance).
    pub fn reserved(&self, path: &Path) -> bool {
        self.records
            .iter()
            .any(|r| r.state == DownloadState::InProgress && r.path.as_deref() == path.to_str())
    }
}

fn path_not_allowed(path: &str, why: &str) -> CommandError {
    CommandError::new(
        "PATH_NOT_ALLOWED",
        format!("{path:?} is not allowed: {why}; files must live under the uploads directory"),
    )
}

/// Validate the shape of an `upload` request (no filesystem access).
/// An empty list disarms the pending file chooser.
pub fn validate_upload_request(files: &[String]) -> Result<(), CommandError> {
    if files.len() > MAX_UPLOAD_FILES {
        return Err(CommandError::invalid_argument(format!(
            "upload accepts at most {MAX_UPLOAD_FILES} files"
        )));
    }
    for file in files {
        if file.is_empty() || file.len() > MAX_UPLOAD_PATH_BYTES || file.contains('\0') {
            return Err(CommandError::invalid_argument(format!(
                "upload paths must be 1..={MAX_UPLOAD_PATH_BYTES} bytes without NUL"
            )));
        }
    }
    Ok(())
}

/// Resolve upload paths strictly under `root`.
///
/// Relative paths are joined to `root`; absolute paths must already point inside it.
/// `..` components and `\` separators are rejected lexically, then every path is
/// canonicalized (resolving symlinks) and must stay under the canonical root. Each
/// entry must be a regular file within the size limits.
pub fn resolve_upload_files(root: &Path, files: &[String]) -> Result<Vec<PathBuf>, CommandError> {
    validate_upload_request(files)?;
    let root = root.canonicalize().map_err(|error| {
        CommandError::new(
            "UPLOADS_UNAVAILABLE",
            format!(
                "uploads directory {} is not usable: {error}",
                root.display()
            ),
        )
    })?;
    let mut total: u64 = 0;
    let mut resolved = Vec::with_capacity(files.len());
    for file in files {
        if file.contains('\\') {
            return Err(path_not_allowed(
                file,
                "backslash separators are not accepted",
            ));
        }
        let path = Path::new(file);
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(path_not_allowed(file, "parent traversal (..)"));
        }
        let candidate = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        };
        let canonical = match candidate.canonicalize() {
            Ok(canonical) => canonical,
            Err(_) if !candidate.starts_with(&root) => {
                return Err(path_not_allowed(file, "outside the uploads directory"));
            }
            Err(error) => {
                return Err(CommandError::new(
                    "UPLOAD_NOT_FOUND",
                    format!("{file:?} cannot be read: {error}"),
                ));
            }
        };
        if !canonical.starts_with(&root) {
            return Err(path_not_allowed(
                file,
                "resolves outside the uploads directory",
            ));
        }
        let metadata = std::fs::metadata(&canonical)
            .map_err(|error| CommandError::new("UPLOAD_NOT_FOUND", format!("{file:?}: {error}")))?;
        if !metadata.is_file() {
            return Err(CommandError::new(
                "UPLOAD_NOT_FOUND",
                format!("{file:?} is not a regular file"),
            ));
        }
        if metadata.len() > MAX_UPLOAD_FILE_BYTES {
            return Err(CommandError::new(
                "UPLOAD_TOO_LARGE",
                format!("{file:?} exceeds {MAX_UPLOAD_FILE_BYTES} bytes"),
            ));
        }
        total += metadata.len();
        if total > MAX_UPLOAD_TOTAL_BYTES {
            return Err(CommandError::new(
                "UPLOAD_TOO_LARGE",
                format!("upload set exceeds {MAX_UPLOAD_TOTAL_BYTES} bytes"),
            ));
        }
        resolved.push(canonical);
    }
    Ok(resolved)
}

/// Native file chooser kinds, mapped from CEF `FileDialogMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooserMode {
    Open,
    OpenMultiple,
    OpenFolder,
    Save,
}
impl ChooserMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::OpenMultiple => "openMultiple",
            Self::OpenFolder => "openFolder",
            Self::Save => "save",
        }
    }
}

/// Decide a file chooser: provide the armed files or cancel with a reason.
/// The OS picker is never shown.
pub fn decide_file_chooser(mode: ChooserMode, armed: Option<usize>) -> Result<(), &'static str> {
    let Some(count) = armed else {
        return Err("NOT_ARMED");
    };
    match mode {
        ChooserMode::OpenFolder | ChooserMode::Save => Err("UNSUPPORTED_MODE"),
        ChooserMode::Open if count > 1 => Err("MULTIPLE_NOT_ALLOWED"),
        _ => Ok(()),
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FileChooserEvent {
    pub timestamp_ms: u64,
    pub mode: String,
    /// `provided` or `cancelled`.
    pub result: String,
    pub files: Vec<String>,
    pub reason: Option<String>,
}
