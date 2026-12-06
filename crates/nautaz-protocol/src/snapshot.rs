use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SnapshotRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// One DOM-derived snapshot node. `ref` is an informational path, not an F22 actionable
/// reference. `sensitive` is internal probe metadata and is never serialized.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotNode {
    #[serde(rename = "ref")]
    pub reference: String,
    pub path: String,
    pub tag: String,
    pub role: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub rect: SnapshotRect,
    pub editable: bool,
    pub visible: bool,
    pub depth: u32,
    pub child_count: u32,
    /// Iframe chain that contains the node (`iframe#same>iframe#inner`). Omitted for the
    /// top-level document. Cross-origin frames are never traversed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    /// True when the node lives inside an open shadow root.
    #[serde(default, skip_serializing_if = "is_false")]
    pub shadow: bool,
    /// F24: id (`f<n>`) of the cross-origin frame whose probe produced the node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_id: Option<String>,
    /// F24: true when the node lives in a frame of another origin than the top level.
    #[serde(default, skip_serializing_if = "is_false")]
    pub cross_origin: bool,
    /// E1: `name` was cut at `MAX_SNAPSHOT_NAME_CHARS`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub name_truncated: bool,
    /// E1: `value` was cut at the query's `valueMaxChars`; `valueLength` is the full length.
    #[serde(default, skip_serializing_if = "is_false")]
    pub value_truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_length: Option<u32>,
    #[serde(default, skip_serializing)]
    pub sensitive: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SnapshotQuery {
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default = "default_snapshot_limit")]
    pub limit: u32,
    #[serde(default = "default_snapshot_depth")]
    pub max_depth: u32,
    #[serde(default)]
    pub include_values: bool,
    #[serde(default)]
    pub cursor: u32,
    /// F24 opt-in: also run the probe inside cross-origin frames and merge their nodes.
    #[serde(default)]
    pub cross_origin_frames: bool,
    /// E1: characters of each editable value to return (`includeValues`), 1..=20000.
    #[serde(default = "default_snapshot_value_chars")]
    pub value_max_chars: u32,
}
pub fn default_snapshot_value_chars() -> u32 {
    DEFAULT_SNAPSHOT_VALUE_CHARS
}
impl Default for SnapshotQuery {
    fn default() -> Self {
        Self {
            scope: None,
            role: None,
            text: None,
            limit: DEFAULT_SNAPSHOT_LIMIT,
            max_depth: DEFAULT_SNAPSHOT_DEPTH,
            include_values: false,
            cursor: 0,
            cross_origin_frames: false,
            value_max_chars: DEFAULT_SNAPSHOT_VALUE_CHARS,
        }
    }
}
impl SnapshotQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if !(1..=MAX_SNAPSHOT_LIMIT).contains(&self.limit) {
            return Err(CommandError::invalid_argument(format!(
                "snapshot limit must be 1..={MAX_SNAPSHOT_LIMIT}"
            )));
        }
        if !(1..=MAX_SNAPSHOT_DEPTH).contains(&self.max_depth) {
            return Err(CommandError::invalid_argument(format!(
                "snapshot maxDepth must be 1..={MAX_SNAPSHOT_DEPTH}"
            )));
        }
        if !(1..=MAX_SNAPSHOT_VALUE_CHARS).contains(&self.value_max_chars) {
            return Err(CommandError::invalid_argument(format!(
                "snapshot valueMaxChars must be 1..={MAX_SNAPSHOT_VALUE_CHARS}"
            )));
        }
        for (name, value) in [
            ("scope", &self.scope),
            ("role", &self.role),
            ("text", &self.text),
        ] {
            if value.as_deref().is_some_and(|v| v.len() > 2_000) {
                return Err(CommandError::invalid_argument(format!(
                    "snapshot {name} is too long"
                )));
            }
        }
        Ok(())
    }

    /// `(skip, take)` window the in-page probe collects. The probe skips `cursor` matches
    /// and returns at most `limit`, so pages past its collection cap stay reachable. With
    /// F24 `crossOriginFrames` the frames are merged host-side, so the main probe returns
    /// its first `MAX_SNAPSHOT_LIMIT` matches and the host paginates the merged list.
    pub fn probe_window(&self) -> (u32, u32) {
        if self.cross_origin_frames {
            (0, MAX_SNAPSHOT_LIMIT)
        } else {
            (self.cursor, self.limit.clamp(1, MAX_SNAPSHOT_LIMIT))
        }
    }
}

/// What the snapshot probe reports about its walk besides the nodes. `matched` is the
/// probe's count of every match (`None`: nodes are unpaged and the host paginates);
/// `offset` is how many matches the probe skipped before the first returned node.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SnapshotScan {
    pub offset: u32,
    pub matched: Option<u32>,
    /// The probe stopped early (visit budget or payload trim).
    pub scan_truncated: bool,
    /// Rendered elements were skipped because they are deeper than `maxDepth`.
    pub depth_truncated: bool,
}
impl SnapshotScan {
    pub fn from_probe(value: &Value) -> Self {
        let number = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_u64)
                .map(|n| n.min(u32::MAX as u64) as u32)
        };
        let flag = |key: &str| value.get(key).and_then(Value::as_bool).unwrap_or(false);
        Self {
            offset: number("offset").unwrap_or(0),
            matched: number("matched"),
            scan_truncated: flag("scanTruncated"),
            depth_truncated: flag("depthTruncated"),
        }
    }

    /// Treat `returned` probe nodes as an unpaged list the host paginates (F24 merge).
    /// Matches the probe counted but did not return mark the scan truncated.
    pub fn unpaged(self, returned: usize) -> Self {
        let beyond = self
            .matched
            .is_some_and(|matched| matched as usize > self.offset as usize + returned);
        Self {
            offset: 0,
            matched: None,
            scan_truncated: self.scan_truncated || beyond,
            depth_truncated: self.depth_truncated,
        }
    }
}

