//! CEF engine: browser host, command dispatch, probes, capture and DevTools.

use cef::{rc::Rc as _, *};
use nautaz_protocol::{
    ActAction, ActInclude, CaptureClip, CaptureImage, CaptureMode, CaptureTile, Command,
    CommandError, ConsentEvent, DEFAULT_POLL_MS, DialogEvent, DialogPolicy, DragPoint,
    EmulationState, Frame as SurfaceFrame, KeyChord, KeyModifiers, MAX_METRICS_LIMIT,
    MAX_PLAN_VARIABLE_BYTES, MAX_SNAPSHOT_BYTES, MAX_SNAPSHOT_LIMIT, MAX_SPACES, Metric,
    MetricScope, MouseButton, NamedKey, PendingDialog, Phase, PlanStep, PopupDecision, PopupEvent,
    PopupPolicy, ResourceBuffer, ResourceQuery, ResourceRecord, ResourceResponse, ScrollEdge,
    SnapshotNode, SnapshotQuery, SnapshotScan, Viewport, WaitCondition, bound_resource_entries,
    bounded_dialog_text, build_snapshot_window, decide_dialog, decide_popup, merge_emulation,
    monotonic_ms, parse_click_probe, parse_focus_probe, redact_display_url, redact_url,
    should_stop_plan, stitch_capture, unavailable_inp, unix_time_ms, validate_capture_size,
    validate_dialog_answer, validate_metric_scope, validate_reference,
};
use nautaz_protocol::{
    ChooserMode, DownloadPolicy, DownloadRecord, DownloadState, FileChooserEvent, check_download,
    decide_file_chooser, resolve_upload_files, sanitize_download_name, unique_download_path,
};
use nautaz_protocol::{EVIDENCE_SCHEMA, EvidenceConfig, EvidenceRecorder, evidence_viewer_html};
use nautaz_protocol::{
    FRAME_MAX_SETTLE_MS, FrameSettle, ScrollSettle, SecretValues, check_ref_hit,
    plan_result_variables, plan_secret_inputs,
};
use nautaz_protocol::{FindElementsQuery, SnapshotMode};
use nautaz_protocol::{
    FrameHost, MAX_LISTED_FRAMES, MAX_PROBED_FRAMES, RefCheck, frame_id, frame_origin,
    frame_reference, is_cross_origin, match_frame_hosts, parse_reference, qualify_frame_nodes,
    qualify_probe_node, ref_check,
};
use nautaz_protocol::{
    HtmlNode, HtmlQuery, MAX_CONTENT_SOURCE_CHARS, MAX_HTML_DEPTH, MAX_HTML_SOURCE_NODES,
    MetaContext, MetaQuery, MetaRaw, TextBlock, TextQuery, build_html_result, build_meta_result,
    build_text_result,
};
use nautaz_protocol::{
    PDF_TIMEOUT_MS, PdfLayout, PdfMarginKind, PdfMedia, PdfOutput, PdfQuery, build_pdf_result,
    count_pdf_pages, pdf_capability,
};
use nautaz_protocol::{
    ResolvedTouch, TouchFrame, TouchGesture, TouchPhase, TouchSignal, TouchTracker, touch_frames,
};
use nautaz_runtime::cancel::{CancelRegistry, CancelToken};
use nautaz_runtime::probe_channel::{ProbeChannel, ProbePoll};
use nautaz_runtime::profile::ProfileInfo;
use nautaz_runtime::spaces::SpaceState;
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

/// Key code of a CHAR event. CEF on Windows builds the `WM_CHAR` from `windows_key_code` (the
/// character itself) and ignores `character`; Linux and macOS read `character` (spec 034).
fn char_key_code(character: u16, virtual_key: i32) -> i32 {
    if cfg!(windows) {
        i32::from(character)
    } else {
        virtual_key
    }
}

/// Send `text` as CHAR events only. This is the unchanged S1 insertion path used by
/// both `type` and the text half of `fill`; accented input works because CEF receives
/// UTF-16 code units.
fn send_text(host: &BrowserHost, text: &str) {
    for character in text.encode_utf16() {
        host.send_key_event(Some(&KeyEvent {
            type_: KeyEventType::CHAR,
            windows_key_code: char_key_code(character, 0),
            character,
            unmodified_character: character,
            ..Default::default()
        }));
    }
}

/// Send one named key or chord. PRINTABLE keys get RAWKEYDOWN + CHAR + KEYUP, so the
/// page sees both `keydown` and the `keypress` that submits forms. Shortcut chords
/// (Ctrl/Alt/Meta) never emit CHAR: they must not insert text. Special keys
/// (Tab, arrows, Backspace, Delete, …) get RAWKEYDOWN + KEYUP.
fn send_chord(host: &BrowserHost, chord: KeyChord) {
    let windows_key_code = chord.key.virtual_key();
    let modifiers = chord.modifiers.bits();
    host.send_key_event(Some(&KeyEvent {
        type_: KeyEventType::RAWKEYDOWN,
        modifiers,
        windows_key_code,
        ..Default::default()
    }));
    if let Some(character) = chord.text_character() {
        host.send_key_event(Some(&KeyEvent {
            type_: KeyEventType::CHAR,
            modifiers,
            windows_key_code: char_key_code(character as u16, windows_key_code),
            character: character as u16,
            unmodified_character: chord.key.character().unwrap_or(character) as u16,
            ..Default::default()
        }));
    }
    host.send_key_event(Some(&KeyEvent {
        type_: KeyEventType::KEYUP,
        modifiers,
        windows_key_code,
        ..Default::default()
    }));
}

fn select_all(host: &BrowserHost) {
    send_chord(
        host,
        KeyChord {
            key: NamedKey::Character('A'),
            modifiers: KeyModifiers {
                control: true,
                ..Default::default()
            },
        },
    );
}

fn backspace(host: &BrowserHost) {
    send_chord(
        host,
        KeyChord {
            key: NamedKey::Backspace,
            modifiers: KeyModifiers::default(),
        },
    );
}

/// In-page probe. CEF's DOM API (`Frame::visit_dom`) is render-process only, so Nautaz uses
/// `execute_java_script` plus a nonce-tagged `console.log` channel captured by
/// `DisplayHandler::on_console_message`. The page can spoof its own console output; the data is
/// reported for the caller to inspect, never used for authorization. `__BODY__` and
/// `__NONCE__` are replaced host-side; no user text is interpolated into the script.
const PROBE_TEMPLATE: &str = r#"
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

const SNAPSHOT_PROBE_BODY: &str = r#"
const options = {
  scope: __SCOPE__,
  role: __ROLE__,
  text: __TEXT__,
  maxDepth: __MAX_DEPTH__,
  includeValues: __INCLUDE_VALUES__,
  valueMaxChars: __VALUE_MAX_CHARS__,
  skip: __SKIP__,
  take: __TAKE__,
  interactiveOnly: __INTERACTIVE_ONLY__,
  interactiveRoles: __INTERACTIVE_ROLES__,
  scopeRef: __SCOPE_REF__,
  scopeCheck: __SCOPE_CHECK__
};
// Spec 024: `scopeRef` resolves like any ref (identity or strict), STALE_REFERENCE otherwise.
const root = options.scopeRef !== null
  ? resolveRef(options.scopeRef, options.scopeCheck)
  : (options.scope ? document.querySelector(options.scope) : document.body);
if (!root) {
  send({ error: 'SCOPE_NOT_FOUND: ' + options.scope });
} else {
  // Same matching as the host (`snapshot_matches`): trimmed role, text against the name.
  const wantRole = (options.role || '').trim().toLowerCase();
  const wantText = (options.text || '').trim().toLowerCase();
  const nodes = [];
  let matched = 0;
  let visited = 0;
  let scanTruncated = false;
  let depthTruncated = false;
  const visit = (el, depth, frame, shadow) => {
    // A cut is reported (depthTruncated), never silent: real sites nest content deeply.
    if (depth > options.maxDepth) { if (isRendered(el)) depthTruncated = true; return; }
    if (visited >= 5000) { scanTruncated = true; return; }
    if (isCanopyHost(el)) return;
    visited += 1;
    if (!isRendered(el)) return;
    const node = isVisible(el) ? info(el) : null;
    if (node) {
      const roleOk = !wantRole || node.role.toLowerCase() === wantRole;
      const textOk = !wantText || node.name.toLowerCase().includes(wantText);
      const semantic = node.role !== '' || el.hasAttribute('role') || el.hasAttribute('aria-label')
        || ['input','textarea','select','button','a'].includes(node.tag);
      // Spec 024: same rule as the host (`snapshot_node_is_interactive`).
      const focusable = el.hasAttribute('tabindex') && el.tabIndex >= 0;
      const interactiveOk = !options.interactiveOnly || focusable || node.editable
        || options.interactiveRoles.includes(node.role.toLowerCase());
      if (roleOk && textOk && interactiveOk && (semantic || wantText || wantRole || options.interactiveOnly)) {
        matched += 1;
        // Window [skip, skip + take): pages past the first ones stay reachable.
        if (matched > options.skip && nodes.length < options.take) {
          nodes.push({
            ...node,
            depth,
            childCount: el.children.length,
            frame: frame,
            shadow: shadow,
            visible: true,
            sensitive: isSensitiveField(el),
            focusable,
            ...safeValue(el, options.includeValues, options.valueMaxChars)
          });
        }
      }
    }
    for (const child of el.children) visit(child, depth + 1, frame, shadow);
    if (el.shadowRoot) {
      observeRoot(el.shadowRoot);
      for (const child of el.shadowRoot.children) visit(child, depth + 1, frame, true);
    }
    if (el.tagName === 'IFRAME') {
      let innerDoc = null;
      try { innerDoc = el.contentDocument; } catch (_) { innerDoc = null; }
      if (innerDoc && innerDoc.body) {
        observeRoot(innerDoc.documentElement);
        const innerFrame = pathOf(el, 'iframe');
        for (const child of innerDoc.body.children) visit(child, depth + 1, innerFrame, false);
      }
    }
  };
  if (root === document.body || root === document.documentElement) {
    for (const child of root.children) visit(child, 0, null, false);
  } else {
    visit(root, 0, null, false);
  }
  const payload = {
    nodes, offset: options.skip, matched, scanTruncated, depthTruncated,
    revision: ensureRegistry().revision
  };
  while (payload.nodes.length > 0 && JSON.stringify(payload).length > 120000) {
    payload.nodes.pop();
    payload.scanTruncated = true;
  }
  send(payload);
}
"#;

/// Helpers shared by the `text`/`html` probes: selector validation (a bad selector is a
/// typed `INVALID_SELECTOR`, never a silent miss) and deep matching (document, then open
/// shadow roots and same-origin iframe documents, like `deepRoots`).
const CONTENT_HELPERS: &str = r#"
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
const TEXT_PROBE_BODY: &str = r#"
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

/// `html`: a JSON tree of the matched element (the host serializes, strips and redacts).
/// Sensitive form fields are flagged (`r`) so the host drops their value attribute; the
/// live `.value` property is never read. Depth is capped so the payload stays parseable.
const HTML_PROBE_BODY: &str = r#"
let matches = [];
if (options.ref !== null) {
  matches = [resolveRef(options.ref, options.expect)];
} else {
  if (!validSelector(options.selector)) throw new Error('INVALID_SELECTOR:' + options.selector);
  matches = findAll(options.selector, options.frames);
}
if (matches.length === 0) {
  send({ error: 'NO_MATCH:' + options.selector });
} else if (options.index >= matches.length) {
  send({ error: 'NO_MATCH:index ' + options.index + ' of ' + matches.length + ' matches for ' + options.selector });
} else {
  let count = 0;
  let chars = 0;
  let truncated = false;
  const build = (node, depth) => {
    if (count >= options.maxNodes || chars >= options.maxSource) { truncated = true; return null; }
    if (node.nodeType === 3) { count += 1; chars += node.data.length; return { t: 'x', v: node.data }; }
    if (node.nodeType === 8) { count += 1; chars += node.data.length; return { t: 'c', v: node.data }; }
    if (node.nodeType !== 1 || isCanopyHost(node)) return null;
    count += 1;
    const el = node;
    const tag = el.localName;
    const a = [];
    for (const attr of Array.from(el.attributes)) { a.push([attr.name, attr.value]); chars += attr.name.length + attr.value.length; }
    const out = { t: 'e', n: tag, a, c: [] };
    if ((tag === 'input' || tag === 'textarea' || tag === 'select') && isSensitiveField(el)) out.r = true;
    const source = tag === 'template' && el.content ? el.content.childNodes : el.childNodes;
    if (depth >= options.maxProbeDepth) {
      const cut = source.length + (el.shadowRoot ? 1 : 0);
      if (cut > 0) out.d = cut;
      return out;
    }
    for (const child of Array.from(source)) { const built = build(child, depth + 1); if (built) out.c.push(built); }
    if (options.frames && el.shadowRoot) {
      out.s = [];
      for (const child of Array.from(el.shadowRoot.childNodes)) { const built = build(child, depth + 1); if (built) out.s.push(built); }
    }
    if (options.frames && (tag === 'iframe' || tag === 'frame')) {
      let doc = null;
      try { doc = el.contentDocument; } catch (_) { doc = null; }
      if (doc && doc.documentElement) { const built = build(doc.documentElement, depth + 1); if (built) out.f = built; }
    }
    return out;
  };
  const tree = build(matches[options.all ? options.index : 0], 0);
  send({ tree, matchCount: matches.length, sourceTruncated: truncated, revision: ensureRegistry().revision });
}
"#;

/// `meta`: read-only DOM reads of the head and SEO signals. Nothing is fetched or run.
const META_PROBE_BODY: &str = r#"
const attr = (el, name) => el.getAttribute(name);
const head = document.head;
const metas = Array.from(document.querySelectorAll('meta')).slice(0, 2000).map((m) => ({
  name: attr(m, 'name'), property: attr(m, 'property'), httpEquiv: attr(m, 'http-equiv'),
  charset: attr(m, 'charset'), itemprop: attr(m, 'itemprop'), content: attr(m, 'content')
}));
const links = head ? Array.from(head.querySelectorAll('link')).slice(0, 2000).map((l) => ({
  rel: attr(l, 'rel'), href: l.hasAttribute('href') ? l.href : null, hreflang: attr(l, 'hreflang'),
  type: attr(l, 'type'), media: attr(l, 'media'), sizes: attr(l, 'sizes'), as: attr(l, 'as'),
  crossorigin: attr(l, 'crossorigin')
})) : [];
const jsonld = Array.from(document.querySelectorAll('script[type="application/ld+json" i]'))
  .slice(0, 100).map((script) => (script.textContent || '').slice(0, 200000));
const headings = Array.from(document.querySelectorAll('h1,h2,h3,h4,h5,h6')).slice(0, 2000)
  .map((h) => ({ level: Number(h.localName[1]), text: (h.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 1000) }));
const allImages = Array.from(document.querySelectorAll('img'));
const images = allImages.slice(0, 5000).map((img) => ({
  src: img.hasAttribute('src') ? img.src : (img.currentSrc || null),
  alt: img.hasAttribute('alt') ? attr(img, 'alt') : null,
  loading: attr(img, 'loading')
}));
const KEY_ATTRS = ['name','property','http-equiv','charset','content','rel','href','hreflang','type','src','as','media','sizes','async','defer','crossorigin','itemprop','lang','id'];
const headList = head ? Array.from(head.children).slice(0, 1000).map((el) => {
  const attrs = {};
  for (const name of KEY_ATTRS) { if (el.hasAttribute(name)) attrs[name] = attr(el, name); }
  if (el.localName === 'style' || (el.localName === 'script' && !el.hasAttribute('src'))) attrs.bytes = String((el.textContent || '').length);
  return { tag: el.localName, attrs, text: el.localName === 'title' ? (el.textContent || '') : null };
}) : [];
const doctype = document.doctype
  ? (document.doctype.name + (document.doctype.publicId ? ' PUBLIC "' + document.doctype.publicId + '"' : ''))
  : null;
const base = document.querySelector('base[href]');
send({
  title: document.title || '',
  lang: attr(document.documentElement, 'lang'),
  dir: attr(document.documentElement, 'dir'),
  charset: document.characterSet || null,
  doctype,
  contentType: document.contentType || null,
  documentURL: document.URL,
  baseHref: base ? base.href : null,
  metas, links, jsonld, headings, images,
  imagesTotal: allImages.length,
  head: headList,
  microdata: document.querySelectorAll('[itemscope]').length,
  rdfa: document.querySelectorAll('[typeof],[vocab]').length
});
"#;

const WAIT_DOM_READY_BODY: &str = "send({ matched: document.readyState === 'interactive' || document.readyState === 'complete' });";
// B2: selector/text/role waits see open shadow roots and same-origin iframes, like the
// snapshot. The cheap top-level check runs first; the deep walk only when it misses.
const WAIT_SELECTOR_BODY: &str = r#"
const selector = __SELECTOR__;
const first = document.querySelector(selector);
let matched = first !== null && (!isCanopyHost(first)
  || Array.from(document.querySelectorAll(selector)).some((el) => !isCanopyHost(el)));
if (!matched) matched = deepRoots(document).slice(1).some((root) => root.querySelector(selector) !== null);
send({ matched });
"#;
const WAIT_TEXT_BODY: &str = r#"
const text = __TEXT__.toLowerCase();
const body = document.body ? (document.body.innerText || '') : '';
let matched = body.toLowerCase().includes(text);
if (!matched) matched = deepRoots(document).slice(1).some((root) => rootText(root).toLowerCase().includes(text));
send({ matched });
"#;
const WAIT_ROLE_BODY: &str = r#"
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

const RESOLVE_REF_BODY: &str = r#"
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

const FOCUS_REF_BODY: &str = r#"
const el = resolveRef(__REF__, __EXPECT__);
if (!isEditable(el)) {
  send({ error: 'NO_FOCUS:' + __REF__ });
} else {
  el.focus();
  send({ focus: info(deepActive(document)), target: info(el), revision: __REVISION__ });
}
"#;

const SELECT_REF_BODY: &str = r#"
const el = resolveRef(__REF__, __EXPECT__);
if (el.tagName.toLowerCase() !== 'select') {
  send({ error: 'INVALID_TARGET:not a select' });
} else {
  const wantedValue = __VALUE__;
  const wantedLabel = __LABEL__;
  let option = null;
  for (const candidate of el.options) {
    if (wantedValue !== null && candidate.value === wantedValue) { option = candidate; break; }
    if (wantedLabel !== null && (candidate.text || '').trim() === wantedLabel) { option = candidate; break; }
  }
  if (!option) {
    send({ error: 'OPTION_NOT_FOUND:' + (wantedValue !== null ? wantedValue : wantedLabel) });
  } else {
    el.value = option.value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    el.focus();
    send({
      target: info(el),
      focus: info(deepActive(document)),
      value: el.value,
      label: (option.text || '').trim(),
      revision: __REVISION__
    });
  }
}
"#;

const SCROLL_TO_BODY: &str = r#"
const metrics = () => ({
  scrollX: Math.round(window.scrollX),
  scrollY: Math.round(window.scrollY),
  scrollWidth: document.documentElement.scrollWidth,
  scrollHeight: document.documentElement.scrollHeight,
  clientWidth: document.documentElement.clientWidth,
  clientHeight: document.documentElement.clientHeight
});
const options = { x: __X__, y: __Y__, edge: __EDGE__, ref: __REF__ };
if (options.ref) {
  const el = resolveRef(options.ref, __EXPECT__);
  el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
  send({ metrics: metrics(), revision: ensureRegistry().revision, target: info(el) });
} else if (options.edge) {
  const maxX = Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth);
  const maxY = Math.max(0, document.documentElement.scrollHeight - document.documentElement.clientHeight);
  const jump = (left, top) => window.scrollTo({ left, top, behavior: 'instant' });
  if (options.edge === 'top') jump(window.scrollX, 0);
  if (options.edge === 'bottom') jump(window.scrollX, maxY);
  if (options.edge === 'left') jump(0, window.scrollY);
  if (options.edge === 'right') jump(maxX, window.scrollY);
  send({ metrics: metrics(), revision: ensureRegistry().revision });
} else {
  window.scrollTo({
    left: options.x === null ? window.scrollX : options.x,
    top: options.y === null ? window.scrollY : options.y,
    behavior: 'instant'
  });
  send({ metrics: metrics(), revision: ensureRegistry().revision });
}
"#;

const SCROLL_BY_BODY: &str = r#"
const dx = __DX__, dy = __DY__;
const root = document.scrollingElement || document.documentElement;
const metricsOf = (el) => el ? {
  scrollX: Math.round(el.scrollLeft),
  scrollY: Math.round(el.scrollTop),
  scrollWidth: el.scrollWidth,
  scrollHeight: el.scrollHeight,
  clientWidth: el.clientWidth,
  clientHeight: el.clientHeight
} : {
  scrollX: Math.round(window.scrollX),
  scrollY: Math.round(window.scrollY),
  scrollWidth: document.documentElement.scrollWidth,
  scrollHeight: document.documentElement.scrollHeight,
  clientWidth: document.documentElement.clientWidth,
  clientHeight: document.documentElement.clientHeight
};
window.scrollBy({ left: dx, top: dy, behavior: 'instant' });
// Pages that never scroll the document (app shells: html/body overflow hidden and an
// inner overflow:auto container) scroll the container under the viewport centre instead.
const docCannot = (dy !== 0 && root.scrollHeight <= root.clientHeight) ||
  (dx !== 0 && root.scrollWidth <= root.clientWidth);
let container = null;
if (docCannot && (dx !== 0 || dy !== 0)) {
  const scrolls = (el) => {
    const style = getComputedStyle(el);
    const can = (overflow) => /(auto|scroll|overlay)/.test(overflow);
    return (dy !== 0 && can(style.overflowY) && el.scrollHeight > el.clientHeight) ||
      (dx !== 0 && can(style.overflowX) && el.scrollWidth > el.clientWidth);
  };
  let el = document.elementFromPoint(window.innerWidth / 2, window.innerHeight / 2);
  while (el && el !== document.documentElement && !scrolls(el)) {
    const host = el.getRootNode && el.getRootNode().host;
    el = el.parentElement || host || null;
  }
  if (el && el !== document.documentElement && scrolls(el)) {
    el.scrollBy({ left: dx, top: dy, behavior: 'instant' });
    container = el;
  }
}
send({
  metrics: metricsOf(container),
  scroller: container ? 'element' : 'window',
  container: container ? info(container) : null,
  revision: ensureRegistry().revision
});
"#;

const CAPTURE_METRICS_BODY: &str = r#"
send({
  metrics: {
    scrollX: Math.round(window.scrollX),
    scrollY: Math.round(window.scrollY),
    scrollWidth: document.documentElement.scrollWidth,
    scrollHeight: document.documentElement.scrollHeight,
    clientWidth: document.documentElement.clientWidth,
    clientHeight: document.documentElement.clientHeight
  }
});
"#;

const CAPTURE_ELEMENT_BODY: &str = r#"
const el = resolveRef(__REF__, __EXPECT__);
el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
const rect = el.getBoundingClientRect();
send({
  rect: {
    x: Math.round(rect.x),
    y: Math.round(rect.y),
    width: Math.round(rect.width),
    height: Math.round(rect.height)
  },
  metrics: {
    scrollX: Math.round(window.scrollX),
    scrollY: Math.round(window.scrollY),
    scrollWidth: document.documentElement.scrollWidth,
    scrollHeight: document.documentElement.scrollHeight,
    clientWidth: document.documentElement.clientWidth,
    clientHeight: document.documentElement.clientHeight
  },
  target: info(el),
  revision: ensureRegistry().revision
});
"#;

const ASSETS_BODY: &str = r#"
const byteLength = (text) => new TextEncoder().encode(text).length;
const scripts = Array.from(document.scripts || []);
const scriptTypes = { classic: 0, module: 0, importmap: 0, other: 0 };
let inlineScriptCount = 0;
let inlineScriptBytes = 0;
for (const script of scripts) {
  if (script.src) continue;
  inlineScriptCount += 1;
  inlineScriptBytes += byteLength(script.textContent || '');
  const type = (script.type || 'classic').toLowerCase();
  if (type === 'module') scriptTypes.module += 1;
  else if (type === 'importmap') scriptTypes.importmap += 1;
  else if (type === 'classic' || type === 'text/javascript' || type === 'application/javascript') scriptTypes.classic += 1;
  else scriptTypes.other += 1;
}
const styles = Array.from(document.querySelectorAll('style'));
let inlineStyleBytes = 0;
let inlineCssImports = 0;
for (const style of styles) {
  const text = style.textContent || '';
  inlineStyleBytes += byteLength(text);
  inlineCssImports += (text.match(/@import\b/g) || []).length;
}
const stylesheetLinks = Array.from(document.querySelectorAll('link[rel]')).filter((link) =>
  (link.getAttribute('rel') || '').toLowerCase().split(/\s+/).includes('stylesheet')
).length;
send({
  inlineScripts: { count: inlineScriptCount, bytes: inlineScriptBytes, types: scriptTypes },
  inlineStyles: { count: styles.length, bytes: inlineStyleBytes },
  stylesheetLinks,
  inlineCssImports,
  totalInlineBytes: inlineScriptBytes + inlineStyleBytes
});
"#;

const CONSENT_REF_BODY: &str = r#"
const el = resolveRef(__REF__, __EXPECT__);
const actionable = (node) => {
  if (!node || !isVisible(node)) return false;
  const tag = node.tagName.toLowerCase();
  const role = (node.getAttribute('role') || '').toLowerCase();
  return ((tag === 'button' || (tag === 'a' && node.hasAttribute('href')) || role === 'button')
    && !node.disabled && node.getAttribute('aria-disabled') !== 'true');
};
if (!actionable(el)) {
  send({ error: 'INVALID_CONSENT_TARGET:ref is not a visible actionable button/link' });
} else {
  el.click();
  send({ target: info(el), clicked: true, revision: ensureRegistry().revision });
}
"#;

const CONSENT_SELECTOR_BODY: &str = r#"
const selector = __SELECTOR__;
const actionable = (node) => {
  if (!node || !isVisible(node)) return false;
  const tag = node.tagName.toLowerCase();
  const role = (node.getAttribute('role') || '').toLowerCase();
  return ((tag === 'button' || (tag === 'a' && node.hasAttribute('href')) || role === 'button')
    && !node.disabled && node.getAttribute('aria-disabled') !== 'true');
};
const elements = Array.from(document.querySelectorAll(selector));
if (elements.length === 0) {
  send({ error: 'CONSENT_TARGET_NOT_FOUND:no element for selector ' + selector });
} else {
  const visible = elements.filter(isVisible);
  if (visible.length === 0) {
    send({ error: 'INVALID_CONSENT_TARGET:target is not visible' });
  } else if (visible.length > 1) {
    send({ error: 'INVALID_CONSENT_TARGET:selector is ambiguous (' + visible.length + ' matches)' });
  } else if (!actionable(visible[0])) {
    send({ error: 'INVALID_CONSENT_TARGET:target is not an actionable button/link' });
  } else {
    const el = visible[0];
    el.click();
    send({ target: info(el), clicked: true, revision: ensureRegistry().revision });
  }
}
"#;

const CONSENT_TEXT_BODY: &str = r#"
const wanted = __TEXT__.trim().toLowerCase();
const actionable = (node) => {
  if (!node || !isVisible(node)) return false;
  const tag = node.tagName.toLowerCase();
  const role = (node.getAttribute('role') || '').toLowerCase();
  return ((tag === 'button' || (tag === 'a' && node.hasAttribute('href')) || role === 'button')
    && !node.disabled && node.getAttribute('aria-disabled') !== 'true');
};
const matches = Array.from(document.querySelectorAll('*'))
  .filter((node) => isVisible(node) && (node.innerText || node.textContent || '').trim().toLowerCase() === wanted);
if (matches.length === 0) {
  send({ error: 'CONSENT_TARGET_NOT_FOUND:no visible target with exact text ' + wanted });
} else if (matches.length > 1) {
  send({ error: 'INVALID_CONSENT_TARGET:text is ambiguous (' + matches.length + ' matches)' });
} else if (!actionable(matches[0])) {
  send({ error: 'INVALID_CONSENT_TARGET:target is not an actionable button/link' });
} else {
  const el = matches[0];
  el.click();
  send({ target: info(el), clicked: true, revision: ensureRegistry().revision });
}
"#;

const METRICS_BODY: &str = r#"
const DETAIL = __DETAIL__;
const payload = { available: true };
const nav = performance.getEntriesByType('navigation')[0] || null;
payload.navigation = nav ? {
  responseStart: nav.responseStart,
  domContentLoadedEventEnd: nav.domContentLoadedEventEnd,
  loadEventEnd: nav.loadEventEnd,
  transferSize: nav.transferSize,
  encodedBodySize: nav.encodedBodySize,
  decodedBodySize: nav.decodedBodySize,
  nextHopProtocol: nav.nextHopProtocol,
  type: nav.type,
  redirectStart: nav.redirectStart,
  redirectEnd: nav.redirectEnd,
  redirectCount: nav.redirectCount
} : null;
const paint = performance.getEntriesByType('paint');
const findPaint = (name) => {
  const entry = paint.find((item) => item.name === name);
  return entry ? entry.startTime : null;
};
payload.paint = { firstPaint: findPaint('first-paint'), fcp: findPaint('first-contentful-paint') };
payload.environment = {
  dpr: window.devicePixelRatio,
  viewportWidth: window.innerWidth,
  viewportHeight: window.innerHeight,
  visibilityState: document.visibilityState,
  hardwareConcurrency: navigator.hardwareConcurrency,
  deviceMemory: navigator.deviceMemory,
  navigationType: nav ? nav.type : null
};
payload.memory = performance.memory ? {
  usedJSHeapSize: performance.memory.usedJSHeapSize,
  totalJSHeapSize: performance.memory.totalJSHeapSize
} : null;
payload.resource = performance.getEntriesByType('resource').map((entry) => ({
  name: entry.name,
  startTime: entry.startTime,
  duration: entry.duration,
  transferSize: entry.transferSize,
  encodedBodySize: entry.encodedBodySize,
  decodedBodySize: entry.decodedBodySize,
  initiatorType: entry.initiatorType,
  nextHopProtocol: entry.nextHopProtocol,
  renderBlockingStatus: entry.renderBlockingStatus || null,
  domainLookupStart: entry.domainLookupStart,
  connectStart: entry.connectStart,
  secureConnectionStart: entry.secureConnectionStart,
  connectEnd: entry.connectEnd,
  requestStart: entry.requestStart,
  responseStart: entry.responseStart,
  responseEnd: entry.responseEnd
}));
payload.timeOrigin = performance.timeOrigin;
// Spec 051 (I01-I03): who the LCP, the layout shifts and the slow interactions are. An
// element is named by ref, role, short name and a unique id selector when it has one.
const attribution = (node) => {
  const el = node && (node.nodeType === 1 ? node : node.parentElement);
  if (!el || el.nodeType !== 1 || !el.isConnected) return null;
  const tag = el.tagName.toLowerCase();
  const out = { ref: refFor(el), role: roleOf(el, tag) || tag, name: nameOf(el).slice(0, 80) };
  if (el.id && /^[A-Za-z][\w-]*$/.test(el.id)) {
    try { if (el.ownerDocument.querySelectorAll('#' + el.id).length === 1) out.selector = '#' + el.id; } catch (_) {}
  }
  return out;
};
const rectOf = (r) => r ? { x: r.x, y: r.y, width: r.width, height: r.height } : null;
// I03: interactions are kept for the whole session by one observer per document (the
// buffered entries only hold those of 104 ms or more).
const perf = (() => {
  let store = window.__nautazPerfV1;
  if (store && store.events instanceof Map) return store;
  store = { events: new Map() };
  const keep = (entry) => {
    if (!entry.interactionId) return;
    const key = entry.interactionId + ':' + entry.name;
    const old = store.events.get(key);
    if (old && old.duration >= entry.duration) return;
    store.events.set(key, {
      name: entry.name, interactionId: entry.interactionId, startTime: entry.startTime,
      processingStart: entry.processingStart, processingEnd: entry.processingEnd,
      duration: entry.duration, target: entry.target ? new WeakRef(entry.target) : null
    });
    if (store.events.size > 400) store.events.delete(store.events.keys().next().value);
  };
  try {
    const observer = new PerformanceObserver((list) => { for (const entry of list.getEntries()) keep(entry); });
    observer.observe({ type: 'event', durationThreshold: 16, buffered: true });
    store.supported = true;
  } catch (_) { store.supported = false; }
  try {
    Object.defineProperty(window, '__nautazPerfV1', { value: store, configurable: true, enumerable: false });
  } catch (_) {}
  return store;
})();
let lcp = null;
let lcpEntry = null;
let cls = 0;
let clsObserved = false;
let observerSupported = false;
let observer = null;
const shifts = [];
try {
  observer = new PerformanceObserver((list) => {
    for (const entry of list.getEntries()) {
      if (entry.entryType === 'largest-contentful-paint') {
        lcpEntry = entry;
        lcp = { startTime: entry.startTime, renderTime: entry.renderTime, loadTime: entry.loadTime, size: entry.size };
      }
      if (entry.entryType === 'layout-shift') {
        if (!entry.hadRecentInput) cls += entry.value;
        if (shifts.length < 150) shifts.push(entry);
      }
      clsObserved = true;
    }
  });
  observer.observe({ type: 'largest-contentful-paint', buffered: true });
  observer.observe({ type: 'layout-shift', buffered: true });
  observerSupported = true;
} catch (error) {
  observerSupported = false;
}
setTimeout(() => {
  if (lcp && lcpEntry) {
    lcp.url = lcpEntry.url || null;
    lcp.element = attribution(lcpEntry.element);
  }
  payload.lcp = lcp;
  payload.cls = cls;
  payload.clsObserved = clsObserved;
  payload.observerSupported = observerSupported;
  payload.layoutShifts = shifts.map((entry) => ({
    startTime: entry.startTime, value: entry.value, hadRecentInput: entry.hadRecentInput,
    sources: (entry.sources || []).slice(0, 5).map((source) => ({
      element: attribution(source.node),
      previousRect: rectOf(source.previousRect), currentRect: rectOf(source.currentRect)
    }))
  }));
  payload.eventTimingSupported = perf.supported === true;
  payload.events = Array.from(perf.events.values())
    .sort((a, b) => b.duration - a.duration).slice(0, 100)
    .map((e) => ({
      name: e.name, interactionId: e.interactionId, startTime: e.startTime,
      processingStart: e.processingStart, processingEnd: e.processingEnd, duration: e.duration,
      target: e.target ? attribution(e.target.deref()) : null
    }));
  if (DETAIL) {
    const sizes = new Map();
    for (const entry of payload.resource) sizes.set(entry.name, entry);
    payload.images = Array.from(document.images).slice(0, 300).map((img) => {
      const src = img.currentSrc || img.src || '';
      if (!img.complete || !img.naturalWidth || !/^https?:/i.test(src)) return null;
      const rect = img.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return null;
      const entry = sizes.get(src);
      const bytes = entry ? (entry.transferSize > 0 ? entry.transferSize : (entry.encodedBodySize > 0 ? entry.encodedBodySize : null)) : null;
      return {
        element: attribution(img), url: src, naturalWidth: img.naturalWidth,
        naturalHeight: img.naturalHeight, displayWidth: rect.width, displayHeight: rect.height,
        transferSize: bytes
      };
    }).filter(Boolean);
  }
  if (observer) observer.disconnect();
  send(payload);
}, 300);
"#;

