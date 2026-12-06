//! Spec 024: incremental snapshots. Every snapshot gets a `snapshotId`
//! (`<navigationId>:<seq>`) and the host keeps, per space, the last
//! `MAX_SNAPSHOT_BASELINES_PER_PARAMETERS` baselines of each of the last
//! `MAX_SNAPSHOT_PARAMETER_SETS` parameter sets (spec 030 R6): refs, roles, names, states and rects rounded to 4 px, plus a hash of the
//! (already redacted) value. Never the value itself. `delta:true` diffs the current nodes
//! against one baseline by `ref`; any doubt (other navigation, other filters, evicted or
//! incomplete baseline) falls back to a full snapshot instead of a wrong delta.

use super::*;

use serde_json::{Map, Value, json};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};

/// Spec 030 R6: baselines kept per parameter set (fingerprint), the latest ones.
pub const MAX_SNAPSHOT_BASELINES_PER_PARAMETERS: usize = 2;
/// Spec 030 R6: parameter sets kept per space; storing a new one evicts the least recently
/// stored. The default `dom` snapshot of `act` `include.snapshot` is one set, so it never
/// pushes out the `ax`/`interactiveOnly` baseline an agent diffs against.
pub const MAX_SNAPSHOT_PARAMETER_SETS: usize = 4;
/// Baselines kept per space at most.
pub const MAX_SNAPSHOT_BASELINES: usize =
    MAX_SNAPSHOT_BASELINES_PER_PARAMETERS * MAX_SNAPSHOT_PARAMETER_SETS;
/// Rects are compared on this grid so sub-pixel jitter is not a change.
pub const SNAPSHOT_RECT_GRID: i32 = 4;

/// `"<navigationId>:<seq>"`: the navigation the snapshot belongs to and a per-space counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotId {
    pub navigation_id: u64,
    pub seq: u64,
}
impl SnapshotId {
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        let invalid = || {
            CommandError::invalid_argument(format!(
                "snapshot since must be a snapshotId like \"4:7\", got {value:?}"
            ))
        };
        let (navigation, seq) = value.split_once(':').ok_or_else(invalid)?;
        let number = |part: &str| {
            (!part.is_empty() && part.len() <= 20 && part.bytes().all(|b| b.is_ascii_digit()))
                .then(|| part.parse::<u64>().ok())
                .flatten()
                .ok_or_else(invalid)
        };
        Ok(Self {
            navigation_id: number(navigation)?,
            seq: number(seq)?,
        })
    }
}
impl std::fmt::Display for SnapshotId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.navigation_id, self.seq)
    }
}

/// What a baseline remembers of one node. No value: only a hash of the redacted value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaselineNode {
    pub reference: String,
    pub role: String,
    pub name: String,
    pub states: Option<Map<String, Value>>,
    pub rect: [i32; 4],
    pub value_hash: Option<u64>,
}
impl BaselineNode {
    fn from_node(node: &SnapshotNode, include_values: bool) -> Self {
        Self {
            reference: node.reference.clone(),
            role: node.role.clone(),
            name: node.name.clone(),
            states: node.states.clone().filter(|states| !states.is_empty()),
            rect: grid_rect(&node.rect),
            value_hash: include_values
                .then(|| node.value.as_deref().map(value_hash))
                .flatten(),
        }
    }
}

