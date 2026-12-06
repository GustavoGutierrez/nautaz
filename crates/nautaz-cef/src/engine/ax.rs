//! Spec 024: `snapshot mode:"ax"` — Chromium's accessibility tree through the page's own
//! DevTools session, mapped onto the spec 007 ref registry.
//!
//! Flow: `Accessibility.getFullAXTree` for the main frame and every same-process iframe
//! (`DOM.describeNode` gives the iframe's `frameId`; an OOPIF has no tree here and is filled
//! by the DOM probe when `crossOriginFrames` is set). The pure filter
//! (`nautaz_protocol::collect_ax_candidates`) decides which nodes survive. The window of
//! survivors is mapped to refs with pipelined `DOM.resolveNode` + `Runtime.callFunctionOn`
//! calls that park each element in a temporary array on `window.top`, and one ordinary
//! probe that runs `refFor`/`info`/`safeValue` on them: same registry, same ref numbers,
//! same redaction as the DOM mode. Any DevTools failure is `AX_UNAVAILABLE`.

use super::devtools::DevTools;
use super::{
    CommandError, Page, SnapshotCollection, check_ref, collect_frame_scoped_snapshot,
    parse_reference, probe_error, ref_check, run_probe, snapshot_cross_origin_frames,
};
use cef::ImplBrowser;
use nautaz_protocol::{
    AxCandidate, AxFilter, AxRawNode, MAX_SNAPSHOT_LIMIT, SnapshotMode, SnapshotNode,
    SnapshotQuery, SnapshotScan, ax_iframe_hosts, ax_unavailable, collect_ax_candidates,
    parse_ax_tree,
};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::time::Duration;

const AX_OBJECT_GROUP: &str = "nautaz-ax";
/// Same-process iframe documents whose AX tree is fetched (breadth-first).
const MAX_AX_FRAMES: usize = 16;

/// Runs on each element (in its own frame's context) and parks it on the top window.
const STASH_FUNCTION: &str =
    "function(key, index) { const top = window.top; (top[key] || (top[key] = []))[index] = this; }";

/// Maps the parked elements with the ordinary probe helpers (ref registry, geometry,
/// sensitive-field detection and value redaction).
const AX_MAP_BODY: &str = r#"
const options = __OPTIONS__;
const parked = window[options.key] || [];
try { delete window[options.key]; } catch (_) { window[options.key] = undefined; }
const nodes = [];
for (let index = 0; index < options.count; index++) {
  const el = parked[index];
  if (!el || el.nodeType !== 1 || !el.isConnected) { nodes.push(null); continue; }
  const node = info(el);
  if (!node) { nodes.push(null); continue; }
  const root = el.getRootNode ? el.getRootNode() : null;
  let frame = null;
  try {
    const host = el.ownerDocument.defaultView ? el.ownerDocument.defaultView.frameElement : null;
    if (host) frame = pathOf(host, host.tagName.toLowerCase());
  } catch (_) { frame = null; }
  nodes.push({
    ...node,
    depth: 0,
    childCount: el.children.length,
    frame,
    shadow: !!(root && root.host),
    visible: isVisible(el),
    sensitive: isSensitiveField(el),
    ...safeValue(el, options.includeValues, options.valueMaxChars)
  });
}
const payload = { nodes, revision: ensureRegistry().revision };
if (JSON.stringify(payload).length > 120000) for (const node of nodes) if (node) node.path = '';
send(payload);
"#;

/// Probe body that resolves a ref (identity mode) and parks it for DevTools.
const AX_PARK_REF_BODY: &str = r#"
const options = __OPTIONS__;
window[options.key] = resolveRef(options.ref, null);
send({ parked: true });
"#;

fn step<T>(name: &str, result: Result<T, String>) -> Result<T, CommandError> {
    result.map_err(|detail| ax_unavailable(name, &detail))
}

fn park_key() -> String {
    format!("__nautazAx{}", uuid::Uuid::new_v4().simple())
}

/// A probe body with its options as one JSON literal (never spliced strings).
fn with_options(body: &str, options: Value) -> String {
    body.replace("__OPTIONS__", &options.to_string())
}

