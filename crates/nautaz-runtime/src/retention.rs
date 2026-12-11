//! F47: disk quotas and opt-in retention for the artifacts directory.
//!
//! Layout owned by the engine (`NAUTAZ_ARTIFACTS`, default `./artifacts`):
//! - `<artifacts>/*.png`: screenshots (one unit per file);
//! - `<artifacts>/pdf/*.pdf`: spec 008 PDF exports (one unit per file);
//! - `<artifacts>/recordings/<stem>.{webm,json}`: one unit per stem (video + sidecar);
//! - `<artifacts>/evidence/<session>/`: one unit per exported bundle (never split);
//! - `<screenshots>/diffs/<uuid>-{actual,diff}.png`: spec 029, one unit per failed visual
//!   assertion (`expect kind:"screenshot"`), counted as screenshots.
//! - `<artifacts>/har/*.har` and `<artifacts>/traces/*.json`: spec 032 `har` exports and
//!   `trace` files (one unit per file, own quotas).
//! - `<artifacts>/heap/<uuid>.heapsnapshot`: spec 051 heap snapshots (one unit per file,
//!   own quota).
//!
//! Visual references (`<screenshots>/baselines/` or the configured baselines folder) are
//! never measured or pruned: they are the user's, versioned with the project
//! ([`Layout::protected`]).
//!
//! `downloads/` and `uploads/` are never measured or pruned here: downloads have
//! their own per-space quota (F35) and uploads are user inputs.
//!
//! The decisions (`check_quota`, `plan_prune`) are pure and unit tested; `scan`
//! and `apply_prune` are the only filesystem code. Symlinks are never followed.

use nautaz_protocol::CommandError;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const ENV_ARTIFACTS: &str = "NAUTAZ_ARTIFACTS";
pub const ENV_QUOTA_ARTIFACTS: &str = "NAUTAZ_QUOTA_ARTIFACTS_BYTES";
pub const ENV_QUOTA_RECORDINGS: &str = "NAUTAZ_QUOTA_RECORDINGS_BYTES";
pub const ENV_QUOTA_EVIDENCE: &str = "NAUTAZ_QUOTA_EVIDENCE_BYTES";
pub const ENV_QUOTA_HAR: &str = "NAUTAZ_QUOTA_HAR_BYTES";
pub const ENV_QUOTA_TRACES: &str = "NAUTAZ_QUOTA_TRACES_BYTES";
pub const ENV_QUOTA_HEAP: &str = "NAUTAZ_QUOTA_HEAP_BYTES";

/// Spec 019: room for one maximum-length recording (4 GiB) plus other artifacts.
pub const DEFAULT_QUOTA_ARTIFACTS: u64 = 6 * 1024 * 1024 * 1024;
pub const DEFAULT_QUOTA_RECORDINGS: u64 = 4 * 1024 * 1024 * 1024;
pub const DEFAULT_QUOTA_EVIDENCE: u64 = 512 * 1024 * 1024;
/// Spec 029: failed visual comparisons, under the screenshots folder.
pub const DIFFS_SUBDIR: &str = "diffs";
/// Spec 023/029: default visual references folder, under the screenshots folder.
pub const DEFAULT_BASELINES_SUBDIR: &str = "baselines";
/// Spec 032: HAR files carry no bodies; 256 MiB is thousands of exports.
pub const DEFAULT_QUOTA_HAR: u64 = 256 * 1024 * 1024;
/// Spec 032: room for five maximum-size (200 MiB) traces.
pub const DEFAULT_QUOTA_TRACES: u64 = 1024 * 1024 * 1024;
/// Spec 051: room for four maximum-size (512 MiB) heap snapshots.
pub const DEFAULT_QUOTA_HEAP: u64 = 2 * 1024 * 1024 * 1024;
/// Units modified this recently are never pruned: they may still be written.
pub const IN_USE_GUARD: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Screenshots,
    Recordings,
    Evidence,
    /// Spec 008 `pdf` exports; like screenshots, only the global artifacts quota applies.
    Pdf,
    /// Spec 032: `har` exports (own quota).
    Har,
    /// Spec 032: `trace stop` files (own quota).
    Traces,
    /// Spec 051: `heap snapshot` files (own quota).
    Heap,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Screenshots => "screenshots",
            Self::Recordings => "recordings",
            Self::Evidence => "evidence",
            Self::Pdf => "pdf",
            Self::Har => "har",
            Self::Traces => "traces",
            Self::Heap => "heap",
        }
    }

    pub const ALL: [Category; 7] = [
        Category::Screenshots,
        Category::Recordings,
        Category::Evidence,
        Category::Pdf,
        Category::Har,
        Category::Traces,
        Category::Heap,
    ];

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.as_str() == value)
    }
}

/// One prunable unit: a screenshot, a recording stem or an evidence bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub category: Category,
    /// Files that belong to the unit (a bundle directory is listed as its root).
    pub paths: Vec<PathBuf>,
    pub bytes: u64,
    /// Newest modification time among its files.
    pub modified: SystemTime,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub screenshots: u64,
    pub recordings: u64,
    pub evidence: u64,
    pub pdf: u64,
    pub har: u64,
    pub traces: u64,
    pub heap: u64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.screenshots
            + self.recordings
            + self.evidence
            + self.pdf
            + self.har
            + self.traces
            + self.heap
    }

    pub fn of(units: &[Unit]) -> Self {
        let mut usage = Self::default();
        for unit in units {
            match unit.category {
                Category::Screenshots => usage.screenshots += unit.bytes,
                Category::Recordings => usage.recordings += unit.bytes,
                Category::Evidence => usage.evidence += unit.bytes,
                Category::Pdf => usage.pdf += unit.bytes,
                Category::Har => usage.har += unit.bytes,
                Category::Traces => usage.traces += unit.bytes,
                Category::Heap => usage.heap += unit.bytes,
            }
        }
        usage
    }

    pub fn to_json(&self) -> Value {
        json!({
            "screenshots": self.screenshots,
            "recordings": self.recordings,
            "evidence": self.evidence,
            "pdf": self.pdf,
            "har": self.har,
            "traces": self.traces,
            "heap": self.heap,
            "total": self.total(),
        })
    }
}