fn value_hash(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn grid_rect(rect: &SnapshotRect) -> [i32; 4] {
    let snap =
        |v: i32| (f64::from(v) / f64::from(SNAPSHOT_RECT_GRID)).round() as i32 * SNAPSHOT_RECT_GRID;
    [
        snap(rect.x),
        snap(rect.y),
        snap(rect.width),
        snap(rect.height),
    ]
}

/// One stored snapshot. `complete` = it held every match (first page, not truncated): only
/// a complete baseline can prove that a node was removed.
#[derive(Debug, Clone)]
pub struct SnapshotBaseline {
    pub id: SnapshotId,
    pub fingerprint: String,
    pub complete: bool,
    pub nodes: Vec<BaselineNode>,
}
impl SnapshotBaseline {
    pub fn from_nodes(
        id: SnapshotId,
        fingerprint: String,
        complete: bool,
        nodes: &[SnapshotNode],
        include_values: bool,
    ) -> Self {
        Self {
            id,
            fingerprint,
            complete,
            nodes: nodes
                .iter()
                .map(|node| BaselineNode::from_node(node, include_values))
                .collect(),
        }
    }
}

/// The filters that decide which nodes a snapshot holds. Two snapshots are comparable only
/// with the same fingerprint (`limit`/`cursor` are paging, not filtering).
pub fn snapshot_fingerprint(query: &SnapshotQuery) -> String {
    let trim = |value: &Option<String>| value.as_deref().map(str::trim).unwrap_or("").to_string();
    json!([
        query.mode.as_str(),
        trim(&query.role).to_lowercase(),
        trim(&query.text).to_lowercase(),
        trim(&query.scope),
        trim(&query.scope_ref),
        query.interactive_only,
        query.max_depth,
        query.include_values,
        query.cross_origin_frames,
    ])
    .to_string()
}

/// The last baselines of one space and its snapshot counter.
#[derive(Debug, Clone, Default)]
pub struct SnapshotBaselines {
    baselines: VecDeque<SnapshotBaseline>,
    seq: u64,
}
impl SnapshotBaselines {
    pub fn next_id(&mut self, navigation_id: u64) -> SnapshotId {
        self.seq += 1;
        SnapshotId {
            navigation_id,
            seq: self.seq,
        }
    }
    pub fn store(&mut self, baseline: SnapshotBaseline) {
        let fingerprint = baseline.fingerprint.clone();
        self.baselines.push_back(baseline);
        while self
            .baselines
            .iter()
            .filter(|kept| kept.fingerprint == fingerprint)
            .count()
            > MAX_SNAPSHOT_BASELINES_PER_PARAMETERS
        {
            let oldest = self
                .baselines
                .iter()
                .position(|kept| kept.fingerprint == fingerprint)
                .expect("counted above");
            self.baselines.remove(oldest);
        }
        loop {
            // Parameter sets from the most to the least recently stored.
            let mut sets: Vec<&str> = Vec::new();
            for kept in self.baselines.iter().rev() {
                if !sets.contains(&kept.fingerprint.as_str()) {
                    sets.push(&kept.fingerprint);
                }
            }
            if sets.len() <= MAX_SNAPSHOT_PARAMETER_SETS {
                break;
            }
            let least = sets[sets.len() - 1].to_string();
            self.baselines.retain(|kept| kept.fingerprint != least);
        }
    }
    pub fn len(&self) -> usize {
        self.baselines.len()
    }
    pub fn is_empty(&self) -> bool {
        self.baselines.is_empty()
    }
    pub fn latest(&self) -> Option<&SnapshotBaseline> {
        self.baselines.back()
    }

    /// The baseline a delta compares against, or why there is none usable:
    /// `navigated` (other document), `parameters` (other filters), `evicted` (unknown or
    /// dropped id), `incomplete` (the baseline did not hold every match). Without `since`
    /// it is the latest baseline with the same parameters (spec 030 R6).
    pub fn baseline_for(
        &self,
        since: Option<SnapshotId>,
        navigation_id: u64,
        fingerprint: &str,
    ) -> Result<&SnapshotBaseline, &'static str> {
        if since.is_some_and(|since| since.navigation_id != navigation_id) {
            return Err("navigated");
        }
        let baseline = match since {
            Some(since) => self
                .baselines
                .iter()
                .find(|baseline| baseline.id == since)
                .ok_or("evicted")?,
            None => {
                if self.latest().ok_or("evicted")?.id.navigation_id != navigation_id {
                    return Err("navigated");
                }
                self.baselines
                    .iter()
                    .rev()
                    .find(|baseline| baseline.fingerprint == fingerprint)
                    .ok_or("parameters")?
            }
        };
        if baseline.id.navigation_id != navigation_id {
            return Err("navigated");
        }
        if baseline.fingerprint != fingerprint {
            return Err("parameters");
        }
        if !baseline.complete {
            return Err("incomplete");
        }
        Ok(baseline)
    }
}

/// Nodes added, refs removed, per-ref changed fields and how many nodes did not change.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotDelta {
    pub added: Vec<SnapshotNode>,
    pub removed: Vec<String>,
    pub changed: Vec<Value>,
    /// Refs whose only change is their rect (layout shift); the new rect is not repeated.
    pub moved: Vec<String>,
    pub unchanged: usize,
}
impl SnapshotDelta {
    pub fn to_json(&self) -> Value {
        json!({"added": self.added, "removed": self.removed, "changed": self.changed, "moved": self.moved})
    }
}

