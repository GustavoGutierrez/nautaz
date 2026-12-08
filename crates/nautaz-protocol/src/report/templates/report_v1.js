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

  // Spec 044-B: replay of the recorded session. Only moves through what the page already
  // holds (events and frame images); it never fetches, navigates or runs anything.
  var stage = byId("rp");
  if (!stage) { return; }
  var items = stage.querySelectorAll("#rp-events li");
  var img = byId("rp-img"), caption = byId("rp-caption"), scrub = byId("rp-scrub");
  var timeOut = byId("rp-time"), pos = byId("rp-pos"), play = byId("rp-play");
  var speed = byId("rp-speed"), list = byId("rp-events");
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
    var src = frameSrc(item.getAttribute("data-frame"));
    if (src) {
      if (img.getAttribute("src") !== src) { img.setAttribute("src", src); }
      img.hidden = false;
      caption.textContent = item.getAttribute("data-caption");
    } else {
      img.hidden = true;
      caption.textContent = caption.getAttribute("data-none");
    }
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
  function step(delta) {
    stop();
    var i = Math.max(0, Math.min(items.length - 1, index + delta));
    seek(Number(items[i].getAttribute("data-t")), true);
    show(i);
  }
  play.addEventListener("click", function () { if (timer) { stop(); } else { start(); } });
  byId("rp-prev").addEventListener("click", function () { step(-1); });
  byId("rp-next").addEventListener("click", function () { step(1); });
  scrub.addEventListener("input", function () { stop(); seek(Number(scrub.value), false); });
  for (var e = 0; e < items.length; e++) {
    items[e].addEventListener("click", (function (k) {
      return function () { stop(); seek(Number(items[k].getAttribute("data-t")), true); show(k); };
    })(e));
  }
  seek(0, true);
})();