/// Disk quotas; `0` disables one limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaPolicy {
    pub artifacts: u64,
    pub recordings: u64,
    pub evidence: u64,
    pub har: u64,
    pub traces: u64,
    /// Spec 051 (`NAUTAZ_QUOTA_HEAP_BYTES`, read by [`QuotaPolicy::with_heap_env`]).
    pub heap: u64,
}

impl Default for QuotaPolicy {
    fn default() -> Self {
        Self {
            artifacts: DEFAULT_QUOTA_ARTIFACTS,
            recordings: DEFAULT_QUOTA_RECORDINGS,
            evidence: DEFAULT_QUOTA_EVIDENCE,
            har: DEFAULT_QUOTA_HAR,
            traces: DEFAULT_QUOTA_TRACES,
            heap: DEFAULT_QUOTA_HEAP,
        }
    }
}

impl QuotaPolicy {
    /// Reads the env overrides; an invalid value is an explicit error.
    pub fn from_env_values(
        artifacts: Option<&str>,
        recordings: Option<&str>,
        evidence: Option<&str>,
        har: Option<&str>,
        traces: Option<&str>,
    ) -> Result<Self, String> {
        fn parse(name: &str, value: Option<&str>, default: u64) -> Result<u64, String> {
            match value.map(str::trim) {
                None | Some("") => Ok(default),
                Some(raw) => raw.parse::<u64>().map_err(|_| {
                    format!("INVALID_ARGUMENT: {name}={raw:?} must be a byte count (0 = unlimited)")
                }),
            }
        }
        Ok(Self {
            artifacts: parse(ENV_QUOTA_ARTIFACTS, artifacts, DEFAULT_QUOTA_ARTIFACTS)?,
            recordings: parse(ENV_QUOTA_RECORDINGS, recordings, DEFAULT_QUOTA_RECORDINGS)?,
            evidence: parse(ENV_QUOTA_EVIDENCE, evidence, DEFAULT_QUOTA_EVIDENCE)?,
            har: parse(ENV_QUOTA_HAR, har, DEFAULT_QUOTA_HAR)?,
            traces: parse(ENV_QUOTA_TRACES, traces, DEFAULT_QUOTA_TRACES)?,
            heap: DEFAULT_QUOTA_HEAP,
        })
    }

    /// Spec 051: the heap snapshot quota from `NAUTAZ_QUOTA_HEAP_BYTES` (absent = default).
    pub fn with_heap_env(mut self, heap: Option<&str>) -> Result<Self, String> {
        self.heap = match heap.map(str::trim) {
            None | Some("") => DEFAULT_QUOTA_HEAP,
            Some(raw) => raw.parse::<u64>().map_err(|_| {
                format!(
                    "INVALID_ARGUMENT: {ENV_QUOTA_HEAP}={raw:?} must be a byte count (0 = unlimited)"
                )
            })?,
        };
        Ok(self)
    }

    pub fn from_env() -> Result<Self, String> {
        let read = |name: &str| std::env::var(name).ok();
        Self::from_env_values(
            read(ENV_QUOTA_ARTIFACTS).as_deref(),
            read(ENV_QUOTA_RECORDINGS).as_deref(),
            read(ENV_QUOTA_EVIDENCE).as_deref(),
            read(ENV_QUOTA_HAR).as_deref(),
            read(ENV_QUOTA_TRACES).as_deref(),
        )?
        .with_heap_env(read(ENV_QUOTA_HEAP).as_deref())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "artifactsBytes": self.artifacts,
            "recordingsBytes": self.recordings,
            "evidenceBytes": self.evidence,
            "harBytes": self.har,
            "tracesBytes": self.traces,
            "heapBytes": self.heap,
            "unlimitedValue": 0,
        })
    }
}

/// Decide whether a write of `category` may start. `reserve` is the size the write
/// may reach (a recording's `maxBytes`); `0` means "unknown, check current usage".
/// A single write can overshoot by at most its own size; recordings reserve up front.
pub fn check_quota(
    policy: &QuotaPolicy,
    usage: &Usage,
    category: Category,
    reserve: u64,
) -> Result<(), CommandError> {
    let category_usage = match category {
        Category::Screenshots | Category::Pdf => None,
        Category::Recordings => Some((usage.recordings, policy.recordings)),
        Category::Evidence => Some((usage.evidence, policy.evidence)),
        Category::Har => Some((usage.har, policy.har)),
        Category::Traces => Some((usage.traces, policy.traces)),
        Category::Heap => Some((usage.heap, policy.heap)),
    };
    // Without a reservation the write is refused once usage reached the limit;
    // with one, it is refused when the reservation would overflow it.
    let exceeds = |used: u64, limit: u64| {
        limit != 0
            && if reserve == 0 {
                used >= limit
            } else {
                used.saturating_add(reserve) > limit
            }
    };
    let violated = if exceeds(usage.total(), policy.artifacts) {
        Some(("artifacts", usage.total(), policy.artifacts))
    } else {
        category_usage
            .filter(|(used, limit)| exceeds(*used, *limit))
            .map(|(used, limit)| (category.as_str(), used, limit))
    };
    let Some((scope, used, limit)) = violated else {
        return Ok(());
    };
    Err(CommandError::new(
        "QUOTA_EXCEEDED",
        format!(
            "{scope} quota exceeded: {used} bytes used, {reserve} reserved, limit {limit}; prune with `nautaz artifacts prune`"
        ),
    )
    .with_details(json!({
        "scope": scope,
        "category": category.as_str(),
        "usedBytes": used,
        "reserveBytes": reserve,
        "limitBytes": limit,
    })))
}