const FOCUS_PROBE_BODY: &str = "send({ focus: info(deepActive(document)) });";

/// F24: list the `<iframe>` elements whose document this frame cannot reach (cross-origin),
/// walking open shadow roots and same-origin iframe documents in document order. Each host
/// gets a ref in this frame's registry so its content box can be re-read at action time.
const FRAME_HOSTS_BODY: &str = r#"
const hosts = [];
const walk = (root, level) => {
  if (level > 8 || hosts.length >= 32) return;
  for (const el of root.querySelectorAll('*')) {
    if (el.shadowRoot) walk(el.shadowRoot, level + 1);
    if (el.tagName !== 'IFRAME' && el.tagName !== 'FRAME') continue;
    let inner = null;
    try { inner = el.contentDocument; } catch (_) { inner = null; }
    if (inner) {
      observeRoot(inner.documentElement);
      walk(inner, level + 1);
      continue;
    }
    if (hosts.length >= 32) return;
    hosts.push({
      ref: refFor(el),
      path: pathOf(el, el.tagName.toLowerCase()),
      name: el.getAttribute('name') || '',
      src: el.src || '',
      box: hostBox(el)
    });
  }
};
walk(document, 0);
send({ hosts, revision: ensureRegistry().revision });
"#;

/// F24: current content box of one hosting `<iframe>` (by ref) in this frame's viewport.
const FRAME_HOST_BOX_BODY: &str = r#"
const el = resolveRef(__REF__, __EXPECT__);
send({ box: hostBox(el) });
"#;

const CLICK_PROBE_BODY: &str = r#"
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

fn run_probe(
    shared: &Shared,
    frame: &cef::Frame,
    body: &str,
    timeout: Duration,
) -> Result<Value, CommandError> {
    if body.contains("__EXPECT__") {
        // Spec 007: a ref body must state its check; never default a strict request to identity.
        return Err(CommandError::probe_failed("ref probe without a ref check"));
    }
    let nonce = uuid::Uuid::new_v4().to_string();
    {
        let mut surface = shared.lock().unwrap();
        if let Some(error) = surface.state.renderer_crashed() {
            return Err(error);
        }
        if let Some(dialog) = &surface.state.dialog {
            return Err(CommandError::dialog_open(&dialog.kind));
        }
        surface.probe.open(&nonce);
        let waiting = surface.probe.pending();
        if waiting > 1 {
            tracing::debug!(space=%surface.state.id, waiting, "probe opened while another probe of the space waits");
        }
    }
    let floor = shared.lock().unwrap().state.ref_floor();
    let script = PROBE_TEMPLATE
        .replace("__BODY__", body)
        .replace("__REF_FLOOR__", &floor.to_string())
        .replace("__NONCE__", &nonce);
    frame.execute_java_script(
        Some(&script.as_str().into()),
        Some(&"nautaz://probe".into()),
        0,
    );
    let deadline = Instant::now() + timeout;
    loop {
        crate::pump::wait_pump();
        {
            let mut surface = shared.lock().unwrap();
            if let Some(error) = surface.state.renderer_crashed() {
                surface.probe.abandon(&nonce);
                return Err(error);
            }
            if let Some(dialog) = &surface.state.dialog {
                // A JS dialog blocks the renderer: fail fast instead of timing out.
                let kind = dialog.kind.clone();
                surface.probe.abandon(&nonce);
                return Err(CommandError::dialog_open(&kind));
            }
            match surface.probe.poll(&nonce) {
                // Still waiting for the matching console message.
                ProbePoll::Waiting => {}
                ProbePoll::Ready(payload) => {
                    let mut value: Value = serde_json::from_str(&payload).map_err(|error| {
                        CommandError::probe_failed(format!("invalid probe JSON: {error}"))
                    })?;
                    if let Some(next) = value
                        .as_object_mut()
                        .and_then(|object| object.remove("__refNext"))
                        .and_then(|next| next.as_u64())
                    {
                        surface.state.observe_ref_next(next);
                    }
                    return Ok(value);
                }
                // Only the renderer-terminated path closes the channel under a waiting probe.
                ProbePoll::Gone => {
                    return Err(CommandError::probe_failed(
                        "probe channel closed without payload",
                    ));
                }
            }
        }
        if Instant::now() >= deadline {
            shared.lock().unwrap().probe.abandon(&nonce);
            return Err(CommandError::probe_failed(format!(
                "timeout after {} ms",
                timeout.as_millis()
            )));
        }
        crate::pump::pause(Duration::from_millis(2));
    }
}

fn probe_focus(
    shared: &Shared,
    frame: &cef::Frame,
    timeout: Duration,
) -> Result<Option<Value>, CommandError> {
    let value = run_probe(shared, frame, FOCUS_PROBE_BODY, timeout)?;
    parse_focus_probe(&value)
}

fn require_editable_focus(shared: &Shared, frame: &cef::Frame) -> Result<Value, CommandError> {
    match probe_focus(shared, frame, Duration::from_secs(2))? {
        Some(node) if node.get("editable") == Some(&Value::Bool(true)) => Ok(node),
        _ => Err(CommandError::no_focus()),
    }
}

fn focus_after(shared: &Shared, frame: &cef::Frame) -> Option<Value> {
    probe_focus(shared, frame, Duration::from_millis(500))
        .ok()
        .flatten()
}

fn json_literal(value: &Option<String>) -> String {
    serde_json::to_string(value).expect("option string serializes")
}

/// The DOM snapshot probe for `query`. `scope_ref` is the page-local ref the probe resolves
/// as the root (already split from its frame) with its check literal.
fn snapshot_probe_body(query: &SnapshotQuery, scope_ref: Option<(&str, &str)>) -> String {
    let (skip, take) = query.probe_window();
    let (scope_ref, scope_check) = match scope_ref {
        Some((reference, check)) => (
            serde_json::to_string(reference).expect("ref serializes"),
            check.to_string(),
        ),
        None => ("null".to_string(), "null".to_string()),
    };
    SNAPSHOT_PROBE_BODY
        .replace("__INTERACTIVE_ONLY__", &query.interactive_only.to_string())
        .replace(
            "__INTERACTIVE_ROLES__",
            &serde_json::to_string(&nautaz_protocol::AX_INTERACTIVE_ROLES).expect("roles"),
        )
        .replace("__SCOPE_REF__", &scope_ref)
        .replace("__SCOPE_CHECK__", &scope_check)
        .replace("__SKIP__", &skip.to_string())
        .replace("__TAKE__", &take.to_string())
        .replace("__SCOPE__", &json_literal(&query.scope))
        .replace("__ROLE__", &json_literal(&query.role))
        .replace("__TEXT__", &json_literal(&query.text))
        .replace("__MAX_DEPTH__", &query.max_depth.to_string())
        .replace("__VALUE_MAX_CHARS__", &query.value_max_chars.to_string())
        .replace(
            "__INCLUDE_VALUES__",
            if query.include_values {
                "true"
            } else {
                "false"
            },
        )
}

fn wait_probe_body(condition: &WaitCondition) -> Option<String> {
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

fn probe_error(value: &Value) -> Option<CommandError> {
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

fn probe_matched(value: &Value) -> Result<bool, CommandError> {
    if let Some(error) = probe_error(value) {
        return Err(error);
    }
    value
        .get("matched")
        .and_then(Value::as_bool)
        .ok_or_else(|| CommandError::probe_failed("wait probe missing matched"))
}

/// F24: one entry of the browser-side frame tree.
#[derive(Debug, Clone)]
struct FrameEntry {
    number: u32,
    cef_id: String,
    parent: Option<u32>,
    name: String,
    url: String,
    origin: String,
    is_main: bool,
    cross_origin: bool,
    /// Nearest frame whose probe can reach this frame's document (itself when it is the
    /// top level or cross-origin with its parent).
    probe_root: u32,
}

fn cef_text(value: &CefStringUserfree) -> String {
    CefString::from(value).to_string()
}

/// Enumerate the browser-side frame tree (includes OOPIFs) without touching any page.
fn enumerate_frames(page: &Page) -> Vec<FrameEntry> {
    let mut identifiers = CefStringList::new();
    page.browser.frame_identifiers(Some(&mut identifiers));
    let mut raw: Vec<(String, Option<String>, String, String, bool)> = Vec::new();
    for identifier in identifiers.into_iter().take(MAX_LISTED_FRAMES) {
        let Some(frame) = page
            .browser
            .frame_by_identifier(Some(&identifier.as_str().into()))
        else {
            continue;
        };
        if frame.is_valid() == 0 {
            continue;
        }
        let parent = frame.parent().map(|parent| cef_text(&parent.identifier()));
        raw.push((
            identifier,
            parent,
            cef_text(&frame.name()).chars().take(200).collect(),
            cef_text(&frame.url()),
            frame.is_main() != 0,
        ));
    }
    // Parents before children; the main frame first.
    raw.sort_by_key(|entry| !entry.4);
    let mut ordered: Vec<(String, Option<String>, String, String, bool)> = Vec::new();
    let mut pending = raw;
    while !pending.is_empty() {
        let before = pending.len();
        let mut rest = Vec::new();
        for entry in pending {
            let ready = entry.4
                || entry
                    .1
                    .as_ref()
                    .is_none_or(|parent| ordered.iter().any(|known| &known.0 == parent));
            if ready {
                ordered.push(entry);
            } else {
                rest.push(entry);
            }
        }
        if rest.len() == before {
            ordered.extend(rest);
            break;
        }
        pending = rest;
    }
    let mut surface = page.shared.lock().unwrap();
    if surface.frame_numbers.len() >= 1024 {
        // Bounded: renumbering only invalidates refs, which are re-issued by a new snapshot.
        surface.frame_numbers.clear();
        surface.frame_bindings.clear();
    }
    let mut entries: Vec<FrameEntry> = Vec::new();
    for (cef_id, parent_id, name, url, is_main) in ordered {
        let number = if is_main {
            0
        } else {
            let next = surface.frame_numbers.len() as u32 + 1;
            *surface.frame_numbers.entry(cef_id.clone()).or_insert(next)
        };
        let parent = parent_id
            .as_ref()
            .and_then(|parent| entries.iter().find(|known| &known.cef_id == parent))
            .cloned();
        let origin = frame_origin(&url, parent.as_ref().map(|parent| parent.origin.as_str()));
        let cross_origin = !is_main
            && parent
                .as_ref()
                .is_some_and(|parent| is_cross_origin(&origin, &parent.origin));
        let probe_root = match (&parent, cross_origin || is_main) {
            (_, true) => number,
            (Some(parent), false) => parent.probe_root,
            (None, false) => 0,
        };
        entries.push(FrameEntry {
            number,
            cef_id,
            parent: parent.map(|parent| parent.number),
            name,
            url,
            origin,
            is_main,
            cross_origin,
            probe_root,
        });
    }
    entries
}

fn frame_listing(entries: &[FrameEntry], bindings: &HashMap<u32, FrameBinding>) -> Value {
    json!(
        entries
            .iter()
            .map(|entry| json!({
                "id": frame_id(entry.number),
                "parentId": entry.parent.map(frame_id),
                "url": redact_url(&entry.url),
                "origin": entry.origin,
                "name": entry.name,
                "isMain": entry.is_main,
                "crossOrigin": entry.cross_origin,
                "probeRoot": frame_id(entry.probe_root),
                "hosted": entry.is_main || bindings.contains_key(&entry.number)
                    || !entry.cross_origin,
            }))
            .collect::<Vec<_>>()
    )
}

fn take_frames(page: &Page) -> Result<Value, CommandError> {
    let entries = enumerate_frames(page);
    let bindings = page.shared.lock().unwrap().frame_bindings.clone();
    Ok(json!({
        "frames": frame_listing(&entries, &bindings),
        "count": entries.len(),
        "isolation": "site-per-process",
    }))
}

/// F24: content-box offset of frame `number` in top-level viewport coordinates, re-read
/// from the live hosting `<iframe>` (one probe per nesting level, bounded to 4).
fn frame_offset(
    page: &Page,
    number: u32,
    level: u32,
    revision: Option<u64>,
) -> Result<(i32, i32), CommandError> {
    if number == 0 {
        return Ok((0, 0));
    }
    if level >= 4 {
        return Err(CommandError::new(
            "UNSUPPORTED_FRAME",
            format!("frame f{number} is nested deeper than 4 cross-origin levels"),
        ));
    }
    let binding = page
        .shared
        .lock()
        .unwrap()
        .frame_bindings
        .get(&number)
        .cloned()
        .ok_or_else(|| stale_frame(number))?;
    let root_frame = frame_by_number(page, binding.root)?;
    let host_check = host_ref_check(page, &binding, revision)?;
    let body = FRAME_HOST_BOX_BODY
        .replace(
            "__REF__",
            &serde_json::to_string(&binding.host_ref).unwrap(),
        )
        .replace("__EXPECT__", &host_check.js_literal());
    let value = run_probe(&page.shared, &root_frame, &body, Duration::from_secs(2))?;
    if let Some(error) = probe_error(&value) {
        return Err(if error.code == "STALE_REFERENCE" {
            stale_frame(number)
        } else {
            error
        });
    }
    let x = value["box"]["x"]
        .as_i64()
        .ok_or_else(|| CommandError::probe_failed("frame box missing x"))?;
    let y = value["box"]["y"]
        .as_i64()
        .ok_or_else(|| CommandError::probe_failed("frame box missing y"))?;
    let (root_x, root_y) = frame_offset(page, binding.root, level + 1, revision)?;
    Ok((root_x + x as i32, root_y + y as i32))
}

/// Spec 007: check for the `<iframe>` hosting a cross-origin frame. Strict requests resolve
/// it against the hosting root's own snapshot revision (the request revision for `f0`).
fn host_ref_check(
    page: &Page,
    binding: &FrameBinding,
    revision: Option<u64>,
) -> Result<RefCheck, CommandError> {
    if binding.root == 0 {
        return ref_check(&binding.host_ref, revision, None);
    }
    let root_revision = page
        .shared
        .lock()
        .unwrap()
        .frame_bindings
        .get(&binding.root)
        .and_then(|root| root.revision);
    ref_check(
        &frame_reference(binding.root, &binding.host_ref),
        revision,
        root_revision,
    )
}

/// Spec 007: page-side check for a ref (identity, or strict with the right revision).
fn ref_expectation(
    page: &Page,
    reference: &str,
    revision: Option<u64>,
) -> Result<RefCheck, CommandError> {
    let frame_revision = match parse_reference(reference)?.0 {
        Some(number) => page
            .shared
            .lock()
            .unwrap()
            .frame_bindings
            .get(&number)
            .and_then(|binding| binding.revision),
        None => None,
    };
    ref_check(reference, revision, frame_revision)
}

fn stale_frame(number: u32) -> CommandError {
    CommandError::new(
        "STALE_REFERENCE",
        format!("frame f{number} is gone or not in the latest crossOriginFrames snapshot"),
    )
}

fn frame_by_number(page: &Page, number: u32) -> Result<cef::Frame, CommandError> {
    if number == 0 {
        return page
            .browser
            .main_frame()
            .ok_or_else(|| "Missing frame".into());
    }
    let cef_id = page
        .shared
        .lock()
        .unwrap()
        .frame_bindings
        .get(&number)
        .map(|binding| binding.cef_id.clone())
        .ok_or_else(|| stale_frame(number))?;
    page.browser
        .frame_by_identifier(Some(&cef_id.as_str().into()))
        .filter(|frame| frame.is_valid() != 0)
        .ok_or_else(|| stale_frame(number))
}

/// The frame whose probe owns a ref, the page-local ref and the frame's top-level offset.
struct RefTarget {
    frame: cef::Frame,
    local: String,
    number: Option<u32>,
    offset: (i32, i32),
    check: RefCheck,
}

impl RefTarget {
    fn qualify(&self, node: &mut Value) {
        if let Some(number) = self.number {
            qualify_probe_node(node, number, self.offset);
        }
    }
    fn literal(&self) -> String {
        serde_json::to_string(&self.local).unwrap()
    }
    fn expect(&self) -> String {
        self.check.js_literal()
    }
}

fn ref_target(
    page: &Page,
    reference: &str,
    revision: Option<u64>,
) -> Result<RefTarget, CommandError> {
    let (number, local) = parse_reference(reference)?;
    let check = ref_expectation(page, reference, revision)?;
    match number {
        None => Ok(RefTarget {
            frame: page.browser.main_frame().ok_or("Missing frame")?,
            local: local.to_string(),
            number: None,
            offset: (0, 0),
            check,
        }),
        Some(number) => {
            let frame = frame_by_number(page, number)?;
            let offset = frame_offset(page, number, 0, revision)?;
            Ok(RefTarget {
                frame,
                local: local.to_string(),
                number: Some(number),
                offset,
                check,
            })
        }
    }
}

/// Commands whose geometry/semantics are only defined for the top-level document reject
/// F24 frame refs explicitly instead of acting in the wrong context.
fn require_top_level_ref(reference: &str, command: &str) -> Result<(), CommandError> {
    if parse_reference(reference)?.0.is_some() {
        return Err(CommandError::new(
            "UNSUPPORTED_FRAME",
            format!("{command} does not accept cross-origin frame refs ({reference})"),
        ));
    }
    Ok(())
}

fn check_ref(page: &Page, reference: &str, revision: Option<u64>) -> Result<(), CommandError> {
    validate_reference(reference)?;
    page.shared
        .lock()
        .unwrap()
        .state
        .validate_ref_revision(reference, revision)
}

fn resolve_ref_point(
    page: &Page,
    reference: &str,
    revision: Option<u64>,
) -> Result<(i32, i32, Value, Option<Value>, u64), CommandError> {
    check_ref(page, reference, revision)?;
    let target_frame = ref_target(page, reference, revision)?;
    let body = RESOLVE_REF_BODY
        .replace("__REF__", &target_frame.literal())
        .replace("__EXPECT__", &target_frame.expect())
        .replace("__REVISION__", "ensureRegistry().revision");
    let probe = || -> Result<Value, CommandError> {
        let value = run_probe(
            &page.shared,
            &target_frame.frame,
            &body,
            Duration::from_secs(2),
        )?;
        match probe_error(&value) {
            Some(error) => Err(error),
            None => Ok(value),
        }
    };
    let mut value = probe()?;
    if value.get("scrolledIntoView").and_then(Value::as_bool) == Some(true) {
        value = settle_scrolled_ref(page, value, target_frame.offset, probe)?;
    }
    let (mut target, mut focus) = parse_click_probe(&value)?;
    if let Some(node) = target.as_mut() {
        target_frame.qualify(node);
    }
    if let Some(node) = focus.as_mut() {
        target_frame.qualify(node);
    }
    let Some(mut target) = target else {
        return Err(CommandError::new(
            "NO_TARGET",
            format!("ref {reference} is not actionable"),
        ));
    };
    if value.get("scrolledIntoView").and_then(Value::as_bool) == Some(true) {
        target["scrolledIntoView"] = Value::Bool(true);
        if let Some(settled) = value.get("scrollSettled").and_then(Value::as_bool) {
            target["scrollSettled"] = Value::Bool(settled);
        }
    }
    // Wrapped inline targets: which line-box fragment the input point was taken from.
    if let (Some(count), Some(index)) = (
        value.get("fragments").and_then(Value::as_u64),
        value.get("fragment").and_then(Value::as_u64),
    ) && count > 1
    {
        target["fragment"] = json!({"index": index, "count": count});
    }
    let mut hit_probe = value.clone();
    hit_probe["target"] = target.clone();
    if let Some(hit) = hit_probe.get_mut("hit").filter(|hit| hit.is_object()) {
        target_frame.qualify(hit);
    }
    check_ref_hit(reference, &hit_probe)?;
    let point = value
        .get("point")
        .ok_or_else(|| CommandError::probe_failed("ref probe missing point"))?;
    let x = point
        .get("x")
        .and_then(Value::as_i64)
        .ok_or_else(|| CommandError::probe_failed("ref probe missing x"))? as i32;
    let y = point
        .get("y")
        .and_then(Value::as_i64)
        .ok_or_else(|| CommandError::probe_failed("ref probe missing y"))? as i32;
    let revision = value.get("revision").and_then(Value::as_u64).unwrap_or(0);
    Ok((
        x + target_frame.offset.0,
        y + target_frame.offset.1,
        target,
        focus,
        revision,
    ))
}

fn probe_point(value: &Value) -> Option<(i32, i32)> {
    let point = value.get("point")?;
    Some((
        point.get("x")?.as_i64()? as i32,
        point.get("y")?.as_i64()? as i32,
    ))
}

/// After scroll-into-view the browser still routes input with its last composited frame
/// (with out-of-process iframes, viz hit-testing sends it to whatever frame was at the point
/// before the scroll). Wait for frames painted after the scroll and probe again until the
/// point holds (`ScrollSettle`, bounded); the latest probe answers. Points left outside the
/// viewport are not waited for: they fail with `OUT_OF_VIEWPORT` right after.
fn settle_scrolled_ref(
    page: &Page,
    first: Value,
    offset: (i32, i32),
    probe: impl Fn() -> Result<Value, CommandError>,
) -> Result<Value, CommandError> {
    let Some(point) = probe_point(&first) else {
        return Ok(first);
    };
    let (baseline, inside) = {
        let surface = page.shared.lock().unwrap();
        let inside = surface
            .state
            .point(point.0 + offset.0, point.1 + offset.1)
            .is_ok();
        (surface.frame.generation, inside)
    };
    if !inside {
        return Ok(first);
    }
    let started = Instant::now();
    let mut settle = ScrollSettle::new(baseline, point, 0);
    let mut latest = first;
    loop {
        crate::pump::wait_pump();
        let (generation, crashed) = {
            let surface = page.shared.lock().unwrap();
            (surface.frame.generation, surface.state.renderer_crashed())
        };
        if let Some(error) = crashed {
            return Err(error);
        }
        let now_ms = started.elapsed().as_millis() as u64;
        let outcome = if settle.wants_probe(generation) {
            let value = probe()?;
            let Some(point) = probe_point(&value) else {
                return Ok(value);
            };
            latest = value;
            settle.probed(point, generation, now_ms)
        } else {
            settle.waiting(generation, now_ms)
        };
        if let Some(outcome) = outcome {
            latest["scrolledIntoView"] = Value::Bool(true);
            latest["scrollSettled"] = Value::Bool(outcome.stable);
            tracing::debug!(
                probes = outcome.probes,
                stable = outcome.stable,
                ms = now_ms,
                "ref scroll settled"
            );
            return Ok(latest);
        }
        crate::pump::pause(Duration::from_millis(10));
    }
}

fn focus_ref(
    page: &Page,
    reference: &str,
    revision: Option<u64>,
) -> Result<(Value, u64, RefTarget), CommandError> {
    check_ref(page, reference, revision)?;
    let target_frame = ref_target(page, reference, revision)?;
    let body = FOCUS_REF_BODY
        .replace("__REF__", &target_frame.literal())
        .replace("__EXPECT__", &target_frame.expect())
        .replace("__REVISION__", "ensureRegistry().revision");
    let value = run_probe(
        &page.shared,
        &target_frame.frame,
        &body,
        Duration::from_secs(2),
    )?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    let (target, focus) = parse_click_probe(&value)?;
    match focus {
        Some(node) if node.get("editable") == Some(&Value::Bool(true)) => {
            let mut target = target.unwrap_or(node);
            target_frame.qualify(&mut target);
            Ok((
                target,
                value.get("revision").and_then(Value::as_u64).unwrap_or(0),
                target_frame,
            ))
        }
        _ => Err(CommandError::no_focus()),
    }
}

/// Focus after an input action, read from the frame that received it (F24: a cross-origin
/// frame's focus is invisible to the top-level probe).
fn focus_after_in(shared: &Shared, frame: Option<&RefTarget>, main: &cef::Frame) -> Option<Value> {
    match frame {
        Some(target) if target.number.is_some() => {
            let mut node = focus_after(shared, &target.frame)?;
            target.qualify(&mut node);
            Some(node)
        }
        _ => focus_after(shared, main),
    }
}

fn mouse_button_type(button: MouseButton) -> MouseButtonType {
    match button {
        MouseButton::Left => MouseButtonType::LEFT,
        MouseButton::Right => MouseButtonType::RIGHT,
        MouseButton::Middle => MouseButtonType::MIDDLE,
    }
}

fn mouse_event(x: i32, y: i32, modifiers: KeyModifiers) -> MouseEvent {
    MouseEvent {
        x,
        y,
        modifiers: modifiers.bits(),
    }
}

fn send_click_sequence(
    host: &BrowserHost,
    event: &MouseEvent,
    button: MouseButton,
    click_count: u32,
) {
    let button = mouse_button_type(button);
    for count in 1..=click_count.max(1) {
        host.send_mouse_click_event(Some(event), button, 0, count as i32);
        host.send_mouse_click_event(Some(event), button, 1, count as i32);
    }
}

pub type Shared = Arc<Mutex<Surface>>;
pub struct Surface {
    pub state: SpaceState,
    pub frame: SurfaceFrame,
    pub closed: bool,
    /// One slot per waiting probe: a side-lane command and the group sync may probe the
    /// same space at once in the window (`nautaz_runtime::probe_channel`).
    pub probe: ProbeChannel,
    /// F36 popup requests queued by `on_before_popup`; `Engine::tick` applies the policy.
    pub popups: Vec<PopupRequest>,
    /// F35: this space's download directory (`<downloads root>/<space id>`).
    pub downloads_dir: PathBuf,
    /// F35: the only directory uploads may be taken from.
    pub uploads_root: PathBuf,
    /// F24: stable public numbers for CEF frame identifiers (`f<n>`; the main frame is `f0`).
    pub frame_numbers: HashMap<String, u32>,
    /// F24: hosting `<iframe>` of each cross-origin frame probed by the latest snapshot.
    pub frame_bindings: HashMap<u32, FrameBinding>,
    /// F31 recorder of this space (inert without the `recording` feature).
    pub recording: crate::recording::SpaceRecorder,
    /// Spec 012: favicon for the desktop observer (downloaded by the page's own browser).
    pub favicon: nautaz_protocol::FaviconState,
    /// Spec 012: SSL facts of the last loaded URL (`None` until a load ends).
    pub security: Option<nautaz_protocol::SslFacts>,
    /// Spec 026: (requesting, top-level) origins given content settings, reset later.
    pub permission_origins: std::collections::BTreeSet<(String, String)>,
    /// Spec 027: `state load` is writing `localStorage`: only the seed document is served
    /// (by Nautaz) and every other request is aborted.
    pub state_seed: bool,
    /// Spec 040: every navigation up to this id was a seed (`state load`, web storage
    /// import): the space is still fresh for another seed.
    pub seed_navigations_through: u64,
}
impl Surface {
    /// Spec 027/040: no navigation yet other than Nautaz's own seeds.
    pub fn is_fresh(&self) -> bool {
        self.state.navigation_id == 0 || self.state.navigation_id == self.seed_navigations_through
    }
}

/// F24: where a cross-origin frame is hosted: the probe root that owns its `<iframe>`
/// element (`0` = top level) and that element's ref in the root's registry.
#[derive(Debug, Clone)]
pub struct FrameBinding {
    pub cef_id: String,
    pub root: u32,
    pub host_ref: String,
    /// Spec 007: the frame registry's mutation counter in the latest snapshot (strict mode).
    pub revision: Option<u64>,
}

/// F35 authorized directories, resolved once at startup and made absolute.
#[derive(Debug, Clone)]
pub struct FileRoots {
    pub downloads: PathBuf,
    pub uploads: PathBuf,
}
impl FileRoots {
    /// CLI flag, then `NAUTAZ_DOWNLOADS`/`NAUTAZ_UPLOADS`, then `<artifacts>/downloads`
    /// and `<artifacts>/uploads` (`nautaz_runtime::retention::artifacts_dir`).
    pub fn resolve(cli_downloads: Option<PathBuf>, cli_uploads: Option<PathBuf>) -> Self {
        let artifacts = artifacts_dir();
        let pick = |cli: Option<PathBuf>, env: &str, default: &str| {
            let path = cli
                .or_else(|| std::env::var_os(env).map(PathBuf::from))
                .unwrap_or_else(|| artifacts.join(default));
            std::path::absolute(&path).unwrap_or(path)
        };
        let roots = Self {
            downloads: pick(cli_downloads, "NAUTAZ_DOWNLOADS", "downloads"),
            uploads: pick(cli_uploads, "NAUTAZ_UPLOADS", "uploads"),
        };
        // Spec 044-A: MCP brand logos come only from this folder.
        nautaz_runtime::report_brands::set_uploads_dir(roots.uploads.clone());
        for dir in [&roots.downloads, &roots.uploads] {
            if let Err(error) = create_private_dir(dir) {
                tracing::warn!(dir = %dir.display(), error = %error, "cannot create F35 directory");
            }
        }
        roots
    }
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

/// One cancelled native popup awaiting its policy decision.
#[derive(Debug, Clone)]
pub struct PopupRequest {
    url: String,
    disposition: &'static str,
    target_name: Option<String>,
    user_gesture: bool,
}

thread_local! {
    /// Pending JS dialog callbacks by space id. CEF callbacks and `Engine` both run on the
    /// CEF UI (main) thread, so the non-`Send` callback never crosses threads.
    static DIALOG_CALLBACKS: RefCell<HashMap<String, JsdialogCallback>> =
        RefCell::new(HashMap::new());
}

fn disposition_name(disposition: &WindowOpenDisposition) -> &'static str {
    let raw = disposition.get_raw();
    if raw == WindowOpenDisposition::CURRENT_TAB.get_raw() {
        "currentTab"
    } else if raw == WindowOpenDisposition::NEW_FOREGROUND_TAB.get_raw() {
        "newForegroundTab"
    } else if raw == WindowOpenDisposition::NEW_BACKGROUND_TAB.get_raw() {
        "newBackgroundTab"
    } else if raw == WindowOpenDisposition::NEW_POPUP.get_raw() {
        "newPopup"
    } else if raw == WindowOpenDisposition::NEW_WINDOW.get_raw() {
        "newWindow"
    } else {
        "other"
    }
}

fn dialog_closed_event(pending: &PendingDialog, policy: &str, outcome: &str) -> DialogEvent {
    DialogEvent {
        timestamp_ms: unix_time_ms(),
        event: "dialog.closed".into(),
        kind: pending.kind.clone(),
        message: pending.message.clone(),
        url: pending.url.clone(),
        policy: policy.to_string(),
        outcome: Some(outcome.to_string()),
    }
}

/// Register a dialog: answer it now under `accept`/`dismiss`, or hold it for `dialog`.
fn open_dialog(
    shared: &Shared,
    kind: &str,
    message: &str,
    default_prompt: Option<String>,
    url: Option<String>,
    callback: JsdialogCallback,
) {
    let previous;
    let immediate;
    let default_text;
    {
        let mut surface = shared.lock().unwrap();
        let state = &mut surface.state;
        let policy = state.policies;
        let now = unix_time_ms();
        let pending = PendingDialog {
            kind: kind.to_string(),
            message: bounded_dialog_text(message),
            default_prompt: default_prompt.map(|text| bounded_dialog_text(&text)),
            url: url.unwrap_or_else(|| state.url.clone()),
            opened_at: now,
            timeout_at: now.saturating_add(policy.dialog_timeout_ms),
        };
        previous = state.dialog.take();
        if let Some(previous) = &previous {
            state.dialog_events.push(dialog_closed_event(
                previous,
                policy.dialogs.as_str(),
                "reset",
            ));
        }
        state.dialog_events.push(DialogEvent {
            timestamp_ms: now,
            event: "dialog.opened".into(),
            kind: pending.kind.clone(),
            message: pending.message.clone(),
            url: pending.url.clone(),
            policy: policy.dialogs.as_str().into(),
            outcome: None,
        });
        immediate = decide_dialog(policy.dialogs);
        default_text = pending.default_prompt.clone();
        match immediate {
            Some(accept) => {
                let outcome = if accept { "accepted" } else { "dismissed" };
                state.dialog_events.push(dialog_closed_event(
                    &pending,
                    policy.dialogs.as_str(),
                    outcome,
                ));
            }
            None => state.dialog = Some(pending),
        }
    }
    let space = shared.lock().unwrap().state.id.clone();
    let stale = DIALOG_CALLBACKS.with(|map| {
        let mut map = map.borrow_mut();
        let stale = map.remove(&space);
        if immediate.is_none() {
            map.insert(space.clone(), callback.clone());
        }
        stale
    });
    if previous.is_some()
        && let Some(stale) = stale
    {
        stale.cont(0, None);
    }
    if let Some(accept) = immediate {
        let input = default_text.filter(|_| accept && kind == "prompt");
        callback.cont(
            accept as i32,
            input.map(|text| CefString::from(text.as_str())).as_ref(),
        );
    }
}

/// Answer the pending dialog of a space. Returns the closed event.
fn close_dialog(
    shared: &Shared,
    accept: bool,
    prompt_text: Option<String>,
    outcome: &str,
) -> Result<DialogEvent, CommandError> {
    let (space, pending, event) = {
        let mut surface = shared.lock().unwrap();
        let state = &mut surface.state;
        let pending = state.dialog.take().ok_or_else(CommandError::no_dialog)?;
        let event = dialog_closed_event(&pending, state.policies.dialogs.as_str(), outcome);
        state.dialog_events.push(event.clone());
        (state.id.clone(), pending, event)
    };
    if let Some(callback) = DIALOG_CALLBACKS.with(|map| map.borrow_mut().remove(&space)) {
        let input = if accept && pending.kind == "prompt" {
            prompt_text.or(pending.default_prompt)
        } else {
            None
        };
        callback.cont(
            accept as i32,
            input.map(|text| CefString::from(text.as_str())).as_ref(),
        );
    }
    Ok(event)
}

wrap_jsdialog_handler! {
 struct JsDialogPolicy {shared:Shared,}
 impl JsdialogHandler {
  fn on_jsdialog(&self,_browser:Option<&mut Browser>,origin_url:Option<&CefString>,dialog_type:JsdialogType,message_text:Option<&CefString>,default_prompt_text:Option<&CefString>,callback:Option<&mut JsdialogCallback>,_suppress_message:Option<&mut i32>)->i32{
   let Some(callback)=callback else{return 0};
   let raw=dialog_type.get_raw();
   let kind=if raw==JsdialogType::CONFIRM.get_raw(){"confirm"}else if raw==JsdialogType::PROMPT.get_raw(){"prompt"}else{"alert"};
   let message=message_text.map(|t|t.to_string()).unwrap_or_default();
   let default_prompt=if kind=="prompt"{Some(default_prompt_text.map(|t|t.to_string()).unwrap_or_default())}else{None};
   open_dialog(&self.shared,kind,&message,default_prompt,origin_url.map(|u|u.to_string()),callback.clone());
   1
  }
  fn on_before_unload_dialog(&self,_browser:Option<&mut Browser>,message_text:Option<&CefString>,_is_reload:i32,callback:Option<&mut JsdialogCallback>)->i32{
   let Some(callback)=callback else{return 0};
   let message=message_text.map(|t|t.to_string()).unwrap_or_default();
   open_dialog(&self.shared,"beforeunload",&message,None,None,callback.clone());
   1
  }
  fn on_reset_dialog_state(&self,_browser:Option<&mut Browser>){
   if self.shared.lock().unwrap().state.dialog.is_some(){let _=close_dialog(&self.shared,false,None,"reset");}
  }
 }
}
wrap_render_handler! {
 struct PaintHandler { shared:Shared, }
 impl RenderHandler {
  fn view_rect(&self,_browser:Option<&mut Browser>,rect:Option<&mut Rect>){if let Some(r)=rect {let s=self.shared.lock().unwrap();r.width=s.state.viewport.width as i32;r.height=s.state.viewport.height as i32;}}
  fn on_paint(&self,_browser:Option<&mut Browser>,kind:PaintElementType,_dirty_rects:Option<&[Rect]>,buffer:*const u8,width:i32,height:i32){
   if kind!=PaintElementType::VIEW||buffer.is_null()||width<=0||height<=0||width>3840||height>2160{return;}
   // SAFETY: CEF guarantees a BGRA width*height*4 buffer during this callback.
   // Bound dimensions before slicing and copy before returning to CEF.
   let bytes=unsafe{std::slice::from_raw_parts(buffer,(width as usize)*(height as usize)*4)};
   let mut s=self.shared.lock().unwrap();
   if s.frame.replace(width as u32,height as u32,bytes).is_ok(){s.recording.on_paint(bytes,width as u32,height as u32);}
  }
 }
}
wrap_load_handler! {
 struct LoadingHandler {shared:Shared,}
 impl LoadHandler {
  fn on_loading_state_change(&self,browser:Option<&mut Browser>,loading:i32,back:i32,forward:i32){
   // Spec 012: refresh the SSL facts once loading settles (late mixed content included).
   let facts=if loading==0{browser.and_then(|b|ssl_facts(b))}else{None};
   let mut s=self.shared.lock().unwrap();
   s.state.observe_loading_state(loading!=0,back!=0,forward!=0);
   if let Some(facts)=facts{s.security=Some(facts);}
  }
  fn on_load_start(&self,_browser:Option<&mut Browser>,frame:Option<&mut cef::Frame>,_transition:TransitionType){
   let Some(frame)=frame else{return};
   if frame.is_main()==0{return;}
   let url=CefString::from(&frame.url()).to_string();
   self.shared.lock().unwrap().state.observe_navigation_start(&url);
  }
  fn on_load_end(&self,browser:Option<&mut Browser>,frame:Option<&mut cef::Frame>,_status:i32){
   let Some(frame)=frame else{return};
   if frame.is_main()==0{return;}
   let url=CefString::from(&frame.url()).to_string();
   let facts=browser.and_then(|b|ssl_facts(b));
   let mut s=self.shared.lock().unwrap();
   s.state.observe_load_end(&url);
   if let Some(facts)=facts{s.security=Some(facts);}
  }
  fn on_load_error(&self,_browser:Option<&mut Browser>,frame:Option<&mut cef::Frame>,code:Errorcode,text:Option<&CefString>,url:Option<&CefString>){
   if code==Errorcode::ABORTED{return;}
   if frame.map(|f|f.is_main()!=0).unwrap_or(false){
    let url=url.map(|u|u.to_string()).unwrap_or_default();
    let message=format!("{code:?}: {}",text.map(|t|t.to_string()).unwrap_or_default());
    self.shared.lock().unwrap().state.observe_load_failure(&url,&message);
   }
  }
 }
}
wrap_display_handler! {
 struct PageDisplay {shared:Shared,}
 impl DisplayHandler {
  fn on_address_change(&self,_browser:Option<&mut Browser>,frame:Option<&mut cef::Frame>,url:Option<&CefString>){
   if !frame.map(|f|f.is_main()!=0).unwrap_or(false){return;}
   let Some(url)=url else{return};
   let url=url.to_string();
   let mut surface=self.shared.lock().unwrap();
   surface.state.observe_address_change(&url);
   // Spec 012: a new origin drops the old favicon until its own arrives.
   surface.favicon.observe_page(&url);
  }
  fn on_favicon_urlchange(&self,browser:Option<&mut Browser>,icon_urls:Option<&mut CefStringList>){
   let urls:Vec<String>=match icon_urls{
    // Borrowed view: CEF owns the list.
    Some(list)=>CefStringList::from(<*mut sys::_cef_string_list_t>::from(list)).into_iter().collect(),
    None=>Vec::new(),
   };
   let fetch={
    let mut surface=self.shared.lock().unwrap();
    let page=surface.state.url.clone();
    surface.favicon.declare(&page,&urls)
   };
   let (Some(url),Some(browser))=(fetch,browser) else{return};
   let Some(host)=browser.host() else{return};
   // The page's own browser and request context fetch it (cookies, proxy); no extra client.
   let mut done=FaviconDone::new(self.shared.clone(),url.clone());
   host.download_image(Some(&CefString::from(url.as_str())),1,FAVICON_FETCH_PX,0,Some(&mut done));
  }
  fn on_title_change(&self,_browser:Option<&mut Browser>,title:Option<&CefString>){
   let Some(title)=title else{return};
   self.shared.lock().unwrap().state.observe_title(&title.to_string());
  }
  fn on_console_message(&self,_browser:Option<&mut Browser>,level:LogSeverity,message:Option<&CefString>,source:Option<&CefString>,line:i32)->i32{
   let Some(message)=message else{return 0};
   let text=message.to_string();
   if let Some(rest)=text.strip_prefix("NAUTAZ_PROBE:") {
    let Some((nonce,payload))=rest.split_once(':') else{return 0};
    let mut surface=self.shared.lock().unwrap();
    return i32::from(surface.probe.deliver(nonce,payload));
   }
   let level=if level==LogSeverity::ERROR{"error"}else if level==LogSeverity::WARNING{"warning"}else if level==LogSeverity::INFO{"info"}else if level==LogSeverity::VERBOSE{"verbose"}else if level==LogSeverity::FATAL{"fatal"}else{"log"};
   let mut surface=self.shared.lock().unwrap();
   let text=surface.state.secrets.scrub(&text);
   let source=source.map(|value|surface.state.secrets.scrub(&value.to_string()));
   surface.state.console.push(level,source.as_deref(),(line>=0).then_some(line),&text,monotonic_ms());
   0
  }
 }
}
wrap_life_span_handler! {
 struct LifeHandler {shared:Shared,}
 impl LifeSpanHandler {
  // F36: the native popup is always cancelled; `Engine::tick` applies the space policy.
  fn on_before_popup(&self,_browser:Option<&mut Browser>,_frame:Option<&mut cef::Frame>,_popup_id:i32,target_url:Option<&CefString>,target_frame_name:Option<&CefString>,target_disposition:WindowOpenDisposition,user_gesture:i32,_popup_features:Option<&PopupFeatures>,_window_info:Option<&mut WindowInfo>,_client:Option<&mut Option<Client>>,_settings:Option<&mut BrowserSettings>,_extra_info:Option<&mut Option<DictionaryValue>>,_no_javascript_access:Option<&mut i32>)->i32{
   let target_name=target_frame_name.map(|n|n.to_string()).filter(|n|!n.is_empty());
   self.shared.lock().unwrap().popups.push(PopupRequest{url:target_url.map(|u|u.to_string()).unwrap_or_default(),disposition:disposition_name(&target_disposition),target_name,user_gesture:user_gesture!=0});
   1
  }

  fn on_before_close(&self,_browser:Option<&mut Browser>){let mut s=self.shared.lock().unwrap();s.closed=true;s.state.phase=Phase::Closed;}
 }
}
wrap_request_handler! {
 struct NavigationPolicy {shared:Shared,}
 impl RequestHandler {
  fn resource_request_handler(&self,_browser:Option<&mut Browser>,frame:Option<&mut cef::Frame>,request:Option<&mut cef::Request>,is_navigation:i32,_is_download:i32,request_initiator:Option<&CefString>,_disable_default_handling:Option<&mut i32>)->Option<ResourceRequestHandler>{
   let request=request?;
   let record=ResourceRecord {
    id:request.identifier(),
    url:CefString::from(&request.url()).to_string(),
    method:CefString::from(&request.method()).to_string(),
    resource_type:cef_resource_type_name(request.resource_type()).to_string(),
    mime:None,
    status:None,
    error:None,
    initiator:request_initiator.map(|value|value.to_string()),
    started_at_ms:monotonic_ms(),
    duration_ms:None,
    received_bytes:None,
    cache_control:None,
    expires:None,
    age:None,
    redirects:Vec::new(),
    main_frame:frame.map(|frame|frame.is_main()!=0),
    x_robots_tag:None,
    is_navigation:is_navigation!=0,
    completed:false,
    route:None,
   };
   let mut record=record;
   let mut surface=self.shared.lock().unwrap();
   // Spec 027: while `state load` seeds localStorage only Nautaz answers (no network).
   let route=if surface.state_seed {Some(state::seed_route(&record.url))} else {
   // Spec 026: first matching `route` rule (raw URL; the event is redacted).
   network::route_request(&mut surface,&record.url,&record.method,&record.resource_type,record.is_navigation)};
   record.route=route.as_ref().map(network::route_mark);
   record.url=surface.state.secrets.scrub(&record.url);
   record.initiator=record.initiator.map(|value|surface.state.secrets.scrub(&value));
   surface.state.network.start(record.id,record.started_at_ms);
   surface.state.resources.start(record);
   drop(surface);
   Some(ResourcePolicy::new(self.shared.clone(),route.map(|decision|decision.action)))
  }
  // B7: the renderer died (crash, kill, OOM): reflect it instead of staying `loaded`.
  fn on_render_process_terminated(&self,_browser:Option<&mut Browser>,status:TerminationStatus,error_code:i32,_error_string:Option<&CefString>){
   let kind=if status==TerminationStatus::PROCESS_WAS_KILLED{"PROCESS_WAS_KILLED"}else if status==TerminationStatus::PROCESS_CRASHED{"PROCESS_CRASHED"}else if status==TerminationStatus::PROCESS_OOM{"PROCESS_OOM"}else if status==TerminationStatus::ABNORMAL_TERMINATION{"ABNORMAL_TERMINATION"}else{"TERMINATED"};
   let mut surface=self.shared.lock().unwrap();
   surface.probe.close_all();
   surface.state.observe_renderer_terminated(&format!("{kind} ({error_code})"));
   tracing::warn!(space=%surface.state.id,status=kind,code=error_code,"renderer process terminated");
  }
  fn on_before_browse(&self,browser:Option<&mut Browser>,frame:Option<&mut cef::Frame>,request:Option<&mut cef::Request>,_gesture:i32,redirect:i32)->i32 {
   let Some(r)=request else{return 1};let value=CefString::from(&r.url()).to_string();
   if value=="about:blank" {return 0}
   match url::Url::parse(&value){Ok(u) if ["http","https"].contains(&u.scheme())=>{},_=>return 1}
   // Spec 026: the space's permissions for this origin before any script runs.
   if let (Some(browser),Some(frame))=(browser,frame.as_deref()){network::permissions_for_navigation(&self.shared,browser,frame,&value);}
   if frame.map(|f|f.is_main()!=0).unwrap_or(false){
    let mut s=self.shared.lock().unwrap();
    if redirect!=0{s.state.observe_redirect(&value);}else{s.state.mark_navigation_requested();s.state.network.reset(monotonic_ms());}
   }
   0
  }
 }
}
wrap_resource_request_handler! {
 struct ResourcePolicy {shared:Shared,route:Option<nautaz_protocol::RouteAction>,}
 impl ResourceRequestHandler {
  fn on_before_resource_load(&self,_browser:Option<&mut Browser>,_frame:Option<&mut cef::Frame>,request:Option<&mut cef::Request>,_callback:Option<&mut Callback>)->ReturnValue{
   if let Some(request)=request{network::apply_continue_headers(&self.route,request);}
   ReturnValue::CONTINUE
  }
  // Spec 026: `fulfill`/`abort` rules answer with our own handler (no network).
  fn resource_handler(&self,_browser:Option<&mut Browser>,_frame:Option<&mut cef::Frame>,_request:Option<&mut cef::Request>)->Option<ResourceHandler>{network::route_resource_handler(&self.route)}
  fn on_resource_redirect(&self,_browser:Option<&mut Browser>,_frame:Option<&mut cef::Frame>,request:Option<&mut cef::Request>,response:Option<&mut Response>,new_url:Option<&mut CefString>){
   let Some(request)=request else{return};
   let id=request.identifier();
   let mut state=self.shared.lock().unwrap();
   state.state.network.start(id,monotonic_ms());
   if let Some(new_url)=new_url {
    let new_url=state.state.secrets.scrub(&new_url.to_string());
    state.state.resources.redirect(id,&new_url);
   }
   if let Some(response)=response {
    update_resource_response(&mut state.state.resources,id,response);
   }
  }
  fn on_resource_response(&self,_browser:Option<&mut Browser>,_frame:Option<&mut cef::Frame>,request:Option<&mut cef::Request>,response:Option<&mut Response>)->i32{
   let (Some(request),Some(response))=(request,response) else{return 0};
   let id=request.identifier();
   let mut state=self.shared.lock().unwrap();
   state.state.network.responded(id,monotonic_ms());
   update_resource_response(&mut state.state.resources,id,response);
   0
  }
  fn on_resource_load_complete(&self,_browser:Option<&mut Browser>,_frame:Option<&mut cef::Frame>,request:Option<&mut cef::Request>,response:Option<&mut Response>,status:UrlrequestStatus,received_content_length:i64){
   let Some(request)=request else{return};
   let id=request.identifier();
   let mut state=self.shared.lock().unwrap();
   if let Some(response)=response {
    update_resource_response(&mut state.state.resources,id,response);
   }
   let request_status=request_status_name(status);
   let error=(status!=UrlrequestStatus::SUCCESS).then(|| request_status.to_string());
   let received=(received_content_length>=0).then_some(received_content_length);
   state.state.network.finish(id,monotonic_ms());
   state.state.resources.complete_at(id,monotonic_ms(),received,error);
  }
 }
}

fn update_resource_response(buffer: &mut ResourceBuffer, id: u64, response: &Response) {
    let status = response.status();
    let mime = {
        let value = CefString::from(&response.mime_type()).to_string();
        (!value.is_empty()).then_some(value)
    };
    buffer.response(
        id,
        ResourceResponse {
            status: (status > 0).then_some(status),
            mime,
            cache_control: response_header(response, "cache-control"),
            expires: response_header(response, "expires"),
            age: response_header(response, "age"),
            error: response_error(response),
            x_robots_tag: response_header(response, "x-robots-tag"),
        },
    );
}

// F35: downloads never show the OS save dialog. `deny` (default) refuses them in
// `can_download`; `allow` writes them under the space's download directory with quotas
// and a sha256 on completion.
wrap_download_handler! {
 struct DownloadGate {shared:Shared,}
 impl DownloadHandler {
  fn can_download(&self,_browser:Option<&mut Browser>,url:Option<&CefString>,_method:Option<&CefString>)->i32{
   let mut s=self.shared.lock().unwrap();
   if s.state.policies.downloads==DownloadPolicy::Deny {
    let mut record=DownloadRecord::new(&url.map(|u|u.to_string()).unwrap_or_default());
    record.finish(DownloadState::Cancelled,Some(nautaz_protocol::REASON_POLICY_DENY));
    s.state.downloads.push(record);
    return 0;
   }
   1
  }
  fn on_before_download(&self,_browser:Option<&mut Browser>,item:Option<&mut DownloadItem>,suggested:Option<&CefString>,callback:Option<&mut BeforeDownloadCallback>)->i32{
   let (Some(item),Some(callback))=(item,callback) else{return 0};
   let suggested=suggested.map(|n|n.to_string()).filter(|n|!n.is_empty()).unwrap_or_else(||CefString::from(&item.suggested_file_name()).to_string());
   let Some(path)=begin_download(&self.shared,item,&suggested) else{return 0};
   // Lock released: `cont` may re-enter `on_download_updated` synchronously.
   callback.cont(Some(&CefString::from(path.to_string_lossy().as_ref())),0);
   1
  }
  fn on_download_updated(&self,_browser:Option<&mut Browser>,item:Option<&mut DownloadItem>,callback:Option<&mut DownloadItemCallback>){
   let Some(item)=item else{return};
   if update_download(&self.shared,item)==DownloadAction::Cancel && let Some(callback)=callback {
    callback.cancel();
   }
  }
 }
}

#[derive(Debug, PartialEq, Eq)]
enum DownloadAction {
    Continue,
    Cancel,
}

/// Register a download and pick its contained, collision-free path. `None` only when
/// no path can be prepared; CEF's default handling then cancels it.
fn begin_download(shared: &Shared, item: &DownloadItem, suggested: &str) -> Option<PathBuf> {
    let mut s = shared.lock().unwrap();
    let id = item.id();
    let mut record = DownloadRecord::new(&CefString::from(&item.url()).to_string());
    record.id = Some(id);
    let mime = CefString::from(&item.mime_type()).to_string();
    record.mime = (!mime.is_empty()).then_some(mime);
    record.total_bytes = u64::try_from(item.total_bytes()).ok().filter(|n| *n > 0);
    let name = sanitize_download_name(suggested);
    record.filename = Some(name.clone());
    let dir = s.downloads_dir.clone();
    if let Err(error) = create_private_dir(&dir) {
        record.finish(DownloadState::Failed, Some("DOWNLOAD_DIR_UNAVAILABLE"));
        tracing::warn!(dir = %dir.display(), error = %error, "download directory unavailable");
        s.state.downloads.push(record);
        return None;
    }
    let path = unique_download_path(&dir, &name, |candidate| {
        candidate.exists()
            || partial_path(candidate).exists()
            || s.state.downloads.reserved(candidate)
    });
    let Some(path) = path else {
        record.finish(DownloadState::Failed, Some("NAME_COLLISION"));
        s.state.downloads.push(record);
        return None;
    };
    // A refusal known up front (size/quota) is applied on the first update, after CEF
    // accepted the target path; `reason` on an in-progress record means "cancel now".
    if let Err(reason) = check_download(
        &s.state.policies,
        record.total_bytes,
        s.state.downloads.used_by_others(id),
    ) {
        record.reason = Some(reason.to_string());
    }
    record.path = Some(path.display().to_string());
    s.state.downloads.push(record);
    Some(path)
}

fn partial_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".crdownload");
    PathBuf::from(name)
}

