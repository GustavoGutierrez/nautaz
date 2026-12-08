//! Spec 043-B (R04): `audit` on the CEF engine. One DOM probe per document observes
//! names, `alt`, labels, boxes, resolved colors and background layers; every decision
//! (pass/fail/review/unsupported), the contrast math, the stable locator and the
//! fingerprint are pure (`nautaz_protocol::audit`). Read-only: no lease, no effects, no
//! DOM mutation (the ref registry is the same one `snapshot` uses).
//!
//! Cross-origin iframes are listed as uncovered unless `crossOriginFrames:true`, which
//! runs the same probe inside every bound OOPIF (the F24/029 machinery of `expect`).

use super::expect::bound_cross_origin_frames;
use super::{
    CommandError, Engine, Page, check_ref, enumerate_frames, find, frame_by_number, probe_error,
    ref_target, require_top_level_ref, run_probe,
};
use cef::ImplBrowser;
use nautaz_protocol::{
    AUDIT_SCAN_CAP, AuditContext, AuditFrameNote, AuditObservation, AuditQuery, LocatorStrategy,
    ViewportProfile, audit_coverage, build_audit_report, evaluate_observation, frame_reference,
};
use serde_json::{Value, json};
use std::time::Duration;

const AUDIT_PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// Elements listed per kind before the probe stops collecting (each kind is bounded so a
/// long article cannot crowd out the widgets).
const AUDIT_KIND_CAP: usize = 1_500;