/// Spec 019: size budget of a `record start`. An explicit `maxBytes` is reserved strictly
/// (`QUOTA_EXCEEDED` when it does not fit). Without one, the default size is lowered to
/// what is left of the artifacts and recordings quotas (`Some(bytes)`; `None` = keep the
/// default) and only refused when less than the minimum recording size is left.
pub fn record_budget(
    policy: &QuotaPolicy,
    usage: &Usage,
    explicit: Option<u64>,
) -> Result<Option<u64>, CommandError> {
    use nautaz_protocol::{DEFAULT_RECORD_MAX_BYTES, MIN_RECORD_BYTES};
    if let Some(bytes) = explicit {
        check_quota(policy, usage, Category::Recordings, bytes)?;
        return Ok(None);
    }
    let left = |used: u64, limit: u64| (limit != 0).then(|| limit.saturating_sub(used));
    let remaining = [
        left(usage.total(), policy.artifacts),
        left(usage.recordings, policy.recordings),
    ]
    .into_iter()
    .flatten()
    .min();
    match remaining {
        Some(left) if left < MIN_RECORD_BYTES => {
            check_quota(policy, usage, Category::Recordings, MIN_RECORD_BYTES)?;
            Ok(None)
        }
        Some(left) if left < DEFAULT_RECORD_MAX_BYTES => Ok(Some(left)),
        _ => Ok(None),
    }
}

/// Opt-in retention: prune units older than `max_age`, then the oldest until the
/// total fits `max_bytes`. Units newer than `in_use_guard` are always kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionPolicy {
    pub max_age: Option<Duration>,
    pub max_bytes: Option<u64>,
    pub in_use_guard: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrunePlan {
    pub delete: Vec<Unit>,
    pub keep: Vec<Unit>,
    /// Units that `max_bytes` wanted gone but the in-use guard protected.
    pub protected: usize,
}

impl PrunePlan {
    pub fn freed_bytes(&self) -> u64 {
        self.delete.iter().map(|unit| unit.bytes).sum()
    }
    pub fn kept_bytes(&self) -> u64 {
        self.keep.iter().map(|unit| unit.bytes).sum()
    }
}

pub fn plan_prune(units: Vec<Unit>, now: SystemTime, policy: &RetentionPolicy) -> PrunePlan {
    let age = |unit: &Unit| now.duration_since(unit.modified).unwrap_or(Duration::ZERO);
    let mut units = units;
    // Oldest first; ties broken by path for determinism.
    units.sort_by(|a, b| {
        a.modified
            .cmp(&b.modified)
            .then_with(|| a.paths.cmp(&b.paths))
    });
    let mut delete = Vec::new();
    let mut keep = Vec::new();
    for unit in units {
        let guarded = age(&unit) < policy.in_use_guard;
        let expired = policy.max_age.map(|max| age(&unit) > max).unwrap_or(false);
        if expired && !guarded {
            delete.push(unit);
        } else {
            keep.push(unit);
        }
    }
    let mut protected = 0;
    if let Some(max_bytes) = policy.max_bytes {
        let mut total: u64 = keep.iter().map(|unit| unit.bytes).sum();
        let mut remaining = Vec::new();
        for unit in keep {
            if total > max_bytes {
                if age(&unit) < policy.in_use_guard {
                    protected += 1;
                    remaining.push(unit);
                } else {
                    total -= unit.bytes;
                    delete.push(unit);
                }
            } else {
                remaining.push(unit);
            }
        }
        keep = remaining;
    }
    PrunePlan {
        delete,
        keep,
        protected,
    }
}

/// Set by the bundle launcher (`bin/nautaz`): this process runs from an installed bundle.
pub const ENV_LAUNCHER_LIB: &str = "NAUTAZ_LAUNCHER_LIB";

/// Default artifacts directory, shared by the engine, the daemon and `nautaz artifacts`:
///
/// 1. `NAUTAZ_ARTIFACTS` when set and non-empty;
/// 2. `./artifacts` for a source build run straight from Cargo's `target/` (not through
///    the bundle launcher), so dev runs and the E2E scripts keep their layout;
/// 3. otherwise `$XDG_DATA_HOME/nautaz/artifacts` (absolute only, as the XDG spec says),
///    else `$HOME/.local/share/nautaz/artifacts`, else `./artifacts`.
pub fn resolve_artifacts_dir(
    env_artifacts: Option<&std::ffi::OsStr>,
    launcher: bool,
    exe: Option<&Path>,
    xdg_data_home: Option<&Path>,
    home: Option<&Path>,
) -> PathBuf {
    if let Some(dir) = env_artifacts.filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    if !launcher && exe.is_some_and(is_cargo_target_binary) {
        return PathBuf::from("artifacts");
    }
    let data = xdg_data_home
        .filter(|dir| dir.is_absolute())
        .map(Path::to_path_buf)
        .or_else(|| {
            home.filter(|dir| dir.is_absolute())
                .map(|home| home.join(".local").join("share"))
        });
    match data {
        Some(data) => data.join("nautaz").join("artifacts"),
        None => PathBuf::from("artifacts"),
    }
}

/// `target/<profile>/nautaz`, `target/<triple>/<profile>/nautaz` or a test binary in
/// `target/<profile>/deps`.
fn is_cargo_target_binary(exe: &Path) -> bool {
    exe.ancestors()
        .skip(1)
        .take(3)
        .any(|dir| dir.file_name().is_some_and(|name| name == "target"))
}

