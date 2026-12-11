//! F38: per-space evidence timeline, visual replay bundle and derived re-execution plan.
//!
//! Pure model only. The engine feeds executed commands, harvested page events and frame
//! captures; this module bounds them, redacts arguments and derives the plan. Visual
//! replay (timeline + frames + static viewer) never re-runs anything; re-execution is a
//! plan the user feeds to `plan` explicitly.

use super::*;

use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const EVIDENCE_SCHEMA: &str = "nautaz.evidence/v1";
pub const EVIDENCE_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_EVIDENCE_MAX_ENTRIES: u32 = 2_000;
pub const MAX_EVIDENCE_ENTRIES: u32 = 2_000;
pub const DEFAULT_EVIDENCE_MAX_FRAMES: u32 = 200;
pub const MAX_EVIDENCE_FRAMES: u32 = 200;
pub const DEFAULT_EVIDENCE_MAX_FRAME_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_EVIDENCE_FRAME_BYTES: u64 = 512 * 1024 * 1024;
/// Redacted command arguments larger than this are replaced by a size marker.
pub const MAX_EVIDENCE_ARGS_BYTES: usize = 4_096;
pub const REDACTED: &str = "[redacted]";
/// Spec 050 (V01): page snapshots (visible text + compact AX rows) kept per step.
pub const DEFAULT_EVIDENCE_MAX_SNAPSHOTS: u32 = 200;
pub const MAX_EVIDENCE_SNAPSHOTS: u32 = 200;
pub const DEFAULT_EVIDENCE_MAX_SNAPSHOT_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_EVIDENCE_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;
/// Visible text kept per snapshot (characters; longer text is cut and marked).
pub const MAX_EVIDENCE_SNAPSHOT_TEXT_CHARS: usize = 16_000;
/// Accessibility rows kept per snapshot.
pub const MAX_EVIDENCE_SNAPSHOT_AX_ROWS: usize = 200;
/// Longest accessible name kept per row.
pub const MAX_EVIDENCE_SNAPSHOT_NAME_CHARS: usize = 160;

/// Spec 015: like [`evidence_op_has_effects`], but a `canopy` command only has effects when
/// it changes the overlay (reads such as `inspect` or `find` do not).
pub fn evidence_command_has_effects(op: &str, params: &Value) -> bool {
    if op == "canopy" {
        return serde_json::from_value::<CanopyQuery>(params.clone())
            .is_ok_and(|query| query.requires_lease());
    }
    // Spec 017: import/clear change the space's cookie jar; sources/list/default do not.
    if op == "cookies" {
        return serde_json::from_value::<CookiesQuery>(params.clone())
            .is_ok_and(|query| query.requires_lease());
    }
    // Spec 026: route add/remove/clear and trace start/stop change the space; reads do not.
    if op == "route" {
        return params["action"] != "list";
    }
    if op == "trace" {
        return params["action"] != "status";
    }
    // Spec 027: storage writes and state load change the space; evaluate always may.
    if op == "storage" {
        return matches!(params["action"].as_str(), Some("set" | "remove" | "clear"));
    }
    if op == "state" {
        return params["action"] == "load";
    }
    evidence_op_has_effects(op)
}

/// Spec 027: what the timeline keeps of a result: `evaluate` its size and hash (never the
/// value), `state` the path, counts and hash (never the file contents).
pub fn evidence_result_data(op: &str, result: &Value) -> Option<Value> {
    let pick = |pairs: &[(&str, &str)]| {
        let mut data = Map::new();
        for (from, to) in pairs {
            if let Some(value) = result.get(*from).filter(|value| !value.is_null()) {
                data.insert((*to).to_string(), value.clone());
            }
        }
        Value::Object(data)
    };
    match op {
        "evaluate" => Some(pick(&[
            ("bytes", "resultBytes"),
            ("sha256", "resultSha256"),
            ("world", "world"),
        ])),
        "state" => Some(pick(&[
            ("path", "path"),
            ("cookies", "cookies"),
            ("origins", "origins"),
            ("localStorageItems", "localStorageItems"),
            ("bytes", "bytes"),
            ("sha256", "sha256"),
            ("cookieSession", "cookieSession"),
            // Spec 033: an encrypted file and the id of its key (never key material).
            ("encrypted", "encrypted"),
            ("keyId", "keyId"),
        ])),
        // Spec 044-A: audit findings feed the portable report (bounded; no page HTML).
        "audit" => {
            let mut data = pick(&[("summary", "summary"), ("viewport", "viewport")]);
            let findings: Vec<Value> = result["findings"]
                .as_array()
                .into_iter()
                .flatten()
                .take(MAX_EVIDENCE_AUDIT_FINDINGS)
                .cloned()
                .collect();
            let eligible = result["eligible"].as_u64().unwrap_or(findings.len() as u64);
            data["findingsOmitted"] = json!(eligible.saturating_sub(findings.len() as u64));
            data["findings"] = json!(findings);
            Some(data)
        }
        // Spec 051: insights feed the report's performance section: rule, metric, element
        // (role/name/selector, never a value), evidence, savings and hint; the attribution
        // of LCP/CLS/INP and the `against` verdicts. Bounded like audit findings.
        "insights" => {
            let mut data = pick(&[
                ("attribution", "attribution"),
                ("against", "against"),
                ("coverage", "coverage"),
                ("traced", "traced"),
            ]);
            let all = result["findings"].as_array().map_or(&[][..], Vec::as_slice);
            let findings: Vec<Value> = all
                .iter()
                .take(MAX_EVIDENCE_AUDIT_FINDINGS)
                .cloned()
                .collect();
            data["findingsOmitted"] = json!(all.len().saturating_sub(findings.len()));
            data["findings"] = json!(findings);
            Some(data)
        }
        // Spec 052 (C13): which credential, on which origin, and whether it worked;
        // never a value (the result has none).
        "login" => Some(pick(&[
            ("credential", "credential"),
            ("origin", "origin"),
            ("verified", "verified"),
        ])),
        // Spec 044-B: the element an action reached (role, accessible name, tag; never its
        // value or ref), so a promoted case can name it with a persistent locator.
        "click" | "hover" | "fill" | "type" | "clear" | "select" | "drag" | "scrollTo" => {
            let node = [&result["target"], &result["focus"]]
                .into_iter()
                .find(|node| node.is_object())?;
            let mut target = Map::new();
            for key in ["role", "name", "tag"] {
                if let Some(text) = node[key].as_str() {
                    target.insert(
                        key.into(),
                        json!(text.chars().take(200).collect::<String>()),
                    );
                }
            }
            (!target.is_empty()).then(|| json!({"target": target}))
        }
        // Spec 044-C (E06): lab metrics (one sample of the run's series) and the Resource
        // Timing phases of its requests (URLs already redacted), bounded.
        "metrics" => {
            let mut data = Map::new();
            if let Some(metrics) = result["metrics"].as_array() {
                let kept: Vec<Value> = metrics
                    .iter()
                    .map(|m| {
                        json!({"name": m["name"], "value": m["value"], "unit": m["unit"],
                               "available": m["available"], "valid": m["valid"], "reason": m["reason"]})
                    })
                    .collect();
                data.insert("metrics".into(), json!(kept));
            }
            let resources = &result["resources"];
            if let Some(entries) = resources["entries"].as_array() {
                const FIELDS: [&str; 10] = [
                    "name",
                    "startTime",
                    "duration",
                    "domainLookupStart",
                    "connectStart",
                    "secureConnectionStart",
                    "connectEnd",
                    "requestStart",
                    "responseStart",
                    "responseEnd",
                ];
                let kept: Vec<Value> = entries
                    .iter()
                    .take(MAX_EVIDENCE_RESOURCE_TIMINGS)
                    .map(|e| {
                        let mut row = Map::new();
                        for key in FIELDS {
                            if let Some(v) = e.get(key).filter(|v| !v.is_null()) {
                                row.insert(key.into(), v.clone());
                            }
                        }
                        Value::Object(row)
                    })
                    .collect();
                data.insert("resourceTiming".into(), json!(kept));
                data.insert("timeOrigin".into(), resources["timeOrigin"].clone());
            }
            (!data.is_empty()).then_some(Value::Object(data))
        }
        "trace" => {
            let summary = &result["summary"];
            summary.is_object().then(|| {
                json!({
                    "summary": {
                        "longTaskCount": summary["longTaskCount"],
                        "totalBlockingTimeMs": summary["totalBlockingTimeMs"],
                        "layoutShifts": summary["layoutShifts"],
                        "mainThreadMs": summary["mainThreadMs"],
                    },
                    "durationMs": result["durationMs"],
                    "truncated": result["truncated"],
                })
            })
        }
        _ => None,
    }
}

