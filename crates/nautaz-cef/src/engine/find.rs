//! Spec 024: `find` — refs of the elements a locator matches. DOM mode runs its own small
//! probe (no Canopy runtime, nothing drawn, no DOM mutation); AX mode filters the same
//! accessibility trees as `snapshot mode:"ax"` with the pure name matching of
//! `nautaz_protocol::find_name_matches`. Read-only: no lease, no effects.

use super::ax::{ax_node, fetch_ax_trees, map_ax_candidates, open_session, release};
use super::devtools::DevTools;
use super::{CommandError, Page, probe_error, run_probe};
use cef::ImplBrowser;
use nautaz_protocol::{
    AxFilter, FindElementsQuery, FindMatch, LocatorKind, SnapshotMode, build_find_result,
    collect_ax_candidates, find_name_matches,
};
use serde_json::{Value, json};
use std::time::Duration;

/// Matches collected before the host applies visibility and `limit`.
const FIND_SCAN_CAP: usize = 200;

const FIND_PROBE_BODY: &str = r#"
const options = __OPTIONS__;
const norm = (text) => String(text || '').replace(/\s+/g, ' ').trim();
// Same rule as the host (`find_name_matches`).
const nameOk = (candidate, wanted, exact) => {
  const c = norm(candidate), w = norm(wanted);
  return exact ? c === w : c.toLowerCase().includes(w.toLowerCase());
};
const inCanopy = (el) => {
  for (let node = el, level = 0; node && level < 4096; level++) {
    if (isCanopyHost(node)) return true;
    node = node.parentNode || node.host || null;
  }
  return false;
};
const roots = deepRoots(document);
const seen = new Set();
const matches = [];
let scanTruncated = false;
const push = (el) => {
  if (!el || el.nodeType !== 1 || seen.has(el) || inCanopy(el)) return;
  seen.add(el);
  if (matches.length >= options.cap) { scanTruncated = true; return; }
  const node = info(el);
  if (!node) return;
  const visible = isVisible(el);
  const r = node.rect;
  const inViewport = visible && r.x < window.innerWidth && r.y < window.innerHeight
    && r.x + r.width > 0 && r.y + r.height > 0;
  let frame = null;
  try {
    const host = el.ownerDocument.defaultView ? el.ownerDocument.defaultView.frameElement : null;
    if (host) frame = pathOf(host, host.tagName.toLowerCase());
  } catch (_) { frame = null; }
  matches.push({ ref: node.ref, role: node.role, name: node.name, rect: node.rect, visible, inViewport, frame });
};
if (options.kind === 'selector') {
  try { document.createDocumentFragment().querySelector(options.selector); }
  catch (_) { throw new Error('INVALID_SELECTOR:' + options.selector); }
  for (const root of roots) for (const el of root.querySelectorAll(options.selector)) push(el);
} else if (options.kind === 'text') {
  const wanted = norm(options.text);
  const lower = wanted.toLowerCase();
  let scanned = 0;
  for (const root of roots) {
    const base = root.body !== undefined ? root.body : root;
    if (!base) continue;
    const walker = (root.ownerDocument || root).createTreeWalker(base, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (++scanned > 50000) { scanTruncated = true; break; }
      const parent = node.parentElement;
      if (!parent || ['script', 'style', 'noscript', 'template'].includes(parent.localName)) continue;
      const data = norm(node.data);
      if (!data) continue;
      const hit = options.exact
        ? data === wanted || norm(parent.textContent) === wanted
        : data.toLowerCase().includes(lower);
      if (hit && isRendered(parent)) push(parent);
    }
  }
} else {
  const role = options.role.toLowerCase();
  const query = '[role],button,a[href],input,select,textarea,summary,details,[aria-label],[contenteditable="true"],h1,h2,h3,h4,h5,h6,img,nav,main,header,footer,form,table,ul,ol,li,dialog,section,article,p,tr,td,th,pre,code';
  for (const root of roots) for (const el of root.querySelectorAll(query)) {
    const node = roleOf(el, el.localName);
    if (node.toLowerCase() !== role) continue;
    if (options.name !== null && !nameOk(nameOf(el), options.name, options.exact)) continue;
    push(el);
  }
}
send({ matches, scanTruncated, revision: ensureRegistry().revision });
"#;

