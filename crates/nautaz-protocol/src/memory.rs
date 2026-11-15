//! Spec 011: memory per space and for the whole app, pure model.
//!
//! The CEF host measures processes (not pages): every Chromium process that descends from
//! the browser process is read from `/proc` by a worker in `nautaz-runtime`. A renderer
//! renames its main thread to [`renderer_marker`] so the browser can map the Chromium child
//! id of each frame (`<hex child id>-<token>` frame identifiers) to a real PID; sandboxed
//! renderers live in their own PID namespace and keep the zygote command line, so neither
//! `getpid()` nor `--renderer-client-id` are visible from outside.
//!
//! Rules (spec 009 §11): the scope is always a process; a process used by more than one
//! space is `shared-process` and is never added twice to a total; the app total is measured
//! separately (all descendant processes once); "not measured" is never `0`; stale data keeps
//! its last measurement time. No I/O here: parsing and aggregation only.

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Sampling period of the worker.
pub const MEMORY_INTERVAL_MS: u64 = 2_000;
/// A measurement older than this is reported as `stale` (the worker stalled or stopped).
pub const MEMORY_STALE_AFTER_MS: u64 = 10_000;
/// Prefix of the renderer main-thread name (`/proc/<pid>/comm`, max 15 bytes).
pub const RENDERER_MARKER_PREFIX: &str = "nautaz-r";
/// Linux `TASK_COMM_LEN` - 1.
const MAX_COMM_LEN: usize = 15;

/// How the bytes of one process (or of a sum) were measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryMetric {
    /// Proportional set size: shared pages are split between the processes that map them,
    /// so PSS values add up without double counting.
    Pss,
    /// Resident set size (fallback when `smaps_rollup` is unreadable): shared pages count
    /// in every process.
    Rss,
    /// A sum of PSS and RSS processes.
    Mixed,
}

/// Role of a Chromium process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryProcessKind {
    Browser,
    Renderer,
    Gpu,
    Utility,
    Zygote,
    Other,
}

/// Measurement of one process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessMemory {
    pub pid: u32,
    pub kind: MemoryProcessKind,
    /// Utility sub-type (`network.mojom.NetworkService`), when known.
    pub subtype: Option<String>,
    /// Chromium child id of a marked renderer.
    pub renderer_id: Option<u32>,
    pub bytes: u64,
    pub metric: MemoryMetric,
}

/// One pass of the worker over every descendant of the browser process.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MemorySample {
    pub measured_at_ms: u64,
    pub processes: Vec<ProcessMemory>,
}

/// `(pss, rss)` in bytes from `/proc/<pid>/smaps_rollup`. `None` without a `Pss:` line.
pub fn parse_smaps_rollup(text: &str) -> Option<(u64, u64)> {
    let pss = kib_field(text, "Pss:")?;
    let rss = kib_field(text, "Rss:").unwrap_or(pss);
    Some((pss, rss))
}

/// `VmRSS` in bytes from `/proc/<pid>/status`.
pub fn parse_status_rss(text: &str) -> Option<u64> {
    kib_field(text, "VmRSS:")
}

fn kib_field(text: &str, name: &str) -> Option<u64> {
    let line = text.lines().find(|line| line.starts_with(name))?;
    let mut parts = line[name.len()..].split_whitespace();
    let value: u64 = parts.next()?.parse().ok()?;
    match parts.next() {
        Some("kB") | None => value.checked_mul(1024),
        Some(_) => None,
    }
}