/// [`resolve_artifacts_dir`] for this process, made absolute against the cwd.
pub fn artifacts_dir() -> PathBuf {
    let exe = std::env::current_exe().ok();
    // Spec 034: Windows has no XDG dirs or HOME; %LOCALAPPDATA% plays XDG_DATA_HOME's role.
    let xdg = std::env::var_os("XDG_DATA_HOME")
        .or_else(|| {
            cfg!(windows)
                .then(|| std::env::var_os("LOCALAPPDATA"))
                .flatten()
        })
        .map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let dir = resolve_artifacts_dir(
        std::env::var_os(ENV_ARTIFACTS).as_deref(),
        std::env::var_os(ENV_LAUNCHER_LIB).is_some_and(|value| !value.is_empty()),
        exe.as_deref(),
        xdg.as_deref(),
        home.as_deref(),
    );
    std::path::absolute(&dir).unwrap_or(dir)
}

/// Create `dir` (and missing parents) private to the user: 0700 on Unix. An existing
/// directory keeps its mode.
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

fn file_meta(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    Some((
        meta.len(),
        meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
    ))
}

fn dir_unit(path: &Path) -> (u64, SystemTime) {
    let mut bytes = 0;
    let mut newest = SystemTime::UNIX_EPOCH;
    let mut stack = vec![path.to_path_buf()];
    let mut visited = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > 100_000 {
                return (bytes, newest);
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push(entry.path());
            } else if let Some((len, modified)) =
                kind.is_file().then(|| file_meta(&entry.path())).flatten()
            {
                bytes += len;
                newest = newest.max(modified);
            }
        }
    }
    (bytes, newest)
}

/// Where each category lives. The preconfigured layout ([`Layout::under`]) keeps every
/// category under one artifacts base; spec 019 lets each one move to its own folder.
/// A *strict* folder (one the user chose: flag, env or saved setting) may hold other
/// files, so only Nautaz's own names (`<uuid>.png`, `<uuid>.webm`...) are units there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub dirs: Vec<(Category, PathBuf, bool)>,
    /// Spec 029: folders whose files are never units, whatever category folder they are
    /// in (the visual references).
    pub protected: Vec<PathBuf>,
}

impl Layout {
    /// `<root>/*.png` (+ `<root>/diffs`), `<root>/pdf`, `<root>/recordings`,
    /// `<root>/evidence`, not strict; `<root>/baselines` protected.
    pub fn under(root: &Path) -> Self {
        Self {
            dirs: vec![
                (Category::Screenshots, root.to_path_buf(), false),
                (Category::Pdf, root.join("pdf"), false),
                (Category::Recordings, root.join("recordings"), false),
                (Category::Evidence, root.join("evidence"), false),
                (Category::Har, root.join("har"), false),
                (Category::Traces, root.join("traces"), false),
                (Category::Heap, root.join("heap"), false),
            ],
            protected: vec![root.join(DEFAULT_BASELINES_SUBDIR)],
        }
    }

    pub fn dir(&self, category: Category) -> Option<&Path> {
        self.dirs
            .iter()
            .find(|(c, _, _)| *c == category)
            .map(|(_, dir, _)| dir.as_path())
    }
}

/// `true` for a Nautaz-generated name: a UUID (`8-4-4-4-12` hex) before the first dot.
pub fn is_nautaz_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    stem.len() == 36 && uuid::Uuid::parse_str(stem).is_ok()
}

fn has_extension(path: &Path, wanted: &[&str]) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| wanted.iter().any(|w| ext.eq_ignore_ascii_case(w)))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// List the prunable units under `root` (preconfigured layout). A missing directory is
/// empty.
pub fn scan(root: &Path) -> Vec<Unit> {
    scan_layout(&Layout::under(root))
}

/// List the prunable units of every category of `layout`. A path is counted once even
/// when two categories share a folder.
pub fn scan_layout(layout: &Layout) -> Vec<Unit> {
    let mut units = Vec::new();
    for (category, dir, strict) in &layout.dirs {
        match category {
            Category::Screenshots => {
                scan_files(dir, *strict, &["png"], *category, &mut units);
                scan_diffs(&dir.join(DIFFS_SUBDIR), &mut units);
            }
            Category::Pdf => scan_files(dir, *strict, &["pdf"], *category, &mut units),
            Category::Recordings => scan_recordings(dir, *strict, &mut units),
            Category::Evidence => scan_evidence(dir, *strict, &mut units),
            Category::Har => scan_files(dir, *strict, &["har"], *category, &mut units),
            Category::Traces => scan_files(dir, *strict, &["json"], *category, &mut units),
            Category::Heap => scan_files(dir, *strict, &["heapsnapshot"], *category, &mut units),
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    units.retain(|unit| unit.paths.iter().all(|path| seen.insert(path.clone())));
    units.retain(|unit| {
        unit.paths
            .iter()
            .all(|path| !layout.protected.iter().any(|dir| path.starts_with(dir)))
    });
    units
}

/// The comparison id of a diff file: `<uuid>-actual.png` / `<uuid>-diff.png`.
pub fn diff_file_id(name: &str) -> Option<&str> {
    let stem = name
        .strip_suffix("-actual.png")
        .or_else(|| name.strip_suffix("-diff.png"))?;
    (stem.len() == 36 && uuid::Uuid::parse_str(stem).is_ok()).then_some(stem)
}

/// Spec 029 R6: one unit per failed visual comparison (its actual and diff PNGs).
fn scan_diffs(dir: &Path, units: &mut Vec<Unit>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut comparisons: BTreeMap<String, Unit> = BTreeMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = file_name(&path);
        let Some(id) = diff_file_id(&name) else {
            continue;
        };
        let Some((bytes, modified)) = file_meta(&path) else {
            continue;
        };
        let unit = comparisons.entry(id.to_string()).or_insert_with(|| Unit {
            category: Category::Screenshots,
            paths: Vec::new(),
            bytes: 0,
            modified: SystemTime::UNIX_EPOCH,
        });
        unit.paths.push(path);
        unit.paths.sort();
        unit.bytes += bytes;
        unit.modified = unit.modified.max(modified);
    }
    units.extend(comparisons.into_values());
}

fn scan_files(
    dir: &Path,
    strict: bool,
    extensions: &[&str],
    category: Category,
    units: &mut Vec<Unit>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !has_extension(&path, extensions) || (strict && !is_nautaz_name(&file_name(&path))) {
            continue;
        }
        if let Some((bytes, modified)) = file_meta(&path) {
            units.push(Unit {
                category,
                paths: vec![path],
                bytes,
                modified,
            });
        }
    }
}

