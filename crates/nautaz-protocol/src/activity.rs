//! Spec 014: per-space activity log readable by agents (`activity`).
//!
//! The host records every command it answered for a space (method, outcome, error code,
//! duration, source and time) and harvests the space's page events from the redacted
//! `status` view: navigation, dialogs, popups, downloads (once finished), file choosers
//! and consent clicks. It never keeps parameters, typed text, error messages, dialog
//! texts, chosen file names or consent target texts (F38 evidence rule: the operation,
//! never its arguments). URLs come from `status`, already redacted (B5).
//!
//! Bounded per space (commands and events in separate rings, drops counted) and across
//! spaces. `seq` is the order in which an entry was recorded (the cursor); `atMs` is the
//! time of the fact itself (Unix milliseconds).

use crate::{CommandError, Provenance, Via};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

pub const MAX_ACTIVITY_COMMANDS: usize = 300;
pub const MAX_ACTIVITY_EVENTS: usize = 200;
/// Spaces with a log at once (a space beyond it evicts the least recently active one).
pub const MAX_ACTIVITY_SPACES: usize = 32;
pub const DEFAULT_ACTIVITY_LIMIT: u32 = 100;
pub const MAX_ACTIVITY_LIMIT: u32 = 500;
pub const ACTIVITY_KINDS: [&str; 9] = [
    "command",
    "navigation",
    "dialog",
    "popup",
    "download",
    "fileChooser",
    "consent",
    "login",
    "handoff",
];
/// Methods that are not recorded: reading the log must not grow it.
pub const ACTIVITY_UNRECORDED: [&str; 1] = ["activity"];

/// How a command reached the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ActivitySource {
    /// Daemon socket (`nautaz cli`, `nautaz mcp`, `nautaz gherkin`, any client).
    Socket,
    /// stdin JSONL (`--service`, the window's stdin).
    Stdin,
    /// The person at the desktop window (focus/overview run through `layout`).
    Ui,
    /// Spec 043-A: a review group repeated a navigation or a scroll in this member.
    Group,
}

impl ActivitySource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Socket => "socket",
            Self::Stdin => "stdin",
            Self::Ui => "ui",
            Self::Group => "group",
        }
    }
}

/// One recorded fact. Serialized flat: `{"seq","atMs","kind",…kind fields}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityEntry {
    pub seq: u64,
    pub at_ms: u64,
    #[serde(flatten)]
    pub detail: ActivityDetail,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ActivityDetail {
    Command {
        method: String,
        ok: bool,
        code: Option<String>,
        duration_ms: f64,
        source: ActivitySource,
        /// Spec 042-B: who sent it (`user`, a client name or `local`); attribution only.
        client: String,
        via: Via,
        /// Session id of a tagged client (`connections`), else `null`.
        connection: Option<String>,
    },
    Navigation {
        navigation_id: u64,
        #[serde(rename = "type")]
        event_type: String,
        url: String,
        error: Option<String>,
    },
    Dialog {
        event: String,
        #[serde(rename = "type")]
        dialog_type: String,
        policy: String,
        outcome: Option<String>,
    },
    Popup {
        result: String,
        disposition: String,
        url: String,
        policy: String,
        child_space: Option<String>,
        reason: Option<String>,
    },
    Download {
        state: String,
        url: String,
        mime: Option<String>,
        received_bytes: u64,
        reason: Option<String>,
    },
    FileChooser {
        mode: String,
        result: String,
        files: usize,
        reason: Option<String>,
    },
    Consent {
        action: String,
        /// How the target was given: `ref`, `selector` or `text` (never the text itself).
        target: String,
        result: String,
    },
    /// Spec 052 (C13): a `login` with a stored credential: its name, the origin it was
    /// used on and the result (`verified`, or the error code). Never a value.
    Login {
        credential: String,
        origin: Option<String>,
        verified: bool,
        code: Option<String>,
    },
    /// Spec 053: a handoff transition: the state, the agent's reason, who made it
    /// (`client`/`via`) and, once ended, how long the person had control.
    Handoff {
        state: String,
        reason: String,
        client: String,
        via: String,
        duration_ms: Option<u64>,
        withdrawn_reason: Option<String>,
    },
}

impl ActivityDetail {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Command { .. } => "command",
            Self::Navigation { .. } => "navigation",
            Self::Dialog { .. } => "dialog",
            Self::Popup { .. } => "popup",
            Self::Download { .. } => "download",
            Self::FileChooser { .. } => "fileChooser",
            Self::Consent { .. } => "consent",
            Self::Login { .. } => "login",
            Self::Handoff { .. } => "handoff",
        }
    }
}