/// `(ppid, starttime)` from `/proc/<pid>/stat`. The command name may contain spaces and
/// parentheses, so fields are read after the last `)`.
pub fn parse_stat(text: &str) -> Option<(u32, u64)> {
    let rest = &text[text.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // After the name: state(3) ppid(4) ... starttime(22) => indexes 0, 1 and 19.
    let ppid = fields.get(1)?.parse().ok()?;
    let start = fields.get(19)?.parse().ok()?;
    Some((ppid, start))
}

/// Main-thread name of a renderer whose Chromium child id is `id`; `None` if it does not
/// fit the 15-byte kernel limit.
pub fn renderer_marker(id: u32) -> Option<String> {
    let marker = format!("{RENDERER_MARKER_PREFIX}{id}");
    (marker.len() <= MAX_COMM_LEN).then_some(marker)
}

pub fn parse_renderer_marker(comm: &str) -> Option<u32> {
    let digits = comm.trim_end().strip_prefix(RENDERER_MARKER_PREFIX)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Chromium child id of a CEF frame identifier (`<child id in hex>-<frame token>`, as CEF
/// formats it with `%X-%s`).
pub fn frame_renderer_id(identifier: &str) -> Option<u32> {
    let (child, token) = identifier.split_once('-')?;
    if child.is_empty() || token.is_empty() || !child.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(child, 16).ok()
}

/// Role of a process from its command line, its thread names and the renderer marker.
/// Zygote-forked helpers keep the zygote command line, so threads tell them apart.
pub fn classify_process(
    args: &[String],
    thread_names: &[String],
    is_root: bool,
    marker: Option<u32>,
) -> (MemoryProcessKind, Option<String>) {
    if is_root {
        return (MemoryProcessKind::Browser, None);
    }
    if marker.is_some() {
        return (MemoryProcessKind::Renderer, None);
    }
    let switch = |name: &str| {
        args.iter()
            .find_map(|arg| arg.strip_prefix(name).map(str::to_string))
    };
    let process_type = switch("--type=");
    let has_thread = |name: &str| thread_names.iter().any(|thread| thread == name);
    match process_type.as_deref() {
        Some("gpu-process") => return (MemoryProcessKind::Gpu, None),
        Some("utility") => {
            return (MemoryProcessKind::Utility, switch("--utility-sub-type="));
        }
        Some("renderer") => return (MemoryProcessKind::Renderer, None),
        _ => {}
    }
    if has_thread("GpuWatchdog") || has_thread("CrGpuMain") || has_thread("VizCompositorTh") {
        return (MemoryProcessKind::Gpu, None);
    }
    let distinct: BTreeSet<&String> = thread_names.iter().collect();
    if process_type.as_deref() == Some("zygote") && distinct.len() <= 1 {
        return (MemoryProcessKind::Zygote, None);
    }
    (MemoryProcessKind::Other, None)
}

/// Sum of metrics: PSS only if every part is PSS.
pub fn combine_metrics(metrics: impl IntoIterator<Item = MemoryMetric>) -> Option<MemoryMetric> {
    let mut result = None;
    for metric in metrics {
        result = Some(match (result, metric) {
            (None, metric) => metric,
            (Some(a), b) if a == b => a,
            _ => MemoryMetric::Mixed,
        });
    }
    result
}

/// Whether the bytes belong to this space alone or to a process other spaces use too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MemoryScope {
    Process,
    SharedProcess,
}

/// One process used by a space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceProcess {
    pub pid: u32,
    #[serde(rename = "type")]
    pub kind: MemoryProcessKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renderer_id: Option<u32>,
    pub bytes: u64,
    pub metric: MemoryMetric,
    /// Frames of this space hosted by the process.
    pub frames: usize,
    /// Other spaces whose frames run in this process.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shared_with: Vec<String>,
}

/// Memory of one space as the engine keeps it between samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceMemory {
    Unavailable {
        reason: &'static str,
        /// Last real measurement `(bytes, measured_at_ms)`, kept when it disappears.
        last: Option<(u64, u64)>,
    },
    Measured {
        bytes: u64,
        metric: MemoryMetric,
        scope: MemoryScope,
        processes: Vec<SpaceProcess>,
        measured_at_ms: u64,
    },
}

pub const MEMORY_NOT_MEASURED: &str = "not-measured";
pub const MEMORY_UNSUPPORTED: &str = "unsupported-platform";
pub const MEMORY_NO_PROCESS: &str = "no-process";

impl Default for SpaceMemory {
    fn default() -> Self {
        Self::Unavailable {
            reason: MEMORY_NOT_MEASURED,
            last: None,
        }
    }
}

/// Wire view of [`SpaceMemory`] (`status.memory`, `space.list[].memory`, `memory`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceMemoryView {
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metric: Option<MemoryMetric>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<MemoryScope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub processes: Option<Vec<SpaceProcess>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub age_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_measured_at: Option<u64>,
}

fn freshness(measured_at_ms: u64, now_ms: u64) -> (u64, bool) {
    let age = now_ms.saturating_sub(measured_at_ms);
    (age, age > MEMORY_STALE_AFTER_MS)
}