/// A JS dialog blocks the renderer and a crashed one never answers: fail fast instead of
/// letting every DevTools call time out.
fn require_responsive(page: &Page) -> Result<(), CommandError> {
    let surface = page.shared.lock().unwrap();
    if let Some(error) = surface.state.renderer_crashed() {
        return Err(error);
    }
    if let Some(dialog) = &surface.state.dialog {
        return Err(CommandError::dialog_open(&dialog.kind));
    }
    Ok(())
}

/// The main AX tree, same-process iframe trees keyed by their `<iframe>` backend id, and
/// the backend ids whose subtrees never show (the Canopy host).
pub(super) struct AxTrees {
    pub main: Vec<AxRawNode>,
    pub frames: HashMap<i64, Vec<AxRawNode>>,
    pub excluded: Vec<i64>,
}

fn backend_of_object(tools: &mut DevTools, object_id: &str) -> Result<i64, CommandError> {
    let node = step(
        "DOM.describeNode",
        tools.call("DOM.describeNode", json!({"objectId": object_id})),
    )?;
    node["node"]["backendNodeId"]
        .as_i64()
        .ok_or_else(|| ax_unavailable("DOM.describeNode", "no backendNodeId"))
}

fn canopy_host(tools: &mut DevTools) -> Result<Option<i64>, CommandError> {
    let found = step(
        "Runtime.evaluate",
        tools.call(
            "Runtime.evaluate",
            json!({
                "expression": "document.documentElement && document.documentElement.querySelector(':scope > nautaz-canopy')",
                "objectGroup": AX_OBJECT_GROUP,
                "silent": true,
            }),
        ),
    )?;
    match found["result"]["objectId"].as_str() {
        Some(object_id) => backend_of_object(tools, object_id).map(Some),
        None => Ok(None),
    }
}

pub(super) fn fetch_ax_trees(page: &Page, tools: &mut DevTools) -> Result<AxTrees, CommandError> {
    require_responsive(page)?;
    let main = parse_ax_tree(&step(
        "Accessibility.getFullAXTree",
        tools.call("Accessibility.getFullAXTree", json!({})),
    )?);
    let excluded: Vec<i64> = canopy_host(tools)?.into_iter().collect();
    let mut frames = HashMap::new();
    let mut queue: VecDeque<i64> = ax_iframe_hosts(&main).into();
    while let Some(host) = queue.pop_front() {
        if frames.len() >= MAX_AX_FRAMES {
            break;
        }
        // An iframe that vanished meanwhile is simply skipped.
        let Ok(described) = tools.call(
            "DOM.describeNode",
            json!({"backendNodeId": host, "depth": 0}),
        ) else {
            continue;
        };
        let node = &described["node"];
        // No `contentDocument`: another process (OOPIF), filled by the DOM probe.
        let (Some(frame_id), true) = (
            node["frameId"].as_str(),
            node["contentDocument"].is_object(),
        ) else {
            continue;
        };
        let Ok(tree) = tools.call("Accessibility.getFullAXTree", json!({"frameId": frame_id}))
        else {
            continue;
        };
        let nodes = parse_ax_tree(&tree);
        queue.extend(ax_iframe_hosts(&nodes));
        frames.insert(host, nodes);
    }
    Ok(AxTrees {
        main,
        frames,
        excluded,
    })
}

/// Backend id of a top-level ref (identity mode; STALE_REFERENCE as usual).
fn ref_backend(page: &Page, tools: &mut DevTools, reference: &str) -> Result<i64, CommandError> {
    check_ref(page, reference, None)?;
    ref_check(reference, None, None)?;
    let key = park_key();
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let value = run_probe(
        &page.shared,
        &frame,
        &with_options(AX_PARK_REF_BODY, json!({"key": key, "ref": reference})),
        Duration::from_secs(3),
    )?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    let expression = format!(
        "(() => {{ const el = window[{key}]; try {{ delete window[{key}]; }} catch (_) {{}} return el; }})()",
        key = serde_json::to_string(&key).expect("key")
    );
    let found = step(
        "Runtime.evaluate",
        tools.call(
            "Runtime.evaluate",
            json!({"expression": expression, "objectGroup": AX_OBJECT_GROUP, "silent": true}),
        ),
    )?;
    let object_id = found["result"]["objectId"]
        .as_str()
        .ok_or_else(|| {
            CommandError::new("STALE_REFERENCE", format!("STALE_REFERENCE:{reference}"))
        })?
        .to_string();
    backend_of_object(tools, &object_id)
}