/// Spec 044-A: audit findings kept per `audit` entry of the timeline.
pub const MAX_EVIDENCE_AUDIT_FINDINGS: usize = 50;
/// Spec 044-C: Resource Timing entries kept per `metrics` entry of the timeline.
pub const MAX_EVIDENCE_RESOURCE_TIMINGS: usize = 200;

/// Spec 027: longest `evaluate` code kept in the timeline (cut, never dropped wholesale).
const MAX_EVIDENCE_CODE_BYTES: usize = 2_048;

/// Ops whose execution may change page or space state. They get `effects:true` and, with
/// `captureFrames`, a frame afterwards.
pub fn evidence_op_has_effects(op: &str) -> bool {
    matches!(
        op,
        "navigate"
            | "back"
            | "forward"
            | "reload"
            | "click"
            | "type"
            | "press"
            | "fill"
            | "login"
            | "clear"
            | "select"
            | "hover"
            | "mouseMove"
            | "wheel"
            | "drag"
            | "touch"
            | "scroll"
            | "scrollTo"
            | "scrollBy"
            | "act"
            | "plan"
            | "dialog"
            | "consent"
            | "upload"
            | "viewport"
            | "emulation"
            | "policy"
            | "evaluate"
            | "space.close"
    )
}

pub fn validate_evidence(
    action: &str,
    capture_frames: bool,
    max_entries: Option<u32>,
    max_frames: Option<u32>,
    max_frame_bytes: Option<u64>,
) -> Result<(), CommandError> {
    if !matches!(
        action,
        "start" | "stop" | "status" | "export" | "exportPreview"
    ) {
        return Err(CommandError::invalid_argument(format!(
            "evidence action must be start, stop, status, export or exportPreview; got {action:?}"
        )));
    }
    let configured = capture_frames
        || max_entries.is_some()
        || max_frames.is_some()
        || max_frame_bytes.is_some();
    if action != "start" && configured {
        return Err(CommandError::invalid_argument(
            "captureFrames/maxEntries/maxFrames/maxFrameBytes are only valid with start",
        ));
    }
    if max_entries.is_some_and(|n| !(1..=MAX_EVIDENCE_ENTRIES).contains(&n)) {
        return Err(CommandError::invalid_argument(format!(
            "maxEntries must be 1..={MAX_EVIDENCE_ENTRIES}"
        )));
    }
    if max_frames.is_some_and(|n| n > MAX_EVIDENCE_FRAMES) {
        return Err(CommandError::invalid_argument(format!(
            "maxFrames must be 0..={MAX_EVIDENCE_FRAMES}"
        )));
    }
    if max_frame_bytes.is_some_and(|n| !(1..=MAX_EVIDENCE_FRAME_BYTES).contains(&n)) {
        return Err(CommandError::invalid_argument(format!(
            "maxFrameBytes must be 1..={MAX_EVIDENCE_FRAME_BYTES}"
        )));
    }
    Ok(())
}

