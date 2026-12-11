//! Spec 051 (H01, H02, H04): JavaScript heap snapshots.
//!
//! `heap snapshot` writes a Chrome `.heapsnapshot` (DevTools `HeapProfiler`) to the `heap`
//! artifact folder and answers a summary computed here: total and reachable size, node
//! count, constructors by self size and detached DOM nodes. `heap compare` diffs two
//! summaries of the same space. A snapshot holds every string of the page, secrets
//! included: taking one needs `policy heap:"allow"` (deny by default, lease-gated, never
//! over MCP), the summary never carries a string value or an edge name, and the file never
//! travels in the `share` report profile.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Read;

/// Largest `.heapsnapshot` summarized (and kept): above it the engine stops writing and
/// answers `HEAP_TOO_LARGE`. Parsing keeps the node, edge and string arrays in memory
/// (about 8 bytes per number), so this also bounds the memory of a summary.
pub const MAX_HEAP_SNAPSHOT_BYTES: u64 = 512 * 1024 * 1024;
pub const DEFAULT_HEAP_TOP: u32 = 20;
pub const MAX_HEAP_TOP: u32 = 100;
/// Snapshots remembered per space for `compare`/`list` (oldest dropped first).
pub const MAX_HEAP_SNAPSHOTS: usize = 8;
/// Detached DOM node ids kept per summary to find the new ones in `compare`.
pub const MAX_DETACHED_IDS: usize = 10_000;
pub const MAX_HEAP_NAME_CHARS: usize = 40;
/// Longest constructor name shown (DevTools names can embed a URL).
pub const MAX_HEAP_CONSTRUCTOR_CHARS: usize = 200;

/// `policy.heap`: `deny` (default) | `allow`.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HeapPolicy {
    #[default]
    Deny,
    Allow,
}
impl HeapPolicy {
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value {
            "deny" => Ok(Self::Deny),
            "allow" => Ok(Self::Allow),
            other => Err(CommandError::invalid_argument(format!(
                "heap must be deny or allow, got {other:?}"
            ))),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Deny => "deny",
            Self::Allow => "allow",
        }
    }
}

/// H04: the space policy decides `heap snapshot` (`POLICY_DENY` by default).
pub fn heap_allowed(policy: HeapPolicy) -> Result<(), CommandError> {
    match policy {
        HeapPolicy::Allow => Ok(()),
        HeapPolicy::Deny => Err(CommandError::new(
            "POLICY_DENY",
            "heap snapshots are denied in this space (a snapshot holds every string of the \
             page, secrets included); the user can allow them with `nautaz cli policy` \
             ({\"heap\":\"allow\"}); never through MCP",
        )),
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum HeapAction {
    /// Take a snapshot (`policy heap:"allow"`, lease-gated): file + summary.
    Snapshot,
    /// Diff two snapshots of the space (`before`, `after`: ids or names).
    Compare,
    /// The snapshots remembered for the space.
    List,
}
impl HeapAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Snapshot => "snapshot",
            Self::Compare => "compare",
            Self::List => "list",
        }
    }
}