/// Backend id of the first element matching a CSS `scope` (SCOPE_NOT_FOUND as in `dom`).
fn selector_backend(tools: &mut DevTools, selector: &str) -> Result<i64, CommandError> {
    let document = step(
        "Runtime.evaluate",
        tools.call(
            "Runtime.evaluate",
            json!({"expression": "document", "objectGroup": AX_OBJECT_GROUP, "silent": true}),
        ),
    )?;
    let document = document["result"]["objectId"]
        .as_str()
        .ok_or_else(|| ax_unavailable("Runtime.evaluate", "no document"))?
        .to_string();
    let found = tools
        .call(
            "Runtime.callFunctionOn",
            json!({
                "objectId": document,
                "functionDeclaration": "function(selector) { return this.querySelector(selector); }",
                "arguments": [{"value": selector}],
                "objectGroup": AX_OBJECT_GROUP,
                "silent": true,
            }),
        )
        .map_err(|error| CommandError::invalid_argument(format!("SCOPE_NOT_FOUND: {error}")))?;
    if found.get("exceptionDetails").is_some() {
        return Err(CommandError::invalid_argument(format!(
            "snapshot scope is not a valid selector: {selector}"
        )));
    }
    match found["result"]["objectId"].as_str() {
        Some(object_id) => {
            let object_id = object_id.to_string();
            backend_of_object(tools, &object_id)
        }
        None => Err(CommandError::invalid_argument(format!(
            "SCOPE_NOT_FOUND: {selector}"
        ))),
    }
}

/// Map candidates to probe nodes (`None` = the element could not be mapped) and return
/// the top document's mutation revision.
pub(super) fn map_ax_candidates(
    page: &Page,
    tools: &mut DevTools,
    candidates: &[AxCandidate],
    include_values: bool,
    value_max_chars: u32,
) -> Result<(Vec<Option<Value>>, u64), CommandError> {
    let key = park_key();
    if !candidates.is_empty() {
        let resolved = step(
            "DOM.resolveNode",
            tools.call_many(
                "DOM.resolveNode",
                candidates
                    .iter()
                    .map(|candidate| {
                        json!({"backendNodeId": candidate.backend_id, "objectGroup": AX_OBJECT_GROUP})
                    })
                    .collect(),
            ),
        )?;
        let stash: Vec<Value> = resolved
            .iter()
            .enumerate()
            .filter_map(|(index, result)| {
                let object_id = result.as_ref().ok()?["object"]["objectId"].as_str()?;
                Some(json!({
                    "objectId": object_id,
                    "functionDeclaration": STASH_FUNCTION,
                    "arguments": [{"value": key}, {"value": index}],
                    "silent": true,
                }))
            })
            .collect();
        step(
            "Runtime.callFunctionOn",
            tools.call_many("Runtime.callFunctionOn", stash),
        )?;
    }
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let value = run_probe(
        &page.shared,
        &frame,
        &with_options(
            AX_MAP_BODY,
            json!({
                "key": key,
                "count": candidates.len(),
                "includeValues": include_values,
                "valueMaxChars": value_max_chars,
            }),
        ),
        Duration::from_secs(10),
    )?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    let nodes = value["nodes"]
        .as_array()
        .map(|nodes| {
            nodes
                .iter()
                .map(|node| (!node.is_null()).then(|| node.clone()))
                .collect()
        })
        .unwrap_or_default();
    Ok((nodes, value["revision"].as_u64().unwrap_or(0)))
}