const AUDIT_PROBE_BODY: &str = r#"
const options = __OPTIONS__;
const want = (id) => options.rules.includes(id);
const docEl = document.documentElement;
const escapeId = (id) => (window.CSS && CSS.escape) ? CSS.escape(id) : id.replace(/[^\w-]/g, '\\$&');
const norm = (text) => String(text == null ? '' : text).replace(/\s+/g, ' ').trim();
// A selector inside `el`'s own root (document or shadow root), checked to be unique.
const cssPath = (el) => {
  const root = el.getRootNode();
  const unique = (sel) => { try { return root.querySelectorAll(sel).length === 1; } catch (_) { return false; } };
  if (el.id && !/\d{4,}/.test(el.id) && unique('#' + escapeId(el.id))) return { selector: '#' + escapeId(el.id), unique: true };
  // Readable class steps (generated-looking classes skipped) before positional ones.
  const classes = (node) => Array.from(node.classList)
    .filter((c) => /^[a-zA-Z][\w-]*$/.test(c) && !/\d{3,}/.test(c)).slice(0, 2);
  const own = classes(el);
  if (own.length && unique(el.localName + '.' + own.join('.'))) {
    return { selector: el.localName + '.' + own.join('.'), unique: true };
  }
  const parts = [];
  let node = el;
  for (let level = 0; node && node.nodeType === 1 && level < 12; level++) {
    if (node !== el && node.id && !/\d{4,}/.test(node.id) && unique('#' + escapeId(node.id))) {
      parts.unshift('#' + escapeId(node.id));
      break;
    }
    let part = node.localName;
    const parent = node.parentElement;
    if (parent) {
      const same = Array.from(parent.children).filter((c) => c.localName === node.localName);
      const cls = classes(node);
      const byClass = cls.length
        && same.filter((c) => cls.every((k) => c.classList.contains(k))).length === 1;
      if (byClass) part += '.' + cls.join('.');
      else if (same.length > 1) part += ':nth-of-type(' + (same.indexOf(node) + 1) + ')';
    }
    parts.unshift(part);
    if (!parent || node === docEl) break;
    node = parent;
  }
  const selector = parts.join(' > ');
  return { selector, unique: unique(selector) };
};
// Context chains: same-origin iframes and open shadow hosts, outermost first.
const frameOf = (el) => {
  const chain = [];
  let view = el.ownerDocument ? el.ownerDocument.defaultView : null;
  for (let level = 0; view && view !== window && level < 8; level++) {
    let frame = null;
    try { frame = view.frameElement; } catch (_) { frame = null; }
    if (!frame) break;
    chain.unshift(cssPath(frame).selector);
    view = frame.ownerDocument.defaultView;
  }
  return chain.length ? chain.join(' >>> ') : null;
};
const shadowOf = (el) => {
  const chain = [];
  let root = el.getRootNode();
  for (let level = 0; root && root.host && level < 16; level++) {
    chain.unshift(cssPath(root.host).selector);
    root = root.host.getRootNode();
  }
  return chain.length ? chain.join(' >>> ') : null;
};
const byId = (el, id) => {
  const root = el.getRootNode();
  try { return root.getElementById ? root.getElementById(id) : root.querySelector('#' + escapeId(id)); }
  catch (_) { return null; }
};
const hiddenFromAT = (el) => !!el.closest('[aria-hidden="true"]');
const childText = (el) => {
  let text = '';
  for (const node of el.childNodes) if (node.nodeType === 3) text += node.data;
  return norm(text);
};
// Name from content: rendered text plus text alternatives of child images/SVGs.
const contentName = (el) => {
  let text = norm(el.innerText || el.textContent || '');
  if (text) return text;
  const parts = [];
  for (const child of el.querySelectorAll('img[alt], [aria-label], svg title, input[type=image][alt]')) {
    if (hiddenFromAT(child) && !hiddenFromAT(el)) continue;
    const value = child.localName === 'title' ? child.textContent : (child.getAttribute('aria-label') || child.getAttribute('alt'));
    if (norm(value)) parts.push(norm(value));
  }
  return parts.join(' ');
};
const labelledBy = (el) => {
  const ids = (el.getAttribute('aria-labelledby') || '').split(/\s+/).filter(Boolean);
  if (!ids.length) return { present: false, text: '', broken: false };
  const nodes = ids.map((id) => byId(el, id)).filter(Boolean);
  return { present: true, text: norm(nodes.map((n) => n.textContent).join(' ')), broken: nodes.length === 0 };
};
const NATIVE_FIELD_TYPES = ['hidden', 'button', 'submit', 'reset', 'image'];
const isField = (el) => {
  const tag = el.localName;
  if (tag === 'select' || tag === 'textarea') return true;
  if (tag === 'input') return !NATIVE_FIELD_TYPES.includes((el.type || 'text').toLowerCase());
  return ['textbox', 'combobox', 'checkbox', 'radio', 'slider', 'spinbutton', 'searchbox', 'listbox']
    .includes((el.getAttribute('role') || '').toLowerCase());
};
const WIDGET_ROLES = ['button', 'link', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'tab', 'switch', 'option', 'treeitem'];
const isWidget = (el) => {
  const tag = el.localName;
  const role = (el.getAttribute('role') || '').toLowerCase();
  if (role === 'presentation' || role === 'none') return false;
  if (WIDGET_ROLES.includes(role)) return true;
  if (tag === 'a' && el.hasAttribute('href')) return true;
  if (tag === 'button' || tag === 'summary') return true;
  return tag === 'input' && ['button', 'submit', 'reset', 'image'].includes((el.type || '').toLowerCase());
};
// Accessible name (subset of accname 1.2 good enough for the rules): source + text.
const accName = (el) => {
  const by = labelledBy(el);
  if (by.text) return { name: by.text, source: 'aria-labelledby' };
  const aria = norm(el.getAttribute('aria-label'));
  if (aria) return { name: aria, source: 'aria-label' };
  const tag = el.localName;
  const type = (el.type || '').toLowerCase();
  if (tag === 'img' || (tag === 'input' && type === 'image')) {
    const alt = norm(el.getAttribute('alt'));
    if (alt) return { name: alt, source: 'alt' };
  }
  if (isField(el) && el.labels && el.labels.length) {
    const text = norm(Array.from(el.labels).map((l) => l.textContent).join(' '));
    if (text) return { name: text, source: 'label' };
  }
  if (tag === 'input' && ['submit', 'reset', 'button'].includes(type)) {
    const value = norm(el.value);
    if (value) return { name: value, source: 'value' };
    if (type === 'submit') return { name: 'Submit', source: 'default' };
    if (type === 'reset') return { name: 'Reset', source: 'default' };
  }
  if (isWidget(el) && tag !== 'input') {
    const text = contentName(el);
    if (text) return { name: text, source: 'content' };
  }
  const title = norm(el.getAttribute('title'));
  if (title) return { name: title, source: 'title' };
  if (isField(el)) {
    const placeholder = norm(el.getAttribute('placeholder'));
    if (placeholder) return { name: placeholder, source: 'placeholder' };
  }
  return { name: '', source: null };
};
const rgbaOf = (value) => {
  const text = String(value || '').trim();
  let m = text.match(/^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)(?:\s*[,/]\s*([\d.]+%?))?\s*\)$/);
  if (m) {
    let a = m[4] === undefined ? 1 : (m[4].endsWith('%') ? parseFloat(m[4]) / 100 : parseFloat(m[4]));
    return [parseFloat(m[1]), parseFloat(m[2]), parseFloat(m[3]), a];
  }
  m = text.match(/^color\(srgb\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)(?:\s*\/\s*([\d.]+%?))?\s*\)$/);
  if (m) {
    let a = m[4] === undefined ? 1 : (m[4].endsWith('%') ? parseFloat(m[4]) / 100 : parseFloat(m[4]));
    return [parseFloat(m[1]) * 255, parseFloat(m[2]) * 255, parseFloat(m[3]) * 255, a];
  }
  if (text === 'transparent') return [0, 0, 0, 0];
  return null;
};
const parentAcross = (node) => {
  if (node.parentElement) return node.parentElement;
  const root = node.getRootNode();
  if (root && root.host) return root.host;
  // Same-origin iframe: an iframe is transparent, keep walking in the embedder.
  try {
    const frame = node.ownerDocument.defaultView.frameElement;
    if (frame) return frame;
  } catch (_) {}
  return null;
};
const backgroundOf = (el) => {
  const layers = [];
  let complex = null;
  for (let node = el, level = 0; node && level < 256; node = parentAcross(node), level++) {
    const style = styleOf(node);
    if (style.backgroundImage && style.backgroundImage !== 'none') {
      complex = /gradient/.test(style.backgroundImage) ? 'gradient' : 'image';
      break;
    }
    if (parseFloat(style.opacity) < 1) { complex = 'opacity'; break; }
    if (style.mixBlendMode && style.mixBlendMode !== 'normal') { complex = 'blend'; break; }
    if ((style.filter && style.filter !== 'none') || (style.backdropFilter && style.backdropFilter !== 'none')) { complex = 'filter'; break; }
    const color = rgbaOf(style.backgroundColor);
    if (!color) { complex = 'unparsed'; break; }
    if (color[3] > 0) layers.push(color);
    if (color[3] >= 1) return { layers, base: 'opaque', canvasDark: false };
    if (node === window.document.documentElement) break;
  }
  if (complex) return { layers: [], base: 'unresolved', complex, canvasDark: false };
  if (!options.topLevel) return { layers, base: 'unresolved', canvasDark: false };
  const scheme = styleOf(docEl).colorScheme || 'normal';
  const prefersDark = window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches;
  const dark = /\bdark\b/.test(scheme) && (!/\blight\b/.test(scheme) || prefersDark);
  return { layers, base: 'canvas', canvasDark: dark };
};
const describe = (el, kind) => {
  const tag = el.localName;
  const path = cssPath(el);
  const named = accName(el);
  return {
    kind, ref: refFor(el), tag, role: roleOf(el, tag) || '',
    name: named.name.slice(0, 300), nameSource: named.source,
    selector: path.selector, selectorUnique: path.unique,
    frame: frameOf(el), shadowHost: shadowOf(el),
  };
};
// Roots to scan: the scope element (or document), its open shadow roots and same-origin
// iframe documents (bounded like the snapshot walk).
const scopeEl = options.scopeRef !== null ? resolveRef(options.scopeRef, options.expect) : null;
const roots = [];
const crossOriginFrames = [];
let sameOriginFrames = 0;
let shadowRoots = 0;
const addRoots = (root, level) => {
  if (level > 8 || roots.length >= 64) return;
  roots.push(root);
  for (const el of root.querySelectorAll('*')) {
    if (roots.length >= 64) return;
    if (el.localName === 'nautaz-canopy') continue;
    if (el.shadowRoot) { shadowRoots++; addRoots(el.shadowRoot, level + 1); }
    if (el.localName === 'iframe' || el.localName === 'frame') {
      let inner = null;
      try { inner = el.contentDocument; } catch (_) { inner = null; }
      if (inner && inner.documentElement) { sameOriginFrames++; addRoots(inner, level + 1); }
      else if (el.getAttribute('src')) {
        let origin = null;
        try { origin = new URL(el.getAttribute('src'), location.href).origin; } catch (_) {}
        crossOriginFrames.push({ selector: cssPath(el).selector, origin, reason: 'cross-origin' });
      }
    }
  }
};
addRoots(scopeEl ? scopeEl : document, 0);
const elementsOf = (root) => {
  const list = Array.from(root.querySelectorAll('*'));
  if (root === scopeEl) list.unshift(scopeEl);
  return list;
};
const elements = [];
const counts = {};
const room = (kind) => (counts[kind] || 0) < __KIND_CAP__;
const add = (item) => { counts[item.kind] = (counts[item.kind] || 0) + 1; elements.push(item); };
let scanned = 0;
let scanTruncated = false;
// Horizontal overflow (top-level document only).
const viewportWidth = docEl.clientWidth;
const rootClips = ['hidden', 'clip'].includes(styleOf(docEl).overflowX)
  || (document.body && ['hidden', 'clip'].includes(styleOf(document.body).overflowX));