/// Spec 050 (V01): `captureSnapshots`, `maxSnapshots` (0..=200) and `maxSnapshotBytes`
/// are only valid with `start`.
pub fn validate_evidence_snapshots(
    action: &str,
    capture_snapshots: bool,
    max_snapshots: Option<u32>,
    max_snapshot_bytes: Option<u64>,
) -> Result<(), CommandError> {
    let configured = capture_snapshots || max_snapshots.is_some() || max_snapshot_bytes.is_some();
    if action != "start" && configured {
        return Err(CommandError::invalid_argument(
            "captureSnapshots/maxSnapshots/maxSnapshotBytes are only valid with start",
        ));
    }
    if max_snapshots.is_some_and(|n| n > MAX_EVIDENCE_SNAPSHOTS) {
        return Err(CommandError::invalid_argument(format!(
            "maxSnapshots must be 0..={MAX_EVIDENCE_SNAPSHOTS}"
        )));
    }
    if max_snapshot_bytes.is_some_and(|n| !(1..=MAX_EVIDENCE_SNAPSHOT_BYTES).contains(&n)) {
        return Err(CommandError::invalid_argument(format!(
            "maxSnapshotBytes must be 1..={MAX_EVIDENCE_SNAPSHOT_BYTES}"
        )));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceConfig {
    pub capture_frames: bool,
    pub max_entries: u32,
    pub max_frames: u32,
    pub max_frame_bytes: u64,
    /// Spec 050 (V01): visible text and compact AX rows after each mutating command.
    pub capture_snapshots: bool,
    pub max_snapshots: u32,
    pub max_snapshot_bytes: u64,
}
impl EvidenceConfig {
    pub fn new(
        capture_frames: bool,
        max_entries: Option<u32>,
        max_frames: Option<u32>,
        max_frame_bytes: Option<u64>,
    ) -> Self {
        Self {
            capture_frames,
            max_entries: max_entries.unwrap_or(DEFAULT_EVIDENCE_MAX_ENTRIES),
            max_frames: max_frames.unwrap_or(DEFAULT_EVIDENCE_MAX_FRAMES),
            max_frame_bytes: max_frame_bytes.unwrap_or(DEFAULT_EVIDENCE_MAX_FRAME_BYTES),
            capture_snapshots: false,
            max_snapshots: DEFAULT_EVIDENCE_MAX_SNAPSHOTS,
            max_snapshot_bytes: DEFAULT_EVIDENCE_MAX_SNAPSHOT_BYTES,
        }
    }
    /// Spec 050 (V01): page snapshots per step (off unless asked).
    pub fn with_snapshots(
        mut self,
        capture: bool,
        max_snapshots: Option<u32>,
        max_snapshot_bytes: Option<u64>,
    ) -> Self {
        self.capture_snapshots = capture;
        self.max_snapshots = max_snapshots.unwrap_or(DEFAULT_EVIDENCE_MAX_SNAPSHOTS);
        self.max_snapshot_bytes = max_snapshot_bytes.unwrap_or(DEFAULT_EVIDENCE_MAX_SNAPSHOT_BYTES);
        self
    }
}

/// One timeline entry. `seq` is strictly increasing; `tMs` is monotonic milliseconds
/// since the session started (non-decreasing with `seq`); `atMs` is wall clock.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceEntry {
    pub seq: u64,
    pub t_ms: u64,
    pub at_ms: u64,
    /// `command`, `navigation`, `dialog`, `popup`, `consent`, `download`, `fileChooser`
    /// or `console`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub op: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effects: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub navigation_id: Option<u64>,
    /// Bundle-relative PNG path (`frames/<seq>.png`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    /// Spec 050 (V01): the page after the command (`evidence_page_snapshot`), or
    /// `{"dropped": reason}` when it was not kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Value>,
}
impl EvidenceEntry {
    fn event(kind: &str, data: Value) -> Self {
        Self {
            seq: 0,
            t_ms: 0,
            at_ms: 0,
            kind: kind.to_string(),
            op: None,
            args: None,
            ok: None,
            code: None,
            duration_ms: None,
            effects: None,
            navigation_id: None,
            frame: None,
            data: Some(data),
            snapshot: None,
        }
    }
}

/// Redact command arguments for the timeline. Never keeps lease tokens, typed text
/// (`type`/`fill`, including plan steps and `act` actions), prompt answers or plan
/// variable values; URLs go through `redact_url`.
pub fn redact_evidence_args(op: &str, params: &Value) -> Value {
    let mut value = params.clone();
    if let Value::Object(map) = &mut value {
        map.remove("space");
        // Spec 027: storage values never reach the timeline (keys and sizes only).
        if op == "storage"
            && let Some(items) = map.get_mut("items")
        {
            *items = storage_evidence_items(items);
        }
        // Spec 027: evaluate keeps its code (bounded); its `arg` is redacted below.
        if op == "evaluate" {
            for key in ["expression", "function"] {
                if let Some(Value::String(code)) = map.get_mut(key)
                    && code.len() > MAX_EVIDENCE_CODE_BYTES
                {
                    let mut end = MAX_EVIDENCE_CODE_BYTES;
                    while !code.is_char_boundary(end) {
                        end -= 1;
                    }
                    code.truncate(end);
                    map.insert("codeTruncated".into(), json!(true));
                }
            }
        }
    }
    redact_value(&mut value, Some(op));
    let bytes = serde_json::to_vec(&value).map(|b| b.len()).unwrap_or(0);
    if bytes > MAX_EVIDENCE_ARGS_BYTES {
        return json!({"truncated": true, "bytes": bytes});
    }
    value
}

fn redact_value(value: &mut Value, op: Option<&str>) {
    match value {
        Value::Object(map) => {
            let local = map
                .get("op")
                .or_else(|| map.get("kind"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let op = local.as_deref().or(op);
            let typed = matches!(op, Some("type" | "fill"));
            for (key, child) in map.iter_mut() {
                match key.as_str() {
                    // Spec 026: route bodies never reach the timeline; header values
                    // (tokens, cookies) neither.
                    "lease" | "promptText" | "body" | "bodyBase64" => *child = json!(REDACTED),
                    "headers" => {
                        if let Value::Object(headers) = child {
                            for value in headers.values_mut() {
                                *value = json!(REDACTED);
                            }
                        }
                    }
                    "variables" => {
                        if let Value::Object(vars) = child {
                            for var in vars.values_mut() {
                                *var = json!(REDACTED);
                            }
                        }
                    }
                    "text" if typed => *child = json!(REDACTED),
                    // Spec 027: an evaluate argument may carry anything; never kept.
                    "arg" if op == Some("evaluate") => *child = json!(REDACTED),
                    "url" => {
                        if let Some(url) = child.as_str() {
                            *child = json!(redact_url(url));
                        }
                    }
                    // Nested action/steps carry their own `kind`/`op`.
                    "action" | "steps" => redact_value(child, None),
                    "condition" | "wait" => redact_value(child, Some("wait")),
                    _ => redact_value(child, op),
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                redact_value(item, op);
            }
        }
        _ => {}
    }
}

/// Bounded, append-only evidence session for one space. Keeps the first `maxEntries`
/// entries (the start of a session is what makes a replay and its plan coherent) and
/// counts the rest as dropped.
#[derive(Debug, Clone)]
pub struct EvidenceRecorder {
    pub id: String,
    pub space: String,
    pub config: EvidenceConfig,
    pub started_at_ms: u64,
    started_mono_ms: u64,
    pub stopped_at_ms: Option<u64>,
    entries: Vec<EvidenceEntry>,
    next_seq: u64,
    last_t_ms: u64,
    dropped_entries: u64,
    frames: u32,
    frame_bytes: u64,
    dropped_frames: u64,
    frame_drop_reasons: BTreeMap<String, u64>,
    snapshots: u32,
    snapshot_bytes: u64,
    dropped_snapshots: u64,
    snapshot_drop_reasons: BTreeMap<String, u64>,
    missed_events: u64,
    cursors: BTreeMap<&'static str, u64>,
    last_navigation: Option<(u64, u8)>,
}

/// Page event streams harvested from the status view: (array key, dropped key, kind).
const EVENT_STREAMS: [(&str, &str, &str); 6] = [
    ("routeEvents", "routeEventsDropped", "route"),
    // Spec 053: requested, taken, returned, cancelled, withdrawn (reason, who, duration).
    ("handoffEvents", "handoffEventsDropped", "handoff"),
    ("dialogEvents", "dialogEventsDropped", "dialog"),
    ("popupEvents", "popupEventsDropped", "popup"),
    ("consentEvents", "consentEventsDropped", "consent"),
    (
        "fileChooserEvents",
        "fileChooserEventsDropped",
        "fileChooser",
    ),
];

impl EvidenceRecorder {
    pub fn new(
        id: String,
        space: String,
        config: EvidenceConfig,
        now_unix_ms: u64,
        now_mono_ms: u64,
    ) -> Self {
        Self {
            id,
            space,
            config,
            started_at_ms: now_unix_ms,
            started_mono_ms: now_mono_ms,
            stopped_at_ms: None,
            entries: Vec::new(),
            next_seq: 1,
            last_t_ms: 0,
            dropped_entries: 0,
            frames: 0,
            frame_bytes: 0,
            dropped_frames: 0,
            frame_drop_reasons: BTreeMap::new(),
            snapshots: 0,
            snapshot_bytes: 0,
            dropped_snapshots: 0,
            snapshot_drop_reasons: BTreeMap::new(),
            missed_events: 0,
            cursors: BTreeMap::new(),
            last_navigation: None,
        }
    }
    pub fn active(&self) -> bool {
        self.stopped_at_ms.is_none()
    }
    /// Spec 044-C: process-monotonic start (the clock of resource records), with the
    /// wall-clock start, to put both clocks on one time axis.
    pub fn clocks(&self) -> (u64, u64) {
        (self.started_mono_ms, self.started_at_ms)
    }
    pub fn stop(&mut self, now_unix_ms: u64) {
        if self.stopped_at_ms.is_none() {
            self.stopped_at_ms = Some(now_unix_ms);
        }
    }
    pub fn entries(&self) -> &[EvidenceEntry] {
        &self.entries
    }

    fn push(
        &mut self,
        mut entry: EvidenceEntry,
        now_mono_ms: u64,
        now_unix_ms: u64,
    ) -> Option<u64> {
        if !self.active() {
            return None;
        }
        if self.entries.len() >= self.config.max_entries as usize {
            self.dropped_entries += 1;
            return None;
        }
        let t_ms = now_mono_ms
            .saturating_sub(self.started_mono_ms)
            .max(self.last_t_ms);
        self.last_t_ms = t_ms;
        entry.seq = self.next_seq;
        self.next_seq += 1;
        entry.t_ms = t_ms;
        if entry.at_ms == 0 {
            entry.at_ms = now_unix_ms;
        }
        self.entries.push(entry);
        Some(self.next_seq - 1)
    }

    /// Record one executed command. Returns its `seq`, or `None` when dropped.
    #[allow(clippy::too_many_arguments)]
    pub fn record_command(
        &mut self,
        op: &str,
        params: &Value,
        result: Result<(), &str>,
        duration_ms: u64,
        navigation_id: Option<u64>,
        started_mono_ms: u64,
        started_unix_ms: u64,
    ) -> Option<u64> {
        let effects = evidence_command_has_effects(op, params);
        let entry = EvidenceEntry {
            seq: 0,
            t_ms: 0,
            at_ms: started_unix_ms,
            kind: "command".into(),
            op: Some(op.to_string()),
            args: Some(redact_evidence_args(op, params)),
            ok: Some(result.is_ok()),
            code: Some(result.err().unwrap_or("OK").to_string()),
            duration_ms: Some(duration_ms),
            effects: Some(effects),
            navigation_id,
            frame: None,
            data: None,
            snapshot: None,
        };
        self.push(entry, started_mono_ms, started_unix_ms)
    }

    /// Spec 023: attach the outcome of an `expect` command (`data.assertion`, already
    /// redacted and bounded). A sensitive assertion also redacts `assert.value` in `args`.
    pub fn record_assertion(&mut self, seq: u64, assertion: Value) {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.seq == seq) else {
            return;
        };
        if assertion["expected"]["value"] == json!(REDACTED)
            && let Some(Value::Object(assert)) =
                entry.args.as_mut().and_then(|args| args.get_mut("assert"))
            && assert.contains_key("value")
        {
            assert.insert("value".into(), json!(REDACTED));
        }
        let bytes = serde_json::to_vec(&assertion).map(|b| b.len()).unwrap_or(0);
        let assertion = if bytes > MAX_EVIDENCE_ARGS_BYTES {
            json!({
                "passed": assertion["passed"],
                "kind": assertion["kind"],
                "reason": assertion.get("reason").cloned().unwrap_or(Value::Null),
                "truncated": true,
                "bytes": bytes,
            })
        } else {
            assertion
        };
        entry.data = Some(json!({"assertion": assertion}));
    }

    /// Spec 027: attach the non-secret summary of a result (`evidence_result_data`).
    pub fn record_data(&mut self, seq: u64, data: Value) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.seq == seq) {
            entry.data = Some(data);
        }
    }

    /// Whether one more frame may be written; `Err` carries the drop reason.
    pub fn frame_slot(&self) -> Result<(), &'static str> {
        if !self.config.capture_frames {
            return Err("disabled");
        }
        if self.frames >= self.config.max_frames {
            return Err("maxFrames");
        }
        if self.frame_bytes >= self.config.max_frame_bytes {
            return Err("maxFrameBytes");
        }
        Ok(())
    }
    /// Account a written frame. A frame that would exceed the byte quota is refused
    /// (`false`): the caller deletes the file and it is counted as dropped.
    pub fn attach_frame(&mut self, seq: u64, path: &str, bytes: u64) -> bool {
        if self.frame_bytes.saturating_add(bytes) > self.config.max_frame_bytes {
            self.drop_frame("maxFrameBytes");
            return false;
        }
        let Some(entry) = self.entries.iter_mut().find(|e| e.seq == seq) else {
            self.drop_frame("entryDropped");
            return false;
        };
        entry.frame = Some(path.to_string());
        self.frames += 1;
        self.frame_bytes += bytes;
        true
    }
    pub fn drop_frame(&mut self, reason: &str) {
        self.dropped_frames += 1;
        *self
            .frame_drop_reasons
            .entry(reason.to_string())
            .or_default() += 1;
    }
    /// Spec 050 (V01): whether one more page snapshot may be kept; `Err` is the reason.
    pub fn snapshot_slot(&self) -> Result<(), &'static str> {
        if !self.config.capture_snapshots {
            return Err("disabled");
        }
        if self.snapshots >= self.config.max_snapshots {
            return Err("maxSnapshots");
        }
        if self.snapshot_bytes >= self.config.max_snapshot_bytes {
            return Err("maxSnapshotBytes");
        }
        Ok(())
    }
    /// Keep the page snapshot of step `seq` (already redacted by the caller). A snapshot
    /// over the byte quota is refused (`false`), counted, and the step says why.
    pub fn attach_snapshot(&mut self, seq: u64, snapshot: Value) -> bool {
        if !self.entries.iter().any(|e| e.seq == seq) {
            return false;
        }
        let bytes = serde_json::to_vec(&snapshot).map_or(0, |b| b.len() as u64);
        if self.snapshot_bytes.saturating_add(bytes) > self.config.max_snapshot_bytes {
            self.drop_snapshot(seq, "maxSnapshotBytes");
            return false;
        }
        if let Some(entry) = self.entries.iter_mut().find(|e| e.seq == seq) {
            entry.snapshot = Some(snapshot);
        }
        self.snapshots += 1;
        self.snapshot_bytes += bytes;
        true
    }
    /// Count a snapshot that was not kept; the step (when recorded) carries the reason.
    pub fn drop_snapshot(&mut self, seq: u64, reason: &str) {
        self.dropped_snapshots += 1;
        *self
            .snapshot_drop_reasons
            .entry(reason.to_string())
            .or_default() += 1;
        if let Some(entry) = self.entries.iter_mut().find(|e| e.seq == seq) {
            entry.snapshot = Some(json!({"dropped": reason}));
        }
    }
    pub fn frame_paths(&self) -> Vec<&str> {
        self.entries
            .iter()
            .filter_map(|e| e.frame.as_deref())
            .collect()
    }

    /// Append page events that appeared in `status` (the `StatusView` JSON) and console
    /// errors since the previous harvest. Events evicted from the bounded per-space
    /// buffers before a harvest are counted in `missedEvents`.
    pub fn harvest(
        &mut self,
        status: &Value,
        console: &[ConsoleMessage],
        console_dropped: u64,
        now_mono_ms: u64,
        now_unix_ms: u64,
    ) {
        if !self.active() {
            return;
        }
        let mut fresh: Vec<EvidenceEntry> = Vec::new();
        for (key, dropped_key, kind) in EVENT_STREAMS {
            let items = status[key].as_array().cloned().unwrap_or_default();
            let dropped = status[dropped_key].as_u64().unwrap_or(0);
            for item in self.take_new(key, &items, dropped) {
                let at = item["timestampMs"].as_u64().unwrap_or(0);
                let mut entry = EvidenceEntry::event(kind, item);
                entry.at_ms = at;
                fresh.push(entry);
            }
        }
        // Downloads mutate in place: emit a record once it reached a terminal state.
        let downloads = status["downloads"].as_array().cloned().unwrap_or_default();
        let dropped = status["downloadsDropped"].as_u64().unwrap_or(0);
        let seen = *self.cursors.get("downloads").unwrap_or(&0);
        let total = dropped + downloads.len() as u64;
        let mut cursor = seen.min(total);
        if cursor < dropped {
            self.missed_events += dropped - cursor;
            cursor = dropped;
        }
        while cursor < total {
            let record = &downloads[(cursor - dropped) as usize];
            if record["state"] == "inProgress" {
                break;
            }
            let at = record["finishedAt"].as_u64().unwrap_or(0);
            let mut entry = EvidenceEntry::event("download", record.clone());
            entry.at_ms = at;
            fresh.push(entry);
            cursor += 1;
        }
        self.cursors.insert("downloads", cursor);
        // Navigation events carry no dropped counter; order them by (navigationId, type).
        for event in status["navigationEvents"].as_array().into_iter().flatten() {
            let id = event["navigationId"].as_u64().unwrap_or(0);
            let rank = match event["type"].as_str() {
                Some("start") => 0,
                Some("commit") => 1,
                _ => 2,
            };
            if self.last_navigation.is_some_and(|last| (id, rank) <= last) {
                continue;
            }
            self.last_navigation = Some((id, rank));
            let mut data = event.clone();
            if let Some(url) = data["url"].as_str() {
                data["url"] = json!(redact_url(url));
            }
            let mut entry = EvidenceEntry::event("navigation", data);
            entry.navigation_id = Some(id);
            fresh.push(entry);
        }
        // Console: only errors reach the timeline; the cursor counts every message.
        let messages: Vec<Value> = console
            .iter()
            .map(|m| serde_json::to_value(m).unwrap_or(Value::Null))
            .collect();
        for message in self.take_new("console", &messages, console_dropped) {
            if matches!(message["level"].as_str(), Some("error" | "fatal")) {
                let at = message["timestampMs"].as_u64().unwrap_or(0);
                let mut entry = EvidenceEntry::event("console", message);
                // Console timestamps are monotonic process time, not wall clock.
                entry.at_ms = 0;
                entry.data.as_mut().unwrap()["monotonicMs"] = json!(at);
                fresh.push(entry);
            }
        }
        for entry in fresh {
            self.push(entry, now_mono_ms, now_unix_ms);
        }
    }

    fn take_new(&mut self, key: &'static str, items: &[Value], dropped: u64) -> Vec<Value> {
        let total = dropped + items.len() as u64;
        let seen = self.cursors.get(key).copied();
        let Some(seen) = seen else {
            // First harvest: everything that already happened predates the session.
            self.cursors.insert(key, total);
            return Vec::new();
        };
        // A cleared buffer (console `clear`) shrinks the total; resync without emitting.
        let seen = seen.min(total);
        self.cursors.insert(key, total);
        let new = total - seen;
        let available = (items.len() as u64).min(new);
        self.missed_events += new - available;
        items[items.len() - available as usize..].to_vec()
    }

    /// Mark the pre-session event baseline so only later events are recorded.
    pub fn baseline(&mut self, status: &Value, console: &[ConsoleMessage], console_dropped: u64) {
        for (key, dropped_key, _) in EVENT_STREAMS {
            let len = status[key].as_array().map_or(0, Vec::len) as u64;
            let dropped = status[dropped_key].as_u64().unwrap_or(0);
            self.cursors.insert(key, dropped + len);
        }
        let downloads = status["downloads"].as_array().map_or(0, Vec::len) as u64;
        self.cursors.insert(
            "downloads",
            status["downloadsDropped"].as_u64().unwrap_or(0) + downloads,
        );
        self.cursors
            .insert("console", console_dropped + console.len() as u64);
        self.last_navigation = status["navigationEvents"]
            .as_array()
            .and_then(|events| events.last())
            .map(|event| {
                let rank = match event["type"].as_str() {
                    Some("start") => 0,
                    Some("commit") => 1,
                    _ => 2,
                };
                (event["navigationId"].as_u64().unwrap_or(0), rank)
            });
    }

    pub fn counts(&self) -> Value {
        json!({
            "entries": self.entries.len(),
            "droppedEntries": self.dropped_entries,
            "frames": self.frames,
            "frameBytes": self.frame_bytes,
            "droppedFrames": self.dropped_frames,
            "frameDropReasons": self.frame_drop_reasons,
            "snapshots": self.snapshots,
            "snapshotBytes": self.snapshot_bytes,
            "droppedSnapshots": self.dropped_snapshots,
            "snapshotDropReasons": self.snapshot_drop_reasons,
            "missedEvents": self.missed_events,
        })
    }
    pub fn truncated(&self) -> bool {
        self.dropped_entries > 0
            || self.dropped_frames > 0
            || self.dropped_snapshots > 0
            || self.missed_events > 0
    }
    pub fn summary(&self) -> Value {
        json!({
            "session": self.id,
            "space": self.space,
            "active": self.active(),
            "startedAt": self.started_at_ms,
            "stoppedAt": self.stopped_at_ms,
            "config": self.config,
            "counts": self.counts(),
            "truncated": self.truncated(),
        })
    }

    /// The full `timeline.json` document (visual replay + derived re-execution plan).
    pub fn timeline_document(&self) -> Value {
        let mut doc = self.summary();
        doc["schema"] = json!(EVIDENCE_SCHEMA);
        doc["schemaVersion"] = json!(EVIDENCE_SCHEMA_VERSION);
        doc["replayKind"] = json!("visual");
        doc["replayNote"] = json!(
            "Visual replay: this timeline, its frames and index.html show what happened; \
             nothing is re-executed. See reexecution for a plan to run explicitly."
        );
        doc["limits"] = json!({
            "maxEntries": self.config.max_entries,
            "maxFrames": self.config.max_frames,
            "maxFrameBytes": self.config.max_frame_bytes,
            "maxSnapshots": self.config.max_snapshots,
            "maxSnapshotBytes": self.config.max_snapshot_bytes,
            "maxArgsBytes": MAX_EVIDENCE_ARGS_BYTES,
        });
        doc["entries"] = json!(self.entries);
        doc["reexecution"] = derive_reexecution_plan(&self.entries);
        doc
    }
}