fn remove_partial(path: Option<&str>) {
    if let Some(path) = path {
        let path = Path::new(path);
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(partial_path(path));
    }
}

fn sha256_file(path: &Path) -> std::io::Result<(u64, String)> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        total += read as u64;
        hasher.update(&buffer[..read]);
    }
    let hex = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok((total, hex))
}

/// Apply progress, limits and terminal states to a download record.
fn update_download(shared: &Shared, item: &DownloadItem) -> DownloadAction {
    let id = item.id();
    let mut s = shared.lock().unwrap();
    let policies = s.state.policies;
    let used_by_others = s.state.downloads.used_by_others(id);
    let Some(record) = s.state.downloads.get_mut(id) else {
        return DownloadAction::Continue;
    };
    if record.state != DownloadState::InProgress {
        if record.state == DownloadState::Cancelled {
            remove_partial(record.path.as_deref());
        }
        return DownloadAction::Continue;
    }
    record.received_bytes = u64::try_from(item.received_bytes()).unwrap_or(0);
    if let Ok(total) = u64::try_from(item.total_bytes())
        && total > 0
    {
        record.total_bytes = Some(total);
    }
    if item.is_complete() != 0 {
        let path = record.path.clone().unwrap_or_default();
        match sha256_file(Path::new(&path)) {
            Ok((bytes, sha)) => {
                if let Err(reason) = check_download(&policies, Some(bytes), used_by_others) {
                    record.received_bytes = bytes;
                    record.finish(DownloadState::Cancelled, Some(reason));
                    remove_partial(Some(&path));
                } else {
                    s.state.downloads.complete(id, bytes, sha);
                }
            }
            Err(error) => {
                tracing::warn!(error = %error, "download hash failed");
                record.finish(DownloadState::Failed, Some("HASH_FAILED"));
            }
        }
        return DownloadAction::Continue;
    }
    if item.is_canceled() != 0 {
        let reason = record.reason.clone().unwrap_or_else(|| "CANCELLED".into());
        record.finish(DownloadState::Cancelled, Some(&reason));
        remove_partial(record.path.as_deref());
        return DownloadAction::Continue;
    }
    if item.is_interrupted() != 0 {
        let reason = format!("INTERRUPTED_{}", item.interrupt_reason().get_raw());
        record.finish(DownloadState::Failed, Some(&reason));
        remove_partial(record.path.as_deref());
        return DownloadAction::Continue;
    }
    let refusal = record.reason.clone().or_else(|| {
        let bytes = record.total_bytes.unwrap_or(0).max(record.received_bytes);
        check_download(&policies, Some(bytes), used_by_others)
            .err()
            .map(str::to_string)
    });
    if let Some(reason) = refusal {
        record.finish(DownloadState::Cancelled, Some(&reason));
        return DownloadAction::Cancel;
    }
    DownloadAction::Continue
}
wrap_permission_handler! {
 struct PermissionPolicy {shared:Shared,}
 impl PermissionHandler {
  // Spec 026: camera/microphone only when the space granted them (`emulation permissions`).
  fn on_request_media_access_permission(&self,_browser:Option<&mut Browser>,_frame:Option<&mut cef::Frame>,_origin:Option<&CefString>,permissions:u32,callback:Option<&mut MediaAccessCallback>)->i32{if let Some(c)=callback{c.cont(network::media_access_mask(&self.shared,permissions));}1}
  fn on_show_permission_prompt(&self,_browser:Option<&mut Browser>,_id:u64,_origin:Option<&CefString>,_permissions:u32,callback:Option<&mut PermissionPromptCallback>)->i32{if let Some(c)=callback{c.cont(PermissionRequestResult::DENY);}1}
 }
}
// F35: the OS file picker is never shown. The chooser receives the files armed by the
// `upload` command (re-validated now) or is cancelled with a recorded reason.
wrap_dialog_handler! {
 struct FileChooserGate {shared:Shared,}
 impl DialogHandler {
  fn on_file_dialog(&self,_browser:Option<&mut Browser>,mode:FileDialogMode,_title:Option<&CefString>,_path:Option<&CefString>,_filters:Option<&mut CefStringList>,_extensions:Option<&mut CefStringList>,_descriptions:Option<&mut CefStringList>,callback:Option<&mut FileDialogCallback>)->i32{
   let files=choose_files(&self.shared,chooser_mode(&mode));
   if let Some(c)=callback{
    match files {
     Some(files)=>{let mut list=CefStringList::new();for f in &files{list.append(&f.to_string_lossy());}c.cont(Some(&mut list));}
     None=>c.cancel(),
    }
   }
   1
  }
 }
}

fn chooser_mode(mode: &FileDialogMode) -> ChooserMode {
    let raw = mode.get_raw();
    if raw == FileDialogMode::OPEN_MULTIPLE.get_raw() {
        ChooserMode::OpenMultiple
    } else if raw == FileDialogMode::OPEN_FOLDER.get_raw() {
        ChooserMode::OpenFolder
    } else if raw == FileDialogMode::SAVE.get_raw() {
        ChooserMode::Save
    } else {
        ChooserMode::Open
    }
}

/// Decide a file chooser and record the event. Armed files are consumed only when
/// they are provided.
fn choose_files(shared: &Shared, mode: ChooserMode) -> Option<Vec<PathBuf>> {
    let mut s = shared.lock().unwrap();
    let armed = s.state.upload_armed.clone();
    let decision = decide_file_chooser(mode, armed.as_ref().map(Vec::len))
        .map_err(str::to_string)
        .and_then(|()| {
            let inputs: Vec<String> = armed
                .iter()
                .flatten()
                .map(|p| p.display().to_string())
                .collect();
            resolve_upload_files(
                &s.uploads_root,
                &inputs,
                nautaz_runtime::artifact_dirs::upload_limits(),
            )
            .map_err(|error| error.code)
        });
    let (result, files, reason) = match decision {
        Ok(files) => {
            s.state.upload_armed = None;
            ("provided", Some(files), None)
        }
        Err(reason) => ("cancelled", None, Some(reason)),
    };
    s.state.file_chooser_events.push(FileChooserEvent {
        timestamp_ms: unix_time_ms(),
        mode: mode.as_str().to_string(),
        result: result.to_string(),
        files: files
            .iter()
            .flatten()
            .map(|p| p.display().to_string())
            .collect(),
        reason,
    });
    files
}
wrap_client! {
 struct PageClient {paint:RenderHandler,load:LoadHandler,display:DisplayHandler,life:LifeSpanHandler,shared:Shared,}
 impl Client {
  fn request_handler(&self)->Option<RequestHandler>{Some(NavigationPolicy::new(self.shared.clone()))}
  fn download_handler(&self)->Option<DownloadHandler>{Some(DownloadGate::new(self.shared.clone()))}
  fn permission_handler(&self)->Option<PermissionHandler>{Some(PermissionPolicy::new(self.shared.clone()))}
  fn dialog_handler(&self)->Option<DialogHandler>{Some(FileChooserGate::new(self.shared.clone()))}
  fn jsdialog_handler(&self)->Option<JsdialogHandler>{Some(JsDialogPolicy::new(self.shared.clone()))}

  fn render_handler(&self)->Option<RenderHandler>{Some(self.paint.clone())}
  fn load_handler(&self)->Option<LoadHandler>{Some(self.load.clone())}
  fn display_handler(&self)->Option<DisplayHandler>{Some(self.display.clone())}
  fn life_span_handler(&self)->Option<LifeSpanHandler>{Some(self.life.clone())}
  // Spec 051 (E01): uncaught exceptions forwarded by the renderer (`renderer_errors`).
  fn on_process_message_received(&self,_browser:Option<&mut Browser>,_frame:Option<&mut Frame>,_source:ProcessId,message:Option<&mut ProcessMessage>)->::std::os::raw::c_int{
   source_maps::receive_exception(&self.shared,message)
  }
 }
}
#[derive(Clone)]
struct Page {
    browser: Browser,
    /// The space's in-memory request context (spec 017: its cookie manager).
    context: RequestContext,
    shared: Shared,
}