const overflowReported = new Set();
const containedOverflow = (el) => {
  for (let node = el.parentElement; node && node !== document.body && node !== docEl; node = node.parentElement) {
    if (overflowReported.has(node)) return true;
    const x = styleOf(node).overflowX;
    if (x !== 'visible') return true;
  }
  return false;
};
for (const root of roots) {
  const inTop = (root.ownerDocument || root) === document;
  for (const el of elementsOf(root)) {
    if (el.nodeType !== 1 || el.localName === 'nautaz-canopy') continue;
    if (++scanned > __SCAN_CAP__) { scanTruncated = true; break; }
    const tag = el.localName;
    if (['script', 'style', 'noscript', 'template', 'head', 'meta', 'link', 'title'].includes(tag)) continue;
    const rendered = isRendered(el);
    if (!rendered) continue;
    if (want('img.alt') && tag === 'img' && room('image')) {
      const role = (el.getAttribute('role') || '').toLowerCase();
      const alt = el.getAttribute('alt');
      const item = describe(el, 'image');
      item.alt = alt;
      item.decorative = alt !== null && norm(alt) === '' || role === 'presentation' || role === 'none' || hiddenFromAT(el);
      add(item);
    }
    const visible = isVisible(el);
    // A rendered widget is in the tab order even with an empty (zero-size) box: an empty
    // link is exactly the defect.
    if (want('name.interactive') && !hiddenFromAT(el) && isWidget(el) && !isField(el) && room('interactive')) {
      add(describe(el, 'interactive'));
    }
    if (visible && !hiddenFromAT(el)) {
      if (want('form.label') && isField(el) && room('control')) {
        const item = describe(el, 'control');
        const sources = [];
        const by = labelledBy(el);
        if (el.labels && Array.from(el.labels).some((l) => norm(l.textContent))) sources.push('label');
        if (norm(el.getAttribute('aria-label'))) sources.push('aria-label');
        if (by.text) sources.push('aria-labelledby');
        if (norm(el.getAttribute('title'))) sources.push('title');
        item.labelSources = sources;
        item.brokenLabelledby = by.present && by.broken && sources.length === 0;
        item.placeholder = !!norm(el.getAttribute('placeholder'));
        add(item);
      }
    }
    if (want('form.label') && tag === 'label' && el.hasAttribute('for') && room('orphanLabel')) {
      const target = byId(el, el.getAttribute('for'));
      if (!target) {
        const item = describe(el, 'orphanLabel');
        item.forId = el.getAttribute('for').slice(0, 100);
        add(item);
      }
    }
    if (want('overflow.element') && options.topLevel && inTop && visible && room('overflow')
        && el !== document.body && el !== docEl) {
      const r = el.getBoundingClientRect();
      const left = r.left + window.scrollX;
      const right = r.right + window.scrollX;
      if ((right > viewportWidth + 1 || left < -1) && !containedOverflow(el)) {
        overflowReported.add(el);
        const item = describe(el, 'overflow');
        item.rect = { x: left, y: r.top + window.scrollY, width: r.width, height: r.height };
        item.clip = rootClips ? 'root' : 'none';
        add(item);
      }
    }
    if (want('contrast.text') && visible && room('text') && !['option', 'select', 'textarea', 'input'].includes(tag)) {
      const text = childText(el);
      if (text && !el.closest('[disabled],[aria-disabled="true"]')) {
        const style = styleOf(el);
        const item = describe(el, 'text');
        item.name = '';
        item.color = rgbaOf(style.color);
        item.background = backgroundOf(el);
        item.fontPx = parseFloat(style.fontSize) || 0;
        item.fontWeight = parseFloat(style.fontWeight) || 400;
        item.sample = text.slice(0, 60);
        add(item);
      }
    }
  }
  if (scanTruncated) break;
}
// role+name uniqueness over what was collected (names compared normalized).
const keyCounts = new Map();
const keyOf = (item) => item.role + '\u0001' + norm(item.name) + '\u0001' + (item.frame || '') + '\u0001' + (item.shadowHost || '');
for (const item of elements) if (item.role && item.name) keyCounts.set(keyOf(item), (keyCounts.get(keyOf(item)) || 0) + 1);
for (const item of elements) item.roleNameUnique = !!(item.role && item.name) && keyCounts.get(keyOf(item)) === 1;
send({
  document: scopeEl ? null : { scrollWidth: docEl.scrollWidth, clientWidth: docEl.clientWidth,
    rootOverflowX: styleOf(docEl).overflowX },
  viewportWidth, elements, crossOriginFrames, sameOriginFrames, shadowRoots, scanned: Math.min(scanned, __SCAN_CAP__), scanTruncated,
});
"#;

