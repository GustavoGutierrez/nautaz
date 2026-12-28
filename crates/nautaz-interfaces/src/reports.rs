//! Spec 057 (N09–N12): `nautaz reports list|show|open`, the history of project runs and
//! exported evidence. Files only: no daemon, no engine and, except `open`, no desktop.
//!
//! There is no index: the folders are the truth, read again every time. An entry that was
//! moved, cut, half written or made by another version is listed as what it is. Only two
//! places are read, the output folder of each registered project and the evidence folder,
//! and a link that leaves them is refused. Everything a report says is untrusted text:
//! it is bounded and loses its control and bidirectional characters before it leaves here.

use crate::gherkin_ci::EXIT_CANCELLED;
use crate::gherkin_project::{self, PROJECT_RUN_SCHEMA};
use crate::projects;
use nautaz_protocol::{ArtifactKind, CommandError, EVIDENCE_SCHEMA, rfc3339_utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const DEFAULT_LIMIT: usize = 200;
pub const MAX_LIMIT: usize = 1000;
/// Folders looked at in one place.
const MAX_FOLDERS: usize = 10_000;
/// JSON read by one `list`, over all its entries.
const LIST_BUDGET: u64 = 256 * MIB;
const MAX_SUMMARY: u64 = 4 * MIB;
const MAX_CTRF: u64 = 16 * MIB;
const MAX_TIMELINE: u64 = 96 * MIB;
/// Files counted to say how big an entry is; the whole list stops at ten times this.
const MAX_SIZED_FILES: usize = 5_000;
const MAX_CELLS: usize = 96;
const MAX_FEATURES: usize = 200;
const MAX_FAILURES: usize = 50;
const MAX_STEPS: usize = 500;
const MAX_TEXT: usize = 300;
const MIB: u64 = 1024 * 1024;

fn error(code: &str, message: impl Into<String>) -> CommandError {
    CommandError::new(code, message.into())
}

/// `text` as one bounded line that cannot change how what is around it reads.
pub fn inert(text: &str) -> String {
    let mut out = String::new();
    let mut count = 0;
    for c in text.chars() {
        let bidi = matches!(c, '\u{200E}' | '\u{200F}' | '\u{061C}'
            | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
        if bidi {
            continue;
        }
        let space = c.is_control() || c.is_whitespace();
        if space && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        if count == MAX_TEXT {
            out.push('…');
            break;
        }
        out.push(if space { ' ' } else { c });
        count += 1;
    }
    out.trim_end().to_string()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(inert).filter(|text| !text.is_empty())
}

// ---------------------------------------------------------------------------------------
// Reading inside a folder.

/// Why a file inside a report folder was not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    Missing,
    /// The path, or a link in it, ends outside the folder it belongs to.
    Outside,
    TooLarge,
    Unreadable,
}

/// The real path of `relative` when it is still inside `root` (already canonical).
fn inside(root: &Path, relative: &Path) -> Result<PathBuf, Refusal> {
    let path = std::fs::canonicalize(root.join(relative)).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Refusal::Missing,
        _ => Refusal::Unreadable,
    })?;
    if path.starts_with(root) {
        Ok(path)
    } else {
        Err(Refusal::Outside)
    }
}

/// A regular file of at most `max` bytes, read whole. Never waits on a pipe or a device.
pub(crate) fn read_bounded(path: &Path, max: u64) -> Result<Vec<u8>, Refusal> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let file = options.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Refusal::Missing,
        _ => Refusal::Unreadable,
    })?;
    let metadata = file.metadata().map_err(|_| Refusal::Unreadable)?;
    if !metadata.is_file() {
        return Err(Refusal::Unreadable);
    }
    if metadata.len() > max {
        return Err(Refusal::TooLarge);
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Refusal::Unreadable)?;
    // It grew while it was read.
    if bytes.len() as u64 > max {
        return Err(Refusal::TooLarge);
    }
    Ok(bytes)
}