/// B7: input that needs no probe (keys, wheel, raw mouse) still must not be "accepted" by a
/// dead renderer.
fn require_live_renderer(page: &Page) -> Result<(), CommandError> {
    match page.shared.lock().unwrap().state.renderer_crashed() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// B4: a value typed/filled into a sensitive field becomes a tracked secret of the space
/// before any key event is sent, so page echoes (console, URLs) are scrubbed by value.
fn remember_if_sensitive(page: &Page, target: &Value, text: &str) {
    if target.get("sensitive") == Some(&Value::Bool(true)) {
        page.shared.lock().unwrap().state.secrets.remember(text);
    }
}

fn perform_navigate(page: &Page, url: &str) -> Result<Value, CommandError> {
    page.shared
        .lock()
        .unwrap()
        .state
        .begin_navigation(url.to_string());
    page.browser
        .main_frame()
        .ok_or("Missing frame")?
        .load_url(Some(&url.into()));
    Ok(json!({"accepted":true,"requestedUrl":url}))
}

struct ClickOptions {
    button: MouseButton,
    click_count: u32,
    modifiers: KeyModifiers,
}

fn perform_click(
    page: &Page,
    x: Option<i32>,
    y: Option<i32>,
    reference: Option<&str>,
    revision: Option<u64>,
    options: ClickOptions,
) -> Result<Value, CommandError> {
    let ClickOptions {
        button,
        click_count,
        modifiers,
    } = options;
    let click_frame = match reference {
        Some(reference) if parse_reference(reference)?.0.is_some() => {
            Some(ref_target(page, reference, revision)?)
        }
        _ => None,
    };
    let (point_x, point_y, target, focus_before) = if let Some(reference) = reference {
        let (x, y, target, focus, _) = resolve_ref_point(page, reference, revision)?;
        (x, y, target, focus)
    } else {
        let (x, y) = x
            .zip(y)
            .ok_or_else(|| CommandError::invalid_argument("x and y are required"))?;
        {
            let s = page.shared.lock().unwrap();
            s.state.point(x, y)?;
        }
        let frame = page.browser.main_frame().ok_or("Missing frame")?;
        let body = CLICK_PROBE_BODY
            .replace("__X__", &x.to_string())
            .replace("__Y__", &y.to_string());
        let value = run_probe(&page.shared, &frame, &body, Duration::from_secs(2))?;
        let (target, focus_before) = parse_click_probe(&value)?;
        let Some(target) = target else {
            return Err(CommandError::no_target(x, y));
        };
        (x, y, target, focus_before)
    };
    {
        let s = page.shared.lock().unwrap();
        s.state.point(point_x, point_y)?;
    }
    let host = page.browser.host().ok_or("Missing host")?;
    glide_cursor(page, point_x, point_y);
    let event = mouse_event(point_x, point_y, modifiers);
    host.set_focus(1);
    host.send_mouse_move_event(Some(&event), 0);
    send_click_sequence(&host, &event, button, click_count);
    {
        let mut s = page.shared.lock().unwrap();
        s.state.cursor = Some((point_x, point_y));
        s.state.pointer = Some((point_x, point_y));
    }
    mark_input(
        page,
        nautaz_protocol::InputMark::Click {
            x: point_x,
            y: point_y,
            button,
            count: click_count,
        },
    );
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let focus_after = focus_after_in(&page.shared, click_frame.as_ref(), &frame);
    Ok(json!({
        "accepted":true,
        "point":{"x":point_x,"y":point_y},
        "button":button,
        "clickCount":click_count,
        "target":target,
        "focus":{"before":focus_before,"after":focus_after}
    }))
}

fn perform_type(
    page: &Page,
    text: &str,
    reference: Option<&str>,
    revision: Option<u64>,
) -> Result<Value, CommandError> {
    let host = page.browser.host().ok_or("Missing host")?;
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let (target, input_frame) = if let Some(reference) = reference {
        let (target, _, input_frame) = focus_ref(page, reference, revision)?;
        (target, Some(input_frame))
    } else {
        (require_editable_focus(&page.shared, &frame)?, None)
    };
    remember_if_sensitive(page, &target, text);
    mark_typing(page, &target, text);
    send_text(&host, text);
    let focus_after = focus_after_in(&page.shared, input_frame.as_ref(), &frame);
    Ok(json!({
        "accepted":true,
        "target":target.clone(),
        "focus":{"before":target,"after":focus_after}
    }))
}

fn perform_press(page: &Page, key: &str) -> Result<Value, CommandError> {
    let chord = KeyChord::parse(key)?;
    require_live_renderer(page)?;
    let host = page.browser.host().ok_or("Missing host")?;
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let focus_before = probe_focus(&page.shared, &frame, Duration::from_secs(1))
        .ok()
        .flatten();
    mark_caption(page, |_| nautaz_protocol::key_caption(key));
    send_chord(&host, chord);
    let focus_after = focus_after(&page.shared, &frame);
    Ok(json!({
        "accepted":true,
        "focus":{"before":focus_before,"after":focus_after}
    }))
}

fn perform_fill(
    page: &Page,
    text: &str,
    reference: Option<&str>,
    revision: Option<u64>,
) -> Result<Value, CommandError> {
    fill_into(page, text, reference, revision, false)
}

/// `fill`'s input path. `conceal` (spec 052: a value of a stored credential) shows the
/// recording caption as `•••` whatever the field is; the caller tracked the secrets.
fn fill_into(
    page: &Page,
    text: &str,
    reference: Option<&str>,
    revision: Option<u64>,
    conceal: bool,
) -> Result<Value, CommandError> {
    let host = page.browser.host().ok_or("Missing host")?;
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let (target, input_frame) = if let Some(reference) = reference {
        let (target, _, input_frame) = focus_ref(page, reference, revision)?;
        (target, Some(input_frame))
    } else {
        (require_editable_focus(&page.shared, &frame)?, None)
    };
    remember_if_sensitive(page, &target, text);
    if conceal {
        let mut caption = target.clone();
        caption["sensitive"] = json!(true);
        mark_typing(page, &caption, text);
    } else {
        mark_typing(page, &target, text);
    }
    select_all(&host);
    send_text(&host, text);
    let focus_after = focus_after_in(&page.shared, input_frame.as_ref(), &frame);
    Ok(json!({
        "accepted":true,
        "target":target.clone(),
        "focus":{"before":target,"after":focus_after}
    }))
}

fn perform_clear(
    page: &Page,
    reference: Option<&str>,
    revision: Option<u64>,
) -> Result<Value, CommandError> {
    let host = page.browser.host().ok_or("Missing host")?;
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let (target, input_frame) = if let Some(reference) = reference {
        let (target, _, input_frame) = focus_ref(page, reference, revision)?;
        (target, Some(input_frame))
    } else {
        (require_editable_focus(&page.shared, &frame)?, None)
    };
    mark_caption(page, nautaz_protocol::clear_caption);
    select_all(&host);
    backspace(&host);
    let focus_after = focus_after_in(&page.shared, input_frame.as_ref(), &frame);
    Ok(json!({
        "accepted":true,
        "target":target.clone(),
        "focus":{"before":target,"after":focus_after}
    }))
}

fn perform_select(
    page: &Page,
    reference: &str,
    revision: Option<u64>,
    value: Option<&str>,
    label: Option<&str>,
) -> Result<Value, CommandError> {
    check_ref(page, reference, revision)?;
    let target_frame = ref_target(page, reference, revision)?;
    let body = SELECT_REF_BODY
        .replace("__REF__", &target_frame.literal())
        .replace("__EXPECT__", &target_frame.expect())
        .replace("__VALUE__", &json_literal(&value.map(str::to_string)))
        .replace("__LABEL__", &json_literal(&label.map(str::to_string)))
        .replace("__REVISION__", "ensureRegistry().revision");
    let result = run_probe(
        &page.shared,
        &target_frame.frame,
        &body,
        Duration::from_secs(2),
    )?;
    if let Some(error) = probe_error(&result) {
        return Err(error);
    }
    let (mut target, mut focus) = parse_click_probe(&result)?;
    for node in [target.as_mut(), focus.as_mut()].into_iter().flatten() {
        target_frame.qualify(node);
    }
    Ok(json!({
        "accepted":true,
        "target":target,
        "focus":focus,
        "selectedValue":result["value"],
        "selectedLabel":result["label"],
        "revision":result["revision"]
    }))
}

fn perform_hover(
    page: &Page,
    x: Option<i32>,
    y: Option<i32>,
    reference: Option<&str>,
    revision: Option<u64>,
) -> Result<Value, CommandError> {
    let (point_x, point_y, target) = if let Some(reference) = reference {
        let (x, y, target, _, _) = resolve_ref_point(page, reference, revision)?;
        (x, y, Some(target))
    } else {
        let (x, y) = x
            .zip(y)
            .ok_or_else(|| CommandError::invalid_argument("x and y are required"))?;
        (x, y, None)
    };
    {
        let s = page.shared.lock().unwrap();
        s.state.point(point_x, point_y)?;
    }
    let host = page.browser.host().ok_or("Missing host")?;
    glide_cursor(page, point_x, point_y);
    host.send_mouse_move_event(
        Some(&mouse_event(point_x, point_y, KeyModifiers::default())),
        0,
    );
    note_pointer(page, point_x, point_y);
    Ok(json!({
        "accepted":true,
        "point":{"x":point_x,"y":point_y},
        "target":target
    }))
}

/// Spec 016: the window's agent cursor follows every pointer input (not only clicks).
fn note_pointer(page: &Page, x: i32, y: i32) {
    page.shared.lock().unwrap().state.pointer = Some((x, y));
}

/// Spec 019: while the space records with the cursor on, glide the drawn cursor to the
/// point before the input is sent (bounded, 180-400 ms), pumping CEF so the page keeps
/// painting. A no-op when not recording.
fn glide_cursor(page: &Page, x: i32, y: i32) {
    let wait = page.shared.lock().unwrap().recording.glide_to(x, y);
    let Some(wait) = wait else {
        return;
    };
    let started = Instant::now();
    while started.elapsed() < wait {
        crate::pump::wait_pump();
        crate::pump::pause(
            wait.saturating_sub(started.elapsed())
                .min(Duration::from_millis(10)),
        );
    }
}

/// Spec 019: one agent input for the recording overlay (no-op when not recording).
fn mark_input(page: &Page, mark: nautaz_protocol::InputMark) {
    page.shared.lock().unwrap().recording.note(mark);
}

/// Spec 019: caption of typed text. A sensitive target or a tracked secret is always
/// `•••`; without a known target only the count is shown.
fn mark_typing(page: &Page, target: &Value, text: &str) {
    let mut surface = page.shared.lock().unwrap();
    let Some(locale) = surface.recording.caption_locale() else {
        return;
    };
    let sensitive = target.get("sensitive") == Some(&Value::Bool(true));
    let secret = surface.state.secrets.scrub(text) != text;
    let reveal = nautaz_protocol::typed_reveal(target.is_object(), sensitive, secret);
    let text = nautaz_protocol::typing_caption(locale, text, reveal);
    surface
        .recording
        .note(nautaz_protocol::InputMark::Caption { text });
}

/// Spec 019: caption of a key chord or a field clear.
fn mark_caption(page: &Page, caption: impl FnOnce(nautaz_protocol::CaptionLocale) -> String) {
    let mut surface = page.shared.lock().unwrap();
    if let Some(locale) = surface.recording.caption_locale() {
        let text = caption(locale);
        surface
            .recording
            .note(nautaz_protocol::InputMark::Caption { text });
    }
}

fn perform_mouse_move(
    page: &Page,
    x: i32,
    y: i32,
    modifiers: KeyModifiers,
) -> Result<Value, CommandError> {
    {
        let s = page.shared.lock().unwrap();
        s.state.point(x, y)?;
    }
    let host = page.browser.host().ok_or("Missing host")?;
    glide_cursor(page, x, y);
    host.send_mouse_move_event(Some(&mouse_event(x, y, modifiers)), 0);
    note_pointer(page, x, y);
    Ok(json!({"accepted":true,"point":{"x":x,"y":y}}))
}

fn perform_wheel(
    page: &Page,
    x: i32,
    y: i32,
    delta_x: i32,
    delta_y: i32,
    modifiers: KeyModifiers,
) -> Result<Value, CommandError> {
    {
        let s = page.shared.lock().unwrap();
        s.state.point(x, y)?;
    }
    let host = page.browser.host().ok_or("Missing host")?;
    glide_cursor(page, x, y);
    host.send_mouse_wheel_event(Some(&mouse_event(x, y, modifiers)), delta_x, delta_y);
    note_pointer(page, x, y);
    mark_input(
        page,
        nautaz_protocol::InputMark::Wheel {
            x,
            y,
            dx: delta_x,
            dy: delta_y,
        },
    );
    Ok(json!({
        "accepted":true,
        "point":{"x":x,"y":y},
        "deltaX":delta_x,
        "deltaY":delta_y,
        "positiveDeltaY":"up"
    }))
}

fn resolve_drag_point(
    page: &Page,
    point: &DragPoint,
    revision: Option<u64>,
) -> Result<(i32, i32), CommandError> {
    if let Some(reference) = &point.reference {
        let (x, y, _, _, _) = resolve_ref_point(page, reference, revision)?;
        Ok((x, y))
    } else {
        point
            .x
            .zip(point.y)
            .ok_or_else(|| CommandError::invalid_argument("drag point requires x and y"))
    }
}

fn perform_drag(
    page: &Page,
    from: &DragPoint,
    to: &DragPoint,
    steps: u32,
    button: MouseButton,
    modifiers: KeyModifiers,
    revision: Option<u64>,
) -> Result<Value, CommandError> {
    let (from_x, from_y) = resolve_drag_point(page, from, revision)?;
    let (to_x, to_y) = resolve_drag_point(page, to, revision)?;
    {
        let s = page.shared.lock().unwrap();
        s.state.point(from_x, from_y)?;
        s.state.point(to_x, to_y)?;
    }
    let host = page.browser.host().ok_or("Missing host")?;
    let button = mouse_button_type(button);
    glide_cursor(page, from_x, from_y);
    host.set_focus(1);
    host.send_mouse_move_event(Some(&mouse_event(from_x, from_y, modifiers)), 0);
    host.send_mouse_click_event(Some(&mouse_event(from_x, from_y, modifiers)), button, 0, 1);
    let steps = steps.max(1);
    mark_input(
        page,
        nautaz_protocol::InputMark::Drag {
            from: (from_x, from_y),
            to: (to_x, to_y),
            duration_ms: u64::from(steps) * 25,
        },
    );
    for index in 1..=steps {
        let numerator = index as f64 / steps as f64;
        let x = (from_x as f64 + (to_x - from_x) as f64 * numerator).round() as i32;
        let y = (from_y as f64 + (to_y - from_y) as f64 * numerator).round() as i32;
        host.send_mouse_move_event(Some(&mouse_event(x, y, modifiers)), 0);
        note_pointer(page, x, y);
        crate::pump::wait_pump();
        crate::pump::pause(Duration::from_millis(25));
    }
    host.send_mouse_click_event(Some(&mouse_event(to_x, to_y, modifiers)), button, 1, 1);
    Ok(json!({
        "accepted":true,
        "from":{"x":from_x,"y":from_y},
        "to":{"x":to_x,"y":to_y},
        "steps":steps
    }))
}

fn cef_touch_event(signal: &TouchSignal) -> TouchEvent {
    TouchEvent {
        id: signal.id,
        x: signal.x,
        y: signal.y,
        radius_x: 4.0,
        radius_y: 4.0,
        rotation_angle: 0.0,
        pressure: if signal.phase == TouchPhase::Pressed || signal.phase == TouchPhase::Moved {
            1.0
        } else {
            0.0
        },
        type_: match signal.phase {
            TouchPhase::Pressed => TouchEventType::PRESSED,
            TouchPhase::Moved => TouchEventType::MOVED,
            TouchPhase::Released => TouchEventType::RELEASED,
            TouchPhase::Cancelled => TouchEventType::CANCELLED,
        },
        modifiers: 0,
        pointer_type: PointerType::TOUCH,
    }
}

/// Wait `ms` pumping the CEF loop so the renderer sees a timed gesture; `Err` on cancel.
fn pump_touch_wait(ms: u64, cancel: Option<&CancelContext>) -> Result<(), ()> {
    let started = Instant::now();
    let total = Duration::from_millis(ms);
    loop {
        if cancel.is_some_and(CancelContext::is_cancelled) {
            return Err(());
        }
        crate::pump::wait_pump();
        let elapsed = started.elapsed();
        if elapsed >= total {
            return Ok(());
        }
        crate::pump::pause((total - elapsed).min(Duration::from_millis(10)));
    }
}

/// F23: replay a touch plan. Ids are tracked; an interrupted gesture sends `cancelled` for
/// every point still down, so no touch is left pressed in the renderer.
fn play_touch_frames(
    host: &BrowserHost,
    frames: &[TouchFrame],
    cancel: Option<&CancelContext>,
) -> Result<usize, CommandError> {
    let mut tracker = TouchTracker::default();
    let mut sent = 0;
    for frame in frames {
        if frame.wait_ms > 0 && pump_touch_wait(frame.wait_ms, cancel).is_err() {
            let cancelled = tracker.cancel_all();
            let ids: Vec<i32> = cancelled.iter().map(|signal| signal.id).collect();
            for signal in &cancelled {
                host.send_touch_event(Some(&cef_touch_event(signal)));
            }
            let mut error = cancel
                .and_then(|context| context.check("touch", sent > 0).err())
                .unwrap_or_else(|| CommandError::new("CANCELLED", "operation cancelled"));
            if let Some(details) = error.details.as_mut().and_then(Value::as_object_mut) {
                details.insert("touchIdsCancelled".into(), json!(ids));
                details.insert("touchEventsSent".into(), json!(sent));
            }
            return Err(error);
        }
        for signal in &frame.signals {
            tracker.apply(signal)?;
            host.send_touch_event(Some(&cef_touch_event(signal)));
            sent += 1;
        }
    }
    crate::pump::wait_pump();
    Ok(sent)
}

/// Resolved start point, its target and the focus before input.
type TouchStart = ((i32, i32), Option<Value>, Option<Value>);

/// Target at a touch start point: by ref with the B1 hit-test (`TARGET_OBSCURED`,
/// `STALE_REFERENCE`) or by point like `click` (`NO_TARGET`).
fn touch_point_target(
    page: &Page,
    x: Option<i32>,
    y: Option<i32>,
    reference: Option<&str>,
    revision: Option<u64>,
) -> Result<TouchStart, CommandError> {
    if let Some(reference) = reference {
        let (x, y, target, focus, _) = resolve_ref_point(page, reference, revision)?;
        return Ok(((x, y), Some(target), focus));
    }
    let point = x
        .zip(y)
        .ok_or_else(|| CommandError::invalid_argument("x and y are required"))?;
    Ok((point, None, None))
}

/// Click probe at a point. Tap/longPress need an actionable target (`NO_TARGET`, like
/// `click`); a swipe or pinch may start on non-actionable content and reports `null`.
fn probe_point_target(
    page: &Page,
    (x, y): (i32, i32),
    require_target: bool,
) -> Result<(Option<Value>, Option<Value>), CommandError> {
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let body = CLICK_PROBE_BODY
        .replace("__X__", &x.to_string())
        .replace("__Y__", &y.to_string());
    let value = run_probe(&page.shared, &frame, &body, Duration::from_secs(2))?;
    let (target, focus) = parse_click_probe(&value)?;
    if require_target && target.is_none() {
        return Err(CommandError::no_target(x, y));
    }
    Ok((target, focus))
}

fn perform_touch(
    page: &Page,
    gesture: &TouchGesture,
    cancel: Option<&CancelContext>,
) -> Result<Value, CommandError> {
    require_live_renderer(page)?;
    let ref_frame = |reference: Option<&String>,
                     revision: Option<u64>|
     -> Result<Option<RefTarget>, CommandError> {
        match reference {
            Some(reference) if parse_reference(reference)?.0.is_some() => {
                Ok(Some(ref_target(page, reference, revision)?))
            }
            _ => Ok(None),
        }
    };
    let (resolved, start, mut target, mut focus_before, input_frame, mut geometry) = match gesture {
        TouchGesture::Tap {
            x,
            y,
            reference,
            revision,
        }
        | TouchGesture::LongPress {
            x,
            y,
            reference,
            revision,
            ..
        } => {
            let frame = ref_frame(reference.as_ref(), *revision)?;
            let (at, target, focus) =
                touch_point_target(page, *x, *y, reference.as_deref(), *revision)?;
            let resolved = match gesture {
                TouchGesture::LongPress { ms, .. } => ResolvedTouch::LongPress { at, ms: *ms },
                _ => ResolvedTouch::Tap { at },
            };
            let mut geometry = json!({"point":{"x":at.0,"y":at.1}});
            if let TouchGesture::LongPress { ms, .. } = gesture {
                geometry["holdMs"] = json!(ms);
            }
            (resolved, at, target, focus, frame, geometry)
        }
        TouchGesture::Swipe {
            from,
            to,
            duration_ms,
            steps,
            revision,
        } => {
            let frame = ref_frame(from.reference.as_ref(), *revision)?;
            let (start, target, focus) =
                touch_point_target(page, from.x, from.y, from.reference.as_deref(), *revision)?;
            let (end, _, _) =
                touch_point_target(page, to.x, to.y, to.reference.as_deref(), *revision)?;
            let resolved = ResolvedTouch::Swipe {
                from: start,
                to: end,
                duration_ms: *duration_ms,
                steps: *steps,
            };
            let geometry = json!({
                "from":{"x":start.0,"y":start.1},
                "to":{"x":end.0,"y":end.1},
                "durationMs":duration_ms,
                "steps":steps
            });
            (resolved, start, target, focus, frame, geometry)
        }
        TouchGesture::Pinch {
            x,
            y,
            start_distance,
            end_distance,
            duration_ms,
            steps,
        } => {
            let resolved = ResolvedTouch::Pinch {
                center: (*x, *y),
                start_distance: *start_distance,
                end_distance: *end_distance,
                duration_ms: *duration_ms,
                steps: *steps,
            };
            let geometry = json!({
                "center":{"x":x,"y":y},
                "startDistance":start_distance,
                "endDistance":end_distance,
                "durationMs":duration_ms,
                "steps":steps
            });
            (resolved, (*x, *y), None, None, None, geometry)
        }
    };
    let viewport = page.shared.lock().unwrap().state.viewport.clone();
    // Viewport bounds and the id sequence are checked before any probe or event.
    let frames = touch_frames(&resolved, &viewport)?;
    if target.is_none() {
        let require = matches!(
            gesture,
            TouchGesture::Tap { .. } | TouchGesture::LongPress { .. }
        );
        (target, focus_before) = probe_point_target(page, start, require)?;
    }
    let touch_ids: Vec<i32> = frames
        .first()
        .map(|frame| frame.signals.iter().map(|signal| signal.id).collect())
        .unwrap_or_default();
    let touch_emulation = page
        .shared
        .lock()
        .unwrap()
        .state
        .emulation
        .touch
        .unwrap_or(false);
    let host = page.browser.host().ok_or("Missing host")?;
    host.set_focus(1);
    mark_input(page, touch_mark(&resolved));
    let started = Instant::now();
    let sent = play_touch_frames(&host, &frames, cancel)?;
    let main = page.browser.main_frame().ok_or("Missing frame")?;
    let focus_after = focus_after_in(&page.shared, input_frame.as_ref(), &main);
    let object = geometry.as_object_mut().expect("geometry is an object");
    object.insert("accepted".into(), json!(true));
    object.insert("gesture".into(), json!(gesture.kind_name()));
    object.insert("pointerType".into(), json!("touch"));
    object.insert("delivery".into(), json!("cef-send-touch-event"));
    object.insert("mouseFallback".into(), json!(false));
    object.insert("touchIds".into(), json!(touch_ids));
    object.insert("events".into(), json!(sent));
    object.insert(
        "durationMs".into(),
        json!(started.elapsed().as_millis() as u64),
    );
    object.insert("touchEmulation".into(), json!(touch_emulation));
    object.insert("target".into(), target.take().unwrap_or(Value::Null));
    object.insert(
        "focus".into(),
        json!({"before":focus_before,"after":focus_after}),
    );
    Ok(geometry)
}

/// Spec 019: the recording mark of a resolved touch gesture.
fn touch_mark(resolved: &ResolvedTouch) -> nautaz_protocol::InputMark {
    use nautaz_protocol::{InputMark, TouchMarkKind};
    match resolved {
        ResolvedTouch::Tap { at } => InputMark::Touch {
            gesture: TouchMarkKind::Tap,
            x: at.0,
            y: at.1,
            to: None,
            duration_ms: 0,
        },
        ResolvedTouch::LongPress { at, ms } => InputMark::Touch {
            gesture: TouchMarkKind::LongPress,
            x: at.0,
            y: at.1,
            to: None,
            duration_ms: *ms,
        },
        ResolvedTouch::Swipe {
            from,
            to,
            duration_ms,
            ..
        } => InputMark::Touch {
            gesture: TouchMarkKind::Swipe,
            x: from.0,
            y: from.1,
            to: Some(*to),
            duration_ms: *duration_ms,
        },
        ResolvedTouch::Pinch {
            center,
            duration_ms,
            ..
        } => InputMark::Touch {
            gesture: TouchMarkKind::Pinch,
            x: center.0,
            y: center.1,
            to: None,
            duration_ms: *duration_ms,
        },
    }
}

fn scroll_metrics(result: &Value) -> Result<Value, CommandError> {
    let metrics = result
        .get("metrics")
        .cloned()
        .ok_or_else(|| CommandError::probe_failed("scroll probe missing metrics"))?;
    let mut value = json!({
        "accepted":true,
        "scrollX":metrics["scrollX"],
        "scrollY":metrics["scrollY"],
        "scrollWidth":metrics["scrollWidth"],
        "scrollHeight":metrics["scrollHeight"],
        "clientWidth":metrics["clientWidth"],
        "clientHeight":metrics["clientHeight"],
        "revision":result["revision"],
        "target":result.get("target").cloned().unwrap_or(Value::Null)
    });
    // scrollBy: which box moved (`window`, or `element` + `container` for app shells).
    if let (Some(scroller), Some(object)) = (result.get("scroller"), value.as_object_mut()) {
        object.insert("scroller".into(), scroller.clone());
        object.insert(
            "container".into(),
            result.get("container").cloned().unwrap_or(Value::Null),
        );
    }
    Ok(value)
}

fn perform_scroll_to(
    page: &Page,
    x: Option<i32>,
    y: Option<i32>,
    reference: Option<&str>,
    edge: Option<ScrollEdge>,
    revision: Option<u64>,
) -> Result<Value, CommandError> {
    let target_frame = match reference {
        Some(reference) => {
            check_ref(page, reference, revision)?;
            Some(ref_target(page, reference, revision)?)
        }
        None => None,
    };
    let body = SCROLL_TO_BODY
        .replace(
            "__X__",
            &x.map(|value| value.to_string())
                .unwrap_or_else(|| "null".into()),
        )
        .replace(
            "__Y__",
            &y.map(|value| value.to_string())
                .unwrap_or_else(|| "null".into()),
        )
        .replace(
            "__EDGE__",
            &edge
                .map(|edge| serde_json::to_string(&edge).unwrap())
                .unwrap_or_else(|| "null".into()),
        )
        .replace(
            "__REF__",
            &target_frame
                .as_ref()
                .map(RefTarget::literal)
                .unwrap_or_else(|| "null".into()),
        )
        .replace(
            "__EXPECT__",
            &target_frame
                .as_ref()
                .map(RefTarget::expect)
                .unwrap_or_else(|| "null".into()),
        );
    let frame = match &target_frame {
        Some(target) => target.frame.clone(),
        None => page.browser.main_frame().ok_or("Missing frame")?,
    };
    let mut result = run_probe(&page.shared, &frame, &body, Duration::from_secs(2))?;
    if let Some(error) = probe_error(&result) {
        return Err(error);
    }
    if let (Some(target), Some(node)) = (&target_frame, result.get_mut("target")) {
        target.qualify(node);
    }
    scroll_metrics(&result)
}

fn perform_scroll_by(page: &Page, dx: i32, dy: i32) -> Result<Value, CommandError> {
    let body = SCROLL_BY_BODY
        .replace("__DX__", &dx.to_string())
        .replace("__DY__", &dy.to_string());
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let result = run_probe(&page.shared, &frame, &body, Duration::from_secs(2))?;
    if let Some(error) = probe_error(&result) {
        return Err(error);
    }
    // Spec 019: scrollBy is shown like a wheel at the viewport center (Y down = deltaY < 0).
    let (cx, cy) = {
        let s = page.shared.lock().unwrap();
        (
            (s.state.viewport.width / 2) as i32,
            (s.state.viewport.height / 2) as i32,
        )
    };
    mark_input(
        page,
        nautaz_protocol::InputMark::Wheel {
            x: cx,
            y: cy,
            dx: -dx,
            dy: -dy,
        },
    );
    scroll_metrics(&result)
}

#[derive(Debug, Clone, Copy)]
struct CaptureMetrics {
    scroll_x: i32,
    scroll_y: i32,
    scroll_width: u32,
    scroll_height: u32,
    client_width: u32,
    client_height: u32,
}

fn metric_number(value: &Value, key: &str) -> Result<u64, CommandError> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| CommandError::probe_failed(format!("capture metrics missing {key}")))
}

fn metric_signed(value: &Value, key: &str) -> Result<i64, CommandError> {
    value
        .get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| CommandError::probe_failed(format!("capture rect missing {key}")))
}

fn parse_capture_metrics(value: &Value) -> Result<CaptureMetrics, CommandError> {
    Ok(CaptureMetrics {
        scroll_x: metric_number(value, "scrollX")? as i32,
        scroll_y: metric_number(value, "scrollY")? as i32,
        scroll_width: metric_number(value, "scrollWidth")?.min(u32::MAX as u64) as u32,
        scroll_height: metric_number(value, "scrollHeight")?.min(u32::MAX as u64) as u32,
        client_width: metric_number(value, "clientWidth")?.min(u32::MAX as u64) as u32,
        client_height: metric_number(value, "clientHeight")?.min(u32::MAX as u64) as u32,
    })
}

fn capture_metrics(page: &Page) -> Result<CaptureMetrics, CommandError> {
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let value = run_probe(
        &page.shared,
        &frame,
        CAPTURE_METRICS_BODY,
        Duration::from_secs(2),
    )?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    let metrics = value
        .get("metrics")
        .ok_or_else(|| CommandError::probe_failed("capture metrics missing object"))?;
    parse_capture_metrics(metrics)
}

fn scroll_capture_to(page: &Page, x: i32, y: i32) -> Result<CaptureMetrics, CommandError> {
    let value = perform_scroll_to(page, Some(x), Some(y), None, None, None)?;
    parse_capture_metrics(&value)
}

const FIRST_FRAME_TIMEOUT: Duration = Duration::from_millis(1500);

fn wait_capture_frame(page: &Page, baseline: u64, timeout: Duration) -> Result<u64, CommandError> {
    wait_for_fresh_frame(page, baseline, timeout, None)
        .map(|(generation, _)| generation)
        .map_err(|error| CommandError::new("CAPTURE_TIMEOUT", error.message))
}

/// E4: a new space can be `loaded` before its first OSR paint; wait for it, bounded.
fn wait_first_frame(page: &Page, timeout: Duration) {
    let started = Instant::now();
    while page.shared.lock().unwrap().frame.generation == 0 && started.elapsed() < timeout {
        crate::pump::wait_pump();
        crate::pump::pause(Duration::from_millis(10));
    }
}

fn capture_frame(
    page: &Page,
    min_generation: Option<u64>,
) -> Result<(CaptureImage, u64), CommandError> {
    wait_first_frame(page, FIRST_FRAME_TIMEOUT);
    let (width, height, generation, rgba) = {
        let s = page.shared.lock().unwrap();
        s.frame
            .require_generation(min_generation)
            .map_err(|error| {
                let code = if error.starts_with("NO_FRAME") {
                    "NO_FRAME"
                } else {
                    "STALE_FRAME"
                };
                CommandError::new(code, error)
            })?;
        (
            s.frame.width,
            s.frame.height,
            s.frame.generation,
            s.frame.rgba(),
        )
    };
    let image = CaptureImage::new(width, height, rgba)?;
    Ok((image, generation))
}

fn write_capture_png(image: &CaptureImage) -> Result<std::path::PathBuf, CommandError> {
    // Spec 019: the effective screenshots folder (flag > env > saved > artifacts base).
    let dir = nautaz_runtime::artifact_dirs::dir(nautaz_protocol::ArtifactKind::Screenshots);
    nautaz_runtime::retention::create_private_dir(&dir).map_err(|error| error.to_string())?;
    let path = dir.join(format!("{}.png", uuid::Uuid::new_v4()));
    write_png(image, &path)?;
    Ok(path)
}

/// `<evidence folder>/<session>`: one self-contained bundle per evidence session (spec 019:
/// the folder is configurable, by default `<artifacts>/evidence`).
fn evidence_dir(session: &str) -> PathBuf {
    nautaz_runtime::artifact_dirs::dir(nautaz_protocol::ArtifactKind::Evidence).join(session)
}

/// `NAUTAZ_ARTIFACTS`, `./artifacts` for Cargo `target/` builds, else the XDG data dir.
fn artifacts_dir() -> PathBuf {
    nautaz_runtime::retention::artifacts_dir()
}

/// Spec 016: the encoding runs off the UI thread when the command is a desktop task.
fn write_png(image: &CaptureImage, path: &Path) -> Result<(), CommandError> {
    nautaz_runtime::cooperative::offload(|| encode_png(image, path))
}

