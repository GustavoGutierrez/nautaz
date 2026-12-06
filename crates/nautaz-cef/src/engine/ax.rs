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
    CommandError, FrameBinding, FramePlacement, Page, SnapshotCollection, check_ref,
    collect_frame_scoped_snapshot, parse_reference, probe_error, ref_check, run_probe,
    snapshot_cross_origin_frames,
};
use cef::ImplBrowser;
use nautaz_protocol::{
    AxCandidate, AxFilter, AxRawNode, MAX_SNAPSHOT_LIMIT, SnapshotMode, SnapshotNode,
    SnapshotQuery, SnapshotScan, ax_iframe_hosts, ax_unavailable, collect_ax_candidates, frame_id,
    parse_ax_tree, parse_ax_tree_bytes, qualify_frame_nodes, splice_frame_nodes,
};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// Spec 030 R1: per-step wall time of one AX command, logged at debug level
/// (`NAUTAZ_LOG=nautaz_cef=debug`) to profile where the latency goes.
struct StepTimer {
    started: Instant,
    last: Instant,
    steps: Vec<(&'static str, f64)>,
}
impl StepTimer {
    fn start() -> Self {
        let now = Instant::now();
        Self {
            started: now,
            last: now,
            steps: Vec::new(),
        }
    }
    fn mark(&mut self, step: &'static str) {
        let now = Instant::now();
        self.steps
            .push((step, (now - self.last).as_secs_f64() * 1000.0));
        self.last = now;
    }
    fn log(&self, what: &str, nodes: usize) {
        let steps: Vec<String> = self
            .steps
            .iter()
            .map(|(step, ms)| format!("{step}={ms:.1}"))
            .collect();
        tracing::debug!(
            command = what,
            nodes,
            total_ms = format!("{:.1}", self.started.elapsed().as_secs_f64() * 1000.0),
            steps = steps.join(" "),
            "ax timings"
        );
    }
}

thread_local! {
    static TIMER: std::cell::RefCell<Option<StepTimer>> = const { std::cell::RefCell::new(None) };
}

/// Start timing one AX command on this thread (only when debug logging is on).
pub(super) fn timing_start() {
    if tracing::enabled!(tracing::Level::DEBUG) {
        TIMER.with(|timer| *timer.borrow_mut() = Some(StepTimer::start()));
    }
}

/// Close the current step of the AX command being timed, if any.
pub(super) fn timing_mark(step: &'static str) {
    TIMER.with(|timer| {
        if let Some(timer) = timer.borrow_mut().as_mut() {
            timer.mark(step);
        }
    });
}

/// Log and clear the timings of the AX command being timed, if any.
pub(super) fn timing_end(what: &str, nodes: usize) {
    TIMER.with(|timer| {
        if let Some(timer) = timer.borrow_mut().take() {
            timer.log(what, nodes);
        }
    });
}

const AX_OBJECT_GROUP: &str = "nautaz-ax";
/// Same-process iframe documents whose AX tree is fetched (breadth-first).
const MAX_AX_FRAMES: usize = 16;

/// Runs on each element (in its own frame's context) and parks it on the top window.
const STASH_FUNCTION: &str =
    "function(key, index) { const top = window.top; (top[key] || (top[key] = []))[index] = this; }";

/// Spec 030 R1: parks every top-document element in one call (arguments must all live in
/// the context of the object the function runs on, so same-process iframe elements still
/// go one by one with [`STASH_FUNCTION`]).
const STASH_MANY_FUNCTION: &str = "function(key, indexes, ...elements) { const top = window.top; const parked = top[key] || (top[key] = []); indexes.forEach((index, at) => { parked[index] = elements[at]; }); }";

/// Spec 030 R4: the same inside a cross-origin frame, whose `window.top` is out of reach:
/// the elements are parked on the frame's own window, where its probe reads them.
const STASH_MANY_SELF_FUNCTION: &str = "function(key, indexes, ...elements) { const parked = window[key] || (window[key] = []); indexes.forEach((index, at) => { parked[index] = elements[at]; }); }";

/// Maps the parked elements with the ordinary probe helpers (ref registry, geometry,
/// sensitive-field detection and value redaction).
const AX_MAP_BODY: &str = r#"
const options = __OPTIONS__;
const parked = window[options.key] || [];
try { delete window[options.key]; } catch (_) { window[options.key] = undefined; }
// Spec 030 R1: like `info`, without the DOM role/name heuristics (the AX tree gives both).
const axInfo = (el) => {
  const doc = el.ownerDocument;
  if (!doc || el === doc.documentElement || el === doc.body) return null;
  const tag = el.tagName.toLowerCase();
  const rect = el.getBoundingClientRect();
  const offset = frameOffset(el);
  return {
    tag, role: '', name: '', ref: refFor(el), path: pathOf(el, tag),
    rect: {
      x: Math.round(rect.x + offset.x),
      y: Math.round(rect.y + offset.y),
      width: Math.round(rect.width),
      height: Math.round(rect.height)
    },
    editable: isEditable(el)
  };
};
const nodes = [];
for (let index = 0; index < options.count; index++) {
  const el = parked[index];
  if (!el || el.nodeType !== 1 || !el.isConnected) { nodes.push(null); continue; }
  const node = axInfo(el);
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

/// Finds the Canopy overlay host, whose subtree never shows.
fn canopy_lookup() -> Value {
    json!({
        "expression": "document.documentElement && document.documentElement.querySelector(':scope > nautaz-canopy')",
        "objectGroup": AX_OBJECT_GROUP,
        "silent": true,
    })
}

fn canopy_host(tools: &mut DevTools, found: &Value) -> Result<Option<i64>, CommandError> {
    match found["result"]["objectId"].as_str() {
        Some(object_id) => backend_of_object(tools, object_id).map(Some),
        None => Ok(None),
    }
}

fn raw_step(name: &str, result: Result<Vec<u8>, String>) -> Result<Vec<u8>, CommandError> {
    step(name, result)
}

/// Spec 030 R3: parameters of the main `Accessibility.getFullAXTree`. Debug builds only
/// (never a release binary) honour `NAUTAZ_TEST_AX_FAULT=getFullAXTree`, which asks
/// DevTools for a frame that does not exist: a real protocol error on the real path, so
/// the E2E can prove `AX_UNAVAILABLE` with no silent fallback to the DOM probe.
fn main_tree_params() -> Value {
    #[cfg(debug_assertions)]
    if std::env::var("NAUTAZ_TEST_AX_FAULT").as_deref() == Ok("getFullAXTree") {
        return json!({"frameId": "nautaz-test-fault"});
    }
    json!({})
}

pub(super) fn fetch_ax_trees(page: &Page, tools: &mut DevTools) -> Result<AxTrees, CommandError> {
    require_responsive(page)?;
    // Spec 030 R1: the tree and the Canopy host lookup in one round trip, and the tree
    // parsed from its raw bytes into typed nodes (no `Value` tree of ~300 KB).
    let mut answers = step(
        "Accessibility.getFullAXTree",
        tools.call_batch_raw(&[
            ("Accessibility.getFullAXTree", main_tree_params()),
            ("Runtime.evaluate", canopy_lookup()),
        ]),
    )?
    .into_iter();
    let tree = raw_step(
        "Accessibility.getFullAXTree",
        answers.next().expect("two answers"),
    )?;
    let lookup = raw_step("Runtime.evaluate", answers.next().expect("two answers"))?;
    timing_mark("getFullAXTree");
    let main = match parse_ax_tree_bytes(&tree) {
        Ok(nodes) => nodes,
        Err(_) => parse_ax_tree(&serde_json::from_slice(&tree).unwrap_or(Value::Null)),
    };
    timing_mark("parseTree");
    let lookup: Value = serde_json::from_slice(&lookup).unwrap_or(Value::Null);
    let excluded: Vec<i64> = canopy_host(tools, &lookup)?.into_iter().collect();
    timing_mark("canopyHost");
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
    timing_mark("iframeTrees");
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
    map_candidates_in(
        page,
        tools,
        candidates,
        include_values,
        value_max_chars,
        None,
    )
}

/// [`map_ax_candidates`] in the top document (`frame: None`) or, spec 030 R4, inside one
/// cross-origin frame whose flat DevTools session `tools` is using: there the elements
/// are parked on the frame's own window and that frame's probe maps them.
fn map_candidates_in(
    page: &Page,
    tools: &mut DevTools,
    candidates: &[AxCandidate],
    include_values: bool,
    value_max_chars: u32,
    frame: Option<&cef::Frame>,
) -> Result<(Vec<Option<Value>>, u64), CommandError> {
    let stash_many = if frame.is_some() {
        STASH_MANY_SELF_FUNCTION
    } else {
        STASH_MANY_FUNCTION
    };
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
        timing_mark("resolveNode");
        let object_of = |result: &Result<Value, String>| -> Option<String> {
            Some(
                result.as_ref().ok()?["object"]["objectId"]
                    .as_str()?
                    .to_string(),
            )
        };
        let one_by_one = |index: usize, object_id: &str| {
            json!({
                "objectId": object_id,
                "functionDeclaration": STASH_FUNCTION,
                "arguments": [{"value": key}, {"value": index}],
                "silent": true,
            })
        };
        let mut top: Vec<(usize, String)> = Vec::new();
        let mut stash: Vec<Value> = Vec::new();
        for (index, (candidate, result)) in candidates.iter().zip(&resolved).enumerate() {
            let Some(object_id) = object_of(result) else {
                continue;
            };
            if candidate.frame_host.is_none() {
                top.push((index, object_id));
            } else {
                stash.push(one_by_one(index, &object_id));
            }
        }
        if let Some((_, first)) = top.first() {
            let mut arguments = vec![
                json!({"value": key}),
                json!({"value": top.iter().map(|(index, _)| index).collect::<Vec<_>>()}),
            ];
            arguments.extend(
                top.iter()
                    .map(|(_, object_id)| json!({"objectId": object_id})),
            );
            let batched = tools.call(
                "Runtime.callFunctionOn",
                json!({
                    "objectId": first,
                    "functionDeclaration": stash_many,
                    "arguments": arguments,
                    "silent": true,
                }),
            );
            if batched.is_err()
                || batched.is_ok_and(|answer| answer.get("exceptionDetails").is_some())
            {
                // Never lose a node: park them one by one instead.
                stash.extend(
                    top.iter()
                        .map(|(index, object_id)| one_by_one(*index, object_id)),
                );
            }
        }
        if !stash.is_empty() {
            step(
                "Runtime.callFunctionOn",
                tools.call_many("Runtime.callFunctionOn", stash),
            )?;
        }
        timing_mark("callFunctionOn");
    }
    let frame = match frame {
        Some(frame) => frame.clone(),
        None => page.browser.main_frame().ok_or("Missing frame")?,
    };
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
    timing_mark("mapProbe");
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

/// Spec 030 R4: the AX nodes of one cross-origin frame hosted by the top document. The
/// `<iframe>` element's `frameId` is the frame's DevTools target; a flat session attached
/// to it reads the frame's own tree, its elements are parked on the frame's window and the
/// frame's probe maps them: refs `f<n>:r<m>` of the frame's own registry, as in `dom`.
fn oopif_nodes(
    page: &Page,
    tools: &mut DevTools,
    query: &SnapshotQuery,
    placement: &FramePlacement,
    binding: &FrameBinding,
) -> Result<Vec<SnapshotNode>, CommandError> {
    let host = ref_backend(page, tools, &binding.host_ref)?;
    let described = step(
        "DOM.describeNode",
        tools.call(
            "DOM.describeNode",
            json!({"backendNodeId": host, "depth": 0}),
        ),
    )?;
    let target = described["node"]["frameId"]
        .as_str()
        .ok_or_else(|| ax_unavailable("DOM.describeNode", "iframe without frameId"))?
        .to_string();
    let attached = step(
        "Target.attachToTarget",
        tools.call(
            "Target.attachToTarget",
            json!({"targetId": target, "flatten": true}),
        ),
    )?;
    let session = attached["sessionId"]
        .as_str()
        .ok_or_else(|| ax_unavailable("Target.attachToTarget", "no sessionId"))?
        .to_string();
    tools.use_session(Some(session.clone()));
    let result = oopif_in_session(page, tools, query, placement, binding);
    tools.use_session(None);
    // Detaching drops the child session's remote objects and accessibility state.
    let _ = tools.notify("Target.detachFromTarget", json!({"sessionId": session}));
    result
}

fn oopif_in_session(
    page: &Page,
    tools: &mut DevTools,
    query: &SnapshotQuery,
    placement: &FramePlacement,
    binding: &FrameBinding,
) -> Result<Vec<SnapshotNode>, CommandError> {
    let tree = raw_step(
        "Accessibility.getFullAXTree",
        step(
            "Accessibility.getFullAXTree",
            tools.call_batch_raw(&[("Accessibility.getFullAXTree", json!({}))]),
        )?
        .remove(0),
    )?;
    let nodes = parse_ax_tree_bytes(&tree)
        .map_err(|detail| ax_unavailable("Accessibility.getFullAXTree", &detail))?;
    let filter = AxFilter {
        interactive_only: query.interactive_only,
        role: query.role.as_deref(),
        text: query.text.as_deref(),
        max_depth: query.max_depth,
        excluded: &[],
        scope: None,
    };
    let collection = collect_ax_candidates(&nodes, &HashMap::new(), &filter);
    let window =
        &collection.candidates[..collection.candidates.len().min(MAX_SNAPSHOT_LIMIT as usize)];
    let frame = page
        .browser
        .frame_by_identifier(Some(&binding.cef_id.as_str().into()))
        .ok_or_else(|| ax_unavailable("frame", "cross-origin frame is gone"))?;
    let (mapped, _) = map_candidates_in(
        page,
        tools,
        window,
        query.include_values,
        query.value_max_chars,
        Some(&frame),
    )?;
    let local: Vec<SnapshotNode> = window
        .iter()
        .zip(mapped)
        .filter_map(|(candidate, mapped)| ax_node(mapped?, candidate))
        .collect();
    Ok(qualify_frame_nodes(
        local,
        placement.number,
        &placement.chain,
        placement.offset,
    ))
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
/// Spec 030 R1: sent without waiting for the answers (DevTools keeps their order).
pub(super) fn release(tools: &mut DevTools) {
    let _ = tools.notify(
        "Runtime.releaseObjectGroup",
        json!({"objectGroup": AX_OBJECT_GROUP}),
    );
    let _ = tools.notify("Accessibility.disable", json!({}));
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
    timing_start();
    let mut tools = open_session(page)?;
    timing_mark("openSession");
    let result = collect_with(page, &mut tools, query);
    release(&mut tools);
    timing_mark("release");
    timing_end(
        "snapshot",
        result
            .as_ref()
            .map(|collection| collection.nodes.len())
            .unwrap_or(0),
    );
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
    timing_mark("filter");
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
    let mut frame_nodes: Vec<SnapshotNode> = merged
        .nodes
        .into_iter()
        .map(|mut node| {
            node.derivation = Some("dom-js".into());
            node
        })
        .collect();
    // Spec 030 R4: a cross-origin frame hosted by the top document gets its real AX tree
    // through its own flat DevTools session; on any failure it keeps the DOM fill.
    let bindings = page.shared.lock().unwrap().frame_bindings.clone();
    if !merged.placements.is_empty() {
        // Chromium creates the DevTools targets of OOPIFs lazily: listing them makes them
        // attachable (without it `Target.attachToTarget` finds no target).
        let _ = tools.call("Target.getTargets", json!({}));
    }
    for placement in &merged.placements {
        let Some(binding) = bindings
            .get(&placement.number)
            .filter(|binding| binding.root == 0)
        else {
            continue;
        };
        match oopif_nodes(page, tools, query, placement, binding) {
            Ok(ax) => {
                frame_nodes = splice_frame_nodes(frame_nodes, &frame_id(placement.number), ax);
            }
            Err(error) => tracing::debug!(
                frame = placement.number,
                error = %error.message,
                "ax: cross-origin frame keeps the DOM fill"
            ),
        }
    }
    timing_mark("crossOriginFrames");
    nodes.extend(frame_nodes);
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