/// A probe node completed with what the AX tree knows (role, name, states, depth).
pub(super) fn ax_node(mapped: Value, candidate: &AxCandidate) -> Option<SnapshotNode> {
    let mut node: SnapshotNode = serde_json::from_value(mapped).ok()?;
    node.role = candidate.role.clone();
    node.name = candidate.name.clone();
    node.name_truncated = candidate.name_truncated;
    node.states = candidate.states.clone();
    node.depth = candidate.depth;
    node.editable |= candidate.editable;
    Some(node)
}

/// Close a session: drop remote objects and leave accessibility off again.
pub(super) fn release(tools: &mut DevTools) {
    let _ = tools.call(
        "Runtime.releaseObjectGroup",
        json!({"objectGroup": AX_OBJECT_GROUP}),
    );
    let _ = tools.call("Accessibility.disable", json!({}));
}

pub(super) fn open_session(page: &Page) -> Result<DevTools, CommandError> {
    require_responsive(page)?;
    DevTools::open_shared(&page.browser).map_err(|detail| ax_unavailable("open", &detail))
}

pub(super) fn collect_ax_snapshot(
    page: &Page,
    query: &SnapshotQuery,
) -> Result<SnapshotCollection, CommandError> {
    if let Some(reference) = &query.scope_ref
        && parse_reference(reference)?.0.is_some()
    {
        return collect_frame_scoped_snapshot(page, query, reference);
    }
    let mut tools = open_session(page)?;
    let result = collect_with(page, &mut tools, query);
    release(&mut tools);
    result
}

fn collect_with(
    page: &Page,
    tools: &mut DevTools,
    query: &SnapshotQuery,
) -> Result<SnapshotCollection, CommandError> {
    let trees = fetch_ax_trees(page, tools)?;
    let scope = match (&query.scope_ref, &query.scope) {
        (Some(reference), _) => Some(ref_backend(page, tools, reference)?),
        (None, Some(selector)) => Some(selector_backend(tools, selector)?),
        (None, None) => None,
    };
    let filter = AxFilter {
        interactive_only: query.interactive_only,
        role: query.role.as_deref(),
        text: query.text.as_deref(),
        max_depth: query.max_depth,
        excluded: &trees.excluded,
        scope,
    };
    let collection = collect_ax_candidates(&trees.main, &trees.frames, &filter);
    let total = collection.candidates.len();
    let merge_frames =
        query.cross_origin_frames && query.scope.is_none() && query.scope_ref.is_none();
    let (start, take) = if merge_frames {
        (0, MAX_SNAPSHOT_LIMIT as usize)
    } else {
        (
            (query.cursor as usize).min(total),
            query.limit.clamp(1, MAX_SNAPSHOT_LIMIT) as usize,
        )
    };
    let window = &collection.candidates[start..(start + take).min(total)];
    let (mapped, revision) = map_ax_candidates(
        page,
        tools,
        window,
        query.include_values,
        query.value_max_chars,
    )?;
    let mut nodes: Vec<SnapshotNode> = window
        .iter()
        .zip(mapped)
        .filter_map(|(candidate, mapped)| ax_node(mapped?, candidate))
        .collect();
    if !merge_frames {
        return Ok(SnapshotCollection {
            nodes,
            scan: SnapshotScan {
                offset: start as u32,
                matched: Some(total as u32),
                scan_truncated: false,
                depth_truncated: collection.depth_truncated,
            },
            revision,
            frames: None,
            top_level: true,
        });
    }
    // D5: cross-origin frames have no AX tree in this session; the DOM probe fills them
    // and every such node says so.
    let dom_query = SnapshotQuery {
        mode: SnapshotMode::Dom,
        ..query.clone()
    };
    let merged = snapshot_cross_origin_frames(page, &dom_query)?;
    let ax_count = nodes.len();
    nodes.extend(merged.nodes.into_iter().map(|mut node| {
        node.derivation = Some("dom-js".into());
        node
    }));
    Ok(SnapshotCollection {
        nodes,
        scan: SnapshotScan {
            offset: 0,
            matched: None,
            scan_truncated: merged.truncated || total > ax_count,
            depth_truncated: collection.depth_truncated || merged.depth_truncated,
        },
        revision,
        frames: Some(merged.listing),
        top_level: true,
    })
}