/// Validated `activity` parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityQuery {
    pub limit: u32,
    /// `None`: the latest `limit` entries. `Some(seq)`: entries after `seq`, oldest first.
    pub since: Option<u64>,
    /// `None`: every kind.
    pub kinds: Option<Vec<String>>,
    /// Spec 042-B: `None`: every sender.
    pub from: Option<Vec<String>>,
}

impl ActivityQuery {
    pub fn new(
        limit: Option<u32>,
        since: Option<u64>,
        kinds: Option<Vec<String>>,
    ) -> Result<Self, CommandError> {
        let limit = limit.unwrap_or(DEFAULT_ACTIVITY_LIMIT);
        if !(1..=MAX_ACTIVITY_LIMIT).contains(&limit) {
            return Err(CommandError::invalid_argument(format!(
                "activity limit must be 1..={MAX_ACTIVITY_LIMIT}"
            )));
        }
        if let Some(kinds) = &kinds {
            if kinds.is_empty() {
                return Err(CommandError::invalid_argument(
                    "activity kinds must list at least one kind",
                ));
            }
            if let Some(unknown) = kinds.iter().find(|k| !ACTIVITY_KINDS.contains(&k.as_str())) {
                return Err(CommandError::invalid_argument(format!(
                    "unknown activity kind {unknown:?} (expected one of {})",
                    ACTIVITY_KINDS.join(", ")
                )));
            }
        }
        Ok(Self {
            limit,
            since,
            kinds,
            from: None,
        })
    }

    /// Spec 042-B: keep only commands whose label, channel or connection id is in `from`
    /// (page events have no sender and drop out).
    pub fn with_from(mut self, from: Option<Vec<String>>) -> Result<Self, CommandError> {
        if let Some(from) = &from {
            if from.is_empty() || from.len() > MAX_ACTIVITY_FROM {
                return Err(CommandError::invalid_argument(format!(
                    "activity from must list 1..={MAX_ACTIVITY_FROM} labels, channels or connection ids"
                )));
            }
            if from
                .iter()
                .any(|value| value.is_empty() || value.len() > crate::CLIENT_ID_MAX)
            {
                return Err(CommandError::invalid_argument(format!(
                    "activity from values must be 1..={} characters",
                    crate::CLIENT_ID_MAX
                )));
            }
        }
        self.from = from;
        Ok(self)
    }

    fn accepts(&self, entry: &ActivityEntry) -> bool {
        let kind = self
            .kinds
            .as_ref()
            .is_none_or(|kinds| kinds.iter().any(|k| k == entry.detail.kind()));
        let from = self.from.as_ref().is_none_or(|from| match &entry.detail {
            ActivityDetail::Command {
                client,
                via,
                connection,
                ..
            } => from.iter().any(|value| {
                value == client || value == via.as_str() || connection.as_ref() == Some(value)
            }),
            _ => false,
        });
        kind && from
    }
}

/// Values of `activity` `from` at once.
pub const MAX_ACTIVITY_FROM: usize = 16;

/// Page event streams of the `status` view: (array key, dropped key).
const EVENT_STREAMS: [(&str, &str); 5] = [
    ("dialogEvents", "dialogEventsDropped"),
    ("handoffEvents", "handoffEventsDropped"),
    ("popupEvents", "popupEventsDropped"),
    ("fileChooserEvents", "fileChooserEventsDropped"),
    ("consentEvents", "consentEventsDropped"),
];

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn opt_text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn navigation_rank(event_type: &str) -> u8 {
    match event_type {
        "start" => 0,
        "commit" => 1,
        _ => 2,
    }
}

