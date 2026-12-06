//! Spec 024: `snapshot mode:"ax"` — Chromium's accessibility tree through the page's own
//! DevTools session, mapped onto the spec 007 ref registry.
//!
//! Flow: `Accessibility.getFullAXTree` for the main frame and every same-process iframe
//! (`DOM.describeNode` gives the iframe's `frameId`; an OOPIF has no tree here and is filled
//! by the DOM probe when `crossOriginFrames` is set). The pure filter
//! (`nautaz_protocol::collect_ax_candidates`) decides which nodes survive. The window of
//! survivors is mapped to refs with pipelined `DOM.resolveNode` + `Runtime.callFunctionOn`
//! calls and one evaluation of the ordinary probe that runs `refFor`/`info`/`safeValue` on
//! them: same registry, same ref numbers, same redaction as the DOM mode. Any DevTools
//! failure is `AX_UNAVAILABLE`.
//!
//! Spec 036: the probe runs as the body of that one `Runtime.callFunctionOn` (elements as
//! arguments, payload returned by value) instead of parking the elements and sending a
//! second probe through `execute_java_script` and the console channel (R2); cross-origin
//! frames nested in other cross-origin frames get their own flat session through the
//! sessions of the frames hosting them (R3), and `scopeRef` on an `f<n>:r<m>` ref reads that
//! frame's AX tree the same way (R4).