fn read_inside(root: &Path, relative: &Path, max: u64) -> Result<Vec<u8>, Refusal> {
    read_bounded(&inside(root, relative)?, max)
}

// ---------------------------------------------------------------------------------------
// Where reports are.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Run,
    Evidence,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Evidence => "evidence",
        }
    }

    /// The file that makes a folder a report.
    fn document(self) -> &'static str {
        match self {
            Self::Run => "summary.json",
            Self::Evidence => "timeline.json",
        }
    }
}

/// A folder whose subfolders are reports.
#[derive(Debug, Clone)]
pub struct Source {
    pub kind: Kind,
    /// Registered project: id and visible name.
    pub project: Option<(String, String)>,
    pub dir: PathBuf,
    /// Canonical `dir`; the reason it cannot be read otherwise.
    root: Result<PathBuf, &'static str>,
}

impl Source {
    pub fn evidence(dir: &Path) -> Self {
        Self {
            kind: Kind::Evidence,
            project: None,
            dir: dir.to_path_buf(),
            root: canonical_dir(dir),
        }
    }

    /// The run folder of a registered project, which must be inside the project's folder:
    /// a repository cannot point it elsewhere with a link.
    pub fn project(entry: &projects::Entry) -> Self {
        let mut source = Self {
            kind: Kind::Run,
            project: Some((entry.id.clone(), entry.name.clone())),
            dir: entry.folder().to_path_buf(),
            root: Err("projectMissing"),
        };
        let text = match read_bounded(&entry.profile, projects::MAX_PROFILE_BYTES) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(Refusal::Missing) => return source,
            Err(_) => {
                source.root = Err("projectUnreadable");
                return source;
            }
        };
        let Ok((_, dir)) = gherkin_project::output_root(&text, entry.folder()) else {
            source.root = Err("projectInvalid");
            return source;
        };
        source.root =
            canonical_dir(&dir).and_then(|root| match std::fs::canonicalize(entry.folder()) {
                Ok(folder) if root.starts_with(&folder) => Ok(root),
                _ => Err("outside"),
            });
        source.dir = dir;
        source
    }

    fn state(&self) -> &'static str {
        match &self.root {
            Ok(_) => "ok",
            Err(why) => why,
        }
    }
}

fn canonical_dir(dir: &Path) -> Result<PathBuf, &'static str> {
    match std::fs::canonicalize(dir) {
        Ok(root) if root.is_dir() => Ok(root),
        Ok(_) => Err("unreadable"),
        // No report was ever written there.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err("empty"),
        Err(_) => Err("unreadable"),
    }
}

/// Every place of this user: the registered projects and the effective evidence folder.
pub fn sources() -> (Vec<Source>, Option<CommandError>) {
    let (entries, problem) = match projects::load_current() {
        Ok(registry) => (registry.entries(), registry.problem().cloned()),
        Err(error) => (Vec::new(), Some(error)),
    };
    let mut sources: Vec<Source> = entries.iter().map(Source::project).collect();
    sources.push(Source::evidence(&nautaz_runtime::artifact_dirs::dir(
        ArtifactKind::Evidence,
    )));
    (sources, problem)
}

/// A subfolder of a source that is, or should have been, a report.
struct Folder<'a> {
    source: &'a Source,
    root: &'a Path,
    name: String,
    at_ms: u64,
    link: bool,
}

impl Folder<'_> {
    /// Opaque: it says nothing about the path and only means something to a new look at
    /// the same places.
    fn id(&self) -> String {
        let mut hash = Sha256::new();
        for part in [
            self.source.kind.as_str().as_bytes(),
            self.root.as_os_str().as_encoded_bytes(),
            self.name.as_bytes(),
        ] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part);
        }
        hash.finalize()[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

/// `20261208T101500Z-<pid>-<nonce>` → Unix milliseconds.
fn run_date(name: &str) -> Option<u64> {
    let (stamp, rest) = name.split_once("Z-")?;
    let (pid, nonce) = rest.split_once('-')?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if !digits(pid) || nonce.len() < 4 || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let (day, time) = stamp.split_once('T')?;
    if day.len() != 8 || time.len() != 6 || !digits(day) || !digits(time) {
        return None;
    }
    date_ms(
        &format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..]),
        Some(&format!("{}:{}:{}", &time[..2], &time[2..4], &time[4..])),
    )
}