/// The `heap` command.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HeapQuery {
    pub space: String,
    pub action: HeapAction,
    /// `snapshot`: a label to find it later (letters, digits, `-`, `_`, `.`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `compare`: the earlier snapshot (id or name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// `compare`: the later snapshot (id or name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// Constructors listed (1..=[`MAX_HEAP_TOP`], default [`DEFAULT_HEAP_TOP`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<String>,
}
impl HeapQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if self.space.is_empty() || self.space.len() > 128 {
            return Err(CommandError::invalid_argument(
                "heap requires a space (1-128 characters)",
            ));
        }
        if let Some(top) = self.top
            && !(1..=MAX_HEAP_TOP).contains(&top)
        {
            return Err(CommandError::invalid_argument(format!(
                "top must be 1..={MAX_HEAP_TOP}"
            )));
        }
        let action = self.action.as_str();
        let only = |field: &str, allowed: bool, present: bool| {
            if present && !allowed {
                Err(CommandError::invalid_argument(format!(
                    "{field} is not valid with heap {action}"
                )))
            } else {
                Ok(())
            }
        };
        let snapshot = self.action == HeapAction::Snapshot;
        let compare = self.action == HeapAction::Compare;
        only("name", snapshot, self.name.is_some())?;
        only("before", compare, self.before.is_some())?;
        only("after", compare, self.after.is_some())?;
        only("top", snapshot || compare, self.top.is_some())?;
        if compare && (self.before.is_none() || self.after.is_none()) {
            return Err(CommandError::invalid_argument(
                "heap compare needs before and after (snapshot ids or names)",
            ));
        }
        for name in [&self.name, &self.before, &self.after]
            .into_iter()
            .flatten()
        {
            validate_heap_name(name)?;
        }
        Ok(())
    }
    /// Only taking a snapshot changes anything (it also needs `policy heap:"allow"`).
    pub fn requires_lease(&self) -> bool {
        self.action == HeapAction::Snapshot
    }
    pub fn top(&self) -> u32 {
        self.top.unwrap_or(DEFAULT_HEAP_TOP)
    }
}

/// A snapshot label or id: 1..=40 letters, digits, `-`, `_` or `.`, not starting with `.`.
pub fn validate_heap_name(name: &str) -> Result<(), CommandError> {
    let valid = !name.is_empty()
        && name.chars().count() <= MAX_HEAP_NAME_CHARS
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if valid {
        Ok(())
    } else {
        Err(CommandError::invalid_argument(format!(
            "heap snapshot names are 1..={MAX_HEAP_NAME_CHARS} letters, digits, `-`, `_` or `.` (not starting with `.`), got {name:?}"
        )))
    }
}

/// One row of the summary: the DevTools "Summary" grouping (constructor name, or
/// `(string)`, `Function`, `(array)`, `(compiled code)`, `(system)`…).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeapConstructor {
    pub name: String,
    pub count: u64,
    pub self_size: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetachedGroup {
    pub name: String,
    pub count: u64,
    pub self_size: u64,
}

/// Detached DOM nodes: named `Detached <Element>` by Blink, or marked by the
/// `detachedness` node field (2 = detached) in newer snapshots.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetachedNodes {
    pub count: u64,
    pub groups: Vec<DetachedGroup>,
    /// Node id → constructor name (V8 node ids are stable within one page session), so
    /// `compare` can tell the new ones. At most [`MAX_DETACHED_IDS`].
    pub ids: BTreeMap<u64, String>,
    pub ids_truncated: bool,
}
impl DetachedNodes {
    fn to_json(&self, top: u32) -> Value {
        json!({
            "count": self.count,
            "groups": self.groups.iter().take(top as usize).collect::<Vec<_>>(),
            "groupsTotal": self.groups.len(),
        })
    }
}

/// What `heap snapshot` answers (and what the engine keeps per space for `compare`).
/// Never a string value nor an edge name: only constructor names, counts and sizes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeapSummary {
    pub node_count: u64,
    pub edge_count: u64,
    /// Self size of every node in the file.
    pub total_size: u64,
    /// Nodes reachable from the root through non-weak edges (what DevTools lists).
    pub reachable_count: u64,
    pub reachable_size: u64,
    /// Reachable nodes grouped by constructor, largest self size first.
    pub constructors: Vec<HeapConstructor>,
    pub detached: DetachedNodes,
}
impl HeapSummary {
    pub fn to_json(&self, top: u32) -> Value {
        json!({
            "nodeCount": self.node_count,
            "edgeCount": self.edge_count,
            "totalSize": self.total_size,
            "reachableCount": self.reachable_count,
            "reachableSize": self.reachable_size,
            "constructors": self.constructors.iter().take(top as usize).collect::<Vec<_>>(),
            "constructorsTotal": self.constructors.len(),
            "detached": self.detached.to_json(top),
            "retainers": {"available": false, "reason": "not computed (spec 051 H03)"},
        })
    }
}