use super::devtools::DevTools;
use super::{
    CommandError, FrameBinding, FramePlacement, Page, SnapshotCollection, check_ref,
    collect_frame_scoped_snapshot, frame_by_number, parse_reference, probe_error, ref_check,
    ref_target, run_probe, snapshot_cross_origin_frames,
};
use cef::ImplBrowser;
use nautaz_protocol::{
    AxCandidate, AxFilter, AxRawNode, DIRECT_PROBE_PREFIX, MAX_SNAPSHOT_LIMIT, SnapshotMode,
    SnapshotNode, SnapshotQuery, SnapshotScan, ax_iframe_hosts, ax_unavailable,
    collect_ax_candidates, direct_probe_payload, frame_id, frame_session_chain, parse_ax_tree,
    parse_ax_tree_bytes, qualify_frame_nodes, splice_frame_nodes,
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

/// Runs on each element (in its own frame's context) and parks it on the top window: the
/// elements of same-process iframes live in another context than the mapping call, so they
/// cannot be its arguments.
const STASH_FUNCTION: &str =
    "function(key, index) { const top = window.top; (top[key] || (top[key] = []))[index] = this; }";

/// Spec 030 R4: the same inside a cross-origin frame, whose `window.top` is out of reach:
/// the element is parked on the frame's own window, where its probe reads it. Only the
/// fallback path parks one by one there.
const STASH_SELF_FUNCTION: &str =
    "function(key, index) { (window[key] || (window[key] = []))[index] = this; }";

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

/// Probe body that resolves a ref (`check`: `null` = identity mode, a number = strict) and
/// parks it for DevTools.
const AX_PARK_REF_BODY: &str = r#"
const options = __OPTIONS__;
window[options.key] = resolveRef(options.ref, options.check);
send({ parked: true });
"#;

/// Spec 036 R2: wall-clock budget of the one evaluation that parks and maps a window of
/// candidates (the console-channel probe it replaces had the same).
const MAP_TIMEOUT: Duration = Duration::from_secs(10);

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

/// Spec 036 R2: the ordinary probe (same template, ref registry, ref floor and redaction)
/// as the declaration of a DevTools function `(key, indexes, ...elements)`: it parks its
/// element arguments on `window[key]` at `indexes`, runs `body` and returns the line the
/// probe would have logged (its `console` is a local that keeps that line). One
/// `Runtime.callFunctionOn` instead of a parking call plus a console-channel probe.
fn direct_probe_function(page: &Page, body: &str) -> String {
    let floor = page.shared.lock().unwrap().state.ref_floor();
    let probe = super::PROBE_TEMPLATE
        .replace("__BODY__", body)
        .replace("__REF_FLOOR__", &floor.to_string())
        .replace("NAUTAZ_PROBE:__NONCE__:", DIRECT_PROBE_PREFIX);
    format!(
        "function(key, indexes, ...elements) {{\n\
         if (indexes.length) {{ const parked = window[key] || (window[key] = []); \
         indexes.forEach((index, at) => {{ parked[index] = elements[at]; }}); }}\n\
         let emitted = null;\n\
         const console = {{ log: (line) => {{ emitted = line; }} }};\n\
         {probe}\n\
         return emitted;\n}}"
    )
}

/// The payload of a direct probe, with the registry's next ref number observed (spec 007,
/// as `run_probe` does) and stripped.
fn direct_payload(page: &Page, answer: &Value) -> Result<Value, String> {
    let mut value = direct_probe_payload(answer)?;
    if let Some(next) = value
        .as_object_mut()
        .and_then(|object| object.remove("__refNext"))
        .and_then(|next| next.as_u64())
    {
        page.shared.lock().unwrap().state.observe_ref_next(next);
    }
    Ok(value)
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
    local_ref_backend(page, tools, reference, Value::Null)
}

/// Spec 036 R2/R3: backend id of a page-local ref of the document whose session `tools`
/// is using (the top document, or a cross-origin frame through its own session), in one
/// evaluation: the probe resolves the ref with `check` (`null` = identity mode, a revision
/// = strict) and the element itself is the answer. STALE_REFERENCE as usual.
fn local_ref_backend(
    page: &Page,
    tools: &mut DevTools,
    local: &str,
    check: Value,
) -> Result<i64, CommandError> {
    let key = park_key();
    let body = with_options(
        AX_PARK_REF_BODY,
        json!({"key": key, "ref": local, "check": check}),
    );
    let expression = format!(
        "(() => {{ const key = {key}; const line = ({function})(key, []); const el = window[key]; \
         try {{ delete window[key]; }} catch (_) {{}} return el || line; }})()",
        key = serde_json::to_string(&key).expect("key"),
        function = direct_probe_function(page, &body),
    );
    let found = step(
        "Runtime.evaluate",
        tools.call(
            "Runtime.evaluate",
            json!({"expression": expression, "objectGroup": AX_OBJECT_GROUP, "silent": true}),
        ),
    )?;
    let stale = || CommandError::new("STALE_REFERENCE", format!("STALE_REFERENCE:{local}"));
    match found["result"]["objectId"].as_str() {
        Some(object_id) => {
            let object_id = object_id.to_string();
            backend_of_object(tools, &object_id)
        }
        // No element: the probe's own line says why (STALE_REFERENCE, a dialog...).
        None => Err(match direct_payload(page, &found) {
            Ok(value) => probe_error(&value).unwrap_or_else(stale),
            Err(_) => stale(),
        }),
    }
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
/// cross-origin frame whose flat DevTools session `tools` is using (the elements are parked
/// on the frame's own window and that frame's probe maps them).
///
/// Spec 036 R2: one `Runtime.callFunctionOn` on the first top-document element parks the
/// top-document elements (its arguments) and maps the whole window with the ordinary probe,
/// returning the payload by value. Same-process iframe elements live in other contexts and
/// are parked first, one by one. If that call fails, the elements are parked one by one and
/// the probe goes through the console channel as before: a node is never lost.
fn map_candidates_in(
    page: &Page,
    tools: &mut DevTools,
    candidates: &[AxCandidate],
    include_values: bool,
    value_max_chars: u32,
    frame: Option<&cef::Frame>,
) -> Result<(Vec<Option<Value>>, u64), CommandError> {
    let stash_one = if frame.is_some() {
        STASH_SELF_FUNCTION
    } else {
        STASH_FUNCTION
    };
    let one_by_one = |key: &str, index: usize, object_id: &str| {
        json!({
            "objectId": object_id,
            "functionDeclaration": stash_one,
            "arguments": [{"value": key}, {"value": index}],
            "silent": true,
        })
    };
    let map_body = |key: &str| {
        with_options(
            AX_MAP_BODY,
            json!({
                "key": key,
                "count": candidates.len(),
                "includeValues": include_values,
                "valueMaxChars": value_max_chars,
            }),
        )
    };
    let mut top: Vec<(usize, String)> = Vec::new();
    let mut nested: Vec<(usize, String)> = Vec::new();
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
        for (index, (candidate, result)) in candidates.iter().zip(&resolved).enumerate() {
            let Some(object_id) = result
                .as_ref()
                .ok()
                .and_then(|answer| answer["object"]["objectId"].as_str())
            else {
                continue;
            };
            if candidate.frame_host.is_none() {
                top.push((index, object_id.to_string()));
            } else {
                nested.push((index, object_id.to_string()));
            }
        }
    }
    let key = park_key();
    if !nested.is_empty() {
        step(
            "Runtime.callFunctionOn",
            tools.call_many(
                "Runtime.callFunctionOn",
                nested
                    .iter()
                    .map(|(index, object_id)| one_by_one(&key, *index, object_id))
                    .collect(),
            ),
        )?;
    }
    let function = direct_probe_function(page, &map_body(&key));
    let direct = match top.first() {
        Some((_, first)) => {
            let mut arguments = vec![
                json!({"value": key}),
                json!({"value": top.iter().map(|(index, _)| index).collect::<Vec<_>>()}),
            ];
            arguments.extend(
                top.iter()
                    .map(|(_, object_id)| json!({"objectId": object_id})),
            );
            tools.call_for(
                "Runtime.callFunctionOn",
                json!({
                    "objectId": first,
                    "functionDeclaration": function,
                    "arguments": arguments,
                    "returnByValue": true,
                    "silent": true,
                }),
                MAP_TIMEOUT,
            )
        }
        // No top-document element (none mapped, or all inside same-process iframes): run
        // it in the session's default context, whose `window` holds what was parked.
        None => tools.call_for(
            "Runtime.evaluate",
            json!({
                "expression": format!(
                    "({function})({}, [])",
                    serde_json::to_string(&key).expect("key")
                ),
                "returnByValue": true,
                "silent": true,
            }),
            MAP_TIMEOUT,
        ),
    };
    timing_mark("mapCall");
    let value = match direct.map(|answer| direct_payload(page, &answer)) {
        Ok(Ok(value)) => value,
        failed => {
            tracing::debug!(
                ?failed,
                "ax: direct mapping failed, using the probe channel"
            );
            map_through_probe(page, tools, &top, &nested, &one_by_one, &map_body, frame)?
        }
    };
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

/// The spec 030 path, kept as the fallback of the direct mapping: every element parked one
/// by one under a fresh key, then the mapping probe through the console channel.
fn map_through_probe(
    page: &Page,
    tools: &mut DevTools,
    top: &[(usize, String)],
    nested: &[(usize, String)],
    one_by_one: &dyn Fn(&str, usize, &str) -> Value,
    map_body: &dyn Fn(&str) -> String,
    frame: Option<&cef::Frame>,
) -> Result<Value, CommandError> {
    let key = park_key();
    let stash: Vec<Value> = top
        .iter()
        .chain(nested)
        .map(|(index, object_id)| one_by_one(&key, *index, object_id))
        .collect();
    if !stash.is_empty() {
        step(
            "Runtime.callFunctionOn",
            tools.call_many("Runtime.callFunctionOn", stash),
        )?;
    }
    let frame = match frame {
        Some(frame) => frame.clone(),
        None => page.browser.main_frame().ok_or("Missing frame")?,
    };
    let value = run_probe(&page.shared, &frame, &map_body(&key), MAP_TIMEOUT)?;
    timing_mark("mapProbe");
    Ok(value)
}

/// The DevTools target of the cross-origin frame shown by the `<iframe>` whose page-local
/// ref is `host_ref`, in the document whose session `tools` is using: the element's
/// `frameId` is the frame's target id.
fn hosted_target(
    page: &Page,
    tools: &mut DevTools,
    host_ref: &str,
) -> Result<String, CommandError> {
    let host = local_ref_backend(page, tools, host_ref, Value::Null)?;
    let described = step(
        "DOM.describeNode",
        tools.call(
            "DOM.describeNode",
            json!({"backendNodeId": host, "depth": 0}),
        ),
    )?;
    described["node"]["frameId"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| ax_unavailable("DOM.describeNode", "iframe without frameId"))
}

/// Spec 030 R4, spec 036 R3: a flat DevTools session attached to cross-origin frame
/// `number`. Each frame of its chain (outermost first, [`frame_session_chain`]) has its
/// `<iframe>` resolved in the session of the frame hosting it (the page's own for the
/// outermost) and is attached from the page's session; the intermediate sessions are
/// detached as soon as the next one exists. `tools` is back on the page's session when this
/// returns; the caller detaches the returned session.
fn attach_frame_session(
    page: &Page,
    tools: &mut DevTools,
    bindings: &HashMap<u32, FrameBinding>,
    number: u32,
) -> Result<String, CommandError> {
    let hosts: HashMap<u32, u32> = bindings
        .iter()
        .map(|(frame, binding)| (*frame, binding.root))
        .collect();
    let chain = frame_session_chain(&hosts, number)
        .ok_or_else(|| ax_unavailable("Target.attachToTarget", "unknown frame chain"))?;
    let mut session: Option<String> = None;
    for frame in chain {
        tools.use_session(session.clone());
        let target = hosted_target(page, tools, &bindings[&frame].host_ref);
        tools.use_session(None);
        let attached = target.and_then(|target| {
            let answer = step(
                "Target.attachToTarget",
                tools.call(
                    "Target.attachToTarget",
                    json!({"targetId": target, "flatten": true}),
                ),
            )?;
            answer["sessionId"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| ax_unavailable("Target.attachToTarget", "no sessionId"))
        });
        if let Some(previous) = session.take() {
            detach(tools, previous);
        }
        session = Some(attached?);
    }
    session.ok_or_else(|| ax_unavailable("Target.attachToTarget", "empty frame chain"))
}

/// Detaching drops the child session's remote objects and accessibility state.
fn detach(tools: &mut DevTools, session: String) {
    let _ = tools.notify("Target.detachFromTarget", json!({"sessionId": session}));
}

/// Run `inside` with `tools` on the flat session of cross-origin frame `number`, then
/// detach it and come back to the page's session whatever happened.
fn in_frame_session<T>(
    page: &Page,
    tools: &mut DevTools,
    number: u32,
    inside: impl FnOnce(&mut DevTools) -> Result<T, CommandError>,
) -> Result<T, CommandError> {
    let bindings = page.shared.lock().unwrap().frame_bindings.clone();
    let session = attach_frame_session(page, tools, &bindings, number)?;
    tools.use_session(Some(session.clone()));
    let result = inside(tools);
    tools.use_session(None);
    detach(tools, session);
    result
}

/// The filtered AX candidates of the cross-origin frame whose session `tools` is using.
/// `scope` is a page-local ref of that frame with its check (spec 036 R4).
fn frame_candidates(
    page: &Page,
    tools: &mut DevTools,
    query: &SnapshotQuery,
    scope: Option<(&str, Value)>,
) -> Result<nautaz_protocol::AxCollection, CommandError> {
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
    let scope = match scope {
        Some((local, check)) => Some(local_ref_backend(page, tools, local, check)?),
        None => None,
    };
    let filter = AxFilter {
        interactive_only: query.interactive_only,
        role: query.role.as_deref(),
        text: query.text.as_deref(),
        max_depth: query.max_depth,
        excluded: &[],
        scope,
    };
    Ok(collect_ax_candidates(&nodes, &HashMap::new(), &filter))
}

/// Spec 030 R4 (spec 036 R3: at any depth): the AX nodes of one cross-origin frame. A flat
/// session attached to it reads the frame's own tree and the frame's probe maps its
/// elements: refs `f<n>:r<m>` of the frame's own registry, as in `dom`.
fn oopif_nodes(
    page: &Page,
    tools: &mut DevTools,
    query: &SnapshotQuery,
    placement: &FramePlacement,
) -> Result<Vec<SnapshotNode>, CommandError> {
    let frame = frame_by_number(page, placement.number)?;
    let local = in_frame_session(page, tools, placement.number, |tools| {
        let collection = frame_candidates(page, tools, query, None)?;
        let window =
            &collection.candidates[..collection.candidates.len().min(MAX_SNAPSHOT_LIMIT as usize)];
        let (mapped, _) = map_candidates_in(
            page,
            tools,
            window,
            query.include_values,
            query.value_max_chars,
            Some(&frame),
        )?;
        Ok(window
            .iter()
            .zip(mapped)
            .filter_map(|(candidate, mapped)| ax_node(mapped?, candidate))
            .collect())
    })?;
    Ok(qualify_frame_nodes(
        local,
        placement.number,
        &placement.chain,
        placement.offset,
    ))
}

/// Spec 036 R4: `scopeRef` `f<n>:r<m>` in `mode:"ax"`: the subtree of that element in the
/// frame's own AX tree, through the frame's session as with `crossOriginFrames`, windowed
/// like a top-level `ax` snapshot. The nodes are qualified like the DOM path's (ref,
/// `frameId`, top-level rect, `crossOrigin`).
fn collect_frame_scoped_ax(
    page: &Page,
    tools: &mut DevTools,
    query: &SnapshotQuery,
    reference: &str,
) -> Result<SnapshotCollection, CommandError> {
    check_ref(page, reference, None)?;
    let target = ref_target(page, reference, None)?;
    let number = target.number.expect("frame ref");
    let check: Value = serde_json::from_str(&target.expect()).unwrap_or(Value::Null);
    let _ = tools.call("Target.getTargets", json!({}));
    let (collection, mapped, revision, start) = in_frame_session(page, tools, number, |tools| {
        let collection = frame_candidates(page, tools, query, Some((&target.local, check)))?;
        let total = collection.candidates.len();
        let start = (query.cursor as usize).min(total);
        let take = query.limit.clamp(1, MAX_SNAPSHOT_LIMIT) as usize;
        let window = &collection.candidates[start..(start + take).min(total)];
        let (mapped, revision) = map_candidates_in(
            page,
            tools,
            window,
            query.include_values,
            query.value_max_chars,
            Some(&target.frame),
        )?;
        Ok((collection, mapped, revision, start))
    })?;
    let total = collection.candidates.len();
    let nodes: Vec<SnapshotNode> = collection.candidates[start..]
        .iter()
        .zip(mapped)
        .filter_map(|(candidate, mapped)| {
            let mut mapped = mapped?;
            target.qualify(&mut mapped);
            mapped["crossOrigin"] = json!(true);
            ax_node(mapped, candidate)
        })
        .collect();
    Ok(SnapshotCollection {
        nodes,
        scan: SnapshotScan {
            offset: start as u32,
            matched: Some(total as u32),
            scan_truncated: false,
            depth_truncated: collection.depth_truncated,
        },
        revision,
        frames: None,
        top_level: false,
    })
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

/// Spec 036 R3/R4: `capabilities.snapshot` says that nested cross-origin frames and a
/// `scopeRef` inside one are read through frame sessions too.
pub(super) fn with_capabilities(mut capabilities: Value) -> Value {
    capabilities["snapshot"]["axNestedCrossOriginFrames"] = json!(true);
    capabilities["snapshot"]["axFrameScopeRef"] = json!("frame-session");
    capabilities
}

pub(super) fn open_session(page: &Page) -> Result<DevTools, CommandError> {
    require_responsive(page)?;
    DevTools::open_shared(&page.browser).map_err(|detail| ax_unavailable("open", &detail))
}

pub(super) fn collect_ax_snapshot(
    page: &Page,
    query: &SnapshotQuery,
) -> Result<SnapshotCollection, CommandError> {
    let frame_scope = match &query.scope_ref {
        Some(reference) if parse_reference(reference)?.0.is_some() => Some(reference),
        _ => None,
    };
    timing_start();
    let mut tools = open_session(page)?;
    timing_mark("openSession");
    let result = match frame_scope {
        // Spec 036 R4: the frame's own AX tree; if its session cannot be had, the DOM
        // probe fills it (`derivation:"dom-js"`), as with `crossOriginFrames`.
        Some(reference) => match collect_frame_scoped_ax(page, &mut tools, query, reference) {
            Err(error) if error.code == "AX_UNAVAILABLE" => {
                tracing::debug!(error = %error.message, "ax: scoped cross-origin frame keeps the DOM fill");
                collect_frame_scoped_snapshot(page, query, reference)
            }
            other => other,
        },
        None => collect_with(page, &mut tools, query),
    };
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
    // Spec 030 R4: a cross-origin frame gets its real AX tree through its own flat DevTools
    // session (spec 036 R3: also when it is nested in another cross-origin frame); on any
    // failure it keeps the DOM fill.
    if !merged.placements.is_empty() {
        // Chromium creates the DevTools targets of OOPIFs lazily: listing them makes them
        // attachable (without it `Target.attachToTarget` finds no target).
        let _ = tools.call("Target.getTargets", json!({}));
    }
    for placement in &merged.placements {
        match oopif_nodes(page, tools, query, placement) {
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
