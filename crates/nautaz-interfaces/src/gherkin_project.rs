//! Spec 044-C (E04): a versionable QA project profile (`nautaz.project/v1`) and its run.
//!
//! The profile lives in the repository next to the features: base URL, suites (feature
//! files and tags), viewports, engines, artifact folder, step timeout, concurrency, bounded retries
//! and evidence policy. `nautaz gherkin --project FILE` validates it before talking to the
//! daemon, expands suites × viewports (× engines) into cells and runs up to `concurrency`
//! cells at once, each feature in its own clean spaces. Every run gets a unique folder
//! `<artifactsDir>/<project>/<runId>/` (exclusive create), every cell its own subfolder, and
//! a signal stops the cells not yet started. The run writes `summary.json`, one CTRF file for
//! the whole run and a portable suite report (`report.html`) whose scenarios link to their
//! evidence reports, failed attempts of retried scenarios included.
//!
//! Parsing, the matrix, naming and the cell queue are pure (TDD); [`run`] does the I/O.

use crate::cli::{GherkinMode, GherkinOptions};
use crate::gherkin_ci::{self, EXIT_PASSED, EXIT_USAGE};
use crate::gherkin_runner::{self, RunReport};
use nautaz_protocol::{
    CommandError, ENGINE_NOT_INSTALLED, EngineName, Viewport, default_preset, rfc3339_utc,
};
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const PROJECT_SCHEMA: &str = "nautaz.project/v1";
pub const PROJECT_RUN_SCHEMA: &str = "nautaz.project-run/v1";
pub const MAX_PROJECT_SUITES: usize = 16;
pub const MAX_PROJECT_VIEWPORTS: usize = 6;
/// Two spaces per cell at most at a time (a popup) keep 4 cells under the 8-space limit.
pub const MAX_PROJECT_CONCURRENCY: u32 = 4;
pub const DEFAULT_ARTIFACTS_DIR: &str = "nautaz-qa";
const MAX_ID_CHARS: usize = 40;

/// What `--evidence` keeps for a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidencePolicy {
    /// Every scenario's evidence and report.
    Always,
    /// Only failed or flaky scenarios (and their failed attempts).
    OnFailure,
    /// No evidence: the run is faster and writes only results.
    Never,
}

impl EvidencePolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::OnFailure => "onFailure",
            Self::Never => "never",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suite {
    pub id: String,
    pub features: Vec<PathBuf>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectViewport {
    pub id: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub base_url: Option<String>,
    pub suites: Vec<Suite>,
    /// Empty: each feature keeps its own size.
    pub viewports: Vec<ProjectViewport>,
    /// Spec 056 (M03): empty runs on the default engine of the daemon.
    pub engines: Vec<EngineName>,
    pub tags: Vec<String>,
    pub steps: Option<PathBuf>,
    pub artifacts_dir: PathBuf,
    pub step_timeout_ms: u64,
    pub concurrency: u32,
    pub retries: u32,
    pub evidence: EvidencePolicy,
    pub report_locale: Option<String>,
    pub allow_console_errors: Vec<String>,
}

/// One suite on one viewport and one engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub id: String,
    pub suite: usize,
    pub viewport: Option<usize>,
    pub engine: Option<EngineName>,
}

fn invalid(field: &str, message: impl Into<String>) -> CommandError {
    CommandError::new("PROJECT_INVALID", format!("{field}: {}", message.into()))
}

/// `[a-z0-9-]`, starting with a letter or digit, at most 40 characters.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_CHARS
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
}

fn string_list(value: &Value, field: &str) -> Result<Vec<String>, CommandError> {
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
                    .ok_or_else(|| invalid(field, "must be a list of non-empty strings"))
            })
            .collect(),
        _ => Err(invalid(field, "must be a list of strings")),
    }
}

fn check_keys(
    object: &Map<String, Value>,
    allowed: &[&str],
    field: &str,
) -> Result<(), CommandError> {
    match object.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(key) => Err(invalid(
            &format!("{field}{key}"),
            format!("unknown key (allowed: {})", allowed.join(", ")),
        )),
        None => Ok(()),
    }
}

/// A path of the profile, relative to its folder; never absolute or with `..` (the
/// profile is versioned with the repository and must not reach outside it). Only plain
/// names count: on Windows `/tmp/out` (drive root) and `C:out` (drive) are not absolute
/// yet still leave the folder.
fn profile_path(base: &Path, raw: &str, field: &str) -> Result<PathBuf, CommandError> {
    let path = Path::new(raw);
    if !path.components().all(|c| {
        matches!(
            c,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )
    }) {
        return Err(invalid(
            field,
            "must be relative to the profile, without `..`",
        ));
    }
    Ok(base.join(path))
}

fn bounded_u64(
    value: &Value,
    field: &str,
    range: std::ops::RangeInclusive<u64>,
    default: u64,
) -> Result<u64, CommandError> {
    match value {
        Value::Null => Ok(default),
        value => value.as_u64().filter(|n| range.contains(n)).ok_or_else(|| {
            invalid(
                field,
                format!("must be an integer in {}..={}", range.start(), range.end()),
            )
        }),
    }
}