/// Spec 050 (V01): the page after a step, from a `text` result (plain) and an
/// `interactiveOnly` `snapshot mode:"ax"` result. Keeps the visible text, URL and title
/// and one row per control (`ref`, `role`, `name`, non-default `states`), never form
/// values, geometry or CSS paths. Bounded: text, rows and names are cut and marked. A
/// half that failed keeps its error code (`textError`/`axError`). Known secrets are
/// scrubbed by the caller (`SecretValues`), like every other evidence output.
pub fn evidence_page_snapshot(text: Result<&Value, &str>, ax: Result<&Value, &str>) -> Value {
    let mut out = Map::new();
    match text {
        Ok(text) => {
            for key in ["url", "title"] {
                if let Some(value) = text[key].as_str() {
                    out.insert(key.into(), json!(value));
                }
            }
            let body = text["text"].as_str().unwrap_or("");
            out.insert(
                "text".into(),
                json!(truncate_chars(body, MAX_EVIDENCE_SNAPSHOT_TEXT_CHARS)),
            );
            if body.chars().count() > MAX_EVIDENCE_SNAPSHOT_TEXT_CHARS || text["truncated"] == true
            {
                out.insert("textTruncated".into(), json!(true));
            }
        }
        Err(code) => {
            out.insert("textError".into(), json!(code));
        }
    }
    match ax {
        Ok(ax) => {
            let nodes = ax["nodes"].as_array().map(Vec::as_slice).unwrap_or(&[]);
            let rows: Vec<Value> = nodes
                .iter()
                .take(MAX_EVIDENCE_SNAPSHOT_AX_ROWS)
                .map(|node| {
                    let mut row = Map::new();
                    for key in ["ref", "role"] {
                        row.insert(key.into(), node[key].clone());
                    }
                    let name = node["name"].as_str().unwrap_or("");
                    row.insert(
                        "name".into(),
                        json!(truncate_chars(name, MAX_EVIDENCE_SNAPSHOT_NAME_CHARS)),
                    );
                    if let Some(states) = node["states"].as_object().filter(|s| !s.is_empty()) {
                        row.insert("states".into(), Value::Object(states.clone()));
                    }
                    Value::Object(row)
                })
                .collect();
            if nodes.len() > MAX_EVIDENCE_SNAPSHOT_AX_ROWS || ax["truncated"] == true {
                out.insert("axTruncated".into(), json!(true));
            }
            out.insert("ax".into(), json!(rows));
        }
        Err(code) => {
            out.insert("axError".into(), json!(code));
        }
    }
    Value::Object(out)
}

