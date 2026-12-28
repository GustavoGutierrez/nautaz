//! The page-side probes every engine shares: how an element is found, matched, described,
//! focused or hit-tested is decided here once, whatever engine evaluates the script. CEF
//! runs them through its console channel, an executor (spec 056, M16) in an isolated world.
//!
//! User text only enters a script as a JSON literal; the answer is page-derived, untrusted.

use super::*;
use serde_json::Value;

/// In-page probe. CEF's DOM API (`Frame::visit_dom`) is render-process only, so Nautaz uses
/// `execute_java_script` plus a nonce-tagged `console.log` channel captured by
/// `DisplayHandler::on_console_message`. The page can spoof its own console output; the data is
/// reported for the caller to inspect, never used for authorization. `__BODY__` and
/// `__NONCE__` are replaced host-side; no user text is interpolated into the script.
pub const PROBE_TEMPLATE: &str = r#"
(() => {
  // Spec 007: every payload carries the registry's next ref number (`__refNext`) so the
  // host can keep ref numbers unique per space across documents; the host strips it.
  const send = (value) => {
    try {
      const registry = window.__nautazRefRegistryV2;
      if (registry && value && typeof value === 'object' && !Array.isArray(value)) value.__refNext = registry.next;
    } catch (_) {}
    console.log('NAUTAZ_PROBE:__NONCE__:' + JSON.stringify(value));
  };
  const isEditable = (el) => {
    if (!el || el.nodeType !== 1) return false;
    if (el.isContentEditable) return true;
    const tag = el.tagName.toLowerCase();
    if (tag === 'textarea') return !el.disabled && !el.readOnly;
    if (tag === 'input') {
      const type = (el.type || 'text').toLowerCase();
      if (['button','submit','reset','checkbox','radio','file','image','hidden','range','color'].includes(type)) return false;
      return !el.disabled && !el.readOnly;
    }
    return false;
  };
  // Spec 031 R6: the root of a contenteditable region (not its editable descendants).
  const isEditingHost = (el) => !!el && el.nodeType === 1 && el.isContentEditable
    && !(el.parentElement && el.parentElement.isContentEditable);
  const roleOf = (el, tag) => {
    const explicit = el.getAttribute('role');
    if (explicit) return explicit;
    // Spec 031 R6: an editing host without a role is a textbox (as in Chromium's AX tree).
    if (tag !== 'input' && tag !== 'textarea' && isEditingHost(el)) return 'textbox';
    if (tag === 'a' && el.hasAttribute('href')) return 'link';
    if (tag === 'button') return 'button';
    if (tag === 'textarea') return 'textbox';
    if (tag === 'select') return el.multiple ? 'listbox' : 'combobox';
    if (tag === 'input') {
      const type = (el.type || 'text').toLowerCase();
      if (type === 'checkbox') return 'checkbox';
      if (type === 'radio') return 'radio';
      if (type === 'button' || type === 'submit' || type === 'reset') return 'button';
      if (type === 'range') return 'slider';
      if (type === 'number') return 'spinbutton';
      if (type === 'search') return 'searchbox';
      return 'textbox';
    }
    if (/^h[1-6]$/.test(tag)) return 'heading';
    if (tag === 'img') return 'img';
    if (tag === 'ul' || tag === 'ol') return 'list';
    if (tag === 'li') return 'listitem';
    if (tag === 'nav') return 'navigation';
    if (tag === 'main') return 'main';
    if (tag === 'p') return 'paragraph';
    if (tag === 'pre' || tag === 'code') return 'code';
    if (tag === 'article') return 'article';
    if (tag === 'section') return 'region';
    if (tag === 'header') return 'banner';
    if (tag === 'footer') return 'contentinfo';
    if (tag === 'form') return 'form';
    if (tag === 'table') return 'table';
    if (tag === 'tr') return 'row';
    if (tag === 'td') return 'cell';
    if (tag === 'th') return 'columnheader';
    if (tag === 'dialog') return 'dialog';
    if (tag === 'details') return 'group';
    if (tag === 'summary') return 'button';
    return '';
  };
  // Spec 025: the one locator matching rule (host side: `nautaz_protocol::name_matches`).
  // `exact` = equal after collapsing whitespace (case-sensitive); otherwise a
  // case-insensitive substring. Shared by the `find` and `expect` probes.
  const normText = (text) => String(text == null ? '' : text).replace(/\s+/g, ' ').trim();
  const nameMatches = (candidate, wanted, exact) => {
    const c = normText(candidate), w = normText(wanted);
    return exact ? c === w : c.toLowerCase().includes(w.toLowerCase());
  };
  // E1: the full accessible name; `info` cuts it at 200 and marks `nameTruncated`.
  const nameOf = (el) => {
    const aria = el.getAttribute('aria-label');
    if (aria) return aria.trim();
    const labelledBy = el.getAttribute('aria-labelledby');
    if (labelledBy) {
      const text = labelledBy.split(/\s+/)
        .map(id => el.ownerDocument.getElementById(id))
        .filter(Boolean)
        .map(node => (node.textContent || '').trim())
        .join(' ').trim();
      if (text) return text;
    }
    // Spec 031 R6: a contenteditable textbox is named by aria-label/labelledby/title or
    // aria-placeholder, never by what was typed into it.
    if (!el.getAttribute('role') && isEditingHost(el)) {
      return (el.getAttribute('title') || el.getAttribute('aria-placeholder') || '').trim();
    }
    if (el.labels && el.labels.length) {
      const text = Array.from(el.labels).map(label => (label.textContent || '').trim()).join(' ').trim();
      if (text) return text;
    }
    const alt = el.getAttribute('alt');
    if (alt) return alt.trim();
    const placeholder = el.getAttribute('placeholder');
    if (placeholder) return placeholder.trim();
    const text = (el.innerText || el.textContent || '').replace(/\s+/g, ' ').trim();
    if (text) return text;
    return (el.getAttribute('name') || el.getAttribute('title') || '');
  };
  const pathOf = (el, tag, level) => {
    level = level || 0;
    if (!el || level > 8) return '...';
    const parts = [];
    let node = el;
    const doc = el.ownerDocument;
    if (!el.id) {
      while (node && node.nodeType === 1 && parts.length < 4) {
        let part = node.tagName.toLowerCase();
        const parent = node.parentElement;
        if (parent) {
          const siblings = Array.from(parent.children).filter(child => child.tagName === node.tagName);
          if (siblings.length > 1) part += ':nth-of-type(' + (siblings.indexOf(node) + 1) + ')';
        }
        parts.unshift(part);
        if (node === doc.body || node === doc.documentElement) break;
        node = node.parentElement;
      }
    }
    let path = el.id ? tag + '#' + el.id : parts.join('>');
    const root = el.getRootNode ? el.getRootNode() : null;
    if (root && root.host) {
      path = pathOf(root.host, root.host.tagName.toLowerCase(), level + 1) + '::shadow>' + path;
    }
    const view = doc ? doc.defaultView : null;
    const frame = view ? view.frameElement : null;
    if (frame) {
      path = 'frame(' + pathOf(frame, frame.tagName.toLowerCase(), level + 1) + ')>' + path;
    }
    return path;
  };
  // Spec 007: refs are bound to element identity. The MutationObserver only advances the
  // document's mutation counter (`revision`, used by strict mode); it never drops refs.
  const ensureRegistry = () => {
    let registry = window.__nautazRefRegistryV2;
    if (!registry || !(registry.nodes instanceof Map)) {
      registry = {
        revision: 0,
        // Host-provided floor: numbers never repeat across documents of one space.
        next: Math.max(1, __REF_FLOOR__),
        nodes: new Map(),
        byElement: new WeakMap(),
        observer: null,
        observed: new WeakSet()
      };
      // Spec 015: inserting/restyling the Canopy overlay host is not a page mutation.
      const own = (node) => !!node && node.nodeType === 1 && node.localName === 'nautaz-canopy';
      const ownRecord = (record) => record.type === 'childList'
        ? record.addedNodes.length + record.removedNodes.length > 0
          && Array.from(record.addedNodes).every(own) && Array.from(record.removedNodes).every(own)
        : own(record.target);
      registry.observer = new MutationObserver((records) => {
        if (records.some((record) => !ownRecord(record))) registry.revision += 1;
      });
      window.__nautazRefRegistryV2 = registry;
    }
    return registry;
  };
  const observeRoot = (root) => {
    const registry = ensureRegistry();
    if (!root || registry.observed.has(root)) return;
    registry.observed.add(root);
    registry.observer.observe(root, {
      subtree: true,
      childList: true,
      attributes: true,
      characterData: true
    });
  };
  observeRoot(document.documentElement);
  // A document is live when it is this probe's document or the current contentDocument of
  // a connected <iframe> inside a live document (navigated-away documents are not).
  const liveDocument = (doc) => {
    for (let level = 0; doc && level < 16; level++) {
      if (doc === document) return true;
      const view = doc.defaultView;
      if (!view) return false;
      let frame = null;
      try { frame = view.frameElement; } catch (_) { return false; }
      if (!frame || !frame.isConnected) return false;
      let current = null;
      try { current = frame.contentDocument; } catch (_) { return false; }
      if (current !== doc) return false;
      doc = frame.ownerDocument;
    }
    return false;
  };
  // The element of a registry entry while it is still the one the ref was issued for and
  // connected to the same live document; otherwise null (no rebind, ever).
  const liveEntry = (entry) => {
    if (!entry) return null;
    const el = entry.el.deref();
    const doc = entry.doc.deref();
    if (!el || !doc || !el.isConnected || el.ownerDocument !== doc || !liveDocument(doc)) return null;
    return el;
  };
  const pruneRegistry = (registry) => {
    if (registry.nodes.size < 4096) return;
    for (const [reference, entry] of registry.nodes) {
      if (!liveEntry(entry)) registry.nodes.delete(reference);
    }
  };
  const refFor = (el) => {
    const registry = ensureRegistry();
    const existing = registry.byElement.get(el);
    if (existing && liveEntry(registry.nodes.get(existing)) === el) return existing;
    pruneRegistry(registry);
    const reference = 'r' + registry.next++;
    registry.nodes.set(reference, { el: new WeakRef(el), doc: new WeakRef(el.ownerDocument) });
    registry.byElement.set(el, reference);
    return reference;
  };
  // `expected` null = identity mode; a number = strict mode (no mutation since that revision).
  const resolveRef = (reference, expected) => {
    const stale = () => { throw new Error('STALE_REFERENCE:' + reference); };
    const registry = window.__nautazRefRegistryV2;
    if (!registry || !(registry.nodes instanceof Map)) stale();
    const entry = registry.nodes.get(reference);
    if (!entry) stale();
    const el = liveEntry(entry);
    if (!el) { registry.nodes.delete(reference); stale(); }
    if (expected !== null && expected !== undefined && registry.revision !== expected) stale();
    return el;
  };
  const deepActive = (doc) => {
    let active = doc.activeElement;
    for (let level = 0; level < 8 && active; level++) {
      if (active.shadowRoot && active.shadowRoot.activeElement) {
        active = active.shadowRoot.activeElement;
        continue;
      }
      if (active.tagName === 'IFRAME') {
        let inner = null;
        try { inner = active.contentDocument ? active.contentDocument.activeElement : null; } catch (_) { inner = null; }
        if (inner) {
          active = inner;
          continue;
        }
      }
      break;
    }
    return active;
  };
  const frameOffset = (el) => {
    let x = 0;
    let y = 0;
    let view = el.ownerDocument ? el.ownerDocument.defaultView : null;
    for (let level = 0; level < 8 && view && view !== window; level++) {
      let frame = null;
      try { frame = view.frameElement; } catch (_) { frame = null; }
      if (!frame) break;
      const rect = frame.getBoundingClientRect();
      x += rect.left + (frame.clientLeft || 0);
      y += rect.top + (frame.clientTop || 0);
      view = frame.ownerDocument.defaultView;
    }
    return { x, y };
  };
  const hostBox = (el) => {
    const rect = el.getBoundingClientRect();
    const offset = frameOffset(el);
    const style = styleOf(el);
    return {
      x: Math.round(rect.left + offset.x + (el.clientLeft || 0) + (parseFloat(style.paddingLeft) || 0)),
      y: Math.round(rect.top + offset.y + (el.clientTop || 0) + (parseFloat(style.paddingTop) || 0)),
      width: Math.round(el.clientWidth || 0),
      height: Math.round(el.clientHeight || 0)
    };
  };
  const info = (el) => {
    if (!el || el.nodeType !== 1) return null;
    const doc = el.ownerDocument;
    if (!doc || el === doc.documentElement || el === doc.body) return null;
    const tag = el.tagName.toLowerCase();
    const rect = el.getBoundingClientRect();
    const offset = frameOffset(el);
    const fullName = nameOf(el);
    return {
      tag,
      role: roleOf(el, tag),
      name: fullName.slice(0, 200),
      ...(fullName.length > 200 ? { nameTruncated: true } : {}),
      ref: refFor(el),
      path: pathOf(el, tag),
      rect: {
        x: Math.round(rect.x + offset.x),
        y: Math.round(rect.y + offset.y),
        width: Math.round(rect.width),
        height: Math.round(rect.height)
      },
      editable: isEditable(el),
      ...(isSensitiveField(el) ? { sensitive: true } : {})
    };
  };
  // Roots reachable from `doc`: the document, open shadow roots and same-origin iframe
  // documents, in document order (bounded), like the snapshot walk.
  const deepRoots = (doc) => {
    const roots = [doc];
    const walk = (root, level) => {
      if (level > 8 || roots.length >= 64) return;
      for (const el of root.querySelectorAll('*')) {
        if (roots.length >= 64) return;
        if (el.shadowRoot) { roots.push(el.shadowRoot); walk(el.shadowRoot, level + 1); }
        if (el.tagName === 'IFRAME' || el.tagName === 'FRAME') {
          let inner = null;
          try { inner = el.contentDocument; } catch (_) { inner = null; }
          if (inner && inner.documentElement) { roots.push(inner); walk(inner, level + 1); }
        }
      }
    };
    walk(doc, 0);
    return roots;
  };
  // Rendered text of a non-document root (shadow root): its rendered element children
  // plus direct text nodes.
  const rootText = (root) => {
    if (root.body !== undefined) return root.body ? (root.body.innerText || '') : '';
    const parts = [];
    for (const node of root.childNodes) {
      if (node.nodeType === 3) parts.push(node.textContent || '');
      else if (node.nodeType === 1 && isRendered(node)) parts.push(node.innerText || '');
    }
    return parts.join(' ');
  };
  // Composed-tree containment: crosses shadow boundaries upwards.
  const composedContains = (el, node) => {
    for (let level = 0; node && level < 4096; level++) {
      if (node === el) return true;
      node = node.parentNode || node.host || null;
    }
    return false;
  };
  // Spec 024: the AX tree exposes elements inside closed shadow roots, which a hit test
  // can only see as their host. A hit on such a host counts as a hit on the element.
  const behindClosedHost = (el, hit) => {
    if (!hit || hit.shadowRoot) return false;
    for (let root = el.getRootNode(), level = 0; root && root.host && level < 32; level++) {
      if (root.host === hit) return true;
      root = root.host.getRootNode();
    }
    return false;
  };
  // Deepest element at a point of `el`'s own document, descending open shadow roots.
  const deepHit = (doc, x, y) => {
    let hit = doc.elementFromPoint(x, y);
    for (let level = 0; hit && hit.shadowRoot && level < 16; level++) {
      const inner = hit.shadowRoot.elementFromPoint(x, y);
      if (!inner || inner === hit) break;
      hit = inner;
    }
    return hit;
  };
  // Spec 015: the Canopy overlay host (closed shadow root) is never page content.
  const isCanopyHost = (el) => !!el && el.nodeType === 1 && el.localName === 'nautaz-canopy';
  const styleOf = (el) => {
    const view = el.ownerDocument ? el.ownerDocument.defaultView : window;
    return (view || window).getComputedStyle(el);
  };
  const actionable = (el) => {
    if (!el || el.nodeType !== 1) return false;
    const tag = el.tagName.toLowerCase();
    if (tag === 'html' || tag === 'body') return false;
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') return false;
    if (!isVisible(el)) return false;
    return styleOf(el).pointerEvents !== 'none';
  };
  const isRendered = (el) => {
    if (!el || el.nodeType !== 1) return false;
    const style = styleOf(el);
    return style.visibility !== 'hidden' && style.display !== 'none' && style.opacity !== '0';
  };
  const isVisible = (el) => {
    if (!isRendered(el)) return false;
    const rect = el.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0;
  };
  const isSensitiveField = (el) => {
    const type = (el.type || '').toLowerCase();
    if (type === 'password' || type === 'email') return true;
    const autocomplete = (el.getAttribute('autocomplete') || '').toLowerCase();
    if (/password|one-time-code|cc-|current-password|new-password/.test(autocomplete)) return true;
    const hint = [el.getAttribute('name'), el.id, el.getAttribute('aria-label'), el.getAttribute('placeholder')]
      .filter(Boolean).join(' ').toLowerCase();
    return /pass(word)?|secret|token|api[-_]?key|credit|card|cvv|cvc|email|e-mail|ssn/.test(hint);
  };
  // E1: `{ value, valueTruncated?, valueLength? }`; a redacted value never carries its length.
  const safeValue = (el, includeValues, limit) => {
    if (!includeValues || !isEditable(el)) return { value: null };
    if (isSensitiveField(el)) return { value: '[redacted]' };
    try {
      const full = String(el.value == null ? '' : el.value);
      if (full.length <= limit) return { value: full };
      return { value: full.slice(0, limit), valueTruncated: true, valueLength: full.length };
    } catch (_) {
      return { value: null };
    }
  };
  try {
    __BODY__
  } catch (error) {
    send({ error: String((error && error.message) || error) });
  }
})();
"#;