/// Diff `nodes` (already filtered and redacted) against `baseline` by `ref`. A changed node
/// reports only the fields that changed, with their current value (`rect` in full); a node
/// whose only change is its rect is listed in `moved`.
pub fn diff_snapshots(
    baseline: &SnapshotBaseline,
    nodes: &[SnapshotNode],
    include_values: bool,
) -> SnapshotDelta {
    let previous: HashMap<&str, &BaselineNode> = baseline
        .nodes
        .iter()
        .map(|node| (node.reference.as_str(), node))
        .collect();
    let mut seen = std::collections::HashSet::new();
    let mut added = Vec::new();
    let mut changed = Vec::new();
    let mut moved = Vec::new();
    let mut unchanged = 0;
    for node in nodes {
        seen.insert(node.reference.as_str());
        let Some(before) = previous.get(node.reference.as_str()) else {
            added.push(node.clone());
            continue;
        };
        let now = BaselineNode::from_node(node, include_values);
        let mut fields = Map::new();
        if now.role != before.role {
            fields.insert("role".into(), json!(node.role));
        }
        if now.name != before.name {
            fields.insert("name".into(), json!(node.name));
        }
        if now.states != before.states {
            fields.insert(
                "states".into(),
                Value::Object(now.states.clone().unwrap_or_default()),
            );
        }
        if include_values && now.value_hash != before.value_hash {
            fields.insert("value".into(), json!(node.value));
        }
        let rect_changed = now.rect != before.rect;
        if fields.is_empty() && rect_changed {
            moved.push(node.reference.clone());
        } else if fields.is_empty() {
            unchanged += 1;
        } else {
            if rect_changed {
                fields.insert("rect".into(), json!(node.rect));
            }
            let mut entry = Map::new();
            entry.insert("ref".into(), json!(node.reference));
            entry.extend(fields);
            changed.push(Value::Object(entry));
        }
    }
    let removed = baseline
        .nodes
        .iter()
        .filter(|node| !seen.contains(node.reference.as_str()))
        .map(|node| node.reference.clone())
        .collect();
    SnapshotDelta {
        added,
        removed,
        changed,
        moved,
        unchanged,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(reference: &str, role: &str, name: &str) -> SnapshotNode {
        serde_json::from_value(json!({
            "ref": reference, "path": "", "tag": "div", "role": role, "name": name,
            "rect": {"x": 10, "y": 20, "width": 100, "height": 30}, "editable": false,
            "visible": true, "depth": 1, "childCount": 0
        }))
        .unwrap()
    }

    fn baseline(nodes: &[SnapshotNode]) -> SnapshotBaseline {
        let id = SnapshotId {
            navigation_id: 4,
            seq: 7,
        };
        SnapshotBaseline::from_nodes(id, "fp".into(), true, nodes, false)
    }

    #[test]
    fn s024_snapshot_id_is_navigation_and_sequence() {
        let mut store = SnapshotBaselines::default();
        let first = store.next_id(4);
        let second = store.next_id(4);
        assert_eq!(first.to_string(), "4:1");
        assert_eq!(second.to_string(), "4:2");
        assert_eq!(store.next_id(5).to_string(), "5:3");
        assert_eq!(
            SnapshotId::parse("4:7").unwrap(),
            SnapshotId {
                navigation_id: 4,
                seq: 7
            }
        );
        for bad in ["", "4", "4:", ":7", "a:b", "4:7:1", "-1:2", "4: 7"] {
            assert_eq!(
                SnapshotId::parse(bad).unwrap_err().code,
                "INVALID_ARGUMENT",
                "{bad}"
            );
        }
    }

    #[test]
    fn s024_r7_rect_only_changes_are_listed_as_moved() {
        // A layout shift moves every node below it: listing each new rect would make the
        // delta as big as the snapshot. Rect-only changes are refs in `moved`.
        let before = [node("r1", "button", "A"), node("r2", "button", "B")];
        let base = baseline(&before);
        let mut shifted = node("r2", "button", "B");
        shifted.rect.y += 40;
        let mut renamed = node("r1", "button", "A2");
        renamed.rect.y += 40;
        let delta = diff_snapshots(&base, &[renamed, shifted], false);
        assert_eq!(delta.moved, vec!["r2".to_string()]);
        assert_eq!(delta.changed.len(), 1);
        assert_eq!(delta.changed[0]["ref"], "r1");
        assert!(
            delta.changed[0].get("rect").is_some(),
            "a real change keeps its rect"
        );
        assert_eq!(delta.unchanged, 0);
        assert_eq!(delta.to_json()["moved"], json!(["r2"]));
    }

    #[test]
    fn s024_r7_diff_added_removed_changed_unchanged() {
        let mut checkbox = node("r9", "checkbox", "Recordarme");
        checkbox.states = Some(Map::from_iter([("checked".into(), json!(false))]));
        let before = [
            node("r5", "link", "Carrito"),
            checkbox.clone(),
            node("r11", "button", "Entrar"),
            node("r12", "heading", "Título"),
        ];
        let base = baseline(&before);
        let mut checked = checkbox;
        checked.states = Some(Map::from_iter([("checked".into(), json!(true))]));
        let mut moved = node("r12", "heading", "Título");
        moved.rect.y += 1; // Sub-grid jitter is not a change.
        let mut renamed = node("r5", "link", "Carrito (1)");
        renamed.rect.y += 40;
        let after = [
            renamed,
            checked,
            moved,
            node("r40", "alert", "Contraseña incorrecta"),
        ];
        let delta = diff_snapshots(&base, &after, false);
        assert_eq!(delta.added.len(), 1);
        assert_eq!(delta.added[0].reference, "r40");
        assert_eq!(delta.removed, vec!["r11".to_string()]);
        assert_eq!(delta.unchanged, 1);
        assert_eq!(
            delta.changed,
            vec![
                json!({"ref": "r5", "name": "Carrito (1)", "rect": {"x": 10, "y": 60, "width": 100, "height": 30}}),
                json!({"ref": "r9", "states": {"checked": true}}),
            ]
        );
        // Unchanged pages diff to nothing.
        let same = diff_snapshots(&base, &before, false);
        assert!(same.added.is_empty() && same.removed.is_empty() && same.changed.is_empty());
        assert_eq!(same.unchanged, 4);
        assert_eq!(
            delta.to_json()["removed"],
            json!(["r11"]),
            "removed carries refs only"
        );
    }

    #[test]
    fn s024_r7_diff_with_other_navigation_or_parameters_returns_missing_baseline() {
        let mut store = SnapshotBaselines::default();
        assert_eq!(store.baseline_for(None, 4, "fp").unwrap_err(), "evicted");
        let id = store.next_id(4);
        store.store(SnapshotBaseline::from_nodes(
            id,
            "fp".into(),
            true,
            &[node("r1", "button", "A")],
            false,
        ));
        assert_eq!(store.baseline_for(Some(id), 4, "fp").unwrap().id, id);
        assert_eq!(store.baseline_for(None, 4, "fp").unwrap().id, id);
        assert_eq!(store.baseline_for(None, 5, "fp").unwrap_err(), "navigated");
        assert_eq!(
            store.baseline_for(Some(id), 5, "fp").unwrap_err(),
            "navigated"
        );
        assert_eq!(
            store.baseline_for(Some(id), 4, "other").unwrap_err(),
            "parameters"
        );
        // Only the last two baselines are kept.
        for _ in 0..2 {
            let next = store.next_id(4);
            store.store(SnapshotBaseline::from_nodes(
                next,
                "fp".into(),
                true,
                &[],
                false,
            ));
        }
        assert_eq!(
            store.baseline_for(Some(id), 4, "fp").unwrap_err(),
            "evicted"
        );
        // A paged or truncated baseline cannot prove removals.
        let partial = store.next_id(4);
        store.store(SnapshotBaseline::from_nodes(
            partial,
            "fp".into(),
            false,
            &[],
            false,
        ));
        assert_eq!(
            store.baseline_for(Some(partial), 4, "fp").unwrap_err(),
            "incomplete"
        );
        // Paging is not filtering: limit/cursor do not change the fingerprint.
        let query = SnapshotQuery::default();
        let paged = SnapshotQuery {
            limit: 7,
            ..Default::default()
        };
        assert_eq!(snapshot_fingerprint(&query), snapshot_fingerprint(&paged));
        for other in [
            SnapshotQuery {
                mode: SnapshotMode::Ax,
                ..Default::default()
            },
            SnapshotQuery {
                interactive_only: true,
                ..Default::default()
            },
            SnapshotQuery {
                role: Some("button".into()),
                ..Default::default()
            },
            SnapshotQuery {
                scope_ref: Some("r3".into()),
                ..Default::default()
            },
        ] {
            assert_ne!(snapshot_fingerprint(&query), snapshot_fingerprint(&other));
        }
    }

    #[test]
    fn s024_r8_baseline_never_stores_values() {
        let mut field = node("r3", "textbox", "Clave");
        field.value = Some("hunter2-secret".into());
        let id = SnapshotId {
            navigation_id: 1,
            seq: 1,
        };
        let with_values =
            SnapshotBaseline::from_nodes(id, "fp".into(), true, &[field.clone()], true);
        assert!(!format!("{with_values:?}").contains("hunter2"));
        assert!(with_values.nodes[0].value_hash.is_some());
        let without = SnapshotBaseline::from_nodes(id, "fp".into(), true, &[field.clone()], false);
        assert_eq!(without.nodes[0].value_hash, None);
        // A value change is reported (with the current, already redacted value) only when
        // values were requested.
        let mut typed = field.clone();
        typed.value = Some("[redacted]".into());
        let delta = diff_snapshots(&with_values, &[typed.clone()], true);
        assert_eq!(
            delta.changed,
            vec![json!({"ref": "r3", "value": "[redacted]"})]
        );
        assert_eq!(diff_snapshots(&without, &[typed], false).unchanged, 1);
    }

    fn store_empty(
        store: &mut SnapshotBaselines,
        navigation: u64,
        fingerprint: &str,
    ) -> SnapshotId {
        let id = store.next_id(navigation);
        store.store(SnapshotBaseline::from_nodes(
            id,
            fingerprint.into(),
            true,
            &[],
            false,
        ));
        id
    }

    #[test]
    fn s030_r6_other_parameters_never_evict_a_baseline() {
        // `act` with `include.snapshot` stores a default `dom` baseline after every action:
        // it must not push out the `ax` + `interactiveOnly` baseline the agent diffs against.
        let mut store = SnapshotBaselines::default();
        let interactive = store_empty(&mut store, 4, "ax-interactive");
        for _ in 0..5 {
            store_empty(&mut store, 4, "dom");
        }
        assert_eq!(
            store
                .baseline_for(Some(interactive), 4, "ax-interactive")
                .unwrap()
                .id,
            interactive
        );
    }

    #[test]
    fn s030_r6_delta_without_since_uses_the_latest_with_the_same_parameters() {
        let mut store = SnapshotBaselines::default();
        let ax = store_empty(&mut store, 4, "ax");
        let dom = store_empty(&mut store, 4, "dom");
        assert_eq!(store.baseline_for(None, 4, "ax").unwrap().id, ax);
        assert_eq!(store.baseline_for(None, 4, "dom").unwrap().id, dom);
        // Baselines exist, none with these parameters.
        assert_eq!(
            store.baseline_for(None, 4, "other").unwrap_err(),
            "parameters"
        );
        // The latest one belongs to another document.
        assert_eq!(store.baseline_for(None, 5, "ax").unwrap_err(), "navigated");
    }

    #[test]
    fn s030_r6_two_baselines_per_parameters_and_four_parameter_sets() {
        assert_eq!(MAX_SNAPSHOT_BASELINES_PER_PARAMETERS, 2);
        assert_eq!(MAX_SNAPSHOT_PARAMETER_SETS, 4);
        assert_eq!(
            MAX_SNAPSHOT_BASELINES,
            MAX_SNAPSHOT_BASELINES_PER_PARAMETERS * MAX_SNAPSHOT_PARAMETER_SETS
        );
        let mut store = SnapshotBaselines::default();
        let first = store_empty(&mut store, 4, "a");
        let second = store_empty(&mut store, 4, "a");
        let third = store_empty(&mut store, 4, "a");
        assert_eq!(
            store.baseline_for(Some(first), 4, "a").unwrap_err(),
            "evicted"
        );
        assert!(store.baseline_for(Some(second), 4, "a").is_ok());
        assert!(store.baseline_for(Some(third), 4, "a").is_ok());
        // A fifth parameter set evicts the least recently stored one ("a").
        let b = store_empty(&mut store, 4, "b");
        let c = store_empty(&mut store, 4, "c");
        let d = store_empty(&mut store, 4, "d");
        // Storing "a" again refreshes it: "b" becomes the least recent.
        let a = store_empty(&mut store, 4, "a");
        let e = store_empty(&mut store, 4, "e");
        assert_eq!(store.baseline_for(Some(b), 4, "b").unwrap_err(), "evicted");
        for (id, fingerprint) in [(c, "c"), (d, "d"), (a, "a"), (e, "e"), (third, "a")] {
            assert!(
                store.baseline_for(Some(id), 4, fingerprint).is_ok(),
                "{fingerprint}"
            );
        }
        assert!(store.len() <= MAX_SNAPSHOT_BASELINES);
    }
}