fn encode_png(image: &CaptureImage, path: &Path) -> Result<(), CommandError> {
    let file = std::fs::File::create(path).map_err(|error| error.to_string())?;
    let mut encoder = png::Encoder::new(file, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .map_err(|error| error.to_string())?
        .write_image_data(&image.rgba)
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn capture_scope(mode: CaptureMode) -> &'static str {
    match mode {
        CaptureMode::Viewport => "latest-painted-viewport",
        CaptureMode::FullPage => "full-page-stitched",
        CaptureMode::Element => "element-rect",
        CaptureMode::Clip => "latest-painted-viewport-clip",
    }
}

fn capture_response(
    path: &std::path::Path,
    image: &CaptureImage,
    mode: CaptureMode,
    frame_generation: u64,
    cursor_included: bool,
) -> Value {
    json!({
        "path": path,
        "width": image.width,
        "height": image.height,
        "mode": mode.as_str(),
        "format": "png",
        "frameGeneration": frame_generation,
        "cursorIncluded": cursor_included,
        "scope": capture_scope(mode)
    })
}

fn cursor_relative(
    cursor: Option<(i32, i32)>,
    image: &mut CaptureImage,
    offset_x: i32,
    offset_y: i32,
) -> bool {
    let Some((x, y)) = cursor else {
        return false;
    };
    image.overlay_cursor(x - offset_x, y - offset_y, theme::AGENT_CURSOR)
}

fn capture_viewport(
    page: &Page,
    cursor: bool,
    min_generation: Option<u64>,
) -> Result<Value, CommandError> {
    let (mut image, generation) = capture_frame(page, min_generation)?;
    let cursor_pos = page.shared.lock().unwrap().state.cursor;
    let cursor_included = cursor && cursor_relative(cursor_pos, &mut image, 0, 0);
    let path = write_capture_png(&image)?;
    Ok(capture_response(
        &path,
        &image,
        CaptureMode::Viewport,
        generation,
        cursor_included,
    ))
}

fn capture_clip(page: &Page, clip: &CaptureClip, cursor: bool) -> Result<Value, CommandError> {
    clip.validate()?;
    let (image, generation) = capture_frame(page, None)?;
    let mut cropped = image.crop(clip)?;
    let cursor_pos = page.shared.lock().unwrap().state.cursor;
    let cursor_included = cursor && cursor_relative(cursor_pos, &mut cropped, clip.x, clip.y);
    let path = write_capture_png(&cropped)?;
    let mut response = capture_response(
        &path,
        &cropped,
        CaptureMode::Clip,
        generation,
        cursor_included,
    );
    response["clip"] = json!({
        "x": clip.x,
        "y": clip.y,
        "width": clip.width,
        "height": clip.height
    });
    Ok(response)
}

/// F30 element capture without writing it: the cropped image of a top-level ref (scrolled
/// into view), its frame generation, viewport rect and the probe's revision.
struct ElementImage {
    image: CaptureImage,
    generation: u64,
    rect: CaptureClip,
    revision: Value,
}

fn element_image(
    page: &Page,
    reference: &str,
    revision: Option<u64>,
) -> Result<ElementImage, CommandError> {
    require_top_level_ref(reference, "screenshot element")?;
    check_ref(page, reference, revision)?;
    let before = capture_metrics(page)?;
    let baseline = page.shared.lock().unwrap().frame.generation;
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let body = CAPTURE_ELEMENT_BODY
        .replace("__REF__", &serde_json::to_string(reference).unwrap())
        .replace(
            "__EXPECT__",
            &ref_check(reference, revision, None)?.js_literal(),
        );
    let value = run_probe(&page.shared, &frame, &body, Duration::from_secs(3))?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    let rect = value
        .get("rect")
        .ok_or_else(|| CommandError::probe_failed("element capture missing rect"))?;
    let metrics_value = value
        .get("metrics")
        .ok_or_else(|| CommandError::probe_failed("element capture missing metrics"))?;
    let metrics = parse_capture_metrics(metrics_value)?;
    if metrics.scroll_x != before.scroll_x || metrics.scroll_y != before.scroll_y || baseline == 0 {
        wait_capture_frame(page, baseline, Duration::from_secs(2))?;
    }
    let x = metric_signed(rect, "x")?.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    let y = metric_signed(rect, "y")?.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    let width = metric_number(rect, "width")?.min(u32::MAX as u64) as u32;
    let height = metric_number(rect, "height")?.min(u32::MAX as u64) as u32;
    if width == 0 || height == 0 {
        return Err(CommandError::new(
            "CAPTURE_ELEMENT_EMPTY",
            format!("Element {reference} has an empty capture rect {width}x{height}"),
        ));
    }
    validate_capture_size(width, height)?;
    let (image, generation) = capture_frame(page, None)?;
    if x < 0
        || y < 0
        || x as u64 + width as u64 > image.width as u64
        || y as u64 + height as u64 > image.height as u64
    {
        return Err(CommandError::new(
            "CAPTURE_ELEMENT_CLIPPED",
            format!(
                "Element {reference} rect {width}x{height} at ({x}, {y}) does not fit the {}x{} viewport; scroll it into view or use fullPage",
                image.width, image.height
            ),
        ));
    }
    let rect = CaptureClip {
        x,
        y,
        width,
        height,
    };
    let image = image.crop(&rect)?;
    Ok(ElementImage {
        image,
        generation,
        rect,
        revision: value.get("revision").cloned().unwrap_or(Value::Null),
    })
}

fn capture_element(
    page: &Page,
    reference: &str,
    revision: Option<u64>,
    cursor: bool,
) -> Result<Value, CommandError> {
    let ElementImage {
        image: mut cropped,
        generation,
        rect,
        revision,
    } = element_image(page, reference, revision)?;
    let (x, y, width, height) = (rect.x, rect.y, rect.width, rect.height);
    let cursor_pos = page.shared.lock().unwrap().state.cursor;
    let cursor_included = cursor && cursor_relative(cursor_pos, &mut cropped, x, y);
    let path = write_capture_png(&cropped)?;
    let mut response = capture_response(
        &path,
        &cropped,
        CaptureMode::Element,
        generation,
        cursor_included,
    );
    response["ref"] = json!(reference);
    response["revision"] = revision;
    response["rect"] = json!({"x":x,"y":y,"width":width,"height":height});
    Ok(response)
}

fn capture_full_page_inner(
    page: &Page,
    cursor: bool,
    original: CaptureMetrics,
) -> Result<(CaptureImage, u64, usize, bool), CommandError> {
    let document_width = original.scroll_width.max(original.client_width);
    let document_height = original.scroll_height.max(original.client_height);
    validate_capture_size(document_width, document_height)?;
    let started = Instant::now();
    let mut current = original;
    let mut tiles = Vec::new();
    let mut frame_height = 0;
    let mut last_generation = 0;
    let mut target_y = 0u32;
    while target_y < document_height {
        let mut target_x = 0u32;
        while target_x < document_width {
            if started.elapsed() > Duration::from_secs(20) {
                return Err(CommandError::new(
                    "CAPTURE_TIMEOUT",
                    "fullPage capture exceeded the 20 s tile budget",
                ));
            }
            let baseline = page.shared.lock().unwrap().frame.generation;
            let after = scroll_capture_to(page, target_x as i32, target_y as i32)?;
            let moved = after.scroll_x != current.scroll_x || after.scroll_y != current.scroll_y;
            if moved || baseline == 0 {
                let _ = wait_capture_frame(page, baseline, Duration::from_secs(2))?;
            }
            let (image, generation) = capture_frame(page, None)?;
            last_generation = generation;
            frame_height = image.height;
            let origin_x = after.scroll_x.max(0) as u32;
            let origin_y = after.scroll_y.max(0) as u32;
            let width = image.width.min(document_width.saturating_sub(origin_x));
            let height = image.height.min(document_height.saturating_sub(origin_y));
            if width == 0 || height == 0 {
                break;
            }
            let tile = image.crop(&CaptureClip {
                x: 0,
                y: 0,
                width,
                height,
            })?;
            tiles.push(CaptureTile {
                x: origin_x,
                y: origin_y,
                image: tile,
            });
            current = after;
            if origin_x.saturating_add(image.width) >= document_width {
                break;
            }
            target_x = origin_x.saturating_add(image.width);
        }
        let next_y = current.scroll_y.max(0) as u32 + frame_height;
        if next_y >= document_height || frame_height == 0 {
            break;
        }
        target_y = next_y;
    }
    if tiles.is_empty() {
        return Err(CommandError::invalid_capture_image(
            "fullPage capture produced no tiles",
        ));
    }
    let mut image = stitch_capture(document_width, document_height, &tiles)?;
    let mut cursor_included = false;
    if cursor {
        let cursor_pos = page.shared.lock().unwrap().state.cursor;
        if let Some((x, y)) = cursor_pos {
            cursor_included = image.overlay_cursor(x, original.scroll_y + y, theme::AGENT_CURSOR);
        }
    }
    Ok((image, last_generation, tiles.len(), cursor_included))
}

fn capture_full_page(page: &Page, cursor: bool) -> Result<Value, CommandError> {
    let original = capture_metrics(page)?;
    let result = capture_full_page_inner(page, cursor, original);
    let restored = scroll_capture_to(page, original.scroll_x, original.scroll_y)
        .map(|metrics| {
            metrics.scroll_x == original.scroll_x && metrics.scroll_y == original.scroll_y
        })
        .unwrap_or(false);
    match result {
        Ok((image, generation, tile_count, cursor_included)) => {
            let path = write_capture_png(&image)?;
            let mut response = capture_response(
                &path,
                &image,
                CaptureMode::FullPage,
                generation,
                cursor_included,
            );
            response["scrollRestored"] = json!(restored);
            response["truncated"] = json!(false);
            response["tileCount"] = json!(tile_count);
            Ok(response)
        }
        Err(error) => Err(error),
    }
}

fn take_screenshot(
    page: &Page,
    mode: CaptureMode,
    reference: Option<&str>,
    revision: Option<u64>,
    clip: Option<&CaptureClip>,
    cursor: bool,
    min_generation: Option<u64>,
) -> Result<Value, CommandError> {
    match mode {
        CaptureMode::Viewport => capture_viewport(page, cursor, min_generation),
        CaptureMode::Clip => {
            let clip = clip.ok_or_else(|| CommandError::invalid_argument("clip is required"))?;
            capture_clip(page, clip, cursor)
        }
        CaptureMode::Element => {
            let reference =
                reference.ok_or_else(|| CommandError::invalid_argument("ref is required"))?;
            capture_element(page, reference, revision, cursor)
        }
        CaptureMode::FullPage => capture_full_page(page, cursor),
    }
}

/// Spec 008: result slot filled by `PdfPrintCallback` on the UI thread.
type PdfDone = Arc<Mutex<Option<bool>>>;

/// Spec 012: Chromium's real SSL status of the visible navigation entry, tied to its URL.
fn ssl_facts(browser: &Browser) -> Option<nautaz_protocol::SslFacts> {
    let entry = browser.host()?.visible_navigation_entry()?;
    let url = CefString::from(&entry.url()).to_string();
    let Some(ssl) = entry.sslstatus() else {
        return Some(nautaz_protocol::SslFacts {
            url,
            secure: false,
            cert_status: 0,
            content_status: 0,
        });
    };
    // CEF bitflag enums are `i32` on windows-msvc and `u32` elsewhere.
    #[allow(clippy::unnecessary_cast)]
    let (cert_status, content_status) = (
        ssl.cert_status().get_raw() as u32,
        ssl.content_status().get_raw() as u32,
    );
    Some(nautaz_protocol::SslFacts {
        url,
        secure: ssl.is_secure_connection() != 0,
        cert_status,
        content_status,
    })
}

/// Spec 012: largest side requested from `download_image` (the UI draws 16–20 px icons).
const FAVICON_FETCH_PX: u32 = 64;

wrap_download_image_callback! {
    struct FaviconDone {
        shared: Shared,
        url: String,
    }
    impl DownloadImageCallback {
        fn on_download_image_finished(
            &self,
            _image_url: Option<&CefString>,
            _http_status_code: ::std::os::raw::c_int,
            image: Option<&mut Image>,
        ) {
            let decoded = image.and_then(|image| decode_favicon(image));
            self.shared.lock().unwrap().favicon.complete(&self.url, decoded);
        }
    }
}

/// RGBA (not premultiplied) of the 1x representation of a downloaded favicon.
fn decode_favicon(image: &Image) -> Option<nautaz_protocol::FaviconImage> {
    if image.is_empty() != 0 {
        return None;
    }
    let (mut width, mut height) = (0, 0);
    let bitmap = image.as_bitmap(
        1.0,
        ColorType::RGBA_8888,
        AlphaType::POSTMULTIPLIED,
        Some(&mut width),
        Some(&mut height),
    )?;
    let mut bytes = vec![0u8; bitmap.size()];
    let read = bitmap.data(Some(&mut bytes), 0);
    bytes.truncate(read);
    nautaz_protocol::FaviconImage::new(
        u32::try_from(width).ok()?,
        u32::try_from(height).ok()?,
        bytes,
    )
}

wrap_pdf_print_callback! {
    struct PdfPrintDone {
        done: PdfDone,
    }
    impl PdfPrintCallback {
        fn on_pdf_print_finished(&self, _path: Option<&CefString>, ok: ::std::os::raw::c_int) {
            *self.done.lock().unwrap() = Some(ok != 0);
        }
    }
}

fn pdf_print_settings(layout: &PdfLayout) -> PdfPrintSettings {
    let flag = |value: bool| i32::from(value);
    let mut settings = PdfPrintSettings {
        landscape: flag(layout.landscape),
        print_background: flag(layout.print_background),
        scale: layout.scale,
        paper_width: layout.paper_width,
        paper_height: layout.paper_height,
        prefer_css_page_size: flag(layout.prefer_css_page_size),
        display_header_footer: flag(layout.header_footer),
        generate_tagged_pdf: flag(layout.tagged),
        generate_document_outline: flag(layout.outline),
        page_ranges: CefString::from(layout.page_ranges.as_str()),
        ..Default::default()
    };
    settings.margin_type = match layout.margins.kind {
        PdfMarginKind::Default => PdfPrintMarginType::DEFAULT,
        PdfMarginKind::None => PdfPrintMarginType::NONE,
        PdfMarginKind::Custom => {
            let inches = layout.margins.inches;
            settings.margin_top = inches.top;
            settings.margin_right = inches.right;
            settings.margin_bottom = inches.bottom;
            settings.margin_left = inches.left;
            PdfPrintMarginType::CUSTOM
        }
    };
    settings
}

/// Spec 008: print the whole document through `BrowserHost::PrintToPDF` (Chromium's print
/// pipeline: `@media print` and `@page` apply). `media:"screen"` emulates screen media for
/// the print only and restores the space emulation afterwards.
fn take_pdf(
    page: &Page,
    host: &BrowserHost,
    query: &PdfQuery,
    cancel: &CancelContext,
) -> Result<Value, CommandError> {
    let layout = query.layout()?;
    {
        let surface = page.shared.lock().unwrap();
        if let Some(error) = surface.state.renderer_crashed() {
            return Err(error);
        }
        if let Some(dialog) = &surface.state.dialog {
            return Err(CommandError::dialog_open(&dialog.kind));
        }
    }
    let dir = nautaz_runtime::artifact_dirs::dir(nautaz_protocol::ArtifactKind::Pdf);
    nautaz_runtime::retention::create_private_dir(&dir).map_err(|error| {
        CommandError::new(
            "PDF_FAILED",
            format!("cannot create {}: {error}", dir.display()),
        )
    })?;
    let dir = std::path::absolute(&dir).unwrap_or(dir);
    let path = dir.join(format!("{}.pdf", uuid::Uuid::new_v4()));
    let emulation = page.shared.lock().unwrap().state.emulation.clone();
    if layout.media == PdfMedia::Screen {
        set_emulated_media(host, "screen", &emulation)?;
        settle_devtools();
    }
    let outcome = print_pdf_and_wait(page, host, &path, &layout, cancel);
    if layout.media == PdfMedia::Screen {
        // Always restore, even after a failure: the space keeps its own emulation.
        let restored = set_emulated_media(host, "", &emulation);
        settle_devtools();
        if outcome.is_ok() {
            restored?;
        }
    }
    if let Err(error) = outcome {
        let _ = std::fs::remove_file(&path);
        return Err(error);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    let bytes = std::fs::read(&path).map_err(|error| {
        CommandError::new("PDF_FAILED", format!("PDF was not written: {error}"))
    })?;
    if !bytes.starts_with(b"%PDF-") {
        let _ = std::fs::remove_file(&path);
        return Err(CommandError::new(
            "PDF_FAILED",
            "print pipeline produced a file that is not a PDF",
        ));
    }
    let sha256 = {
        use sha2::{Digest, Sha256};
        Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let (url, title) = {
        let surface = page.shared.lock().unwrap();
        (
            redact_display_url(&surface.state.url),
            surface.state.title.clone(),
        )
    };
    let path_text = path.display().to_string();
    Ok(build_pdf_result(
        &layout,
        &PdfOutput {
            path: &path_text,
            bytes: bytes.len() as u64,
            sha256: &sha256,
            pages: count_pdf_pages(&bytes),
            url: &url,
            title: &title,
        },
    ))
}

/// Start the print and pump the UI loop until the callback, a crash, a dialog, a cancel or
/// `PDF_TIMEOUT`. The callback arrives on this (UI) thread through `do_message_loop_work`.
fn print_pdf_and_wait(
    page: &Page,
    host: &BrowserHost,
    path: &Path,
    layout: &PdfLayout,
    cancel: &CancelContext,
) -> Result<(), CommandError> {
    let done: PdfDone = Arc::new(Mutex::new(None));
    let mut callback = PdfPrintDone::new(done.clone());
    let settings = pdf_print_settings(layout);
    let target = CefString::from(path.display().to_string().as_str());
    host.print_to_pdf(Some(&target), Some(&settings), Some(&mut callback));
    let started = Instant::now();
    let timeout = Duration::from_millis(PDF_TIMEOUT_MS);
    loop {
        crate::pump::wait_pump();
        if let Some(ok) = *done.lock().unwrap() {
            return if ok {
                Ok(())
            } else {
                Err(CommandError::new(
                    "PDF_FAILED",
                    "Chromium reported a print failure (for example a pageRanges beyond the last page)",
                ))
            };
        }
        {
            let surface = page.shared.lock().unwrap();
            if let Some(error) = surface.state.renderer_crashed() {
                return Err(error);
            }
            if let Some(dialog) = &surface.state.dialog {
                return Err(CommandError::dialog_open(&dialog.kind));
            }
        }
        cancel.check("pdf", false)?;
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            return Err(CommandError::new(
                "PDF_TIMEOUT",
                format!("PDF print did not finish within {PDF_TIMEOUT_MS} ms"),
            )
            .with_details(
                json!({"elapsedMs": elapsed.as_millis() as u64, "timeoutMs": PDF_TIMEOUT_MS}),
            ));
        }
        crate::pump::pause(Duration::from_millis(5));
    }
}

/// `Emulation.setEmulatedMedia` with a media type ("" = no override) that keeps the space's
/// emulated media features (`colorScheme`, `reducedMotion`).
fn set_emulated_media(
    host: &BrowserHost,
    media: &str,
    state: &EmulationState,
) -> Result<(), CommandError> {
    let mut features = media_features(state)?;
    let params = devtools_dict()?;
    set_string(&params, "media", media);
    params.set_list(Some(&CefString::from("features")), Some(&mut features));
    devtools_execute(host, "Emulation.setEmulatedMedia", Some(params))
}

fn media_features(state: &EmulationState) -> Result<ListValue, CommandError> {
    let features = list_value_create().ok_or_else(|| {
        CommandError::new(
            "UNSUPPORTED_EMULATION",
            "CEF could not create media features",
        )
    })?;
    // Spec 043 R05: always the complete list (DevTools replaces it on every call).
    for (index, (name, value)) in nautaz_protocol::emulated_media_features(state)
        .into_iter()
        .enumerate()
    {
        let mut feature = devtools_dict()?;
        set_string(&feature, "name", name);
        set_string(&feature, "value", &value);
        features.set_dictionary(index, Some(&mut feature));
    }
    Ok(features)
}

/// Spec 043 R05: the vision-deficiency paint filter (`none` removes it).
fn set_vision_deficiency(host: &BrowserHost, value: Option<&str>) -> Result<(), CommandError> {
    let params = devtools_dict()?;
    set_string(&params, "type", value.unwrap_or("none"));
    devtools_execute(host, "Emulation.setEmulatedVisionDeficiency", Some(params))
}

/// Spec 008: list `pdf` in `capabilities.commands` and describe it in `capabilities.pdf`.
impl Engine {
    /// Spec 011: the `memory` command and `capabilities.memory`.
    fn with_memory_capabilities(&self, mut capabilities: Value) -> Value {
        if let Some(commands) = capabilities["commands"].as_array_mut() {
            commands.push(json!("memory"));
            // Spec 051: insights and heap snapshots.
            commands.push(json!("insights"));
            commands.push(json!("heap"));
            // Spec 052 (C04/C08): the vault's names and signing in by name.
            commands.push(json!("credentials"));
            commands.push(json!("login"));
        }
        capabilities["credentials"] = nautaz_protocol::credentials_capability();
        capabilities["insights"] = nautaz_protocol::insights_capability();
        capabilities["heap"] = nautaz_protocol::heap_capability();
        capabilities["console"] = json!({
            "stacks": "uncaught exceptions and unhandled rejections, captured in the renderer (no DevTools domain enabled)",
            "maxStackFrames": nautaz_protocol::MAX_STACK_FRAMES,
            "sourceMaps": {
                "sources": ["inline", "sameOrigin", "localDir"],
                "localDir": "console {sourceMaps:{dir}}",
                "maxBytes": nautaz_protocol::MAX_SOURCE_MAP_BYTES,
                "unresolved": ["notFound", "tooLarge", "crossOrigin", "invalid", "unmapped"],
                "originalSourcesFetched": false,
            },
        });
        capabilities["memory"] = self.memory.capability();
        capabilities
    }
}

fn with_pdf_capabilities(mut capabilities: Value) -> Value {
    if let Some(commands) = capabilities["commands"].as_array_mut() {
        commands.push(json!("pdf"));
    }
    // Spec 043 R05: review simulations (media features and the vision filter).
    if let Some(supported) = capabilities["emulation"]["supported"].as_array_mut() {
        for field in [
            "forcedColors",
            "contrast",
            "reducedTransparency",
            "visionDeficiency",
        ] {
            supported.push(json!(field));
        }
    }
    capabilities["emulation"]["simulations"] = nautaz_protocol::simulations_capability();
    capabilities["pdf"] = pdf_capability();
    capabilities
}

fn devtools_dict() -> Result<DictionaryValue, CommandError> {
    dictionary_value_create().ok_or_else(|| {
        CommandError::new(
            "UNSUPPORTED_EMULATION",
            "CEF could not create a DevTools dictionary",
        )
    })
}

fn set_string(dict: &DictionaryValue, key: &str, value: &str) {
    let _ = dict.set_string(Some(&CefString::from(key)), Some(&CefString::from(value)));
}

fn settle_devtools() {
    // ExecuteDevToolsMethod is asynchronous. Pump the UI loop briefly so a following
    // navigate sees the override instead of racing the DevTools agent.
    for _ in 0..5 {
        crate::pump::wait_pump();
        crate::pump::pause(Duration::from_millis(20));
    }
}

fn devtools_execute(
    host: &BrowserHost,
    method: &str,
    mut params: Option<DictionaryValue>,
) -> Result<(), CommandError> {
    let method = CefString::from(method);
    let id = host.execute_dev_tools_method(0, Some(&method), params.as_mut());
    if id == 0 {
        Err(CommandError::new(
            "UNSUPPORTED_EMULATION",
            format!("DevTools method {method} was rejected"),
        ))
    } else {
        Ok(())
    }
}

fn set_accept_language_header(host: &BrowserHost, language: &str) -> Result<(), CommandError> {
    let mut headers = devtools_dict()?;
    set_string(&headers, "Accept-Language", language);
    let params = devtools_dict()?;
    params.set_dictionary(Some(&CefString::from("headers")), Some(&mut headers));
    devtools_execute(host, "Network.setExtraHTTPHeaders", Some(params))
}

fn set_locale(host: &BrowserHost, locale: &str) -> Result<(), CommandError> {
    let params = devtools_dict()?;
    set_string(&params, "locale", locale);
    devtools_execute(host, "Emulation.setLocaleOverride", Some(params))
}

/// Media features of the whole (merged) space state: a later patch keeps earlier ones.
fn set_media(host: &BrowserHost, state: &EmulationState) -> Result<(), CommandError> {
    let mut features = media_features(state)?;
    let params = devtools_dict()?;
    params.set_list(Some(&CefString::from("features")), Some(&mut features));
    devtools_execute(host, "Emulation.setEmulatedMedia", Some(params))
}

fn set_touch(host: &BrowserHost, enabled: bool) -> Result<(), CommandError> {
    let params = devtools_dict()?;
    params.set_bool(Some(&CefString::from("enabled")), i32::from(enabled));
    if enabled {
        params.set_int(Some(&CefString::from("maxTouchPoints")), 5);
    }
    devtools_execute(host, "Emulation.setTouchEmulationEnabled", Some(params))
}

fn set_metrics(host: &BrowserHost, viewport: Viewport, dpr: f64) -> Result<(), CommandError> {
    let params = devtools_dict()?;
    params.set_int(Some(&CefString::from("width")), viewport.width as i32);
    params.set_int(Some(&CefString::from("height")), viewport.height as i32);
    params.set_double(Some(&CefString::from("deviceScaleFactor")), dpr);
    params.set_bool(Some(&CefString::from("mobile")), 0);
    devtools_execute(host, "Emulation.setDeviceMetricsOverride", Some(params))
}

/// Resizes a space's view. An emulated DPR is a DevTools device-metrics override that pins the
/// width and height it was set with, so it is re-applied with the new size; otherwise the page
/// would keep laying out at the old viewport.
fn resize_page(page: &Page, viewport: Viewport) -> Result<(), CommandError> {
    let dpr = {
        let mut shared = page.shared.lock().unwrap();
        shared.state.viewport = viewport.clone();
        shared.state.emulation.dpr
    };
    let Some(host) = page.browser.host() else {
        return Ok(());
    };
    if let Some(dpr) = dpr {
        set_metrics(&host, viewport, dpr)?;
    }
    host.was_resized();
    Ok(())
}

fn apply_emulation(
    host: &BrowserHost,
    state: &EmulationState,
    viewport: Viewport,
) -> Result<(), CommandError> {
    if let Some(user_agent) = state.user_agent.as_deref() {
        let params = devtools_dict()?;
        set_string(&params, "userAgent", user_agent);
        if let Some(language) = state.accept_language.as_deref() {
            set_string(&params, "acceptLanguage", language);
        }
        devtools_execute(host, "Emulation.setUserAgentOverride", Some(params))?;
    }
    if let Some(language) = state.accept_language.as_deref()
        && state.user_agent.is_none()
    {
        set_accept_language_header(host, language)?;
        let locale = language.split(',').next().unwrap_or(language);
        set_locale(host, locale.split(';').next().unwrap_or(locale))?;
    }
    if let Some(timezone) = state.timezone.as_deref() {
        let params = devtools_dict()?;
        set_string(&params, "timezoneId", timezone);
        devtools_execute(host, "Emulation.setTimezoneOverride", Some(params))?;
    }
    if let Some(touch) = state.touch {
        set_touch(host, touch)?;
    }
    if let Some(dpr) = state.dpr {
        set_metrics(host, viewport, dpr)?;
    }
    Ok(())
}

fn reset_emulation(host: &BrowserHost) -> Result<(), CommandError> {
    devtools_execute(host, "Emulation.clearDeviceMetricsOverride", None)?;
    let ua = devtools_dict()?;
    set_string(&ua, "userAgent", "");
    devtools_execute(host, "Emulation.setUserAgentOverride", Some(ua))?;
    let locale = devtools_dict()?;
    set_string(&locale, "locale", "");
    devtools_execute(host, "Emulation.setLocaleOverride", Some(locale))?;
    let timezone = devtools_dict()?;
    set_string(&timezone, "timezoneId", "");
    devtools_execute(host, "Emulation.setTimezoneOverride", Some(timezone))?;
    let media = devtools_dict()?;
    let mut features = list_value_create().ok_or_else(|| {
        CommandError::new(
            "UNSUPPORTED_EMULATION",
            "CEF could not create media features",
        )
    })?;
    media.set_list(Some(&CefString::from("features")), Some(&mut features));
    devtools_execute(host, "Emulation.setEmulatedMedia", Some(media))?;
    set_vision_deficiency(host, None)?;
    let touch = devtools_dict()?;
    touch.set_bool(Some(&CefString::from("enabled")), 0);
    devtools_execute(host, "Emulation.setTouchEmulationEnabled", Some(touch))?;
    let mut headers = devtools_dict()?;
    let params = devtools_dict()?;
    params.set_dictionary(Some(&CefString::from("headers")), Some(&mut headers));
    let _ = devtools_execute(host, "Network.setExtraHTTPHeaders", Some(params));
    Ok(())
}

type ConsentProbe = (
    Value,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn perform_consent(
    page: &Page,
    action: &str,
    reference: Option<&str>,
    revision: Option<u64>,
    selector: Option<&str>,
    text: Option<&str>,
) -> Result<ConsentProbe, CommandError> {
    if let Some(reference) = reference {
        require_top_level_ref(reference, "consent")?;
        check_ref(page, reference, revision)?;
    }
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let body = if let Some(reference) = reference {
        CONSENT_REF_BODY
            .replace("__REF__", &serde_json::to_string(reference).unwrap())
            .replace(
                "__EXPECT__",
                &ref_check(reference, revision, None)?.js_literal(),
            )
    } else if let Some(selector) = selector {
        CONSENT_SELECTOR_BODY.replace("__SELECTOR__", &serde_json::to_string(selector).unwrap())
    } else if let Some(text) = text {
        CONSENT_TEXT_BODY.replace("__TEXT__", &serde_json::to_string(text).unwrap())
    } else {
        return Err(CommandError::invalid_consent_target(
            "consent requires a target",
        ));
    };
    let value = run_probe(&page.shared, &frame, &body, Duration::from_secs(3))?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    let target = value
        .get("target")
        .cloned()
        .ok_or_else(|| CommandError::probe_failed("consent probe missing target"))?;
    let description = target
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("")
        .to_string();
    Ok((
        target,
        action.to_string(),
        description,
        reference.map(str::to_string),
        selector.map(str::to_string),
        text.map(str::to_string),
    ))
}

fn record_consent(
    page: &Page,
    action: &str,
    description: String,
    reference: Option<String>,
    selector: Option<String>,
    text: Option<String>,
) {
    let (url, navigation_id) = {
        let state = page.shared.lock().unwrap();
        (
            redact_display_url(&state.state.url),
            state.state.navigation_id,
        )
    };
    page.shared
        .lock()
        .unwrap()
        .state
        .consent
        .push(ConsentEvent {
            timestamp_ms: monotonic_ms(),
            action: action.to_string(),
            target: description,
            target_ref: reference,
            target_selector: selector,
            target_text: text,
            url,
            navigation_id,
            result: "clicked".into(),
        });
}

fn metric_from_value(
    raw: Option<&Value>,
    name: &str,
    unit: &str,
    source: &str,
    window: &str,
) -> Metric {
    Metric::number(name, raw.and_then(Value::as_f64), unit, source, window)
}

/// The `metrics` probe; `detail` adds what only `insights` reads (image sizes).
fn metrics_probe(page: &Page, detail: bool) -> Result<Value, CommandError> {
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let body = METRICS_BODY.replace("__DETAIL__", if detail { "true" } else { "false" });
    let value = run_probe(&page.shared, &frame, &body, Duration::from_secs(5))
        .map_err(|error| CommandError::new("METRICS_UNAVAILABLE", error.message))?;
    if value.get("available").and_then(Value::as_bool) == Some(false) {
        return Err(CommandError::new(
            "METRICS_UNAVAILABLE",
            value
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("performance APIs unavailable"),
        ));
    }
    Ok(value)
}

fn take_metrics(
    page: &Page,
    scope: MetricScope,
    limit: u32,
    since: Option<u64>,
) -> Result<Value, CommandError> {
    let value = metrics_probe(page, false)?;
    // Spec 051 (I01-I03): who the LCP, the shifts and the slowest interaction are.
    let insights_input = {
        let surface = page.shared.lock().unwrap();
        insights::input_from_probe(&value, &surface.state.url, &[])
    };
    let navigation = value.get("navigation");
    let paint = value.get("paint");
    let environment = value.get("environment");
    let mut metrics = vec![metric_from_value(
        navigation.and_then(|nav| nav.get("responseStart")),
        "ttfb",
        "ms",
        "navigation-timing",
        "navigation",
    )];
    metrics.push(metric_from_value(
        navigation.and_then(|nav| nav.get("domContentLoadedEventEnd")),
        "domContentLoaded",
        "ms",
        "navigation-timing",
        "navigation",
    ));
    metrics.push(metric_from_value(
        navigation.and_then(|nav| nav.get("loadEventEnd")),
        "load",
        "ms",
        "navigation-timing",
        "navigation",
    ));
    metrics.push(metric_from_value(
        navigation.and_then(|nav| nav.get("transferSize")),
        "transferSize",
        "bytes",
        "navigation-timing",
        "navigation",
    ));
    metrics.push(metric_from_value(
        navigation.and_then(|nav| nav.get("encodedBodySize")),
        "encodedBodySize",
        "bytes",
        "navigation-timing",
        "navigation",
    ));
    metrics.push(metric_from_value(
        navigation.and_then(|nav| nav.get("decodedBodySize")),
        "decodedBodySize",
        "bytes",
        "navigation-timing",
        "navigation",
    ));
    metrics.push(Metric::string(
        "protocol",
        navigation
            .and_then(|nav| nav.get("nextHopProtocol"))
            .and_then(Value::as_str),
        "none",
        "navigation-timing",
        "navigation",
    ));
    metrics.push(Metric::string(
        "navigationType",
        navigation
            .and_then(|nav| nav.get("type"))
            .and_then(Value::as_str),
        "none",
        "navigation-timing",
        "navigation",
    ));
    metrics.push(metric_from_value(
        paint.and_then(|paint| paint.get("firstPaint")),
        "firstPaint",
        "ms",
        "paint-timing",
        "page",
    ));
    metrics.push(metric_from_value(
        paint.and_then(|paint| paint.get("fcp")),
        "fcp",
        "ms",
        "paint-timing",
        "page",
    ));
    let lcp = value.get("lcp").and_then(|lcp| {
        lcp.get("renderTime")
            .and_then(Value::as_f64)
            .filter(|value| *value > 0.0)
            .or_else(|| {
                lcp.get("loadTime")
                    .and_then(Value::as_f64)
                    .filter(|value| *value > 0.0)
            })
            .or_else(|| lcp.get("startTime").and_then(Value::as_f64))
    });
    metrics.push(Metric::number(
        "lcp",
        lcp,
        "ms",
        "performance-observer",
        "page",
    ));
    if value.get("observerSupported").and_then(Value::as_bool) == Some(true)
        && value.get("clsObserved").and_then(Value::as_bool) == Some(true)
    {
        metrics.push(Metric::number(
            "cls",
            value.get("cls").and_then(Value::as_f64),
            "score",
            "performance-observer",
            "page",
        ));
    } else {
        metrics.push(Metric::unavailable(
            "cls",
            "score",
            "performance-observer",
            "page",
            "layout-shift observer did not report",
        ));
    }
    // Spec 051 (I03): INP from the Event Timing interactions of the session.
    metrics.push(match nautaz_protocol::inp_attribution(&insights_input) {
        Ok(inp) => Metric::number("inp", Some(inp.value_ms), "ms", "event-timing", "page"),
        Err(_) if value["eventTimingSupported"] == false => Metric::unavailable(
            "inp",
            "ms",
            "event-timing",
            "page",
            "event timing unsupported",
        ),
        Err(_) => unavailable_inp(),
    });
    if let Some(memory) = value.get("memory").filter(|memory| memory.is_object()) {
        metrics.push(metric_from_value(
            memory.get("usedJSHeapSize"),
            "jsHeapUsed",
            "bytes",
            "performance.memory",
            "environment",
        ));
        metrics.push(metric_from_value(
            memory.get("totalJSHeapSize"),
            "jsHeapTotal",
            "bytes",
            "performance.memory",
            "environment",
        ));
    }
    for (key, name, unit) in [
        ("dpr", "dpr", "ratio"),
        ("viewportWidth", "viewportWidth", "px"),
        ("viewportHeight", "viewportHeight", "px"),
        ("hardwareConcurrency", "hardwareConcurrency", "count"),
        ("deviceMemory", "deviceMemory", "GiB"),
    ] {
        metrics.push(metric_from_value(
            environment.and_then(|environment| environment.get(key)),
            name,
            unit,
            "environment",
            "environment",
        ));
    }
    metrics.push(Metric::string(
        "visibilityState",
        environment
            .and_then(|environment| environment.get("visibilityState"))
            .and_then(Value::as_str),
        "none",
        "environment",
        "environment",
    ));

    let resources = if scope == MetricScope::Page {
        None
    } else {
        let summary = {
            let state = page.shared.lock().unwrap();
            state.state.resources.query(&ResourceQuery {
                limit: MAX_METRICS_LIMIT,
                summary_only: true,
                ..ResourceQuery::default()
            })["summary"]
                .clone()
        };
        let raw_entries = value
            .get("resource")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let filtered: Vec<Value> = raw_entries
            .into_iter()
            .filter(|entry| {
                since.is_none_or(|since| {
                    entry
                        .get("startTime")
                        .and_then(Value::as_f64)
                        .is_some_and(|start| start >= since as f64)
                })
            })
            .map(|mut entry| {
                if let Some(name) = entry.get("name").and_then(Value::as_str) {
                    entry["name"] = json!(redact_url(name));
                }
                entry
            })
            .collect();
        let (entries, total, truncated) = bound_resource_entries(filtered, limit);
        Some(json!({
            "summary": summary,
            // Spec 044-C: wall clock of startTime 0 (to line entries up with requests).
            "timeOrigin": value.get("timeOrigin").cloned().unwrap_or(Value::Null),
            "entries": entries,
            "count": entries.len(),
            "total": total,
            "truncated": truncated,
            "limit": limit
        }))
    };

    let mut response = json!({
        "scope": scope.as_str(),
        "lab": true,
        "fieldData": false
    });
    if scope != MetricScope::Resources {
        response["metrics"] = json!(metrics);
        response["attribution"] = insights::attribution_view(&insights_input);
    }
    if let Some(resources) = resources {
        response["resources"] = resources;
    }
    Ok(response)
}

fn take_assets(page: &Page) -> Result<Value, CommandError> {
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let value = run_probe(&page.shared, &frame, ASSETS_BODY, Duration::from_secs(2))?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    let mut result = value;
    result["derivation"] = json!("dom-js");
    Ok(result)
}

fn cef_resource_type_name(kind: ResourceType) -> &'static str {
    if kind == ResourceType::MAIN_FRAME {
        "main_frame"
    } else if kind == ResourceType::SUB_FRAME {
        "sub_frame"
    } else if kind == ResourceType::STYLESHEET {
        "stylesheet"
    } else if kind == ResourceType::SCRIPT {
        "script"
    } else if kind == ResourceType::IMAGE {
        "image"
    } else if kind == ResourceType::FONT_RESOURCE {
        "font"
    } else if kind == ResourceType::SUB_RESOURCE {
        "sub_resource"
    } else if kind == ResourceType::OBJECT {
        "object"
    } else if kind == ResourceType::MEDIA {
        "media"
    } else if kind == ResourceType::XHR {
        "xhr"
    } else if kind == ResourceType::PING {
        "ping"
    } else if kind == ResourceType::SERVICE_WORKER {
        "service_worker"
    } else if kind == ResourceType::SHARED_WORKER {
        "shared_worker"
    } else if kind == ResourceType::WORKER {
        "worker"
    } else if kind == ResourceType::PREFETCH {
        "prefetch"
    } else if kind == ResourceType::FAVICON {
        "favicon"
    } else {
        "other"
    }
}

fn response_header(response: &Response, name: &str) -> Option<String> {
    let name = CefString::from(name);
    let value = CefString::from(&response.header_by_name(Some(&name))).to_string();
    (!value.is_empty()).then_some(value)
}

fn response_error(response: &Response) -> Option<String> {
    let error = response.error();
    (error != Errorcode::NONE).then(|| format!("{:?}", error))
}

fn request_status_name(status: UrlrequestStatus) -> &'static str {
    if status == UrlrequestStatus::SUCCESS {
        "success"
    } else if status == UrlrequestStatus::CANCELED {
        "canceled"
    } else if status == UrlrequestStatus::FAILED {
        "failed"
    } else {
        "unknown"
    }
}

/// Spec 024: the nodes one snapshot mode collected, before paging and deltas.
struct SnapshotCollection {
    nodes: Vec<SnapshotNode>,
    scan: SnapshotScan,
    revision: u64,
    frames: Option<Value>,
    /// The nodes come from the top-level document probe: its revision backs strict refs.
    top_level: bool,
}

/// DOM-mode collection: the probe of the top document (or of the cross-origin frame that
/// owns `scopeRef`), plus the F24 cross-origin merge when asked.
fn collect_dom_snapshot(
    page: &Page,
    query: &SnapshotQuery,
) -> Result<SnapshotCollection, CommandError> {
    if let Some(reference) = &query.scope_ref
        && parse_reference(reference)?.0.is_some()
    {
        return collect_frame_scoped_snapshot(page, query, reference);
    }
    let check = match &query.scope_ref {
        Some(reference) => {
            check_ref(page, reference, None)?;
            Some(ref_check(reference, None, None)?.js_literal())
        }
        None => None,
    };
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let body = snapshot_probe_body(query, query.scope_ref.as_deref().zip(check.as_deref()));
    let value = run_probe(&page.shared, &frame, &body, Duration::from_secs(5))?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    let nodes = value
        .get("nodes")
        .cloned()
        .ok_or_else(|| CommandError::probe_failed("snapshot probe missing nodes"))?;
    let mut nodes: Vec<SnapshotNode> = serde_json::from_value(nodes)
        .map_err(|error| CommandError::probe_failed(format!("invalid snapshot nodes: {error}")))?;
    let mut scan = SnapshotScan::from_probe(&value);
    let revision = value.get("revision").and_then(Value::as_u64).unwrap_or(0);
    let frames = if query.cross_origin_frames && query.scope.is_none() && query.scope_ref.is_none()
    {
        let merged = snapshot_cross_origin_frames(page, query)?;
        // Frames are merged host-side: paginate the merged list here, not in the probe.
        scan = scan.unpaged(nodes.len());
        scan.scan_truncated |= merged.truncated;
        scan.depth_truncated |= merged.depth_truncated;
        nodes.extend(merged.nodes);
        Some(merged.listing)
    } else {
        None
    };
    Ok(SnapshotCollection {
        nodes,
        scan,
        revision,
        frames,
        top_level: true,
    })
}

/// `scopeRef` `f<n>:r<m>`: the DOM probe runs in that cross-origin frame and its nodes are
/// qualified. `mode:"ax"` reads the frame's own AX tree instead (spec 036 R4) and comes
/// here only when the frame's DevTools session cannot be had (`derivation:"dom-js"`).
fn collect_frame_scoped_snapshot(
    page: &Page,
    query: &SnapshotQuery,
    reference: &str,
) -> Result<SnapshotCollection, CommandError> {
    check_ref(page, reference, None)?;
    let target = ref_target(page, reference, None)?;
    let check = target.expect();
    let dom_query = SnapshotQuery {
        mode: SnapshotMode::Dom,
        cross_origin_frames: false,
        ..query.clone()
    };
    let body = snapshot_probe_body(&dom_query, Some((&target.local, &check)));
    let value = run_probe(&page.shared, &target.frame, &body, Duration::from_secs(5))?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    let mut raw = value["nodes"].as_array().cloned().unwrap_or_default();
    for node in &mut raw {
        target.qualify(node);
        node["crossOrigin"] = json!(true);
        if query.mode == SnapshotMode::Ax {
            node["derivation"] = json!("dom-js");
        }
    }
    let nodes: Vec<SnapshotNode> = serde_json::from_value(Value::Array(raw))
        .map_err(|error| CommandError::probe_failed(format!("invalid snapshot nodes: {error}")))?;
    let mut scan = SnapshotScan::from_probe(&value);
    if query.mode == SnapshotMode::Ax {
        // AX pages are windowed by the host: hand it the probe's window as unpaged.
        scan = scan.unpaged(nodes.len());
    }
    Ok(SnapshotCollection {
        nodes,
        scan,
        revision: value.get("revision").and_then(Value::as_u64).unwrap_or(0),
        frames: None,
        top_level: false,
    })
}

fn take_snapshot(page: &Page, query: &SnapshotQuery) -> Result<Value, CommandError> {
    query.validate()?;
    // A delta needs every match: collect the first MAX_SNAPSHOT_LIMIT and page afterwards.
    let collect_query = if query.delta {
        SnapshotQuery {
            limit: MAX_SNAPSHOT_LIMIT,
            cursor: 0,
            ..query.clone()
        }
    } else {
        query.clone()
    };
    let collection = match query.mode {
        SnapshotMode::Dom => collect_dom_snapshot(page, &collect_query)?,
        SnapshotMode::Ax => ax::collect_ax_snapshot(page, &collect_query)?,
    };
    let full = build_snapshot_window(
        collection.nodes.clone(),
        &collect_query,
        collection.scan,
        MAX_SNAPSHOT_BYTES,
    );
    // The nodes as returned (filtered, windowed and redacted) are what a baseline holds.
    let returned: Vec<SnapshotNode> =
        serde_json::from_value(full["nodes"].clone()).unwrap_or_default();
    let complete = collect_query.cursor == 0 && full["truncated"] == json!(false);
    let fingerprint = nautaz_protocol::snapshot_fingerprint(query);
    let (id, navigation_id, delta) = {
        let mut shared = page.shared.lock().unwrap();
        if collection.top_level {
            shared.state.record_snapshot(collection.revision);
        }
        let navigation_id = shared.state.navigation_id;
        let baselines = &mut shared.state.snapshot_baselines;
        let id = baselines.next_id(navigation_id);
        let since = match &query.since {
            Some(since) => Some(nautaz_protocol::SnapshotId::parse(since)?),
            None => None,
        };
        let delta = query.delta.then(|| {
            if !complete {
                // More matches than one collection holds: removals cannot be proven.
                return Err("incomplete");
            }
            baselines
                .baseline_for(since, navigation_id, &fingerprint)
                .map(|baseline| {
                    (
                        baseline.id,
                        nautaz_protocol::diff_snapshots(baseline, &returned, query.include_values),
                    )
                })
        });
        baselines.store(nautaz_protocol::SnapshotBaseline::from_nodes(
            id,
            fingerprint,
            complete,
            &returned,
            query.include_values,
        ));
        (id, navigation_id, delta)
    };
    let envelope = |mut snapshot: Value| {
        snapshot["snapshotId"] = json!(id.to_string());
        if query.interactive_only {
            // Spec 030 R2: the result says it is a flat list of controls (the MCP compact
            // view turns its nodes into action rows).
            snapshot["interactiveOnly"] = json!(true);
        }
        snapshot["revision"] = json!(collection.revision);
        snapshot["navigationId"] = json!(navigation_id);
        if let Some(frames) = &collection.frames {
            snapshot["frames"] = frames["list"].clone();
            if frames["errors"]
                .as_array()
                .is_some_and(|errors| !errors.is_empty())
            {
                snapshot["frameErrors"] = frames["errors"].clone();
            }
        }
        snapshot
    };
    let fallback = |reason: &str| {
        // Never a wrong delta: the full page, as without `delta`, says why.
        let mut snapshot = if query.delta {
            build_snapshot_window(
                collection.nodes.clone(),
                query,
                SnapshotScan {
                    offset: 0,
                    matched: Some(full["total"].as_u64().unwrap_or(0) as u32),
                    ..collection.scan
                },
                MAX_SNAPSHOT_BYTES,
            )
        } else {
            full.clone()
        };
        if query.delta {
            snapshot["delta"] = json!({"baseline": "missing", "reason": reason});
        }
        envelope(snapshot)
    };
    match delta {
        None => Ok(fallback("")),
        Some(Err(reason)) => Ok(fallback(reason)),
        Some(Ok((since, delta))) => {
            let snapshot = json!({
                "derivation": query.mode.derivation(),
                "since": since.to_string(),
                "delta": delta.to_json(),
                "unchanged": delta.unchanged,
                "total": full["total"].clone(),
            });
            if serde_json::to_vec(&snapshot).map_or(true, |bytes| bytes.len() > MAX_SNAPSHOT_BYTES)
            {
                return Ok(fallback("tooLarge"));
            }
            Ok(envelope(snapshot))
        }
    }
}

/// Where a `text`/`html` probe runs: the main frame, or the frame owning a ref (`f<n>:r<m>`
/// runs in that cross-origin frame's own probe).
struct ContentTarget {
    frame: cef::Frame,
    reference: Value,
    expect: Value,
}

fn content_target(
    page: &Page,
    reference: Option<&str>,
    revision: Option<u64>,
) -> Result<ContentTarget, CommandError> {
    match reference {
        None => Ok(ContentTarget {
            frame: page.browser.main_frame().ok_or("Missing frame")?,
            reference: Value::Null,
            expect: Value::Null,
        }),
        Some(reference) => {
            check_ref(page, reference, revision)?;
            let target = ref_target(page, reference, revision)?;
            let expect = serde_json::from_str(&target.expect()).unwrap_or(Value::Null);
            Ok(ContentTarget {
                reference: json!(target.local),
                expect,
                frame: target.frame,
            })
        }
    }
}

/// Run a content probe with its options injected once, as one JSON literal (page or user
/// strings are never spliced into the script source).
fn run_content_probe(
    page: &Page,
    frame: &cef::Frame,
    body: &str,
    options: Value,
) -> Result<Value, CommandError> {
    let script = format!("{CONTENT_HELPERS}{body}").replace(
        "__OPTIONS__",
        &serde_json::to_string(&options).expect("options serialize"),
    );
    let value = run_probe(&page.shared, frame, &script, Duration::from_secs(20))?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    Ok(value)
}

fn content_envelope(page: &Page, mut result: Value, revision: &Value) -> Value {
    let navigation_id = page.shared.lock().unwrap().state.navigation_id;
    result["navigationId"] = json!(navigation_id);
    result["revision"] = revision.clone();
    result
}

fn take_text(page: &Page, query: &TextQuery) -> Result<Value, CommandError> {
    query.validate()?;
    let target = content_target(page, query.reference.as_deref(), query.revision)?;
    let value = run_content_probe(
        page,
        &target.frame,
        TEXT_PROBE_BODY,
        json!({
            "scope": query.scope.as_deref().unwrap_or("body"),
            "ref": target.reference,
            "expect": target.expect,
            "exclude": query.exclude,
            "includeHidden": query.include_hidden,
            "frames": query.frames,
            "links": query.links,
            "maxSource": MAX_CONTENT_SOURCE_CHARS,
        }),
    )?;
    let blocks: Vec<TextBlock> = serde_json::from_value(value["blocks"].clone())
        .map_err(|error| CommandError::probe_failed(format!("invalid text blocks: {error}")))?;
    let secrets = page.shared.lock().unwrap().state.secrets.clone();
    let source_truncated = value["sourceTruncated"].as_bool().unwrap_or(false);
    let result = build_text_result(&blocks, query, &secrets, source_truncated)?;
    Ok(content_envelope(page, result, &value["revision"]))
}

fn take_html(page: &Page, query: &HtmlQuery) -> Result<Value, CommandError> {
    query.validate()?;
    let target = content_target(page, query.reference.as_deref(), query.revision)?;
    let value = run_content_probe(
        page,
        &target.frame,
        HTML_PROBE_BODY,
        json!({
            "selector": query.selector.as_deref().unwrap_or(""),
            "ref": target.reference,
            "expect": target.expect,
            "all": query.all,
            "index": query.index,
            "frames": query.frames,
            "maxNodes": MAX_HTML_SOURCE_NODES,
            "maxSource": MAX_CONTENT_SOURCE_CHARS,
            "maxProbeDepth": MAX_HTML_DEPTH,
        }),
    )?;
    let tree: HtmlNode = serde_json::from_value(value["tree"].clone())
        .map_err(|error| CommandError::probe_failed(format!("invalid html tree: {error}")))?;
    let match_count = value["matchCount"].as_u64().unwrap_or(1) as u32;
    let secrets = page.shared.lock().unwrap().state.secrets.clone();
    let source_truncated = value["sourceTruncated"].as_bool().unwrap_or(false);
    let result = build_html_result(&tree, query, match_count, &secrets, source_truncated)?;
    Ok(content_envelope(page, result, &value["revision"]))
}

fn take_meta(page: &Page, query: &MetaQuery) -> Result<Value, CommandError> {
    query.validate()?;
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let value = run_probe(
        &page.shared,
        &frame,
        META_PROBE_BODY,
        Duration::from_secs(10),
    )?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    let raw: MetaRaw = serde_json::from_value(value)
        .map_err(|error| CommandError::probe_failed(format!("invalid meta probe: {error}")))?;
    let context = {
        let shared = page.shared.lock().unwrap();
        let x_robots_tag = shared
            .state
            .resources
            .records()
            .iter()
            .rev()
            .find(|record| record.is_navigation && record.main_frame == Some(true))
            .and_then(|record| record.x_robots_tag.clone());
        MetaContext {
            final_url: shared.state.url.clone(),
            navigation_id: shared.state.navigation_id,
            x_robots_tag,
        }
    };
    Ok(build_meta_result(&raw, query, &context))
}

struct CrossOriginMerge {
    nodes: Vec<SnapshotNode>,
    listing: Value,
    truncated: bool,
    depth_truncated: bool,
    /// Spec 030 R4: each probed frame with its hosting `<iframe>` chain and top-level
    /// offset (`snapshot mode:"ax"` replaces its DOM fill with its own AX tree).
    placements: Vec<FramePlacement>,
}

/// Spec 030 R4: where one cross-origin frame sits (see [`CrossOriginMerge`]).
struct FramePlacement {
    number: u32,
    chain: String,
    offset: (i32, i32),
}

/// F24: run the snapshot probe inside each cross-origin frame (CEF routes
/// `execute_java_script` to the frame's own renderer, OOPIF included), locate its hosting
/// `<iframe>` through the parent root's probe, and qualify its nodes. No script ever reads
/// across an origin boundary; each frame only reports its own document.
fn snapshot_cross_origin_frames(
    page: &Page,
    query: &SnapshotQuery,
) -> Result<CrossOriginMerge, CommandError> {
    let entries = enumerate_frames(page);
    let roots: Vec<&FrameEntry> = entries.iter().filter(|entry| entry.cross_origin).collect();
    let mut truncated = roots.len() > MAX_PROBED_FRAMES;
    let mut depth_truncated = false;
    let mut bindings: HashMap<u32, FrameBinding> = HashMap::new();
    let mut offsets: HashMap<u32, (i32, i32)> = HashMap::from([(0, (0, 0))]);
    let mut chains: HashMap<u32, String> = HashMap::new();
    let mut hosts_by_root: HashMap<u32, Vec<Value>> = HashMap::new();
    let mut nodes = Vec::new();
    let mut probe_errors = Vec::new();
    let mut placements = Vec::new();
    // Each frame probe returns its first matches unpaged; the host paginates the merge.
    let frame_query = SnapshotQuery {
        scope: None,
        scope_ref: None,
        mode: SnapshotMode::Dom,
        delta: false,
        since: None,
        cross_origin_frames: false,
        cursor: 0,
        limit: MAX_SNAPSHOT_LIMIT,
        ..query.clone()
    };
    for entry in roots.iter().take(MAX_PROBED_FRAMES) {
        // The hosting root is the probe root of this frame's parent.
        let Some(host_root) = entry
            .parent
            .and_then(|parent| entries.iter().find(|known| known.number == parent))
            .map(|parent| parent.probe_root)
        else {
            continue;
        };
        let Some(&root_offset) = offsets.get(&host_root) else {
            continue;
        };
        if let std::collections::hash_map::Entry::Vacant(slot) = hosts_by_root.entry(host_root) {
            let root_frame = if host_root == 0 {
                page.browser.main_frame().ok_or("Missing frame")?
            } else {
                match bindings.get(&host_root).and_then(|binding| {
                    page.browser
                        .frame_by_identifier(Some(&binding.cef_id.as_str().into()))
                }) {
                    Some(frame) => frame,
                    None => continue,
                }
            };
            let value = run_probe(
                &page.shared,
                &root_frame,
                FRAME_HOSTS_BODY,
                Duration::from_secs(3),
            )
            .unwrap_or_else(|error| json!({"error": error.message}));
            if let Some(error) = probe_error(&value) {
                probe_errors.push(json!({"frameId": frame_id(host_root), "error": error.message}));
                slot.insert(Vec::new());
            } else {
                slot.insert(value["hosts"].as_array().cloned().unwrap_or_default());
            }
        }
        let hosts = &hosts_by_root[&host_root];
        // Siblings hosted by the same root, in enumeration order, share one matching pass.
        let siblings: Vec<&FrameEntry> = roots
            .iter()
            .copied()
            .filter(|other| {
                other
                    .parent
                    .and_then(|parent| entries.iter().find(|known| known.number == parent))
                    .map(|parent| parent.probe_root)
                    == Some(host_root)
            })
            .collect();
        let children: Vec<(String, String)> = siblings
            .iter()
            .map(|other| (other.name.clone(), other.url.clone()))
            .collect();
        let host_list: Vec<FrameHost> = hosts
            .iter()
            .map(|host| FrameHost {
                name: host["name"].as_str().unwrap_or("").to_string(),
                src: host["src"].as_str().unwrap_or("").to_string(),
            })
            .collect();
        let matches = match_frame_hosts(&children, &host_list);
        let Some(index) = siblings
            .iter()
            .position(|other| other.number == entry.number)
            .and_then(|position| matches[position])
        else {
            continue;
        };
        let host = &hosts[index];
        let (Some(host_ref), Some(x), Some(y)) = (
            host["ref"].as_str(),
            host["box"]["x"].as_i64(),
            host["box"]["y"].as_i64(),
        ) else {
            continue;
        };
        let offset = (root_offset.0 + x as i32, root_offset.1 + y as i32);
        let host_path = host["path"].as_str().unwrap_or("iframe").to_string();
        let chain = match chains.get(&host_root) {
            Some(parent_chain) => format!("{parent_chain}>{host_path}"),
            None => host_path,
        };
        bindings.insert(
            entry.number,
            FrameBinding {
                cef_id: entry.cef_id.clone(),
                root: host_root,
                host_ref: host_ref.to_string(),
                revision: None,
            },
        );
        offsets.insert(entry.number, offset);
        chains.insert(entry.number, chain.clone());
        placements.push(FramePlacement {
            number: entry.number,
            chain: chain.clone(),
            offset,
        });
        let Some(frame) = page
            .browser
            .frame_by_identifier(Some(&entry.cef_id.as_str().into()))
        else {
            continue;
        };
        let value = run_probe(
            &page.shared,
            &frame,
            &snapshot_probe_body(&frame_query, None),
            Duration::from_secs(5),
        )
        .unwrap_or_else(|error| json!({"error": error.message}));
        if let Some(error) = probe_error(&value) {
            probe_errors.push(json!({"frameId": frame_id(entry.number), "error": error.message}));
            continue;
        }
        if let Some(binding) = bindings.get_mut(&entry.number) {
            binding.revision = value.get("revision").and_then(Value::as_u64);
        }
        let frame_nodes: Vec<SnapshotNode> = value
            .get("nodes")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| CommandError::probe_failed(format!("invalid frame nodes: {error}")))?
            .unwrap_or_default();
        let frame_scan = SnapshotScan::from_probe(&value).unpaged(frame_nodes.len());
        truncated |= frame_scan.scan_truncated;
        depth_truncated |= frame_scan.depth_truncated;
        nodes.extend(qualify_frame_nodes(
            frame_nodes,
            entry.number,
            &chain,
            offset,
        ));
    }
    let listing = frame_listing(&entries, &bindings);
    page.shared.lock().unwrap().frame_bindings = bindings;
    let listing = json!({"list": listing, "errors": probe_errors});
    Ok(CrossOriginMerge {
        nodes,
        listing,
        truncated,
        depth_truncated,
        placements,
    })
}

