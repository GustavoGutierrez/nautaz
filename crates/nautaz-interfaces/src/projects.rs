//! Spec 057 (N07, N08, N12): the user's list of QA projects and running one of them.
//!
//! `<config>/projects.json` (`nautaz.projects/v1`) only remembers where each profile is,
//! the name to show and when it was last run. The profile (`nautaz.project/v1`) stays the
//! only source of its content and `gherkin_project` its only reader. Members this version
//! does not know are kept; a file it cannot read is never replaced without a copy.

use crate::cli::{GherkinMode, GherkinOptions};
use crate::gherkin_ci::{EXIT_INFRASTRUCTURE, EXIT_USAGE};
use crate::gherkin_project::{self, DEFAULT_ARTIFACTS_DIR, PROJECT_SCHEMA, Project, RunEvent};
use crate::gherkin_runner;
use crate::reports::{Refusal, inert, read_bounded};
use nautaz_protocol::{CommandError, EngineName};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const PROJECTS_SCHEMA: &str = "nautaz.projects/v1";
pub const PROJECTS_FILE: &str = "projects.json";
/// The name `init` writes and `add` looks for first in a folder.
pub const PROFILE_FILE: &str = "nautaz.project.json";
pub const MAX_PROJECTS: usize = 200;
pub(crate) const MAX_PROFILE_BYTES: u64 = 1024 * 1024;
const MAX_FEATURE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_NAME: usize = 80;
/// What a profile without `engines` is written for.
const ENGINE: EngineName = EngineName::Chromium;

fn error(code: &str, message: impl Into<String>) -> CommandError {
    CommandError::new(code, message.into())
}

pub(crate) fn error_json(error: &CommandError) -> Value {
    let mut out = json!({"code": error.code, "message": error.message});
    if let Some(details) = &error.details {
        out["details"] = details.clone();
    }
    out
}

/// Prints the JSON line of a command and says its exit code.
pub(crate) fn answer(outcome: Result<Value, CommandError>) -> i32 {
    let (body, code) = match outcome {
        Ok(result) => (json!({"ok": true, "result": result}), 0),
        Err(error) => (
            json!({"ok": false, "error": error_json(&error)}),
            if error.code == "INVALID_ARGUMENT" {
                2
            } else {
                1
            },
        ),
    };
    println!("{body}");
    code
}

// ---------------------------------------------------------------------------------------
// projects.json

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Derived from the profile's path; nothing to keep in step.
    pub id: String,
    pub profile: PathBuf,
    pub name: String,
    pub last_used_at: Option<u64>,
}

impl Entry {
    pub fn folder(&self) -> &Path {
        self.profile.parent().unwrap_or(Path::new("."))
    }

    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "profile": self.profile.display().to_string(),
            "folder": self.folder().display().to_string(),
            "lastUsedAt": self.last_used_at,
        })
    }
}