/// The redacted entry of one stream item and the time of the fact.
fn event_detail(stream: &str, item: &Value, mono_now: u64, unix_now: u64) -> (u64, ActivityDetail) {
    let at = item["timestampMs"].as_u64().unwrap_or(unix_now);
    match stream {
        "dialogEvents" => (
            at,
            ActivityDetail::Dialog {
                event: text(&item["event"]),
                dialog_type: text(&item["type"]),
                policy: text(&item["policy"]),
                outcome: opt_text(&item["outcome"]),
            },
        ),
        "popupEvents" => (
            at,
            ActivityDetail::Popup {
                result: text(&item["result"]),
                disposition: text(&item["disposition"]),
                url: text(&item["url"]),
                policy: text(&item["policy"]),
                child_space: opt_text(&item["childSpace"]),
                reason: opt_text(&item["reason"]),
            },
        ),
        "handoffEvents" => {
            let state = text(&item["state"]);
            let by = match state.as_str() {
                "requested" => &item["requestedBy"],
                "taken" => &item["takenBy"],
                "returned" => &item["returnedBy"],
                _ => &item["endedBy"],
            };
            (
                at,
                ActivityDetail::Handoff {
                    state,
                    reason: text(&item["reason"]),
                    client: by["client"].as_str().unwrap_or("nautaz").to_owned(),
                    via: by["via"].as_str().unwrap_or("host").to_owned(),
                    duration_ms: item["durationMs"].as_u64(),
                    withdrawn_reason: opt_text(&item["withdrawnReason"]),
                },
            )
        }
        "fileChooserEvents" => (
            at,
            ActivityDetail::FileChooser {
                mode: text(&item["mode"]),
                result: text(&item["result"]),
                files: item["files"].as_array().map_or(0, Vec::len),
                reason: opt_text(&item["reason"]),
            },
        ),
        _ => {
            // Consent times are monotonic process milliseconds.
            let mono = item["timestampMs"].as_u64().unwrap_or(mono_now);
            let at = unix_now.saturating_sub(mono_now.saturating_sub(mono));
            let target = if !item["targetRef"].is_null() {
                "ref"
            } else if !item["targetSelector"].is_null() {
                "selector"
            } else {
                "text"
            };
            (
                at,
                ActivityDetail::Consent {
                    action: text(&item["action"]),
                    target: target.to_owned(),
                    result: text(&item["result"]),
                },
            )
        }
    }
}

impl SpaceActivity {
    fn push(&mut self, seq: u64, at_ms: u64, detail: ActivityDetail) {
        let command = matches!(detail, ActivityDetail::Command { .. });
        let (ring, dropped, max) = if command {
            (
                &mut self.commands,
                &mut self.commands_dropped,
                MAX_ACTIVITY_COMMANDS,
            )
        } else {
            (
                &mut self.events,
                &mut self.events_dropped,
                MAX_ACTIVITY_EVENTS,
            )
        };
        if ring.len() >= max {
            ring.pop_front();
            *dropped += 1;
        }
        ring.push_back(ActivityEntry { seq, at_ms, detail });
        self.last_seq = seq;
    }

    /// New items of a stream: (dropped + listed) totals against the cursor.
    fn take_new<'a>(&mut self, key: &'static str, items: &'a [Value], dropped: u64) -> &'a [Value] {
        let total = dropped + items.len() as u64;
        // A shrinking total (cleared buffer) resyncs without emitting.
        let seen = self.cursors.get(key).copied().unwrap_or(0).min(total);
        self.cursors.insert(key, total);
        let new = total - seen;
        let available = (items.len() as u64).min(new);
        self.missed += new - available;
        &items[items.len() - available as usize..]
    }
}

#[derive(Debug, Default)]
struct SpaceActivity {
    commands: VecDeque<ActivityEntry>,
    events: VecDeque<ActivityEntry>,
    commands_dropped: u64,
    events_dropped: u64,
    /// Event streams already harvested: total seen (dropped + listed) per stream.
    cursors: BTreeMap<&'static str, u64>,
    /// Events evicted by the engine before a harvest could see them.
    missed: u64,
    last_navigation: Option<(u64, u8)>,
    last_seq: u64,
}

/// Activity of every live space, owned by the host.
#[derive(Debug, Default)]
pub struct ActivityLog {
    spaces: HashMap<String, SpaceActivity>,
    next_seq: u64,
}

impl ActivityLog {
    /// Records one answered command of `space`. Unrecorded methods are ignored.
    #[allow(clippy::too_many_arguments)]
    pub fn record_command(
        &mut self,
        space: &str,
        at_ms: u64,
        source: ActivitySource,
        method: &str,
        ok: bool,
        code: Option<&str>,
        duration_ms: f64,
    ) {
        let provenance = crate::provenance(source, None);
        self.record_command_from(
            space,
            at_ms,
            source,
            &provenance,
            method,
            ok,
            code,
            duration_ms,
        );
    }

    /// Spec 042-B: [`Self::record_command`] with the sender of the command.
    #[allow(clippy::too_many_arguments)]
    pub fn record_command_from(
        &mut self,
        space: &str,
        at_ms: u64,
        source: ActivitySource,
        provenance: &Provenance,
        method: &str,
        ok: bool,
        code: Option<&str>,
        duration_ms: f64,
    ) {
        if ACTIVITY_UNRECORDED.contains(&method) {
            return;
        }
        let seq = self.next();
        self.space(space).push(
            seq,
            at_ms,
            ActivityDetail::Command {
                method: method.to_owned(),
                ok,
                code: code.map(str::to_owned),
                duration_ms,
                source,
                client: provenance.client.clone(),
                via: provenance.via,
                connection: provenance.connection.clone(),
            },
        );
    }