#[derive(Deserialize)]
struct RawMeta {
    node_fields: Vec<String>,
    node_types: Vec<Value>,
    edge_fields: Vec<String>,
    edge_types: Vec<Value>,
}
#[derive(Deserialize)]
struct RawHeader {
    meta: RawMeta,
}
#[derive(Deserialize)]
struct RawSnapshot {
    snapshot: RawHeader,
    nodes: Vec<u64>,
    edges: Vec<u64>,
    strings: Vec<String>,
}

fn invalid_snapshot(message: impl Into<String>) -> CommandError {
    CommandError::new("HEAP_SNAPSHOT_INVALID", message.into())
}

fn field(fields: &[String], name: &str) -> Result<usize, CommandError> {
    fields
        .iter()
        .position(|f| f == name)
        .ok_or_else(|| invalid_snapshot(format!("snapshot meta lacks the {name:?} field")))
}

fn type_names(types: &[Value], index: usize) -> Result<Vec<String>, CommandError> {
    types
        .get(index)
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|t| t.as_str().unwrap_or_default().to_string())
                .collect()
        })
        .ok_or_else(|| invalid_snapshot("snapshot meta lacks the type names"))
}

/// The DevTools "Summary" group of a node type (devtools-frontend HeapSnapshot.ts
/// `getNodeClassIndex`): `Some("")` = named by the node, `None` = not listed (synthetic
/// roots), otherwise `(system)`, `(compiled code)`, `Function`, `RegExp` or `(<type>)`.
fn group_for_type(node_type: &str) -> Option<String> {
    Some(match node_type {
        "object" | "native" => String::new(),
        "synthetic" => return None,
        "hidden" => "(system)".to_string(),
        "code" => "(compiled code)".to_string(),
        "closure" => "Function".to_string(),
        "regexp" => "RegExp".to_string(),
        other => format!("({other})"),
    })
}

/// DevTools trims a DOM node name with attributes (`<div class="row">`) to its tag
/// (`<div>`); attribute values (page data) never reach the summary.
fn devtools_class_name(name: &str) -> String {
    match name.strip_prefix('<').and_then(|_| name.find(' ')) {
        Some(space) => format!("{}>", &name[..space]),
        None => name.to_string(),
    }
}