pub(crate) fn default_snapshot_limit() -> u32 {
    DEFAULT_SNAPSHOT_LIMIT
}
pub(crate) fn default_snapshot_depth() -> u32 {
    DEFAULT_SNAPSHOT_DEPTH
}
pub(crate) fn default_timeout_ms() -> u64 {
    DEFAULT_TIMEOUT_MS
}

fn snapshot_matches(node: &SnapshotNode, query: &SnapshotQuery) -> bool {
    if query
        .role
        .as_deref()
        .is_some_and(|role| !node.role.eq_ignore_ascii_case(role.trim()))
    {
        return false;
    }
    if let Some(text) = query
        .text
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        && !node.name.to_lowercase().contains(&text.to_lowercase())
    {
        return false;
    }
    true
}
fn snapshot_value_is_sensitive(node: &SnapshotNode) -> bool {
    if node.sensitive {
        return true;
    }
    let form_value = node.editable
        || node.value.is_some()
        || matches!(node.tag.as_str(), "input" | "textarea" | "select");
    if !form_value {
        return false;
    }
    sensitive_field_hint(&node.tag, &node.role, &node.name)
}
/// Host-side heuristic: a form field whose tag/role/name suggests a secret.
pub(crate) fn sensitive_field_hint(tag: &str, role: &str, name: &str) -> bool {
    let hint = format!("{tag} {role} {name}").to_lowercase();
    [
        "password", "passwd", "secret", "token", "api key", "api_key", "api-key", "email",
        "e-mail", "credit", "card", "cvv", "cvc", "ssn", "one-time",
    ]
    .iter()
    .any(|needle| hint.contains(needle))
}
fn redact_snapshot_node(node: &mut SnapshotNode, include_values: bool) {
    if !include_values {
        node.value = None;
        node.value_truncated = false;
        node.value_length = None;
        return;
    }
    if snapshot_value_is_sensitive(node) {
        // Never reveal that a secret was long, nor its length.
        node.value = Some("[redacted]".to_string());
        node.value_truncated = false;
        node.value_length = None;
    }
    if !node.value_truncated {
        node.value_length = None;
    }
}

/// Build one bounded snapshot page from page-derived candidate nodes. Filtering, redaction,
/// pagination and the output budget are pure host-side operations so they can be tested
/// without CEF. `scan_truncated` means the probe stopped collecting candidates early.
pub fn build_snapshot_page_with_budget(
    nodes: Vec<SnapshotNode>,
    query: &SnapshotQuery,
    scan_truncated: bool,
    budget: usize,
) -> Value {
    let scan = SnapshotScan {
        scan_truncated,
        ..Default::default()
    };
    build_snapshot_window(nodes, query, scan, budget)
}

/// Build one bounded page. When the probe already windowed its nodes (`scan.matched`), the
/// nodes start at `scan.offset` and `total` is the probe's match count; otherwise the host
/// applies `cursor` itself. `truncated` covers pagination, probe cut-offs and depth cuts.
pub fn build_snapshot_window(
    nodes: Vec<SnapshotNode>,
    query: &SnapshotQuery,
    scan: SnapshotScan,
    budget: usize,
) -> Value {
    let filtered: Vec<SnapshotNode> = nodes
        .into_iter()
        .filter(|node| node.visible && snapshot_matches(node, query))
        .collect();
    let limit = query.limit.max(1) as usize;
    let (start, total, mut page) = match scan.matched {
        Some(matched) => {
            let start = scan.offset as usize;
            let page: Vec<SnapshotNode> = filtered.into_iter().take(limit).collect();
            let total = (matched as usize).max(start + page.len());
            (start, total, page)
        }
        None => {
            let total = filtered.len();
            let start = (query.cursor as usize).min(total);
            let page = filtered.into_iter().skip(start).take(limit).collect();
            (start, total, page)
        }
    };
    for node in &mut page {
        redact_snapshot_node(node, query.include_values);
    }
    let mut next = (start + page.len() < total).then_some((start + page.len()) as u32);
    loop {
        let fields_truncated = page
            .iter()
            .filter(|node| node.name_truncated || node.value_truncated)
            .count();
        let value = json!({
            "derivation": "dom-js",
            "fieldsTruncated": fields_truncated,
            "scope": query.scope,
            "count": page.len(),
            "total": total,
            "truncated": next.is_some() || scan.scan_truncated || scan.depth_truncated,
            "depthTruncated": scan.depth_truncated,
            "nextCursor": next,
            "nodes": page,
        });
        let fits = serde_json::to_vec(&value)
            .map(|bytes| bytes.len() <= budget)
            .unwrap_or(false);
        if fits || page.is_empty() {
            return value;
        }
        page.pop();
        next = (start + page.len() < total).then_some((start + page.len()) as u32);
    }
}
pub fn build_snapshot_page(
    nodes: Vec<SnapshotNode>,
    query: &SnapshotQuery,
    scan_truncated: bool,
) -> Value {
    build_snapshot_page_with_budget(nodes, query, scan_truncated, MAX_SNAPSHOT_BYTES)
}