    /// Spec 052 (C13): the outcome of a `login` of `space` (from its result or error).
    pub fn record_login(&mut self, space: &str, at_ms: u64, result: &Result<Value, CommandError>) {
        let detail = match result {
            Ok(value) => ActivityDetail::Login {
                credential: text(&value["credential"]),
                origin: opt_text(&value["origin"]),
                verified: value["verified"] == true,
                code: None,
            },
            Err(error) => {
                let details = error.details.clone().unwrap_or(Value::Null);
                ActivityDetail::Login {
                    credential: text(&details["credential"]),
                    origin: opt_text(&details["origin"]),
                    verified: false,
                    code: Some(error.code.clone()),
                }
            }
        };
        // A login refused before any credential was named in its answer (policy, lease,
        // arguments) is only its command row.
        if matches!(&detail, ActivityDetail::Login { credential, .. } if credential.is_empty()) {
            return;
        }
        let seq = self.next();
        self.space(space).push(seq, at_ms, detail);
    }

    fn next(&mut self) -> u64 {
        self.next_seq += 1;
        self.next_seq
    }

    /// Log of `space`, creating it (and evicting the least recently active space when full).
    fn space(&mut self, space: &str) -> &mut SpaceActivity {
        if !self.spaces.contains_key(space)
            && self.spaces.len() >= MAX_ACTIVITY_SPACES
            && let Some(victim) = self
                .spaces
                .iter()
                .min_by_key(|(_, log)| log.last_seq)
                .map(|(id, _)| id.clone())
        {
            self.spaces.remove(&victim);
        }
        self.spaces.entry(space.to_owned()).or_default()
    }