fn scan_recordings(dir: &Path, strict: bool, units: &mut Vec<Unit>) {
    let mut stems: BTreeMap<String, Unit> = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = file_name(&path);
        if strict
            && (!is_nautaz_name(&name) || !has_extension(&path, &["webm", "mp4", "json", "part"]))
        {
            continue;
        }
        let Some((bytes, modified)) = file_meta(&path) else {
            continue;
        };
        let stem = if strict {
            name.split('.').next().unwrap_or_default().to_string()
        } else {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_default()
        };
        let unit = stems.entry(stem).or_insert_with(|| Unit {
            category: Category::Recordings,
            paths: Vec::new(),
            bytes: 0,
            modified: SystemTime::UNIX_EPOCH,
        });
        unit.paths.push(path);
        unit.paths.sort();
        unit.bytes += bytes;
        unit.modified = unit.modified.max(modified);
    }
    units.extend(stems.into_values());
}

fn scan_evidence(dir: &Path, strict: bool, units: &mut Vec<Unit>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_dir() || (strict && !is_nautaz_name(&file_name(&entry.path()))) {
            continue;
        }
        let (bytes, modified) = dir_unit(&entry.path());
        units.push(Unit {
            category: Category::Evidence,
            paths: vec![entry.path()],
            bytes,
            modified,
        });
    }
}