/// A constructor name safe to show: URLs lose their query and fragment, known secrets
/// are scrubbed and the name is bounded.
fn safe_name(name: &str, secrets: &SecretValues) -> String {
    let name = if name.contains("://") {
        name.split(' ')
            .map(|token| match url::Url::parse(token) {
                Ok(mut parsed) if token.contains("://") => {
                    parsed.set_query(None);
                    parsed.set_fragment(None);
                    let _ = parsed.set_password(None);
                    let _ = parsed.set_username("");
                    parsed.to_string()
                }
                _ => token.to_string(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        name.to_string()
    };
    let name = secrets.scrub(&name);
    if name.chars().count() > MAX_HEAP_CONSTRUCTOR_CHARS {
        let mut cut: String = name.chars().take(MAX_HEAP_CONSTRUCTOR_CHARS).collect();
        cut.push('…');
        cut
    } else {
        name
    }
}

/// H01: summary of a `.heapsnapshot` read from `reader`. `bytes` is the file size (the
/// cap is checked before reading; the reader is also bounded). String nodes are grouped
/// as `(string)` and their values never leave this function, nor do edge names.
pub fn summarize_heap_snapshot<R: Read>(
    reader: R,
    bytes: u64,
    secrets: &SecretValues,
) -> Result<HeapSummary, CommandError> {
    if bytes > MAX_HEAP_SNAPSHOT_BYTES {
        return Err(heap_too_large(bytes));
    }
    let reader = std::io::BufReader::new(reader.take(MAX_HEAP_SNAPSHOT_BYTES + 1));
    let raw: RawSnapshot = serde_json::from_reader(reader)
        .map_err(|error| invalid_snapshot(format!("not a heap snapshot: {error}")))?;
    let meta = &raw.snapshot.meta;
    let nf = meta.node_fields.len();
    let ef = meta.edge_fields.len();
    let f_type = field(&meta.node_fields, "type")?;
    let f_name = field(&meta.node_fields, "name")?;
    let f_id = field(&meta.node_fields, "id")?;
    let f_size = field(&meta.node_fields, "self_size")?;
    let f_edges = field(&meta.node_fields, "edge_count")?;
    let f_detached = meta.node_fields.iter().position(|f| f == "detachedness");
    let e_type = field(&meta.edge_fields, "type")?;
    let e_to = field(&meta.edge_fields, "to_node")?;
    let node_types = type_names(&meta.node_types, f_type)?;
    let edge_types = type_names(&meta.edge_types, e_type)?;
    if nf == 0 || ef == 0 || raw.nodes.is_empty() || !raw.nodes.len().is_multiple_of(nf) {
        return Err(invalid_snapshot(
            "the node array does not match node_fields",
        ));
    }
    if !raw.edges.len().is_multiple_of(ef) {
        return Err(invalid_snapshot(
            "the edge array does not match edge_fields",
        ));
    }
    let n = raw.nodes.len() / nf;
    let edge_total = raw.edges.len() / ef;
    let weak = edge_types
        .iter()
        .position(|t| t == "weak")
        .map(|i| i as u64);
    let node = |i: usize, f: usize| raw.nodes[i * nf + f];
    // First edge of each node (edges are stored in node order).
    let mut first_edge = Vec::with_capacity(n + 1);
    let mut acc = 0usize;
    for i in 0..n {
        first_edge.push(acc);
        acc = acc.saturating_add(node(i, f_edges) as usize);
    }
    first_edge.push(acc);
    if acc != edge_total {
        return Err(invalid_snapshot(
            "edge counts do not add up to the edge array",
        ));
    }
    // Reachability from the root (node 0) without weak edges, as DevTools lists it.
    let mut reachable = vec![false; n];
    let mut queue = VecDeque::from([0usize]);
    reachable[0] = true;
    while let Some(i) = queue.pop_front() {
        for e in first_edge[i]..first_edge[i + 1] {
            let base = e * ef;
            if Some(raw.edges[base + e_type]) == weak {
                continue;
            }
            let to = raw.edges[base + e_to] as usize;
            if !to.is_multiple_of(nf) || to / nf >= n {
                return Err(invalid_snapshot("an edge points outside the node array"));
            }
            let to = to / nf;
            if !reachable[to] {
                reachable[to] = true;
                queue.push_back(to);
            }
        }
    }
    let mut summary = HeapSummary {
        node_count: n as u64,
        edge_count: edge_total as u64,
        ..HeapSummary::default()
    };
    let mut groups: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut detached: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut names: BTreeMap<u64, String> = BTreeMap::new();
    for (i, &is_reachable) in reachable.iter().enumerate() {
        let size = node(i, f_size);
        summary.total_size = summary.total_size.saturating_add(size);
        if !is_reachable {
            continue;
        }
        summary.reachable_count += 1;
        summary.reachable_size = summary.reachable_size.saturating_add(size);
        let type_index = node(i, f_type) as usize;
        let node_type = node_types.get(type_index).map_or("", String::as_str);
        let Some(group) = group_for_type(node_type) else {
            continue;
        };
        // DevTools' Summary leaves out nodes without a self size.
        if size == 0 {
            continue;
        }
        let name = if group.is_empty() {
            let name_index = node(i, f_name);
            let raw_name = raw
                .strings
                .get(name_index as usize)
                .ok_or_else(|| invalid_snapshot("a node name is outside the string table"))?;
            let marked = f_detached.is_some_and(|f| node(i, f) == 2);
            let is_detached = marked || raw_name.starts_with("Detached ");
            let shown = match names.get(&name_index) {
                Some(shown) => shown.clone(),
                None => {
                    let shown = safe_name(&devtools_class_name(raw_name), secrets);
                    names.insert(name_index, shown.clone());
                    shown
                }
            };
            let shown = if marked && !shown.starts_with("Detached ") {
                format!("Detached {shown}")
            } else {
                shown
            };
            if is_detached {
                let entry = detached.entry(shown.clone()).or_default();
                entry.0 += 1;
                entry.1 = entry.1.saturating_add(size);
                summary.detached.count += 1;
                if summary.detached.ids.len() < MAX_DETACHED_IDS {
                    summary.detached.ids.insert(node(i, f_id), shown.clone());
                } else {
                    summary.detached.ids_truncated = true;
                }
            }
            shown
        } else {
            group
        };
        let entry = groups.entry(name).or_default();
        entry.0 += 1;
        entry.1 = entry.1.saturating_add(size);
    }
    summary.constructors = groups
        .into_iter()
        .map(|(name, (count, self_size))| HeapConstructor {
            name,
            count,
            self_size,
        })
        .collect();
    summary.constructors.sort_by(|a, b| {
        b.self_size
            .cmp(&a.self_size)
            .then_with(|| a.name.cmp(&b.name))
    });
    summary.detached.groups = sorted_groups(detached);
    Ok(summary)
}

fn sorted_groups(groups: BTreeMap<String, (u64, u64)>) -> Vec<DetachedGroup> {
    let mut list: Vec<DetachedGroup> = groups
        .into_iter()
        .map(|(name, (count, self_size))| DetachedGroup {
            name,
            count,
            self_size,
        })
        .collect();
    list.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| b.self_size.cmp(&a.self_size))
            .then_with(|| a.name.cmp(&b.name))
    });
    list
}