    /// Adds the page events of `space` that appeared in its `status` view since the last
    /// harvest. Consent times are monotonic in the engine: converted with the clocks.
    pub fn harvest(&mut self, space: &str, status: &Value, mono_now_ms: u64, unix_now_ms: u64) {
        let mut fresh: Vec<(u64, ActivityDetail)> = Vec::new();
        let log = self.space(space);
        for (key, dropped_key) in EVENT_STREAMS {
            let items = status[key]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let dropped = status[dropped_key].as_u64().unwrap_or(0);
            for item in log.take_new(key, items, dropped) {
                fresh.push(event_detail(key, item, mono_now_ms, unix_now_ms));
            }
        }
        // Downloads mutate in place: one entry once a record reaches a terminal state.
        let downloads = status["downloads"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let dropped = status["downloadsDropped"].as_u64().unwrap_or(0);
        let total = dropped + downloads.len() as u64;
        let mut cursor = log
            .cursors
            .get("downloads")
            .copied()
            .unwrap_or(0)
            .min(total);
        if cursor < dropped {
            log.missed += dropped - cursor;
            cursor = dropped;
        }
        while cursor < total {
            let record = &downloads[(cursor - dropped) as usize];
            if record["state"] == "inProgress" {
                break;
            }
            fresh.push((
                record["finishedAt"]
                    .as_u64()
                    .or(record["startedAt"].as_u64())
                    .unwrap_or(unix_now_ms),
                ActivityDetail::Download {
                    state: text(&record["state"]),
                    url: text(&record["url"]),
                    mime: opt_text(&record["mime"]),
                    received_bytes: record["receivedBytes"].as_u64().unwrap_or(0),
                    reason: opt_text(&record["reason"]),
                },
            ));
            cursor += 1;
        }
        log.cursors.insert("downloads", cursor);
        // Navigation events have no dropped counter: ordered by (navigationId, type).
        for event in status["navigationEvents"].as_array().into_iter().flatten() {
            let id = event["navigationId"].as_u64().unwrap_or(0);
            let event_type = text(&event["type"]);
            let key = (id, navigation_rank(&event_type));
            if log.last_navigation.is_some_and(|last| key <= last) {
                continue;
            }
            log.last_navigation = Some(key);
            fresh.push((
                event["atMs"].as_u64().unwrap_or(unix_now_ms),
                ActivityDetail::Navigation {
                    navigation_id: id,
                    event_type,
                    url: text(&event["url"]),
                    error: opt_text(&event["error"]),
                },
            ));
        }
        for (at, detail) in fresh {
            let seq = self.next();
            if let Some(log) = self.spaces.get_mut(space) {
                log.push(seq, at, detail);
            }
        }
    }

    /// Drops the log of a closed space.
    pub fn remove(&mut self, space: &str) {
        self.spaces.remove(space);
    }

    /// Keeps only the logs of `ids` (live spaces).
    pub fn retain(&mut self, ids: &HashSet<&str>) {
        self.spaces.retain(|id, _| ids.contains(id.as_str()));
    }

    /// Last `seq` recorded for `space` (0 = nothing): cheap change detection.
    pub fn last_seq(&self, space: &str) -> u64 {
        self.spaces.get(space).map_or(0, |log| log.last_seq)
    }

    /// Entries of `space` matching `query`, in `seq` order.
    pub fn entries(&self, space: &str, query: &ActivityQuery) -> (Vec<ActivityEntry>, bool) {
        let Some(log) = self.spaces.get(space) else {
            return (Vec::new(), false);
        };
        let mut matching: Vec<&ActivityEntry> = log
            .commands
            .iter()
            .chain(log.events.iter())
            .filter(|e| query.accepts(e) && query.since.is_none_or(|since| e.seq > since))
            .collect();
        matching.sort_by_key(|e| e.seq);
        let limit = query.limit as usize;
        let more = matching.len() > limit;
        let chosen: Vec<ActivityEntry> = if query.since.is_some() {
            matching.into_iter().take(limit).cloned().collect()
        } else {
            let skip = matching.len().saturating_sub(limit);
            matching.into_iter().skip(skip).cloned().collect()
        };
        // `more`: matching entries left out (newer with `since`, older without).
        (chosen, more)
    }

    /// `activity` result for `space`.
    pub fn query(&self, space: &str, query: &ActivityQuery) -> Value {
        let (entries, more) = self.entries(space, query);
        let log = self.spaces.get(space);
        let next_cursor = entries.last().map(|e| e.seq).or(query.since).unwrap_or(0);
        json!({
            "space": space,
            "entries": entries,
            "nextCursor": next_cursor,
            "more": more,
            "total": log.map_or(0, |l| l.commands.len() + l.events.len()),
            "commandsDropped": log.map_or(0, |l| l.commands_dropped),
            "eventsDropped": log.map_or(0, |l| l.events_dropped),
            "eventsMissed": log.map_or(0, |l| l.missed),
            "capacity": {"commands": MAX_ACTIVITY_COMMANDS, "events": MAX_ACTIVITY_EVENTS},
            "kinds": query.kinds.clone().unwrap_or_else(|| ACTIVITY_KINDS.iter().map(|k| (*k).to_owned()).collect()),
            "from": query.from,
            "redaction": "no parameters, typed text, error messages, dialog texts, file names or consent texts; URLs redacted as in status",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CLIENT_ID_MAX, ClientTag, provenance};

    fn all() -> ActivityQuery {
        ActivityQuery::new(Some(MAX_ACTIVITY_LIMIT), None, None).unwrap()
    }

    fn status_with(events: Value) -> Value {
        let mut base = json!({
            "navigationEvents": [], "dialogEvents": [], "dialogEventsDropped": 0,
            "popupEvents": [], "popupEventsDropped": 0, "downloads": [], "downloadsDropped": 0,
            "fileChooserEvents": [], "fileChooserEventsDropped": 0,
            "consentEvents": [], "consentEventsDropped": 0
        });
        for (k, v) in events.as_object().unwrap() {
            base[k] = v.clone();
        }
        base
    }

    #[test]
    fn spec014_activity_query_validation() {
        let q = ActivityQuery::new(None, None, None).unwrap();
        assert_eq!(q.limit, DEFAULT_ACTIVITY_LIMIT);
        assert_eq!(q.since, None);
        assert_eq!(q.kinds, None);
        for bad in [Some(0), Some(MAX_ACTIVITY_LIMIT + 1)] {
            assert_eq!(
                ActivityQuery::new(bad, None, None).unwrap_err().code,
                "INVALID_ARGUMENT"
            );
        }
        let q = ActivityQuery::new(None, Some(5), Some(vec!["dialog".into(), "command".into()]))
            .unwrap();
        assert_eq!(q.kinds.unwrap(), vec!["dialog", "command"]);
        let err = ActivityQuery::new(None, None, Some(vec!["params".into()])).unwrap_err();
        assert_eq!(err.code, "INVALID_ARGUMENT");
        assert!(err.message.contains("params"));
        assert!(ActivityQuery::new(None, None, Some(vec![])).is_err());
    }

    #[test]
    fn spec014_activity_commands_are_bounded_per_space_and_keep_no_parameters() {
        let mut log = ActivityLog::default();
        log.record_command("a", 10, ActivitySource::Socket, "navigate", true, None, 3.5);
        log.record_command(
            "b",
            11,
            ActivitySource::Stdin,
            "click",
            false,
            Some("NO_TARGET"),
            1.0,
        );
        // Reading the log is never recorded.
        log.record_command("a", 12, ActivitySource::Socket, "activity", true, None, 0.1);
        let (a, _) = log.entries("a", &all());
        assert_eq!(a.len(), 1);
        let entry = serde_json::to_value(&a[0]).unwrap();
        assert_eq!(
            entry,
            json!({"seq": 1, "atMs": 10, "kind": "command", "method": "navigate", "ok": true,
                   "code": null, "durationMs": 3.5, "source": "socket",
                   "client": "local", "via": "socket", "connection": null})
        );
        let (b, _) = log.entries("b", &all());
        assert_eq!(b[0].detail.kind(), "command");
        assert!(
            matches!(&b[0].detail, ActivityDetail::Command { code: Some(c), source: ActivitySource::Stdin, .. } if c == "NO_TARGET")
        );
        assert!(log.entries("c", &all()).0.is_empty());
        for i in 0..(MAX_ACTIVITY_COMMANDS + 7) {
            log.record_command(
                "a",
                100 + i as u64,
                ActivitySource::Ui,
                "status",
                true,
                None,
                0.0,
            );
        }
        let result = log.query("a", &all());
        assert_eq!(result["commandsDropped"], json!(8));
        assert_eq!(result["total"], json!(MAX_ACTIVITY_COMMANDS));
        assert_eq!(
            result["entries"].as_array().unwrap().len(),
            MAX_ACTIVITY_COMMANDS
        );
        log.remove("a");
        assert!(log.entries("a", &all()).0.is_empty());
        assert_eq!(log.last_seq("a"), 0);
        assert!(log.last_seq("b") > 0);
    }

    #[test]
    fn s042b_c04_activity_records_provenance_and_filters_by_it() {
        let mut log = ActivityLog::default();
        let claude = ClientTag {
            id: "m-1".into(),
            kind: "mcp".into(),
            name: Some("claude-code".into()),
            version: None,
        }
        .sanitize()
        .unwrap();
        let codex = ClientTag {
            id: "m-2".into(),
            kind: "mcp".into(),
            name: Some("codex-mcp-client".into()),
            version: None,
        }
        .sanitize()
        .unwrap();
        let a = provenance(ActivitySource::Socket, Some(&claude));
        let b = provenance(ActivitySource::Socket, Some(&codex));
        let user = provenance(ActivitySource::Ui, None);
        log.record_command_from(
            "s",
            1,
            ActivitySource::Socket,
            &a,
            "navigate",
            true,
            None,
            1.0,
        );
        log.record_command_from("s", 2, ActivitySource::Socket, &b, "click", true, None, 1.0);
        log.record_command_from("s", 3, ActivitySource::Ui, &user, "type", true, None, 1.0);
        log.harvest(
            "s",
            &status_with(json!({"navigationEvents": [{"navigationId": 1, "type": "start", "url": "https://a.test/", "atMs": 4}]})),
            0,
            0,
        );
        let (all_entries, _) = log.entries("s", &all());
        let entry = serde_json::to_value(&all_entries[0]).unwrap();
        assert_eq!(entry["client"], "claude-code");
        assert_eq!(entry["via"], "mcp");
        assert_eq!(entry["connection"], "m-1");
        assert_eq!(entry["source"], "socket");
        let labels: std::collections::BTreeSet<String> = all_entries
            .iter()
            .filter_map(|e| match &e.detail {
                ActivityDetail::Command { client, .. } => Some(client.clone()),
                _ => None,
            })
            .collect();
        // Two agents and the person: three distinct provenances.
        assert_eq!(labels.len(), 3);
        // `from` matches a label, a channel or a connection id; page events drop out.
        let from = |values: &[&str]| {
            ActivityQuery::new(None, None, None)
                .unwrap()
                .with_from(Some(values.iter().map(|v| (*v).to_owned()).collect()))
                .unwrap()
        };
        let methods = |q: &ActivityQuery| -> Vec<String> {
            log.entries("s", q)
                .0
                .iter()
                .map(|e| match &e.detail {
                    ActivityDetail::Command { method, .. } => method.clone(),
                    other => other.kind().to_owned(),
                })
                .collect()
        };
        assert_eq!(methods(&from(&["claude-code"])), ["navigate"]);
        assert_eq!(methods(&from(&["m-2"])), ["click"]);
        assert_eq!(methods(&from(&["user"])), ["type"]);
        assert_eq!(methods(&from(&["mcp"])), ["navigate", "click"]);
        assert_eq!(methods(&from(&["user", "m-1"])), ["navigate", "type"]);
        assert_eq!(methods(&all()).len(), 4);
        assert_eq!(
            ActivityQuery::new(None, None, None)
                .unwrap()
                .with_from(Some(vec![]))
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        let too_long = "x".repeat(CLIENT_ID_MAX + 1);
        assert!(
            ActivityQuery::new(None, None, None)
                .unwrap()
                .with_from(Some(vec![too_long]))
                .is_err()
        );
        let result = log.query("s", &from(&["user"]));
        assert_eq!(result["from"], json!(["user"]));
    }

    #[test]
    fn spec014_activity_spaces_are_bounded() {
        let mut log = ActivityLog::default();
        for i in 0..(MAX_ACTIVITY_SPACES + 3) {
            log.record_command(
                &format!("s{i}"),
                i as u64,
                ActivitySource::Socket,
                "status",
                true,
                None,
                0.0,
            );
        }
        assert_eq!(log.spaces.len(), MAX_ACTIVITY_SPACES);
        // The least recently active spaces were evicted; the newest stay.
        assert!(log.entries("s0", &all()).0.is_empty());
        assert_eq!(
            log.entries(&format!("s{}", MAX_ACTIVITY_SPACES + 2), &all())
                .0
                .len(),
            1
        );
        log.retain(&HashSet::from(["s34"]));
        assert_eq!(log.spaces.len(), 1);
    }

    #[test]
    fn spec014_activity_cursor_and_kind_filter() {
        let mut log = ActivityLog::default();
        for i in 0..10u64 {
            log.record_command("s", i, ActivitySource::Socket, "status", true, None, 0.0);
        }
        log.harvest(
            "s",
            &status_with(
                json!({"dialogEvents": [{"timestampMs": 50, "event": "opened", "type": "alert",
                "message": "secret dialog text", "url": "https://a.test/", "policy": "manual"}]}),
            ),
            0,
            0,
        );
        // Without since: the latest `limit`, in seq order.
        let q = ActivityQuery::new(Some(3), None, None).unwrap();
        let result = log.query("s", &q);
        let seqs: Vec<u64> = result["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["seq"].as_u64().unwrap())
            .collect();
        assert_eq!(seqs, vec![9, 10, 11]);
        assert_eq!(result["nextCursor"], json!(11));
        // Older entries were left out.
        assert_eq!(result["more"], json!(true));
        // Paging forward with since.
        let q = ActivityQuery::new(Some(4), Some(0), None).unwrap();
        let page = log.query("s", &q);
        assert_eq!(page["entries"].as_array().unwrap().len(), 4);
        assert_eq!(page["nextCursor"], json!(4));
        assert_eq!(page["more"], json!(true));
        let q = ActivityQuery::new(Some(100), Some(4), None).unwrap();
        let rest = log.query("s", &q);
        assert_eq!(rest["entries"].as_array().unwrap().len(), 7);
        assert_eq!(rest["more"], json!(false));
        // Nothing new: same cursor back.
        let q = ActivityQuery::new(None, Some(11), None).unwrap();
        let empty = log.query("s", &q);
        assert!(empty["entries"].as_array().unwrap().is_empty());
        assert_eq!(empty["nextCursor"], json!(11));
        // Kinds.
        let q = ActivityQuery::new(None, None, Some(vec!["dialog".into()])).unwrap();
        let dialogs = log.query("s", &q);
        let entries = dialogs["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["kind"], "dialog");
        assert_eq!(entries[0]["atMs"], 50);
        // The dialog text is not kept.
        assert!(!dialogs.to_string().contains("secret dialog text"));
    }

    #[test]
    fn spec014_activity_harvest_adds_each_event_once_and_redacts_fields() {
        let mut log = ActivityLog::default();
        let mut status = status_with(json!({
            "navigationEvents": [
                {"navigationId": 1, "type": "start", "url": "https://a.test/?token=[redacted]", "atMs": 1000},
                {"navigationId": 1, "type": "commit", "url": "https://a.test/", "atMs": 1010}
            ],
            "popupEvents": [{"timestampMs": 1100, "url": "https://p.test/", "disposition": "newForegroundTab",
                "targetName": "x", "userGesture": true, "policy": "child", "result": "child", "childSpace": "s2", "reason": null}],
            "downloads": [
                {"id": 1, "url": "https://a.test/f.pdf", "filename": "private-name.pdf", "path": "/home/u/dl/private-name.pdf",
                 "mime": "application/pdf", "state": "inProgress", "receivedBytes": 10, "startedAt": 1200, "finishedAt": null}
            ],
            "fileChooserEvents": [{"timestampMs": 1300, "mode": "open", "result": "accepted",
                "files": ["/home/u/uploads/cv-private.pdf"], "reason": null}],
            "consentEvents": [{"timestampMs": 500, "action": "reject", "target": "button \"Reject all\"",
                "targetRef": null, "targetSelector": "#reject", "targetText": null, "url": "https://a.test/",
                "navigationId": 1, "result": "clicked"}]
        }));
        // Monotonic 500 ms when monotonic now is 1000 and Unix now is 9000 → 8500.
        log.harvest("s", &status, 1000, 9000);
        log.harvest("s", &status, 1000, 9000);
        let (entries, _) = log.entries("s", &all());
        let kinds: Vec<&str> = entries.iter().map(|e| e.detail.kind()).collect();
        // The in-progress download waits for its terminal state.
        assert_eq!(
            kinds,
            vec![
                "popup",
                "fileChooser",
                "consent",
                "navigation",
                "navigation"
            ]
        );
        let dumped = serde_json::to_string(&entries).unwrap();
        for secret in [
            "private-name",
            "cv-private",
            "Reject all",
            "#reject",
            "token=abc",
        ] {
            assert!(!dumped.contains(secret), "{secret} leaked: {dumped}");
        }
        let consent = entries
            .iter()
            .find(|e| e.detail.kind() == "consent")
            .unwrap();
        assert_eq!(consent.at_ms, 8500);
        assert!(
            matches!(&consent.detail, ActivityDetail::Consent { target, .. } if target == "selector")
        );
        let chooser = entries
            .iter()
            .find(|e| e.detail.kind() == "fileChooser")
            .unwrap();
        assert!(matches!(
            chooser.detail,
            ActivityDetail::FileChooser { files: 1, .. }
        ));
        let nav = &entries[3];
        assert_eq!(nav.at_ms, 1000);
        // New navigation events and the finished download appear once.
        status["navigationEvents"].as_array_mut().unwrap().push(
            json!({"navigationId": 1, "type": "finish", "url": "https://a.test/", "atMs": 1500}),
        );
        status["downloads"][0]["state"] = json!("complete");
        status["downloads"][0]["receivedBytes"] = json!(99);
        status["downloads"][0]["finishedAt"] = json!(1600);
        log.harvest("s", &status, 1000, 9000);
        log.harvest("s", &status, 1000, 9000);
        let (entries, _) = log.entries("s", &all());
        assert_eq!(entries.len(), 7);
        let download = entries
            .iter()
            .find(|e| e.detail.kind() == "download")
            .unwrap();
        assert_eq!(download.at_ms, 1600);
        assert!(
            matches!(&download.detail, ActivityDetail::Download { state, received_bytes: 99, .. } if state == "complete")
        );
        // The engine's bounded list rotated: earlier events evicted before a harvest count as missed.
        status["popupEventsDropped"] = json!(5);
        status["popupEvents"] = json!([]);
        log.harvest("s", &status, 1000, 9000);
        assert_eq!(log.query("s", &all())["eventsMissed"], json!(4));
    }

    #[test]
    fn spec014_activity_events_are_bounded_separately_from_commands() {
        let mut log = ActivityLog::default();
        let events: Vec<Value> = (0..(MAX_ACTIVITY_EVENTS + 5))
            .map(|i| json!({"timestampMs": i, "event": "opened", "type": "alert", "message": "", "url": "", "policy": "accept"}))
            .collect();
        log.harvest("s", &status_with(json!({"dialogEvents": events})), 0, 0);
        log.record_command("s", 1, ActivitySource::Socket, "navigate", true, None, 1.0);
        let result = log.query("s", &all());
        assert_eq!(result["eventsDropped"], json!(5));
        assert_eq!(result["commandsDropped"], json!(0));
        assert_eq!(result["total"], json!(MAX_ACTIVITY_EVENTS + 1));
        assert_eq!(
            result["capacity"],
            json!({"commands": MAX_ACTIVITY_COMMANDS, "events": MAX_ACTIVITY_EVENTS})
        );
    }
}