/// `YYYY-MM-DD` and `HH:MM:SS`, UTC.
fn date_ms(day: &str, time: Option<&str>) -> Option<u64> {
    let numbers = |text: &str, separator: char, widths: [usize; 3]| -> Option<[u64; 3]> {
        let parts: Vec<&str> = text.split(separator).collect();
        let [a, b, c] = parts.as_slice() else {
            return None;
        };
        let mut out = [0; 3];
        for (slot, (part, width)) in out.iter_mut().zip([a, b, c].into_iter().zip(widths)) {
            if part.len() != width || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *slot = part.parse().ok()?;
        }
        Some(out)
    };
    let [year, month, day] = numbers(day, '-', [4, 2, 2])?;
    let [hour, minute, second] = numbers(time.unwrap_or("00:00:00"), ':', [2, 2, 2])?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = match month {
        2 => 28 + u64::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if year < 1970 || !(1..=month_days).contains(&day) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Days from civil (Howard Hinnant), with the year starting in March.
    let y = if month <= 2 { year - 1 } else { year };
    let m = (month + 9) % 12;
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719_468;
    Some((((days * 24 + hour) * 60 + minute) * 60 + second) * 1000)
}

/// `--since`/`--until`: a day, or a UTC time. A day used as the end includes that day.
pub fn parse_date(raw: &str, end: bool) -> Result<u64, CommandError> {
    let parsed = match raw.split_once('T') {
        None => date_ms(raw, None).map(|ms| if end { ms + 86_399_999 } else { ms }),
        Some((day, time)) => time
            .strip_suffix('Z')
            .and_then(|time| date_ms(day, Some(time))),
    };
    parsed.ok_or_else(|| {
        error(
            "INVALID_ARGUMENT",
            format!(
                "{:?} is not a date: use 2026-12-31 or 2026-12-31T10:00:00Z",
                inert(raw)
            ),
        )
    })
}

/// The report folders of `source`, and whether there were more than it looks at.
fn folders(source: &Source) -> (Vec<Folder<'_>>, bool) {
    let Ok(root) = &source.root else {
        return (Vec::new(), false);
    };
    let Ok(listing) = std::fs::read_dir(root) else {
        return (Vec::new(), false);
    };
    let mut found = Vec::new();
    for (seen, entry) in listing.enumerate() {
        if seen == MAX_FOLDERS {
            return (found, true);
        }
        let Ok(entry) = entry else { continue };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        // A name that is not text was not written by Nautaz.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let named = match source.kind {
            Kind::Run => run_date(&name).is_some(),
            Kind::Evidence => nautaz_runtime::retention::is_nautaz_name(&name),
        };
        let has_document = || {
            entry
                .path()
                .join(source.kind.document())
                .symlink_metadata()
                .is_ok()
        };
        if !(kind.is_dir() || kind.is_symlink()) || !(named || has_document()) {
            continue;
        }
        let changed = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |at| at.as_millis() as u64);
        found.push(Folder {
            source,
            root,
            at_ms: run_date(&name).unwrap_or(changed),
            name,
            link: kind.is_symlink(),
        });
    }
    (found, false)
}

// ---------------------------------------------------------------------------------------
// One report.