impl SpaceMemory {
    pub fn unsupported() -> Self {
        Self::Unavailable {
            reason: MEMORY_UNSUPPORTED,
            last: None,
        }
    }

    pub fn bytes(&self) -> Option<u64> {
        match self {
            Self::Measured { bytes, .. } => Some(*bytes),
            Self::Unavailable { .. } => None,
        }
    }

    pub fn view(&self, now_ms: u64) -> SpaceMemoryView {
        let empty = SpaceMemoryView {
            available: false,
            reason: None,
            bytes: None,
            metric: None,
            scope: None,
            processes: None,
            measured_at: None,
            age_ms: None,
            stale: None,
            last_bytes: None,
            last_measured_at: None,
        };
        match self {
            Self::Unavailable { reason, last } => SpaceMemoryView {
                reason: Some(reason),
                last_bytes: last.map(|(bytes, _)| bytes),
                last_measured_at: last.map(|(_, at)| at),
                ..empty
            },
            Self::Measured {
                bytes,
                metric,
                scope,
                processes,
                measured_at_ms,
            } => {
                let (age, stale) = freshness(*measured_at_ms, now_ms);
                SpaceMemoryView {
                    available: true,
                    bytes: Some(*bytes),
                    metric: Some(*metric),
                    scope: Some(*scope),
                    processes: Some(processes.clone()),
                    measured_at: Some(*measured_at_ms),
                    age_ms: Some(age),
                    stale: Some(stale),
                    ..empty
                }
            }
        }
    }
}

/// One process of the app total and the spaces it serves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppProcess {
    pub pid: u32,
    #[serde(rename = "type")]
    pub kind: MemoryProcessKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtype: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renderer_id: Option<u32>,
    pub bytes: u64,
    pub metric: MemoryMetric,
    pub spaces: Vec<String>,
}

/// Total of the Nautaz process tree, measured once per process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppMemory {
    Unavailable {
        reason: &'static str,
    },
    Measured {
        bytes: u64,
        metric: MemoryMetric,
        by_type: BTreeMap<MemoryProcessKind, u64>,
        processes: Vec<AppProcess>,
        measured_at_ms: u64,
    },
}