/// Helpers shared by the `text`/`html` probes: selector validation (a bad selector is a
/// typed `INVALID_SELECTOR`, never a silent miss) and deep matching (document, then open
/// shadow roots and same-origin iframe documents, like `deepRoots`).
pub const CONTENT_HELPERS: &str = r#"
const options = __OPTIONS__;
const validSelector = (selector) => {
  try { document.createDocumentFragment().querySelector(selector); return true; } catch (_) { return false; }
};
const findAll = (selector, deep) => {
  const roots = deep ? deepRoots(document) : [document];
  const out = [];
  const seen = new Set();
  for (const root of roots) {
    for (const el of root.querySelectorAll(selector)) {
      if (!seen.has(el)) { seen.add(el); out.push(el); }
    }
  }
  return out;
};
const contentRoot = (selector) => {
  if (options.ref !== null) return resolveRef(options.ref, options.expect);
  if (!validSelector(selector)) throw new Error('INVALID_SELECTOR:' + selector);
  if (selector === 'body') return document.body;
  return document.querySelector(selector) || (options.frames ? (findAll(selector, true)[0] || null) : null);
};
"#;

/// `text`: one structural walk (innerText whitespace and visibility rules) emitting blocks
/// the host renders as plain text or Markdown. Form control values are never read.
pub const TEXT_PROBE_BODY: &str = r#"
const bad = options.exclude.find((selector) => !validSelector(selector));
if (bad !== undefined) throw new Error('INVALID_SELECTOR:' + bad);
const root = contentRoot(options.scope);
if (!root) {
  send({ error: 'NO_MATCH:' + options.scope });
} else {
  const SKIP = new Set(['script','style','noscript','template','head','title','meta','link','input','textarea','select','datalist','option','svg','math','canvas','object','embed','audio','video','img','picture','source','track','map','area','param']);
  const BLOCK_TAGS = new Set(['address','article','aside','blockquote','details','dialog','dd','div','dl','dt','fieldset','figcaption','figure','footer','form','h1','h2','h3','h4','h5','h6','header','hgroup','hr','li','main','nav','ol','p','pre','section','table','tbody','thead','tfoot','tr','td','th','ul','caption','summary']);
  const blocks = [];
  let sink = blocks;
  let cur = null;
  let chars = 0;
  let truncated = false;
  const nonEmpty = (block) => block.kind === 'pre' ? block.text.trim() !== '' : block.runs.some((run) => run.text.trim() !== '');
  const flush = () => { if (cur && nonEmpty(cur)) sink.push(cur); cur = null; };
  const add = (text, href) => {
    if (!text || truncated) return;
    chars += text.length;
    if (chars > options.maxSource) { truncated = true; return; }
    if (!cur) cur = { kind: 'paragraph', runs: [] };
    if (cur.kind === 'pre') { cur.text += text; return; }
    const last = cur.runs[cur.runs.length - 1];
    if (last && (last.href || null) === (href || null)) last.text += text;
    else cur.runs.push(href ? { text, href } : { text });
  };
  const excluded = (el) => options.exclude.length > 0 && options.exclude.some((selector) => {
    try { return el.matches(selector); } catch (_) { return false; }
  });
  const kids = (el) => {
    if (options.frames && el.shadowRoot) return el.shadowRoot.childNodes;
    if (el.localName === 'slot' && el.assignedNodes) {
      const assigned = el.assignedNodes();
      if (assigned.length) return assigned;
    }
    return el.childNodes;
  };
  const visit = (node, ctx) => {
    if (truncated) return;
    if (node.nodeType === 3) {
      if (ctx.hidden) return;
      let text = node.data;
      if (!ctx.pre) text = text.replace(/[ \t\n\r\f]+/g, ' ');
      add(text, ctx.href);
      return;
    }
    if (node.nodeType !== 1) return;
    const el = node;
    const tag = el.localName;
    if (SKIP.has(tag) || excluded(el) || isCanopyHost(el)) return;
    const style = styleOf(el);
    const display = style.display;
    if (display === 'none' && !options.includeHidden) return;
    const c = {
      listDepth: ctx.listDepth, ordered: ctx.ordered, href: ctx.href, pre: ctx.pre,
      hidden: !options.includeHidden && (style.visibility === 'hidden' || style.visibility === 'collapse')
    };
    if (tag === 'br') { if (!c.hidden) add('\n', ctx.href); return; }
    if (tag === 'a' && options.links && el.hasAttribute('href')) c.href = el.href;
    if (/^pre/.test(style.whiteSpace) || style.whiteSpace === 'break-spaces') c.pre = true;
    const walk = () => { for (const child of Array.from(kids(el))) visit(child, c); };
    if (tag === 'iframe' || tag === 'frame') {
      if (!options.frames) return;
      let doc = null;
      try { doc = el.contentDocument; } catch (_) { doc = null; }
      if (doc && doc.body) {
        flush();
        visit(doc.body, { listDepth: 0, ordered: false, href: null, pre: false, hidden: false });
        flush();
      }
      return;
    }
    const heading = /^h([1-6])$/.exec(tag);
    if (heading) { flush(); cur = { kind: 'heading', level: Number(heading[1]), runs: [] }; walk(); flush(); return; }
    if (tag === 'ul' || tag === 'ol' || tag === 'menu') {
      flush(); c.listDepth = (ctx.listDepth || 0) + 1; c.ordered = tag === 'ol'; walk(); flush(); return;
    }
    if (tag === 'li') {
      flush(); cur = { kind: 'listItem', depth: Math.max(1, ctx.listDepth || 0), ordered: !!ctx.ordered, runs: [] };
      walk(); flush(); return;
    }
    if (tag === 'pre') { flush(); cur = { kind: 'pre', text: '' }; c.pre = true; walk(); flush(); return; }
    if (tag === 'tr') {
      flush();
      const cells = [];
      let header = true;
      for (const cell of Array.from(el.children)) {
        const cellTag = cell.localName;
        if (cellTag !== 'td' && cellTag !== 'th') continue;
        if (excluded(cell)) continue;
        const cellStyle = styleOf(cell);
        if (cellStyle.display === 'none' && !options.includeHidden) continue;
        if (cellTag === 'td') header = false;
        const saved = [sink, cur];
        sink = [];
        cur = null;
        const cellCtx = { ...c, hidden: !options.includeHidden && cellStyle.visibility === 'hidden' };
        for (const child of Array.from(kids(cell))) visit(child, cellCtx);
        flush();
        const runs = [];
        sink.forEach((block, index) => {
          if (index > 0) runs.push({ text: ' ' });
          if (block.kind === 'pre') runs.push({ text: block.text });
          else if (block.kind === 'row') block.cells.forEach((cellRuns) => { runs.push(...cellRuns); runs.push({ text: ' ' }); });
          else runs.push(...block.runs);
        });
        [sink, cur] = saved;
        cells.push(runs);
      }
      if (cells.length) sink.push({ kind: 'row', cells, header });
      return;
    }
    const block = display === 'none' ? BLOCK_TAGS.has(tag) : !(display.startsWith('inline') || display === 'contents');
    if (block) { flush(); walk(); flush(); } else { walk(); }
  };
  visit(root, { listDepth: 0, ordered: false, href: null, pre: false, hidden: false });
  flush();
  send({ blocks, sourceTruncated: truncated, revision: ensureRegistry().revision });
}
"#;

