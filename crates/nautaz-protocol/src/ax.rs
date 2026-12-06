//! Spec 024: pure handling of Chromium's accessibility tree (`Accessibility.getFullAXTree`)
//! for `snapshot mode:"ax"` and `find mode:"ax"`.
//!
//! The engine fetches the raw trees (main frame plus same-process iframes) and maps the
//! surviving nodes to refs; this module decides which nodes survive: ignored nodes, the
//! document root, nameless generic containers and the UA internals of text fields are
//! skipped (their children are not), `StaticText` is folded into the nearest emitted
//! ancestor that has no name, the Canopy overlay host is dropped with its subtree, and
//! depth counts emitted ancestors only.

use super::*;

use serde_json::{Map, Value};
use std::collections::HashMap;

/// Roles that count as interactive for `interactiveOnly` (both modes) and for the 025
/// `{role}` parameter. Closed list; an element that is editable or has `tabindex >= 0`
/// is interactive too.
pub const AX_INTERACTIVE_ROLES: [&str; 17] = [
    "button",
    "link",
    "textbox",
    "searchbox",
    "combobox",
    "listbox",
    "option",
    "checkbox",
    "radio",
    "switch",
    "slider",
    "spinbutton",
    "tab",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "treeitem",
];

pub fn is_interactive_role(role: &str) -> bool {
    AX_INTERACTIVE_ROLES
        .iter()
        .any(|known| known.eq_ignore_ascii_case(role.trim()))
}

/// `interactiveOnly`: an interactive role, an editable element or a focusable one.
pub fn is_interactive(role: &str, editable: bool, focusable: bool) -> bool {
    is_interactive_role(role) || editable || focusable
}

/// The DOM-mode rule on a probe node (`focusable` = explicit `tabindex >= 0`).
pub fn snapshot_node_is_interactive(node: &SnapshotNode) -> bool {
    is_interactive(&node.role, node.editable, node.focusable)
}

/// Chromium-internal roles that never become a node of their own.
const AX_ROOT_ROLES: [&str; 2] = ["RootWebArea", "WebArea"];
const AX_SKIPPED_ROLES: [&str; 2] = ["InlineTextBox", "LineBreak"];
/// Containers without meaning of their own: emitted only when they have a name.
const AX_GENERIC_ROLES: [&str; 6] = [
    "generic",
    "none",
    "presentation",
    "LabelText",
    "Legend",
    "Iframe",
];
/// Text controls whose AX children are the UA's inner editor, not page content.
const AX_TEXT_CONTROL_ROLES: [&str; 4] = ["textbox", "searchbox", "spinbutton", "combobox"];

/// One node of `Accessibility.getFullAXTree`, flattened. `properties` maps each property
/// name to its bare value (`{"checked": "true", "focusable": true}`).
#[derive(Debug, Clone, PartialEq)]
pub struct AxRawNode {
    pub id: String,
    pub ignored: bool,
    pub role: String,
    pub name: String,
    pub properties: Map<String, Value>,
    pub child_ids: Vec<String>,
    pub backend_id: Option<i64>,
}