pub fn heap_too_large(bytes: u64) -> CommandError {
    CommandError::new(
        "HEAP_TOO_LARGE",
        format!(
            "the heap snapshot is {bytes} bytes, above the {MAX_HEAP_SNAPSHOT_BYTES}-byte limit"
        ),
    )
    .with_details(json!({"bytes": bytes, "maxBytes": MAX_HEAP_SNAPSHOT_BYTES}))
}

/// Growth (or shrink) of one constructor between two snapshots.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstructorGrowth {
    pub name: String,
    pub objects: i64,
    pub bytes: i64,
}

/// H02: what changed between two snapshots of one space.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeapComparison {
    /// Constructors that grew, most bytes first (then most objects).
    pub growth: Vec<ConstructorGrowth>,
    /// Constructors that shrank, most bytes freed first.
    pub shrink: Vec<ConstructorGrowth>,
    /// Detached DOM nodes present after and not before (by node id).
    pub new_detached: DetachedNodes,
    pub size_delta: i64,
    pub count_delta: i64,
}
impl HeapComparison {
    pub fn to_json(&self, top: u32) -> Value {
        let mut view = json!({
            "sizeDelta": self.size_delta,
            "countDelta": self.count_delta,
            "growth": self.growth.iter().take(top as usize).collect::<Vec<_>>(),
            "growthTotal": self.growth.len(),
            "shrink": self.shrink.iter().take(top as usize).collect::<Vec<_>>(),
            "shrinkTotal": self.shrink.len(),
            "newDetached": self.new_detached.to_json(top),
        });
        if self.new_detached.ids_truncated {
            view["newDetached"]["idsTruncated"] = json!(true);
        }
        view
    }
}