pub const WAIT_DOM_READY_BODY: &str = "send({ matched: document.readyState === 'interactive' || document.readyState === 'complete' });";

// B2: selector/text/role waits see open shadow roots and same-origin iframes, like the
// snapshot. The cheap top-level check runs first; the deep walk only when it misses.
pub const WAIT_SELECTOR_BODY: &str = r#"
const selector = __SELECTOR__;
const first = document.querySelector(selector);
let matched = first !== null && (!isCanopyHost(first)
  || Array.from(document.querySelectorAll(selector)).some((el) => !isCanopyHost(el)));
if (!matched) matched = deepRoots(document).slice(1).some((root) => root.querySelector(selector) !== null);
send({ matched });
"#;

pub const WAIT_TEXT_BODY: &str = r#"
const text = __TEXT__.toLowerCase();
const body = document.body ? (document.body.innerText || '') : '';
let matched = body.toLowerCase().includes(text);
if (!matched) matched = deepRoots(document).slice(1).some((root) => rootText(root).toLowerCase().includes(text));
send({ matched });
"#;

pub const WAIT_ROLE_BODY: &str = r#"
const role = __ROLE__.toLowerCase();
const name = __NAME__;
const query = '[role],button,a[href],input,select,textarea,[aria-label],[contenteditable]:not([contenteditable="false"]),h1,h2,h3,h4,h5,h6,img';
const scan = (root) => {
  for (const el of root.querySelectorAll(query)) {
    if (!isVisible(el)) continue;
    const node = info(el);
    if (!node || node.role.toLowerCase() !== role) continue;
    if (name && !node.name.toLowerCase().includes(name.toLowerCase())) continue;
    return true;
  }
  return false;
};
let matched = scan(document);
if (!matched) matched = deepRoots(document).slice(1).some(scan);
send({ matched });
"#;