fn entry_id(profile: &str) -> String {
    Sha256::digest(profile.as_bytes())[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The file as it is, so what this version does not know survives a change.
#[derive(Debug)]
pub struct Registry {
    path: PathBuf,
    doc: Map<String, Value>,
    problem: Option<CommandError>,
}

impl Registry {
    pub fn load(path: &Path) -> Self {
        let mut registry = Self {
            path: path.to_path_buf(),
            doc: Map::new(),
            problem: None,
        };
        let shown = path.display();
        let parsed = match read_bounded(path, MAX_PROFILE_BYTES) {
            Err(Refusal::Missing) => return registry,
            Err(why) => Err(format!("{shown} cannot be read ({why:?})")),
            Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                Err(e) => Err(format!("{shown} is not valid JSON: {e}")),
                Ok(Value::Object(doc)) => Ok(doc),
                Ok(_) => Err(format!("{shown} is not a list of projects")),
            },
        };
        let code = match parsed {
            Err(why) => ("PROJECTS_FILE_INVALID", why),
            Ok(doc) => match doc.get("schema").and_then(Value::as_str) {
                Some(PROJECTS_SCHEMA) if doc.get("projects").is_some_and(Value::is_array) => {
                    registry.doc = doc;
                    return registry;
                }
                Some(schema)
                    if schema.starts_with("nautaz.projects/") && schema != PROJECTS_SCHEMA =>
                {
                    (
                        "PROJECTS_FILE_NEWER",
                        format!(
                            "{shown} was written by another version of Nautaz ({}); it is left as it is",
                            inert(schema)
                        ),
                    )
                }
                _ => (
                    "PROJECTS_FILE_INVALID",
                    format!("{shown} is not a list of projects"),
                ),
            },
        };
        registry.problem = Some(error(code.0, code.1));
        registry
    }

    pub fn problem(&self) -> Option<&CommandError> {
        self.problem.as_ref()
    }

    /// The projects it can read; an entry without a usable path stays in the file.
    pub fn entries(&self) -> Vec<Entry> {
        self.list()
            .iter()
            .filter_map(|raw| {
                let profile = raw["profile"].as_str()?;
                let path = PathBuf::from(profile);
                path.is_absolute().then(|| Entry {
                    id: entry_id(profile),
                    name: raw["name"]
                        .as_str()
                        .map(visible_name)
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| folder_name(&path)),
                    last_used_at: raw["lastUsedAt"].as_u64(),
                    profile: path,
                })
            })
            .take(MAX_PROJECTS)
            .collect()
    }

    fn list(&self) -> &[Value] {
        self.doc
            .get("projects")
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }

    fn list_mut(&mut self) -> &mut Vec<Value> {
        let list = self.doc.entry("projects").or_insert_with(|| json!([]));
        if !list.is_array() {
            *list = json!([]);
        }
        list.as_array_mut().expect("just made a list")
    }

    fn save(&mut self) -> Result<(), CommandError> {
        self.doc.insert("schema".into(), json!(PROJECTS_SCHEMA));
        let bytes = serde_json::to_vec_pretty(&self.doc)
            .map_err(|e| error("PROJECTS_WRITE_FAILED", e.to_string()))?;
        write_private(&self.path, &bytes).map_err(|e| {
            error(
                "PROJECTS_WRITE_FAILED",
                format!("{}: {e}", self.path.display()),
            )
        })
    }
}

/// Next to the target and renamed over it: a reader sees the old list or the new one.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!(".{PROJECTS_FILE}.tmp-{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let written = (|| {
        let mut file = create_new(&tmp, 0o600)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg_attr(not(unix), allow(unused_variables))]
fn create_new(path: &Path, mode: u32) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
    options.open(path)
}

fn current_path() -> Result<PathBuf, CommandError> {
    nautaz_runtime::artifact_dirs::config_path(&|name| std::env::var_os(name))
        .map(|path| path.with_file_name(PROJECTS_FILE))
        .ok_or_else(|| {
            error(
                "PROJECTS_NO_CONFIG_DIR",
                "there is no settings folder: set HOME or NAUTAZ_CONFIG_DIR",
            )
        })
}

pub fn load_current() -> Result<Registry, CommandError> {
    current_path().map(|path| Registry::load(&path))
}

/// Changes the list with every other Nautaz process waiting. A list that cannot be read is
/// first copied aside; the copy's path is returned.
fn change<T>(
    path: &Path,
    replace_invalid: bool,
    edit: impl FnOnce(&mut Registry) -> Result<T, CommandError>,
) -> Result<(T, Option<PathBuf>), CommandError> {
    let failed =
        |e: std::io::Error| error("PROJECTS_WRITE_FAILED", format!("{}: {e}", path.display()));
    let dir = path.parent().unwrap_or(Path::new("."));
    nautaz_runtime::retention::create_private_dir(dir).map_err(failed)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(".projects.lock"))
        .map_err(failed)?;
    lock.lock().map_err(failed)?;
    let mut registry = Registry::load(path);
    let mut aside = None;
    if let Some(problem) = registry.problem.clone() {
        if problem.code != "PROJECTS_FILE_INVALID" || !replace_invalid {
            return Err(problem);
        }
        aside = Some(keep_aside(path).map_err(failed)?);
        registry.problem = None;
    }
    let done = edit(&mut registry)?;
    Ok((done, aside))
}

/// `projects.json.invalid`, `.invalid-2`…: never over an earlier copy.
fn keep_aside(path: &Path) -> std::io::Result<PathBuf> {
    for n in 1..1000 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let copy = path.with_file_name(format!("{PROJECTS_FILE}.invalid{suffix}"));
        match std::fs::hard_link(path, &copy) {
            Ok(()) => return Ok(copy),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => {
                // A filesystem without hard links.
                let mut file = match create_new(&copy, 0o600) {
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    file => file?,
                };
                std::io::copy(&mut std::fs::File::open(path)?, &mut file)?;
                return Ok(copy);
            }
        }
    }
    Err(std::io::Error::other("too many copies kept aside"))
}