#[derive(Debug, Deserialize)]
struct SchemaOnly {
    #[serde(default)]
    schema: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    project: String,
    started_at: u64,
    duration_ms: u64,
    exit: i32,
    status: String,
    cells: Vec<Value>,
    #[serde(default)]
    tests: Value,
    #[serde(default)]
    engine: Value,
    /// Spec 056 (M07): all of them, when the run used several.
    #[serde(default)]
    engines: Vec<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Timeline {
    started_at: u64,
    #[serde(default)]
    stopped_at: Option<u64>,
    #[serde(default)]
    counts: Value,
}

#[derive(Debug, Deserialize)]
struct TimelineSteps {
    #[serde(default)]
    entries: Vec<Step>,
}

/// A recorded command; its arguments and page content are skipped while parsing.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    #[serde(default)]
    t_ms: u64,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    op: Option<String>,
    #[serde(default)]
    ok: Option<bool>,
    #[serde(default)]
    code: Option<String>,
}

fn state_of(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Missing => "incomplete",
        Refusal::Outside => "refused",
        Refusal::TooLarge => "tooLarge",
        Refusal::Unreadable => "unreadable",
    }
}

/// The document of a report, or the state that says why there is none.
fn document<T: serde::de::DeserializeOwned>(
    bytes: Result<Vec<u8>, Refusal>,
    schema: &str,
) -> Result<T, &'static str> {
    let bytes = bytes.map_err(state_of)?;
    let found: SchemaOnly = serde_json::from_slice(&bytes).map_err(|_| "unreadable")?;
    if found.schema != schema {
        return Err("unknownSchema");
    }
    serde_json::from_slice(&bytes).map_err(|_| "unreadable")
}

struct Reader {
    /// JSON bytes and files still allowed.
    bytes: u64,
    files: usize,
}

impl Reader {
    fn new(bytes: u64) -> Self {
        Self {
            bytes,
            files: MAX_SIZED_FILES * 10,
        }
    }

    fn read(&mut self, folder: &Folder<'_>, name: &str, max: u64) -> Result<Vec<u8>, Refusal> {
        if folder.link && inside(folder.root, Path::new(&folder.name)).is_err() {
            return Err(Refusal::Outside);
        }
        let bytes = read_inside(folder.root, &Path::new(&folder.name).join(name), max)?;
        self.bytes = self.bytes.saturating_sub(bytes.len() as u64);
        Ok(bytes)
    }

    /// Bytes of the folder's own files (links are not followed), and whether it stopped
    /// before the end.
    fn size(&mut self, folder: &Folder<'_>) -> (u64, bool) {
        let mut pending = vec![folder.root.join(&folder.name)];
        let (mut bytes, mut seen) = (0u64, 0usize);
        while let Some(dir) = pending.pop() {
            let Ok(listing) = std::fs::read_dir(dir) else {
                continue;
            };
            for entry in listing.flatten() {
                if seen == MAX_SIZED_FILES || self.files == 0 {
                    return (bytes, true);
                }
                seen += 1;
                self.files -= 1;
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => pending.push(entry.path()),
                    Ok(kind) if kind.is_file() => {
                        bytes = bytes.saturating_add(entry.metadata().map_or(0, |m| m.len()));
                    }
                    _ => {}
                }
            }
        }
        (bytes, false)
    }
}

/// The page to open in a browser: the full report, or the plain evidence viewer.
fn html(folder: &Folder<'_>) -> Result<PathBuf, Refusal> {
    let names: &[&str] = match folder.source.kind {
        Kind::Run => &["report.html"],
        Kind::Evidence => &["report.html", "index.html"],
    };
    let mut last = Refusal::Missing;
    for name in names {
        match inside(folder.root, &Path::new(&folder.name).join(name)) {
            Ok(path) if path.is_file() => return Ok(path),
            Ok(_) => last = Refusal::Unreadable,
            Err(Refusal::Missing) => {}
            Err(refusal) => return Err(refusal),
        }
    }
    Err(last)
}

fn tests(summary: &Value) -> Value {
    let count = |key: &str| summary[key].as_u64();
    match (count("tests"), count("passed"), count("failed")) {
        (Some(total), Some(passed), Some(failed)) => {
            json!({"total": total, "passed": passed, "failed": failed})
        }
        _ => Value::Null,
    }
}