pub const RESOLVE_REF_BODY: &str = r#"
const el = resolveRef(__REF__, __EXPECT__);
if (!actionable(el)) {
  send({ error: 'NO_TARGET:' + __REF__ });
} else {
  // F23/B06 scroll-into-view: a ref whose centre is outside the top-level viewport is
  // scrolled to the centre first (main-frame probe only; cross-origin frame probes keep
  // their offset read from the live <iframe> and are not scrolled).
  let scrolledIntoView = false;
  if (window.top === window) {
    const before = el.getBoundingClientRect();
    const at = frameOffset(el);
    const cx = before.x + at.x + before.width / 2, cy = before.y + at.y + before.height / 2;
    if (cx < 0 || cy < 0 || cx >= window.innerWidth || cy >= window.innerHeight) {
      el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
      scrolledIntoView = true;
    }
  }
  const rect = el.getBoundingClientRect();
  const offset = frameOffset(el);
  const viewW = (el.ownerDocument.defaultView || window).innerWidth;
  const viewH = (el.ownerDocument.defaultView || window).innerHeight;
  // B1 hit-test: the element at the click point must be the target or inside it, in its
  // own document and, for same-origin iframes, the hosting <iframe> in every ancestor.
  const hitAt = (localX, localY) => {
    let hit = deepHit(el.ownerDocument, localX, localY);
    let ok = !!hit && (composedContains(el, hit) || behindClosedHost(el, hit));
    let view = el.ownerDocument.defaultView;
    for (let level = 0; ok && level < 8 && view && view !== window; level++) {
      let frame = null;
      try { frame = view.frameElement; } catch (_) { frame = null; }
      if (!frame) break;
      const parentOffset = frameOffset(frame);
      const px = localX + offset.x - parentOffset.x;
      const py = localY + offset.y - parentOffset.y;
      const outer = deepHit(frame.ownerDocument, px, py);
      if (!outer || !composedContains(frame, outer)) { hit = outer; ok = false; }
      view = frame.ownerDocument.defaultView;
    }
    return { ok, hit };
  };
  // A wrapped inline element (a link over two lines) has one client rect per line box and
  // its bounding-box centre can fall between them, on the parent. Candidates: the visible
  // part of the first fragment inside the viewport, then the other visible fragments by
  // area; the bounding-box centre only when no fragment is visible. TARGET_OBSCURED only
  // when no candidate centre hits the target or a descendant.
  const fragments = [];
  const rects = el.getClientRects ? Array.from(el.getClientRects()) : [];
  rects.forEach((r, index) => {
    const left = Math.max(r.left, 0), top = Math.max(r.top, 0);
    const right = Math.min(r.right, viewW), bottom = Math.min(r.bottom, viewH);
    if (r.width > 0 && r.height > 0 && right > left && bottom > top) {
      fragments.push({ index, x: (left + right) / 2, y: (top + bottom) / 2, area: (right - left) * (bottom - top) });
    }
  });
  const ordered = fragments.slice(0, 1).concat(fragments.slice(1).sort((a, b) => (b.area - a.area) || (a.index - b.index)));
  let point = { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
  let hit = null;
  let hitOk = true;
  let fragmentIndex = null;
  if (ordered.length === 0) {
    if (point.x >= 0 && point.y >= 0 && point.x < viewW && point.y < viewH) {
      const result = hitAt(point.x, point.y);
      hitOk = result.ok;
      hit = result.hit;
    }
  } else {
    hitOk = false;
    for (const candidate of ordered) {
      const result = hitAt(candidate.x, candidate.y);
      if (hit === null) hit = result.hit;
      if (result.ok) { hitOk = true; hit = null; point = { x: candidate.x, y: candidate.y }; fragmentIndex = candidate.index; break; }
    }
    if (!hitOk) point = { x: ordered[0].x, y: ordered[0].y };
  }
  send({
    point: { x: Math.round(point.x + offset.x), y: Math.round(point.y + offset.y) },
    fragments: rects.length,
    fragment: fragmentIndex,
    target: info(el),
    hitOk,
    hit: hitOk ? null : info(hit),
    focus: info(deepActive(document)),
    scrolledIntoView,
    revision: __REVISION__
  });
}
"#;

pub const FOCUS_REF_BODY: &str = r#"
const el = resolveRef(__REF__, __EXPECT__);
if (!isEditable(el)) {
  send({ error: 'NO_FOCUS:' + __REF__ });
} else {
  el.focus();
  send({ focus: info(deepActive(document)), target: info(el), revision: __REVISION__ });
}
"#;

pub const FOCUS_PROBE_BODY: &str = "send({ focus: info(deepActive(document)) });";

pub const CLICK_PROBE_BODY: &str = r#"
const x = __X__, y = __Y__;
const hit = document.elementFromPoint(x, y);
if (!actionable(hit)) {
  send({ target: null, focus: info(deepActive(document)) });
} else {
  const clickable = hit.closest('a[href],button,input,textarea,select,label,summary,[role],[tabindex],[contenteditable="true"],[onclick]');
  const target = actionable(clickable) ? clickable : hit;
  send({ target: info(target), focus: info(deepActive(document)) });
}
"#;

pub const FIND_PROBE_BODY: &str = r#"
const options = __OPTIONS__;
const inCanopy = (el) => {
  for (let node = el, level = 0; node && level < 4096; level++) {
    if (isCanopyHost(node)) return true;
    node = node.parentNode || node.host || null;
  }
  return false;
};
// Spec 030 R5: Canopy `find` without `frames` looks at the top document only.
const roots = options.deep === false ? [document] : deepRoots(document);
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
  const wanted = normText(options.text);
  let scanned = 0;
  for (const root of roots) {
    const base = root.body !== undefined ? root.body : root;
    if (!base) continue;
    const walker = (root.ownerDocument || root).createTreeWalker(base, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (++scanned > 50000) { scanTruncated = true; break; }
      const parent = node.parentElement;
      if (!parent || ['script', 'style', 'noscript', 'template'].includes(parent.localName)) continue;
      const data = normText(node.data);
      if (!data) continue;
      const hit = nameMatches(data, wanted, options.exact)
        || (options.exact && nameMatches(parent.textContent, wanted, true));
      if (hit && isRendered(parent)) push(parent);
    }
  }
} else {
  const role = options.role === null ? null : options.role.toLowerCase();
  const query = '[role],button,a[href],input,select,textarea,summary,details,[aria-label],[contenteditable]:not([contenteditable="false"]),h1,h2,h3,h4,h5,h6,img,nav,main,header,footer,form,table,ul,ol,li,dialog,section,article,p,tr,td,th,pre,code';
  for (const root of roots) for (const el of root.querySelectorAll(query)) {
    const node = roleOf(el, el.localName);
    if (role === null ? !node : node.toLowerCase() !== role) continue;
    if (options.name !== null && !nameMatches(nameOf(el), options.name, options.exact)) continue;
    push(el);
  }
}
send({ matches, scanTruncated, revision: ensureRegistry().revision });
"#;

