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
    listening: false, raf: 0, hidden: false, fontTarget: null, laser: [], styleTargets: []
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
  const label = (group, x, y, text, opts) => {
    const o = opts || {};
    const g = svg('g', {}, group);
    const t = svg('text', { x: x + 6, y: y + 13, fill: o.ink || st.palette.labelText, 'font-family': o.mono ? MONO : FONT, 'font-size': o.size || 11, 'font-weight': 600 }, g);
    t.textContent = text;
    const width = Math.max(18, (t.getComputedTextLength ? t.getComputedTextLength() : text.length * 6.5) + 12);
    const bg = svg('rect', { x, y, width, height: 18, rx: 4, fill: o.bg || st.palette.labelBackground }, null);
    g.insertBefore(bg, t);
    return { g, width };
  };
  const measureLabel = (group, x1, y1, x2, y2, text, color) => {
    svg('line', { x1, y1, x2, y2, stroke: color, 'stroke-width': 1.5 }, group);
    const capped = (x, y, horizontal) => horizontal
      ? svg('line', { x1: x, y1: y - 5, x2: x, y2: y + 5, stroke: color, 'stroke-width': 1.5 }, group)
      : svg('line', { x1: x - 5, y1: y, x2: x + 5, y2: y, stroke: color, 'stroke-width': 1.5 }, group);
    const horizontal = Math.abs(x2 - x1) >= Math.abs(y2 - y1);
    capped(x1, y1, horizontal); capped(x2, y2, horizontal);
    const l = label(group, 0, 0, text, { bg: color, ink: st.palette.labelText, mono: true });
    const mx = (x1 + x2) / 2 - l.width / 2, my = (y1 + y2) / 2 - 9;
    l.g.setAttribute('transform', 'translate(' + round(mx) + ',' + round(my) + ')');
  };
  const boxModel = (group, el, color) => {
    const style = H().styleOf(el);
    const r = toDoc(viewRect(el));
    const m = sides(style, 'margin', ''), p = sides(style, 'padding', ''), b = sides(style, 'border', 'Width');
    svg('rect', { x: r.x - m.left, y: r.y - m.top, width: Math.max(0, r.width + m.left + m.right), height: Math.max(0, r.height + m.top + m.bottom), fill: rgba(st.palette.margin, 0.35) }, group);
    svg('rect', { x: r.x + b.left, y: r.y + b.top, width: Math.max(0, r.width - b.left - b.right), height: Math.max(0, r.height - b.top - b.bottom), fill: rgba(st.palette.padding, 0.35) }, group);
    svg('rect', { x: r.x + b.left + p.left, y: r.y + b.top + p.top, width: Math.max(0, r.width - b.left - b.right - p.left - p.right), height: Math.max(0, r.height - b.top - b.bottom - p.top - p.bottom), fill: rgba(st.palette.content, 0.35) }, group);
    svg('rect', { x: r.x, y: r.y, width: r.width, height: r.height, fill: 'none', stroke: color || st.palette.guide, 'stroke-width': 1.5 }, group);
    const text = el.localName + (el.id ? '#' + el.id : '') + '  ' + round(r.width) + ' × ' + round(r.height);
    const l = label(group, 0, 0, text, { mono: true });
    l.g.setAttribute('transform', 'translate(' + round(r.x) + ',' + round(Math.max(window.scrollY, r.y - 22)) + ')');
  };

  // ---------- scene (host state) ----------
  const groupFor = (anchor, kind) => st.groups[(anchor === 'viewport' ? 'view' : 'doc') + kind];
  const drawRuler = (ruler) => {
    const group = groupFor(ruler.anchor, 'Rulers');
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
  const drawShape = (shape, into) => {
    const group = into || groupFor(shape.anchor, 'Drawings');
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
        l.g.setAttribute('transform', 'translate(' + round(cursor) + ',' + round(y - 22) + ')');
      }
    } else if (shape.kind === 'line' || shape.kind === 'arrow') {
      svg('line', { x1: geo.x1, y1: geo.y1, x2: geo.x2, y2: geo.y2, stroke: color, 'stroke-width': width, 'stroke-linecap': 'round' }, g);
      if (shape.kind === 'arrow') arrowHead(g, geo.x1, geo.y1, geo.x2, geo.y2, color, width);
      if (shape.label) {
        const l = label(g, 0, 0, shape.label, { bg: color });
        l.g.setAttribute('transform', 'translate(' + round((geo.x1 + geo.x2) / 2 - l.width / 2) + ',' + round((geo.y1 + geo.y2) / 2 - 24) + ')');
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
    for (const name of ['docRulers', 'docDrawings', 'viewRulers', 'viewDrawings']) clear(st.groups[name]);
    st.items = [];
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
    for (const shape of scene.shapes || []) {
      if (shape.geometry.type === 'element') st.items.push(shape);
      if (!drawShape(shape)) missing.push(shape.id);
    }
    listen();
    return { rendered: { rulers: (scene.rulers || []).length, shapes: (scene.shapes || []).length - missing.length }, missing };
  };
  const redrawElementShapes = () => {
    if (!st.items.length) return;
    clear(st.groups.docDrawings);
    for (const shape of st.scene.shapes || []) if (shape.anchor !== 'viewport') drawShape(shape);
  };
  const redrawMarks = () => {
    if (!st.marks.length) return;
    clear(st.groups.docMarks);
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
    draw(st.groups.docMarks);
    listen();
  };
  const clearMarks = () => { st.marks = []; if (st.groups.docMarks) clear(st.groups.docMarks); listen(); };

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
        svg('rect', { x: r.x, y: r.y, width: r.width, height: r.height, fill: rgba(st.palette.annotation, 0.12), stroke: st.palette.annotation, 'stroke-width': 2 }, group);
        const l = label(group, 0, 0, String(item.index), { bg: st.palette.annotation });
        l.g.setAttribute('transform', 'translate(' + round(r.x) + ',' + round(Math.max(0, r.y - 20)) + ')');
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
        const a = resolve(o.from), b = resolve(o.to);
        const rectOf = (r) => r.point ? { x: r.point.x + window.scrollX, y: r.point.y + window.scrollY, width: 0, height: 0 } : toDoc(viewRect(r.el));
        return { from: rectOf(a), to: rectOf(b), fromElement: a.point ? null : describe(a.el), toElement: b.point ? null : describe(b.el) };
      }
      case 'drawMeasure': {
        st.palette = o.palette;
        const segments = o.segments, from = o.from, to = o.to;
        addMark((g) => {
          for (const r of [from, to]) if (r.width > 0 && r.height > 0) svg('rect', { x: r.x, y: r.y, width: r.width, height: r.height, fill: 'none', stroke: st.palette.guide, 'stroke-width': 1, 'stroke-dasharray': '4 3' }, g);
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
  Object.defineProperty(api, 'host', { get: () => st.host });
  try {
    Object.defineProperty(window, '__nautazCanopy', { value: api, configurable: true, enumerable: false, writable: false });
  } catch (_) {
    window.__nautazCanopy = api;
  }
  return api;
})