impl Default for AppMemory {
    fn default() -> Self {
        Self::Unavailable {
            reason: MEMORY_NOT_MEASURED,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppMemoryView {
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metric: Option<MemoryMetric>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_type: Option<BTreeMap<MemoryProcessKind, u64>>,
    /// Renderer bytes no live space uses (spare renderer, closing spaces).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unattributed_renderer_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub processes: Option<Vec<AppProcess>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub age_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<bool>,
}

impl AppMemory {
    pub fn unsupported() -> Self {
        Self::Unavailable {
            reason: MEMORY_UNSUPPORTED,
        }
    }

    pub fn view(&self, now_ms: u64) -> AppMemoryView {
        match self {
            Self::Unavailable { reason } => AppMemoryView {
                available: false,
                reason: Some(reason),
                bytes: None,
                metric: None,
                process_count: None,
                by_type: None,
                unattributed_renderer_bytes: None,
                processes: None,
                measured_at: None,
                age_ms: None,
                stale: None,
            },
            Self::Measured {
                bytes,
                metric,
                by_type,
                processes,
                measured_at_ms,
            } => {
                let (age, stale) = freshness(*measured_at_ms, now_ms);
                let unattributed = processes
                    .iter()
                    .filter(|p| p.kind == MemoryProcessKind::Renderer && p.spaces.is_empty())
                    .map(|p| p.bytes)
                    .sum();
                AppMemoryView {
                    available: true,
                    reason: None,
                    bytes: Some(*bytes),
                    metric: Some(*metric),
                    process_count: Some(processes.len()),
                    by_type: Some(by_type.clone()),
                    unattributed_renderer_bytes: Some(unattributed),
                    processes: Some(processes.clone()),
                    measured_at: Some(*measured_at_ms),
                    age_ms: Some(age),
                    stale: Some(stale),
                }
            }
        }
    }
}

/// Renderer child ids used by one space (main frame and OOPIFs), with frame counts.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpaceRenderers {
    pub space: String,
    /// Child id -> number of frames of the space in that renderer.
    pub renderers: BTreeMap<u32, usize>,
}

impl SpaceRenderers {
    /// Collects the child ids of CEF frame identifiers; unknown formats are ignored.
    pub fn from_frames<'a>(space: &str, identifiers: impl IntoIterator<Item = &'a str>) -> Self {
        let mut renderers = BTreeMap::new();
        for id in identifiers.into_iter().filter_map(frame_renderer_id) {
            *renderers.entry(id).or_insert(0) += 1;
        }
        Self {
            space: space.to_string(),
            renderers,
        }
    }
}

/// Attributes one sample to the spaces and computes the app total, each process once.
/// A space without a measured process becomes `no-process` and keeps its previous
/// measurement as `last`.
pub fn attribute_memory(
    spaces: &[SpaceRenderers],
    sample: &MemorySample,
    previous: &BTreeMap<String, SpaceMemory>,
) -> (BTreeMap<String, SpaceMemory>, AppMemory) {
    // Child id -> spaces using it.
    let mut users: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
    for space in spaces {
        for id in space.renderers.keys() {
            users.entry(*id).or_default().push(space.space.as_str());
        }
    }
    let mut by_renderer: BTreeMap<u32, &ProcessMemory> = BTreeMap::new();
    for process in &sample.processes {
        if let Some(id) = process.renderer_id {
            by_renderer.insert(id, process);
        }
    }
    let mut result = BTreeMap::new();
    for space in spaces {
        let mut processes = Vec::new();
        for (id, frames) in &space.renderers {
            let Some(process) = by_renderer.get(id) else {
                continue;
            };
            let shared_with: Vec<String> = users[id]
                .iter()
                .filter(|other| **other != space.space)
                .map(|other| other.to_string())
                .collect();
            processes.push(SpaceProcess {
                pid: process.pid,
                kind: process.kind,
                renderer_id: Some(*id),
                bytes: process.bytes,
                metric: process.metric,
                frames: *frames,
                shared_with,
            });
        }
        let memory = match combine_metrics(processes.iter().map(|p| p.metric)) {
            Some(metric) => SpaceMemory::Measured {
                bytes: processes.iter().map(|p| p.bytes).sum(),
                metric,
                scope: if processes.iter().any(|p| !p.shared_with.is_empty()) {
                    MemoryScope::SharedProcess
                } else {
                    MemoryScope::Process
                },
                processes,
                measured_at_ms: sample.measured_at_ms,
            },
            None => SpaceMemory::Unavailable {
                reason: MEMORY_NO_PROCESS,
                last: match previous.get(&space.space) {
                    Some(SpaceMemory::Measured {
                        bytes,
                        measured_at_ms,
                        ..
                    }) => Some((*bytes, *measured_at_ms)),
                    Some(SpaceMemory::Unavailable { last, .. }) => *last,
                    None => None,
                },
            },
        };
        result.insert(space.space.clone(), memory);
    }
    let app = match combine_metrics(sample.processes.iter().map(|p| p.metric)) {
        None => AppMemory::default(),
        Some(metric) => {
            let mut by_type = BTreeMap::new();
            let mut processes = Vec::new();
            for process in &sample.processes {
                *by_type.entry(process.kind).or_insert(0) += process.bytes;
                let spaces = process
                    .renderer_id
                    .and_then(|id| users.get(&id))
                    .map(|list| list.iter().map(|s| s.to_string()).collect())
                    .unwrap_or_default();
                processes.push(AppProcess {
                    pid: process.pid,
                    kind: process.kind,
                    subtype: process.subtype.clone(),
                    renderer_id: process.renderer_id,
                    bytes: process.bytes,
                    metric: process.metric,
                    spaces,
                });
            }
            AppMemory::Measured {
                bytes: sample.processes.iter().map(|p| p.bytes).sum(),
                metric,
                by_type,
                processes,
                measured_at_ms: sample.measured_at_ms,
            }
        }
    };
    (result, app)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIB: u64 = 1024;

    fn renderer(pid: u32, id: u32, kib: u64) -> ProcessMemory {
        ProcessMemory {
            pid,
            kind: MemoryProcessKind::Renderer,
            subtype: None,
            renderer_id: Some(id),
            bytes: kib * KIB,
            metric: MemoryMetric::Pss,
        }
    }

    fn other(pid: u32, kind: MemoryProcessKind, kib: u64, metric: MemoryMetric) -> ProcessMemory {
        ProcessMemory {
            pid,
            kind,
            subtype: None,
            renderer_id: None,
            bytes: kib * KIB,
            metric,
        }
    }

    fn space(name: &str, renderers: &[(u32, usize)]) -> SpaceRenderers {
        SpaceRenderers {
            space: name.into(),
            renderers: renderers.iter().copied().collect(),
        }
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn m011_parses_pss_and_rss_from_smaps_rollup() {
        let text = "00010000-7ffd81fd4000 ---p 00000000 00:00 0  [rollup]\n\
                    Rss:              167444 kB\nPss:               41247 kB\nPss_Anon: 1 kB\n";
        assert_eq!(parse_smaps_rollup(text), Some((41247 * KIB, 167444 * KIB)));
        assert_eq!(parse_smaps_rollup("Rss: 10 kB\n"), None);
        assert_eq!(parse_smaps_rollup(""), None);
        assert_eq!(parse_smaps_rollup("Pss: lots kB\n"), None);
    }

    #[test]
    fn m011_parses_vmrss_from_status() {
        let text = "Name:\tnautaz\nVmPeak:\t 9 kB\nVmRSS:\t  167444 kB\n";
        assert_eq!(parse_status_rss(text), Some(167444 * KIB));
        assert_eq!(parse_status_rss("Name:\tx\n"), None);
    }

    #[test]
    fn m011_parses_stat_with_spaces_and_parens_in_the_name() {
        let tail = "S 4242 10 10 0 -1 4194560 1 0 0 0 5 6 0 0 20 0 9 0 777123 1 2";
        assert_eq!(
            parse_stat(&format!("1234 (nautaz) {tail}")),
            Some((4242, 777123))
        );
        assert_eq!(
            parse_stat(&format!("1234 (we ird) (x) {tail}")),
            Some((4242, 777123))
        );
        assert_eq!(parse_stat("1234 (short) S"), None);
        assert_eq!(parse_stat("garbage"), None);
    }

    #[test]
    fn m011_renderer_marker_round_trips_and_fits_comm() {
        assert_eq!(renderer_marker(17).as_deref(), Some("nautaz-r17"));
        assert_eq!(parse_renderer_marker("nautaz-r17\n"), Some(17));
        assert_eq!(renderer_marker(9_999_999).map(|m| m.len()), Some(15));
        assert_eq!(renderer_marker(10_000_000), None);
        assert_eq!(parse_renderer_marker("nautaz"), None);
        assert_eq!(parse_renderer_marker("nautaz-r"), None);
        assert_eq!(parse_renderer_marker("nautaz-r1x"), None);
    }

    #[test]
    fn m011_frame_identifier_yields_the_child_id() {
        assert_eq!(
            frame_renderer_id("7-6F3C0D2A1B9E4F5A8C7D6E5F4A3B2C1D"),
            Some(7)
        );
        // CEF prints the child id in hexadecimal (`%X-%s`), measured: "C-…" is child 12.
        assert_eq!(
            frame_renderer_id("C-21F0BBB9E0B15E2CE2E3488DEB33273C"),
            Some(12)
        );
        assert_eq!(frame_renderer_id("1A-abc"), Some(26));
        assert_eq!(frame_renderer_id("xyz-12"), None);
        assert_eq!(frame_renderer_id("12"), None);
        assert_eq!(frame_renderer_id("-12"), None);
        assert_eq!(frame_renderer_id("12-"), None);
    }

    #[test]
    fn m011_classifies_processes() {
        let zygote = strings(&["/x/nautaz", "--type=zygote", "--lang=es"]);
        let kind = |args: &[String], threads: &[&str], root: bool, marker| {
            classify_process(args, &strings(threads), root, marker)
        };
        assert_eq!(
            kind(&zygote, &["nautaz"], true, None).0,
            MemoryProcessKind::Browser
        );
        assert_eq!(
            kind(&zygote, &["nautaz-r7", "Compositor"], false, Some(7)).0,
            MemoryProcessKind::Renderer
        );
        assert_eq!(
            kind(
                &zygote,
                &["nautaz", "GpuWatchdog", "VizCompositorTh"],
                false,
                None
            )
            .0,
            MemoryProcessKind::Gpu
        );
        assert_eq!(
            kind(&zygote, &["nautaz"], false, None).0,
            MemoryProcessKind::Zygote
        );
        assert_eq!(
            kind(&zygote, &["nautaz", "Chrome_ChildIOT"], false, None).0,
            MemoryProcessKind::Other
        );
        let utility = strings(&[
            "/proc/self/exe",
            "--type=utility",
            "--utility-sub-type=network.mojom.NetworkService",
        ]);
        assert_eq!(
            kind(&utility, &["nautaz"], false, None),
            (
                MemoryProcessKind::Utility,
                Some("network.mojom.NetworkService".into())
            )
        );
        let gpu = strings(&["/proc/self/exe", "--type=gpu-process"]);
        assert_eq!(kind(&gpu, &[], false, None).0, MemoryProcessKind::Gpu);
    }

    #[test]
    fn m011_combines_metrics() {
        use MemoryMetric::*;
        assert_eq!(combine_metrics([]), None);
        assert_eq!(combine_metrics([Pss, Pss]), Some(Pss));
        assert_eq!(combine_metrics([Rss]), Some(Rss));
        assert_eq!(combine_metrics([Pss, Rss, Pss]), Some(Mixed));
    }

    #[test]
    fn m011_space_frames_group_by_renderer() {
        let renderers = SpaceRenderers::from_frames("a", ["7-aa", "7-bb", "9-cc", "weird"]);
        assert_eq!(renderers.renderers, BTreeMap::from([(7, 2), (9, 1)]));
    }

    #[test]
    fn m011_exclusive_space_sums_main_frame_and_oopif_processes() {
        let sample = MemorySample {
            measured_at_ms: 1_000,
            processes: vec![
                other(1, MemoryProcessKind::Browser, 100, MemoryMetric::Pss),
                renderer(10, 7, 40),
                renderer(11, 9, 20),
            ],
        };
        let (spaces, app) =
            attribute_memory(&[space("a", &[(7, 1), (9, 1)])], &sample, &BTreeMap::new());
        let SpaceMemory::Measured {
            bytes,
            scope,
            processes,
            metric,
            measured_at_ms,
        } = &spaces["a"]
        else {
            panic!("measured")
        };
        assert_eq!(*bytes, 60 * KIB);
        assert_eq!(*scope, MemoryScope::Process);
        assert_eq!(*metric, MemoryMetric::Pss);
        assert_eq!(*measured_at_ms, 1_000);
        assert_eq!(processes.len(), 2);
        assert!(processes.iter().all(|p| p.shared_with.is_empty()));
        let AppMemory::Measured { bytes, .. } = app else {
            panic!("app")
        };
        assert_eq!(bytes, 160 * KIB);
    }

    #[test]
    fn m011_shared_process_is_labelled_and_counted_once_in_the_app_total() {
        let sample = MemorySample {
            measured_at_ms: 5,
            processes: vec![
                other(1, MemoryProcessKind::Browser, 100, MemoryMetric::Pss),
                renderer(10, 7, 50),
                renderer(11, 8, 30),
            ],
        };
        let spaces = [space("a", &[(7, 1)]), space("b", &[(7, 1), (8, 1)])];
        let (memory, app) = attribute_memory(&spaces, &sample, &BTreeMap::new());
        let SpaceMemory::Measured {
            scope, processes, ..
        } = &memory["a"]
        else {
            panic!()
        };
        assert_eq!(*scope, MemoryScope::SharedProcess);
        assert_eq!(processes[0].shared_with, vec!["b".to_string()]);
        let SpaceMemory::Measured { bytes, scope, .. } = &memory["b"] else {
            panic!()
        };
        assert_eq!(*bytes, 80 * KIB);
        assert_eq!(*scope, MemoryScope::SharedProcess);
        let AppMemory::Measured {
            bytes,
            by_type,
            processes,
            ..
        } = &app
        else {
            panic!()
        };
        // 100 + 50 + 30: the shared renderer is not added once per space.
        assert_eq!(*bytes, 180 * KIB);
        assert_eq!(by_type[&MemoryProcessKind::Renderer], 80 * KIB);
        let shared = processes.iter().find(|p| p.pid == 10).unwrap();
        assert_eq!(shared.spaces, strings(&["a", "b"]));
    }

    #[test]
    fn m011_space_without_measured_process_is_unavailable_not_zero() {
        let sample = MemorySample {
            measured_at_ms: 9_000,
            processes: vec![renderer(10, 7, 50)],
        };
        let previous = BTreeMap::from([(
            "a".to_string(),
            SpaceMemory::Measured {
                bytes: 42,
                metric: MemoryMetric::Pss,
                scope: MemoryScope::Process,
                processes: vec![],
                measured_at_ms: 7_000,
            },
        )]);
        let (memory, _) = attribute_memory(
            &[space("a", &[(99, 1)]), space("b", &[])],
            &sample,
            &previous,
        );
        assert_eq!(
            memory["a"],
            SpaceMemory::Unavailable {
                reason: MEMORY_NO_PROCESS,
                last: Some((42, 7_000))
            }
        );
        let view = memory["a"].view(9_000);
        assert!(!view.available);
        assert_eq!(view.bytes, None);
        assert_eq!(view.last_bytes, Some(42));
        assert_eq!(view.last_measured_at, Some(7_000));
        assert_eq!(
            memory["b"],
            SpaceMemory::Unavailable {
                reason: MEMORY_NO_PROCESS,
                last: None
            }
        );
    }

    #[test]
    fn m011_rss_fallback_marks_the_sum_mixed() {
        let sample = MemorySample {
            measured_at_ms: 1,
            processes: vec![
                other(1, MemoryProcessKind::Browser, 10, MemoryMetric::Rss),
                renderer(10, 7, 5),
            ],
        };
        let (_, app) = attribute_memory(&[], &sample, &BTreeMap::new());
        let view = app.view(1);
        assert_eq!(view.metric, Some(MemoryMetric::Mixed));
        assert_eq!(view.unattributed_renderer_bytes, Some(5 * KIB));
    }

    #[test]
    fn m011_views_report_age_and_staleness() {
        let measured = SpaceMemory::Measured {
            bytes: 1,
            metric: MemoryMetric::Pss,
            scope: MemoryScope::Process,
            processes: vec![],
            measured_at_ms: 1_000,
        };
        let fresh = measured.view(3_000);
        assert_eq!(fresh.age_ms, Some(2_000));
        assert_eq!(fresh.stale, Some(false));
        let old = measured.view(1_000 + MEMORY_STALE_AFTER_MS + 1);
        assert_eq!(old.stale, Some(true));
        assert_eq!(old.measured_at, Some(1_000));
        // The clock may be behind the worker by a few ms: never underflow.
        assert_eq!(measured.view(0).age_ms, Some(0));
    }

    #[test]
    fn m011_unavailable_views_serialize_without_bytes() {
        let json = serde_json::to_value(SpaceMemory::default().view(1)).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"available": false, "reason": "not-measured"})
        );
        let json = serde_json::to_value(AppMemory::unsupported().view(1)).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"available": false, "reason": "unsupported-platform"})
        );
        let json = serde_json::to_value(SpaceMemory::unsupported().view(1)).unwrap();
        assert_eq!(json["reason"], "unsupported-platform");
    }

    #[test]
    fn m011_measured_view_wire_shape() {
        let memory = SpaceMemory::Measured {
            bytes: 2048,
            metric: MemoryMetric::Pss,
            scope: MemoryScope::SharedProcess,
            processes: vec![SpaceProcess {
                pid: 10,
                kind: MemoryProcessKind::Renderer,
                renderer_id: Some(7),
                bytes: 2048,
                metric: MemoryMetric::Pss,
                frames: 1,
                shared_with: vec!["b".into()],
            }],
            measured_at_ms: 100,
        };
        assert_eq!(
            serde_json::to_value(memory.view(150)).unwrap(),
            serde_json::json!({
                "available": true,
                "bytes": 2048,
                "metric": "pss",
                "scope": "shared-process",
                "processes": [{
                    "pid": 10, "type": "renderer", "rendererId": 7, "bytes": 2048,
                    "metric": "pss", "frames": 1, "sharedWith": ["b"]
                }],
                "measuredAt": 100,
                "ageMs": 50,
                "stale": false
            })
        );
    }

    #[test]
    fn m011_empty_sample_leaves_the_app_unmeasured() {
        let (_, app) = attribute_memory(&[], &MemorySample::default(), &BTreeMap::new());
        assert_eq!(app, AppMemory::default());
    }
}