/// Plan-step keys copied from recorded (already redacted) command args, per op.
fn plan_keys(op: &str) -> Option<&'static [&'static str]> {
    Some(match op {
        "navigate" => &["url"],
        "wait" => &["condition", "timeoutMs", "pollMs"],
        "click" => &["x", "y", "ref", "button", "clickCount", "modifiers"],
        "type" => &["text", "ref"],
        // Spec 052: a credential fill replays by name; its value was never recorded.
        "fill" => &["text", "credential", "field", "ref"],
        "login" => &["credential", "verify", "timeoutMs"],
        "clear" => &["ref"],
        "press" => &["key"],
        "select" => &["ref", "value", "label"],
        "hover" => &["x", "y", "ref"],
        "drag" => &["from", "to", "steps", "button", "modifiers"],
        "touch" => &["gesture"],
        "scrollTo" => &["x", "y", "ref", "edge"],
        "scrollBy" => &["dx", "dy"],
        // Spec 027: the code replays; `arg` was redacted and must be supplied again.
        "evaluate" => &[
            "expression",
            "function",
            "frame",
            "timeoutMs",
            "maxResultBytes",
        ],
        // Spec 032: network rules and emulation replay (inline bodies and header values
        // were redacted and must be supplied again; see PlanBuilder).
        "route" => &["action", "rule", "id"],
        "emulation" => &[
            "dpr",
            "userAgent",
            "acceptLanguage",
            "timezone",
            "colorScheme",
            "reducedMotion",
            "touch",
            "network",
            "cpuThrottling",
            "geolocation",
            "permissions",
            "reset",
        ],
        // Spec 023: assertions replay as checks (never `updateBaseline`, see PlanBuilder).
        "expect" => &["assert", "not", "timeoutMs", "pollMs"],
        "canopy" => &[
            "action",
            "verb",
            "on",
            "tools",
            "ref",
            "selector",
            "x",
            "y",
            "width",
            "height",
            "from",
            "to",
            "points",
            "anchor",
            "shape",
            "id",
            "color",
            "fill",
            "strokeWidth",
            "opacity",
            "label",
            "step",
            "text",
            "role",
            "name",
            "limit",
            "highlight",
            "draw",
            "persist",
            "frames",
            "size",
            "columns",
            "gutter",
            "maxWidth",
            "margin",
            "maxElements",
            "durationMs",
        ],
        _ => return None,
    })
}