/// The project's name and the folder every run of it writes under. A profile with other
/// mistakes still says where its reports are (spec 057, N09).
pub fn output_root(text: &str, base: &Path) -> Result<(String, PathBuf), CommandError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| CommandError::new("PROJECT_INVALID", format!("not JSON: {e}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| invalid("profile", "must be a JSON object"))?;
    check_schema(object)?;
    let name = project_name(object)?;
    let root = artifacts_dir(object, base)?.join(&name);
    Ok((name, root))
}

fn check_schema(object: &Map<String, Value>) -> Result<(), CommandError> {
    if object.get("schema").and_then(Value::as_str) != Some(PROJECT_SCHEMA) {
        return Err(invalid("schema", format!("must be {PROJECT_SCHEMA:?}")));
    }
    Ok(())
}

fn project_name(object: &Map<String, Value>) -> Result<String, CommandError> {
    object
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| valid_id(name))
        .map(str::to_string)
        .ok_or_else(|| invalid("name", "required: lowercase letters, digits and `-` (≤ 40)"))
}

fn artifacts_dir(object: &Map<String, Value>, base: &Path) -> Result<PathBuf, CommandError> {
    match object.get("artifactsDir") {
        None | Some(Value::Null) => Ok(base.join(DEFAULT_ARTIFACTS_DIR)),
        Some(Value::String(raw)) if !raw.is_empty() => profile_path(base, raw, "artifactsDir"),
        Some(_) => Err(invalid("artifactsDir", "must be a non-empty relative path")),
    }
}