/// Parse the `nodes` of a `getFullAXTree` result. Malformed nodes are skipped.
pub fn parse_ax_tree(result: &Value) -> Vec<AxRawNode> {
    let text = |value: &Value| match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    result["nodes"]
        .as_array()
        .map(|nodes| {
            nodes
                .iter()
                .filter_map(|node| {
                    let id = node["nodeId"].as_str()?.to_string();
                    let properties = node["properties"]
                        .as_array()
                        .map(|props| {
                            props
                                .iter()
                                .filter_map(|prop| {
                                    Some((
                                        prop["name"].as_str()?.to_string(),
                                        prop["value"]["value"].clone(),
                                    ))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    Some(AxRawNode {
                        id,
                        ignored: node["ignored"].as_bool().unwrap_or(false),
                        role: text(&node["role"]["value"]),
                        name: text(&node["name"]["value"]),
                        properties,
                        child_ids: node["childIds"]
                            .as_array()
                            .map(|ids| {
                                ids.iter()
                                    .filter_map(|id| id.as_str().map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default(),
                        backend_id: node["backendDOMNodeId"].as_i64(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `{"value": …}` of a role or a name; `sources` and the rest are skipped unparsed.
#[derive(serde::Deserialize)]
struct WireAxValue {
    #[serde(default)]
    value: Value,
}

#[derive(serde::Deserialize)]
struct WireAxProperty {
    #[serde(default)]
    name: Value,
    #[serde(default)]
    value: Option<WireAxValue>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireAxNode {
    #[serde(default)]
    node_id: Value,
    #[serde(default)]
    ignored: Value,
    #[serde(default)]
    role: Option<WireAxValue>,
    #[serde(default)]
    name: Option<WireAxValue>,
    #[serde(default)]
    properties: Option<Vec<WireAxProperty>>,
    #[serde(default)]
    child_ids: Option<Vec<Value>>,
    #[serde(default, rename = "backendDOMNodeId")]
    backend_dom_node_id: Value,
}

#[derive(serde::Deserialize)]
struct WireAxTree {
    #[serde(default)]
    nodes: Vec<WireAxNode>,
}

/// Spec 030 R1: [`parse_ax_tree`] straight from the raw `getFullAXTree` bytes. Only the
/// fields the filter reads are materialized (no `Value` tree of the whole answer, no
/// `sources`), which is most of the cost of a large tree. Same result as
/// [`parse_ax_tree`]; an answer of an unexpected shape is an error (the caller may fall
/// back to the `Value` parse).
pub fn parse_ax_tree_bytes(bytes: &[u8]) -> Result<Vec<AxRawNode>, String> {
    let tree: WireAxTree = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let text = |value: Value| match value {
        Value::String(text) => text,
        Value::Null => String::new(),
        other => other.to_string(),
    };
    Ok(tree
        .nodes
        .into_iter()
        .filter_map(|node| {
            let Value::String(id) = node.node_id else {
                return None;
            };
            let properties = node
                .properties
                .unwrap_or_default()
                .into_iter()
                .filter_map(|prop| {
                    let Value::String(name) = prop.name else {
                        return None;
                    };
                    Some((
                        name,
                        prop.value.map(|value| value.value).unwrap_or_default(),
                    ))
                })
                .collect();
            Some(AxRawNode {
                id,
                ignored: node.ignored.as_bool().unwrap_or(false),
                role: text(node.role.map(|role| role.value).unwrap_or_default()),
                name: text(node.name.map(|name| name.value).unwrap_or_default()),
                properties,
                child_ids: node
                    .child_ids
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|id| match id {
                        Value::String(id) => Some(id),
                        _ => None,
                    })
                    .collect(),
                backend_id: node.backend_dom_node_id.as_i64(),
            })
        })
        .collect())
}

/// Backend ids of the `Iframe` nodes of a tree, whose documents the engine fetches with
/// `getFullAXTree({frameId})` (same process) or fills with the DOM probe (OOPIF).
pub fn ax_iframe_hosts(nodes: &[AxRawNode]) -> Vec<i64> {
    nodes
        .iter()
        .filter(|node| !node.ignored && node.role == "Iframe")
        .filter_map(|node| node.backend_id)
        .collect()
}

/// Non-default accessibility states. `checked`/`pressed` (true/false/"mixed") and
/// `expanded` are kept whenever present (false is meaningful there); `selected`,
/// `disabled`, `focused` and `required` only when true; `invalid` when not "false";
/// `level` when present.
pub fn ax_states(properties: &Map<String, Value>) -> Option<Map<String, Value>> {
    let mut states = Map::new();
    let tristate = |value: &Value| match value {
        Value::String(text) if text == "true" => Some(Value::Bool(true)),
        Value::String(text) if text == "false" => Some(Value::Bool(false)),
        Value::String(text) if text == "mixed" => Some(Value::from("mixed")),
        Value::Bool(flag) => Some(Value::Bool(*flag)),
        _ => None,
    };
    for key in ["checked", "pressed"] {
        if let Some(value) = properties.get(key).and_then(tristate) {
            states.insert(key.into(), value);
        }
    }
    if let Some(Value::Bool(expanded)) = properties.get("expanded") {
        states.insert("expanded".into(), Value::Bool(*expanded));
    }
    for key in ["selected", "disabled", "focused", "required"] {
        if properties.get(key).and_then(tristate) == Some(Value::Bool(true)) {
            states.insert(key.into(), Value::Bool(true));
        }
    }
    match properties.get("invalid") {
        Some(Value::String(token)) if token != "false" && !token.is_empty() => {
            states.insert("invalid".into(), Value::from(token.clone()));
        }
        Some(Value::Bool(true)) => {
            states.insert("invalid".into(), Value::Bool(true));
        }
        _ => {}
    }
    if let Some(level) = properties.get("level").filter(|level| level.is_number()) {
        states.insert("level".into(), level.clone());
    }
    (!states.is_empty()).then_some(states)
}

/// One AX node that survives the structural rules, before ref mapping.
#[derive(Debug, Clone, PartialEq)]
pub struct AxCandidate {
    pub backend_id: i64,
    pub role: String,
    pub name: String,
    pub name_truncated: bool,
    pub states: Option<Map<String, Value>>,
    /// Emitted ancestors above this node (0 = top).
    pub depth: u32,
    pub editable: bool,
    pub focusable: bool,
    /// Spec 030 R1: backend id of the `<iframe>` whose same-process document holds the
    /// node; `None` for the top document.
    pub frame_host: Option<i64>,
    /// Spec 030 R2: inside the UA popup of a native `<select>` (`MenuListPopup`): chosen
    /// with `select` on the combobox, never clicked, so `interactiveOnly` drops it.
    pub in_select_popup: bool,
}

/// Filters of one AX walk. `excluded` drops whole subtrees (the Canopy host); `scope`
/// starts the walk at the node of that backend id (`scopeRef`).
#[derive(Debug, Clone, Default)]
pub struct AxFilter<'a> {
    pub interactive_only: bool,
    pub role: Option<&'a str>,
    pub text: Option<&'a str>,
    pub max_depth: u32,
    pub excluded: &'a [i64],
    pub scope: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AxCollection {
    pub candidates: Vec<AxCandidate>,
    /// Emittable nodes were cut by `maxDepth`.
    pub depth_truncated: bool,
    /// With `scope`: whether its node was found in any tree.
    pub scope_found: bool,
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cut_name(name: String) -> (String, bool) {
    let limit = MAX_SNAPSHOT_NAME_CHARS as usize;
    if name.chars().count() > limit {
        (name.chars().take(limit).collect(), true)
    } else {
        (name, false)
    }
}

/// Root of a tree: the first node no other node lists as a child.
fn root_of(nodes: &[AxRawNode]) -> Option<&AxRawNode> {
    let children: std::collections::HashSet<&str> = nodes
        .iter()
        .flat_map(|node| node.child_ids.iter().map(String::as_str))
        .collect();
    nodes
        .iter()
        .find(|node| !children.contains(node.id.as_str()))
}

struct Walk<'a> {
    trees: Vec<HashMap<&'a str, &'a AxRawNode>>,
    /// `<iframe>` backend id of each tree (index 0, the top document: `None`).
    hosts: Vec<Option<i64>>,
    roots: Vec<Option<&'a AxRawNode>>,
    frames: HashMap<i64, usize>,
    excluded: &'a [i64],
    max_depth: u32,
    out: Vec<AxCandidate>,
    /// Name was empty when emitted: `StaticText` below may complete it.
    foldable: Vec<bool>,
    depth_truncated: bool,
}

#[derive(Clone, Copy)]
struct Context {
    tree: usize,
    depth: u32,
    fold_target: Option<usize>,
    in_select_popup: bool,
}

impl<'a> Walk<'a> {
    fn new(
        main: &'a [AxRawNode],
        frames: &'a HashMap<i64, Vec<AxRawNode>>,
        filter: &AxFilter<'a>,
    ) -> Self {
        let index = |nodes: &'a [AxRawNode]| -> HashMap<&'a str, &'a AxRawNode> {
            nodes.iter().map(|node| (node.id.as_str(), node)).collect()
        };
        let mut trees = vec![index(main)];
        let mut roots = vec![root_of(main)];
        let mut hosts = vec![None];
        let mut frame_index = HashMap::new();
        for (host, nodes) in frames {
            frame_index.insert(*host, trees.len());
            trees.push(index(nodes));
            roots.push(root_of(nodes));
            hosts.push(Some(*host));
        }
        Self {
            trees,
            hosts,
            roots,
            frames: frame_index,
            excluded: filter.excluded,
            max_depth: filter.max_depth,
            out: Vec::new(),
            foldable: Vec::new(),
            depth_truncated: false,
        }
    }

    fn fold(&mut self, target: Option<usize>, text: &str) {
        let Some(index) = target else { return };
        if !self.foldable[index] || self.out[index].name_truncated {
            return;
        }
        let text = collapse(text);
        if text.is_empty() {
            return;
        }
        let candidate = &mut self.out[index];
        let joined = if candidate.name.is_empty() {
            text
        } else {
            format!("{} {}", candidate.name, text)
        };
        let (name, truncated) = cut_name(joined);
        candidate.name = name;
        candidate.name_truncated = truncated;
    }

    /// Iterative preorder walk (no recursion: pages nest deeply and commands may run on a
    /// small cooperative stack).
    fn walk(&mut self, start: &'a AxRawNode, context: Context) {
        let mut stack: Vec<(&'a AxRawNode, Context)> = vec![(start, context)];
        while let Some((node, ctx)) = stack.pop() {
            if node
                .backend_id
                .is_some_and(|backend| self.excluded.contains(&backend))
            {
                continue;
            }
            let mut children_ctx = ctx;
            let mut descend = true;
            let role = node.role.as_str();
            if role == "MenuListPopup" {
                children_ctx.in_select_popup = true;
            }
            let name = collapse(&node.name);
            if node.ignored || AX_ROOT_ROLES.contains(&role) {
                // Transparent: children take this node's place.
            } else if role == "StaticText" {
                self.fold(ctx.fold_target, &node.name);
                descend = false;
            } else if AX_SKIPPED_ROLES.contains(&role) || node.backend_id.is_none() {
                descend = role != "InlineTextBox";
            } else if AX_GENERIC_ROLES.contains(&role) && name.is_empty() {
                // Transparent container.
            } else if ctx.depth > self.max_depth {
                self.depth_truncated = true;
                descend = false;
            } else {
                let (name, name_truncated) = cut_name(name);
                let editable = node.properties.contains_key("editable");
                self.foldable.push(name.is_empty());
                self.out.push(AxCandidate {
                    backend_id: node.backend_id.unwrap_or_default(),
                    role: node.role.clone(),
                    name,
                    name_truncated,
                    states: ax_states(&node.properties),
                    depth: ctx.depth,
                    editable,
                    focusable: node.properties.get("focusable") == Some(&Value::Bool(true)),
                    frame_host: self.hosts[ctx.tree],
                    in_select_popup: ctx.in_select_popup,
                });
                children_ctx = Context {
                    tree: ctx.tree,
                    depth: ctx.depth + 1,
                    fold_target: Some(self.out.len() - 1),
                    in_select_popup: children_ctx.in_select_popup,
                };
                // The UA's inner editor of a text field is not page content.
                if editable && AX_TEXT_CONTROL_ROLES.contains(&role) {
                    descend = false;
                }
            }
            if !descend {
                continue;
            }
            // A same-process iframe continues into its own document's tree.
            if role == "Iframe"
                && let Some(&tree) = node.backend_id.and_then(|host| self.frames.get(&host))
            {
                if let Some(root) = self.roots[tree] {
                    stack.push((
                        root,
                        Context {
                            tree,
                            ..children_ctx
                        },
                    ));
                }
                continue;
            }
            for child in node.child_ids.iter().rev() {
                if let Some(child) = self.trees[ctx.tree].get(child.as_str()).copied() {
                    stack.push((child, children_ctx));
                }
            }
        }
    }
}

/// Walk the main tree (and same-process iframe trees keyed by their `<iframe>` backend id)
/// and return the nodes that pass the structural rules and the filters, in document order.
pub fn collect_ax_candidates(
    main: &[AxRawNode],
    frames: &HashMap<i64, Vec<AxRawNode>>,
    filter: &AxFilter,
) -> AxCollection {
    let mut walk = Walk::new(main, frames, filter);
    let mut scope_found = filter.scope.is_none();
    let start = Context {
        tree: 0,
        depth: 0,
        fold_target: None,
        in_select_popup: false,
    };
    match filter.scope {
        None => {
            if let Some(root) = walk.roots[0] {
                walk.walk(root, start);
            }
        }
        Some(scope) => {
            let mut found = None;
            for (tree, nodes) in walk.trees.iter().enumerate() {
                if let Some(node) = nodes
                    .values()
                    .copied()
                    .find(|node| node.backend_id == Some(scope))
                {
                    found = Some((node, tree));
                    break;
                }
            }
            if let Some((node, tree)) = found {
                scope_found = true;
                walk.walk(node, Context { tree, ..start });
            }
        }
    }
    let role = filter.role.map(str::trim).filter(|role| !role.is_empty());
    let text = filter
        .text
        .map(|text| text.trim().to_lowercase())
        .filter(|text| !text.is_empty());
    let candidates = walk
        .out
        .into_iter()
        .filter(|candidate| role.is_none_or(|role| candidate.role.eq_ignore_ascii_case(role)))
        .filter(|candidate| {
            text.as_deref()
                .is_none_or(|text| candidate.name.to_lowercase().contains(text))
        })
        .filter(|candidate| {
            !filter.interactive_only
                || (!candidate.in_select_popup
                    && is_interactive(&candidate.role, candidate.editable, candidate.focusable))
        })
        .collect();
    AxCollection {
        candidates,
        depth_truncated: walk.depth_truncated,
        scope_found,
    }
}

/// Spec 030 R4: put the AX nodes of one cross-origin frame (`f<n>`, read through the
/// frame's own DevTools session) in place of the nodes the DOM probe filled it with. They
/// go where that frame's first node was or, when it had none, before the first node of a
/// later frame; nodes of other frames and of the top document stay as they are.
pub fn splice_frame_nodes(
    merged: Vec<SnapshotNode>,
    frame_id: &str,
    ax: Vec<SnapshotNode>,
) -> Vec<SnapshotNode> {
    let number = |id: &str| {
        id.strip_prefix('f')
            .and_then(|digits| digits.parse::<u32>().ok())
    };
    let wanted = number(frame_id);
    let at = merged
        .iter()
        .position(|node| node.frame_id.as_deref() == Some(frame_id))
        .or_else(|| {
            merged.iter().position(|node| {
                matches!(
                    (node.frame_id.as_deref().and_then(number), wanted),
                    (Some(other), Some(wanted)) if other > wanted
                )
            })
        })
        .unwrap_or(merged.len());
    let mut out = Vec::with_capacity(merged.len() + ax.len());
    let mut ax = Some(ax);
    for (index, node) in merged.into_iter().enumerate() {
        if index == at {
            out.extend(ax.take().unwrap_or_default());
        }
        if node.frame_id.as_deref() != Some(frame_id) {
            out.push(node);
        }
    }
    out.extend(ax.take().unwrap_or_default());
    out
}

/// Spec 036 R3: deepest chain of cross-origin frames (one DevTools session each) that
/// `snapshot mode:"ax"` follows to reach a nested frame.
pub const MAX_FRAME_SESSION_DEPTH: usize = 8;

/// Spec 036 R3: the cross-origin frames whose DevTools sessions lead to `frame`, outermost
/// first and `frame` last. `hosts` maps each bound frame to the probe root hosting its
/// `<iframe>` (`0` = the top document). `None` when `frame` is the top document, the chain
/// is broken (a frame without a binding), loops or is deeper than
/// [`MAX_FRAME_SESSION_DEPTH`].
pub fn frame_session_chain(hosts: &HashMap<u32, u32>, frame: u32) -> Option<Vec<u32>> {
    let mut chain = Vec::new();
    let mut current = frame;
    while current != 0 {
        if chain.len() >= MAX_FRAME_SESSION_DEPTH || chain.contains(&current) {
            return None;
        }
        chain.push(current);
        current = *hosts.get(&current)?;
    }
    chain.reverse();
    (!chain.is_empty()).then_some(chain)
}

/// Spec 036 R2: first bytes of the line a probe returns when it runs as one DevTools
/// evaluation (`Runtime.callFunctionOn` with `returnByValue`) instead of the console
/// channel; its JSON payload follows.
pub const DIRECT_PROBE_PREFIX: &str = "NAUTAZ_PROBE:devtools:";

/// Spec 036 R2: the probe payload of a direct DevTools evaluation answer. An exception, a
/// probe that sent nothing, another line or invalid JSON is an error, never an empty
/// payload.
pub fn direct_probe_payload(answer: &Value) -> Result<Value, String> {
    if let Some(details) = answer.get("exceptionDetails") {
        return Err(format!("probe threw: {details}"));
    }
    let line = answer["result"]["value"]
        .as_str()
        .ok_or("probe sent no payload")?;
    let payload = line
        .strip_prefix(DIRECT_PROBE_PREFIX)
        .ok_or("not a direct probe payload")?;
    serde_json::from_str(payload).map_err(|error| format!("invalid probe JSON: {error}"))
}

/// Spec 024 R12: a failed DevTools step of `mode:"ax"` is a typed `AX_UNAVAILABLE`, never
/// a silent fallback to the DOM probe (the client decides whether to retry with `dom`).
pub fn ax_unavailable(step: &str, detail: &str) -> CommandError {
    CommandError::new(
        "AX_UNAVAILABLE",
        format!("accessibility tree unavailable ({step}: {detail}); retry or use mode:\"dom\""),
    )
    .with_details(serde_json::json!({"step": step, "retry": "mode:dom"}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `(id, role, name, backend, children, ignored, properties)`.
    /// `(id, role, name, backend id, child ids, ignored, properties)`.
    type RawSpec<'a> = (
        &'a str,
        &'a str,
        &'a str,
        Option<i64>,
        &'a [&'a str],
        bool,
        Value,
    );

    fn tree(nodes: &[RawSpec]) -> Vec<AxRawNode> {
        let raw = json!({"nodes": nodes.iter().map(|(id, role, name, backend, children, ignored, props)| {
            let props: Vec<Value> = props.as_object().map(|map| map.iter().map(|(k, v)| json!({"name": k, "value": {"type": "x", "value": v}})).collect()).unwrap_or_default();
            json!({"nodeId": id, "ignored": ignored, "role": {"value": role}, "name": {"value": name},
                   "backendDOMNodeId": backend, "childIds": children, "properties": props})
        }).collect::<Vec<_>>()});
        parse_ax_tree(&raw)
    }

    fn page() -> Vec<AxRawNode> {
        // Out of preorder on purpose, like Chromium's `nodes`.
        tree(&[
            (
                "1",
                "RootWebArea",
                "Spike",
                Some(1),
                &["2", "3", "4", "6", "8", "10", "12", "14"],
                false,
                json!({"focusable": true}),
            ),
            (
                "3",
                "link",
                "Ayuda",
                Some(3),
                &["31"],
                false,
                json!({"focusable": true}),
            ),
            (
                "31",
                "StaticText",
                "Ayuda",
                Some(31),
                &["311"],
                false,
                json!({}),
            ),
            ("311", "InlineTextBox", "Ayuda", None, &[], false, json!({})),
            (
                "2",
                "button",
                "Entrar",
                Some(2),
                &["21"],
                false,
                json!({"focusable": true, "invalid": "false"}),
            ),
            (
                "21",
                "StaticText",
                "Entrar",
                Some(21),
                &[],
                false,
                json!({}),
            ),
            ("4", "generic", "", Some(4), &["5"], false, json!({})),
            (
                "5",
                "switch",
                "Wifi",
                Some(5),
                &[],
                false,
                json!({"checked": "true", "focusable": true}),
            ),
            ("6", "none", "", Some(6), &["7"], true, json!({})),
            ("7", "button", "Hidden btn", Some(7), &[], true, json!({})),
            (
                "8",
                "paragraph",
                "",
                Some(8),
                &["81", "82"],
                false,
                json!({}),
            ),
            (
                "81",
                "StaticText",
                "Some  paragraph",
                Some(81),
                &[],
                false,
                json!({}),
            ),
            ("82", "StaticText", "text", Some(82), &[], false, json!({})),
            (
                "10",
                "textbox",
                "Nombre",
                Some(10),
                &["101"],
                false,
                json!({"editable": "plaintext", "focusable": true, "required": false}),
            ),
            (
                "101",
                "generic",
                "",
                Some(101),
                &["102"],
                false,
                json!({"editable": "plaintext"}),
            ),
            (
                "102",
                "StaticText",
                "typed",
                Some(102),
                &[],
                false,
                json!({}),
            ),
            ("12", "generic", "", Some(12), &["13"], false, json!({})),
            (
                "13",
                "generic",
                "",
                Some(13),
                &["131"],
                false,
                json!({"focusable": true}),
            ),
            (
                "131",
                "StaticText",
                "loose text",
                Some(131),
                &[],
                false,
                json!({}),
            ),
            (
                "14",
                "nautaz-host",
                "",
                Some(99),
                &["141"],
                false,
                json!({}),
            ),
            (
                "141",
                "button",
                "Canopy close",
                Some(141),
                &[],
                false,
                json!({}),
            ),
        ])
    }

    fn collect(filter: AxFilter) -> AxCollection {
        collect_ax_candidates(&page(), &HashMap::new(), &filter)
    }

    fn roles(collection: &AxCollection) -> Vec<(String, String, u32)> {
        collection
            .candidates
            .iter()
            .map(|c| (c.role.clone(), c.name.clone(), c.depth))
            .collect()
    }

    fn all() -> AxFilter<'static> {
        AxFilter {
            max_depth: 32,
            ..Default::default()
        }
    }

    #[test]
    fn s024_ax_filter_drops_ignored_generic_and_redundant_static_text() {
        let got = collect(all());
        let names: Vec<(&str, &str, u32)> = got
            .candidates
            .iter()
            .map(|c| (c.role.as_str(), c.name.as_str(), c.depth))
            .collect();
        assert_eq!(
            names,
            vec![
                ("button", "Entrar", 0),
                ("link", "Ayuda", 0),
                ("switch", "Wifi", 0),
                // Text is folded into the nameless paragraph, whitespace collapsed.
                ("paragraph", "Some paragraph text", 0),
                // The inner editor of the text field never shows.
                ("textbox", "Nombre", 0),
                ("nautaz-host", "", 0),
                ("button", "Canopy close", 1),
            ],
            "{:?}",
            roles(&got)
        );
        let button = &got.candidates[0];
        assert_eq!(button.backend_id, 2);
        assert!(button.focusable && !button.editable);
        assert!(got.candidates[4].editable);
        assert!(!got.depth_truncated);
    }

    #[test]
    fn s024_r4_ax_filter_drops_canopy_host_subtree() {
        let filter = AxFilter {
            excluded: &[99],
            ..all()
        };
        let got = collect(filter);
        assert!(
            got.candidates
                .iter()
                .all(|c| c.backend_id != 99 && c.name != "Canopy close"),
            "{:?}",
            roles(&got)
        );
        assert_eq!(got.candidates.len(), 5);
    }

    #[test]
    fn s024_ax_states_keep_only_non_default_properties() {
        let props = |value: Value| value.as_object().unwrap().clone();
        assert_eq!(
            ax_states(&props(
                json!({"focusable": true, "invalid": "false", "required": false, "selected": false, "disabled": false})
            )),
            None
        );
        assert_eq!(
            Value::Object(
                ax_states(&props(
                    json!({"checked": "false", "expanded": false, "level": 2})
                ))
                .unwrap()
            ),
            json!({"checked": false, "expanded": false, "level": 2})
        );
        assert_eq!(
            Value::Object(ax_states(&props(json!({"checked": "mixed", "pressed": "true", "disabled": true, "focused": true, "required": true, "selected": true, "invalid": "spelling"}))).unwrap()),
            json!({"checked": "mixed", "pressed": true, "disabled": true, "focused": true, "required": true, "selected": true, "invalid": "spelling"})
        );
        let got = collect(all());
        assert_eq!(
            got.candidates[2].states.clone().map(Value::Object),
            Some(json!({"checked": true}))
        );
        assert_eq!(got.candidates[0].states, None, "invalid:false is default");
    }

    #[test]
    fn s024_r5_interactive_roles_are_closed_and_filter_both_modes() {
        assert_eq!(
            AX_INTERACTIVE_ROLES.to_vec(),
            vec![
                "button",
                "link",
                "textbox",
                "searchbox",
                "combobox",
                "listbox",
                "option",
                "checkbox",
                "radio",
                "switch",
                "slider",
                "spinbutton",
                "tab",
                "menuitem",
                "menuitemcheckbox",
                "menuitemradio",
                "treeitem"
            ]
        );
        assert!(is_interactive_role("Button"));
        assert!(!is_interactive_role("heading"));
        assert!(is_interactive("generic", true, false));
        assert!(is_interactive("generic", false, true));
        assert!(!is_interactive("paragraph", false, false));
        // AX mode.
        let got = collect(AxFilter {
            interactive_only: true,
            excluded: &[99],
            ..all()
        });
        let names: Vec<&str> = got.candidates.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["Entrar", "Ayuda", "Wifi", "Nombre"]);
        // DOM mode, on probe nodes.
        let node = |role: &str, editable: bool, focusable: bool| -> SnapshotNode {
            serde_json::from_value(json!({
                "ref": "r1", "path": "", "tag": "div", "role": role, "name": "",
                "rect": {"x": 0, "y": 0, "width": 1, "height": 1}, "editable": editable,
                "visible": true, "depth": 0, "childCount": 0, "focusable": focusable
            }))
            .unwrap()
        };
        assert!(snapshot_node_is_interactive(&node(
            "checkbox", false, false
        )));
        assert!(snapshot_node_is_interactive(&node("", true, false)));
        assert!(snapshot_node_is_interactive(&node("", false, true)));
        assert!(!snapshot_node_is_interactive(&node(
            "heading", false, false
        )));
    }

    #[test]
    fn s024_ax_role_text_depth_and_scope_filters() {
        let got = collect(AxFilter {
            role: Some(" BUTTON "),
            ..all()
        });
        assert_eq!(got.candidates.len(), 2);
        let got = collect(AxFilter {
            text: Some("PARAGRAPH"),
            ..all()
        });
        assert_eq!(got.candidates.len(), 1);
        assert_eq!(got.candidates[0].role, "paragraph");
        // Depth counts emitted ancestors; deeper nodes are cut and reported.
        let got = collect(AxFilter {
            max_depth: 0,
            ..all()
        });
        assert!(got.depth_truncated);
        assert!(got.candidates.iter().all(|c| c.depth == 0));
        // scopeRef starts at that node (inclusive).
        let got = collect(AxFilter {
            scope: Some(99),
            ..all()
        });
        assert!(got.scope_found);
        assert_eq!(
            roles(&got),
            vec![
                ("nautaz-host".to_string(), String::new(), 0),
                ("button".to_string(), "Canopy close".to_string(), 1)
            ]
        );
        let got = collect(AxFilter {
            scope: Some(12345),
            ..all()
        });
        assert!(!got.scope_found && got.candidates.is_empty());
    }

    #[test]
    fn s024_ax_same_process_iframe_trees_are_spliced_in_place() {
        let main = tree(&[
            (
                "1",
                "RootWebArea",
                "Top",
                Some(1),
                &["2", "3", "4"],
                false,
                json!({}),
            ),
            ("2", "button", "Before", Some(2), &[], false, json!({})),
            ("3", "Iframe", "", Some(30), &[], false, json!({})),
            ("4", "button", "After", Some(4), &[], false, json!({})),
        ]);
        let inner = tree(&[
            (
                "i1",
                "RootWebArea",
                "Inner",
                Some(5),
                &["i2"],
                false,
                json!({}),
            ),
            ("i2", "button", "Inner btn", Some(6), &[], false, json!({})),
        ]);
        assert_eq!(ax_iframe_hosts(&main), vec![30]);
        let frames = HashMap::from([(30, inner)]);
        let got = collect_ax_candidates(&main, &frames, &all());
        let names: Vec<&str> = got.candidates.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["Before", "Inner btn", "After"]);
        // Spec 030 R1: each candidate says which document it lives in (the engine parks
        // the top document's elements in one batched call).
        let hosts: Vec<Option<i64>> = got.candidates.iter().map(|c| c.frame_host).collect();
        assert_eq!(hosts, vec![None, Some(30), None]);
        // Without its tree (cross-origin), the iframe contributes nothing here.
        let got = collect_ax_candidates(&main, &HashMap::new(), &all());
        assert_eq!(got.candidates.len(), 2);
    }

    #[test]
    fn s024_ax_long_names_are_cut_and_marked() {
        let long = "x".repeat(500);
        let main = tree(&[
            ("1", "RootWebArea", "", Some(1), &["2"], false, json!({})),
            ("2", "heading", &long, Some(2), &[], false, json!({})),
        ]);
        let got = collect_ax_candidates(&main, &HashMap::new(), &all());
        assert_eq!(
            got.candidates[0].name.chars().count(),
            MAX_SNAPSHOT_NAME_CHARS as usize
        );
        assert!(got.candidates[0].name_truncated);
    }

    #[test]
    fn s024_r12_devtools_failures_map_to_ax_unavailable() {
        let error = ax_unavailable("Accessibility.getFullAXTree", "timed out");
        assert_eq!(error.code, "AX_UNAVAILABLE");
        assert!(error.message.contains("getFullAXTree") && error.message.contains("timed out"));
        assert!(error.message.contains("mode:\"dom\""));
    }

    #[test]
    fn s030_r1_typed_tree_parse_equals_the_value_parse() {
        // The raw bytes of `getFullAXTree` parse straight into `AxRawNode`s (no
        // intermediate `serde_json::Value`), with exactly the same result.
        let raw = json!({"nodes": [
            {"nodeId": "1", "ignored": false, "role": {"type": "internalRole", "value": "RootWebArea"},
             "chromeRole": {"type": "internalRole", "value": 144},
             "name": {"type": "computedString", "value": "Top", "sources": [{"type": "relatedElement"}]},
             "properties": [{"name": "focusable", "value": {"type": "booleanOrUndefined", "value": true}}],
             "childIds": ["2", "3"], "backendDOMNodeId": 1, "frameId": "F"},
            {"nodeId": "2", "ignored": true, "ignoredReasons": [{"name": "ariaHiddenElement"}],
             "role": {"type": "role", "value": "none"}, "childIds": [], "parentId": "1"},
            {"nodeId": "3", "ignored": false, "role": {"type": "role", "value": "checkbox"},
             "name": {"type": "computedString", "value": "Recordarme"},
             "properties": [{"name": "checked", "value": {"type": "tristate", "value": "false"}},
                            {"name": "level", "value": {"type": "integer", "value": 2}},
                            {"name": "broken"}],
             "childIds": [], "backendDOMNodeId": 7},
            {"ignored": false, "role": {"value": "button"}},
            {"nodeId": "4", "role": {"value": 5}, "name": {"value": null}}
        ]});
        let bytes = serde_json::to_vec(&raw).unwrap();
        assert_eq!(parse_ax_tree_bytes(&bytes).unwrap(), parse_ax_tree(&raw));
        assert_eq!(parse_ax_tree_bytes(&bytes).unwrap().len(), 4);
        assert_eq!(parse_ax_tree_bytes(br#"{"nodes": []}"#).unwrap(), vec![]);
        assert_eq!(parse_ax_tree_bytes(b"{}").unwrap(), vec![]);
        assert!(parse_ax_tree_bytes(b"not json").is_err());
    }

    fn frame_node(reference: &str, frame_id: Option<&str>, name: &str) -> SnapshotNode {
        let mut node: SnapshotNode = serde_json::from_value(json!({
            "ref": reference, "path": "", "tag": "button", "role": "button", "name": name,
            "rect": {"x": 0, "y": 0, "width": 10, "height": 10}, "editable": false,
            "visible": true, "depth": 0, "childCount": 0
        }))
        .unwrap();
        node.frame_id = frame_id.map(str::to_string);
        node.cross_origin = frame_id.is_some();
        node
    }

    #[test]
    fn s030_r4_oopif_ax_nodes_replace_its_dom_fill_in_place() {
        // The DOM probe filled two cross-origin frames; the AX tree of f1 (read through its
        // own DevTools session) replaces f1's nodes where they were, f2 keeps its fill.
        let merged = vec![
            frame_node("f1:r1", Some("f1"), "dom a"),
            frame_node("f1:r2", Some("f1"), "dom b"),
            frame_node("f2:r1", Some("f2"), "dom c"),
        ];
        let ax = vec![
            frame_node("f1:r2", Some("f1"), "ax b"),
            frame_node("f1:r3", Some("f1"), "ax new"),
        ];
        let out = splice_frame_nodes(merged.clone(), "f1", ax.clone());
        let names: Vec<&str> = out.iter().map(|node| node.name.as_str()).collect();
        assert_eq!(names, vec!["ax b", "ax new", "dom c"]);
        // A frame that had no DOM fill (e.g. interactiveOnly matched nothing there) gets
        // its AX nodes before the frames that come after it.
        let out = splice_frame_nodes(vec![frame_node("f2:r1", Some("f2"), "dom c")], "f1", ax);
        let names: Vec<&str> = out.iter().map(|node| node.name.as_str()).collect();
        assert_eq!(names, vec!["ax b", "ax new", "dom c"]);
        // No AX nodes for the frame: its fill goes away (the tree says it has none).
        let out = splice_frame_nodes(merged, "f1", vec![]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "dom c");
    }

    #[test]
    fn s030_r2_interactive_only_skips_the_options_of_a_native_select() {
        // A native <select> is a combobox whose options live in the UA popup
        // (`MenuListPopup`): they are chosen with `select` on the combobox and have no box
        // to click, so `interactiveOnly` lists the combobox only. ARIA listbox options
        // are real page elements and stay. Without the filter the options still show.
        let main = tree(&[
            (
                "1",
                "RootWebArea",
                "",
                Some(1),
                &["2", "6"],
                false,
                json!({}),
            ),
            (
                "2",
                "combobox",
                "País",
                Some(2),
                &["3"],
                false,
                json!({"focusable": true}),
            ),
            (
                "3",
                "MenuListPopup",
                "",
                Some(3),
                &["4", "5"],
                false,
                json!({}),
            ),
            (
                "4",
                "option",
                "Perú",
                Some(4),
                &[],
                false,
                json!({"selected": true}),
            ),
            ("5", "option", "Chile", Some(5), &[], false, json!({})),
            ("6", "listbox", "Colores", Some(6), &["7"], false, json!({})),
            ("7", "option", "Rojo", Some(7), &[], false, json!({})),
        ]);
        let interactive = AxFilter {
            interactive_only: true,
            ..all()
        };
        let got = collect_ax_candidates(&main, &HashMap::new(), &interactive);
        let names: Vec<&str> = got.candidates.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["País", "Colores", "Rojo"]);
        let got = collect_ax_candidates(&main, &HashMap::new(), &all());
        let names: Vec<&str> = got.candidates.iter().map(|c| c.name.as_str()).collect();
        assert!(
            names.contains(&"Perú") && names.contains(&"Chile"),
            "{names:?}"
        );
    }

    #[test]
    fn s036_r3_session_chain_walks_nested_frames_outermost_first() {
        // f1 is hosted by the top document, f2 by f1, f3 by f2: reaching f3 needs the
        // session of f1, then f2, then f3 itself.
        let hosts = HashMap::from([(1, 0), (2, 1), (3, 2), (4, 0)]);
        assert_eq!(frame_session_chain(&hosts, 1), Some(vec![1]));
        assert_eq!(frame_session_chain(&hosts, 3), Some(vec![1, 2, 3]));
        assert_eq!(frame_session_chain(&hosts, 4), Some(vec![4]));
    }

    #[test]
    fn s036_r3_session_chain_rejects_broken_looping_and_deep_chains() {
        // The top document is not a cross-origin frame; an unbound frame or a parent
        // without a binding breaks the chain; a loop never ends; depth is bounded.
        let hosts = HashMap::from([(1, 0), (5, 9), (6, 7), (7, 6)]);
        assert_eq!(frame_session_chain(&hosts, 0), None);
        assert_eq!(frame_session_chain(&hosts, 2), None);
        assert_eq!(frame_session_chain(&hosts, 5), None);
        assert_eq!(frame_session_chain(&hosts, 6), None);
        let deep: HashMap<u32, u32> = (1..=MAX_FRAME_SESSION_DEPTH as u32 + 1)
            .map(|frame| (frame, frame - 1))
            .collect();
        assert_eq!(
            frame_session_chain(&deep, MAX_FRAME_SESSION_DEPTH as u32).map(|chain| chain.len()),
            Some(MAX_FRAME_SESSION_DEPTH)
        );
        assert_eq!(
            frame_session_chain(&deep, MAX_FRAME_SESSION_DEPTH as u32 + 1),
            None
        );
    }

    #[test]
    fn s036_r2_direct_probe_answer_is_the_probe_payload() {
        // `Runtime.callFunctionOn` with `returnByValue` answers the probe's own line.
        let line = format!("{DIRECT_PROBE_PREFIX}{{\"nodes\":[],\"revision\":3}}");
        let answer = json!({"result": {"type": "string", "value": line}});
        assert_eq!(
            direct_probe_payload(&answer),
            Ok(json!({"nodes": [], "revision": 3}))
        );
        // An exception, a probe that never sent, another line or broken JSON is an error
        // (the engine then falls back to the console channel).
        let thrown =
            json!({"result": {"type": "object"}, "exceptionDetails": {"text": "Uncaught"}});
        assert!(direct_probe_payload(&thrown).is_err());
        let silent = json!({"result": {"type": "object", "subtype": "null", "value": null}});
        assert!(direct_probe_payload(&silent).is_err());
        let other = json!({"result": {"type": "string", "value": "NAUTAZ_PROBE:abc:{}"}});
        assert!(direct_probe_payload(&other).is_err());
        let broken =
            json!({"result": {"type": "string", "value": format!("{DIRECT_PROBE_PREFIX}{{")}});
        assert!(direct_probe_payload(&broken).is_err());
    }
}