/// Observation probe. `pageText`: visible text of the document, open shadow roots and
/// same-origin iframes. `elements`: the locator's candidates (visible ones, or the ref's
/// element as is) with raw flags; it never decides whether the assertion passes.
pub const EXPECT_PROBE_BODY: &str = r#"
const norm = (s) => String(s == null ? '' : s).replace(/\s+/g, ' ').trim();
const cut = (s, n) => { s = String(s == null ? '' : s); return s.length > n ? s.slice(0, n) : s; };
if (options.mode === 'pageText') {
  const parts = [document.body ? (document.body.innerText || '') : ''];
  for (const root of deepRoots(document).slice(1)) parts.push(rootText(root));
  const text = parts.join('\n');
  const truncated = text.length > options.maxChars;
  send({ pageText: truncated ? text.slice(0, options.maxChars) : text, pageTextTruncated: truncated });
  return;
}
const loc = options.locator;
const active = deepActive(document);
const checkedOf = (el, tag) => {
  const type = tag === 'input' ? (el.type || '').toLowerCase() : '';
  if (type === 'checkbox' || type === 'radio') return !!el.checked;
  const aria = el.getAttribute('aria-checked');
  if (aria === 'true') return true;
  if (aria === 'false' || aria === 'mixed') return false;
  return null;
};
const disabledOf = (el) => {
  try { if (el.matches(':disabled')) return true; } catch (_) {}
  return !!el.closest('[aria-disabled="true"]');
};
const valueOf = (el, tag) => {
  if (tag === 'input' || tag === 'textarea' || tag === 'select') return el.value;
  if (el.isContentEditable) return el.innerText;
  return el.value === undefined || el.value === null ? '' : el.value;
};
const observe = (el) => {
  const tag = el.tagName.toLowerCase();
  const out = {
    ref: refFor(el), tag, role: roleOf(el, tag), name: norm(nameOf(el)).slice(0, 200),
    visible: isVisible(el), enabled: !disabledOf(el), checked: checkedOf(el, tag),
    focused: el === active, editable: isEditable(el), sensitive: isSensitiveField(el)
  };
  if (options.value) out.value = cut(valueOf(el, tag), options.maxChars);
  if (options.text) out.text = cut(el.innerText || el.textContent || '', options.maxChars);
  if (options.attribute) {
    out.hasAttribute = el.hasAttribute(options.attribute);
    out.attribute = out.hasAttribute ? cut(el.getAttribute(options.attribute), options.maxChars) : null;
  }
  return out;
};
const brief = (el) => ({ ref: refFor(el), role: roleOf(el, el.tagName.toLowerCase()), name: norm(nameOf(el)).slice(0, 80) });
if (loc.strategy === 'ref') {
  let el = null;
  try { el = resolveRef(options.ref, options.expect); } catch (error) {
    // Identity mode: a disconnected element is no match; strict mode reports STALE_REFERENCE.
    if (options.expect !== null) throw error;
  }
  const matches = el ? [observe(el)] : [];
  send({ total: matches.length, matches, near: [] });
  return;
}
const roots = deepRoots(document);
const each = (fn) => {
  for (const root of roots) for (const el of root.querySelectorAll('*')) if (!isCanopyHost(el)) fn(el);
};
let candidates = [];
if (loc.strategy === 'selector') {
  if (!validSelector(loc.selector)) throw new Error('INVALID_SELECTOR:' + loc.selector);
  candidates = findAll(loc.selector, true).filter((el) => !isCanopyHost(el));
} else if (loc.strategy === 'role') {
  const role = loc.role.toLowerCase();
  each((el) => { if (roleOf(el, el.tagName.toLowerCase()).toLowerCase() === role) candidates.push(el); });
} else if (loc.strategy === 'name') {
  // Spec 025: any element with a non-empty role (the name filter follows).
  each((el) => { if (roleOf(el, el.tagName.toLowerCase())) candidates.push(el); });
} else if (loc.strategy === 'text') {
  // The innermost elements whose visible text matches (spec 025: the shared
  // `nameMatches` rule; `exact:false` = case-insensitive substring, `true` = whole text).
  const wanted = loc.text;
  const squeezed = wanted.replace(/\s+/g, '').toLowerCase();
  const SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD', 'TITLE', 'HTML', 'BODY']);
  const has = (el) => !SKIP.has(el.tagName)
    && (el.textContent || '').replace(/\s+/g, '').toLowerCase().includes(squeezed)
    && nameMatches(el.innerText, wanted, false)
    && (!loc.exact || nameMatches(el.innerText, wanted, true));
  each((el) => {
    if (!has(el)) return;
    for (const child of el.children) if (has(child)) return;
    candidates.push(el);
  });
}
let near = [];
if ((loc.strategy === 'role' || loc.strategy === 'name') && loc.name !== null && loc.name !== undefined) {
  const named = candidates.filter((el) => nameMatches(nameOf(el), loc.name, loc.exact));
  if (options.near && !named.some(isVisible)) near = candidates.filter(isVisible).slice(0, 5).map(brief);
  candidates = named;
}
const visible = candidates.filter(isVisible);
send({ total: visible.length, matches: visible.slice(0, options.limit).map(observe), near });
"#;