/// Passed only when everything the run was going to do is there and passed.
fn run_result(summary: &Summary) -> &'static str {
    if summary.exit == EXIT_CANCELLED {
        return "cancelled";
    }
    let all = !summary.cells.is_empty() && summary.cells.iter().all(|c| c["status"] == "passed");
    match summary.status.as_str() {
        "passed" if summary.exit == 0 && all => "passed",
        "failed" if summary.exit != 0 => "failed",
        _ => "unknown",
    }
}

/// One report as `list` shows it.
fn row(folder: &Folder<'_>, reader: &mut Reader) -> Value {
    let kind = folder.source.kind;
    let mut started = None;
    let mut out = json!({
        "id": folder.id(),
        "kind": kind.as_str(),
        "state": "ok",
        "name": inert(&folder.name),
        "project": folder.source.project.as_ref().map(|(_, name)| name),
        "projectId": folder.source.project.as_ref().map(|(id, _)| id),
        "durationMs": null,
        "result": "unknown",
        "tests": null,
        "engine": null,
        "dir": folder.root.join(&folder.name).display().to_string(),
        "html": html(folder).is_ok(),
    });
    let state = match kind {
        Kind::Run => {
            let bytes = reader.read(folder, kind.document(), MAX_SUMMARY);
            document::<Summary>(bytes, PROJECT_RUN_SCHEMA).map(|summary| {
                started = Some(summary.started_at);
                out["durationMs"] = json!(summary.duration_ms);
                out["result"] = json!(run_result(&summary));
                out["tests"] = tests(&summary.tests);
                out["engine"] = engine(&summary.engine);
                if summary.engines.len() > 1 {
                    out["engines"] = summary.engines.iter().take(8).map(engine).collect();
                }
                out["project"] = out["project"]
                    .as_str()
                    .map_or_else(|| json!(inert(&summary.project)), |name| json!(name));
            })
        }
        Kind::Evidence => {
            let bytes = reader.read(folder, kind.document(), MAX_TIMELINE);
            document::<Timeline>(bytes, EVIDENCE_SCHEMA).map(|timeline| {
                started = Some(timeline.started_at);
                out["durationMs"] = json!(
                    timeline
                        .stopped_at
                        .map(|stopped| stopped.saturating_sub(timeline.started_at))
                );
                out["entries"] = json!(timeline.counts["entries"].as_u64());
                // The timeline is a recording; the result and the engine are in the report
                // exported next to it.
                let ctrf: Value = reader
                    .read(folder, nautaz_protocol::CTRF_FILE_NAME, MAX_CTRF)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or_default();
                let counts = tests(&ctrf["results"]["summary"]);
                out["result"] = json!(match (&counts["total"], &counts["failed"]) {
                    (Value::Null, _) => "unknown",
                    (_, failed) if failed != 0 => "failed",
                    (total, _) if total != 0 && counts["passed"] == *total => "passed",
                    _ => "unknown",
                });
                out["tests"] = counts;
                out["engine"] = engine(&ctrf["extra"]["nautaz.engine"]);
            })
        }
    };
    if let Err(state) = state {
        out["state"] = json!(state);
    }
    let at = started.unwrap_or(folder.at_ms);
    out["startedAt"] = json!(at);
    out["date"] = json!(rfc3339_utc(at.min(253_402_300_799_000)));
    out["dateFrom"] = json!(if started.is_some() {
        "report"
    } else {
        "folder"
    });
    let (bytes, cut) = if out["state"] == "refused" {
        (0, false)
    } else {
        reader.size(folder)
    };
    out["bytes"] = json!(bytes);
    out["bytesTruncated"] = json!(cut);
    out
}

/// The engine a report names. Reports of evidence call Chromium by its embedding, `cef`.
fn engine(recorded: &Value) -> Value {
    let version = text(&recorded["chromium"]).or_else(|| text(&recorded["version"]));
    match text(&recorded["name"]) {
        Some(name) if name == "cef" => json!({"name": "chromium", "version": version}),
        Some(name) => json!({"name": name, "version": version}),
        None => Value::Null,
    }
}