fn probe_body(options: &Value) -> String {
    AUDIT_PROBE_BODY
        .replace("__OPTIONS__", &options.to_string())
        .replace("__KIND_CAP__", &AUDIT_KIND_CAP.to_string())
        .replace("__SCAN_CAP__", &AUDIT_SCAN_CAP.to_string())
}

fn observe(
    page: &Page,
    frame: &cef::Frame,
    options: &Value,
) -> Result<AuditObservation, CommandError> {
    let value = run_probe(
        &page.shared,
        frame,
        &probe_body(options),
        AUDIT_PROBE_TIMEOUT,
    )?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    serde_json::from_value(value)
        .map_err(|error| CommandError::probe_failed(format!("invalid audit probe: {error}")))
}

/// The viewport profile of a space: its viewport and emulated DPR/touch.
pub(super) fn viewport_profile(page: &Page) -> ViewportProfile {
    let surface = page.shared.lock().unwrap();
    ViewportProfile {
        width: surface.state.viewport.width,
        height: surface.state.viewport.height,
        dpr: surface.state.emulation.dpr.unwrap_or(1.0),
        touch: surface.state.emulation.touch.unwrap_or(false),
    }
}

impl Engine {
    /// `audit`: read-only (no lease).
    pub(super) fn execute_audit(&mut self, query: AuditQuery) -> Result<Value, CommandError> {
        query.validate()?;
        let rules = query.selected_rules()?;
        let page = self.pages.get(&query.space).ok_or("Unknown space")?;
        let mut options =
            json!({"rules": rules, "topLevel": true, "scopeRef": null, "expect": null});
        let frame = match &query.scope {
            None => page.browser.main_frame().ok_or("Missing frame")?,
            Some(scope) => {
                let reference = match scope.strategy()? {
                    LocatorStrategy::Ref {
                        reference,
                        revision,
                    } => {
                        require_top_level_ref(reference, "audit scope")?;
                        check_ref(page, reference, revision)?;
                        (reference.to_string(), revision)
                    }
                    _ => (find::locate_target(page, scope)?, None),
                };
                let target = ref_target(page, &reference.0, reference.1)?;
                options["scopeRef"] = json!(target.local);
                options["expect"] = serde_json::from_str(&target.expect()).unwrap_or(Value::Null);
                target.frame
            }
        };
        let observation = observe(page, &frame, &options)?;
        let context = AuditContext {
            space: &query.space,
            viewport: viewport_profile(page),
            rules,
            scoped: query.scope.is_some(),
        };
        let mut findings = evaluate_observation(&observation, &context, true);
        let mut uncovered: Vec<AuditFrameNote> = observation.cross_origin_frames.clone();
        let mut probed = 0u32;
        if query.cross_origin_frames && !uncovered.is_empty() && query.scope.is_none() {
            let entries = enumerate_frames(page);
            let mut tried = None;
            let frames = bound_cross_origin_frames(page, &mut tried);
            let mut frame_options = options.clone();
            frame_options["topLevel"] = json!(false);
            for number in frames {
                let Ok(frame) = frame_by_number(page, number) else {
                    continue;
                };
                let origin = entries
                    .iter()
                    .find(|entry| entry.number == number)
                    .map(|entry| entry.origin.clone())
                    .unwrap_or_default();
                let mut inner = match observe(page, &frame, &frame_options) {
                    Ok(inner) => inner,
                    Err(_) => continue,
                };
                for element in &mut inner.elements {
                    // Persistent frame context: the frame's origin (frame numbers are
                    // per navigation); the qualified ref only accompanies it.
                    let chain = element.frame.take();
                    element.frame = Some(match chain {
                        Some(chain) => format!("cross-origin:{origin} >>> {chain}"),
                        None => format!("cross-origin:{origin}"),
                    });
                    element.reference = element
                        .reference
                        .as_deref()
                        .map(|local| frame_reference(number, local));
                }
                findings.extend(evaluate_observation(&inner, &context, false));
                probed += 1;
            }
            let covered = probed as usize;
            uncovered = uncovered
                .into_iter()
                .skip(covered)
                .map(|mut note| {
                    note.reason = "cross-origin frame could not be probed".into();
                    note
                })
                .collect();
        }
        let coverage = audit_coverage(
            &observation,
            probed,
            &uncovered,
            context.scoped,
            &context.rules,
        );
        let mut report = build_audit_report(findings, &query, &context, coverage);
        let surface = page.shared.lock().unwrap();
        report["navigationId"] = json!(surface.state.navigation_id);
        report["url"] = json!(nautaz_protocol::redact_display_url(&surface.state.url));
        // Spec 043 R06 (043-C): `assert:true` turns a failing rule into `EXPECT_FAILED`.
        if query.assert {
            nautaz_protocol::audit_assertion(&report)?;
        }
        Ok(report)
    }
}