/// Viewport rect of a top-level ref, without scrolling (masks of a visual assertion).
pub const MASK_RECT_BODY: &str = r#"
const el = resolveRef(__REF__, null);
const rect = el.getBoundingClientRect();
const offset = frameOffset(el);
send({ rect: {
  x: Math.floor(rect.left + offset.x), y: Math.floor(rect.top + offset.y),
  width: Math.ceil(rect.width) + 1, height: Math.ceil(rect.height) + 1
} });
"#;

pub fn wait_probe_body(condition: &WaitCondition) -> Option<String> {
    match condition {
        WaitCondition::DomReady => Some(WAIT_DOM_READY_BODY.to_string()),
        WaitCondition::Selector { selector } => {
            Some(WAIT_SELECTOR_BODY.replace("__SELECTOR__", &serde_json::to_string(selector).ok()?))
        }
        WaitCondition::Text { text } => {
            Some(WAIT_TEXT_BODY.replace("__TEXT__", &serde_json::to_string(text).ok()?))
        }
        WaitCondition::Role { role, name } => Some(
            WAIT_ROLE_BODY
                .replace("__ROLE__", &serde_json::to_string(role).ok()?)
                .replace("__NAME__", &json_literal(name)),
        ),
        _ => None,
    }
}

pub fn probe_error(value: &Value) -> Option<CommandError> {
    let message = value.get("error")?.as_str().unwrap_or("probe error");
    if message.starts_with("STALE_REFERENCE") {
        return Some(CommandError::new("STALE_REFERENCE", message));
    }
    if message.starts_with("CONSENT_TARGET_NOT_FOUND") {
        return Some(CommandError::consent_target_not_found(message));
    }
    if message.starts_with("INVALID_CONSENT_TARGET") {
        return Some(CommandError::invalid_consent_target(message));
    }
    if message.starts_with("NO_TARGET") {
        return Some(CommandError::new("NO_TARGET", message));
    }
    if message.starts_with("NO_FOCUS") {
        return Some(CommandError::no_focus());
    }
    if message.starts_with("INVALID_TARGET") {
        return Some(CommandError::invalid_target(message));
    }
    if message.starts_with("OPTION_NOT_FOUND") {
        return Some(CommandError::option_not_found(message));
    }
    if message.starts_with("NO_MATCH") {
        return Some(CommandError::new("NO_MATCH", message));
    }
    if message.starts_with("INVALID_SELECTOR") {
        return Some(CommandError::new("INVALID_SELECTOR", message));
    }
    if message.starts_with("SCOPE_NOT_FOUND")
        || message.contains("not a valid selector")
        || message.contains("querySelector")
    {
        Some(CommandError::invalid_argument(message))
    } else {
        Some(CommandError::probe_failed(message))
    }
}