struct PlanBuilder {
    steps: Vec<Value>,
    annotations: Vec<Value>,
    secrets: Vec<Value>,
    skipped: Vec<Value>,
    omitted: u64,
    duration_ms: u64,
}
impl PlanBuilder {
    fn add(&mut self, seq: u64, op: &str, args: &Map<String, Value>) {
        let Some(keys) = plan_keys(op) else {
            self.skipped
                .push(json!({"sourceSeq": seq, "op": op, "reason": "not a plan op"}));
            return;
        };
        if self.steps.len() >= MAX_PLAN_STEPS {
            self.omitted += 1;
            return;
        }
        let mut step = Map::new();
        step.insert("op".into(), json!(op));
        for key in keys {
            if let Some(value) = args.get(*key).filter(|v| !v.is_null()) {
                step.insert((*key).to_string(), value.clone());
            }
        }
        let mut notes = Vec::new();
        if op == "route" {
            if args.get("action").and_then(Value::as_str) == Some("list") {
                return;
            }
            let rule = &args.get("rule").cloned().unwrap_or(Value::Null);
            let fulfill = &rule["fulfill"];
            if fulfill.get("body").is_some() || fulfill.get("bodyBase64").is_some() {
                notes.push("fulfill body was redacted in the evidence; add it back");
            }
            let redacted_header = [&fulfill["headers"], &rule["continue"]["headers"]]
                .iter()
                .filter_map(|headers| headers.as_object())
                .any(|headers| !headers.is_empty());
            if redacted_header {
                notes.push("header values were redacted in the evidence; add them back");
            }
        }
        if op == "evaluate" {
            if args.get("codeTruncated") == Some(&json!(true)) {
                self.skipped.push(json!({"sourceSeq": seq, "op": op,
                    "reason": "code truncated in the evidence"}));
                return;
            }
            if args.contains_key("arg") {
                notes.push("arg was redacted in the evidence; add it back");
            }
            notes.push("needs allowEvaluate:true on the plan, the process switch and policy.evaluate allow");
        }
        // Recorded refs/revisions belong to the source document; refs may still resolve
        // after a fresh snapshot, revisions never do.
        let has_drag_ref = |value: &Map<String, Value>| {
            value
                .get("from")
                .zip(value.get("to"))
                .is_some_and(|(f, t)| f.get("ref").is_some() || t.get("ref").is_some())
        };
        if op == "expect"
            && let Some(Value::Object(assert)) = step.get_mut("assert")
        {
            assert.remove("updateBaseline");
        }
        let expect_ref = step.get("assert").is_some_and(|assert| {
            assert.get("ref").is_some()
                || assert["locator"].get("ref").is_some()
                || assert["mask"]
                    .as_array()
                    .is_some_and(|mask| mask.iter().any(|area| area.get("ref").is_some()))
        });
        let portable = !step.contains_key("ref")
            && !expect_ref
            && !has_drag_ref(&step)
            && !step
                .get("gesture")
                .and_then(Value::as_object)
                .is_some_and(|g| g.contains_key("ref") || has_drag_ref(g));
        if !portable {
            notes.push("ref from the source session; re-resolve with snapshot");
        }
        let index = self.steps.len();
        let mut secret = |kind: &str, step: &mut Map<String, Value>, key: &str| {
            let name = format!("secret_{}", self.secrets.len() + 1);
            step.insert(key.to_string(), json!(format!("${{{name}}}")));
            self.secrets.push(json!({
                "name": name,
                "valueFromSecret": name,
                "kind": kind,
                "op": op,
                "stepIndex": index,
                "sourceSeq": seq,
            }));
        };
        if matches!(op, "type" | "fill") && !step.contains_key("credential") {
            secret("text", &mut step, "text");
        }
        if op == "navigate"
            && step["url"]
                .as_str()
                .is_some_and(|u| u.contains(REDACTED) || u.contains("%5Bredacted%5D"))
        {
            secret("url", &mut step, "url");
        }
        let step = Value::Object(step);
        if serde_json::from_value::<PlanStep>(step.clone()).is_err() {
            self.skipped.push(
                json!({"sourceSeq": seq, "op": op, "reason": "not representable as a plan step"}),
            );
            return;
        }
        self.annotations.push(json!({
            "index": index,
            "sourceSeq": seq,
            "op": op,
            "effects": evidence_op_has_effects(op),
            "portable": portable,
            "notes": notes,
            "requiresEvaluate": op == "evaluate",
        }));
        self.steps.push(step);
    }
}