fn condition_matches(
    page: &Page,
    condition: &WaitCondition,
    cancel: Option<&CancelContext>,
) -> Result<bool, CommandError> {
    match condition {
        // Spec 053: the host answers handoff waits; the engine never sees one.
        WaitCondition::Handoff => Err(CommandError::unsupported_condition(
            "a handoff wait is answered by the Nautaz host",
        )),
        // E4: `load` also implies that the first frame was painted, so an immediate
        // screenshot does not race the first OSR paint.
        WaitCondition::Load => {
            let surface = page.shared.lock().unwrap();
            Ok(surface.state.phase == Phase::Loaded && surface.frame.generation > 0)
        }
        WaitCondition::Url { .. } => {
            Ok(condition.url_matches(&page.shared.lock().unwrap().state.url))
        }
        WaitCondition::All { conditions } => {
            for condition in conditions {
                if let Some(cancel) = cancel {
                    cancel.check("wait", false)?;
                }
                if !condition_matches(page, condition, cancel)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        WaitCondition::DomReady => {
            let phase = page.shared.lock().unwrap().state.phase.clone();
            if matches!(phase, Phase::Loading | Phase::Failed) {
                return Ok(false);
            }
            let body = wait_probe_body(condition)
                .ok_or_else(|| CommandError::unsupported_condition("unsupported condition"))?;
            let frame = page.browser.main_frame().ok_or("Missing frame")?;
            let value = run_probe(&page.shared, &frame, &body, Duration::from_millis(300))?;
            probe_matched(&value)
        }
        WaitCondition::Selector { .. }
        | WaitCondition::Text { .. }
        | WaitCondition::Role { .. } => {
            let body = wait_probe_body(condition)
                .ok_or_else(|| CommandError::unsupported_condition("unsupported condition"))?;
            let frame = page.browser.main_frame().ok_or("Missing frame")?;
            let value = run_probe(&page.shared, &frame, &body, Duration::from_millis(300))?;
            probe_matched(&value)
        }
        WaitCondition::Response { .. } => Err(CommandError::unsupported_condition(
            "response conditions require F26/F28 network instrumentation",
        )),
        WaitCondition::NetworkQuiet { .. } => {
            let (idle_ms, max_inflight) = condition
                .network_quiet_params()
                .unwrap_or((nautaz_protocol::DEFAULT_NETWORK_IDLE_MS, 0));
            let state = page.shared.lock().unwrap();
            Ok(state
                .state
                .network
                .quiet(monotonic_ms(), idle_ms, max_inflight)
                .quiet)
        }
    }
}

fn wait_for_condition(
    page: &Page,
    condition: &WaitCondition,
    timeout: Duration,
    poll: Duration,
    cancel: Option<&CancelContext>,
) -> Result<Value, CommandError> {
    let started = Instant::now();
    let timeout_ms = timeout.as_millis() as u64;
    let poll = poll.max(Duration::from_millis(10));
    let mut last_probe_error = None;
    loop {
        if let Some(cancel) = cancel {
            cancel.check("wait", false)?;
        }
        if let Some(error) = page.shared.lock().unwrap().state.renderer_crashed() {
            return Err(error);
        }
        match condition_matches(page, condition, cancel) {
            Ok(true) => {
                let elapsed = started.elapsed().as_millis() as u64;
                let state = page.shared.lock().unwrap();
                let mut matched = json!({
                    "matched":true,
                    "kind":condition.kind_name(),
                    "elapsedMs":elapsed,
                    "navigationId":state.state.navigation_id,
                    "url":redact_display_url(&state.state.url),
                    "title":state.state.title
                });
                if let Some((idle_ms, max_inflight)) = condition.network_quiet_params() {
                    let network = state
                        .state
                        .network
                        .quiet(monotonic_ms(), idle_ms, max_inflight);
                    matched["network"] = json!({
                        "inflight":network.inflight,
                        "idleForMs":network.idle_for_ms,
                        "idleMs":idle_ms,
                        "maxInflight":max_inflight,
                        "evicted":state.state.network.evicted()
                    });
                }
                return Ok(matched);
            }
            Ok(false) => {}
            Err(error) if error.code == "PROBE_FAILED" => last_probe_error = Some(error),
            Err(error) => return Err(error),
        }
        if let Some(cancel) = cancel {
            cancel.check("wait", false)?;
        }
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            let mut error = CommandError::wait_timeout(elapsed.as_millis() as u64, timeout_ms);
            if let Some(last) = last_probe_error {
                error
                    .message
                    .push_str(&format!("; last probe: {}", last.message));
            }
            return Err(error);
        }
        crate::pump::wait_pump();
        crate::pump::pause(poll.min(timeout.saturating_sub(elapsed)));
    }
}

/// B3: bounded settle after an action without `wait`: a frame newer than `baseline` that is
/// stable for 200 ms, or the first fresh frame once the max-settle window passed (pages that
/// repaint continuously never become stable). Returns the generation and whether it was
/// stable; `ACT_TIMEOUT` only when no fresh frame arrived at all.
fn wait_for_fresh_frame(
    page: &Page,
    baseline: u64,
    timeout: Duration,
    cancel: Option<&CancelContext>,
) -> Result<(u64, bool), CommandError> {
    let started = Instant::now();
    let timeout_ms = timeout.as_millis() as u64;
    let mut settle = FrameSettle::new(baseline);
    loop {
        if let Some(cancel) = cancel {
            cancel.check("wait", false)?;
        }
        crate::pump::wait_pump();
        let (generation, crashed) = {
            let surface = page.shared.lock().unwrap();
            (surface.frame.generation, surface.state.renderer_crashed())
        };
        if let Some(error) = crashed {
            return Err(error);
        }
        let elapsed = started.elapsed();
        if let Some(settled) = settle.observe(generation, elapsed.as_millis() as u64) {
            return Ok((settled.generation, settled.stable));
        }
        if elapsed >= timeout {
            // A fresh frame that is still repainting is accepted at the deadline too.
            if generation > baseline {
                return Ok((generation, false));
            }
            return Err(CommandError::act_timeout(
                elapsed.as_millis() as u64,
                timeout_ms,
            ));
        }
        crate::pump::pause(Duration::from_millis(10));
    }
}

fn cancellation_after_action(mut error: CommandError) -> CommandError {
    if error.code == "CANCELLED" {
        let mut details = error
            .details
            .take()
            .and_then(|details| details.as_object().cloned())
            .unwrap_or_default();
        details.insert("cancelledAt".into(), json!("wait"));
        details.insert("effectsMayHaveApplied".into(), json!(true));
        details.insert("actionCompleted".into(), json!(true));
        error.details = Some(Value::Object(details));
    }
    error
}

/// B3: any failure after the action was sent says so (`actionApplied:true`).
fn applied_after_action(error: CommandError) -> CommandError {
    cancellation_after_action(error).with_action_applied()
}

fn perform_act(
    page: &Page,
    action: &ActAction,
    wait: Option<&WaitCondition>,
    timeout_ms: u64,
    include: &ActInclude,
    cancel: Option<&CancelContext>,
) -> Result<Value, CommandError> {
    if let Some(cancel) = cancel {
        cancel.check("act", false)?;
    }
    let started = Instant::now();
    let timeout = Duration::from_millis(timeout_ms);
    let baseline = page.shared.lock().unwrap().frame.generation;
    let action = &find::resolve_act_locator(page, action.clone())?;
    let result = match action {
        ActAction::Click {
            x,
            y,
            reference,
            revision,
            ..
        } => perform_click(
            page,
            *x,
            *y,
            reference.as_deref(),
            *revision,
            ClickOptions {
                button: MouseButton::Left,
                click_count: 1,
                modifiers: KeyModifiers::default(),
            },
        )?,
        ActAction::Type { text } => perform_type(page, text, None, None)?,
        ActAction::Fill { text } => perform_fill(page, text, None, None)?,
        ActAction::Press { key } => perform_press(page, key)?,
        ActAction::Clear => perform_clear(page, None, None)?,
        ActAction::Navigate { url } => perform_navigate(page, url)?,
        ActAction::Touch { gesture } => perform_touch(page, gesture, cancel)?,
    };
    if let Some(cancel) = cancel {
        cancel.check("act", true)?;
    }
    let action_value = json!({"kind":action.kind_name(),"result":result});
    let remaining = timeout.saturating_sub(started.elapsed());
    let wait_value = if let Some(condition) = wait {
        match wait_for_condition(
            page,
            condition,
            remaining,
            Duration::from_millis(DEFAULT_POLL_MS),
            cancel,
        ) {
            Ok(value) => value,
            Err(error) if error.code == "WAIT_TIMEOUT" => {
                return Err(CommandError::act_timeout(
                    started.elapsed().as_millis() as u64,
                    timeout_ms,
                )
                .with_action_applied());
            }
            Err(error) => return Err(applied_after_action(error)),
        }
    } else {
        let (generation, stable) = wait_for_fresh_frame(page, baseline, remaining, cancel)
            .map_err(applied_after_action)?;
        json!({"matched":true,"kind":"frameFresh","frameGeneration":generation,"stable":stable,"maxSettleMs":FRAME_MAX_SETTLE_MS})
    };
    let status = {
        let state = page.shared.lock().unwrap();
        state.state.to_json(state.frame.generation)
    };
    let mut response = json!({
        "action":action_value,
        "wait":wait_value,
        "status":status,
        "frameGeneration":status["frameGeneration"],
        "navigationId":status["navigationId"]
    });
    if include.snapshot {
        response["snapshot"] = take_snapshot(page, &SnapshotQuery::default())?;
    }
    if include.screenshot {
        response["screenshot"] =
            take_screenshot(page, CaptureMode::Viewport, None, None, None, false, None)?;
    }
    Ok(response)
}
fn completed_plan_steps(step_results: &[Value]) -> usize {
    step_results
        .iter()
        .filter(|entry| entry.get("ok").and_then(Value::as_bool) == Some(true))
        .count()
}

#[derive(Clone)]
struct CancelContext {
    registry: Arc<CancelRegistry>,
    space: String,
    token: CancelToken,
}

impl CancelContext {
    fn new(registry: Arc<CancelRegistry>, space: &str) -> Self {
        let token = registry.capture(Some(space));
        Self {
            registry,
            space: space.to_string(),
            token,
        }
    }
    fn is_cancelled(&self) -> bool {
        self.registry.is_cancelled(Some(&self.space), self.token)
    }
    fn check(&self, at: &str, effects_may_have_applied: bool) -> Result<(), CommandError> {
        if self.is_cancelled() {
            Err(
                CommandError::new("CANCELLED", "operation cancelled").with_details(json!({
                    "cancelledAt": at,
                    "effectsMayHaveApplied": effects_may_have_applied,
                    "space": self.space,
                    "generation": self.registry.current_generation(Some(&self.space))
                })),
            )
        } else {
            Ok(())
        }
    }
}

mod audit;
mod ax;
mod canopy;
mod cookies;
mod devtools;
mod evaluate;
mod expect;
mod find;
mod group;
mod heap;
mod insights;
mod layout;
mod login;
mod network;
mod report;
mod source_maps;
pub use report::set_product_version;
mod state;
mod storage;

/// Spec 016 D1b: input that only needs its own page (`mouseMove`, `hover`, `click`,
/// `wheel`, `scrollBy`, `touch`), run with cloned handles so the window can interleave it with another space's
/// waiting command. Same validation, lease check, input code and secret scrub as
/// `Engine::execute`; the window keeps per-space order (`scheduler::Planner`).
#[derive(Clone)]
pub struct InputLane {
    space: String,
    page: Page,
    /// Every space's surface, for the secret scrub (secrets of any space are redacted).
    all: Vec<Shared>,
    cancel: Arc<CancelRegistry>,
}

impl InputLane {
    /// Commands the side lane accepts.
    pub fn accepts(command: &Command) -> bool {
        matches!(
            command,
            Command::MouseMove { .. }
                | Command::Hover { .. }
                | Command::Click { .. }
                | Command::Wheel { .. }
                | Command::ScrollBy { .. }
                | Command::Touch { .. }
        )
    }

    pub fn space(&self) -> &str {
        &self.space
    }

    pub fn execute(&self, command: Command) -> Result<Value, CommandError> {
        command.validate()?;
        let p = &self.page;
        if p.shared.lock().unwrap().closed {
            return Err("Unknown space".into());
        }
        if command.requires_lease() {
            p.shared
                .lock()
                .unwrap()
                .state
                .check_lease(command.lease_token(), unix_time_ms())?;
        }
        let command = find::resolve_pointer_locators(p, command)?;
        let result = match command {
            Command::MouseMove {
                space,
                x,
                y,
                modifiers,
                ..
            } if space == self.space => perform_mouse_move(p, x, y, modifiers),
            Command::Hover {
                space,
                x,
                y,
                reference,
                revision,
                ..
            } if space == self.space => perform_hover(p, x, y, reference.as_deref(), revision),
            Command::Click {
                space,
                x,
                y,
                reference,
                revision,
                button,
                click_count,
                modifiers,
                ..
            } if space == self.space => perform_click(
                p,
                x,
                y,
                reference.as_deref(),
                revision,
                ClickOptions {
                    button,
                    click_count,
                    modifiers,
                },
            ),
            Command::Wheel {
                space,
                x,
                y,
                delta_x,
                delta_y,
                modifiers,
                ..
            } if space == self.space => perform_wheel(p, x, y, delta_x, delta_y, modifiers),
            Command::ScrollBy { space, dx, dy, .. } if space == self.space => {
                perform_scroll_by(p, dx, dy)
            }
            Command::Touch { space, gesture, .. } if space == self.space => {
                let context = CancelContext::new(self.cancel.clone(), &space);
                perform_touch(p, &gesture, Some(&context))
            }
            _ => Err(CommandError::new(
                "UNSUPPORTED_ACTION",
                "not a side-lane input command for this space",
            )),
        };
        let mut secrets = SecretValues::default();
        for shared in &self.all {
            secrets.extend_from(&shared.lock().unwrap().state.secrets);
        }
        if secrets.is_empty() {
            return result;
        }
        match result {
            Ok(mut value) => {
                secrets.scrub_value(&mut value);
                Ok(value)
            }
            Err(mut error) => {
                error.message = secrets.scrub(&error.message);
                if let Some(details) = error.details.as_mut() {
                    secrets.scrub_value(details);
                }
                Err(error)
            }
        }
    }
}

/// OSR paint rate of a new space (`serve`, stdin, headless and spaces the window does not
/// draw). Spec 016 raises it only for spaces drawn in the desktop window.
pub const DEFAULT_FRAME_RATE: i32 = 15;

pub struct Engine {
    pages: BTreeMap<String, Page>,
    closing: Vec<Page>,
    profile: ProfileInfo,
    cancel: Arc<CancelRegistry>,
    files: FileRoots,
    /// F38 evidence sessions by space; dropped when the space closes.
    evidence: BTreeMap<String, EvidenceRecorder>,
    /// Desktop mosaic layout; `None` without the desktop UI (`layout` is then a no-op).
    layout: Option<Arc<Mutex<nautaz_protocol::LayoutState>>>,
    layout_source: nautaz_protocol::LayoutSource,
    /// Spec 011: `/proc` sampler and the latest app memory total.
    memory: crate::memory::MemoryState,
    /// Spec 015: Canopy overlay state per space (host-owned; the page only renders it).
    canopy: BTreeMap<String, canopy::CanopySpace>,
    /// Spec 017: `--cookie-source` (highest configured default import source).
    cookie_flag: Option<nautaz_protocol::ImportSource>,
    /// Spec 026: the one running trace (Chromium traces the whole browser).
    trace: Option<network::TraceSession>,
    /// Spec 027: process switch of `evaluate` (`--allow-evaluate`); never set over a socket.
    evaluate_switches: nautaz_protocol::EvaluateSwitches,
    /// Spec 032 R6: per-space DevTools observer that routes service worker fetches.
    sw_routes: BTreeMap<String, cef::Registration>,
    /// Spec 051 (E02): source maps read for the stacks of each space.
    source_maps: BTreeMap<String, source_maps::MapCache>,
    /// Spec 051 (I06): saved insights readings and trace long tasks per space.
    insights: BTreeMap<String, insights::InsightsSpace>,
    /// Spec 051 (H01/H02): heap snapshots of each space.
    heap: BTreeMap<String, heap::HeapSpace>,
}
impl Engine {
    pub fn new(profile: ProfileInfo, cancel: Arc<CancelRegistry>, files: FileRoots) -> Self {
        Self {
            pages: BTreeMap::new(),
            closing: Vec::new(),
            profile,
            cancel,
            files,
            evidence: BTreeMap::new(),
            layout: None,
            layout_source: nautaz_protocol::LayoutSource::Agent,
            memory: crate::memory::MemoryState::start(),
            canopy: BTreeMap::new(),
            cookie_flag: None,
            trace: None,
            evaluate_switches: nautaz_protocol::EvaluateSwitches::default(),
            sw_routes: BTreeMap::new(),
            source_maps: BTreeMap::new(),
            insights: BTreeMap::new(),
            heap: BTreeMap::new(),
        }
    }
    pub fn tick(&mut self) {
        do_message_loop_work();
        self.process_page_events();
        self.canopy_tick();
        self.trace_tick();
        self.refresh_memory();
        for page in self.pages.values() {
            // A dead renderer paints nothing more: finalize instead of recording a frozen tail.
            let crashed = page.shared.lock().unwrap().state.phase == Phase::Crashed;
            if crashed {
                crate::recording::stop_for_close(
                    &page.shared,
                    nautaz_protocol::StopReason::RendererCrashed,
                );
            }
            crate::recording::refresh(&page.shared);
        }
        self.closing.retain(|p| !p.shared.lock().unwrap().closed);
    }
    /// Spec 011: latest app memory total (every process of the tree once).
    pub fn app_memory(&self) -> &nautaz_protocol::AppMemory {
        self.memory.app()
    }
    /// Spec 011: attribute a new memory sample to the spaces (UI thread, cheap: only frame
    /// identifiers are read; the `/proc` work runs on the sampler thread).
    fn refresh_memory(&mut self) {
        let mark = self
            .pages
            .values()
            .map(|p| p.shared.lock().unwrap().state.navigation_id)
            .sum::<u64>()
            .wrapping_add(self.pages.len() as u64);
        self.memory.observe_navigations(mark);
        let Some(sample) = self.memory.take_new_sample() else {
            return;
        };
        let spaces: Vec<nautaz_protocol::SpaceRenderers> = self
            .pages
            .iter()
            .map(|(id, page)| {
                let frames = crate::memory::frame_identifiers(&page.browser);
                tracing::debug!(space = %id, frames = ?frames, "memory: frame identifiers");
                nautaz_protocol::SpaceRenderers::from_frames(id, frames.iter().map(String::as_str))
            })
            .collect();
        let previous = self
            .pages
            .iter()
            .map(|(id, page)| (id.clone(), page.shared.lock().unwrap().state.memory.clone()))
            .collect();
        let memory = self.memory.attribute(&sample, &spaces, &previous);
        for (id, value) in memory {
            if let Some(page) = self.pages.get(&id) {
                page.shared.lock().unwrap().state.memory = value;
            }
        }
    }
    /// Spec 016 D1b: a page-local input lane for `space` (cloned page handles, no engine
    /// borrow), or `None` when the space is unknown or records evidence (evidence entries
    /// and frames belong to the engine).
    pub fn input_lane(&self, space: &str) -> Option<InputLane> {
        if self
            .evidence
            .get(space)
            .is_some_and(EvidenceRecorder::active)
        {
            return None;
        }
        let page = self.pages.get(space)?.clone();
        Some(InputLane {
            space: space.to_owned(),
            page,
            all: self.pages.values().map(|p| p.shared.clone()).collect(),
            cancel: self.cancel.clone(),
        })
    }
    /// Spec 016: the cancellation registry, so the desktop answers a stdin `cancel` at once
    /// while a cooperative task holds the engine (the socket listener already does).
    pub fn cancel_registry(&self) -> Arc<CancelRegistry> {
        self.cancel.clone()
    }
    /// Spec 016: OSR paint rate of a space (CEF clamps it to 1..=60). The desktop raises it
    /// for the spaces it draws and keeps [`DEFAULT_FRAME_RATE`] for the others; `serve`,
    /// stdin and headless never change it. Returns `false` for an unknown space.
    pub fn set_frame_rate(&self, space: &str, fps: i32) -> bool {
        match self.pages.get(space).and_then(|page| page.browser.host()) {
            Some(host) => {
                host.set_windowless_frame_rate(fps.clamp(1, 60));
                true
            }
            None => false,
        }
    }
    pub fn surfaces(&self) -> Vec<Shared> {
        self.pages.values().map(|p| p.shared.clone()).collect()
    }
    pub fn closing_done(&self) -> bool {
        self.closing.is_empty()
    }
    pub fn close_all(&mut self) {
        let ids: Vec<_> = self.pages.keys().cloned().collect();
        for page in self.pages.values() {
            crate::recording::stop_for_close(&page.shared, nautaz_protocol::StopReason::Shutdown);
        }
        for space in ids {
            let _ = self.close_page(&space);
        }
    }
    fn close_page(&mut self, space: &str) -> Result<Value, CommandError> {
        // Spec 042-B: popups running on this space's QA profile context close first (the
        // profile's working copy is saved and removed once its space closes).
        for child in self.profile_popups_of(space) {
            let _ = self.close_page(&child);
        }
        self.flush_profile_cookies(space);
        self.trace_space_closed(space);
        self.sw_routes.remove(space);
        self.source_maps.remove(space);
        self.insights.remove(space);
        self.heap.remove(space);
        let p = self.pages.remove(space).ok_or("Unknown space")?;
        self.evidence.remove(space);
        self.canopy.remove(space);
        self.layout_space_closed(space);
        crate::recording::stop_for_close(&p.shared, nautaz_protocol::StopReason::SpaceClosed);
        if p.shared.lock().unwrap().state.dialog.is_some() {
            let _ = close_dialog(&p.shared, false, None, "reset");
        }
        {
            let mut surface = p.shared.lock().unwrap();
            surface.state.phase = Phase::Closing;
            surface.state.secrets.clear();
            // Spec 017: imported cookies die with the context; forget their sessions.
            surface.state.cookie_sessions.clear();
        }
        p.browser
            .host()
            .ok_or("Missing browser host")?
            .close_browser(1);
        self.closing.push(p);
        self.memory.request_now();
        Ok(json!({"closing":true}))
    }
    /// Popup children of `space` that share its QA profile context.
    fn profile_popups_of(&self, space: &str) -> Vec<String> {
        let opener_has_profile = self
            .pages
            .get(space)
            .is_some_and(|page| page.shared.lock().unwrap().state.profile.is_some());
        if !opener_has_profile {
            return Vec::new();
        }
        self.pages
            .iter()
            .filter(|(_, page)| {
                let surface = page.shared.lock().unwrap();
                surface.state.opener_space.as_deref() == Some(space)
                    && surface.state.profile.is_some()
            })
            .map(|(id, _)| id.clone())
            .collect()
    }
    fn run_plan(
        &mut self,
        space: String,
        lease: Option<String>,
        deadline_ms: u64,
        stop_on_error: bool,
        mut variables: BTreeMap<String, String>,
        steps: Vec<PlanStep>,
    ) -> Result<Value, CommandError> {
        {
            let page = self.pages.get(&space).ok_or("Unknown space")?;
            let mut state = page.shared.lock().unwrap();
            state.state.check_lease(lease.as_deref(), unix_time_ms())?;
        }
        let inputs = variables.clone();
        {
            // B6: sensitive input variables are tracked secrets of the space.
            let mut surface = self.pages[&space].shared.lock().unwrap();
            for value in plan_secret_inputs(&inputs) {
                surface.state.secrets.remember(value);
            }
        }
        let started = Instant::now();
        let deadline = Duration::from_millis(deadline_ms);
        let cancel = CancelContext::new(self.cancel.clone(), &space);
        let mut step_results = Vec::new();
        let mut stopped_at = None;
        let mut failed = 0;
        let mut plan_error = None;
        let mut cancelled = false;
        let mut cancelled_at = None;

        for (index, step) in steps.iter().enumerate() {
            let completed_before = completed_plan_steps(&step_results);
            if cancel.is_cancelled() {
                cancelled = true;
                cancelled_at = Some("plan".to_string());
                stopped_at = Some(index);
                let effects = index > 0;
                plan_error = Some(json!({
                    "code":"PLAN_CANCELLED",
                    "message":"plan cancelled",
                    "step":index,
                    "completedSteps":completed_before,
                    "effectsMayHaveApplied":effects,
                    "cancelledAt":"plan"
                }));
                break;
            }
            let elapsed = started.elapsed();
            if elapsed >= deadline {
                let error = CommandError::plan_timeout(elapsed.as_millis() as u64, deadline_ms);
                step_results.push(json!({
                    "index":index,
                    "op":step.op_name(),
                    "ok":false,
                    "error":{"code":error.code,"message":error.message},
                    "durationMs":0
                }));
                stopped_at = Some(index);
                plan_error = Some(json!({
                    "code":error.code,
                    "message":error.message,
                    "step":index
                }));
                break;
            }
            let step_start = Instant::now();
            let result = match step.interpolate(&variables) {
                Ok(step) => {
                    let remaining = deadline.saturating_sub(started.elapsed()).as_millis() as u64;
                    match step.to_command(&space, lease.as_deref(), remaining) {
                        // Spec 053: the host splits a plan at its handoff step.
                        Ok(Command::Handoff(_)) => Err(CommandError::unsupported_action(
                            "a handoff step is run by the Nautaz host",
                        )),
                        Ok(command) => self.execute(command),
                        Err(error) => Err(error),
                    }
                }
                Err(error) => Err(error),
            };
            let duration_ms = step_start.elapsed().as_millis() as u64;
            match result {
                Ok(value) => {
                    let mut entry = json!({
                        "index":index,
                        "op":step.op_name(),
                        "ok":true,
                        "result":value,
                        "durationMs":duration_ms
                    });
                    let mut variable_error = None;
                    if let Some(name) = step.as_var() {
                        let serialized = serde_json::to_string(&entry["result"])
                            .unwrap_or_else(|_| "null".into());
                        if serialized.len() > MAX_PLAN_VARIABLE_BYTES {
                            variable_error = Some(CommandError::plan_variable_too_large(
                                name,
                                serialized.len(),
                            ));
                        } else {
                            variables.insert(name.to_string(), serialized);
                        }
                    }
                    if let Some(error) = variable_error {
                        entry["ok"] = json!(false);
                        entry["error"] = json!({"code":error.code,"message":error.message});
                        entry.as_object_mut().map(|object| object.remove("result"));
                        failed += 1;
                        step_results.push(entry);
                        if should_stop_plan(true, stop_on_error) {
                            stopped_at = Some(index);
                            plan_error = Some(json!({
                                "code":error.code,
                                "message":error.message,
                                "step":index
                            }));
                            break;
                        }
                    } else {
                        step_results.push(entry);
                    }
                    if started.elapsed() >= deadline {
                        let elapsed = started.elapsed();
                        let error =
                            CommandError::plan_timeout(elapsed.as_millis() as u64, deadline_ms);
                        stopped_at = Some(index);
                        plan_error = Some(json!({
                            "code":error.code,
                            "message":error.message,
                            "step":index
                        }));
                        break;
                    }
                }
                Err(error) => {
                    if error.code == "CANCELLED" {
                        let completed_before = completed_plan_steps(&step_results);
                        let effects = index > 0 || nautaz_protocol::plan_step_has_effects(step);
                        let at = error
                            .details
                            .as_ref()
                            .and_then(|details| details.get("cancelledAt"))
                            .and_then(Value::as_str)
                            .unwrap_or("step")
                            .to_string();
                        cancelled = true;
                        cancelled_at = Some(at.clone());
                        stopped_at = Some(index);
                        step_results.push(json!({
                            "index":index,
                            "op":step.op_name(),
                            "ok":false,
                            "error":nautaz_protocol::plan_step_error(&error),
                            "durationMs":duration_ms
                        }));
                        plan_error = Some(json!({
                            "code":"PLAN_CANCELLED",
                            "message":"plan cancelled",
                            "step":index,
                            "completedSteps":completed_before,
                            "effectsMayHaveApplied":effects,
                            "cancelledAt":at
                        }));
                        break;
                    }
                    failed += 1;
                    // Spec 023 R11: the step keeps its (already redacted) error details.
                    step_results.push(json!({
                        "index":index,
                        "op":step.op_name(),
                        "ok":false,
                        "error":nautaz_protocol::plan_step_error(&error),
                        "durationMs":duration_ms
                    }));
                    if started.elapsed() >= deadline {
                        let elapsed = started.elapsed();
                        let timeout =
                            CommandError::plan_timeout(elapsed.as_millis() as u64, deadline_ms);
                        stopped_at = Some(index);
                        plan_error = Some(json!({
                            "code":timeout.code,
                            "message":timeout.message,
                            "step":index
                        }));
                        break;
                    }
                    if should_stop_plan(true, stop_on_error) {
                        stopped_at = Some(index);
                        let mut stop = nautaz_protocol::plan_step_error(&error);
                        stop["step"] = json!(index);
                        plan_error = Some(stop);
                        break;
                    }
                }
            }
        }

        let mut response = json!({
            "completed":stopped_at.is_none() && failed == 0,
            "stoppedAt":stopped_at,
            "steps":step_results,
            "variables":plan_result_variables(&inputs, &variables),
            "deadlineMs":deadline_ms,
            "stopOnError":stop_on_error,
            "failedSteps":failed
        });
        if cancelled {
            response["cancelled"] = json!(true);
            response["cancelledAt"] = json!(cancelled_at);
            response["completedSteps"] = json!(completed_plan_steps(&step_results));
            response["effectsMayHaveApplied"] = json!(
                completed_plan_steps(&step_results) > 0
                    || plan_error
                        .as_ref()
                        .and_then(|error| error.get("effectsMayHaveApplied"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
            );
        }
        if let Some(error) = plan_error {
            response["planError"] = error;
        }
        Ok(response)
    }

    /// Create one live space (shared by `space.create` and F36 child popups).
    fn create_space(&mut self, viewport: Viewport) -> Result<String, CommandError> {
        self.create_space_on(viewport, None)
    }

    /// Spec 042-B: a popup child of a space opened on a QA profile runs on the opener's
    /// request context (same cookies and storage, so a sign-in popup sees the session);
    /// it is not a second claim of the profile and it closes with its opener.
    fn create_popup_space(
        &mut self,
        viewport: Viewport,
        opener: &str,
    ) -> Result<String, CommandError> {
        let inherited = self.pages.get(opener).and_then(|page| {
            let profile = page.shared.lock().unwrap().state.profile.clone()?;
            Some((profile, page.context.clone()))
        });
        match inherited {
            Some((profile, context)) => {
                self.create_space_with(viewport, Some(&profile), Some(context))
            }
            None => self.create_space(viewport),
        }
    }

    /// Spec 042-B: `profile` = a QA profile opened by the host (its lock is held there);
    /// the request context runs on its working copy `<root>/qa-profile-<name>`.
    fn create_space_on(
        &mut self,
        viewport: Viewport,
        profile: Option<&str>,
    ) -> Result<String, CommandError> {
        self.create_space_with(viewport, profile, None)
    }

    /// `inherited` = an existing request context to run on (a profile popup's opener's).
    fn create_space_with(
        &mut self,
        viewport: Viewport,
        profile: Option<&str>,
        inherited: Option<RequestContext>,
    ) -> Result<String, CommandError> {
        if self.pages.len() + self.closing.len() >= MAX_SPACES {
            return Err("Maximum 8 live/closing spaces".into());
        }
        let mut state = SpaceState::new(viewport);
        state.memory = self.memory.initial_space_memory();
        state.profile = profile.map(str::to_owned);
        let id = state.id.clone();
        let context_settings = match profile {
            Some(name) => {
                let root = nautaz_runtime::qa_profiles::browser_root().ok_or_else(|| {
                    CommandError::new("PROFILE_UNAVAILABLE", "no browser root for QA profiles")
                })?;
                let path = nautaz_runtime::qa_profiles::working_dir(root, name);
                RequestContextSettings {
                    cache_path: CefString::from(path.to_string_lossy().as_ref()),
                    // Sign-in cookies are often session cookies: keep them too.
                    persist_session_cookies: 1,
                    ..Default::default()
                }
            }
            None => RequestContextSettings::default(),
        };
        let shared = Arc::new(Mutex::new(Surface {
            state,
            frame: SurfaceFrame::default(),
            closed: false,
            probe: ProbeChannel::default(),
            popups: Vec::new(),
            downloads_dir: self.files.downloads.join(&id),
            uploads_root: self.files.uploads.clone(),
            frame_numbers: HashMap::new(),
            frame_bindings: HashMap::new(),
            recording: Default::default(),
            favicon: Default::default(),
            security: None,
            permission_origins: Default::default(),
            state_seed: false,
            seed_navigations_through: 0,
        }));
        let mut client = PageClient::new(
            PaintHandler::new(shared.clone()),
            LoadingHandler::new(shared.clone()),
            PageDisplay::new(shared.clone()),
            LifeHandler::new(shared.clone()),
            shared.clone(),
        );
        let fresh_profile = profile.is_some() && inherited.is_none();
        let initialized = Arc::new(std::sync::atomic::AtomicBool::new(!fresh_profile));
        let mut handler = ContextReady::new(initialized.clone());
        // Spec 042-B: a context on disk makes Chromium create a profile, which records a
        // `StackTrace` by walking frame pointers to the thread's stack bounds; on a
        // cooperative task's stack that walk read past it (SIGSEGV). Run it on the thread's.
        let mut context = match inherited {
            Some(context) => context,
            None => nautaz_runtime::cooperative::on_thread_stack(|| {
                request_context_create_context(
                    Some(&context_settings),
                    fresh_profile.then_some(&mut handler),
                )
            })
            .ok_or("Request context creation failed")?,
        };
        // Spec 042-B: a context on disk is a Chrome profile, created asynchronously; a
        // browser on it before `on_request_context_initialized` fails.
        let started = Instant::now();
        while !initialized.load(std::sync::atomic::Ordering::SeqCst) {
            if started.elapsed() > Duration::from_secs(10) {
                return Err(CommandError::new(
                    "PROFILE_UNAVAILABLE",
                    "the QA profile did not open within 10 s",
                ));
            }
            crate::pump::wait_pump();
            crate::pump::pause(Duration::from_millis(2));
        }
        let info = WindowInfo {
            windowless_rendering_enabled: 1,
            ..Default::default()
        };
        let settings = BrowserSettings {
            windowless_frame_rate: DEFAULT_FRAME_RATE,
            ..Default::default()
        };
        // Same reason as the context above: native creation code may walk the stack.
        let browser = nautaz_runtime::cooperative::on_thread_stack(|| {
            browser_host_create_browser_sync(
                Some(&info),
                Some(&mut client),
                Some(&"about:blank".into()),
                Some(&settings),
                None,
                Some(&mut context),
            )
        })
        .ok_or("Browser creation failed")?;
        self.pages.insert(
            id.clone(),
            Page {
                browser,
                context,
                shared,
            },
        );
        self.memory.request_now();
        Ok(id)
    }
    /// F36: apply each queued popup request under its opener's policy, then expire
    /// manual dialogs whose timeout elapsed.
    fn process_page_events(&mut self) {
        let mut requests = Vec::new();
        for (id, page) in &self.pages {
            let mut surface = page.shared.lock().unwrap();
            for request in surface.popups.drain(..) {
                requests.push((id.clone(), request));
            }
        }
        for (opener, request) in requests {
            let Some((policies, viewport)) = self.pages.get(&opener).map(|page| {
                let surface = page.shared.lock().unwrap();
                (surface.state.policies, surface.state.viewport.clone())
            }) else {
                continue;
            };
            let live = self.pages.len() + self.closing.len();
            let (result, child_space, reason) =
                match decide_popup(policies.popups, &request.url, live, MAX_SPACES) {
                    PopupDecision::Child => match self.create_popup_space(viewport, &opener) {
                        Ok(child) => {
                            let page = &self.pages[&child];
                            {
                                let mut surface = page.shared.lock().unwrap();
                                surface.state.policies = policies;
                                surface.state.opener_space = Some(opener.clone());
                            }
                            match perform_navigate(page, &request.url) {
                                Ok(_) => ("child", Some(child), None),
                                Err(error) => ("child", Some(child), Some(error.code)),
                            }
                        }
                        Err(error) => (
                            "blocked",
                            None,
                            Some(format!("CREATE_FAILED: {}", error.message)),
                        ),
                    },
                    PopupDecision::SameSpace => {
                        match perform_navigate(&self.pages[&opener], &request.url) {
                            Ok(_) => ("sameSpace", None, None),
                            Err(error) => ("blocked", None, Some(error.code)),
                        }
                    }
                    PopupDecision::Blocked(reason) => ("blocked", None, Some(reason)),
                };
            let event = PopupEvent {
                timestamp_ms: unix_time_ms(),
                url: redact_url(&request.url),
                disposition: request.disposition.to_string(),
                target_name: request.target_name,
                user_gesture: request.user_gesture,
                policy: policies.popups.as_str().to_string(),
                result: result.to_string(),
                child_space,
                reason,
            };
            if let Some(page) = self.pages.get(&opener) {
                page.shared.lock().unwrap().state.popup_events.push(event);
            }
        }
        let now = unix_time_ms();
        for page in self.pages.values() {
            let expired = page
                .shared
                .lock()
                .unwrap()
                .state
                .dialog
                .as_ref()
                .is_some_and(|dialog| now >= dialog.timeout_at);
            if expired {
                let _ = close_dialog(&page.shared, false, None, "timeout");
            }
        }
    }
    /// F38: run the command and, when its space has an active evidence session, record
    /// it (redacted), the page events it produced and an optional frame.
    /// Every command result and error leaves through the value-based secret scrub (B4/B5/B6):
    /// the union of all live spaces' tracked secrets, so multi-space outputs are covered.
    pub fn execute(&mut self, c: Command) -> Result<Value, CommandError> {
        let decoration = layout::LayoutDecoration::of(&c);
        let mut result = self.execute_recorded(c);
        if let Ok(value) = result.as_mut() {
            self.layout_decorate(&decoration, value);
        }
        self.scrub_secrets(result)
    }
    /// Spec 014: a read-only command run by the desktop inspector (`meta`, `metrics`):
    /// same validation, probes and secret scrub, but never an evidence entry. Mutating
    /// commands are refused: the inspector only observes.
    pub fn execute_observe(&mut self, c: Command) -> Result<Value, CommandError> {
        // Spec 051: `insights` as a plain read (no CrUX call, nothing saved or compared).
        let plain_insights = matches!(&c, Command::Insights(q)
            if !q.crux && q.save.is_none() && q.against.is_none());
        if !plain_insights
            && !matches!(
                c,
                Command::Meta(_) | Command::Metrics { .. } | Command::Status { .. }
            )
        {
            return Err(CommandError::new(
                "UNSUPPORTED_ACTION",
                "the inspector only runs read-only commands",
            ));
        }
        let result = self.execute_inner(c);
        self.scrub_secrets(result)
    }
    fn scrub_secrets(&self, result: Result<Value, CommandError>) -> Result<Value, CommandError> {
        let mut secrets = SecretValues::default();
        for page in self.pages.values() {
            secrets.extend_from(&page.shared.lock().unwrap().state.secrets);
        }
        if secrets.is_empty() {
            return result;
        }
        match result {
            Ok(mut value) => {
                secrets.scrub_value(&mut value);
                Ok(value)
            }
            Err(mut error) => {
                error.message = secrets.scrub(&error.message);
                if let Some(details) = error.details.as_mut() {
                    secrets.scrub_value(details);
                }
                Err(error)
            }
        }
    }
    fn execute_recorded(&mut self, c: Command) -> Result<Value, CommandError> {
        if self.evidence.values().all(|r| !r.active()) || matches!(c, Command::Evidence { .. }) {
            return self.execute_inner(c);
        }
        let wire = serde_json::to_value(&c).unwrap_or(Value::Null);
        let Some(space) = wire["params"]["space"]
            .as_str()
            .map(str::to_string)
            .or_else(|| self.layout_evidence_space(&c))
            .filter(|space| {
                self.evidence
                    .get(space)
                    .is_some_and(EvidenceRecorder::active)
            })
        else {
            return self.execute_inner(c);
        };
        let op = wire["method"].as_str().unwrap_or_default().to_string();
        self.harvest_evidence(&space);
        let baseline = self
            .pages
            .get(&space)
            .map_or(0, |p| p.shared.lock().unwrap().frame.generation);
        let started = Instant::now();
        let (started_mono, started_unix) = (monotonic_ms(), unix_time_ms());
        let result = self.execute_inner(c);
        let duration = started.elapsed().as_millis() as u64;
        let navigation_id = self
            .pages
            .get(&space)
            .map(|p| p.shared.lock().unwrap().state.navigation_id);
        let Some(recorder) = self.evidence.get_mut(&space) else {
            return result;
        };
        let seq = recorder.record_command(
            &op,
            &wire["params"],
            result.as_ref().map(|_| ()).map_err(|e| e.code.as_str()),
            duration,
            navigation_id,
            started_mono,
            started_unix,
        );
        // Spec 023 R13: assertions keep their (redacted) expected/actual in the timeline.
        if let Some(seq) = seq
            && op == "expect"
            && let Some(assertion) = nautaz_protocol::expect_evidence_assertion(result.as_ref())
        {
            recorder.record_assertion(seq, assertion);
        }
        // Spec 027: evaluate keeps size + hash, state path + counts + hash (never contents).
        if let Some(seq) = seq
            && let Ok(value) = result.as_ref()
            && let Some(data) = nautaz_protocol::evidence_result_data(&op, value)
        {
            recorder.record_data(seq, data);
        }
        if let Some(seq) = seq
            && result.is_ok()
            && nautaz_protocol::evidence_command_has_effects(&op, &wire["params"])
            && recorder.config.capture_frames
        {
            self.capture_evidence_frame(&space, seq, baseline);
        }
        // Spec 050 (V01): the page after every mutating command (also a failed one: what
        // the page showed is what explains the failure).
        if let Some(seq) = seq
            && nautaz_protocol::evidence_command_has_effects(&op, &wire["params"])
            && self
                .evidence
                .get(&space)
                .is_some_and(|r| r.config.capture_snapshots)
        {
            self.capture_evidence_snapshot(&space, seq);
        }
        self.harvest_evidence(&space);
        result
    }
    /// Spec 050 (V01): visible text and the compact AX rows of the page, redacted (form
    /// values never read; known secrets scrubbed) and bounded by the session's limits. The
    /// snapshot baselines of `snapshot delta` are not touched.
    fn capture_evidence_snapshot(&mut self, space: &str, seq: u64) {
        let (Some(page), Some(recorder)) = (self.pages.get(space), self.evidence.get_mut(space))
        else {
            return;
        };
        if let Err(reason) = recorder.snapshot_slot() {
            recorder.drop_snapshot(seq, reason);
            return;
        }
        let text_query = TextQuery {
            space: space.to_string(),
            max_chars: (nautaz_protocol::MAX_EVIDENCE_SNAPSHOT_TEXT_CHARS as u32 + 1)
                .min(nautaz_protocol::MAX_CONTENT_MAX_CHARS),
            ..TextQuery::default()
        };
        let text = take_text(page, &text_query).map(|mut text| {
            let surface = page.shared.lock().unwrap();
            let status = surface.state.to_json(surface.frame.generation);
            text["url"] = status["url"].clone();
            text["title"] = status["title"].clone();
            text
        });
        let ax_query = SnapshotQuery {
            mode: SnapshotMode::Ax,
            interactive_only: true,
            include_values: false,
            limit: nautaz_protocol::MAX_EVIDENCE_SNAPSHOT_AX_ROWS as u32 + 1,
            ..SnapshotQuery::default()
        };
        let ax = ax::collect_ax_snapshot(page, &ax_query).map(|collection| {
            build_snapshot_window(
                collection.nodes,
                &ax_query,
                collection.scan,
                MAX_SNAPSHOT_BYTES,
            )
        });
        if let (Err(text_error), Err(_)) = (&text, &ax) {
            recorder.drop_snapshot(seq, &text_error.code);
            return;
        }
        let mut snapshot = nautaz_protocol::evidence_page_snapshot(
            text.as_ref().map_err(|e| e.code.as_str()),
            ax.as_ref().map_err(|e| e.code.as_str()),
        );
        page.shared
            .lock()
            .unwrap()
            .state
            .secrets
            .scrub_value(&mut snapshot);
        recorder.attach_snapshot(seq, snapshot);
    }
    fn harvest_evidence(&mut self, space: &str) {
        // Spec 051 (E02): the timeline gets stacks resolved by same-origin/inline maps.
        if self
            .evidence
            .get(space)
            .is_some_and(EvidenceRecorder::active)
        {
            self.resolve_console_stacks(space, None);
        }
        let (Some(page), Some(recorder)) = (self.pages.get(space), self.evidence.get_mut(space))
        else {
            return;
        };
        let surface = page.shared.lock().unwrap();
        let status = surface.state.to_json(surface.frame.generation);
        recorder.harvest(
            &status,
            surface.state.console.messages(),
            surface.state.console.dropped(),
            monotonic_ms(),
            unix_time_ms(),
        );
    }
    fn capture_evidence_frame(&mut self, space: &str, seq: u64, baseline: u64) {
        let (Some(page), Some(recorder)) = (self.pages.get(space), self.evidence.get_mut(space))
        else {
            return;
        };
        if let Err(reason) = recorder.frame_slot() {
            recorder.drop_frame(reason);
            return;
        }
        // Let the effect paint (bounded); a dialog or a no-op may never repaint.
        let _ = wait_for_fresh_frame(page, baseline, Duration::from_millis(600), None);
        let image = match capture_frame(page, None) {
            Ok((image, _)) => image,
            Err(error) => {
                recorder.drop_frame(&error.code);
                return;
            }
        };
        let relative = format!("frames/{seq:06}.png");
        let path = evidence_dir(&recorder.id).join(&relative);
        let written = path
            .parent()
            .map(std::fs::create_dir_all)
            .unwrap_or(Ok(()))
            .map_err(|error| CommandError::from(error.to_string()))
            .and_then(|_| write_png(&image, &path));
        if written.is_err() {
            recorder.drop_frame("writeFailed");
            return;
        }
        let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
        if !recorder.attach_frame(seq, &relative, bytes) {
            let _ = std::fs::remove_file(&path);
        }
    }
    fn evidence_command(
        &mut self,
        space: String,
        action: String,
        config: EvidenceConfig,
        lease: Option<String>,
        report: nautaz_protocol::ReportExportRequest,
    ) -> Result<Value, CommandError> {
        if let Some(page) = self.pages.get(&space) {
            if action != "status" && action != "exportPreview" {
                page.shared
                    .lock()
                    .unwrap()
                    .state
                    .check_lease(lease.as_deref(), unix_time_ms())?;
            }
        } else {
            return Err("Unknown space".into());
        }
        let no_session = || {
            CommandError::new(
                "NO_EVIDENCE",
                "No evidence session in this space; start one with action start",
            )
        };
        match action.as_str() {
            "start" => {
                if self
                    .evidence
                    .get(&space)
                    .is_some_and(EvidenceRecorder::active)
                {
                    return Err(CommandError::new(
                        "EVIDENCE_ACTIVE",
                        "An evidence session is already recording this space; stop it first",
                    ));
                }
                let id = uuid::Uuid::new_v4().to_string();
                let mut recorder = EvidenceRecorder::new(
                    id,
                    space.clone(),
                    config,
                    unix_time_ms(),
                    monotonic_ms(),
                );
                {
                    let surface = self.pages[&space].shared.lock().unwrap();
                    let status = surface.state.to_json(surface.frame.generation);
                    recorder.baseline(
                        &status,
                        surface.state.console.messages(),
                        surface.state.console.dropped(),
                    );
                }
                let mut summary = recorder.summary();
                summary["dir"] = json!(evidence_dir(&recorder.id));
                self.evidence.insert(space, recorder);
                Ok(summary)
            }
            "stop" => {
                self.harvest_evidence(&space);
                let recorder = self.evidence.get_mut(&space).ok_or_else(no_session)?;
                if !recorder.active() {
                    return Err(CommandError::new(
                        "EVIDENCE_NOT_ACTIVE",
                        "The evidence session of this space is already stopped",
                    ));
                }
                recorder.stop(unix_time_ms());
                Ok(recorder.summary())
            }
            "status" => {
                self.harvest_evidence(&space);
                let recorder = self.evidence.get(&space).ok_or_else(no_session)?;
                Ok(recorder.summary())
            }
            // Spec 044-A: the manifest of the report, nothing written.
            "exportPreview" => self.evidence_export_preview(&space, &report),
            "export" if !report.is_empty() => {
                let mut summary = self.evidence_export_report(&space, &report)?;
                let recorder = self.evidence.get(&space).ok_or_else(no_session)?;
                let mut out = recorder.summary();
                out["dir"] = json!(evidence_dir(&recorder.id));
                out["report"] = summary.take();
                Ok(out)
            }
            "export" => {
                self.harvest_evidence(&space);
                let recorder = self.evidence.get(&space).ok_or_else(no_session)?;
                let dir = evidence_dir(&recorder.id);
                std::fs::create_dir_all(dir.join("frames")).map_err(|error| error.to_string())?;
                let mut doc = recorder.timeline_document();
                self.pages[&space]
                    .shared
                    .lock()
                    .unwrap()
                    .state
                    .secrets
                    .scrub_value(&mut doc);
                let timeline = dir.join("timeline.json");
                let viewer = dir.join("index.html");
                let bytes = serde_json::to_vec_pretty(&doc).map_err(|error| error.to_string())?;
                std::fs::write(&timeline, bytes).map_err(|error| error.to_string())?;
                std::fs::write(&viewer, evidence_viewer_html(&doc))
                    .map_err(|error| error.to_string())?;
                let frames: Vec<PathBuf> =
                    recorder.frame_paths().iter().map(|p| dir.join(p)).collect();
                let mut summary = recorder.summary();
                summary["dir"] = json!(dir);
                summary["timeline"] = json!(timeline);
                summary["viewer"] = json!(viewer);
                summary["frames"] = json!(frames);
                summary["schema"] = json!(EVIDENCE_SCHEMA);
                summary["replayKinds"] = json!({
                    "visual": {"viewer": viewer, "timeline": timeline, "reExecutes": false},
                    "reexecution": {"pointer": "timeline.json#/reexecution/plan", "automatic": false}
                });
                // Spec 044-A: the plain export also writes the portable report (defaults:
                // share profile, saved default brand); a report failure never fails the 038
                // export.
                match self.evidence_export_report(&space, &report) {
                    Ok(report) => summary["report"] = report,
                    Err(error) => {
                        summary["reportError"] =
                            json!({"code": error.code, "message": error.message})
                    }
                }
                Ok(summary)
            }
            _ => unreachable!("validated"),
        }
    }
    fn execute_inner(&mut self, c: Command) -> Result<Value, CommandError> {
        c.validate()?;
        match c {
            Command::Capabilities => {
                let upload_limits = nautaz_runtime::artifact_dirs::upload_limits();
                Ok(ax::with_capabilities(self.storage_state_capabilities(network::with_capabilities(self.cookies_capabilities(Self::canopy_capabilities(self.with_memory_capabilities(with_pdf_capabilities(crate::recording::with_capabilities(
                    json!({"product":"Nautaz Browser","cli":"nautaz","engine":"cef","protocol":1,"stage":"S2-experimental","desktop":cfg!(feature="desktop"),"headlessNativeValidated":false,"profileMode":self.profile.mode,"profileName":self.profile.name,"commands":["space.create","space.list","space.close","space.claim","space.release","navigate","back","forward","reload","status","viewport","click","type","press","fill","clear","hover","mouseMove","wheel","drag","touch","select","scroll","scrollTo","scrollBy","screenshot","snapshot","find","audit","text","html","meta","wait","expect","act","cancel","crux","metrics","consent","dialog","policy","upload","emulation","resources","console","assets","frames","evidence","shutdown"],"maxSpaces":MAX_SPACES,"touch":{"gestures":["tap","longPress","swipe","pinch"],"delivery":"cef-send-touch-event","pointerType":"touch","maxTouchPoints":nautaz_protocol::MAX_TOUCH_POINTS,"maxSteps":nautaz_protocol::MAX_TOUCH_STEPS,"maxDurationMs":nautaz_protocol::MAX_TOUCH_DURATION_MS,"defaultLongPressMs":nautaz_protocol::DEFAULT_LONG_PRESS_MS,"featureDetectionRequiresEmulation":true,"mouseFallback":false},"emulation":{"supported":["dpr","userAgent","acceptLanguage","timezone","colorScheme","reducedMotion","touch"],"partial":[]},"consent":{"default":"off","actions":["reject","accept"],"acceptRequiresMarketing":true},"dialogs":{"default":"manual","policies":["manual","accept","dismiss"],"defaultTimeoutMs":nautaz_protocol::DEFAULT_DIALOG_TIMEOUT_MS,"types":["alert","confirm","prompt","beforeunload"]},"popups":{"default":"child","policies":["child","sameSpace","block"],"nativeWindows":false,"openerScripting":false},"downloads":{"default":"deny","policies":["deny","allow"],"dir":self.files.downloads.display().to_string(),"perSpaceSubdir":true,"defaultMaxBytes":nautaz_protocol::DEFAULT_DOWNLOAD_MAX_BYTES,"defaultQuotaBytes":nautaz_protocol::DEFAULT_DOWNLOAD_QUOTA_BYTES,"hash":"sha256","nativeDialog":false},"uploads":{"dir":self.files.uploads.display().to_string(),"mode":"armed","maxFiles":nautaz_protocol::MAX_UPLOAD_FILES,"maxFileBytes":upload_limits.max_file_bytes,"maxTotalBytes":upload_limits.max_total_bytes,"defaultMaxFileBytes":nautaz_protocol::MAX_UPLOAD_FILE_BYTES,"defaultMaxTotalBytes":nautaz_protocol::MAX_UPLOAD_TOTAL_BYTES,"minLimitBytes":nautaz_protocol::MIN_UPLOAD_LIMIT_BYTES,"maxLimitBytes":nautaz_protocol::MAX_UPLOAD_LIMIT_BYTES,"configure":"artifacts setUploadLimits","env":[nautaz_protocol::ENV_UPLOAD_MAX_FILE_BYTES,nautaz_protocol::ENV_UPLOAD_MAX_TOTAL_BYTES],"nativeDialog":false},"metrics":{"lab":true,"fieldData":false,"scopes":["page","resources","all"]},"crux":{"fieldData":true,"source":"crux","apiKeyEnv":"NAUTAZ_CRUX_API_KEY","cacheTtlMs":3600000,"allowInternal":"opt-in"},"frames":{"enumeration":"cef-frame-tree","crossOriginSnapshot":"opt-in","refFormat":"f<frame>:r<n>","maxProbedFrames":MAX_PROBED_FRAMES,"siteIsolation":true,"closedShadowRoots":false,"unsupportedRefCommands":["screenshot element","consent"]},"evidence":{"default":"off","actions":["start","stop","status","export","exportPreview"],"report":{"schema":nautaz_protocol::REPORT_SCHEMA,"formats":["html","zip","auto"],"profiles":["share","full"],"locales":["en","es"],"defaultMaxHtmlBytes":nautaz_protocol::DEFAULT_REPORT_MAX_HTML_BYTES,"sections":nautaz_protocol::REPORT_HIDEABLE_SECTIONS,"ctrf":nautaz_protocol::CTRF_SPEC_VERSION,"brands":{"builtin":nautaz_protocol::BUILTIN_BRAND_ID,"configure":"artifacts reportBrands|setReportBrand|setDefaultReportBrand","max":nautaz_protocol::MAX_SAVED_BRANDS}},"schema":EVIDENCE_SCHEMA,"replayKinds":["visual","reexecution"],"automaticReexecution":false,"maxEntries":nautaz_protocol::MAX_EVIDENCE_ENTRIES,"maxFrames":nautaz_protocol::MAX_EVIDENCE_FRAMES,"maxFrameBytes":nautaz_protocol::MAX_EVIDENCE_FRAME_BYTES,"defaultMaxFrameBytes":nautaz_protocol::DEFAULT_EVIDENCE_MAX_FRAME_BYTES},"cancellation":{"supported":true,"mode":"generation","control":"socket-listener","stdinBestEffort":true},"text":{"formats":["plain","markdown"],"links":"markdown-opt-in","cursor":"char-offset","defaultMaxChars":nautaz_protocol::DEFAULT_CONTENT_MAX_CHARS,"maxChars":nautaz_protocol::MAX_CONTENT_MAX_CHARS,"maxSourceChars":nautaz_protocol::MAX_CONTENT_SOURCE_CHARS,"frames":"same-origin-iframes+open-shadow","formValues":false},"html":{"modes":["outer","inner"],"strip":["scripts","styles","comments","svg","attributes"],"keptAttributes":nautaz_protocol::HTML_KEPT_ATTRIBUTES,"maxDepth":nautaz_protocol::MAX_HTML_DEPTH,"shadowRoots":"template-shadowrootmode-open","sensitiveValues":"dropped","untrusted":true},"meta":{"sections":["basic","meta","links","og","twitter","jsonld","headings","images","hreflang","robots","head"],"defaultExcludes":["head"],"maxLimit":nautaz_protocol::MAX_META_LIMIT,"robotsTxt":"never-fetched","xRobotsTag":"main-document-response","issueThresholds":"heuristic"},"refs":{"validity":"element-identity","strictMode":"revision","stableAcrossSnapshots":true,"uniquePerSpace":true,"rebind":false,"sharedAcrossModes":true},"snapshot":{"modes":["dom","ax"],"defaultMode":"dom","interactiveOnly":true,"interactiveRoles":nautaz_protocol::AX_INTERACTIVE_ROLES,"scopeRef":true,"delta":true,"maxBaselines":nautaz_protocol::MAX_SNAPSHOT_BASELINES,"baselinesPerParameters":nautaz_protocol::MAX_SNAPSHOT_BASELINES_PER_PARAMETERS,"parameterSets":nautaz_protocol::MAX_SNAPSHOT_PARAMETER_SETS,"axCrossOriginFrames":"frame-session","axCrossOriginFallback":"dom-js","axClosedShadowRoots":true},"find":{"modes":["dom","ax"],"locators":["role","text","selector"],"exactNameDefault":true,"nearCandidates":nautaz_protocol::MAX_LOCATOR_CANDIDATES,"defaultLimit":nautaz_protocol::DEFAULT_FIND_LIMIT,"maxLimit":nautaz_protocol::MAX_FIND_LIMIT,"nameChars":nautaz_protocol::FIND_NAME_CHARS,"readOnly":true},"expect":nautaz_protocol::expect_capability(),"audit":nautaz_protocol::audit_capability(),"pointerTargets":{"commands":["click","hover","scrollTo","drag","act click"],"forms":["ref","x/y","locator"],"locator":"role+name, name, text or selector; one visible match, else ELEMENT_NOT_FOUND (with near) or AMBIGUOUS_ELEMENT","touch":"ref or x/y"}}),
                )))))))))
            }
            Command::Memory { space } => {
                if let Some(space) = &space
                    && !self.pages.contains_key(space)
                {
                    return Err("Unknown space".into());
                }
                let guards: Vec<(String, std::sync::MutexGuard<'_, Surface>)> = self
                    .pages
                    .iter()
                    .filter(|(id, _)| space.as_ref().is_none_or(|s| s == *id))
                    .map(|(id, page)| (id.clone(), page.shared.lock().unwrap()))
                    .collect();
                Ok(self.memory.report(
                    guards
                        .iter()
                        .map(|(id, surface)| (id.clone(), &surface.state.memory))
                        .collect(),
                ))
            }
            Command::List => Ok(json!(
                self.pages
                    .values()
                    .map(|p| {
                        let s = p.shared.lock().unwrap();
                        s.state.to_json(s.frame.generation)
                    })
                    .collect::<Vec<_>>()
            )),
            Command::Create {
                viewport, profile, ..
            } => {
                let id = self.create_space_on(viewport, profile.as_deref())?;
                Ok(json!({"space":id}))
            }
            Command::Close { space, lease } => {
                {
                    let mut state = self
                        .pages
                        .get(&space)
                        .ok_or("Unknown space")?
                        .shared
                        .lock()
                        .unwrap();
                    state.state.check_lease(lease.as_deref(), unix_time_ms())?;
                }
                self.close_page(&space)
            }
            Command::Cancel { space, reason } => Ok(nautaz_runtime::cancel::cancel_result(
                &self.cancel,
                space,
                reason,
            )),
            Command::Crux {
                url,
                origin,
                form_factor,
                metrics,
                allow_internal,
            } => {
                let request = nautaz_runtime::crux::CruxRequest::new(
                    url,
                    origin,
                    &form_factor,
                    metrics,
                    allow_internal,
                )?;
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(nautaz_runtime::crux::query_cached(&request));
                });
                loop {
                    self.tick();
                    match rx.recv_timeout(Duration::from_millis(10)) {
                        Ok(result) => break result,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            break Err(CommandError::new(
                                "CRUX_UNAVAILABLE",
                                "CrUX worker stopped without a response",
                            ));
                        }
                    }
                }
            }
            Command::Metrics {
                space,
                scope,
                limit,
                since,
            } => {
                let page = self.pages.get(&space).ok_or("Unknown space")?;
                let scope = validate_metric_scope(&scope)?;
                let mut metrics = take_metrics(page, scope, limit, since)?;
                // Spec 026: emulated network/CPU timings are labelled, never mixed up.
                metrics["emulation"] =
                    network::throttling_view(&page.shared.lock().unwrap().state.emulation);
                Ok(metrics)
            }
            Command::Consent {
                space,
                action,
                reference,
                selector,
                text,
                accept_marketing,
                revision,
                lease,
            } => {
                let page = self.pages.get(&space).ok_or("Unknown space")?;
                {
                    let mut state = page.shared.lock().unwrap();
                    state.state.check_lease(lease.as_deref(), unix_time_ms())?;
                }
                let action = action.to_ascii_lowercase();
                if action == "accept" && !accept_marketing {
                    return Err(CommandError::consent_marketing_not_confirmed());
                }
                let (target, action, description, reference, selector, text) = perform_consent(
                    page,
                    &action,
                    reference.as_deref(),
                    revision,
                    selector.as_deref(),
                    text.as_deref(),
                )?;
                record_consent(page, &action, description, reference, selector, text);
                let status = page.shared.lock().unwrap().state.to_json(0);
                Ok(json!({
                    "accepted": true,
                    "action": action,
                    "target": target,
                    "clicked": true,
                    "consentEvents": status["consentEvents"],
                    "consentEventsDropped": status["consentEventsDropped"]
                }))
            }
            Command::Dialog {
                space,
                action,
                prompt_text,
                lease,
            } => {
                let page = self.pages.get(&space).ok_or("Unknown space")?;
                page.shared
                    .lock()
                    .unwrap()
                    .state
                    .check_lease(lease.as_deref(), unix_time_ms())?;
                let accept = validate_dialog_answer(&action, prompt_text.as_deref())?;
                let outcome = if accept { "accepted" } else { "dismissed" };
                let event = close_dialog(&page.shared, accept, prompt_text, outcome)?;
                Ok(json!({"accepted": true, "dialog": event}))
            }
            Command::Policy {
                space,
                dialogs,
                dialog_timeout_ms,
                popups,
                downloads,
                download_max_bytes,
                download_quota_bytes,
                routes,
                evaluate,
                state,
                heap,
                credentials,
                lease,
            } => {
                let page = self.pages.get(&space).ok_or("Unknown space")?;
                let mut surface = page.shared.lock().unwrap();
                surface
                    .state
                    .check_lease(lease.as_deref(), unix_time_ms())?;
                let policies = &mut surface.state.policies;
                if let Some(dialogs) = dialogs {
                    policies.dialogs = DialogPolicy::parse(&dialogs)?;
                }
                if let Some(timeout) = dialog_timeout_ms {
                    policies.dialog_timeout_ms = timeout;
                }
                if let Some(popups) = popups {
                    policies.popups = PopupPolicy::parse(&popups)?;
                }
                if let Some(downloads) = downloads {
                    policies.downloads = DownloadPolicy::parse(&downloads)?;
                }
                if let Some(max) = download_max_bytes {
                    policies.download_max_bytes = max;
                }
                if let Some(quota) = download_quota_bytes {
                    policies.download_quota_bytes = quota;
                }
                if let Some(routes) = routes {
                    policies.routes = nautaz_protocol::RoutePolicy::parse(&routes)?;
                }
                // Spec 027: `evaluate:allow` only in a process started with the switch.
                let evaluate = evaluate
                    .map(|evaluate| {
                        nautaz_protocol::evaluate_policy_change(self.evaluate_switches, &evaluate)
                    })
                    .transpose()?;
                let state = state
                    .map(|state| nautaz_protocol::StatePolicy::parse(&state))
                    .transpose()?;
                if let Some(evaluate) = evaluate {
                    policies.evaluate = evaluate;
                }
                if let Some(state) = state {
                    policies.state = state;
                }
                // Spec 051 (H04): heap snapshots, deny by default (never over MCP).
                if let Some(heap) = heap {
                    policies.heap = nautaz_protocol::HeapPolicy::parse(&heap)?;
                }
                // Spec 052 (C10): signing in with stored credentials, deny by default
                // (never over MCP: the MCP adapter refuses the key).
                if let Some(credentials) = credentials {
                    policies.credentials = nautaz_protocol::CredentialsPolicy::parse(&credentials)?;
                }
                let policies = *policies;
                // Spec 026: turning interception off drops every rule.
                if policies.routes == nautaz_protocol::RoutePolicy::Deny {
                    surface.state.routes.clear();
                }
                Ok(json!({"policies": policies}))
            }
            Command::Upload {
                space,
                files,
                lease,
            } => {
                let page = self.pages.get(&space).ok_or("Unknown space")?;
                let mut surface = page.shared.lock().unwrap();
                surface
                    .state
                    .check_lease(lease.as_deref(), unix_time_ms())?;
                let armed = if files.is_empty() {
                    None
                } else {
                    Some(resolve_upload_files(
                        &surface.uploads_root,
                        &files,
                        nautaz_runtime::artifact_dirs::upload_limits(),
                    )?)
                };
                let paths: Vec<String> = armed
                    .iter()
                    .flatten()
                    .map(|p| p.display().to_string())
                    .collect();
                surface.state.upload_armed = armed;
                Ok(json!({"armed": paths, "count": paths.len()}))
            }
            Command::Plan {
                space,
                lease,
                deadline_ms,
                stop_on_error,
                variables,
                steps,
                ..
            } => self.run_plan(space, lease, deadline_ms, stop_on_error, variables, steps),
            Command::Resources {
                space,
                since,
                cursor,
                limit,
                resource_type,
                status,
                url_contains,
                summary_only,
            } => {
                let page = self.pages.get(&space).ok_or("Unknown space")?;
                let state = page.shared.lock().unwrap();
                Ok(state.state.resources.query(&ResourceQuery {
                    since,
                    cursor,
                    limit,
                    resource_type,
                    status,
                    url_contains,
                    summary_only,
                }))
            }
            Command::Console {
                space,
                level,
                since,
                limit,
                clear,
                source_maps,
            } => {
                // Spec 051 (E02): resolve the stacks before reading them.
                let local = match &source_maps {
                    Some(options) => Some(Self::source_map_dir(&options.dir)?),
                    None => None,
                };
                if !self.pages.contains_key(&space) {
                    return Err("Unknown space".into());
                }
                self.resolve_console_stacks(&space, local.as_deref());
                let page = self.pages.get(&space).ok_or("Unknown space")?;
                let mut state = page.shared.lock().unwrap();
                let cleared = if clear {
                    state.state.console.clear()
                } else {
                    0
                };
                let mut result = state.state.console.query(level.as_deref(), since, limit);
                if clear {
                    result["cleared"] = json!(cleared);
                }
                Ok(result)
            }
            Command::Assets { space } => {
                let page = self.pages.get(&space).ok_or("Unknown space")?;
                take_assets(page)
            }
            Command::Frames { space } => {
                let page = self.pages.get(&space).ok_or("Unknown space")?;
                take_frames(page)
            }
            command @ Command::Evidence { .. } => {
                let request = command.report_export_request().unwrap_or_default();
                let Command::Evidence {
                    space,
                    action,
                    capture_frames,
                    max_entries,
                    max_frames,
                    max_frame_bytes,
                    capture_snapshots,
                    max_snapshots,
                    max_snapshot_bytes,
                    lease,
                    ..
                } = command
                else {
                    unreachable!()
                };
                self.evidence_command(
                    space,
                    action,
                    EvidenceConfig::new(capture_frames, max_entries, max_frames, max_frame_bytes)
                        .with_snapshots(capture_snapshots, max_snapshots, max_snapshot_bytes),
                    lease,
                    request,
                )
            }
            command @ Command::Layout { .. } => self.execute_layout(command),
            Command::Canopy(query) => self.execute_canopy(*query),
            Command::Expect(query) => self.execute_expect(*query),
            Command::Audit(query) => self.execute_audit(*query),
            Command::Cookies(query) => self.execute_cookies(*query),
            Command::Route(query) => self.execute_route(*query),
            Command::Har(query) => self.execute_har(*query),
            Command::Trace(query) => self.execute_trace(*query),
            Command::Storage(query) => self.execute_storage(*query),
            Command::State(query) => self.execute_state(*query),
            Command::Evaluate(query) => self.execute_evaluate(*query),
            command @ Command::Screenshot {
                hide_overlays: true,
                ..
            } => self.screenshot_without_overlays(command),
            command @ Command::Record { .. } => {
                // E4 for recording: a fresh space can be loaded before its first OSR paint;
                // wait for it (bounded) instead of failing `start` with NO_FRAME.
                if let Command::Record { space, action, .. } = &command
                    && action == "start"
                    && let Some(page) = self.pages.get(space)
                {
                    wait_first_frame(page, FIRST_FRAME_TIMEOUT);
                }
                let surfaces: BTreeMap<String, Shared> = self
                    .pages
                    .iter()
                    .map(|(id, page)| (id.clone(), page.shared.clone()))
                    .collect();
                crate::recording::execute(command, &surfaces)
            }
            Command::Shutdown => {
                self.close_all();
                Ok(json!({"shuttingDown":true}))
            }
            // Spec 014: the host (`HostEngine`) owns the activity log and answers it.
            Command::Activity { .. } => Err(CommandError::new(
                "UNSUPPORTED_ACTION",
                "activity is answered by the host engine",
            )),
            // Spec 051: the protocol model exists; the engine side is phase B.
            Command::Insights(query) => self.execute_insights(*query),
            Command::Heap(query) => self.execute_heap(*query),
            // Spec 052 (C04): names and origins of the user's vault, never a value.
            Command::Credentials(_) => login::credentials_list(),
            // Spec 052 (C05–C10): sign in, or write one value, with a stored credential.
            Command::Login(query) => self.execute_login(*query),
            Command::Fill {
                space,
                credential: Some(credential),
                field,
                reference,
                revision,
                lease,
                ..
            } => self.execute_credential_fill(
                &space,
                &credential,
                field,
                reference.as_deref(),
                revision,
                lease.as_deref(),
            ),
            // Spec 053: the handoff state is the host's; the engine checks the lease of
            // the agent side and reports it with the navigation.
            Command::Handoff(query) => {
                let page = self.pages.get(&query.space).ok_or("Unknown space")?;
                let mut surface = page.shared.lock().unwrap();
                let now = unix_time_ms();
                if query.requires_lease() {
                    surface.state.check_lease(query.lease.as_deref(), now)?;
                }
                let (owner, expires) = surface.state.lease_status(now);
                Ok(json!({
                    "leaseOwner": owner,
                    "leaseExpiresAt": expires,
                    "navigationId": surface.state.navigation_id,
                }))
            }
            // Spec 043-A: review groups are host state too.
            Command::Group(_) => Err(CommandError::new(
                "UNSUPPORTED_ACTION",
                "group is answered by the host engine",
            )),
            command => {
                let space = match &command {
                    Command::Navigate { space, .. }
                    | Command::Back { space, .. }
                    | Command::Forward { space, .. }
                    | Command::Reload { space, .. }
                    | Command::Claim { space, .. }
                    | Command::Release { space, .. }
                    | Command::Status { space }
                    | Command::Resize { space, .. }
                    | Command::Emulation { space, .. }
                    | Command::Click { space, .. }
                    | Command::Type { space, .. }
                    | Command::Press { space, .. }
                    | Command::Fill { space, .. }
                    | Command::Clear { space, .. }
                    | Command::Hover { space, .. }
                    | Command::MouseMove { space, .. }
                    | Command::Wheel { space, .. }
                    | Command::Drag { space, .. }
                    | Command::Touch { space, .. }
                    | Command::Select { space, .. }
                    | Command::Scroll { space, .. }
                    | Command::ScrollTo { space, .. }
                    | Command::ScrollBy { space, .. }
                    | Command::Screenshot { space, .. }
                    | Command::Snapshot { space, .. }
                    | Command::Find(FindElementsQuery { space, .. })
                    | Command::Text(TextQuery { space, .. })
                    | Command::Html(HtmlQuery { space, .. })
                    | Command::Meta(MetaQuery { space, .. })
                    | Command::Pdf(PdfQuery { space, .. })
                    | Command::Wait { space, .. }
                    | Command::Act { space, .. } => space.clone(),
                    _ => unreachable!(),
                };
                let cancel = self.cancel.clone();
                let p = self.pages.get_mut(&space).ok_or("Unknown space")?;
                if command.requires_lease() {
                    let mut state = p.shared.lock().unwrap();
                    state
                        .state
                        .check_lease(command.lease_token(), unix_time_ms())?;
                }
                let host = p.browser.host().ok_or("Missing host")?;
                let command = find::resolve_pointer_locators(p, command)?;
                match command {
                    Command::Claim { owner, ttl_ms, .. } => {
                        let token = uuid::Uuid::new_v4().to_string();
                        let expires_at = {
                            let mut state = p.shared.lock().unwrap();
                            state
                                .state
                                .claim_lease(&owner, ttl_ms, unix_time_ms(), &token)?
                        };
                        Ok(json!({"lease":token,"owner":owner,"expiresAt":expires_at}))
                    }
                    Command::Release { lease, .. } => {
                        p.shared
                            .lock()
                            .unwrap()
                            .state
                            .release_lease(&lease, unix_time_ms())?;
                        Ok(json!({"released":true}))
                    }
                    Command::Status { .. } => {
                        let s = p.shared.lock().unwrap();
                        Ok(s.state.to_json(s.frame.generation))
                    }
                    Command::Navigate { url, .. } => perform_navigate(p, &url),
                    Command::Back { .. } => {
                        p.browser.go_back();
                        Ok(json!({"accepted":true}))
                    }
                    Command::Forward { .. } => {
                        p.browser.go_forward();
                        Ok(json!({"accepted":true}))
                    }
                    Command::Reload { .. } => {
                        p.browser.reload();
                        Ok(json!({"accepted":true}))
                    }
                    Command::Resize { viewport, .. } => {
                        resize_page(p, viewport)?;
                        Ok(json!({"accepted":true}))
                    }
                    Command::Emulation {
                        dpr,
                        user_agent,
                        accept_language,
                        timezone,
                        color_scheme,
                        reduced_motion,
                        touch,
                        forced_colors,
                        contrast,
                        reduced_transparency,
                        vision_deficiency,
                        clear,
                        network,
                        cpu_throttling,
                        geolocation,
                        permissions,
                        reset,
                        ..
                    } => {
                        if reset {
                            reset_emulation(&host)?;
                            network::reset_environment(p)?;
                            settle_devtools();
                            p.shared.lock().unwrap().state.emulation.reset();
                        } else {
                            let patch = EmulationState {
                                dpr,
                                user_agent,
                                accept_language,
                                timezone,
                                color_scheme,
                                reduced_motion,
                                touch,
                                forced_colors,
                                contrast,
                                reduced_transparency,
                                vision_deficiency,
                                ..Default::default()
                            };
                            let viewport = p.shared.lock().unwrap().state.viewport.clone();
                            apply_emulation(&host, &patch, viewport)?;
                            // Spec 043 R05: simulations are applied from the merged state
                            // (media features as one complete list) and removable one by
                            // one with `clear`; nothing is written to the profile.
                            let merged = {
                                let mut shared = p.shared.lock().unwrap();
                                let previous_vision =
                                    shared.state.emulation.vision_deficiency.clone();
                                merge_emulation(&mut shared.state.emulation, &patch);
                                nautaz_protocol::clear_simulations(
                                    &mut shared.state.emulation,
                                    &clear,
                                );
                                (shared.state.emulation.clone(), previous_vision)
                            };
                            let media_touched = clear.iter().any(|field| {
                                nautaz_protocol::simulation(field)
                                    .is_some_and(|s| s.media_feature.is_some())
                            }) || patch.color_scheme.is_some()
                                || patch.reduced_motion.is_some()
                                || patch.forced_colors.is_some()
                                || patch.contrast.is_some()
                                || patch.reduced_transparency.is_some();
                            if media_touched {
                                set_media(&host, &merged.0)?;
                            }
                            if merged.0.vision_deficiency != merged.1 {
                                set_vision_deficiency(
                                    &host,
                                    merged.0.vision_deficiency.as_deref(),
                                )?;
                            }
                            let own_agent = p
                                .shared
                                .lock()
                                .unwrap()
                                .state
                                .emulation
                                .user_agent
                                .is_none();
                            if let Some(language) = patch.accept_language.as_deref()
                                && own_agent
                            {
                                network::align_navigator_language(p, language)?;
                            }
                            network::apply_environment(
                                p,
                                nautaz_protocol::EnvironmentPatch {
                                    network,
                                    cpu_throttling,
                                    geolocation,
                                    permissions,
                                },
                            )?;
                            settle_devtools();
                        }
                        let emulation = p.shared.lock().unwrap().state.emulation.clone();
                        Ok(json!({"accepted":true,"emulation":emulation}))
                    }
                    Command::Click {
                        x,
                        y,
                        reference,
                        revision,
                        button,
                        click_count,
                        modifiers,
                        ..
                    } => perform_click(
                        p,
                        x,
                        y,
                        reference.as_deref(),
                        revision,
                        ClickOptions {
                            button,
                            click_count,
                            modifiers,
                        },
                    ),
                    Command::Type {
                        text,
                        reference,
                        revision,
                        ..
                    } => perform_type(p, &text, reference.as_deref(), revision),
                    Command::Press { key, .. } => perform_press(p, &key),
                    Command::Fill {
                        text,
                        reference,
                        revision,
                        ..
                    } => perform_fill(
                        p,
                        text.as_deref().unwrap_or_default(),
                        reference.as_deref(),
                        revision,
                    ),
                    Command::Clear {
                        reference,
                        revision,
                        ..
                    } => perform_clear(p, reference.as_deref(), revision),
                    Command::Hover {
                        x,
                        y,
                        reference,
                        revision,
                        ..
                    } => perform_hover(p, x, y, reference.as_deref(), revision),
                    Command::MouseMove {
                        x, y, modifiers, ..
                    } => perform_mouse_move(p, x, y, modifiers),
                    Command::Wheel {
                        x,
                        y,
                        delta_x,
                        delta_y,
                        modifiers,
                        ..
                    } => perform_wheel(p, x, y, delta_x, delta_y, modifiers),
                    Command::Drag {
                        from,
                        to,
                        steps,
                        button,
                        modifiers,
                        revision,
                        ..
                    } => perform_drag(p, &from, &to, steps, button, modifiers, revision),
                    Command::Touch { gesture, .. } => {
                        let context = CancelContext::new(cancel.clone(), &space);
                        perform_touch(p, &gesture, Some(&context))
                    }
                    Command::Select {
                        reference,
                        revision,
                        value,
                        label,
                        ..
                    } => {
                        perform_select(p, &reference, revision, value.as_deref(), label.as_deref())
                    }
                    Command::ScrollTo {
                        x,
                        y,
                        reference,
                        edge,
                        revision,
                        ..
                    } => perform_scroll_to(p, x, y, reference.as_deref(), edge, revision),
                    Command::ScrollBy { dx, dy, .. } => perform_scroll_by(p, dx, dy),
                    command @ Command::Snapshot { .. } => {
                        let query = command.snapshot_query().expect("snapshot query");
                        take_snapshot(p, &query)
                    }
                    Command::Find(query) => find::take_find(p, &query),
                    Command::Text(query) => take_text(p, &query),
                    Command::Html(query) => take_html(p, &query),
                    Command::Meta(query) => take_meta(p, &query),
                    Command::Pdf(query) => {
                        let context = CancelContext::new(cancel.clone(), &space);
                        take_pdf(p, &host, &query, &context)
                    }
                    Command::Wait {
                        condition,
                        timeout_ms,
                        poll_ms,
                        ..
                    } => {
                        let context = CancelContext::new(cancel.clone(), &space);
                        wait_for_condition(
                            p,
                            &condition,
                            Duration::from_millis(timeout_ms),
                            Duration::from_millis(poll_ms.unwrap_or(DEFAULT_POLL_MS)),
                            Some(&context),
                        )
                    }
                    Command::Act {
                        action,
                        wait,
                        timeout_ms,
                        include,
                        ..
                    } => {
                        let context = CancelContext::new(cancel.clone(), &space);
                        perform_act(
                            p,
                            &action,
                            wait.as_ref(),
                            timeout_ms,
                            &include,
                            Some(&context),
                        )
                    }
                    Command::Scroll { delta_y, .. } => {
                        let s = p.shared.lock().unwrap();
                        let event = MouseEvent {
                            x: (s.state.viewport.width / 2) as i32,
                            y: (s.state.viewport.height / 2) as i32,
                            modifiers: 0,
                        };
                        drop(s);
                        host.send_mouse_wheel_event(Some(&event), 0, delta_y);
                        mark_input(
                            p,
                            nautaz_protocol::InputMark::Wheel {
                                x: event.x,
                                y: event.y,
                                dx: 0,
                                dy: delta_y,
                            },
                        );
                        Ok(json!({"accepted":true,"positiveDelta":"up"}))
                    }
                    Command::Screenshot {
                        mode,
                        reference,
                        revision,
                        clip,
                        cursor,
                        format: _,
                        min_generation,
                        ..
                    } => take_screenshot(
                        p,
                        mode,
                        reference.as_deref(),
                        revision,
                        clip.as_ref(),
                        cursor,
                        min_generation,
                    ),
                    _ => unreachable!(),
                }
            }
        }
    }
}
impl nautaz_runtime::BrowserEngine for Engine {
    fn tick(&mut self) {
        Engine::tick(self)
    }

    /// Spec 053: a handoff transition joins `status.handoffEvents` and, with an active
    /// evidence session, the timeline right away.
    fn record_handoff_event(&mut self, space: &str, event: Value) {
        let Some(page) = self.pages.get(space) else {
            return;
        };
        page.shared.lock().unwrap().state.handoff_events.push(event);
        self.harvest_evidence(space);
    }

    /// Spec 053 (H07): the live lease of a space, lent by the host to the person.
    fn handoff_lease(&mut self, space: &str) -> Option<String> {
        let page = self.pages.get(space)?;
        let surface = page.shared.lock().unwrap();
        surface.state.lease_token(unix_time_ms()).map(str::to_owned)
    }

    fn execute(&mut self, command: Command) -> Result<Value, CommandError> {
        Engine::execute(self, command)
    }

    fn close_all(&mut self) {
        Engine::close_all(self)
    }

    fn closing_done(&self) -> bool {
        Engine::closing_done(self)
    }

    /// Spec 014: the redacted status view straight from the space state (no evidence).
    fn observe_status(&mut self, space: &str) -> Result<Value, CommandError> {
        let page = self.pages.get(space).ok_or("Unknown space")?;
        let surface = page.shared.lock().unwrap();
        Ok(surface.state.to_json(surface.frame.generation))
    }

    fn sync_sample(
        &mut self,
        space: &str,
        scroll: bool,
    ) -> Result<nautaz_runtime::SyncSample, CommandError> {
        self.group_sync_sample(space, scroll)
    }

    fn scroll_follow(
        &mut self,
        apply: &nautaz_protocol::ScrollApply,
    ) -> Result<nautaz_runtime::ScrollFollow, CommandError> {
        self.group_scroll_follow(apply)
    }
}

// Spec 042-B: signals that a QA profile's request context finished initializing.
wrap_request_context_handler! {
    struct ContextReady {
        ready: Arc<std::sync::atomic::AtomicBool>,
    }
    impl RequestContextHandler {
        fn on_request_context_initialized(&self, _request_context: Option<&mut RequestContext>) {
            self.ready.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
}
