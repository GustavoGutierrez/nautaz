// Spec 015: Canopy runtime, injected into the page's main world by Nautaz.
// Native port of the tools of Canopy Ruler (MIT, Gustavo Gutiérrez).
//
// Rules (all differences from the extension are deliberate):
// - Everything lives in ONE closed shadow root attached to <html>; page CSS cannot reach it
//   and the walkers of snapshot/text/html never see inside it.
// - DOM APIs only: no innerHTML, no inline <style> text, no eval. Styles go through the
//   CSSOM (`style.setProperty`), which CSP and Trusted Types allow.
// - pointer-events:none everywhere: overlays never intercept agent or human input.
// - Page elements are never mutated (no data-* attributes); elements are tracked by WeakRef.
// - The host owns the state (`scene`); disabling one layer never wipes another.
// - Listeners exist only while a layer needs them (scroll/resize), and are removed after.
//
// The wrapping probe calls `(RUNTIME)(window, document, version)` once per document and
// then `api.run(options)` with `api.h` set to the probe helpers (refs, geometry, roles).
(function (window, document, VERSION) {
  'use strict';
  const SVG = 'http://www.w3.org/2000/svg';
  const FONT = 'Manrope, "Segoe UI", system-ui, sans-serif';
  const MONO = 'ui-monospace, SFMono-Regular, Consolas, "Liberation Mono", monospace';
  const st = {
    host: null, root: null, base: null, doc: null, view: null,
    docSvg: null, viewSvg: null, groups: {}, grid: null, rulersCanvas: null, xrayCanvas: null,
    bpLayer: null, scene: null, palette: null, items: [], marks: [], xray: null,
    listening: false, raf: 0, hidden: false, fontTarget: null, laser: [], styleTargets: [],
    cascadeTarget: null, placed: {}, soft: {}, layer: 'docMarks', refCanvas: null, refImage: null
  };
  const api = { v: VERSION, h: null };

  // ---------- DOM helpers ----------
  const css = (node, styles) => {
    for (const key in styles) node.style.setProperty(key, String(styles[key]), 'important');
    return node;
  };
  const div = (parent, styles) => {
    const node = document.createElement('div');
    css(node, Object.assign({ position: 'absolute', margin: '0', padding: '0', border: '0', 'box-sizing': 'border-box', 'pointer-events': 'none' }, styles || {}));
    if (parent) parent.appendChild(node);
    return node;
  };
  const svg = (tag, attrs, parent) => {
    const node = document.createElementNS(SVG, tag);
    for (const key in attrs) if (attrs[key] !== undefined && attrs[key] !== null) node.setAttribute(key, String(attrs[key]));
    if (parent) parent.appendChild(node);
    return node;
  };
  const clear = (node) => { while (node && node.firstChild) node.removeChild(node.firstChild); };
  const rgba = (hex, alpha) => {
    const h = String(hex || '#000').replace('#', '');
    const full = h.length <= 4 ? h.split('').map((c) => c + c).join('') : h;
    const r = parseInt(full.slice(0, 2), 16), g = parseInt(full.slice(2, 4), 16), b = parseInt(full.slice(4, 6), 16);
    const a = full.length >= 8 ? parseInt(full.slice(6, 8), 16) / 255 : 1;
    return 'rgba(' + r + ',' + g + ',' + b + ',' + (a * (alpha === undefined ? 1 : alpha)).toFixed(3) + ')';
  };
  const round = (v) => Math.round(v * 100) / 100;
  const px = (v) => { const r = round(v); return (Number.isInteger(r) ? r : r) + 'px'; };

  // ---------- host ----------
  const ensureHost = () => {
    if (!st.host) {
      const host = document.createElement('nautaz-canopy');
      css(host, { all: 'initial' });
      css(host, {
        position: 'fixed', top: '0', left: '0', width: '100vw', height: '100vh', margin: '0', padding: '0',
        border: '0', overflow: 'hidden', 'z-index': '2147483647', 'pointer-events': 'none', display: 'block',
        contain: 'strict', background: 'transparent', opacity: '1', transform: 'none', filter: 'none'
      });
      const root = host.attachShadow({ mode: 'closed' });
      st.host = host; st.root = root;
      st.base = div(root, { inset: '0', overflow: 'hidden' });
      // Document-anchored layer: moved by -scroll on every scroll event (fixed host, so it
      // never extends the page's scrollable area).
      st.doc = div(st.base, { left: '0', top: '0', width: '0', height: '0', overflow: 'visible', 'transform-origin': '0 0' });
      st.view = div(st.base, { inset: '0', overflow: 'hidden' });
      st.grid = div(st.view, { inset: '0', display: 'none' });
      st.bpLayer = div(st.view, { inset: '0', display: 'none' });
      st.xrayCanvas = document.createElement('canvas');
      css(st.xrayCanvas, { position: 'absolute', left: '0', top: '0', display: 'none', 'pointer-events': 'none' });
      st.view.appendChild(st.xrayCanvas);
      st.refCanvas = document.createElement('canvas');
      css(st.refCanvas, { position: 'absolute', left: '0', top: '0', display: 'none', 'pointer-events': 'none' });
      st.doc.appendChild(st.refCanvas);
      st.docSvg = svg('svg', { width: '1', height: '1', overflow: 'visible' }, st.doc);
      css(st.docSvg, { position: 'absolute', left: '0', top: '0', overflow: 'visible', 'pointer-events': 'none' });
      st.viewSvg = svg('svg', { width: '100%', height: '100%' }, st.view);
      css(st.viewSvg, { position: 'absolute', left: '0', top: '0', width: '100%', height: '100%', overflow: 'visible', 'pointer-events': 'none' });
      for (const [name, parent] of [['docRulers', st.docSvg], ['docDrawings', st.docSvg], ['docMarks', st.docSvg],
        ['viewRulers', st.viewSvg], ['viewDrawings', st.viewSvg], ['viewMarks', st.viewSvg], ['laser', st.viewSvg]]) {
        st.groups[name] = svg('g', {}, parent);
      }
      st.rulersCanvas = document.createElement('canvas');
      css(st.rulersCanvas, { position: 'absolute', left: '0', top: '0', display: 'none', 'pointer-events': 'none' });
      st.view.appendChild(st.rulersCanvas);
    }
    if (!st.host.isConnected && document.documentElement) document.documentElement.appendChild(st.host);
    syncScroll();
  };
  const syncScroll = () => {
    if (!st.doc) return;
    st.doc.style.setProperty('transform', 'translate(' + (-window.scrollX) + 'px,' + (-window.scrollY) + 'px)', 'important');
  };

  // ---------- geometry ----------
  const H = () => api.h;
  const viewRect = (el) => {
    const rect = el.getBoundingClientRect();
    const offset = H().frameOffset(el);
    return { x: rect.left + offset.x, y: rect.top + offset.y, width: rect.width, height: rect.height };
  };
  const toDoc = (r) => ({ x: r.x + window.scrollX, y: r.y + window.scrollY, width: r.width, height: r.height });
  const rectJson = (r) => ({ x: round(r.x), y: round(r.y), width: round(r.width), height: round(r.height) });
  const deepFind = (selector) => {
    try { document.createDocumentFragment().querySelector(selector); } catch (_) { throw new Error('INVALID_SELECTOR:' + selector); }
    const direct = document.querySelector(selector);
    if (direct) return direct;
    for (const root of H().deepRoots(document)) {
      const found = root.querySelector(selector);
      if (found) return found;
    }
    return null;
  };
  const hitAt = (x, y) => {
    let el = H().deepHit(document, x, y);
    let ox = 0, oy = 0;
    for (let level = 0; el && el.tagName === 'IFRAME' && level < 8; level++) {
      let inner = null;
      try { inner = el.contentDocument; } catch (_) { inner = null; }
      if (!inner) break;
      const r = el.getBoundingClientRect();
      ox += r.left + (el.clientLeft || 0); oy += r.top + (el.clientTop || 0);
      const next = H().deepHit(inner, x - ox, y - oy);
      if (!next) break;
      el = next;
    }
    return el;
  };
  // `{ref, revision}` | `{selector}` | `{x, y}` (viewport) -> { el, point? }
  const resolve = (target) => {
    if (target.ref !== undefined && target.ref !== null) {
      return { el: H().resolveRef(target.ref, target.revision === undefined ? null : target.revision) };
    }
    if (target.selector !== undefined && target.selector !== null) {
      const el = deepFind(target.selector);
      if (!el) throw new Error('NO_MATCH:' + target.selector);
      return { el };
    }
    const el = hitAt(target.x, target.y);
    if (!el) throw new Error('NO_TARGET:nothing at ' + target.x + ',' + target.y);
    return { el, point: { x: target.x, y: target.y } };
  };
  const isHost = (el) => el === st.host;

  // ---------- selectors ----------
  const esc = (value) => (window.CSS && CSS.escape) ? CSS.escape(value) : String(value).replace(/[^a-zA-Z0-9_-]/g, (c) => '\\' + c);
  const unique = (root, selector) => { try { return root.querySelectorAll(selector).length === 1; } catch (_) { return false; } };
  // Generated/hashed classes (CSS-in-JS, modules) make brittle selectors: skip them.
  const stableClass = (c) => c.length <= 40 && !/^(css|sc|jsx|emotion|svelte|tw)-|[0-9a-f]{6,}|^_|__[a-z0-9]{4,}$|^\d/i.test(c) && !/[:[\]/]/.test(c);
  const selectorFor = (el) => {
    const root = el.getRootNode ? el.getRootNode() : document;
    const tag = el.localName;
    if (el.id && unique(root, '#' + esc(el.id))) return '#' + esc(el.id);
    for (const attr of ['data-testid', 'data-test', 'data-cy', 'data-qa', 'name', 'aria-label']) {
      const value = el.getAttribute(attr);
      if (value && value.length <= 80) {
        const s = tag + '[' + attr + '="' + value.replace(/["\\]/g, '\\$&') + '"]';
        if (unique(root, s)) return s;
      }
    }
    const parts = [];
    let node = el;
    for (let level = 0; node && node.nodeType === 1 && level < 12; level++) {
      if (node.id && unique(root, '#' + esc(node.id))) { parts.unshift('#' + esc(node.id)); break; }
      let part = node.localName;
      const classes = Array.from(node.classList || []).filter(stableClass).slice(0, 2);
      if (classes.length) part += '.' + classes.map(esc).join('.');
      const parent = node.parentElement;
      if (parent) {
        const same = Array.from(parent.children).filter((c) => c.localName === node.localName);
        if (same.length > 1 && !unique(parent, ':scope > ' + part)) part += ':nth-of-type(' + (same.indexOf(node) + 1) + ')';
      }
      parts.unshift(part);
      const candidate = parts.join(' > ');
      if (unique(root, candidate)) return candidate;
      if (!parent || parent === document.documentElement) break;
      node = parent;
    }
    return parts.join(' > ');
  };
  const describe = (el) => {
    const out = { tag: el.localName, ref: H().refFor(el), selector: selectorFor(el) };
    const root = el.getRootNode ? el.getRootNode() : null;
    if (root && root.host) { out.inShadow = true; out.shadowHost = selectorFor(root.host); }
    const view = el.ownerDocument && el.ownerDocument.defaultView;
    if (view && view !== window) { out.inFrame = true; try { out.frameSelector = view.frameElement ? selectorFor(view.frameElement) : null; } catch (_) { out.frameSelector = null; } }
    return out;
  };

  // ---------- colors ----------
  let colorCtx = null;
  const colorCache = new Map();
  const toRgba = (value) => {
    if (!value) return null;
    if (colorCache.has(value)) return colorCache.get(value);
    if (!colorCtx) {
      const canvas = typeof OffscreenCanvas !== 'undefined' ? new OffscreenCanvas(1, 1) : document.createElement('canvas');
      canvas.width = 1; canvas.height = 1;
      colorCtx = canvas.getContext('2d', { willReadFrequently: true });
    }
    colorCtx.clearRect(0, 0, 1, 1);
    colorCtx.fillStyle = '#000';
    colorCtx.fillStyle = value;
    colorCtx.fillRect(0, 0, 1, 1);
    const d = colorCtx.getImageData(0, 0, 1, 1).data;
    const out = [d[0], d[1], d[2], round(d[3] / 255)];
    if (colorCache.size < 512) colorCache.set(value, out);
    return out;
  };
  const composite = (fg, bg) => {
    const a = fg[3] + bg[3] * (1 - fg[3]);
    if (a <= 0) return [0, 0, 0, 0];
    const mix = (i) => (fg[i] * fg[3] + bg[i] * bg[3] * (1 - fg[3])) / a;
    return [mix(0), mix(1), mix(2), a];
  };
  // Background behind `el`: its own and its ancestors' backgrounds composited, page canvas
  // (white) last. Background images make it uncertain.
  const effectiveBackground = (el) => {
    const layers = [];
    let uncertain = false;
    let node = el;
    for (let level = 0; node && level < 64; level++) {
      if (node.nodeType === 1) {
        const style = H().styleOf(node);
        if (style.backgroundImage && style.backgroundImage !== 'none') uncertain = true;
        const color = toRgba(style.backgroundColor);
        if (color && color[3] > 0) { layers.push(color); if (color[3] >= 1) break; }
        node = node.parentElement || (node.getRootNode && node.getRootNode().host) || (node.ownerDocument && node.ownerDocument.defaultView && node.ownerDocument.defaultView !== window ? (() => { try { return node.ownerDocument.defaultView.frameElement; } catch (_) { return null; } })() : null);
      } else node = null;
    }
    let bg = [255, 255, 255, 1];
    for (let i = layers.length - 1; i >= 0; i--) bg = composite(layers[i], bg);
    return { color: bg.map((v, i) => i < 3 ? Math.round(v) : round(v)), uncertain };
  };

  // ---------- inspect ----------
  const num = (v) => parseFloat(v) || 0;
  const sides = (style, prefix, suffix) => ({
    top: num(style[prefix + 'Top' + suffix]), right: num(style[prefix + 'Right' + suffix]),
    bottom: num(style[prefix + 'Bottom' + suffix]), left: num(style[prefix + 'Left' + suffix])
  });
  const STYLE_KEYS = ['display', 'position', 'boxSizing', 'overflow', 'zIndex', 'opacity', 'fontFamily', 'fontSize', 'fontWeight',
    'lineHeight', 'letterSpacing', 'textAlign', 'textTransform', 'borderRadius', 'gap', 'flexDirection', 'justifyContent',
    'alignItems', 'gridTemplateColumns', 'gridTemplateRows', 'transform', 'cursor', 'visibility'];
  const inspect = (el) => {
    const style = H().styleOf(el);
    const vr = viewRect(el);
    const styles = {};
    for (const key of STYLE_KEYS) {
      const value = style[key];
      if (value !== undefined && value !== '' && value !== 'normal' && value !== 'none' && value !== 'auto') styles[key] = String(value).slice(0, 200);
    }
    styles.display = style.display;
    styles.position = style.position;
    const bg = effectiveBackground(el);
    const children = Array.from(el.children).filter((c) => !isHost(c));
    const parent = el.parentElement && el.parentElement !== document.documentElement ? el.parentElement : null;
    const name = H().nameOf(el);
    return Object.assign(describe(el), {
      id: el.id || null,
      classes: Array.from(el.classList || []).slice(0, 12),
      name: name.slice(0, 120), nameTruncated: name.length > 120 ? true : undefined,
      sensitive: H().isSensitiveField(el) || undefined,
      rect: { viewport: rectJson(vr), document: rectJson(toDoc(vr)) },
      box: {
        margin: sides(style, 'margin', ''), padding: sides(style, 'padding', ''), border: sides(style, 'border', 'Width'),
        content: { width: round(el.clientWidth - num(style.paddingLeft) - num(style.paddingRight)), height: round(el.clientHeight - num(style.paddingTop) - num(style.paddingBottom)) }
      },
      styles,
      css: { color: style.color, backgroundColor: style.backgroundColor, borderColor: style.borderTopColor },
      colors: { text: toRgba(style.color), background: toRgba(style.backgroundColor), border: toRgba(style.borderTopColor), effectiveBackground: bg.color },
      backgroundUncertain: bg.uncertain || undefined,
      fontPx: num(style.fontSize), fontWeight: num(style.fontWeight) || 400,
      parent: parent ? { ref: H().refFor(parent), tag: parent.localName } : null,
      children: { count: children.length, first: children.slice(0, 10).map((c) => ({ ref: H().refFor(c), tag: c.localName })), truncated: children.length > 10 }
    });
  };

  // ---------- drawing primitives ----------
  // Spec 049 R07: lines land on the pixel grid (a 1 px stroke on .5, wider ones on the
  // integer), every stroke and chip carries a light halo so it reads on any page, and
  // labels are placed where they neither leave the page nor cover each other.
  const snap = (v, width) => (Math.round(width || 1) % 2 === 1 ? Math.floor(v) + 0.5 : Math.round(v));
  const haloInk = () => rgba(st.palette.labelText, 0.9);
  const stroke = (group, tag, attrs, color, width, extra) => {
    const base = Object.assign({ fill: 'none' }, attrs);
    svg(tag, Object.assign({}, base, { stroke: haloInk(), 'stroke-width': width + 2, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' }), group);
    return svg(tag, Object.assign({}, base, { stroke: color, 'stroke-width': width, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' }, extra || {}), group);
  };
  const line = (group, x1, y1, x2, y2, color, width, extra) => {
    const w = width || 1.5;
    const horizontal = Math.abs(y2 - y1) < 0.01, vertical = Math.abs(x2 - x1) < 0.01;
    const sx = (v) => (vertical ? snap(v, w) : Math.round(v)), sy = (v) => (horizontal ? snap(v, w) : Math.round(v));
    return stroke(group, 'line', { x1: sx(x1), y1: sy(y1), x2: sx(x2), y2: sy(y2) }, color, w, extra);
  };
  const outline = (group, r, color, width, extra) => {
    const w = width || 1.5;
    const x = snap(r.x, w), y = snap(r.y, w);
    return stroke(group, 'rect', { x, y, width: Math.max(0, snap(r.x + r.width, w) - x), height: Math.max(0, snap(r.y + r.height, w) - y), rx: (extra && extra.rx) || 0 }, color, w, extra);
  };
  const LABEL_H = 18;
  const label = (group, x, y, text, opts) => {
    const o = opts || {};
    const g = svg('g', {}, group);
    const t = svg('text', { x: x + 6, y: y + 13, fill: o.ink || st.palette.labelText, 'font-family': o.mono ? MONO : FONT, 'font-size': o.size || 11, 'font-weight': 600 }, g);
    t.textContent = text;
    const width = Math.ceil(Math.max(18, (t.getComputedTextLength ? t.getComputedTextLength() : text.length * 6.5) + 12));
    const bg = svg('rect', { x, y, width, height: LABEL_H, rx: 4, fill: o.bg || st.palette.labelBackground, stroke: haloInk(), 'stroke-width': 1 }, null);
    g.insertBefore(bg, t);
    return { g, width };
  };
  const isViewLayer = () => st.layer.indexOf('view') === 0;
  const bounds = () => {
    if (isViewLayer()) return { x0: 0, y0: 0, x1: window.innerWidth, y1: window.innerHeight };
    const root = document.documentElement;
    return { x0: 0, y0: 0, x1: Math.max(root.scrollWidth, window.innerWidth), y1: Math.max(root.scrollHeight, window.innerHeight) };
  };
  const reserve = (x, y, w, h) => { (st.placed[st.layer] = st.placed[st.layer] || []).push({ x, y, w, h }); };
  const taken = (x, y, w, h) => {
    const view = isViewLayer();
    for (const key in st.placed) {
      if ((key.indexOf('view') === 0) !== view) continue;
      for (const b of st.placed[key]) if (x < b.x + b.w + 2 && x + w + 2 > b.x && y < b.y + b.h + 2 && y + h + 2 > b.y) return true;
    }
    return false;
  };
  // Put a chip (`l` from `label`) near (x, y): inside the page (or the viewport for
  // viewport-anchored layers) and clear of the chips already placed.
  // Boxes of annotated elements: a chip avoids them when it can (never its `own`).
  const covers = (x, y, w, h, own) => {
    for (const b of st.soft[st.layer] || []) if (b.id !== own && x < b.x + b.w && x + w > b.x && y < b.y + b.h && y + h > b.y) return true;
    return false;
  };
  const place = (l, x, y, height, own, alternatives) => {
    const h = height || LABEL_H, w = l.width, b = bounds();
    const fit = (px, py) => [Math.min(Math.max(px, b.x0 + 2), Math.max(b.x0 + 2, b.x1 - w - 2)), Math.min(Math.max(py, b.y0 + 2), Math.max(b.y0 + 2, b.y1 - h - 2))];
    const spots = [[x, y]].concat(alternatives || []);
    for (let step = 1; step <= 8; step++) spots.push([x, y + step * (h + 3)], [x, y - step * (h + 3)], [x + step * (w + 4), y], [x - step * (w + 4), y]);
    let [px, py] = fit(x, y), settled = false;
    // First a spot clear of every chip and every annotated box, then clear of chips only.
    for (const strict of [true, false]) {
      if (settled) break;
      for (const [sx, sy] of spots) {
        const [cx, cy] = fit(sx, sy);
        if (!taken(cx, cy, w, h) && !(strict && covers(cx, cy, w, h, own))) { px = cx; py = cy; settled = true; break; }
      }
    }
    px = Math.round(px); py = Math.round(py);
    reserve(px, py, w, h);
    l.g.setAttribute('transform', 'translate(' + px + ',' + py + ')');
    return { x: px, y: py };
  };
  const clearLayer = (name) => { clear(st.groups[name]); st.placed[name] = []; st.soft[name] = []; };
  const measureLabel = (group, x1, y1, x2, y2, text, color) => {
    const horizontal = Math.abs(x2 - x1) >= Math.abs(y2 - y1);
    line(group, x1, y1, x2, y2, color, 1.5);
    if (horizontal) { line(group, x1, y1 - 5, x1, y1 + 5, color, 1.5); line(group, x2, y2 - 5, x2, y2 + 5, color, 1.5); }
    else { line(group, x1 - 5, y1, x1 + 5, y1, color, 1.5); line(group, x2 - 5, y2, x2 + 5, y2, color, 1.5); }
    const l = label(group, 0, 0, text, { bg: color, ink: st.palette.labelText, mono: true });
    const length = Math.hypot(x2 - x1, y2 - y1);
    // A chip wider than its segment would hide it: put it beside the segment instead.
    const beside = (horizontal ? l.width : LABEL_H) + 8 > length;
    const mx = (x1 + x2) / 2 - l.width / 2 + (beside && !horizontal ? l.width / 2 + 8 : 0);
    const my = (y1 + y2) / 2 - LABEL_H / 2 + (beside && horizontal ? LABEL_H / 2 + 8 : 0);
    place(l, mx, my);
  };
  const boxModel = (group, el, color) => {
    const style = H().styleOf(el);
    const r = toDoc(viewRect(el));
    const m = sides(style, 'margin', ''), p = sides(style, 'padding', ''), b = sides(style, 'border', 'Width');
    svg('rect', { x: r.x - m.left, y: r.y - m.top, width: Math.max(0, r.width + m.left + m.right), height: Math.max(0, r.height + m.top + m.bottom), fill: rgba(st.palette.margin, 0.35) }, group);
    svg('rect', { x: r.x + b.left, y: r.y + b.top, width: Math.max(0, r.width - b.left - b.right), height: Math.max(0, r.height - b.top - b.bottom), fill: rgba(st.palette.padding, 0.35) }, group);
    svg('rect', { x: r.x + b.left + p.left, y: r.y + b.top + p.top, width: Math.max(0, r.width - b.left - b.right - p.left - p.right), height: Math.max(0, r.height - b.top - b.bottom - p.top - p.bottom), fill: rgba(st.palette.content, 0.35) }, group);
    outline(group, r, color || st.palette.guide, 1.5);
    const text = el.localName + (el.id ? '#' + el.id : '') + '  ' + round(r.width) + ' × ' + round(r.height);
    const l = label(group, 0, 0, text, { mono: true });
    place(l, r.x, r.y - 22 < 2 ? r.y + r.height + 4 : r.y - 22);
  };

  // ---------- scene (host state) ----------
  const groupFor = (anchor, kind) => st.groups[(anchor === 'viewport' ? 'view' : 'doc') + kind];
  const drawRuler = (ruler) => {
    const group = groupFor(ruler.anchor, 'Rulers');
    st.layer = (ruler.anchor === 'viewport' ? 'view' : 'doc') + 'Rulers';
    const [x1, y1] = ruler.from, [x2, y2] = ruler.to;
    const text = (ruler.label ? ruler.label + ' · ' : '') + px(ruler.length);
    measureLabel(group, x1, y1, x2, y2, text, ruler.color);
  };
  const arrowHead = (group, x1, y1, x2, y2, color, width) => {
    const angle = Math.atan2(y2 - y1, x2 - x1);
    const size = 8 + width * 2;
    const a = angle + Math.PI * 0.85, b = angle - Math.PI * 0.85;
    svg('polygon', { points: [x2, y2, x2 + size * Math.cos(a), y2 + size * Math.sin(a), x2 + size * Math.cos(b), y2 + size * Math.sin(b)].map(round).join(','), fill: color }, group);
  };
  const shapeBox = (shape) => {
    if (shape.geometry.type === 'box') return { x: shape.geometry.x, y: shape.geometry.y, width: shape.geometry.w, height: shape.geometry.h };
    let el = null;
    try { el = shape.ref ? H().resolveRef(shape.ref, null) : deepFind(shape.selector); } catch (_) { el = null; }
    if (!el) return null;
    return toDoc(viewRect(el));
  };
  const short = (text, max) => { const t = String(text); return t.length > max ? t.slice(0, max - 1) + '…' : t; };
  // Spec 049 R04: a numbered annotation — outline, badge on the corner and a short chip.
  const calloutBox = (shape) => {
    const box = shapeBox(shape);
    return box ? { x: box.x - 3, y: box.y - 3, width: box.width + 6, height: box.height + 6 } : null;
  };
  // Every callout box goes first: no box is drawn over the badge or the chip of another,
  // and the chips know which boxes to stay off.
  const drawCalloutBoxes = (shapes) => {
    for (const shape of shapes) {
      if (shape.kind !== 'callout') continue;
      const r = calloutBox(shape);
      if (!r) continue;
      st.layer = (shape.anchor === 'viewport' ? 'view' : 'doc') + 'Drawings';
      const g = svg('g', { opacity: shape.opacity }, groupFor(shape.anchor, 'Drawings'));
      svg('rect', { x: Math.round(r.x), y: Math.round(r.y), width: Math.round(r.width), height: Math.round(r.height), rx: 5, fill: rgba(shape.color, 0.08) }, g);
      outline(g, r, shape.color, 2, { rx: 5 });
      (st.soft[st.layer] = st.soft[st.layer] || []).push({ id: shape.id, x: r.x, y: r.y, w: r.width, h: r.height });
    }
  };
  const drawCallout = (g, shape) => {
    const r = calloutBox(shape);
    if (!r) return false;
    const color = shape.color;
    const b = bounds(), R = 11;
    // Above the box (touching its corner) when there is room, so the note never covers
    // what it points at; otherwise inside the corner.
    const fitX = (v) => Math.min(Math.max(Math.round(v), b.x0 + R + 2), b.x1 - R - 2);
    const fitY = (v) => Math.min(Math.max(Math.round(v), b.y0 + R + 2), b.y1 - R - 2);
    const x0 = r.x + R - 4, up = r.y - R + 2, down = r.y + R + 3;
    // Badges of neighbouring elements must not stack: the other side of the top edge, then
    // along it, never further than the box itself.
    const spots = r.y - R * 2 >= b.y0 + 2 ? [[x0, up], [x0, down]] : [[x0, down]];
    for (let dx = R * 2 + 3; x0 + dx <= r.x + r.width - R; dx += R * 2 + 3) spots.push([x0 + dx, spots[0][1]], [x0 + dx, down]);
    let cx = fitX(spots[0][0]), cy = fitY(spots[0][1]);
    for (const [sx, sy] of spots) {
      if (!taken(fitX(sx) - R, fitY(sy) - R, R * 2, R * 2)) { cx = fitX(sx); cy = fitY(sy); break; }
    }
    reserve(cx - R, cy - R, R * 2, R * 2);
    svg('circle', { cx, cy, r: R + 1.5, fill: haloInk() }, g);
    svg('circle', { cx, cy, r: R, fill: color }, g);
    const n = svg('text', { x: cx, y: cy + 4, fill: st.palette.labelText, 'font-family': FONT, 'font-size': 12, 'font-weight': 700, 'text-anchor': 'middle' }, g);
    n.textContent = String(shape.step || '');
    if (shape.label) {
      const l = label(g, 0, 0, short(shape.label, 48), {});
      const y = cy - LABEL_H / 2, right = cx + R + 4, left = cx - R - 4 - l.width;
      // Beside the badge: to its right, or to its left when the page ends there; then under the box.
      const spots = right + l.width + 2 <= b.x1 ? [[right, y], [left, y]] : [[left, y], [right, y]];
      spots.push([r.x, r.y + r.height + 3]);
      place(l, spots[0][0], spots[0][1], 0, shape.id, spots.slice(1));
    }
    return true;
  };
  const drawShape = (shape, into) => {
    const group = into || groupFor(shape.anchor, 'Drawings');
    st.layer = (shape.anchor === 'viewport' ? 'view' : 'doc') + 'Drawings';
    if (shape.kind === 'callout') return drawCallout(svg('g', { opacity: shape.opacity }, group), shape);
    const g = svg('g', { opacity: shape.opacity }, group);
    const color = shape.color, width = shape.strokeWidth;
    const fill = shape.fill && shape.fill !== 'none' ? shape.fill : 'none';
    const geo = shape.geometry;
    if (shape.kind === 'rect' || shape.kind === 'ellipse' || shape.kind === 'highlight') {
      const box = shapeBox(shape);
      if (!box) return false;
      const pad = shape.kind === 'highlight' && geo.type === 'element' ? 4 : 0;
      const x = box.x - pad, y = box.y - pad, w = box.width + pad * 2, h = box.height + pad * 2;
      if (shape.kind === 'ellipse') svg('ellipse', { cx: x + w / 2, cy: y + h / 2, rx: w / 2, ry: h / 2, fill, stroke: color, 'stroke-width': width }, g);
      else svg('rect', { x, y, width: w, height: h, rx: shape.kind === 'highlight' ? 6 : 0, fill: shape.kind === 'highlight' && !shape.fill ? rgba(color, 0.14) : fill, stroke: color, 'stroke-width': width }, g);
      let cursor = x;
      if (shape.step) {
        const r = 11;
        svg('circle', { cx: x + r - 2, cy: y - r - 2, r, fill: color }, g);
        const t = svg('text', { x: x + r - 2, y: y - r + 2, fill: st.palette.labelText, 'font-family': FONT, 'font-size': 12, 'font-weight': 700, 'text-anchor': 'middle' }, g);
        t.textContent = String(shape.step);
        cursor = x + r * 2 + 2;
      }
      if (shape.label) {
        const l = label(g, 0, 0, shape.label, { bg: color });
        place(l, cursor, y - 22 < 2 ? y + h + 4 : y - 22);
      }
    } else if (shape.kind === 'line' || shape.kind === 'arrow') {
      svg('line', { x1: geo.x1, y1: geo.y1, x2: geo.x2, y2: geo.y2, stroke: color, 'stroke-width': width, 'stroke-linecap': 'round' }, g);
      if (shape.kind === 'arrow') arrowHead(g, geo.x1, geo.y1, geo.x2, geo.y2, color, width);
      if (shape.label) {
        const l = label(g, 0, 0, shape.label, { bg: color });
        place(l, (geo.x1 + geo.x2) / 2 - l.width / 2, (geo.y1 + geo.y2) / 2 - 24);
      }
    } else if (shape.kind === 'marker') {
      svg('polyline', { points: geo.points.map((p) => p.map(round).join(',')).join(' '), fill: 'none', stroke: color, 'stroke-width': width, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', opacity: 0.85 }, g);
    } else if (shape.kind === 'text') {
      const lines = String(shape.text).split('\n').slice(0, 20);
      const t = svg('text', { x: geo.x + 10, y: geo.y + 20, fill: st.palette.labelBackground, 'font-family': FONT, 'font-size': 14, 'font-weight': 600 }, null);
      lines.forEach((line, i) => { const span = svg('tspan', { x: geo.x + 10, dy: i === 0 ? 0 : 19 }, t); span.textContent = line; });
      g.appendChild(t);
      let textWidth = 0;
      try { textWidth = t.getBBox().width; } catch (_) { textWidth = 0; }
      if (!textWidth) textWidth = Math.max(...lines.map((l) => l.length)) * 8;
      const bg = svg('rect', { x: geo.x, y: geo.y, width: textWidth + 20, height: lines.length * 19 + 14, rx: 6, fill: shape.fill && shape.fill !== 'none' ? shape.fill : rgba(st.palette.margin, 0.95), stroke: color, 'stroke-width': width }, null);
      g.insertBefore(bg, t);
    }
    return true;
  };
  const gridRender = (grid) => {
    clear(st.grid);
    if (!grid) { css(st.grid, { display: 'none' }); return; }
    const color = grid.color || st.palette.guide;
    css(st.grid, { display: 'block', 'background-image': 'none' });
    if (grid.columns) {
      const width = window.innerWidth;
      const max = grid.maxWidth ? Math.min(grid.maxWidth, width - grid.margin * 2) : width - grid.margin * 2;
      const left = (width - max) / 2;
      const col = (max - grid.gutter * (grid.columns - 1)) / grid.columns;
      for (let i = 0; i < grid.columns; i++) {
        div(st.grid, { left: round(left + i * (col + grid.gutter)) + 'px', top: '0', width: round(Math.max(0, col)) + 'px', height: '100%', background: rgba(color, 0.12), 'border-left': '1px solid ' + rgba(color, 0.35), 'border-right': '1px solid ' + rgba(color, 0.35) });
      }
      st.gridColumns = { left: round(left), column: round(col), gutter: grid.gutter };
    } else {
      const line = rgba(color, 0.28);
      css(st.grid, {
        'background-image': 'linear-gradient(to right, ' + line + ' 1px, transparent 1px), linear-gradient(to bottom, ' + line + ' 1px, transparent 1px)',
        'background-size': grid.size + 'px ' + grid.size + 'px'
      });
      st.gridColumns = null;
    }
    gridScroll();
  };
  const gridScroll = () => {
    const grid = st.scene && st.scene.grid;
    if (!grid || grid.columns) return;
    css(st.grid, { 'background-position': (-(window.scrollX % grid.size)) + 'px ' + (-(window.scrollY % grid.size)) + 'px' });
  };
  const prepCanvas = (canvas, w, h) => {
    const dpr = window.devicePixelRatio || 1;
    if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
      canvas.width = Math.round(w * dpr); canvas.height = Math.round(h * dpr);
      css(canvas, { width: w + 'px', height: h + 'px' });
    }
    const ctx = canvas.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    return ctx;
  };
  const RULER = 20;
  const rulersRender = () => {
    if (!st.scene || !st.scene.pageRulers) { css(st.rulersCanvas, { display: 'none' }); return; }
    const w = window.innerWidth, h = window.innerHeight;
    css(st.rulersCanvas, { display: 'block' });
    const ctx = prepCanvas(st.rulersCanvas, w, h);
    ctx.fillStyle = rgba(st.palette.labelBackground, 0.88);
    ctx.fillRect(0, 0, w, RULER); ctx.fillRect(0, 0, RULER, h);
    ctx.strokeStyle = rgba(st.palette.labelText, 0.8); ctx.fillStyle = st.palette.labelText;
    ctx.font = '600 9px ' + MONO; ctx.lineWidth = 1;
    const sx = window.scrollX, sy = window.scrollY;
    ctx.beginPath();
    for (let x = Math.ceil(sx / 10) * 10; x - sx < w; x += 10) {
      const vx = Math.round(x - sx) + 0.5;
      if (vx < RULER) continue;
      const len = x % 100 === 0 ? 12 : x % 50 === 0 ? 8 : 4;
      ctx.moveTo(vx, RULER); ctx.lineTo(vx, RULER - len);
      if (x % 100 === 0) ctx.fillText(String(x), vx + 2, 9);
    }
    for (let y = Math.ceil(sy / 10) * 10; y - sy < h; y += 10) {
      const vy = Math.round(y - sy) + 0.5;
      if (vy < RULER) continue;
      const len = y % 100 === 0 ? 12 : y % 50 === 0 ? 8 : 4;
      ctx.moveTo(RULER, vy); ctx.lineTo(RULER - len, vy);
      if (y % 100 === 0) { ctx.save(); ctx.translate(9, vy + 2); ctx.rotate(-Math.PI / 2); ctx.fillText(String(y), -24, 0); ctx.restore(); }
    }
    ctx.stroke();
  };
  const XRAY_INKS = () => [st.palette.guide, st.palette.measure, st.palette.padding, st.palette.margin];
  const xrayCollect = (max) => {
    const elements = [];
    const walk = (root, depth) => {
      for (const el of root.children) {
        if (elements.length >= max) return;
        if (isHost(el)) continue;
        elements.push({ ref: new WeakRef(el), depth });
        walk(el, depth + 1);
      }
    };
    if (document.body) walk(document.body, 0);
    return elements;
  };
  const xrayRender = () => {
    if (!st.xray) { css(st.xrayCanvas, { display: 'none' }); return; }
    const w = window.innerWidth, h = window.innerHeight;
    css(st.xrayCanvas, { display: 'block' });
    const ctx = prepCanvas(st.xrayCanvas, w, h);
    const inks = XRAY_INKS();
    ctx.lineWidth = 1;
    for (const item of st.xray.elements) {
      const el = item.ref.deref();
      if (!el || !el.isConnected) continue;
      const r = el.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0 || r.bottom < 0 || r.right < 0 || r.top > h || r.left > w) continue;
      ctx.strokeStyle = rgba(inks[item.depth % inks.length], 0.7);
      ctx.strokeRect(Math.round(r.left) + 0.5, Math.round(r.top) + 0.5, Math.max(0, Math.round(r.width) - 1), Math.max(0, Math.round(r.height) - 1));
    }
  };
  const xraySummary = (max) => {
    const counts = new Map();
    const zero = [], overflowing = [], wide = [];
    let scanned = 0, fixed = 0, hidden = 0;
    const docWidth = document.documentElement.clientWidth;
    for (const item of st.xray.elements) {
      const el = item.ref.deref();
      if (!el) continue;
      scanned += 1;
      counts.set(el.localName, (counts.get(el.localName) || 0) + 1);
      const style = H().styleOf(el);
      if (style.display === 'none') { hidden += 1; continue; }
      if (style.position === 'fixed' || style.position === 'sticky') fixed += 1;
      const r = el.getBoundingClientRect();
      if ((r.width === 0 || r.height === 0) && el.children.length > 0 && zero.length < 10) zero.push(describe(el));
      const spills = style.overflowX === 'visible' && el.scrollWidth > el.clientWidth + 1 && el.clientWidth > 0;
      const spillsY = style.overflowY === 'visible' && el.scrollHeight > el.clientHeight + 1 && el.clientHeight > 0;
      if ((spills || spillsY) && overflowing.length < 10) overflowing.push(Object.assign(describe(el), { scroll: { width: el.scrollWidth, height: el.scrollHeight }, client: { width: el.clientWidth, height: el.clientHeight } }));
      if ((r.right + window.scrollX > docWidth + 1 || r.left + window.scrollX < -1) && r.width > 0 && wide.length < 10) wide.push(Object.assign(describe(el), { rect: rectJson(toDoc(r)) }));
    }
    const byTag = Array.from(counts.entries()).sort((a, b) => b[1] - a[1]);
    const total = document.body ? document.body.getElementsByTagName('*').length : 0;
    return {
      elements: scanned, totalElements: total, truncated: total > scanned, maxElements: max,
      byTag: byTag.slice(0, 15).map(([tag, count]) => ({ tag, count })),
      hidden, fixedOrSticky: fixed,
      zeroSizeWithChildren: zero, overflowing, outsideDocumentWidth: wide,
      documentOverflowX: document.documentElement.scrollWidth > document.documentElement.clientWidth
    };
  };
  const breakpointsRender = (lines) => {
    clear(st.bpLayer);
    if (!lines) { css(st.bpLayer, { display: 'none' }); return; }
    css(st.bpLayer, { display: 'block' });
    const w = window.innerWidth;
    for (const x of lines) {
      if (x >= w) continue;
      div(st.bpLayer, { left: round(x) + 'px', top: '0', width: '0', height: '100%', 'border-left': '1px dashed ' + rgba(st.palette.measure, 0.9) });
      const chip = div(st.bpLayer, { left: round(x + 3) + 'px', top: (st.scene.pageRulers ? RULER + 2 : 2) + 'px', padding: '1px 5px', 'border-radius': '4px', background: st.palette.measure, color: st.palette.labelText, font: '600 10px ' + MONO, 'white-space': 'nowrap' });
      chip.textContent = round(x) + 'px';
    }
  };
  const render = (scene) => {
    ensureHost();
    st.scene = scene; st.palette = scene.palette;
    for (const name of ['docRulers', 'docDrawings', 'viewRulers', 'viewDrawings']) clearLayer(name);
    st.items = [];
    referenceRender(scene.reference);
    const vis = scene.visible || {};
    const show = (names, on) => names.forEach((n) => css(st.groups[n], { display: on ? 'inline' : 'none' }));
    show(['docRulers', 'viewRulers'], vis.rulers !== false);
    show(['docDrawings', 'viewDrawings'], vis.drawings !== false);
    show(['docMarks', 'viewMarks'], vis.marks !== false);
    gridRender(scene.grid);
    if (scene.xray) {
      if (!st.xray || st.xray.max !== scene.xray.maxElements || !st.xray.doc || st.xray.doc !== document) {
        st.xray = { max: scene.xray.maxElements, elements: xrayCollect(scene.xray.maxElements), doc: document };
      }
    } else st.xray = null;
    xrayRender();
    rulersRender();
    breakpointsRender(scene.breakpoints);
    for (const ruler of scene.rulers || []) drawRuler(ruler);
    const missing = [];
    drawCalloutBoxes(scene.shapes || []);
    for (const shape of scene.shapes || []) {
      if (shape.geometry.type === 'element') st.items.push(shape);
      if (!drawShape(shape)) missing.push(shape.id);
    }
    listen();
    return { rendered: { rulers: (scene.rulers || []).length, shapes: (scene.shapes || []).length - missing.length }, missing };
  };
  const redrawElementShapes = () => {
    if (!st.items.length) return;
    clearLayer('docDrawings');
    drawCalloutBoxes((st.scene.shapes || []).filter((shape) => shape.anchor !== 'viewport'));
    for (const shape of st.scene.shapes || []) if (shape.anchor !== 'viewport') drawShape(shape);
  };
  const redrawMarks = () => {
    if (!st.marks.length) return;
    clearLayer('docMarks');
    st.layer = 'docMarks';
    for (const mark of st.marks) mark.draw(st.groups.docMarks);
  };

  // ---------- listeners (only while needed) ----------
  const needed = () => {
    const s = st.scene;
    const docContent = s && ((s.rulers || []).some((r) => r.anchor !== 'viewport') || (s.shapes || []).some((x) => x.anchor !== 'viewport'));
    return !!(docContent || st.marks.length || (s && (s.pageRulers || s.xray || (s.grid && !s.grid.columns) || (s.grid && s.grid.columns) || s.breakpoints)));
  };
  const onScroll = () => {
    syncScroll();
    gridScroll();
    rulersRender();
    if (!st.raf) st.raf = window.requestAnimationFrame(() => {
      st.raf = 0;
      xrayRender();
      redrawElementShapes();
      redrawMarks();
    });
  };
  const onResize = () => {
    if (st.scene) { gridRender(st.scene.grid); breakpointsRender(st.scene.breakpoints); }
    onScroll();
  };
  const listen = () => {
    const want = needed();
    if (want && !st.listening) {
      window.addEventListener('scroll', onScroll, { capture: true, passive: true });
      window.addEventListener('resize', onResize, { passive: true });
      st.listening = true;
    } else if (!want && st.listening) {
      window.removeEventListener('scroll', onScroll, { capture: true });
      window.removeEventListener('resize', onResize);
      st.listening = false;
    }
  };

  // ---------- marks (transient, page-side) ----------
  const addMark = (draw) => {
    ensureHost();
    const mark = { draw };
    st.marks.push(mark);
    st.layer = 'docMarks';
    draw(st.groups.docMarks);
    listen();
  };
  const clearMarks = () => { st.marks = []; if (st.groups.docMarks) clearLayer('docMarks'); listen(); };

  // ---------- tools ----------
  const findAll = (opts) => {
    const limit = opts.limit;
    const out = [];
    let total = 0;
    const seen = new Set();
    const push = (el) => {
      if (!el || seen.has(el) || isHost(el)) return;
      seen.add(el);
      total += 1;
      if (out.length >= limit) return;
      const vr = viewRect(el);
      const visible = H().isVisible(el);
      const inViewport = visible && vr.x < window.innerWidth && vr.y < window.innerHeight && vr.x + vr.width > 0 && vr.y + vr.height > 0;
      const name = H().nameOf(el);
      out.push(Object.assign(describe(el), { index: out.length + 1, name: name.slice(0, 80), rect: rectJson(toDoc(vr)), viewport: rectJson(vr), visible, inViewport, el }));
    };
    const roots = opts.frames ? H().deepRoots(document) : [document];
    if (opts.refs !== undefined) {
      // Spec 030 R5: the host matched with the core `find` probe; resolve its refs.
      for (const ref of opts.refs) {
        let el = null;
        try { el = H().resolveRef(ref, null); } catch (_) { el = null; }
        push(el);
      }
      if (opts.scanTruncated) total = Math.max(total, out.length + 1);
    } else if (opts.selector !== undefined) {
      try { document.createDocumentFragment().querySelector(opts.selector); } catch (_) { throw new Error('INVALID_SELECTOR:' + opts.selector); }
      for (const root of roots) for (const el of root.querySelectorAll(opts.selector)) push(el);
    } else if (opts.text !== undefined) {
      const needle = opts.text.toLowerCase();
      let scanned = 0;
      for (const root of roots) {
        const base = root.body !== undefined ? root.body : root;
        if (!base) continue;
        const walker = (root.ownerDocument || root).createTreeWalker(base, NodeFilter.SHOW_TEXT);
        for (let node = walker.nextNode(); node && scanned < 50000; node = walker.nextNode()) {
          scanned += 1;
          if (node.data && node.data.toLowerCase().includes(needle)) {
            const parent = node.parentElement;
            if (parent && H().isRendered(parent) && !['script', 'style', 'noscript', 'template'].includes(parent.localName)) push(parent);
          }
        }
      }
    } else {
      const role = opts.role.toLowerCase();
      const name = (opts.name || '').toLowerCase();
      const query = '[role],button,a[href],input,select,textarea,h1,h2,h3,h4,h5,h6,img,nav,main,header,footer,form,table,ul,ol,li,dialog,section,article';
      for (const root of roots) for (const el of root.querySelectorAll(query)) {
        if (H().roleOf(el, el.localName).toLowerCase() !== role) continue;
        if (name && !H().nameOf(el).toLowerCase().includes(name)) continue;
        push(el);
      }
    }
    return { out, total };
  };
  const highlightMatches = (matches) => {
    const items = matches.map((m) => ({ ref: new WeakRef(m.el), index: m.index }));
    addMark((group) => {
      for (const item of items) {
        const el = item.ref.deref();
        if (!el || !el.isConnected) continue;
        const r = toDoc(viewRect(el));
        svg('rect', { x: Math.round(r.x), y: Math.round(r.y), width: Math.round(r.width), height: Math.round(r.height), fill: rgba(st.palette.annotation, 0.12) }, group);
        outline(group, r, st.palette.annotation, 2);
        const l = label(group, 0, 0, String(item.index), { bg: st.palette.annotation });
        place(l, r.x, r.y - 20 < 2 ? r.y + 2 : r.y - 20);
      }
    });
  };
  const viewportInfo = () => {
    const vv = window.visualViewport;
    const mq = (q) => { try { return window.matchMedia(q).matches; } catch (_) { return false; } };
    return {
      viewport: { width: window.innerWidth, height: window.innerHeight },
      layoutViewport: { width: document.documentElement.clientWidth, height: document.documentElement.clientHeight },
      visualViewport: vv ? { width: round(vv.width), height: round(vv.height), scale: round(vv.scale), offsetLeft: round(vv.offsetLeft), offsetTop: round(vv.offsetTop) } : null,
      devicePixelRatio: window.devicePixelRatio,
      document: { width: document.documentElement.scrollWidth, height: document.documentElement.scrollHeight },
      scroll: { x: round(window.scrollX), y: round(window.scrollY) },
      orientation: (screen.orientation && screen.orientation.type) || (window.innerWidth >= window.innerHeight ? 'landscape-primary' : 'portrait-primary'),
      colorScheme: mq('(prefers-color-scheme: dark)') ? 'dark' : 'light',
      reducedMotion: mq('(prefers-reduced-motion: reduce)'),
      pointer: mq('(pointer: coarse)') ? 'coarse' : mq('(pointer: fine)') ? 'fine' : 'none',
      hover: mq('(hover: hover)')
    };
  };
  const mediaConditions = () => {
    const conditions = [];
    let unreadable = 0;
    const seen = new Set();
    const walk = (rules, depth) => {
      if (!rules || depth > 8) return;
      for (const rule of rules) {
        if (conditions.length >= 4000) return;
        if (rule.media && rule.conditionText !== undefined) { conditions.push(rule.conditionText || (rule.media && rule.media.mediaText) || ''); }
        if (rule.styleSheet) sheet(rule.styleSheet, depth + 1);
        if (rule.cssRules) walk(rule.cssRules, depth + 1);
      }
    };
    const sheet = (s, depth) => {
      if (!s || seen.has(s)) return;
      seen.add(s);
      if (s.media && s.media.mediaText) conditions.push(s.media.mediaText);
      let rules = null;
      try { rules = s.cssRules; } catch (_) { unreadable += 1; return; }
      walk(rules, depth);
    };
    for (const s of Array.from(document.styleSheets)) sheet(s, 0);
    for (const s of Array.from(document.adoptedStyleSheets || [])) sheet(s, 0);
    const rootPx = parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
    return { conditions, unreadable, rootPx, width: window.innerWidth };
  };
  const has = (fn) => { try { return !!fn(); } catch (_) { return false; } };
  const fingerprint = () => {
    const w = window;
    const markers = [];
    const mark = (name, fn) => { if (has(fn)) markers.push(name); };
    const reactFiber = () => {
      const nodes = [document.body].concat(Array.from(document.body ? document.body.querySelectorAll('*') : []).slice(0, 60));
      return nodes.some((n) => n && Object.keys(n).some((k) => k.startsWith('__reactFiber$') || k.startsWith('__reactContainer$') || k === '_reactRootContainer'));
    };
    mark('react', () => w.React || reactFiber() || document.querySelector('[data-reactroot]'));
    mark('vue', () => w.Vue || w.__VUE__ || document.querySelector('[data-v-app]') || (document.querySelector('#app') && document.querySelector('#app').__vue_app__));
    mark('angular', () => w.ng || w.angular || document.querySelector('[ng-version]'));
    mark('next', () => w.next || w.__NEXT_DATA__ || document.getElementById('__NEXT_DATA__'));
    mark('nuxt', () => w.__NUXT__ || w.$nuxt);
    mark('svelte', () => w.__svelte);
    mark('ember', () => w.Ember);
    mark('alpine', () => w.Alpine);
    mark('preact', () => w.preact);
    mark('remix', () => w.__remixContext);
    mark('lit', () => w.litElementVersions || w.litHtmlVersions);
    mark('vitepress', () => w.__VP_HASH_MAP__ || w.__VP_SITE_DATA__);
    mark('jquery', () => w.jQuery && w.jQuery.fn && w.jQuery.fn.jquery);
    mark('jqueryui', () => w.jQuery && w.jQuery.ui);
    mark('lodash', () => w._ && w._.chunk && w._.VERSION);
    mark('moment', () => w.moment && w.moment.version);
    mark('dayjs', () => w.dayjs);
    mark('d3', () => w.d3 && w.d3.select);
    mark('chartjs', () => w.Chart && w.Chart.register);
    mark('three', () => w.THREE && w.THREE.REVISION);
    mark('gsap', () => w.gsap);
    mark('swiper', () => w.Swiper);
    mark('prism', () => w.Prism && w.Prism.highlight);
    mark('hljs', () => w.hljs);
    mark('axios', () => w.axios && w.axios.get);
    mark('corejs', () => w['__core-js_shared__'] || w.core);
    mark('zone', () => w.Zone && w.Zone.current);
    mark('popper', () => w.Popper || w.createPopper);
    mark('bootstrap', () => w.bootstrap || (w.jQuery && w.jQuery.fn && w.jQuery.fn.modal && w.jQuery.fn.tooltip));
    mark('foundation', () => w.Foundation);
    mark('tailwind', () => {
      const probe = getComputedStyle(document.body || document.documentElement);
      if (probe.getPropertyValue('--tw-ring-inset') !== '' || probe.getPropertyValue('--tw-border-spacing-x') !== '') return true;
      const utility = /^(flex|grid|hidden|block|p[xytrbl]?-\d|m[xytrbl]?-\d|gap-\d|text-(xs|sm|base|lg|[2-9]?xl)|bg-[a-z]+-\d{2,3}|rounded(-[a-z0-9]+)?|w-\d|h-\d|items-center|justify-between)$/;
      let hits = 0;
      for (const el of Array.from(document.querySelectorAll('[class]')).slice(0, 400)) {
        for (const c of el.classList) if (utility.test(c)) hits += 1;
        if (hits > 40) return true;
      }
      return false;
    });
    mark('ga', () => typeof w.gtag === 'function' || typeof w.ga === 'function');
    mark('gtm', () => w.google_tag_manager);
    mark('fbq', () => typeof w.fbq === 'function');
    mark('hotjar', () => w.hj);
    mark('clarity', () => typeof w.clarity === 'function');
    mark('mixpanel', () => w.mixpanel && w.mixpanel.track);
    mark('amplitude', () => w.amplitude);
    mark('posthog', () => w.posthog && w.posthog.capture);
    mark('matomo', () => w._paq || w.Matomo);
    mark('intercom', () => w.Intercom);
    mark('shopify', () => w.Shopify);
    mark('drupal', () => w.Drupal);
    mark('firebase', () => w.firebase);
    mark('stripe', () => w.Stripe);
    mark('paypal', () => w.paypal);
    mark('grecaptcha', () => w.grecaptcha);
    mark('algolia', () => w.algoliasearch || w.docsearch);
    mark('webpack', () => w.webpackJsonp || Object.keys(w).some((k) => k.startsWith('webpackChunk')));
    mark('vite', () => document.querySelector('script[src*="/@vite/"]'));
    mark('cloudflare', () => w.__cfBeacon || document.querySelector('script[src*="/cdn-cgi/"]'));
    mark('netlify', () => w.netlifyIdentity);
    const versions = {};
    const version = (key, fn) => { try { const v = fn(); if (v) versions[key] = String(v).slice(0, 32); } catch (_) {} };
    version('jquery', () => w.jQuery.fn.jquery);
    version('react', () => w.React.version);
    version('vue', () => (w.Vue && w.Vue.version) || document.querySelector('[data-v-app]').__vue_app__.version);
    version('angular', () => document.querySelector('[ng-version]').getAttribute('ng-version'));
    version('next', () => w.next.version);
    version('bootstrap', () => (w.bootstrap && w.bootstrap.Tooltip && w.bootstrap.Tooltip.VERSION) || (w.jQuery && w.jQuery.fn.tooltip && w.jQuery.fn.tooltip.Constructor.VERSION));
    const list = (sel, attr) => Array.from(document.querySelectorAll(sel)).slice(0, 300).map((el) => String(el[attr] || '').slice(0, 300));
    return {
      scripts: list('script[src]', 'src'),
      links: list('link[href]', 'href'),
      head: document.head ? document.head.outerHTML.slice(0, 120000) : '',
      html: document.documentElement.outerHTML.slice(0, 300000),
      markers,
      generator: Array.from(document.querySelectorAll('meta[name="generator" i]')).slice(0, 5).map((m) => (m.getAttribute('content') || '').slice(0, 120)),
      versions
    };
  };
  const paletteSamples = () => {
    const map = new Map();
    const add = (value, weight, use) => {
      if (!value || weight <= 0) return;
      const key = value + '|' + use;
      const entry = map.get(key);
      if (entry) entry.w += weight; else map.set(key, { css: value, w: weight, u: use });
    };
    const all = document.body ? Array.from(document.body.getElementsByTagName('*')).slice(0, 3000) : [];
    for (const el of all) {
      if (isHost(el)) continue;
      const r = el.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0) continue;
      const style = H().styleOf(el);
      if (style.visibility === 'hidden' || style.display === 'none') continue;
      const area = Math.min(r.width * r.height, 4e6);
      add(style.backgroundColor, area, 'background');
      const own = Array.from(el.childNodes).some((n) => n.nodeType === 3 && n.data.trim());
      if (own) add(style.color, Math.max(1, (el.textContent || '').trim().length) * (parseFloat(style.fontSize) || 16) * 4, 'text');
      const bw = parseFloat(style.borderTopWidth) || 0;
      if (bw > 0 && style.borderTopStyle !== 'none') add(style.borderTopColor, (r.width + r.height) * 2 * bw, 'border');
    }
    if (document.body) add(H().styleOf(document.body).backgroundColor, window.innerWidth * window.innerHeight, 'background');
    add(H().styleOf(document.documentElement).backgroundColor, window.innerWidth * window.innerHeight, 'background');
    const out = [];
    for (const entry of map.values()) {
      const c = toRgba(entry.css);
      if (c) out.push({ c, w: Math.round(entry.w), u: entry.u });
      if (out.length >= 400) break;
    }
    return out;
  };
  // Spec 041 fix: finish the CSS transitions of `els` (and their pseudo-elements and
  // descendants); getAnimations() flushes style first. Keyframe animations are only counted.
  const settleTransitions = (els) => {
    let transitions = 0, animations = 0;
    for (const el of els) {
      if (!el.isConnected || typeof el.getAnimations !== 'function') continue;
      let list = [];
      try { list = el.getAnimations({ subtree: true }); } catch (_) { continue; }
      for (const a of list) {
        if (typeof CSSTransition !== 'undefined' && a instanceof CSSTransition) {
          try { a.finish(); transitions += 1; } catch (_) {}
        } else if (a.playState === 'running') animations += 1;
      }
    }
    return { transitions, animations };
  };
  const fontInfo = (el) => {
    const style = H().styleOf(el);
    const families = style.fontFamily.split(',').map((f) => f.trim().replace(/^["']|["']$/g, '')).filter(Boolean).slice(0, 12);
    const faces = [];
    const lower = families.map((f) => f.toLowerCase());
    let unreadable = 0;
    const walk = (rules, depth) => {
      if (!rules || depth > 6) return;
      for (const rule of rules) {
        if (faces.length >= 96) return;
        if (rule.type === 5 || (rule.constructor && rule.constructor.name === 'CSSFontFaceRule')) {
          const family = (rule.style.getPropertyValue('font-family') || '').trim().replace(/^["']|["']$/g, '');
          if (lower.includes(family.toLowerCase())) {
            const src = rule.style.getPropertyValue('src') || '';
            const urls = [];
            src.replace(/url\(\s*(['"]?)([^'")]+)\1\s*\)/g, (_, __, u) => { try { urls.push(new URL(u, rule.parentStyleSheet && rule.parentStyleSheet.href || document.baseURI).href); } catch (_) {} return ''; });
            faces.push({ family, weight: rule.style.getPropertyValue('font-weight') || null, style: rule.style.getPropertyValue('font-style') || null, stretch: rule.style.getPropertyValue('font-stretch') || null, display: rule.style.getPropertyValue('font-display') || null, unicodeRange: rule.style.getPropertyValue('unicode-range') || null, urls: urls.slice(0, 6) });
          }
        }
        if (rule.styleSheet) { try { walk(rule.styleSheet.cssRules, depth + 1); } catch (_) { unreadable += 1; } }
        if (rule.cssRules) walk(rule.cssRules, depth + 1);
      }
    };
    for (const s of Array.from(document.styleSheets)) { try { walk(s.cssRules, 0); } catch (_) { unreadable += 1; } }
    const loaded = [];
    try { document.fonts.forEach((face) => { if (loaded.length < 24 && lower.includes(face.family.replace(/^["']|["']$/g, '').toLowerCase())) loaded.push({ family: face.family.replace(/^["']|["']$/g, ''), weight: face.weight, style: face.style, status: face.status }); }); } catch (_) {}
    const preloads = Array.from(document.querySelectorAll('link[rel~="preload"][as="font"]')).slice(0, 12).map((l) => l.href);
    // Spec 041 R2: the @font-face candidates of the first family that has any (the host
    // runs the CSS font matching on them). document.fonts lists every face, readable
    // stylesheet or not; the CSSOM rule (when readable) adds its first src URL.
    const generic = ['serif', 'sans-serif', 'monospace', 'cursive', 'fantasy', 'system-ui', 'ui-serif', 'ui-sans-serif', 'ui-monospace', 'ui-rounded', 'emoji', 'math', 'fangsong', '-apple-system'];
    const norm = (v) => String(v || '').trim().toLowerCase().replace(/\s+/g, ' ');
    // unicode-range in one canonical form (serializations differ between CSSOM and FontFace).
    const ranges = (v) => {
      if (!v) return 'all';
      const out = [];
      for (const part of String(v).split(',')) {
        const m = /^\s*u\+([0-9a-f?]{1,6})(?:-([0-9a-f]{1,6}))?\s*$/i.exec(part);
        if (!m) return norm(v);
        const lo = parseInt(m[1].replace(/\?/g, '0'), 16);
        const hi = m[2] ? parseInt(m[2], 16) : parseInt(m[1].replace(/\?/g, 'f'), 16);
        out.push(lo + '-' + hi);
      }
      return out.join(',') === '0-1114111' ? 'all' : out.join(',');
    };
    let matchFamily = null;
    const candidates = [];
    for (const family of families) {
      const lowerFamily = family.toLowerCase();
      if (generic.includes(lowerFamily)) continue;
      const fromDocument = [];
      try { document.fonts.forEach((face) => { if (fromDocument.length < 96 && face.family.replace(/^["']|["']$/g, '').toLowerCase() === lowerFamily) fromDocument.push(face); }); } catch (_) {}
      const rules = faces.filter((f) => f.family.toLowerCase() === lowerFamily);
      if (!fromDocument.length && !rules.length) continue;
      matchFamily = family;
      const srcOf = (w, s, t, u) => {
        const same = (r) => norm(r.weight || 'normal') === norm(w) && norm(r.style || 'normal') === norm(s) && norm(r.stretch || 'normal') === norm(t);
        const rule = rules.find((r) => same(r) && ranges(r.unicodeRange) === ranges(u)) || rules.find(same);
        return rule && rule.urls.length ? rule.urls[0] : null;
      };
      for (const face of fromDocument) candidates.push({ weight: face.weight, style: face.style, stretch: face.stretch, status: face.status, src: srcOf(face.weight, face.style, face.stretch, face.unicodeRange), unicodeRange: ranges(face.unicodeRange) === 'all' ? undefined : face.unicodeRange });
      if (!fromDocument.length) for (const r of rules.slice(0, 96)) candidates.push({ weight: r.weight || 'normal', style: r.style || 'normal', stretch: r.stretch || 'normal', status: null, src: r.urls[0] || null, unicodeRange: r.unicodeRange || undefined });
      break;
    }
    // Chromium reports the fonts of a node's OWN text runs: use the first descendant with
    // visible text when the element has none (e.g. `body`), and say which one it was.
    let textNode = null;
    const own = Array.from(el.childNodes).some((n) => n.nodeType === 3 && n.data.trim());
    if (!own) {
      const walker = el.ownerDocument.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode(), seen = 0; node && seen < 5000; node = walker.nextNode(), seen++) {
        const parent = node.parentElement;
        if (node.data.trim() && parent && !['script', 'style', 'noscript', 'template'].includes(parent.localName) && H().isVisible(parent)) { textNode = node; break; }
      }
    }
    st.fontTarget = textNode ? textNode.parentElement : el;
    const renderedFrom = textNode ? describe(textNode.parentElement) : undefined;
    // Distinct non-space code points of the text (bounded): which unicode-range subset
    // renders it. The host uses them for matching and drops them from the result.
    const textCodePoints = [];
    {
      const source = (textNode ? textNode.data : (el.innerText || el.textContent || '')).slice(0, 2000);
      const seen = new Set();
      for (const ch of source) {
        if (/\s/.test(ch)) continue;
        const cp = ch.codePointAt(0);
        if (!seen.has(cp)) { seen.add(cp); textCodePoints.push(cp); if (textCodePoints.length >= 512) break; }
      }
    }
    return Object.assign(describe(el), {
      renderedFrom,
      declared: style.fontFamily.slice(0, 300), families,
      size: style.fontSize, weight: style.fontWeight, style: style.fontStyle, lineHeight: style.lineHeight,
      letterSpacing: style.letterSpacing, variant: style.fontVariant, stretch: style.fontStretch,
      color: style.color, colorRgba: toRgba(style.color),
      variationSettings: style.fontVariationSettings,
      synthesis: { weight: style.fontSynthesisWeight || null, style: style.fontSynthesisStyle || null },
      matchFamily, faceCandidates: candidates, textCodePoints,
      fontFaces: faces.slice(0, 24), documentFonts: loaded, preloads, unreadableStylesheets: unreadable,
      textSample: (el.innerText || el.textContent || '').trim().slice(0, 60)
    });
  };
  const cssGrid = (el) => {
    const style = H().styleOf(el);
    const display = style.display;
    if (display !== 'grid' && display !== 'inline-grid') return Object.assign(describe(el), { grid: false, display });
    const split = (value) => value === 'none' ? [] : value.split(/\s+(?![^(]*\))/).filter(Boolean).slice(0, 64);
    const items = Array.from(el.children).filter((c) => !isHost(c)).slice(0, 24).map((c) => {
      const s = H().styleOf(c);
      return { ref: H().refFor(c), tag: c.localName, column: s.gridColumn, row: s.gridRow, area: s.gridArea, rect: rectJson(toDoc(viewRect(c))) };
    });
    return Object.assign(describe(el), {
      grid: true, display,
      columns: split(style.gridTemplateColumns), rows: split(style.gridTemplateRows),
      areas: style.gridTemplateAreas === 'none' ? null : style.gridTemplateAreas.slice(0, 500),
      columnGap: style.columnGap, rowGap: style.rowGap, autoFlow: style.gridAutoFlow,
      justifyItems: style.justifyItems, alignItems: style.alignItems,
      rect: rectJson(toDoc(viewRect(el))), items, itemsTruncated: el.children.length > 24
    });
  };
  const laser = (x, y, ms) => {
    ensureHost();
    const g = svg('g', {}, st.groups.laser);
    svg('circle', { cx: x, cy: y, r: 14, fill: rgba(st.palette.measure, 0.25) }, g);
    svg('circle', { cx: x, cy: y, r: 6, fill: st.palette.measure, stroke: st.palette.labelText, 'stroke-width': 2 }, g);
    try { g.animate([{ opacity: 1 }, { opacity: 1, offset: 0.7 }, { opacity: 0 }], { duration: ms, fill: 'forwards' }); } catch (_) {}
    setTimeout(() => { if (g.parentNode) g.parentNode.removeChild(g); }, ms);
  };

  // ---------- spec 049: facts for diagnose / spacing / cascade / reference ----------
  const parentOf = (node) => node.parentElement || (node.getRootNode && node.getRootNode().host) || null;
  const stackReason = (el, style, parentStyle) => {
    if (el === document.documentElement) return 'root';
    const pos = style.position, z = style.zIndex;
    if (pos === 'fixed' || pos === 'sticky') return 'position:' + pos;
    if (z !== 'auto' && (pos !== 'static' || (parentStyle && /flex|grid/.test(parentStyle.display)))) return 'z-index';
    if (parseFloat(style.opacity) < 1) return 'opacity';
    if (style.transform && style.transform !== 'none') return 'transform';
    if (style.filter && style.filter !== 'none') return 'filter';
    if (style.backdropFilter && style.backdropFilter !== 'none') return 'backdrop-filter';
    if (style.perspective && style.perspective !== 'none') return 'perspective';
    if (style.clipPath && style.clipPath !== 'none') return 'clip-path';
    if (style.maskImage && style.maskImage !== 'none') return 'mask';
    if (style.mixBlendMode && style.mixBlendMode !== 'normal') return 'mix-blend-mode';
    if (style.isolation === 'isolate') return 'isolation';
    if (/layout|paint|strict|content/.test(style.contain || '')) return 'contain';
    if (style.containerType && style.containerType !== 'normal') return 'container-type';
    if (/transform|opacity|filter|perspective/.test(style.willChange || '')) return 'will-change';
    return '';
  };
  // Stacking contexts from the root down to `el`; the last entry is `el` itself.
  const stackChain = (el, keys) => {
    const path = [];
    for (let node = el; node && node.nodeType === 1; node = parentOf(node)) path.unshift(node);
    const chain = [];
    let positioned = false;
    path.forEach((node, i) => {
      const style = H().styleOf(node);
      const reason = stackReason(node, style, i > 0 ? H().styleOf(path[i - 1]) : null);
      const self = i === path.length - 1;
      if (style.position !== 'static') positioned = true;
      if (!reason && !self) return;
      if (!keys.has(node)) keys.set(node, keys.size + 1);
      const z = parseInt(style.zIndex, 10);
      const takesZ = style.position !== 'static' || (i > 0 && /flex|grid/.test(H().styleOf(path[i - 1]).display));
      chain.push({ key: keys.get(node), selector: selectorFor(node), zIndex: Number.isFinite(z) && takesZ ? z : null, reason, positioned });
      // Below a stacking context the "positioned" layer starts over.
      if (reason) positioned = false;
    });
    return chain;
  };
  const INTERACTIVE = 'a[href],button,input:not([type="hidden"]),select,textarea,summary,[role="button"],[role="link"],[role="checkbox"],[role="radio"],[role="switch"],[role="tab"],[role="menuitem"],[onclick]';
  const quad = (o) => [o.top, o.right, o.bottom, o.left].map(round);
  const hiddenFact = (el) => {
    for (let node = el; node && node.nodeType === 1; node = parentOf(node)) {
      const s = H().styleOf(node);
      const by = node === el ? undefined : selectorFor(node);
      if (s.display === 'none') return { reason: 'display:none', by };
      if (parseFloat(s.opacity) === 0) return { reason: 'opacity:0', by };
      if (node !== el && s.contentVisibility === 'hidden') return { reason: 'content-visibility:hidden', by };
    }
    const own = H().styleOf(el).visibility;
    if (own === 'hidden' || own === 'collapse') return { reason: 'visibility:' + own };
    return null;
  };
  const diagnoseFacts = (el, keys) => {
    const style = H().styleOf(el);
    const vr = viewRect(el);
    const parent = el.parentElement && el.parentElement !== document.documentElement ? el.parentElement : null;
    const parentStyle = parent ? H().styleOf(parent) : null;
    const m = sides(style, 'margin', ''), p = sides(style, 'padding', ''), b = sides(style, 'border', 'Width');
    const ownText = Array.from(el.childNodes).some((n) => n.nodeType === 3 && n.data.trim());
    const inlineKids = el.children.length > 0 && Array.from(el.children).every((c) => /^inline/.test(H().styleOf(c).display));
    const field = (el.localName === 'input' || el.localName === 'textarea') && !!el.value;
    const hasText = ownText || field || (inlineKids && !!(el.textContent || '').trim());
    const name = H().nameOf(el);
    const facts = Object.assign(describe(el), {
      role: H().roleOf(el, el.localName) || '', name: H().isSensitiveField(el) ? '' : name.slice(0, 80),
      interactive: !!(el.matches && el.matches(INTERACTIVE)),
      inline: style.display === 'inline' && !!parent && Array.from(parent.childNodes).some((n) => n.nodeType === 3 && n.data.trim()),
      hasText, rect: rectJson(toDoc(vr)), margin: quad(m), border: quad(b), padding: quad(p),
      content: [round(Math.max(0, (el.clientWidth || vr.width) - p.left - p.right)), round(Math.max(0, (el.clientHeight || vr.height) - p.top - p.bottom))],
      display: style.display, position: style.position, overflowX: style.overflowX, overflowY: style.overflowY,
      client: [el.clientWidth, el.clientHeight], scroll: [el.scrollWidth, el.scrollHeight],
      hidden: hiddenFact(el), clips: [], sampled: 0, covers: [], chain: stackChain(el, keys),
      docWidth: document.documentElement.clientWidth
    });
    if (hasText) facts.text = { ellipsis: /ellipsis/.test(style.textOverflow || ''), lineClamp: !!style.webkitLineClamp && style.webkitLineClamp !== 'none' };
    if (parent) {
      const display = parentStyle.display;
      const flex = /flex/.test(display), grid = /grid/.test(display);
      const pr = toDoc(viewRect(parent));
      facts.parent = {
        selector: selectorFor(parent), display,
        direction: flex ? parentStyle.flexDirection : '', wrap: flex && parentStyle.flexWrap !== 'nowrap' ? parentStyle.flexWrap : '',
        gap: flex || grid ? [num(parentStyle.rowGap), num(parentStyle.columnGap)] : [0, 0],
        alignItems: flex || grid ? parentStyle.alignItems : '', justifyContent: flex || grid ? parentStyle.justifyContent : '',
        columns: grid ? String(parentStyle.gridTemplateColumns).slice(0, 120) : '',
        overflow: parentStyle.overflowX === parentStyle.overflowY ? parentStyle.overflowX : parentStyle.overflowX + ' ' + parentStyle.overflowY,
        rect: rectJson(pr)
      };
      if (flex) facts.flex = style.flexGrow + ' ' + style.flexShrink + ' ' + style.flexBasis;
      if ((flex || grid) && style.alignSelf !== 'auto' && style.alignSelf !== 'normal') facts.alignSelf = style.alignSelf;
      if (flex || grid) facts.minWidth = style.minWidth;
    }
    if (facts.hidden || vr.width <= 0 || vr.height <= 0) return facts;
    // Ancestors whose overflow cuts the box. An absolutely positioned box is only cut by
    // its containing block chain; a fixed one by none.
    let pos = style.position, scroller = false;
    for (let a = parentOf(el); a && a.nodeType === 1 && a !== document.body && a !== document.documentElement; a = parentOf(a)) {
      if (pos === 'fixed') break;
      const s = H().styleOf(a);
      if (pos === 'absolute' && s.position === 'static') continue;
      pos = s.position;
      const ox = s.overflowX !== 'visible', oy = s.overflowY !== 'visible';
      if (!ox && !oy) continue;
      if (ox) scroller = true;
      const ar = viewRect(a), ab = sides(s, 'border', 'Width');
      const box = { l: ar.x + ab.left, t: ar.y + ab.top, r: ar.x + ar.width - ab.right, b: ar.y + ar.height - ab.bottom };
      const cut = {
        top: oy ? Math.min(vr.height, Math.max(0, box.t - vr.y)) : 0, bottom: oy ? Math.min(vr.height, Math.max(0, vr.y + vr.height - box.b)) : 0,
        left: ox ? Math.min(vr.width, Math.max(0, box.l - vr.x)) : 0, right: ox ? Math.min(vr.width, Math.max(0, vr.x + vr.width - box.r)) : 0
      };
      if (cut.top >= 0.5 || cut.bottom >= 0.5 || cut.left >= 0.5 || cut.right >= 0.5) {
        facts.clips.push({ by: selectorFor(a), overflow: s.overflowX === s.overflowY ? s.overflowX : (ox ? s.overflowX : s.overflowY), top: round(cut.top), right: round(cut.right), bottom: round(cut.bottom), left: round(cut.left) });
      }
    }
    // Inside a horizontal scroller, being wider than the page is the design.
    if (scroller) facts.docWidth = 0;
    // Hit test: the center and four inset corners, where they are in the viewport.
    const inset = Math.min(4, vr.width / 4, vr.height / 4);
    const points = [[vr.x + vr.width / 2, vr.y + vr.height / 2], [vr.x + inset, vr.y + inset], [vr.x + vr.width - inset, vr.y + inset],
      [vr.x + inset, vr.y + vr.height - inset], [vr.x + vr.width - inset, vr.y + vr.height - inset]];
    const within = (a, d) => { for (let n = d; n; n = parentOf(n)) if (n === a) return true; return false; };
    const covers = new Map();
    if (style.pointerEvents === 'none') facts.hitTest = 'skipped: pointer-events:none';
    else points.forEach(([x, y], i) => {
      if (x < 0 || y < 0 || x >= window.innerWidth || y >= window.innerHeight) return;
      facts.sampled += 1;
      const hit = hitAt(x, y);
      if (!hit || isHost(hit) || within(el, hit) || within(hit, el)) return;
      // The element to blame: the outermost positioned box / stacking context of the hit
      // that does not contain the target.
      let cover = hit;
      for (let n = hit; n && n.nodeType === 1 && !within(n, el); n = parentOf(n)) {
        const s = H().styleOf(n);
        if (s.position !== 'static' || stackReason(n, s, null)) cover = n;
      }
      const entry = covers.get(cover) || { points: 0, center: false };
      entry.points += 1;
      if (i === 0) entry.center = true;
      covers.set(cover, entry);
    });
    if (!facts.sampled && !facts.hitTest) facts.hitTest = 'skipped: outside the viewport (scrollTo it to test overlap)';
    for (const [cover, entry] of covers) {
      facts.covers.push(Object.assign({ ref: H().refFor(cover), selector: selectorFor(cover), laterInDom: !!(el.compareDocumentPosition(cover) & 4), chain: stackChain(cover, keys) }, entry));
    }
    return facts;
  };
  const refTargets = (targets, limit, strict) => {
    const els = [];
    for (const t of targets) {
      if (els.length >= limit) break;
      let el = null;
      try { el = H().resolveRef(t.ref, t.revision === undefined ? null : t.revision); } catch (e) { if (strict) throw e; }
      if (el && !isHost(el)) els.push(el);
    }
    return els;
  };
  const contentBox = (el) => {
    const s = H().styleOf(el), r = toDoc(viewRect(el));
    const p = sides(s, 'padding', ''), b = sides(s, 'border', 'Width');
    return { x: r.x + b.left + p.left, y: r.y + b.top + p.top, width: Math.max(0, r.width - b.left - b.right - p.left - p.right), height: Math.max(0, r.height - b.top - b.bottom - p.top - p.bottom) };
  };
  const spacingFacts = (o) => {
    const els = refTargets(o.targets, 200, o.strict);
    let items = els, container = null, mode = 'matches';
    if (els.length === 1) {
      container = els[0]; mode = 'children';
      items = Array.from(container.children).filter((c) => {
        if (isHost(c)) return false;
        const s = H().styleOf(c);
        if (s.display === 'none' || s.position === 'absolute' || s.position === 'fixed') return false;
        const r = c.getBoundingClientRect();
        return r.width > 0 && r.height > 0;
      });
    } else if (els.length > 1 && els.every((e) => e.parentElement === els[0].parentElement)) container = els[0].parentElement;
    const total = items.length;
    const out = items.slice(0, o.limit).map((el) => Object.assign(describe(el), { rect: rectJson(toDoc(viewRect(el))) }));
    let box = null;
    if (container) {
      const s = H().styleOf(container);
      box = { selector: selectorFor(container), ref: H().refFor(container), display: s.display, rect: rectJson(contentBox(container)) };
      if (/flex|grid/.test(s.display)) { box.gap = [num(s.rowGap), num(s.columnGap)]; if (/flex/.test(s.display)) box.direction = s.flexDirection; }
    }
    return { items: out, total, truncated: total > out.length, container: box, mode };
  };
  const drawSpacing = (o) => {
    const refs = o.refs.map((ref) => { try { return new WeakRef(H().resolveRef(ref, null)); } catch (_) { return null; } });
    const segments = o.segments, flags = o.flags || [];
    addMark((g) => {
      refs.forEach((ref, i) => {
        const el = ref && ref.deref();
        if (!el || !el.isConnected) return;
        const flagged = flags.find((f) => f.index === i + 1);
        outline(g, toDoc(viewRect(el)), flagged ? st.palette.measure : st.palette.guide, 1, flagged ? { 'stroke-dasharray': '4 3' } : { opacity: 0.7 });
      });
      for (const sgm of segments) {
        if (Math.hypot(sgm.x2 - sgm.x1, sgm.y2 - sgm.y1) < 0.5) continue;
        measureLabel(g, sgm.x1, sgm.y1, sgm.x2, sgm.y2, sgm.label, sgm.outlier ? st.palette.measure : st.palette.guide);
      }
      refs.forEach((ref, i) => {
        const flagged = flags.find((f) => f.index === i + 1);
        const el = ref && ref.deref();
        if (!flagged || !el || !el.isConnected) return;
        const r = toDoc(viewRect(el));
        const l = label(g, 0, 0, flagged.text, { bg: st.palette.measure, mono: true });
        const e = flagged.edge, d = flagged.delta || 0;
        // The line the other items share, across the whole set, and the chip on the edge that is off it.
        const all = refs.map((x) => x && x.deref()).filter((x) => x && x.isConnected).map((x) => toDoc(viewRect(x)));
        const x0 = Math.min.apply(null, all.map((a) => a.x)), x1 = Math.max.apply(null, all.map((a) => a.x + a.width));
        const y0 = Math.min.apply(null, all.map((a) => a.y)), y1 = Math.max.apply(null, all.map((a) => a.y + a.height));
        if (e === 'left' || e === 'right' || (e === 'center' && o.axis === 'y')) {
          const edgeX = e === 'left' ? r.x : e === 'right' ? r.x + r.width : r.x + r.width / 2;
          line(g, edgeX - d, y0 - 6, edgeX - d, y1 + 6, st.palette.measure, 1, { 'stroke-dasharray': '3 3' });
          place(l, e === 'right' ? edgeX - l.width + 4 : edgeX - 4, r.y - 9);
        } else {
          const edgeY = e === 'top' ? r.y : e === 'bottom' ? r.y + r.height : r.y + r.height / 2;
          line(g, x0 - 6, edgeY - d, x1 + 6, edgeY - d, st.palette.measure, 1, { 'stroke-dasharray': '3 3' });
          place(l, r.x + r.width - 4, edgeY - 9);
        }
      });
    });
    return { drawn: segments.length };
  };
  const drawDiagnose = (o) => {
    const items = o.items.map((item) => {
      let el = null;
      try { el = H().resolveRef(item.ref, null); } catch (_) { el = null; }
      const related = (item.related || []).map((r) => { let e = null; try { e = r.ref ? H().resolveRef(r.ref, null) : deepFind(r.selector); } catch (_) { e = null; } return e ? { ref: new WeakRef(e), text: r.text } : null; }).filter(Boolean);
      return el ? { ref: new WeakRef(el), text: item.text, error: item.error, related } : null;
    }).filter(Boolean);
    addMark((g) => {
      // Every outline first and every chip on top: a later box never hides an earlier chip.
      const boxes = svg('g', {}, g), chips = svg('g', {}, g);
      const seen = new Set();
      for (const item of items) {
        const el = item.ref.deref();
        if (!el || !el.isConnected) continue;
        const r = toDoc(viewRect(el));
        const ink = item.error ? st.palette.measure : st.palette.annotation;
        svg('rect', { x: Math.round(r.x), y: Math.round(r.y), width: Math.round(r.width), height: Math.round(r.height), fill: rgba(ink, 0.1) }, boxes);
        outline(boxes, r, ink, 2);
        place(label(chips, 0, 0, short(item.text, 56), { bg: ink }), r.x, r.y - 22 < 2 ? r.y + r.height + 4 : r.y - 22);
      }
      for (const item of items) {
        if (!item.ref.deref()) continue;
        for (const rel of item.related) {
          const other = rel.ref.deref();
          if (!other || !other.isConnected || seen.has(other)) continue;
          seen.add(other);
          const rr = toDoc(viewRect(other));
          outline(boxes, rr, st.palette.guide, 1.5, { 'stroke-dasharray': '5 4' });
          place(label(chips, 0, 0, short(rel.text, 40), { bg: st.palette.guide }), rr.x + rr.width - 8, rr.y + rr.height + 4);
        }
      }
    });
    return { drawn: items.length };
  };
  // Spec 049 R08: the reference image (or its differences) over the page. The PNG comes
  // as bytes and is decoded with createImageBitmap: no URL is fetched, so `img-src` of the
  // page's CSP does not apply.
  const referenceRender = (layer) => {
    if (!st.refCanvas) return;
    const image = st.refImage;
    if (!layer || !image || image.key !== layer.key || !image.bitmap) { css(st.refCanvas, { display: 'none' }); return; }
    if (st.refCanvas.width !== image.bitmap.width || st.refCanvas.height !== image.bitmap.height) { st.refCanvas.width = image.bitmap.width; st.refCanvas.height = image.bitmap.height; }
    const ctx = st.refCanvas.getContext('2d');
    ctx.clearRect(0, 0, st.refCanvas.width, st.refCanvas.height);
    ctx.drawImage(image.bitmap, 0, 0);
    css(st.refCanvas, { display: 'block', left: image.x + 'px', top: image.y + 'px', width: image.width + 'px', height: image.height + 'px', opacity: layer.opacity });
  };
  const referenceSet = (o) => {
    ensureHost();
    const entry = { key: o.key, x: window.scrollX, y: window.scrollY, width: o.width, height: o.height, bitmap: null, error: null };
    st.refImage = entry;
    try {
      const raw = atob(o.png);
      const bytes = new Uint8Array(raw.length);
      for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
      createImageBitmap(new Blob([bytes], { type: 'image/png' })).then((bitmap) => {
        entry.bitmap = bitmap;
        if (st.scene) referenceRender(st.scene.reference);
      }, (error) => { entry.error = String(error && error.message || error); });
    } catch (error) { entry.error = String(error && error.message || error); }
    return { key: o.key };
  };

  // ---------- entry point ----------
  const strip = (list) => list.map((m) => { const c = Object.assign({}, m); delete c.el; return c; });
  api.run = (o) => {
    switch (o.op) {
      case 'render': return Object.assign(render(o.scene), { navigationProbe: true });
      case 'clearMarks': clearMarks(); return { cleared: true };
      case 'hide': if (st.base) css(st.base, { display: 'none' }); st.hidden = true; return { hidden: !!st.base };
      case 'show': if (st.base) css(st.base, { display: 'block' }); st.hidden = false; return { hidden: false };
      case 'inspect': {
        const { el } = resolve(o.target);
        const data = inspect(el);
        if (o.highlight) { ensureHost(); st.palette = o.palette; const ref = new WeakRef(el); addMark((g) => { const e = ref.deref(); if (e && e.isConnected) boxModel(g, e); }); }
        return { element: data };
      }
      case 'rects': {
        const a = resolve(o.from);
        const rectOf = (r) => r.point ? { x: r.point.x + window.scrollX, y: r.point.y + window.scrollY, width: 0, height: 0 } : toDoc(viewRect(r.el));
        // Spec 049 R06: `to:{box}` — the padding box of the parent, or the viewport.
        if (o.to.box === 'viewport') {
          const root = document.documentElement;
          return { from: rectOf(a), to: { x: window.scrollX, y: window.scrollY, width: root.clientWidth, height: root.clientHeight }, fromElement: a.point ? null : describe(a.el), toElement: null, toBox: 'viewport' };
        }
        if (o.to.box === 'parent') {
          const parent = a.el && !a.point ? a.el.parentElement : null;
          if (!parent) throw new Error('NO_TARGET:box parent needs an element with a parent in `from`');
          const s = H().styleOf(parent), pr = toDoc(viewRect(parent)), pb = sides(s, 'border', 'Width');
          const inner = { x: pr.x + pb.left, y: pr.y + pb.top, width: Math.max(0, pr.width - pb.left - pb.right), height: Math.max(0, pr.height - pb.top - pb.bottom) };
          return { from: rectOf(a), to: inner, fromElement: describe(a.el), toElement: describe(parent), toBox: 'parent' };
        }
        const b = resolve(o.to);
        return { from: rectOf(a), to: rectOf(b), fromElement: a.point ? null : describe(a.el), toElement: b.point ? null : describe(b.el) };
      }
      case 'drawMeasure': {
        st.palette = o.palette;
        const segments = o.segments, from = o.from, to = o.to;
        addMark((g) => {
          for (const r of [from, to]) if (r.width > 0 && r.height > 0) outline(g, r, st.palette.guide, 1, { 'stroke-dasharray': '4 3' });
          for (const s of segments) measureLabel(g, s.x1, s.y1, s.x2, s.y2, s.label, st.palette.measure);
        });
        return { drawn: segments.length };
      }
      case 'colorProbe': {
        const r = resolve(o.target);
        let point = r.point;
        if (!point) {
          const vr = viewRect(r.el);
          const x0 = Math.max(0, vr.x), y0 = Math.max(0, vr.y);
          const x1 = Math.min(window.innerWidth, vr.x + vr.width), y1 = Math.min(window.innerHeight, vr.y + vr.height);
          if (x1 <= x0 || y1 <= y0) throw new Error('OUT_OF_VIEWPORT:element is not in the viewport; scroll it into view first');
          point = { x: (x0 + x1) / 2, y: (y0 + y1) / 2 };
        }
        const data = inspect(r.el);
        return { point: { x: round(point.x), y: round(point.y) }, cssViewport: { width: window.innerWidth, height: window.innerHeight }, element: { tag: data.tag, ref: data.ref, selector: data.selector }, css: data.css, colors: data.colors, backgroundUncertain: data.backgroundUncertain, fontPx: data.fontPx, fontWeight: data.fontWeight, overlaysShown: !!(st.base && !st.hidden && st.host && st.host.isConnected) };
      }
      case 'font': return { font: fontInfo(resolve(o.target).el) };
      // Spec 041 R1: elements for `style`/`align` (refs resolved by the host's core find).
      case 'styleTargets': {
        const els = [];
        let stale = 0;
        for (const t of o.targets) {
          if (els.length >= o.limit) break;
          let el = null;
          try { el = H().resolveRef(t.ref, t.revision === undefined ? null : t.revision); } catch (e) { if (o.strict) throw e; stale += 1; }
          if (el && !isHost(el)) els.push(el);
        }
        st.styleTargets = els;
        return { count: els.length, stale };
      }
      case 'styleRead': {
        const out = [];
        // Spec 041 fix: a forced state starts the element's CSS transitions; finish them so
        // the read is the end-state value, not the first frame of the transition.
        const settled = o.settle ? settleTransitions(st.styleTargets || []) : null;
        for (const el of st.styleTargets || []) {
          if (!el.isConnected) continue;
          const cs = el.ownerDocument.defaultView.getComputedStyle(el, o.pseudo || null);
          const values = {};
          for (const name of o.properties) values[name] = cs.getPropertyValue(name);
          const vr = viewRect(el);
          out.push(Object.assign(describe(el), { index: out.length + 1, name: H().nameOf(el).slice(0, 80), rect: rectJson(toDoc(vr)), visible: H().isVisible(el), values }));
        }
        return { matches: out, settled };
      }
      // After the forced state is cleared: finish the transitions back to the normal style,
      // so nothing is left animating (no visible fade, no mid-transition read afterwards).
      case 'styleSettle': return settleTransitions(st.styleTargets || []);
      case 'styleClear': st.styleTargets = []; return { cleared: true };
      case 'rectsOf': {
        const out = [];
        for (const t of o.targets) {
          const el = H().resolveRef(t.ref, t.revision === undefined ? null : t.revision);
          out.push({ ref: t.ref, tag: el.localName, rect: rectJson(toDoc(viewRect(el))) });
        }
        return { rects: out };
      }
      case 'cssGrid': return { cssGrid: cssGrid(resolve(o.target).el) };
      case 'diagnoseFacts': {
        const keys = new Map();
        return { facts: refTargets(o.targets, o.limit, o.strict).map((el) => diagnoseFacts(el, keys)) };
      }
      case 'drawDiagnose': st.palette = o.palette; return drawDiagnose(o);
      case 'spacingFacts': return spacingFacts(o);
      case 'drawSpacing': st.palette = o.palette; return drawSpacing(o);
      case 'cascadeTarget': {
        const { el } = resolve(o.target);
        st.cascadeTarget = el;
        const cs = el.ownerDocument.defaultView.getComputedStyle(el);
        const computed = {};
        for (const name of o.properties) computed[name] = cs.getPropertyValue(name).trim();
        const ancestors = [];
        for (let node = parentOf(el); node && node.nodeType === 1 && ancestors.length < 64; node = parentOf(node)) ancestors.push(selectorFor(node));
        return { element: describe(el), computed, ancestors };
      }
      case 'cascadeClear': st.cascadeTarget = null; return { cleared: true };
      case 'regionElements': {
        // Regions come in frame (device) pixels of the viewport capture.
        const k = o.frameWidth && window.innerWidth ? o.frameWidth / window.innerWidth : 1;
        return { scale: round(k), regions: o.regions.map((d) => {
          const r = { x: d.x / k, y: d.y / k, width: d.width / k, height: d.height / k };
          const out = { rect: rectJson(toDoc(r)) };
          const el = hitAt(Math.min(window.innerWidth - 1, Math.max(0, r.x + r.width / 2)), Math.min(window.innerHeight - 1, Math.max(0, r.y + r.height / 2)));
          if (el && !isHost(el)) out.element = Object.assign(describe(el), { name: H().isSensitiveField(el) ? '' : H().nameOf(el).slice(0, 80), rect: rectJson(toDoc(viewRect(el))) });
          return out;
        }) };
      }
      case 'drawRegions': {
        st.palette = o.palette;
        const regions = o.regions;
        addMark((g) => {
          regions.forEach((r, i) => {
            outline(g, r, st.palette.measure, 1.5, { 'stroke-dasharray': '5 4' });
            place(label(g, 0, 0, String(i + 1), { bg: st.palette.measure, mono: true }), r.x, r.y - 20 < 2 ? r.y + 2 : r.y - 20);
          });
        });
        return { drawn: regions.length };
      }
      case 'referenceSet': st.palette = o.palette; return referenceSet(o);
      case 'referenceState': return { key: st.refImage ? st.refImage.key : null, ready: !!(st.refImage && st.refImage.bitmap), failure: st.refImage ? st.refImage.error : null };
      case 'find': {
        const { out, total } = findAll(o);
        if (o.highlight && out.length) { ensureHost(); st.palette = o.palette; highlightMatches(out); }
        return { matches: strip(out), total, truncated: total > out.length };
      }
      case 'xray': {
        ensureHost();
        st.palette = o.palette;
        st.xray = { max: o.maxElements, elements: xrayCollect(o.maxElements), doc: document };
        return { summary: xraySummary(o.maxElements) };
      }
      case 'media': return mediaConditions();
      case 'viewport': return Object.assign(viewportInfo(), { media: mediaConditions() });
      case 'page': return { fingerprint: fingerprint(), samples: o.palette ? paletteSamples() : [], title: document.title.slice(0, 300), lang: document.documentElement.getAttribute('lang') };
      case 'laser': st.palette = o.palette; laser(o.x, o.y, o.durationMs); return { laser: { x: o.x, y: o.y, durationMs: o.durationMs } };
      case 'state': return { installed: true, connected: !!(st.host && st.host.isConnected), marks: st.marks.length, listening: st.listening, hidden: st.hidden };
      default: throw new Error('canopy runtime: unknown op ' + o.op);
    }
  };
  api.destroy = () => {
    if (st.listening) { window.removeEventListener('scroll', onScroll, { capture: true }); window.removeEventListener('resize', onResize); }
    if (st.host && st.host.parentNode) st.host.parentNode.removeChild(st.host);
  };
  Object.defineProperty(api, 'fontTarget', { get: () => st.fontTarget });
  Object.defineProperty(api, 'styleTargets', { get: () => st.styleTargets });
  Object.defineProperty(api, 'cascadeTarget', { get: () => st.cascadeTarget });
  Object.defineProperty(api, 'host', { get: () => st.host });
  try {
    Object.defineProperty(window, '__nautazCanopy', { value: api, configurable: true, enumerable: false, writable: false });
  } catch (_) {
    window.__nautazCanopy = api;
  }
  return api;
})