/// Parses and validates a profile. `base` is the profile's folder: feature, steps and
/// artifact paths are relative to it. Feature files must exist (checked here, before any
/// daemon call).
pub fn parse_project(text: &str, base: &Path) -> Result<Project, CommandError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| CommandError::new("PROJECT_INVALID", format!("not JSON: {e}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| invalid("profile", "must be a JSON object"))?;
    check_keys(
        object,
        &[
            "schema",
            "name",
            "baseUrl",
            "suites",
            "viewports",
            "engines",
            "tags",
            "steps",
            "artifactsDir",
            "stepTimeoutMs",
            "concurrency",
            "retries",
            "evidence",
            "reportLocale",
            "allowConsoleErrors",
        ],
        "",
    )?;
    check_schema(object)?;
    let name = project_name(object)?;
    let base_url = match object.get("baseUrl") {
        None | Some(Value::Null) => None,
        Some(Value::String(url)) if url.starts_with("http://") || url.starts_with("https://") => {
            Some(url.clone())
        }
        Some(_) => return Err(invalid("baseUrl", "must be an http(s) URL")),
    };
    let suites_raw = object
        .get("suites")
        .and_then(Value::as_array)
        .filter(|s| !s.is_empty() && s.len() <= MAX_PROJECT_SUITES)
        .ok_or_else(|| {
            invalid(
                "suites",
                format!("required: 1..={MAX_PROJECT_SUITES} suites"),
            )
        })?;
    let mut suites = Vec::new();
    for (i, raw) in suites_raw.iter().enumerate() {
        let field = format!("suites[{i}]");
        let suite = raw
            .as_object()
            .ok_or_else(|| invalid(&field, "must be an object"))?;
        check_keys(suite, &["id", "features", "tags"], &format!("{field}."))?;
        let id = suite
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| valid_id(id))
            .ok_or_else(|| {
                invalid(
                    &format!("{field}.id"),
                    "lowercase letters, digits and `-` (≤ 40)",
                )
            })?
            .to_string();
        if suites.iter().any(|s: &Suite| s.id == id) {
            return Err(invalid(
                &format!("{field}.id"),
                format!("duplicate suite {id:?}"),
            ));
        }
        let features_raw = string_list(
            suite.get("features").unwrap_or(&Value::Null),
            &format!("{field}.features"),
        )?;
        if features_raw.is_empty() {
            return Err(invalid(
                &format!("{field}.features"),
                "at least one feature file",
            ));
        }
        let mut features = Vec::new();
        for (j, raw) in features_raw.iter().enumerate() {
            let feature_field = format!("{field}.features[{j}]");
            let path = profile_path(base, raw, &feature_field)?;
            if !path.is_file() {
                return Err(invalid(&feature_field, format!("no feature file {raw:?}")));
            }
            features.push(path);
        }
        let tags = string_list(
            suite.get("tags").unwrap_or(&Value::Null),
            &format!("{field}.tags"),
        )?;
        suites.push(Suite { id, features, tags });
    }
    let mut viewports = Vec::new();
    match object.get("viewports") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) if items.len() <= MAX_PROJECT_VIEWPORTS => {
            for (i, item) in items.iter().enumerate() {
                let field = format!("viewports[{i}]");
                let viewport = match item {
                    Value::String(id) => {
                        let preset = default_preset(id).ok_or_else(|| {
                            invalid(
                                &field,
                                format!("unknown preset {id:?} (mobile, tablet, desktop)"),
                            )
                        })?;
                        ProjectViewport {
                            id: id.clone(),
                            width: preset.width,
                            height: preset.height,
                        }
                    }
                    Value::Object(v) => {
                        check_keys(v, &["id", "width", "height"], &format!("{field}."))?;
                        let id = v
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|id| valid_id(id))
                            .ok_or_else(|| {
                                invalid(
                                    &format!("{field}.id"),
                                    "lowercase letters, digits and `-` (≤ 40)",
                                )
                            })?;
                        let size = |key: &str| {
                            v.get(key)
                                .and_then(Value::as_u64)
                                .and_then(|n| u32::try_from(n).ok())
                        };
                        let (Some(width), Some(height)) = (size("width"), size("height")) else {
                            return Err(invalid(&field, "width and height are required integers"));
                        };
                        Viewport { width, height }
                            .validate()
                            .map_err(|e| invalid(&field, e))?;
                        ProjectViewport {
                            id: id.to_string(),
                            width,
                            height,
                        }
                    }
                    _ => return Err(invalid(&field, "a preset id or {id, width, height}")),
                };
                if viewports
                    .iter()
                    .any(|v: &ProjectViewport| v.id == viewport.id)
                {
                    return Err(invalid(
                        &field,
                        format!("duplicate viewport {:?}", viewport.id),
                    ));
                }
                viewports.push(viewport);
            }
        }
        Some(_) => {
            return Err(invalid(
                "viewports",
                format!("a list of at most {MAX_PROJECT_VIEWPORTS} presets or sizes"),
            ));
        }
    }
    let mut engines = Vec::new();
    for (i, name) in string_list(object.get("engines").unwrap_or(&Value::Null), "engines")?
        .iter()
        .enumerate()
    {
        let field = format!("engines[{i}]");
        let engine =
            nautaz_protocol::parse_engine(name).map_err(|error| invalid(&field, error.message))?;
        if engines.contains(&engine) {
            return Err(invalid(&field, format!("duplicate engine {name:?}")));
        }
        engines.push(engine);
    }
    let tags = string_list(object.get("tags").unwrap_or(&Value::Null), "tags")?;
    let steps = match object.get("steps") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let path = profile_path(base, raw, "steps")?;
            if !path.is_file() {
                return Err(invalid("steps", format!("no steps file {raw:?}")));
            }
            Some(path)
        }
        Some(_) => return Err(invalid("steps", "must be a path")),
    };
    let artifacts_dir = artifacts_dir(object, base)?;
    let step_timeout_ms = bounded_u64(
        object.get("stepTimeoutMs").unwrap_or(&Value::Null),
        "stepTimeoutMs",
        1000..=60_000,
        crate::gherkin::params::DEFAULT_STEP_TIMEOUT_MS,
    )?;
    let concurrency = bounded_u64(
        object.get("concurrency").unwrap_or(&Value::Null),
        "concurrency",
        1..=MAX_PROJECT_CONCURRENCY as u64,
        1,
    )? as u32;
    let retries = bounded_u64(
        object.get("retries").unwrap_or(&Value::Null),
        "retries",
        0..=crate::cli::MAX_GHERKIN_RETRIES as u64,
        0,
    )? as u32;
    let evidence = match object
        .get("evidence")
        .and_then(|v| v.as_str().or(v.is_null().then_some("onFailure")))
    {
        Some("always") => EvidencePolicy::Always,
        Some("onFailure") => EvidencePolicy::OnFailure,
        Some("never") => EvidencePolicy::Never,
        _ if object.get("evidence").is_none() => EvidencePolicy::OnFailure,
        _ => return Err(invalid("evidence", "always, onFailure or never")),
    };
    let report_locale = match object.get("reportLocale") {
        None | Some(Value::Null) => None,
        Some(Value::String(l)) if l == "en" || l == "es" => Some(l.clone()),
        Some(_) => return Err(invalid("reportLocale", "en or es")),
    };
    let allow_console_errors = string_list(
        object.get("allowConsoleErrors").unwrap_or(&Value::Null),
        "allowConsoleErrors",
    )?;
    Ok(Project {
        name,
        base_url,
        suites,
        viewports,
        engines,
        tags,
        steps,
        artifacts_dir,
        step_timeout_ms,
        concurrency,
        retries,
        evidence,
        report_locale,
        allow_console_errors,
    })
}

/// Suites × viewports × engines in profile order; a cell id is `<suite>-<viewport>-<engine>`,
/// without the parts the profile does not list.
pub fn matrix(project: &Project) -> Vec<Cell> {
    let viewports: Vec<Option<usize>> = match project.viewports.len() {
        0 => vec![None],
        n => (0..n).map(Some).collect(),
    };
    let engines: Vec<Option<EngineName>> = match project.engines.as_slice() {
        [] => vec![None],
        engines => engines.iter().copied().map(Some).collect(),
    };
    let mut cells = Vec::new();
    for (s, suite) in project.suites.iter().enumerate() {
        for &viewport in &viewports {
            for &engine in &engines {
                let mut id = suite.id.clone();
                if let Some(v) = viewport {
                    id = format!("{id}-{}", project.viewports[v].id);
                }
                if let Some(engine) = engine {
                    id = format!("{id}-{}", engine.as_str());
                }
                cells.push(Cell {
                    id,
                    suite: s,
                    viewport,
                    engine,
                });
            }
        }
    }
    cells
}