pub(super) fn take_find(page: &Page, query: &FindElementsQuery) -> Result<Value, CommandError> {
    query.validate()?;
    let (matches, scan_truncated, revision) = match query.effective_mode() {
        SnapshotMode::Dom => find_dom(page, query)?,
        SnapshotMode::Ax => {
            let mut tools = open_session(page)?;
            let result = find_ax(page, &mut tools, query);
            release(&mut tools);
            result?
        }
    };
    let mut result = build_find_result(matches, query, scan_truncated);
    result["revision"] = json!(revision);
    result["navigationId"] = json!(page.shared.lock().unwrap().state.navigation_id);
    Ok(result)
}

type Found = (Vec<FindMatch>, bool, u64);

fn find_dom(page: &Page, query: &FindElementsQuery) -> Result<Found, CommandError> {
    let options = match query.locator.kind()? {
        LocatorKind::Role { role, name, exact } => {
            json!({"kind": "role", "role": role, "name": name, "exact": exact})
        }
        LocatorKind::Text { text, exact } => json!({"kind": "text", "text": text, "exact": exact}),
        LocatorKind::Selector(selector) => json!({"kind": "selector", "selector": selector}),
    };
    let mut options = options;
    options["cap"] = json!(FIND_SCAN_CAP);
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let body = FIND_PROBE_BODY.replace("__OPTIONS__", &options.to_string());
    let value = run_probe(&page.shared, &frame, &body, Duration::from_secs(10))?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    let matches: Vec<FindMatch> = serde_json::from_value(value["matches"].clone())
        .map_err(|error| CommandError::probe_failed(format!("invalid find matches: {error}")))?;
    Ok((
        matches,
        value["scanTruncated"].as_bool().unwrap_or(false),
        value["revision"].as_u64().unwrap_or(0),
    ))
}

fn find_ax(
    page: &Page,
    tools: &mut DevTools,
    query: &FindElementsQuery,
) -> Result<Found, CommandError> {
    let trees = fetch_ax_trees(page, tools)?;
    let kind = query.locator.kind()?;
    let filter = AxFilter {
        role: match kind {
            LocatorKind::Role { role, .. } => Some(role),
            _ => None,
        },
        max_depth: u32::MAX,
        excluded: &trees.excluded,
        ..Default::default()
    };
    let candidates: Vec<_> = collect_ax_candidates(&trees.main, &trees.frames, &filter)
        .candidates
        .into_iter()
        .filter(|candidate| match kind {
            LocatorKind::Role {
                name: Some(name),
                exact,
                ..
            } => find_name_matches(&candidate.name, name, exact),
            LocatorKind::Text { text, exact } => find_name_matches(&candidate.name, text, exact),
            _ => true,
        })
        .collect();
    let scan_truncated = candidates.len() > FIND_SCAN_CAP;
    let window = &candidates[..candidates.len().min(FIND_SCAN_CAP)];
    let (mapped, revision) = map_ax_candidates(page, tools, window, false, 1)?;
    let (width, height) = {
        let viewport = &page.shared.lock().unwrap().state.viewport;
        (viewport.width as i32, viewport.height as i32)
    };
    let matches = window
        .iter()
        .zip(mapped)
        .filter_map(|(candidate, mapped)| {
            let node = ax_node(mapped?, candidate)?;
            let rect = node.rect;
            let in_viewport = node.visible
                && rect.x < width
                && rect.y < height
                && rect.x + rect.width > 0
                && rect.y + rect.height > 0;
            Some(FindMatch {
                reference: node.reference,
                role: node.role,
                name: node.name,
                rect,
                visible: node.visible,
                in_viewport,
                states: node.states,
                frame: node.frame,
            })
        })
        .collect();
    Ok((matches, scan_truncated, revision))
}