pub fn compare_heap_summaries(before: &HeapSummary, after: &HeapSummary) -> HeapComparison {
    let table = |s: &HeapSummary| -> BTreeMap<String, (i64, i64)> {
        s.constructors
            .iter()
            .map(|c| (c.name.clone(), (c.count as i64, c.self_size as i64)))
            .collect()
    };
    let (old, new) = (table(before), table(after));
    let names: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    let mut growth = Vec::new();
    let mut shrink = Vec::new();
    for name in names {
        let (oc, os) = old.get(name).copied().unwrap_or_default();
        let (nc, ns) = new.get(name).copied().unwrap_or_default();
        let row = ConstructorGrowth {
            name: name.clone(),
            objects: nc - oc,
            bytes: ns - os,
        };
        if row.bytes > 0 || (row.bytes == 0 && row.objects > 0) {
            growth.push(row);
        } else if row.bytes < 0 || row.objects < 0 {
            shrink.push(row);
        }
    }
    growth.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| b.objects.cmp(&a.objects))
            .then_with(|| a.name.cmp(&b.name))
    });
    shrink.sort_by(|a, b| {
        a.bytes
            .cmp(&b.bytes)
            .then_with(|| a.objects.cmp(&b.objects))
            .then_with(|| a.name.cmp(&b.name))
    });
    let mut groups: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut new_detached = DetachedNodes {
        ids_truncated: before.detached.ids_truncated || after.detached.ids_truncated,
        ..DetachedNodes::default()
    };
    for (id, name) in &after.detached.ids {
        if !before.detached.ids.contains_key(id) {
            groups.entry(name.clone()).or_default().0 += 1;
            new_detached.count += 1;
            new_detached.ids.insert(*id, name.clone());
        }
    }
    new_detached.groups = sorted_groups(groups);
    HeapComparison {
        growth,
        shrink,
        new_detached,
        size_delta: after.reachable_size as i64 - before.reachable_size as i64,
        count_delta: after.reachable_count as i64 - before.reachable_count as i64,
    }
}

/// Policy keys an MCP agent can never set (spec 027 D5, spec 051 D4, spec 052 C10): they
/// open doors the user must open.
pub const MCP_FORBIDDEN_POLICY_KEYS: [&str; 4] = ["evaluate", "state", "heap", "credentials"];

pub fn policy_key_allowed_over_mcp(key: &str) -> bool {
    !MCP_FORBIDDEN_POLICY_KEYS.contains(&key)
}

/// Keys of a `heap` answer an MCP client receives (D4: the summary and the path only).
const HEAP_MCP_KEYS: [&str; 11] = [
    "space",
    "action",
    "id",
    "name",
    "path",
    "bytes",
    "takenAtMs",
    "summary",
    "comparison",
    "snapshots",
    "before",
];

pub fn heap_mcp_view(result: &Value) -> Value {
    let mut view = serde_json::Map::new();
    if let Value::Object(map) = result {
        for key in HEAP_MCP_KEYS.iter().chain(["after"].iter()) {
            if let Some(value) = map.get(*key) {
                view.insert((*key).to_string(), value.clone());
            }
        }
    }
    Value::Object(view)
}

/// H04: files the `share` report profile never carries (heap snapshots).
pub fn share_profile_excludes_file(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".heapsnapshot")
}

/// File name of a snapshot in the `heap` folder: `<id>.heapsnapshot`, where `id` is the
/// snapshot's UUID (retention prunes only Nautaz names in a folder the user chose; the
/// label given with `name` lives in the space's snapshot list, not in the file name).
pub fn heap_snapshot_file_name(id: &str) -> String {
    format!("{id}.heapsnapshot")
}

/// `capabilities.heap`.
pub fn heap_capability() -> Value {
    json!({
        "actions": ["snapshot", "compare", "list"],
        "policy": {"default": "deny", "values": ["deny", "allow"], "mcp": false, "lease": true},
        "maxSnapshotBytes": MAX_HEAP_SNAPSHOT_BYTES,
        "maxSnapshots": MAX_HEAP_SNAPSHOTS,
        "defaultTop": DEFAULT_HEAP_TOP,
        "maxTop": MAX_HEAP_TOP,
        "summary": ["totalSize", "reachableSize", "nodeCount", "constructors", "detached"],
        "retainers": false,
        "stringValues": false,
        "shareProfile": false,
    })
}

#[cfg(test)]
#[path = "heap_tests.rs"]
mod tests;