/// A file-name-safe slug: lowercase ASCII letters and digits, `-` between words.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= MAX_ID_CHARS {
            break;
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "scenario".into()
    } else {
        out
    }
}

/// `20261208T101500Z-<pid>-<nonce>`: sortable by time, distinct between processes (pid)
/// and between runs of one process in the same second (nonce).
pub fn run_id(unix_ms: u64, pid: u32, nonce: u32) -> String {
    let stamp: String = rfc3339_utc(unix_ms)
        .split('.')
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'T')
        .collect();
    format!("{stamp}Z-{pid}-{nonce:04x}")
}

/// Creates the run folder exclusively (`create_dir`, never reusing one): another run that
/// picked the same id makes this one try the next nonce.
pub fn create_run_dir(root: &Path, unix_ms: u64, pid: u32) -> std::io::Result<(String, PathBuf)> {
    std::fs::create_dir_all(root)?;
    let mut last = None;
    for nonce in 0..64 {
        let id = run_id(unix_ms, pid, nonce);
        let dir = root.join(&id);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok((id, dir)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no free run id")))
}

/// The cells still to run; once cancelled it hands out none, and what is left is reported
/// as not run.
pub struct CellQueue {
    cells: Mutex<VecDeque<Cell>>,
}

impl CellQueue {
    pub fn new(cells: Vec<Cell>) -> Self {
        Self {
            cells: Mutex::new(cells.into()),
        }
    }

    pub fn next(&self, cancelled: impl Fn() -> bool) -> Option<Cell> {
        if cancelled() {
            return None;
        }
        self.cells.lock().ok()?.pop_front()
    }

    pub fn remaining(&self) -> Vec<Cell> {
        self.cells
            .lock()
            .map(|mut cells| cells.drain(..).collect())
            .unwrap_or_default()
    }
}

/// Exit precedence across cells: cancelled > load error > infrastructure > timeout >
/// assertion > passed.
pub fn worst_exit(codes: impl IntoIterator<Item = i32>) -> i32 {
    let rank = |code: i32| match code {
        gherkin_ci::EXIT_CANCELLED => 6,
        EXIT_USAGE => 5,
        gherkin_ci::EXIT_INFRASTRUCTURE => 4,
        gherkin_ci::EXIT_TIMEOUT => 3,
        gherkin_ci::EXIT_ASSERTION => 2,
        EXIT_PASSED => 0,
        _ => 1,
    };
    codes
        .into_iter()
        .max_by_key(|c| rank(*c))
        .unwrap_or(EXIT_PASSED)
}

/// Whether a scenario's evidence is kept under the policy.
pub fn keep_evidence(policy: EvidencePolicy, scenario: &Value) -> bool {
    match policy {
        EvidencePolicy::Always => true,
        EvidencePolicy::Never => false,
        EvidencePolicy::OnFailure => scenario["status"] != "passed" || scenario["flaky"] == true,
    }
}

/// Merges per-feature CTRF documents into one for the run.
pub fn merge_ctrf(docs: &[Value], start_ms: u64, stop_ms: u64, tool: &str) -> Value {
    let tests: Vec<Value> = docs
        .iter()
        .flat_map(|doc| {
            doc["results"]["tests"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .collect();
    let count = |status: &str| tests.iter().filter(|t| t["status"] == status).count();
    let version = env!("CARGO_PKG_VERSION");
    json!({
        "reportFormat": "CTRF",
        "specVersion": nautaz_protocol::CTRF_SPEC_VERSION,
        "timestamp": rfc3339_utc(stop_ms),
        "generatedBy": format!("Nautaz Browser {version}"),
        "results": {
            "tool": {"name": tool, "version": version},
            "summary": {
                "tests": tests.len(),
                "passed": count("passed"),
                "failed": count("failed"),
                "skipped": count("skipped"),
                "pending": 0,
                "other": count("other"),
                "flaky": tests.iter().filter(|t| t["flaky"] == true).count(),
                "start": start_ms,
                "stop": stop_ms,
            },
            "tests": tests,
        }
    })
}

// ---------------------------------------------------------------------------------------
// I/O: the run.

pub(crate) fn load_project(path: &Path) -> Result<Project, CommandError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| CommandError::new("PROJECT_INVALID", format!("{}: {e}", path.display())))?;
    let base = path
        .parent()
        .map(|p| {
            if p.as_os_str().is_empty() {
                Path::new(".")
            } else {
                p
            }
        })
        .unwrap_or(Path::new("."));
    parse_project(&text, base)
}

fn feature_options(
    cli: &GherkinOptions,
    project: &Project,
    suite: &Suite,
    viewport: Option<&ProjectViewport>,
    engine: Option<EngineName>,
    feature: &Path,
) -> GherkinOptions {
    let mut tags = project.tags.clone();
    tags.extend(suite.tags.iter().cloned());
    tags.extend(cli.tags.iter().cloned());
    GherkinOptions {
        mode: cli.mode.clone(),
        socket: cli.socket.clone(),
        feature: feature.to_path_buf(),
        base_url: cli.base_url.clone().or_else(|| project.base_url.clone()),
        secrets: cli.secrets.clone(),
        allow_console_errors: project.allow_console_errors.clone(),
        tags,
        json_report: None,
        junit_report: None,
        messages: None,
        connect_timeout: cli.connect_timeout,
        steps: project.steps.clone(),
        step_timeout_ms: project.step_timeout_ms,
        ctrf_report: None,
        retries: project.retries,
        evidence: project.evidence != EvidencePolicy::Never,
        report_locale: project.report_locale.clone(),
        project: None,
        viewport: viewport.map(|v| (v.width, v.height)),
        artifacts_dir: None,
        allow_credentials: cli.allow_credentials,
        ci: cli.ci,
        engine,
    }
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Moves an evidence folder of the daemon into the cell (copy then delete across
/// filesystems); returns the new evidence object with paths relative to the run folder.
fn relocate(evidence: &Value, run_dir: &Path, rel: &str) -> Option<Value> {
    let from = PathBuf::from(evidence["dir"].as_str()?);
    let to = run_dir.join(rel);
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).ok()?;
    }
    if std::fs::rename(&from, &to).is_err() {
        copy_tree(&from, &to).ok()?;
        let _ = std::fs::remove_dir_all(&from);
    }
    let file = |key: &str| {
        evidence[key]
            .as_str()
            .and_then(|p| Path::new(p).file_name())
            .map(|name| json!(format!("{rel}/{}", name.to_string_lossy())))
            .unwrap_or(Value::Null)
    };
    Some(json!({
        "dir": rel,
        "timeline": file("timeline"),
        "report": file("report"),
        "ctrf": file("ctrf"),
    }))
}

fn drop_evidence(evidence: &Value) {
    if let Some(dir) = evidence["dir"].as_str() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Moves (or drops, by policy) the evidence of a feature's results into the cell folder,
/// rewriting the JSON results to paths relative to the run folder.
fn place_evidence(
    results: &mut Value,
    policy: EvidencePolicy,
    run_dir: &Path,
    cell: &str,
    counter: &mut usize,
) {
    for scenario in results["scenarios"].as_array_mut().into_iter().flatten() {
        *counter += 1;
        let name = format!(
            "{:02}-{}",
            counter,
            slug(scenario["name"].as_str().unwrap_or(""))
        );
        let keep = keep_evidence(policy, scenario);
        if let Some(evidence) = scenario.get("evidence").cloned() {
            let placed = keep
                .then(|| relocate(&evidence, run_dir, &format!("{cell}/evidence/{name}")))
                .flatten();
            if placed.is_none() {
                drop_evidence(&evidence);
            }
            match placed {
                Some(placed) => scenario["evidence"] = placed,
                None => {
                    scenario.as_object_mut().map(|o| o.remove("evidence"));
                }
            }
        }
        for (k, attempt) in scenario["attempts"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .enumerate()
        {
            if let Some(evidence) = attempt.get("evidence").cloned() {
                let rel = format!("{cell}/evidence/{name}-attempt{}", k + 1);
                match keep.then(|| relocate(&evidence, run_dir, &rel)).flatten() {
                    Some(placed) => attempt["evidence"] = placed,
                    None => {
                        drop_evidence(&evidence);
                        attempt.as_object_mut().map(|o| o.remove("evidence"));
                    }
                }
            }
        }
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), CommandError> {
    std::fs::write(path, bytes)
        .map_err(|e| CommandError::new("GHERKIN_REPORT", format!("{}: {e}", path.display())))
}

/// What one cell produced.
struct CellOutcome {
    summary: Value,
    runs: Vec<Value>,
    ctrf: Vec<Value>,
    exit: i32,
    /// Spec 057 (N05): the daemon has no browser engine, so no scenario ran.
    engine_error: Option<String>,
}

fn run_cell(cli: &GherkinOptions, project: &Project, cell: &Cell, run_dir: &Path) -> CellOutcome {
    let suite = &project.suites[cell.suite];
    let viewport = cell.viewport.map(|v| &project.viewports[v]);
    let cell_dir = run_dir.join(&cell.id);
    let _ = std::fs::create_dir_all(&cell_dir);
    let mut runs = Vec::new();
    let mut ctrf = Vec::new();
    let mut exits = Vec::new();
    let mut features = Vec::new();
    let mut counter = 0;
    let mut engine_error = None;
    let mut engine = Value::Null;
    let started = unix_now();
    for feature in &suite.features {
        let stem = feature
            .file_stem()
            .map(|s| slug(&s.to_string_lossy()))
            .unwrap_or_else(|| "feature".into());
        if nautaz_runtime::signals::termination_requested() {
            exits.push(gherkin_ci::EXIT_CANCELLED);
            features.push(json!({"feature": feature.display().to_string(), "status": "notRun", "notRun": "CANCELLED"}));
            continue;
        }
        let options = feature_options(cli, project, suite, viewport, cell.engine, feature);
        match gherkin_runner::execute_feature(&options) {
            Ok((report, start, stop)) => {
                exits.push(gherkin_ci::exit_code(&report));
                if let Some(used) = report.scenarios.iter().find_map(|it| it.engine.as_ref()) {
                    engine = used.clone();
                }
                let mut results =
                    gherkin_runner::json_report(&report.feature, &report.path, &report.scenarios);
                place_evidence(
                    &mut results,
                    project.evidence,
                    run_dir,
                    &cell.id,
                    &mut counter,
                );
                let doc = ctrf_for(&report, &results, start, stop, &cell.id);
                let _ = write_file(
                    &cell_dir.join(format!("{stem}.json")),
                    serde_json::to_string_pretty(&results)
                        .unwrap_or_default()
                        .as_bytes(),
                );
                let _ = write_file(
                    &cell_dir.join(format!("{stem}.junit.xml")),
                    gherkin_runner::junit_report(&report.feature, &report.scenarios).as_bytes(),
                );
                let mut entry = json!({
                    "feature": report.feature, "path": report.path,
                    "status": results["status"], "summary": results["summary"],
                    "exit": gherkin_ci::exit_code(&report),
                });
                if let Some(error) = gherkin_runner::engine_error(&report) {
                    engine_error.get_or_insert_with(|| error.to_string());
                    entry["error"] = json!({"code": ENGINE_NOT_INSTALLED, "message": error});
                }
                features.push(entry);
                let mut run = results.clone();
                run["cell"] = json!(cell.id);
                runs.push(run);
                ctrf.push(doc);
            }
            Err(error) => {
                // A feature that does not load is a usage error of the run (exit 2).
                eprintln!(
                    "{} [{}]: {}: {}",
                    feature.display(),
                    cell.id,
                    error.code,
                    error.message
                );
                exits.push(EXIT_USAGE);
                features.push(json!({
                    "feature": feature.display().to_string(), "status": "error",
                    "error": {"code": error.code, "message": error.message},
                }));
            }
        }
    }
    let exit = worst_exit(exits);
    CellOutcome {
        summary: json!({
            "id": cell.id,
            "suite": suite.id,
            "viewport": viewport.map(|v| json!({"id": v.id, "width": v.width, "height": v.height})),
            // Spec 056 (M07): what it ran on; before that, what it was asked to run on.
            "engine": match (&engine, cell.engine) {
                (Value::Null, Some(asked)) => json!({"name": asked}),
                _ => engine,
            },
            "dir": cell.id,
            "exit": exit,
            "status": if exit == EXIT_PASSED { "passed" } else { "failed" },
            "startedAt": started,
            "durationMs": unix_now().saturating_sub(started),
            "features": features,
        }),
        runs,
        ctrf,
        exit,
        engine_error,
    }
}

/// CTRF of a feature run in a cell, with the relocated evidence paths.
fn ctrf_for(report: &RunReport, results: &Value, start: u64, stop: u64, cell: &str) -> Value {
    let mut doc = gherkin_ci::ctrf_run_report(report, start, stop);
    for (test, scenario) in doc["results"]["tests"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .zip(results["scenarios"].as_array().into_iter().flatten())
    {
        test["name"] = json!(format!("[{cell}] {}", test["name"].as_str().unwrap_or("")));
        test["extra"]["nautaz.cell"] = json!(cell);
        match scenario.get("evidence") {
            Some(evidence) => {
                test["extra"]["nautaz.evidence"] = evidence.clone();
                let mut attachments = Vec::new();
                if let Some(path) = evidence["report"].as_str() {
                    attachments
                        .push(json!({"name": "report", "contentType": "text/html", "path": path}));
                }
                if let Some(path) = evidence["timeline"].as_str() {
                    attachments.push(json!({"name": "timeline", "contentType": "application/json", "path": path}));
                }
                test["attachments"] = json!(attachments);
            }
            None => {
                if let Some(extra) = test["extra"].as_object_mut() {
                    extra.remove("nautaz.evidence");
                }
                if let Some(t) = test.as_object_mut() {
                    t.remove("attachments");
                }
            }
        }
        if let Some(attempts) = scenario["attempts"].as_array() {
            test["extra"]["nautaz.attempts"] = json!(attempts);
        }
    }
    doc
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The portable suite report of a run: one report with every cell's scenarios and links to
/// their evidence reports (paths relative to the run folder).
pub fn suite_report_html(
    run_id: &str,
    runs: &[Value],
    start_ms: u64,
    stop_ms: u64,
    brand: &nautaz_protocol::ResolvedBrand,
    locale: nautaz_protocol::ReportLocale,
) -> Result<String, CommandError> {
    use nautaz_protocol::{
        ReportAssets, ReportExportRequest, ReportInputs, ReportProfile, ReportRender,
        apply_report_profile, build_report, parse_report_export_options, render_report_html,
        report_manifest, select_report,
    };
    let timeline = json!({
        "schema": "nautaz.evidence/v1",
        "session": run_id,
        "startedAt": start_ms,
        "stoppedAt": stop_ms,
        "entries": [],
        "counts": {},
    });
    let mut environment =
        json!({"product": {"name": "Nautaz Browser", "version": env!("CARGO_PKG_VERSION")}});
    let used = used_engines(
        runs.iter()
            .flat_map(|run| run["scenarios"].as_array().into_iter().flatten()),
    );
    if !used.is_empty() {
        environment["engine"] = run_engine(&used);
        environment["engines"] = json!(used);
    }
    let inputs = ReportInputs {
        timeline,
        environment,
        conditions: Value::Null,
        network: None,
        gherkin: Some(json!({"runs": runs})),
        attachments: Vec::new(),
    };
    let mut report = build_report(&inputs);
    apply_report_profile(&mut report, ReportProfile::Share);
    let options = parse_report_export_options("export", &ReportExportRequest::default())?;
    let (selected, items) = select_report(&report, &options)?;
    let manifest = report_manifest(&selected, &items, &options, locale, brand);
    render_report_html(&ReportRender {
        report: &selected,
        manifest: &manifest,
        brand,
        locale,
        assets: ReportAssets::Relative,
    })
}

/// What a run tells whoever started it, as it happens (spec 057, N08).
#[derive(Debug)]
pub enum RunEvent<'a> {
    Started {
        run_id: &'a str,
        dir: &'a Path,
        cells: usize,
    },
    CellStarted {
        cell: &'a str,
    },
    CellFinished {
        cell: &'a str,
        exit: i32,
    },
}

/// `nautaz gherkin --project FILE [--dry-run]`.
pub fn run(cli: &GherkinOptions) -> i32 {
    let Some(path) = cli.project.as_deref() else {
        return EXIT_USAGE;
    };
    // Invalid profile: exit 2 before any daemon call or browser.
    let project = match load_project(path) {
        Ok(mut project) => {
            if let Some(engine) = cli.engine {
                project.engines = vec![engine];
            }
            project
        }
        Err(error) => {
            eprintln!("{}: {}", error.code, error.message);
            return EXIT_USAGE;
        }
    };
    let cells = matrix(&project);
    if cli.mode == GherkinMode::DryRun {
        return dry_run(cli, &project, &cells);
    }
    match execute(cli, &project, &|_| {}) {
        Ok(summary) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&summary).unwrap_or_default()
            );
            summary["exit"]
                .as_i64()
                .map_or(EXIT_USAGE, |exit| exit as i32)
        }
        Err(error) => {
            eprintln!("{}: {}", error.code, error.message);
            EXIT_USAGE
        }
    }
}

/// Runs the matrix and returns the run's `summary.json`, which is written last and in one
/// step: a run folder without it was interrupted.
pub(crate) fn execute(
    cli: &GherkinOptions,
    project: &Project,
    event: &(dyn Fn(RunEvent<'_>) + Sync),
) -> Result<Value, CommandError> {
    let cells = matrix(project);
    nautaz_runtime::signals::install_termination_handlers();
    let root = cli
        .artifacts_dir
        .clone()
        .unwrap_or_else(|| project.artifacts_dir.clone())
        .join(&project.name);
    let started = unix_now();
    let (run_id, run_dir) =
        create_run_dir(&root, started, std::process::id()).map_err(|error| {
            CommandError::new("GHERKIN_REPORT", format!("{}: {error}", root.display()))
        })?;
    event(RunEvent::Started {
        run_id: &run_id,
        dir: &run_dir,
        cells: cells.len(),
    });
    let queue = CellQueue::new(cells.clone());
    let outcomes: Mutex<Vec<(usize, CellOutcome)>> = Mutex::new(Vec::new());
    let order = |cell: &Cell| cells.iter().position(|c| c.id == cell.id).unwrap_or(0);
    std::thread::scope(|scope| {
        for _ in 0..project.concurrency.min(cells.len() as u32).max(1) {
            scope.spawn(|| {
                while let Some(cell) = queue.next(nautaz_runtime::signals::termination_requested) {
                    event(RunEvent::CellStarted { cell: &cell.id });
                    let outcome = run_cell(cli, project, &cell, &run_dir);
                    eprintln!("[{}] exit {}", cell.id, outcome.exit);
                    event(RunEvent::CellFinished {
                        cell: &cell.id,
                        exit: outcome.exit,
                    });
                    if let Ok(mut all) = outcomes.lock() {
                        all.push((order(&cell), outcome));
                    }
                }
            });
        }
    });
    let mut outcomes = outcomes.into_inner().unwrap_or_default();
    outcomes.sort_by_key(|(i, _)| *i);
    let not_run: Vec<Value> = queue
        .remaining()
        .iter()
        .map(|cell| json!({"id": cell.id, "status": "notRun", "notRun": "CANCELLED", "exit": gherkin_ci::EXIT_CANCELLED}))
        .collect();
    // Spec 057 (N05): said once, not per cell.
    if let Some(error) = outcomes.iter().find_map(|(_, o)| o.engine_error.as_ref()) {
        eprintln!("{error}");
    }
    let stopped = unix_now();
    let exit = worst_exit(
        outcomes
            .iter()
            .map(|(_, o)| o.exit)
            .chain((!not_run.is_empty()).then_some(gherkin_ci::EXIT_CANCELLED)),
    );
    let runs: Vec<Value> = outcomes.iter().flat_map(|(_, o)| o.runs.clone()).collect();
    let ctrf_docs: Vec<Value> = outcomes.iter().flat_map(|(_, o)| o.ctrf.clone()).collect();
    let ctrf = merge_ctrf(&ctrf_docs, started, stopped, "nautaz-gherkin");
    let _ = write_file(
        &run_dir.join("ctrf-report.json"),
        serde_json::to_string_pretty(&ctrf)
            .unwrap_or_default()
            .as_bytes(),
    );
    // The default report brand (saved or built in), as `evidence export` uses.
    let report = match nautaz_runtime::report_brands::for_export(None).and_then(|(brand, saved)| {
        let locale = match project.report_locale.as_deref() {
            Some("es") => nautaz_protocol::ReportLocale::Es,
            Some(_) => nautaz_protocol::ReportLocale::En,
            None => saved.unwrap_or_default(),
        };
        suite_report_html(&run_id, &runs, started, stopped, &brand, locale)
    }) {
        Ok(html) => write_file(&run_dir.join("report.html"), html.as_bytes())
            .map(|_| json!("report.html"))
            .unwrap_or(Value::Null),
        Err(error) => {
            eprintln!("suite report: {}: {}", error.code, error.message);
            Value::Null
        }
    };
    let mut cell_summaries: Vec<Value> = outcomes.into_iter().map(|(_, o)| o.summary).collect();
    let engines = used_engines(cell_summaries.iter());
    cell_summaries.extend(not_run);
    let summary = json!({
        "schema": PROJECT_RUN_SCHEMA,
        "project": project.name,
        "runId": run_id,
        "dir": run_dir.display().to_string(),
        "startedAt": started,
        "durationMs": stopped.saturating_sub(started),
        "exit": exit,
        "status": if exit == EXIT_PASSED { "passed" } else { "failed" },
        "concurrency": project.concurrency,
        "retries": project.retries,
        "evidence": project.evidence.as_str(),
        "cells": cell_summaries,
        "report": report,
        "ctrf": "ctrf-report.json",
        "tests": ctrf["results"]["summary"],
        "engine": run_engine(&engines),
        "engines": engines,
    });
    let path = run_dir.join("summary.json");
    let partial = run_dir.join(".summary.json.tmp");
    write_file(
        &partial,
        serde_json::to_string_pretty(&summary)
            .unwrap_or_default()
            .as_bytes(),
    )?;
    std::fs::rename(&partial, &path)
        .map_err(|e| CommandError::new("GHERKIN_REPORT", format!("{}: {e}", path.display())))?;
    Ok(summary)
}

/// Spec 056 (M07): the engines that opened a page in these cells or scenarios, each once.
fn used_engines<'a>(items: impl Iterator<Item = &'a Value>) -> Vec<Value> {
    let mut engines: Vec<Value> = Vec::new();
    for item in items {
        let mut engine = item["engine"].clone();
        if engine["version"].is_string() {
            engine.as_object_mut().map(|it| it.remove("source"));
            if !engines.contains(&engine) {
                engines.push(engine);
            }
        }
    }
    engines
}

/// The one engine of a run; null when nothing ran or several did (`engines` has them).
fn run_engine(engines: &[Value]) -> Value {
    match engines {
        [engine] => engine.clone(),
        _ => Value::Null,
    }
}

/// `--project FILE --dry-run`: the profile and every feature of every suite resolve
/// without the daemon.
fn dry_run(cli: &GherkinOptions, project: &Project, cells: &[Cell]) -> i32 {
    let mut ok = true;
    let mut suites = Vec::new();
    for suite in &project.suites {
        let mut tags = project.tags.clone();
        tags.extend(suite.tags.iter().cloned());
        tags.extend(cli.tags.iter().cloned());
        let mut features = Vec::new();
        for feature in &suite.features {
            let source = match std::fs::read_to_string(feature) {
                Ok(source) => source,
                Err(e) => {
                    eprintln!("PROJECT_INVALID: {}: {e}", feature.display());
                    return EXIT_USAGE;
                }
            };
            match gherkin_runner::dry_run_source(
                source,
                &feature.display().to_string(),
                project.steps.as_deref(),
                &tags,
                &cli.secrets,
            ) {
                Ok((value, resolved)) => {
                    ok &= resolved;
                    features.push(value);
                }
                Err(error) => {
                    eprintln!("{}: {}: {}", feature.display(), error.code, error.message);
                    return EXIT_USAGE;
                }
            }
        }
        suites.push(json!({"id": suite.id, "features": features}));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "schema": PROJECT_SCHEMA,
            "project": project.name,
            "status": if ok { "resolved" } else { "unresolved" },
            "cells": cells.iter().map(|c| &c.id).collect::<Vec<_>>(),
            "suites": suites,
        }))
        .unwrap_or_default()
    );
    if ok {
        EXIT_PASSED
    } else {
        gherkin_ci::EXIT_ASSERTION
    }
}

#[cfg(test)]
#[path = "gherkin_project_tests.rs"]
mod tests;