/// Spec 032: whether the commands right before `plan` are its own steps (recorded by the
/// engine while the plan ran): they started no earlier than the plan and their ops are the
/// plan's first steps, in order.
fn plan_steps_recorded(
    entries: &[EvidenceEntry],
    plan: &EvidenceEntry,
    args: &Map<String, Value>,
) -> bool {
    let step_ops: Vec<&str> = args
        .get("steps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|step| step.get("op").and_then(Value::as_str))
        .collect();
    let before: Vec<&EvidenceEntry> = entries
        .iter()
        .filter(|inner| inner.kind == "command" && inner.seq < plan.seq)
        .collect();
    (1..=step_ops.len().min(before.len())).rev().any(|count| {
        let run = &before[before.len() - count..];
        run.iter().all(|inner| inner.at_ms >= plan.at_ms)
            && run
                .iter()
                .zip(&step_ops)
                .all(|(inner, op)| inner.op.as_deref() == Some(*op))
    })
}

/// Derive the re-execution plan: successful recorded commands that map to F19 `plan`
/// steps, in order. Typed text and redacted URLs become `${secret_N}` variables declared
/// in `secrets` (`valueFromSecret`); their values are never part of the evidence.
pub fn derive_reexecution_plan(entries: &[EvidenceEntry]) -> Value {
    let mut builder = PlanBuilder {
        steps: Vec::new(),
        annotations: Vec::new(),
        secrets: Vec::new(),
        skipped: Vec::new(),
        omitted: 0,
        duration_ms: 0,
    };
    for entry in entries.iter().filter(|e| e.kind == "command") {
        let op = entry.op.as_deref().unwrap_or_default();
        let empty = Map::new();
        let args = entry
            .args
            .as_ref()
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        if entry.ok != Some(true) {
            builder.skipped.push(
                json!({"sourceSeq": entry.seq, "op": op, "reason": "failed in source", "code": entry.code}),
            );
            continue;
        }
        // Spec 032: the engine records each plan step as its own command, then the plan
        // (at its end, with its start time). Those concrete steps already carry the
        // substituted values; expanding the plan again would repeat them with `${name}`.
        if op == "plan" && plan_steps_recorded(entries, entry, args) {
            continue;
        }
        builder.duration_ms += entry.duration_ms.unwrap_or(0);
        match op {
            "plan" => {
                for step in args
                    .get("steps")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if let Some(step) = step.as_object() {
                        let op = step.get("op").and_then(Value::as_str).unwrap_or_default();
                        builder.add(entry.seq, op, step);
                    }
                }
            }
            "act" => {
                let Some(action) = args.get("action").and_then(Value::as_object) else {
                    continue;
                };
                let kind = action
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                builder.add(entry.seq, kind, action);
                if let Some(condition) = args.get("wait").filter(|w| !w.is_null()) {
                    let mut wait = Map::new();
                    wait.insert("condition".into(), condition.clone());
                    if let Some(timeout) = args.get("timeoutMs") {
                        wait.insert("timeoutMs".into(), timeout.clone());
                    }
                    builder.add(entry.seq, "wait", &wait);
                }
            }
            // Read-only observation is not replayed.
            "status" | "snapshot" | "find" | "audit" | "insights" | "text" | "html" | "meta"
            | "screenshot"
            | "pdf"
            | "resources" | "console" | "assets" | "frames" | "metrics" | "space.claim"
            | "space.release" => {}
            // Spec 017: a cookie import reads the user's browser secrets; it is never part
            // of a re-execution plan (the user imports again explicitly).
            "cookies" => {}
            // Spec 051 (H04): a heap snapshot holds every string of the page and needs the
            // user's policy; never part of a re-execution plan.
            "heap" => builder.skipped.push(
                json!({"sourceSeq": entry.seq, "op": op, "reason": "heap snapshots are taken explicitly"}),
            ),
            // Spec 027: a state file holds credentials; never part of a re-execution plan.
            "state" => builder.skipped.push(
                json!({"sourceSeq": entry.seq, "op": op, "reason": "state files are loaded explicitly"}),
            ),
            // Spec 015: overlay changes replay; Canopy reads do not.
            "canopy" if !evidence_command_has_effects(op, &Value::Object(args.clone())) => {}
            _ => builder.add(entry.seq, op, args),
        }
    }
    let deadline = builder
        .duration_ms
        .saturating_mul(2)
        .saturating_add(10_000)
        .clamp(1, MAX_PLAN_DEADLINE_MS);
    json!({
        "replayKind": "reexecution",
        "automatic": false,
        "note": "Re-execution is never automatic: review the steps, supply every secret as a \
                 plan variable and send the plan with the plan command to a space you choose.",
        "plan": {
            "deadlineMs": deadline,
            "stopOnError": true,
            "steps": builder.steps,
        },
        "annotations": builder.annotations,
        "secrets": builder.secrets,
        "skipped": builder.skipped,
        "truncated": builder.omitted > 0,
        "omittedSteps": builder.omitted,
        "maxSteps": MAX_PLAN_STEPS,
    })
}

fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Minimal static viewer for the visual replay. No scripts and no network: a CSP that
/// only allows local images and inline styles.
pub fn evidence_viewer_html(doc: &Value) -> String {
    let mut rows = String::new();
    for entry in doc["entries"].as_array().into_iter().flatten() {
        let kind = entry["kind"].as_str().unwrap_or_default();
        let label = entry["op"].as_str().unwrap_or(kind);
        let detail = if kind == "command" {
            entry["args"].to_string()
        } else {
            entry["data"].to_string()
        };
        let result = match (entry["ok"].as_bool(), entry["code"].as_str()) {
            (Some(true), _) => "OK".to_string(),
            (Some(false), Some(code)) => code.to_string(),
            _ => String::new(),
        };
        let frame = entry["frame"]
            .as_str()
            .map(|path| {
                let path = html_escape(path);
                format!(r#"<a href="{path}"><img src="{path}" alt="frame" loading="lazy"></a>"#)
            })
            .unwrap_or_default();
        rows.push_str(&format!(
            "<tr class=\"{kind}\"><td>{seq}</td><td>{t}</td><td>{kind}</td><td>{label}</td><td><code>{detail}</code></td><td>{result}</td><td>{frame}</td></tr>\n",
            kind = html_escape(kind),
            seq = entry["seq"],
            t = entry["tMs"],
            label = html_escape(label),
            detail = html_escape(&truncate_chars(&detail, 600)),
            result = html_escape(&result),
        ));
    }
    let counts = html_escape(&doc["counts"].to_string());
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src 'self' file:; style-src 'unsafe-inline'">
<title>Nautaz evidence {session}</title>
<style>
body{{font:14px system-ui,sans-serif;margin:16px;color:#111;background:#fff}}
table{{border-collapse:collapse;width:100%}}
td,th{{border-bottom:1px solid #ddd;padding:4px 6px;text-align:left;vertical-align:top}}
code{{white-space:pre-wrap;word-break:break-all;font-size:12px}}
img{{width:240px;height:auto;border:1px solid #ccc}}
tr.command td:nth-child(4){{font-weight:600}}
</style></head><body>
<h1>Evidence timeline</h1>
<p><strong>replayKind: visual</strong> — this page only shows recorded evidence; it never re-executes anything. The re-execution plan lives in <code>timeline.json</code> under <code>reexecution</code> (replayKind: reexecution) and must be sent to <code>plan</code> explicitly.</p>
<p>Space <code>{space}</code>, session <code>{session}</code>, schema <code>{schema}</code>. Counts: <code>{counts}</code>. Truncated: {truncated}.</p>
<table><thead><tr><th>seq</th><th>tMs</th><th>kind</th><th>op</th><th>detail</th><th>result</th><th>frame</th></tr></thead><tbody>
{rows}</tbody></table>
</body></html>
"#,
        session = html_escape(doc["session"].as_str().unwrap_or_default()),
        space = html_escape(doc["space"].as_str().unwrap_or_default()),
        schema = EVIDENCE_SCHEMA,
        truncated = doc["truncated"],
    )
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;