fn visible_name(raw: &str) -> String {
    inert(raw).chars().take(MAX_NAME).collect()
}

fn folder_name(profile: &Path) -> String {
    profile
        .parent()
        .and_then(Path::file_name)
        .map(|name| visible_name(&name.to_string_lossy()))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "project".into())
}

/// The profile a path means: the file itself, or the one inside a folder.
fn find_profile(path: &Path) -> Result<PathBuf, CommandError> {
    let missing = |why: String| error("PROJECT_NOT_FOUND", why);
    let real =
        std::fs::canonicalize(path).map_err(|e| missing(format!("{}: {e}", path.display())))?;
    if !real.is_dir() {
        return Ok(real);
    }
    let usual = real.join(PROFILE_FILE);
    if usual.is_file() {
        return std::fs::canonicalize(&usual)
            .map_err(|e| missing(format!("{}: {e}", usual.display())));
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(&real)
        .into_iter()
        .flatten()
        .flatten()
        .take(10_000)
        .map(|entry| entry.path())
        .filter(|path| path.to_string_lossy().ends_with(".project.json") && path.is_file())
        .collect();
    found.sort();
    match found.as_slice() {
        [one] => std::fs::canonicalize(one).map_err(|e| missing(e.to_string())),
        [] => Err(missing(format!(
            "{} has no project profile ({PROFILE_FILE})",
            real.display()
        ))
        .with_details(json!({"folder": real.display().to_string(), "create": true}))),
        _ => Err(missing(format!(
            "{} has several project profiles; choose one: {}",
            real.display(),
            found
                .iter()
                .filter_map(|path| path.file_name())
                .map(|name| inert(&name.to_string_lossy()))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// Registers a profile. Adding it again only changes the name, when one is given.
pub fn add(registry: &Path, path: &Path, name: Option<&str>) -> Result<Value, CommandError> {
    let profile = find_profile(path)?;
    let shown = profile.to_str().ok_or_else(|| {
        error(
            "PROJECT_PATH_UNSUPPORTED",
            "the project's path is not valid Unicode",
        )
    })?;
    let text = read_profile(&profile)?;
    // Any JSON could be there; a profile with mistakes is welcome, another file is not.
    let own = serde_json::from_str::<Value>(&text)
        .ok()
        .filter(|value| value["schema"] == PROJECT_SCHEMA)
        .ok_or_else(|| {
            error(
                "PROJECT_INVALID",
                format!("{shown} is not a {PROJECT_SCHEMA} profile"),
            )
        })?;
    let given = name.map(visible_name).filter(|name| !name.is_empty());
    let ((entry, added), aside) = change(registry, true, |registry| {
        let known = registry
            .list()
            .iter()
            .position(|raw| raw["profile"] == shown);
        match known {
            Some(index) => {
                if let Some(name) = &given {
                    registry.list_mut()[index]["name"] = json!(name);
                }
            }
            None if registry.list().len() >= MAX_PROJECTS => {
                return Err(error(
                    "PROJECT_LIMIT",
                    format!("the list already has {MAX_PROJECTS} projects"),
                ));
            }
            None => {
                let name = given
                    .clone()
                    .or_else(|| own["name"].as_str().map(visible_name))
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| folder_name(&profile));
                registry
                    .list_mut()
                    .push(json!({"profile": shown, "name": name, "lastUsedAt": null}));
            }
        }
        registry.save()?;
        let id = entry_id(shown);
        let entry = registry
            .entries()
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| error("PROJECTS_WRITE_FAILED", "the project was not kept"))?;
        Ok((entry, known.is_none()))
    })?;
    let mut out = inspect(&entry);
    out["added"] = json!(added);
    if let Some(aside) = aside {
        out["keptAside"] = json!(aside.display().to_string());
    }
    Ok(out)
}

/// Forgets a project; its files stay where they are.
pub fn remove(registry: &Path, wanted: &str) -> Result<Value, CommandError> {
    let (entry, _) = change(registry, false, |registry| {
        let entry = find(&registry.entries(), wanted)?;
        registry
            .list_mut()
            .retain(|raw| raw["profile"].as_str().map(entry_id).as_ref() != Some(&entry.id));
        registry.save()?;
        Ok(entry)
    })?;
    Ok(json!({
        "removed": entry.to_json(),
        "filesDeleted": false,
        "note": "only the entry was forgotten; the project's files and reports were not touched",
    }))
}

fn touch(registry: &Path, id: &str, now_ms: u64) -> Result<(), CommandError> {
    change(registry, false, |registry| {
        for raw in registry.list_mut() {
            if raw["profile"].as_str().is_some_and(|p| entry_id(p) == id) {
                raw["lastUsedAt"] = json!(now_ms);
            }
        }
        registry.save()
    })
    .map(|_| ())
}

/// By id, visible name (if only one has it) or path.
fn find(entries: &[Entry], wanted: &str) -> Result<Entry, CommandError> {
    if let Some(entry) = entries.iter().find(|entry| entry.id == wanted) {
        return Ok(entry.clone());
    }
    let named: Vec<&Entry> = entries.iter().filter(|e| e.name == wanted).collect();
    match named.as_slice() {
        [one] => return Ok((*one).clone()),
        [] => {}
        _ => {
            return Err(error(
                "PROJECT_AMBIGUOUS",
                format!(
                    "several projects are called {:?}; use the id",
                    inert(wanted)
                ),
            ));
        }
    }
    // The entry of a moved folder is still found by the path it was added with.
    let path = std::path::absolute(wanted).unwrap_or_else(|_| PathBuf::from(wanted));
    let real = find_profile(&path).ok();
    entries
        .iter()
        .find(|entry| {
            entry.profile == path || entry.folder() == path || Some(&entry.profile) == real.as_ref()
        })
        .cloned()
        .ok_or_else(|| {
            error(
                "PROJECT_NOT_FOUND",
                format!("no registered project {:?}", inert(wanted)),
            )
        })
}

// ---------------------------------------------------------------------------------------
// What a project has, needs and gets wrong.

fn read_profile(profile: &Path) -> Result<String, CommandError> {
    let shown = profile.display();
    let bytes = read_bounded(profile, MAX_PROFILE_BYTES).map_err(|why| match why {
        Refusal::Missing => error(
            "PROJECT_MISSING",
            format!("{shown} is no longer there; it was moved or deleted"),
        ),
        Refusal::TooLarge => error("PROJECT_INVALID", format!("{shown} is too large")),
        _ => error("PROJECT_UNREADABLE", format!("{shown} cannot be read")),
    })?;
    String::from_utf8(bytes)
        .map_err(|_| error("PROJECT_INVALID", format!("{shown} is not UTF-8 text")))
}

fn load(entry: &Entry) -> Result<Project, CommandError> {
    gherkin_project::parse_project(&read_profile(&entry.profile)?, entry.folder())
}

/// `PROJECT_INVALID: suites[0].id: …` → where and what.
fn problem(failure: &CommandError) -> Value {
    let (location, message) = match failure.message.split_once(": ") {
        Some((field, rest)) if failure.code == "PROJECT_INVALID" && !field.contains(' ') => {
            (Some(inert(field)), rest)
        }
        _ => (None, failure.message.as_str()),
    };
    json!({"code": failure.code, "location": location, "message": inert(message)})
}

/// The project as a screen or a script needs it, without a daemon.
pub fn inspect(entry: &Entry) -> Value {
    let mut out = entry.to_json();
    out["engine"] = json!(ENGINE.as_str());
    let project = match load(entry) {
        Ok(project) => project,
        Err(failure) => {
            out["valid"] = json!(false);
            out["missing"] = json!(failure.code == "PROJECT_MISSING");
            out["problems"] = json!([problem(&failure)]);
            return out;
        }
    };
    let relative = |path: &Path| {
        let shown = path.strip_prefix(entry.folder()).unwrap_or(path);
        // As written in the profile, on Windows too.
        let shown = shown
            .display()
            .to_string()
            .replace(std::path::MAIN_SEPARATOR, "/");
        inert(&shown)
    };
    let mut problems = Vec::new();
    let mut secrets = BTreeSet::new();
    let mut suites = Vec::new();
    for suite in &project.suites {
        let tags: Vec<String> = project.tags.iter().chain(&suite.tags).cloned().collect();
        let mut scenarios = 0;
        for feature in &suite.features {
            let at = relative(feature);
            let inspected = read_bounded(feature, MAX_FEATURE_BYTES)
                .map_err(|_| error("PROJECT_INVALID", "the feature file cannot be read"))
                .and_then(|bytes| {
                    String::from_utf8(bytes)
                        .map_err(|_| error("PROJECT_INVALID", "the feature file is not UTF-8"))
                })
                .and_then(|source| {
                    gherkin_runner::inspect_source(source, project.steps.as_deref(), &tags)
                });
            match inspected {
                Ok(found) => {
                    scenarios += found.scenarios;
                    secrets.extend(found.secrets);
                    problems.extend(found.problems.into_iter().map(|(line, code, message)| {
                        json!({"code": code, "location": format!("{at}:{line}"), "message": inert(&message)})
                    }));
                }
                Err(failure) => problems.push(json!({
                    "code": failure.code, "location": at, "message": inert(&failure.message),
                })),
            }
        }
        suites.push(json!({
            "id": suite.id,
            "features": suite.features.iter().map(|f| relative(f)).collect::<Vec<_>>(),
            "scenarios": scenarios,
            "tags": suite.tags.iter().map(|tag| inert(tag)).collect::<Vec<_>>(),
        }));
    }
    let missing: Vec<&String> = secrets
        .iter()
        .filter(|name| std::env::var_os(format!("NAUTAZ_SECRET_{name}")).is_none())
        .collect();
    out["missing"] = json!(false);
    out["valid"] = json!(problems.is_empty());
    out["problemsTruncated"] = json!(problems.len() > 100);
    problems.truncate(100);
    out["problems"] = json!(problems);
    out["project"] = json!(project.name);
    out["baseUrl"] = json!(
        project
            .base_url
            .as_deref()
            .map(|url| inert(&nautaz_protocol::redact_url(url)))
    );
    out["suites"] = json!(suites);
    out["viewports"] = project
        .viewports
        .iter()
        .map(|v| json!({"id": v.id, "width": v.width, "height": v.height}))
        .collect();
    if !project.engines.is_empty() {
        out["engine"] = json!(project.engines[0]);
        out["engines"] = json!(project.engines);
    }
    out["cells"] = json!(gherkin_project::matrix(&project).len());
    out["secrets"] = json!({"needed": secrets, "missing": missing});
    out
}

pub fn list(registry: &Registry) -> Value {
    let mut entries = registry.entries();
    entries.sort_by(|a, b| {
        b.last_used_at
            .cmp(&a.last_used_at)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    json!({
        "projects": entries.iter().map(inspect).collect::<Vec<_>>(),
        "problem": registry.problem().map(error_json),
        "file": registry.path.display().to_string(),
    })
}

/// A profile with one example feature, or with the features the folder already has.
/// Nothing that exists is changed.
pub fn init(
    registry: &Path,
    folder: &Path,
    name: Option<&str>,
    base_url: Option<&str>,
) -> Result<Value, CommandError> {
    let folder = std::fs::canonicalize(folder)
        .ok()
        .filter(|folder| folder.is_dir())
        .ok_or_else(|| {
            error(
                "PROJECT_NOT_FOUND",
                format!("{} is not a folder", folder.display()),
            )
        })?;
    let profile = folder.join(PROFILE_FILE);
    let exists = |path: &Path| {
        error(
            "PROJECT_EXISTS",
            format!("{} already exists and was not changed", path.display()),
        )
    };
    if profile.symlink_metadata().is_ok() {
        return Err(exists(&profile));
    }
    let failed = |path: &Path, e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            exists(path)
        } else {
            error("PROJECT_WRITE_FAILED", format!("{}: {e}", path.display()))
        }
    };
    let features = folder.join("features");
    if features
        .symlink_metadata()
        .is_ok_and(|metadata| !metadata.is_dir())
    {
        return Err(error(
            "PROJECT_WRITE_FAILED",
            format!("{} is not a folder", features.display()),
        ));
    }
    let mut existing: Vec<String> = std::fs::read_dir(&features)
        .into_iter()
        .flatten()
        .flatten()
        .take(10_000)
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(".feature"))
        .map(|name| format!("features/{name}"))
        .collect();
    existing.sort();
    let example = existing.is_empty().then(|| features.join("smoke.feature"));
    if existing.is_empty() {
        existing.push("features/smoke.feature".into());
    }
    let slug = gherkin_project::slug(name.unwrap_or(&folder_name(&profile)));
    let document = json!({
        "schema": PROJECT_SCHEMA,
        "name": slug,
        "baseUrl": base_url.unwrap_or("http://localhost:3000"),
        "suites": [{"id": "smoke", "features": existing}],
        "viewports": ["mobile", "desktop"],
        "artifactsDir": DEFAULT_ARTIFACTS_DIR,
        "evidence": "onFailure",
    });
    let mut text = serde_json::to_string_pretty(&document).unwrap_or_default();
    text.push('\n');
    let mut created = Vec::new();
    let mut made_folder = false;
    let written = (|| {
        if let Some(example) = &example {
            if !features.exists() {
                std::fs::create_dir(&features).map_err(|e| failed(&features, e))?;
                made_folder = true;
            }
            let mut file = create_new(example, 0o644).map_err(|e| failed(example, e))?;
            created.push(example.clone());
            file.write_all(EXAMPLE.as_bytes())
                .map_err(|e| failed(example, e))?;
        }
        let mut file = create_new(&profile, 0o644).map_err(|e| failed(&profile, e))?;
        created.push(profile.clone());
        file.write_all(text.as_bytes())
            .map_err(|e| failed(&profile, e))?;
        // What was written is read back by the same reader as any profile.
        gherkin_project::parse_project(&text, &folder)
    })();
    if let Err(failure) = written {
        for path in &created {
            let _ = std::fs::remove_file(path);
        }
        if made_folder {
            let _ = std::fs::remove_dir(&features);
        }
        return Err(failure);
    }
    let mut out = add(
        registry,
        &profile,
        Some(name.unwrap_or(&folder_name(&profile))),
    )?;
    out["created"] = created
        .iter()
        .map(|path| json!(path.display().to_string()))
        .collect();
    Ok(out)
}

const EXAMPLE: &str = "\
Feature: Home page

  Scenario: The home page opens
    Given the fixture app at \"/\"
    Then there are no unexpected JavaScript errors
";

// ---------------------------------------------------------------------------------------
// Running one.

/// Everything that can be known to be missing before a run, in the order to fix it.
/// Nothing is written and no space is opened.
fn preflight(entry: &Entry, socket: &Path) -> Result<Project, CommandError> {
    let inspected = inspect(entry);
    if inspected["missing"] == true {
        read_profile(&entry.profile)?;
    }
    if inspected["valid"] != true {
        let first = &inspected["problems"][0];
        let at = first["location"].as_str().map(|at| format!("{at}: "));
        return Err(error(
            "PROJECT_INVALID",
            format!(
                "{}{}",
                at.unwrap_or_default(),
                first["message"]
                    .as_str()
                    .unwrap_or("the profile has mistakes")
            ),
        )
        .with_details(json!({"problems": inspected["problems"]})));
    }
    let capabilities = crate::client::daemon_call(socket, "capabilities", &Value::Null, "project")?;
    // Spec 056 (M03): every engine of the profile, before the first cell runs.
    let project = load(entry)?;
    let needs = |engine: EngineName| {
        error(
            nautaz_protocol::ENGINE_NOT_INSTALLED,
            format!(
                "this project needs {}, which is not installed; {}",
                engine.title(),
                nautaz_protocol::how_to_install(engine)
            ),
        )
        .with_details(json!({
            "engine": engine,
            "suggestedCommand": nautaz_protocol::install_command(engine),
        }))
    };
    if crate::client::says_no_engine(&capabilities) {
        return Err(needs(project.engines.first().copied().unwrap_or(ENGINE)));
    }
    let installed = capabilities["engines"].as_array();
    let is_installed = |engine: &&EngineName| {
        installed.is_some_and(|all| all.iter().any(|it| it["name"] == engine.as_str()))
    };
    if let Some(missing) = project.engines.iter().find(|engine| !is_installed(engine)) {
        return Err(needs(*missing));
    }
    if let Some(names) = inspected["secrets"]["missing"]
        .as_array()
        .filter(|names| !names.is_empty())
    {
        let shown: Vec<String> = names
            .iter()
            .filter_map(Value::as_str)
            .map(|name| format!("NAUTAZ_SECRET_{name}"))
            .collect();
        return Err(error(
            "PROJECT_SECRETS_MISSING",
            format!(
                "the project needs secrets that are not set; start Nautaz again with these variables: {}",
                shown.join(", ")
            ),
        )
        .with_details(json!({"missing": names})));
    }
    Ok(project)
}

struct RunArgs {
    project: String,
    socket: PathBuf,
    events: bool,
    allow_credentials: bool,
}

/// Runs a registered project like `nautaz gherkin --project`, once it has all it needs.
/// `--events` prints one JSON line per step of the run (what the window reads).
fn run_project(registry: &Path, args: &RunArgs) -> i32 {
    gherkin_runner::tag_session();
    let say = |event: Value| {
        if args.events {
            // One write: cells end at the same time.
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{event}").and_then(|()| out.flush());
        }
    };
    let loaded = Registry::load(registry);
    let prepared = match loaded.problem() {
        Some(problem) => Err(problem.clone()),
        None => find(&loaded.entries(), &args.project),
    }
    .and_then(|entry| preflight(&entry, &args.socket).map(|project| (entry, project)));
    let refuse = |failure: CommandError| {
        if args.events {
            say(json!({"event": "refused", "error": error_json(&failure)}));
        } else {
            println!("{}", json!({"ok": false, "error": error_json(&failure)}));
        }
        match failure.code.as_str() {
            "ENGINE_NOT_INSTALLED" | "SOCKET_CONNECT" => EXIT_INFRASTRUCTURE,
            _ => EXIT_USAGE,
        }
    };
    let (entry, project) = match prepared {
        Ok(prepared) => prepared,
        Err(failure) => return refuse(failure),
    };
    // Only a convenience: a list that cannot be written does not stop the run.
    if let Err(problem) = touch(registry, &entry.id, now_ms()) {
        eprintln!("{}: {}", problem.code, problem.message);
    }
    let options = GherkinOptions {
        mode: GherkinMode::Run,
        socket: args.socket.clone(),
        feature: PathBuf::new(),
        base_url: None,
        secrets: Vec::new(),
        allow_console_errors: Vec::new(),
        tags: Vec::new(),
        json_report: None,
        junit_report: None,
        messages: None,
        connect_timeout: None,
        steps: None,
        step_timeout_ms: project.step_timeout_ms,
        ctrf_report: None,
        retries: 0,
        evidence: false,
        report_locale: None,
        project: Some(entry.profile.clone()),
        viewport: None,
        artifacts_dir: None,
        allow_credentials: args.allow_credentials,
        ci: false,
        engine: None,
    };
    let outcome = gherkin_project::execute(&options, &project, &|event| {
        say(match event {
            RunEvent::Started { run_id, dir, cells } => json!({
                "event": "started", "runId": run_id, "dir": dir.display().to_string(), "cells": cells,
            }),
            RunEvent::CellStarted { cell } => json!({"event": "cellStarted", "cell": cell}),
            RunEvent::CellFinished { cell, exit } => {
                json!({"event": "cellFinished", "cell": cell, "exit": exit})
            }
        });
    });
    let summary = match outcome {
        Ok(summary) => summary,
        Err(failure) => return refuse(failure),
    };
    let run_id = summary["runId"].as_str().unwrap_or_default();
    let found = crate::reports::list(
        &[crate::reports::Source::project(&entry)],
        &crate::reports::Filter::default(),
    );
    let report = found["reports"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|report| report["name"] == run_id)
        .cloned()
        .unwrap_or_default();
    let exit = summary["exit"]
        .as_i64()
        .map_or(EXIT_USAGE, |exit| exit as i32);
    let result = json!({
        "runId": run_id,
        "report": report["id"],
        "result": report["result"],
        "exit": exit,
        "dir": summary["dir"],
        "tests": report["tests"],
    });
    if args.events {
        say(json!({"event": "finished", "result": result}));
    } else {
        println!("{}", json!({"ok": true, "result": result}));
    }
    exit
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

// ---------------------------------------------------------------------------------------
// CLI.

const USAGE: &str = "nautaz projects list | add <folder|profile> [--name NAME] | \
init <folder> [--name NAME] [--base-url URL] | validate <project|path> | remove <project> | \
run <project> [--socket S] [--connect-timeout SECS] [--allow-credentials] [--events]";

fn usage() -> CommandError {
    error("INVALID_ARGUMENT", USAGE)
}

/// One positional argument and the options a command knows.
struct Parsed {
    target: Option<String>,
    options: Vec<(String, String)>,
    switches: Vec<String>,
}

impl Parsed {
    fn new(args: &[String], options: &[&str], switches: &[&str]) -> Result<Self, CommandError> {
        let mut parsed = Self {
            target: None,
            options: Vec::new(),
            switches: Vec::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
                _ => (arg.as_str(), None),
            };
            if switches.contains(&name) && inline.is_none() {
                parsed.switches.push(name.into());
            } else if options.contains(&name) {
                let value = inline.or_else(|| args.next().cloned()).ok_or_else(usage)?;
                parsed.options.push((name.into(), value));
            } else if !name.starts_with("--") && parsed.target.is_none() {
                parsed.target = Some(arg.clone());
            } else {
                return Err(usage());
            }
        }
        Ok(parsed)
    }

    fn target(&self) -> Result<&str, CommandError> {
        self.target.as_deref().ok_or_else(usage)
    }

    fn option(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .rev()
            .find(|(option, _)| option == name)
            .map(|(_, value)| value.as_str())
    }
}

/// One project by id, name or path; a path does not have to be registered.
fn validate(registry: &Path, wanted: &str) -> Result<Value, CommandError> {
    let entries = Registry::load(registry).entries();
    let entry = match find(&entries, wanted) {
        Ok(entry) => entry,
        Err(unknown) if unknown.code == "PROJECT_NOT_FOUND" && Path::new(wanted).exists() => {
            let profile = find_profile(Path::new(wanted))?;
            Entry {
                id: entry_id(&profile.to_string_lossy()),
                name: folder_name(&profile),
                last_used_at: None,
                profile,
            }
        }
        Err(failure) => return Err(failure),
    };
    Ok(inspect(&entry))
}

fn execute(args: &[String]) -> Result<Value, CommandError> {
    let registry = current_path()?;
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("list") if rest.is_empty() => Ok(list(&Registry::load(&registry))),
        Some("add") => {
            let parsed = Parsed::new(rest, &["--name"], &[])?;
            add(
                &registry,
                Path::new(parsed.target()?),
                parsed.option("--name"),
            )
        }
        Some("init") => {
            let parsed = Parsed::new(rest, &["--name", "--base-url"], &[])?;
            init(
                &registry,
                Path::new(parsed.target()?),
                parsed.option("--name"),
                parsed.option("--base-url"),
            )
        }
        Some("validate") => validate(&registry, Parsed::new(rest, &[], &[])?.target()?),
        Some("remove") => remove(&registry, Parsed::new(rest, &[], &[])?.target()?),
        _ => Err(usage()),
    }
}

fn parse_run(args: &[String]) -> Result<RunArgs, CommandError> {
    let parsed = Parsed::new(
        args,
        &["--socket", "--connect-timeout"],
        &["--events", "--allow-credentials"],
    )?;
    let timeout = parsed
        .option("--connect-timeout")
        .map(|raw| raw.parse().map(Duration::from_secs).map_err(|_| usage()))
        .transpose()?;
    crate::client::set_connect_timeout(crate::client::effective_connect_timeout(timeout)?);
    Ok(RunArgs {
        project: parsed.target()?.to_string(),
        socket: match parsed.option("--socket") {
            Some(socket) => PathBuf::from(socket),
            None => crate::client::default_socket_path()?,
        },
        events: parsed.switches.iter().any(|s| s == "--events"),
        allow_credentials: parsed.switches.iter().any(|s| s == "--allow-credentials"),
    })
}

/// `nautaz projects …`: one JSON line. Exit 0, 1 (it could not be done) or 2 (usage);
/// `validate` says 1 for a project with mistakes and `run` ends like `nautaz gherkin`.
pub fn run(args: &[String]) -> i32 {
    if args.first().map(String::as_str) == Some("run") {
        return match current_path().and_then(|path| Ok((path, parse_run(&args[1..])?))) {
            Ok((registry, args)) => run_project(&registry, &args),
            Err(failure) => {
                answer(Err(failure));
                EXIT_USAGE
            }
        };
    }
    let outcome = execute(args);
    let invalid = matches!(&outcome, Ok(result) if result["valid"] == false);
    let code = answer(outcome);
    if invalid && args.first().map(String::as_str) == Some("validate") {
        1
    } else {
        code
    }
}

/// The window's calls, on this user's list.
pub fn call(args: &[String]) -> Value {
    body(execute(args))
}

pub fn body(outcome: Result<Value, CommandError>) -> Value {
    match outcome {
        Ok(result) => json!({"ok": true, "result": result}),
        Err(failure) => json!({"ok": false, "error": error_json(&failure)}),
    }
}

/// Folder of a registered project, for the system's file manager.
pub fn folder(wanted: &str) -> Result<PathBuf, CommandError> {
    let entry = find(&load_current()?.entries(), wanted)?;
    if entry.folder().is_dir() {
        Ok(entry.folder().to_path_buf())
    } else {
        Err(error(
            "PROJECT_MISSING",
            format!("{} is no longer there", entry.folder().display()),
        ))
    }
}

#[cfg(test)]
#[path = "projects_tests.rs"]
mod tests;