// ---------------------------------------------------------------------------------------
// list, show, open.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    /// Id or visible name of a registered project.
    pub project: Option<String>,
    pub result: Option<String>,
    pub since_ms: Option<u64>,
    pub until_ms: Option<u64>,
    pub limit: usize,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            project: None,
            result: None,
            since_ms: None,
            until_ms: None,
            limit: DEFAULT_LIMIT,
        }
    }
}

pub const RESULTS: [&str; 4] = ["passed", "failed", "cancelled", "unknown"];

pub fn list(sources: &[Source], filter: &Filter) -> Value {
    list_within(sources, filter, LIST_BUDGET)
}

fn list_within(sources: &[Source], filter: &Filter, budget: u64) -> Value {
    let wanted = |source: &&Source| match (&filter.project, &source.project) {
        (None, _) => true,
        (Some(wanted), Some((id, name))) => wanted == id || wanted == name,
        (Some(_), None) => false,
    };
    let mut truncated = Vec::new();
    let mut all: Vec<Folder<'_>> = Vec::new();
    let mut roots = std::collections::BTreeSet::new();
    for source in sources.iter().filter(wanted) {
        // Two profiles of one folder can share their output.
        if let Ok(root) = &source.root
            && !roots.insert(root.clone())
        {
            continue;
        }
        let (found, more) = folders(source);
        all.extend(found);
        if more {
            truncated.push("folders");
        }
    }
    // Newest first, so what a limit leaves out is always the oldest.
    all.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then_with(|| b.name.cmp(&a.name)));
    let mut reader = Reader::new(budget);
    let mut reports = Vec::new();
    for folder in &all {
        if reports.len() == filter.limit {
            truncated.push("limit");
            break;
        }
        if reader.bytes == 0 {
            truncated.push("size");
            break;
        }
        let row = row(folder, &mut reader);
        let at = row["startedAt"].as_u64().unwrap_or(0);
        let matches = filter.result.as_ref().is_none_or(|r| row["result"] == **r)
            && filter.since_ms.is_none_or(|since| at >= since)
            && filter.until_ms.is_none_or(|until| at <= until);
        if matches {
            reports.push(row);
        }
    }
    reports.sort_by_key(|row| std::cmp::Reverse(row["startedAt"].as_u64()));
    json!({
        "reports": reports,
        "truncated": !truncated.is_empty(),
        "truncatedBy": truncated,
        "sources": sources
            .iter()
            .map(|source| json!({
                "kind": source.kind.as_str(),
                "project": source.project.as_ref().map(|(_, name)| name),
                "projectId": source.project.as_ref().map(|(id, _)| id),
                "dir": source.dir.display().to_string(),
                "state": source.state(),
            }))
            .collect::<Vec<_>>(),
    })
}

/// Finds `id` by looking at the same places again.
fn locate<'a>(sources: &'a [Source], id: &str) -> Result<Folder<'a>, CommandError> {
    sources
        .iter()
        .flat_map(|source| folders(source).0)
        .find(|folder| folder.id() == id)
        .ok_or_else(|| {
            error(
                "REPORT_NOT_FOUND",
                format!(
                    "no report {:?}: it was moved or deleted, or its project is no longer registered",
                    inert(id)
                ),
            )
        })
}