pub fn probe_matched(value: &Value) -> Result<bool, CommandError> {
    if let Some(error) = probe_error(value) {
        return Err(error);
    }
    value
        .get("matched")
        .and_then(Value::as_bool)
        .ok_or_else(|| CommandError::probe_failed("wait probe missing matched"))
}

pub fn json_literal(value: &Option<String>) -> String {
    serde_json::to_string(value).expect("option string serializes")
}

/// A probe as one expression that evaluates to the line it would have logged: what an
/// executor evaluates in an isolated world of the page (no console channel involved).
pub fn probe_expression(body: &str, ref_floor: u64) -> String {
    let probe = PROBE_TEMPLATE
        .replace("__BODY__", body)
        .replace("__REF_FLOOR__", &ref_floor.to_string())
        .replace("NAUTAZ_PROBE:__NONCE__:", "");
    format!(
        "(() => {{ let emitted = null; const console = {{ log: (line) => {{ emitted = line; }} }};\n{probe}\nreturn emitted; }})()"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m16_a_probe_expression_has_no_placeholder_left() {
        let expression = probe_expression(FOCUS_PROBE_BODY, 7);
        assert!(expression.contains("Math.max(1, 7)"));
        for placeholder in ["__BODY__", "__REF_FLOOR__", "__NONCE__", "NAUTAZ_PROBE"] {
            assert!(!expression.contains(placeholder), "{placeholder}");
        }
    }
}