/// Delete the planned units. Returns the paths that could not be removed.
pub fn apply_prune(plan: &PrunePlan) -> Vec<(PathBuf, String)> {
    let mut failures = Vec::new();
    for unit in &plan.delete {
        for path in &unit.paths {
            let result = match std::fs::symlink_metadata(path) {
                Ok(meta) if meta.file_type().is_dir() => std::fs::remove_dir_all(path),
                Ok(_) => std::fs::remove_file(path),
                Err(error) => Err(error),
            };
            if let Err(error) = result {
                failures.push((path.clone(), error.to_string()));
            }
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    #[test]
    fn artifacts_dir_env_then_dev_target_then_xdg_data() {
        use super::resolve_artifacts_dir as resolve;
        use std::ffi::OsStr;
        use std::path::Path;
        let dev = Path::new("/src/nautaz/target/debug/nautaz");
        let installed = Path::new("/opt/nautaz/lib/nautaz/nautaz");
        let xdg = Path::new("/home/a/.data");
        let home = Path::new("/home/a");
        // Explicit override always wins, even from the installed bundle.
        assert_eq!(
            resolve(
                Some(OsStr::new("/w/art")),
                true,
                Some(installed),
                Some(xdg),
                Some(home)
            ),
            Path::new("/w/art")
        );
        // Source builds straight from Cargo keep ./artifacts (E2E layout).
        assert_eq!(
            resolve(None, false, Some(dev), Some(xdg), Some(home)),
            Path::new("artifacts")
        );
        let cross = Path::new("/src/target/x86_64-unknown-linux-gnu/release/nautaz");
        assert_eq!(
            resolve(None, false, Some(cross), None, Some(home)),
            Path::new("artifacts")
        );
        let test_bin = Path::new("/src/target/debug/deps/nautaz-0123");
        assert_eq!(
            resolve(None, false, Some(test_bin), None, Some(home)),
            Path::new("artifacts")
        );
        // An empty NAUTAZ_ARTIFACTS is ignored.
        assert_eq!(
            resolve(Some(OsStr::new("")), false, Some(dev), None, None),
            Path::new("artifacts")
        );
        // XDG/HOME resolution uses Unix absolute paths ("/home/a" is relative on Windows).
        #[cfg(unix)]
        {
            // Installed bundle (launcher) or any other location: XDG data dir.
            assert_eq!(
                resolve(None, true, Some(dev), Some(xdg), Some(home)),
                Path::new("/home/a/.data/nautaz/artifacts")
            );
            assert_eq!(
                resolve(None, false, Some(installed), None, Some(home)),
                Path::new("/home/a/.local/share/nautaz/artifacts")
            );
            // Relative XDG_DATA_HOME is invalid per the XDG spec: fall back to HOME.
            assert_eq!(
                resolve(
                    None,
                    false,
                    Some(installed),
                    Some(Path::new("rel")),
                    Some(home)
                ),
                Path::new("/home/a/.local/share/nautaz/artifacts")
            );
            assert_eq!(
                resolve(None, false, Some(installed), None, None),
                Path::new("artifacts")
            );
            assert_eq!(
                resolve(None, false, None, None, Some(home)),
                Path::new("/home/a/.local/share/nautaz/artifacts")
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn private_artifact_dirs_are_0700() {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("nautaz-art-{}", uuid::Uuid::new_v4().simple()));
        let dir = root.join("nautaz").join("artifacts");
        super::create_private_dir(&dir).unwrap();
        for path in [&root.join("nautaz"), &dir] {
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn unit(category: Category, name: &str, bytes: u64, modified: u64) -> Unit {
        Unit {
            category,
            paths: vec![PathBuf::from(name)],
            bytes,
            modified: at(modified),
        }
    }

    #[test]
    fn f47_quota_policy_defaults_env_and_errors() {
        let policy = QuotaPolicy::from_env_values(None, None, None, None, None).unwrap();
        assert_eq!(policy, QuotaPolicy::default());
        // Spec 019: one maximum-length recording (4 GiB) fits the default quotas.
        assert_eq!(policy.artifacts, 6 * GIB);
        assert_eq!(policy.recordings, 4 * GIB);
        assert!(policy.recordings >= nautaz_protocol::MAX_RECORD_BYTES);
        let policy =
            QuotaPolicy::from_env_values(Some("100"), Some("0"), Some(" 7 "), None, None).unwrap();
        assert_eq!(
            (policy.artifacts, policy.recordings, policy.evidence),
            (100, 0, 7)
        );
        assert!(
            QuotaPolicy::from_env_values(Some("-1"), None, None, None, None)
                .unwrap_err()
                .starts_with("INVALID_ARGUMENT")
        );
    }

    #[test]
    fn s019_record_budget_clamps_the_default_size_to_the_quota_left() {
        use nautaz_protocol::{DEFAULT_RECORD_MAX_BYTES, MIN_RECORD_BYTES};
        let policy = QuotaPolicy {
            artifacts: 6 * GIB,
            recordings: 4 * GIB,
            evidence: 0,
            har: 0,
            traces: 0,
            heap: 0,
        };
        let usage = |recordings: u64, screenshots: u64| Usage {
            recordings,
            screenshots,
            ..Usage::default()
        };
        // Plenty left: the default stays.
        assert_eq!(record_budget(&policy, &usage(0, 0), None).unwrap(), None);
        // 3.5 GiB already recorded: the default size shrinks to the 0.5 GiB left.
        assert_eq!(
            record_budget(&policy, &usage(3 * GIB + GIB / 2, 0), None).unwrap(),
            Some(GIB / 2)
        );
        // The global artifacts quota counts too.
        assert_eq!(
            record_budget(&policy, &usage(0, 6 * GIB - 300 * 1024 * 1024), None).unwrap(),
            Some(300 * 1024 * 1024)
        );
        // Less than the minimum recording left: refused.
        let full = record_budget(&policy, &usage(4 * GIB - MIN_RECORD_BYTES + 1, 0), None);
        assert_eq!(full.unwrap_err().code, "QUOTA_EXCEEDED");
        // An explicit maxBytes keeps the strict reservation (never silently shrunk).
        assert_eq!(
            record_budget(&policy, &usage(0, 0), Some(DEFAULT_RECORD_MAX_BYTES)).unwrap(),
            None
        );
        let strict = record_budget(&policy, &usage(3 * GIB + GIB / 2, 0), Some(GIB));
        assert_eq!(strict.unwrap_err().code, "QUOTA_EXCEEDED");
        // Unlimited quotas never clamp.
        let unlimited = QuotaPolicy {
            artifacts: 0,
            recordings: 0,
            evidence: 0,
            har: 0,
            traces: 0,
            heap: 0,
        };
        assert_eq!(
            record_budget(&unlimited, &usage(100 * GIB, 0), None).unwrap(),
            None
        );
    }

    #[test]
    fn f47_quota_rejects_writes_at_or_over_the_limit() {
        let policy = QuotaPolicy {
            artifacts: 1000,
            recordings: 500,
            evidence: 300,
            har: 0,
            traces: 0,
            heap: 0,
        };
        let usage = Usage {
            screenshots: 100,
            recordings: 100,
            evidence: 100,
            pdf: 0,
            har: 0,
            traces: 0,
            heap: 0,
        };
        assert!(check_quota(&policy, &usage, Category::Screenshots, 0).is_ok());
        let full = Usage {
            screenshots: 800,
            ..usage
        };
        let error = check_quota(&policy, &full, Category::Screenshots, 0).unwrap_err();
        assert_eq!(error.code, "QUOTA_EXCEEDED");
        assert_eq!(error.details.as_ref().unwrap()["scope"], "artifacts");
        // Category quota on its own.
        let evidence_full = Usage {
            evidence: 300,
            ..usage
        };
        let error = check_quota(&policy, &evidence_full, Category::Evidence, 0).unwrap_err();
        assert_eq!(error.details.as_ref().unwrap()["scope"], "evidence");
        // Screenshots have no category quota; evidence usage does not block them.
        assert!(check_quota(&policy, &evidence_full, Category::Screenshots, 0).is_ok());
        // Spec 008: PDFs count towards the global quota and have no category quota.
        assert!(check_quota(&policy, &evidence_full, Category::Pdf, 0).is_ok());
        let pdf_full = Usage { pdf: 700, ..usage };
        let error = check_quota(&policy, &pdf_full, Category::Pdf, 0).unwrap_err();
        assert_eq!(error.details.as_ref().unwrap()["scope"], "artifacts");
        assert_eq!(error.details.as_ref().unwrap()["category"], "pdf");
    }

    #[test]
    fn f47_quota_reserves_the_recording_budget_and_zero_is_unlimited() {
        let policy = QuotaPolicy {
            artifacts: 1000,
            recordings: 500,
            evidence: 300,
            har: 0,
            traces: 0,
            heap: 0,
        };
        let usage = Usage {
            screenshots: 0,
            recordings: 300,
            evidence: 0,
            pdf: 0,
            har: 0,
            traces: 0,
            heap: 0,
        };
        assert!(check_quota(&policy, &usage, Category::Recordings, 200).is_ok());
        let error = check_quota(&policy, &usage, Category::Recordings, 201).unwrap_err();
        assert_eq!(error.details.as_ref().unwrap()["scope"], "recordings");
        assert_eq!(error.details.as_ref().unwrap()["reserveBytes"], 201);
        let unlimited = QuotaPolicy {
            artifacts: 0,
            recordings: 0,
            evidence: 0,
            har: 0,
            traces: 0,
            heap: 0,
        };
        let huge = Usage {
            screenshots: u64::MAX / 4,
            recordings: u64::MAX / 4,
            evidence: u64::MAX / 8,
            pdf: u64::MAX / 8,
            har: 0,
            traces: 0,
            heap: 0,
        };
        assert!(check_quota(&unlimited, &huge, Category::Recordings, GIB).is_ok());
    }

    #[test]
    fn f47_prune_by_age_keeps_recent_and_guarded_units() {
        let now = at(10_000);
        let units = vec![
            unit(Category::Screenshots, "old.png", 10, 1_000),
            unit(Category::Evidence, "evidence/s1", 20, 9_000),
            unit(Category::Recordings, "recordings/r1", 30, 9_990),
        ];
        let policy = RetentionPolicy {
            max_age: Some(Duration::from_secs(5)),
            max_bytes: None,
            in_use_guard: Duration::from_secs(60),
        };
        let plan = plan_prune(units, now, &policy);
        let deleted: Vec<_> = plan.delete.iter().map(|u| u.paths[0].clone()).collect();
        assert_eq!(
            deleted,
            vec![PathBuf::from("old.png"), PathBuf::from("evidence/s1")]
        );
        // r1 is 10 s old: expired by max_age but protected by the in-use guard.
        assert_eq!(plan.keep.len(), 1);
        assert_eq!(plan.freed_bytes(), 30);
        assert_eq!(plan.kept_bytes(), 30);
    }

    #[test]
    fn f47_prune_by_size_deletes_oldest_first_until_it_fits() {
        let now = at(10_000);
        let units = vec![
            unit(Category::Screenshots, "c.png", 100, 3_000),
            unit(Category::Screenshots, "a.png", 100, 1_000),
            unit(Category::Screenshots, "b.png", 100, 2_000),
            unit(Category::Screenshots, "fresh.png", 100, 9_990),
        ];
        let policy = RetentionPolicy {
            max_age: None,
            max_bytes: Some(150),
            in_use_guard: Duration::from_secs(60),
        };
        let plan = plan_prune(units, now, &policy);
        let deleted: Vec<_> = plan.delete.iter().map(|u| u.paths[0].clone()).collect();
        assert_eq!(
            deleted,
            vec![
                PathBuf::from("a.png"),
                PathBuf::from("b.png"),
                PathBuf::from("c.png")
            ]
        );
        // Still over 150 with only the fresh unit (100 bytes)? No: 100 <= 150.
        assert_eq!(plan.kept_bytes(), 100);
        assert_eq!(plan.protected, 0);

        // A guarded unit that would be needed to fit is reported, not deleted.
        let units = vec![
            unit(Category::Screenshots, "x.png", 500, 9_990),
            unit(Category::Screenshots, "y.png", 10, 1_000),
        ];
        let plan = plan_prune(units, now, &policy);
        assert_eq!(plan.delete.len(), 1);
        assert_eq!(plan.protected, 1);
    }

    #[test]
    fn f47_prune_without_limits_deletes_nothing() {
        let units = vec![unit(Category::Screenshots, "a.png", 1, 0)];
        let policy = RetentionPolicy {
            max_age: None,
            max_bytes: None,
            in_use_guard: IN_USE_GUARD,
        };
        let plan = plan_prune(units, at(1_000_000), &policy);
        assert!(plan.delete.is_empty());
    }

    #[test]
    fn f47_scan_groups_units_and_ignores_downloads_uploads_and_symlinks() {
        let root = std::env::temp_dir().join(format!("nautaz-retention-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("recordings")).unwrap();
        std::fs::create_dir_all(root.join("evidence/s1/frames")).unwrap();
        std::fs::create_dir_all(root.join("downloads/space")).unwrap();
        std::fs::create_dir_all(root.join("uploads")).unwrap();
        std::fs::create_dir_all(root.join("pdf")).unwrap();
        std::fs::write(root.join("a.png"), [0u8; 10]).unwrap();
        std::fs::write(root.join("pdf/doc.pdf"), [0u8; 11]).unwrap();
        std::fs::write(root.join("pdf/notes.txt"), [0u8; 50]).unwrap();
        std::fs::write(root.join("notes.txt"), [0u8; 10]).unwrap();
        std::fs::write(root.join("recordings/r1.webm"), [0u8; 30]).unwrap();
        std::fs::write(root.join("recordings/r1.json"), [0u8; 5]).unwrap();
        std::fs::write(root.join("evidence/s1/timeline.json"), [0u8; 7]).unwrap();
        std::fs::write(root.join("evidence/s1/frames/000001.png"), [0u8; 8]).unwrap();
        std::fs::write(root.join("downloads/space/big.bin"), [0u8; 99]).unwrap();
        std::fs::write(root.join("uploads/in.pdf"), [0u8; 99]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("uploads/in.pdf"), root.join("link.png")).unwrap();

        let units = scan(&root);
        let usage = Usage::of(&units);
        assert_eq!(
            usage,
            Usage {
                screenshots: 10,
                recordings: 35,
                evidence: 15,
                pdf: 11,
                ..Usage::default()
            }
        );
        assert_eq!(usage.total(), 71);
        assert_eq!(usage.to_json()["pdf"], 11);
        assert_eq!(units.len(), 4);
        let plan = PrunePlan {
            delete: units,
            keep: Vec::new(),
            protected: 0,
        };
        assert!(apply_prune(&plan).is_empty());
        assert!(!root.join("a.png").exists());
        assert!(!root.join("pdf/doc.pdf").exists());
        assert!(root.join("pdf/notes.txt").exists());
        assert!(!root.join("recordings/r1.json").exists());
        assert!(!root.join("evidence/s1").exists());
        assert!(root.join("downloads/space/big.bin").exists());
        assert!(root.join("uploads/in.pdf").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn s019_strict_folders_only_count_nautaz_names() {
        let root = std::env::temp_dir().join(format!("nautaz-layout-{}", uuid::Uuid::new_v4()));
        let shots = root.join("Pictures");
        let videos = root.join("Videos");
        std::fs::create_dir_all(&shots).unwrap();
        std::fs::create_dir_all(&videos).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        std::fs::write(shots.join(format!("{id}.png")), [0u8; 10]).unwrap();
        std::fs::write(shots.join("holiday.png"), [0u8; 99]).unwrap();
        std::fs::write(videos.join(format!("{id}.mp4")), [0u8; 20]).unwrap();
        std::fs::write(videos.join(format!("{id}.json")), [0u8; 3]).unwrap();
        std::fs::write(videos.join("movie.mp4"), [0u8; 99]).unwrap();
        std::fs::write(videos.join(format!("{id}.txt")), [0u8; 99]).unwrap();
        let layout = Layout {
            dirs: vec![
                (Category::Screenshots, shots.clone(), true),
                (Category::Recordings, videos.clone(), true),
                // The same folder twice is still counted once.
                (Category::Pdf, shots.clone(), true),
            ],
            protected: Vec::new(),
        };
        let units = scan_layout(&layout);
        let usage = Usage::of(&units);
        assert_eq!(
            (usage.screenshots, usage.recordings, usage.pdf),
            (10, 23, 0)
        );
        let plan = PrunePlan {
            delete: units,
            keep: Vec::new(),
            protected: 0,
        };
        assert!(apply_prune(&plan).is_empty());
        assert!(
            shots.join("holiday.png").exists(),
            "user files are never pruned"
        );
        assert!(videos.join("movie.mp4").exists());
        assert!(!videos.join(format!("{id}.mp4")).exists());
        assert!(is_nautaz_name(&format!("{id}.webm.part")));
        assert!(!is_nautaz_name("r1.webm"));
        assert_eq!(
            Layout::under(&root).dir(Category::Pdf),
            Some(root.join("pdf").as_path())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn s029_r6_diffs_are_pruned_and_baselines_never() {
        let root = std::env::temp_dir().join(format!("nautaz-diffs-{}", uuid::Uuid::new_v4()));
        let diffs = root.join("diffs");
        let baselines = root.join("baselines");
        std::fs::create_dir_all(&diffs).unwrap();
        std::fs::create_dir_all(&baselines).unwrap();
        let a = uuid::Uuid::new_v4().to_string();
        let b = uuid::Uuid::new_v4().to_string();
        std::fs::write(diffs.join(format!("{a}-actual.png")), [0u8; 10]).unwrap();
        std::fs::write(diffs.join(format!("{a}-diff.png")), [0u8; 5]).unwrap();
        // A size mismatch only writes the actual capture.
        std::fs::write(diffs.join(format!("{b}-actual.png")), [0u8; 7]).unwrap();
        // Not ours: kept.
        std::fs::write(diffs.join("notes.png"), [0u8; 99]).unwrap();
        std::fs::write(diffs.join(format!("{a}-other.png")), [0u8; 99]).unwrap();
        std::fs::write(baselines.join("home.png"), [0u8; 40]).unwrap();
        std::fs::write(baselines.join("home.json"), [0u8; 4]).unwrap();
        std::fs::write(baselines.join(format!("{a}.png")), [0u8; 40]).unwrap();

        let units = scan(&root);
        let mut diff_units: Vec<_> = units
            .iter()
            .filter(|unit| unit.paths.iter().all(|path| path.starts_with(&diffs)))
            .collect();
        diff_units.sort_by_key(|unit| unit.bytes);
        assert_eq!(diff_units.len(), 2, "{units:?}");
        // One unit per failed comparison: actual + diff together.
        assert_eq!(
            diff_units[0].paths,
            vec![diffs.join(format!("{b}-actual.png"))]
        );
        assert_eq!(
            diff_units[1].paths,
            vec![
                diffs.join(format!("{a}-actual.png")),
                diffs.join(format!("{a}-diff.png"))
            ]
        );
        assert_eq!(diff_units[1].bytes, 15);
        assert!(
            diff_units
                .iter()
                .all(|unit| unit.category == Category::Screenshots)
        );
        assert!(
            units
                .iter()
                .all(|unit| unit.paths.iter().all(|path| !path.starts_with(&baselines))),
            "baselines are never units"
        );
        assert_eq!(Usage::of(&units).screenshots, 22);

        // Pruning everything that is prunable leaves the references alone.
        let plan = plan_prune(
            units,
            SystemTime::now() + Duration::from_secs(3600),
            &RetentionPolicy {
                max_age: Some(Duration::from_secs(1)),
                max_bytes: Some(0),
                in_use_guard: Duration::from_secs(60),
            },
        );
        assert_eq!(plan.delete.len(), 2);
        assert!(apply_prune(&plan).is_empty());
        assert!(!diffs.join(format!("{a}-diff.png")).exists());
        assert!(!diffs.join(format!("{b}-actual.png")).exists());
        assert!(diffs.join("notes.png").exists());
        assert!(baselines.join("home.png").exists());
        assert!(baselines.join("home.json").exists());
        assert!(baselines.join(format!("{a}.png")).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn s029_r6_protected_baselines_folder_is_skipped_even_if_shared() {
        // A user who points the baselines folder at the screenshots folder itself (or
        // its diffs) still never loses a reference.
        let root = std::env::temp_dir().join(format!("nautaz-shared-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("diffs")).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        std::fs::write(root.join(format!("{id}.png")), [0u8; 10]).unwrap();
        std::fs::write(root.join("home.png"), [0u8; 10]).unwrap();
        std::fs::write(
            root.join("diffs").join(format!("{id}-actual.png")),
            [0u8; 3],
        )
        .unwrap();
        let mut layout = Layout::under(&root);
        assert_eq!(layout.protected, vec![root.join("baselines")]);
        layout.protected = vec![root.clone()];
        assert!(scan_layout(&layout).is_empty());
        layout.protected = vec![root.join("diffs")];
        let units = scan_layout(&layout);
        assert_eq!(units.len(), 2);
        assert!(
            units
                .iter()
                .all(|unit| !unit.paths[0].starts_with(root.join("diffs")))
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