pub fn show(sources: &[Source], id: &str) -> Result<Value, CommandError> {
    let folder = locate(sources, id)?;
    let mut reader = Reader::new(u64::MAX);
    let mut out = row(&folder, &mut reader);
    if out["state"] != "ok" {
        return Ok(out);
    }
    match folder.source.kind {
        Kind::Run => {
            let bytes = reader.read(&folder, "summary.json", MAX_SUMMARY);
            if let Ok(summary) = document::<Summary>(bytes, PROJECT_RUN_SCHEMA) {
                out["cells"] = summary.cells.iter().take(MAX_CELLS).map(cell).collect();
                out["cellsTruncated"] = json!(summary.cells.len() > MAX_CELLS);
            }
            let ctrf: Value = reader
                .read(&folder, nautaz_protocol::CTRF_FILE_NAME, MAX_CTRF)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            let failed: Vec<&Value> = ctrf["results"]["tests"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|test| test["status"] == "failed")
                .collect();
            out["failures"] = failed
                .iter()
                .take(MAX_FAILURES)
                .map(|test| json!({"name": text(&test["name"]), "message": text(&test["message"])}))
                .collect();
            out["failuresTruncated"] = json!(failed.len() > MAX_FAILURES);
        }
        Kind::Evidence => {
            let bytes = reader.read(&folder, "timeline.json", MAX_TIMELINE);
            if let Ok(TimelineSteps { entries }) = document(bytes, EVIDENCE_SCHEMA) {
                let steps: Vec<&Step> = entries.iter().filter(|e| e.kind == "command").collect();
                out["steps"] = steps
                    .iter()
                    .take(MAX_STEPS)
                    .map(|step| {
                        json!({
                            "atMs": step.t_ms,
                            "op": step.op.as_deref().map(inert),
                            "ok": step.ok,
                            "code": step.code.as_deref().map(inert),
                        })
                    })
                    .collect();
                out["stepsTruncated"] = json!(steps.len() > MAX_STEPS);
            }
        }
    }
    Ok(out)
}

fn cell(cell: &Value) -> Value {
    let features = cell["features"].as_array().map_or(&[][..], Vec::as_slice);
    let viewport = &cell["viewport"];
    json!({
        "id": text(&cell["id"]),
        "suite": text(&cell["suite"]),
        "viewport": viewport["id"].is_string().then(|| json!({
            "id": text(&viewport["id"]),
            "width": viewport["width"].as_u64(),
            "height": viewport["height"].as_u64(),
        })),
        "status": text(&cell["status"]),
        "durationMs": cell["durationMs"].as_u64(),
        "features": features.iter().take(MAX_FEATURES).map(|feature| json!({
            "name": text(&feature["feature"]),
            "status": text(&feature["status"]),
            "error": text(&feature["error"]["message"]),
        })).collect::<Vec<_>>(),
        "featuresTruncated": features.len() > MAX_FEATURES,
    })
}

/// The page of report `id`, checked again now: a real file inside its own source.
pub fn page(sources: &[Source], id: &str) -> Result<PathBuf, CommandError> {
    let folder = locate(sources, id)?;
    html(&folder).map_err(|refusal| match refusal {
        Refusal::Outside => error(
            "REPORT_REFUSED",
            "the report is a link to a place outside its folder",
        ),
        _ => error(
            "REPORT_HTML_MISSING",
            format!(
                "this report has no page to open; its files are in {}",
                folder.root.join(&folder.name).display()
            ),
        ),
    })
}

