(function () {
  "use strict";
  var byId = function (id) { return document.getElementById(id); };
  var filters = { space: byId("f-space"), severity: byId("f-severity"), type: byId("f-type") };
  var search = byId("f-text");
  var rows = document.querySelectorAll("[data-filterable]");
  function apply() {
    var shown = 0;
    var needle = search ? search.value.trim().toLowerCase() : "";
    for (var i = 0; i < rows.length; i++) {
      var row = rows[i], visible = true;
      for (var key in filters) {
        var value = filters[key] ? filters[key].value : "";
        if (value && row.getAttribute("data-" + key) !== value) { visible = false; }
      }
      // Spec 044-C: free-text search over the row (URL, message, step…).
      if (visible && needle && row.textContent.toLowerCase().indexOf(needle) < 0) { visible = false; }
      row.hidden = !visible;
      if (visible) { shown++; }
    }
    var count = byId("f-count");
    if (count) { count.textContent = String(shown); }
  }
  for (var key in filters) {
    if (filters[key]) { filters[key].addEventListener("change", apply); }
  }
  if (search) { search.addEventListener("input", apply); }
  var current = -1;
  function go(delta) {
    var steps = document.querySelectorAll("tr.step");
    var visible = [];
    for (var i = 0; i < steps.length; i++) { if (!steps[i].hidden) { visible.push(steps[i]); } }
    if (!visible.length) { return; }
    for (var j = 0; j < steps.length; j++) { steps[j].classList.remove("current"); }
    current = Math.max(0, Math.min(visible.length - 1, current + delta));
    var row = visible[current];
    row.classList.add("current");
    row.scrollIntoView({ block: "center" });
    row.focus({ preventScroll: true });
  }
  var prev = byId("nav-prev"), next = byId("nav-next");
  if (prev) { prev.addEventListener("click", function () { go(-1); }); }
  if (next) { next.addEventListener("click", function () { go(1); }); }
  apply();


  // Spec 050 (D3): Copy buttons copy the text of their target (the generated .spec.ts).
  var copies = document.querySelectorAll("button.copy");
  for (var c = 0; c < copies.length; c++) {
    copies[c].addEventListener("click", function (event) {
      var button = event.currentTarget;
      var source = byId(button.getAttribute("data-copy"));
      if (!source) { return; }
      var label = button.textContent;
      var done = function () {
        button.textContent = button.getAttribute("data-done");
        setTimeout(function () { button.textContent = label; }, 2000);
      };
      var fallback = function () {
        var range = document.createRange();
        range.selectNodeContents(source);
        var selection = window.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
        try { if (document.execCommand("copy")) { done(); } } catch (e) { /* selected: copy by hand */ }
      };
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(source.textContent).then(done, fallback);
      } else {
        fallback();
      }
    });
  }

  // Spec 044-B: replay of the recorded session. Only moves through what the page already
  // holds (events, frame images and the step blocks); it never fetches, navigates or runs
  // anything, and page content is text.
  var stage = byId("rp");
  if (!stage) { return; }
  var items = stage.querySelectorAll("#rp-events li");
  var img = byId("rp-img"), caption = byId("rp-caption"), scrub = byId("rp-scrub");
  var beforeImg = byId("rp-before-img"), beforeCaption = byId("rp-before-caption");
  var timeOut = byId("rp-time"), pos = byId("rp-pos"), play = byId("rp-play");
  var speed = byId("rp-speed"), list = byId("rp-events"), pageNote = byId("rp-page-note");
  var tabs = stage.querySelectorAll("[role=tab]");
  var regions = { page: "data-page", network: "data-net", console: "data-con" };
  var end = Number(stage.getAttribute("data-end")) || 0;
  var es = document.documentElement.lang === "es";
  var clock = 0, index = -1, timer = null;
  function seconds(ms) {
    var text = (ms / 1000).toFixed(1) + " s";
    return es ? text.replace(".", ",") : text;
  }
  function frameSrc(id) {
    var shot = id ? document.querySelector("#att-" + id + " img") : null;
    return shot ? shot.getAttribute("src") : "";
  }
  function picture(image, label, id, text) {
    var src = frameSrc(id);
    if (src) {
      if (image.getAttribute("src") !== src) { image.setAttribute("src", src); }
      image.hidden = false;
      label.textContent = text;
    } else {
      image.hidden = true;
      label.textContent = label.getAttribute("data-none");
    }
  }
  // Spec 050 (V03): show the blocks this event names in each tab.
  function blocks(item) {
    for (var tab in regions) {
      var key = item.getAttribute(regions[tab]);
      var panel = byId("rp-panel-" + tab);
      var all = panel.querySelectorAll(".rp-block");
      for (var b = 0; b < all.length; b++) {
        all[b].hidden = all[b].getAttribute("data-key") !== key;
      }
    }
    var note = item.getAttribute("data-page-note");
    pageNote.textContent = note;
    pageNote.hidden = !note;
  }
  function show(i) {
    if (!items.length) { return; }
    i = Math.max(0, Math.min(items.length - 1, i));
    index = i;
    for (var k = 0; k < items.length; k++) {
      items[k].classList.toggle("rp-current", k === i);
      items[k].classList.toggle("rp-future", k > i);
      if (k === i) { items[k].setAttribute("aria-current", "step"); } else { items[k].removeAttribute("aria-current"); }
    }
    var item = items[i];
    picture(img, caption, item.getAttribute("data-frame"), item.getAttribute("data-caption"));
    picture(beforeImg, beforeCaption, item.getAttribute("data-before"), item.getAttribute("data-before-caption"));
    blocks(item);
    pos.textContent = (i + 1) + " / " + items.length;
    list.scrollTop = item.offsetTop - list.offsetTop - list.clientHeight / 2 + item.clientHeight / 2;
  }
  function at(ms) {
    var i = 0;
    for (var k = 0; k < items.length; k++) {
      if (Number(items[k].getAttribute("data-t")) <= ms) { i = k; } else { break; }
    }
    return i;
  }
  function seek(ms, follow) {
    clock = Math.max(0, Math.min(end, ms));
    scrub.value = String(clock);
    timeOut.textContent = seconds(clock) + " / " + seconds(end);
    var i = at(clock);
    if (i !== index || follow) { show(i); }
  }
  function stop() {
    if (timer) { clearInterval(timer); timer = null; }
    play.setAttribute("aria-pressed", "false");
    play.textContent = play.getAttribute("data-play");
  }
  function start() {
    if (clock >= end) { seek(0, true); }
    play.setAttribute("aria-pressed", "true");
    play.textContent = play.getAttribute("data-pause");
    timer = setInterval(function () {
      seek(clock + 100 * Number(speed.value || 1), false);
      if (clock >= end) { stop(); }
    }, 100);
  }
  function select(i) {
    stop();
    seek(Number(items[i].getAttribute("data-t")), true);
    show(i);
  }
  function step(delta) {
    select(Math.max(0, Math.min(items.length - 1, index + delta)));
  }
  // Spec 050 (V04): ← / → move to the previous / next step (events in between are skipped).
  function stepKind(delta) {
    for (var k = index + delta; k >= 0 && k < items.length; k += delta) {
      if (items[k].getAttribute("data-kind") === "step") { select(k); return; }
    }
  }
  function choose(tab) {
    for (var t = 0; t < tabs.length; t++) {
      var on = tabs[t] === tab;
      tabs[t].setAttribute("aria-selected", on ? "true" : "false");
      tabs[t].tabIndex = on ? 0 : -1;
      byId("rp-panel-" + tabs[t].getAttribute("data-tab")).hidden = !on;
    }
  }
  for (var t = 0; t < tabs.length; t++) {
    tabs[t].addEventListener("click", function (event) { choose(event.currentTarget); });
  }
  // A `#paso-N` link opens the report on that step. While the page is still parsing
  // `:target` is not set yet, so the fragment of the document URL comes first.
  function target() {
    var hash = document.URL.split("#")[1] || "";
    var link = (hash && byId(hash)) || document.querySelector(":target");
    var item = link && link.classList.contains("rp-link") ? link.parentNode : null;
    for (var k = 0; item && k < items.length; k++) {
      if (items[k] === item) { select(k); return true; }
    }
    return false;
  }
  play.addEventListener("click", function () { if (timer) { stop(); } else { start(); } });
  byId("rp-prev").addEventListener("click", function () { step(-1); });
  byId("rp-next").addEventListener("click", function () { step(1); });
  scrub.addEventListener("input", function () { stop(); seek(Number(scrub.value), false); });
  for (var e = 0; e < items.length; e++) {
    items[e].addEventListener("click", (function (k) {
      return function () { select(k); };
    })(e));
  }
  document.addEventListener("keydown", function (event) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) { return; }
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") { return; }
    var delta = event.key === "ArrowLeft" ? -1 : 1;
    var focus = event.target;
    if (focus.getAttribute && focus.getAttribute("role") === "tab") {
      var place = Array.prototype.indexOf.call(tabs, focus);
      var next = tabs[(place + delta + tabs.length) % tabs.length];
      choose(next);
      next.focus();
      event.preventDefault();
      return;
    }
    var tag = focus.tagName;
    if (tag === "INPUT" || tag === "SELECT" || tag === "TEXTAREA" || focus.isContentEditable) { return; }
    var section = byId("replay");
    if (focus !== document.body && !(section && section.contains(focus))) { return; }
    stepKind(delta);
    event.preventDefault();
  });
  window.addEventListener("hashchange", target);
  seek(0, true);
  target();
})();