/// Hands a file or folder to the desktop's own opener, without a shell.
pub fn open_with_system(path: &Path) -> Result<(), CommandError> {
    use std::process::{Command, Stdio};
    let failed = |why: String| error("OPEN_FAILED", why);
    #[cfg(all(unix, not(target_os = "macos")))]
    if ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .all(|name| std::env::var_os(name).is_none_or(|value| value.is_empty()))
    {
        return Err(error(
            "NO_DESKTOP_SESSION",
            format!(
                "opening needs a desktop session; the file is {}",
                path.display()
            ),
        ));
    }
    let openers: &[(&str, &[&str])] = if cfg!(windows) {
        &[("explorer.exe", &[])]
    } else if cfg!(target_os = "macos") {
        &[("open", &[])]
    } else {
        &[("xdg-open", &[]), ("gio", &["open"])]
    };
    let mut last = String::new();
    for (program, args) in openers {
        let mut command = Command::new(program);
        command
            .args(*args)
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // The user's browser must not load Chromium libraries of ours.
        #[cfg(target_os = "linux")]
        if let Some(current) = std::env::var_os("LD_LIBRARY_PATH") {
            let theirs =
                std::env::split_paths(&current).filter(|dir| !dir.join("libcef.so").exists());
            match std::env::join_paths(theirs) {
                Ok(paths) if !paths.is_empty() => command.env("LD_LIBRARY_PATH", paths),
                _ => command.env_remove("LD_LIBRARY_PATH"),
            };
        }
        // It outlives a terminal that started it.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                last = format!("{program}: {e}");
                continue;
            }
        };
        // An opener that has nothing to open with ends at once; one that is still running
        // became the application.
        for _ in 0..40 {
            match child.try_wait() {
                Ok(Some(status)) if status.success() || cfg!(windows) => return Ok(()),
                Ok(Some(status)) => {
                    last = format!("{program} ended with {status}");
                    break;
                }
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
                Err(e) => return Err(failed(format!("{program}: {e}"))),
            }
        }
        if matches!(child.try_wait(), Ok(None)) {
            std::thread::spawn(move || child.wait());
            return Ok(());
        }
    }
    Err(failed(last))
}

// ---------------------------------------------------------------------------------------
// CLI.

const USAGE: &str = "nautaz reports list [--project NAME] [--result passed|failed|cancelled|unknown] \
[--since DATE] [--until DATE] [--limit N] | show <id> | open <id>";

fn parse_list(args: &[String]) -> Result<Filter, CommandError> {
    let mut filter = Filter::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let (name, value) = match arg.split_once('=') {
            Some((name, value)) => (name, value.to_string()),
            None => (
                arg.as_str(),
                args.next()
                    .cloned()
                    .ok_or_else(|| error("INVALID_ARGUMENT", USAGE))?,
            ),
        };
        match name {
            "--project" => filter.project = Some(value),
            "--result" if RESULTS.contains(&value.as_str()) => filter.result = Some(value),
            "--since" => filter.since_ms = Some(parse_date(&value, false)?),
            "--until" => filter.until_ms = Some(parse_date(&value, true)?),
            "--limit" => {
                filter.limit = value
                    .parse()
                    .ok()
                    .filter(|limit| (1..=MAX_LIMIT).contains(limit))
                    .ok_or_else(|| {
                        error(
                            "INVALID_ARGUMENT",
                            format!("--limit must be 1..={MAX_LIMIT}"),
                        )
                    })?;
            }
            _ => return Err(error("INVALID_ARGUMENT", USAGE)),
        }
    }
    Ok(filter)
}

/// The reports of this user's projects and evidence folder.
pub fn list_current(filter: &Filter) -> Value {
    let (sources, problem) = sources();
    let mut out = list(&sources, filter);
    out["projectsProblem"] = json!(problem.map(|p| projects::error_json(&p)));
    out
}

fn execute(args: &[String]) -> Result<Value, CommandError> {
    let id = || match &args[1..] {
        [id] => Ok(id.as_str()),
        _ => Err(error("INVALID_ARGUMENT", USAGE)),
    };
    match args.first().map(String::as_str) {
        Some("list") => Ok(list_current(&parse_list(&args[1..])?)),
        Some("show") => show(&sources().0, id()?),
        Some("open") => {
            let page = page(&sources().0, id()?)?;
            open_with_system(&page)?;
            Ok(json!({"opened": page.display().to_string()}))
        }
        _ => Err(error("INVALID_ARGUMENT", USAGE)),
    }
}

/// `nautaz reports …`: one JSON line; exit 0, 1 (it could not be done) or 2 (usage).
pub fn run(args: &[String]) -> i32 {
    projects::answer(execute(args))
}

/// The window's calls: the same answers as the CLI.
pub fn call(args: &[String]) -> Value {
    projects::body(execute(args))
}

#[cfg(test)]
#[path = "reports_tests.rs"]
pub(crate) mod tests;
