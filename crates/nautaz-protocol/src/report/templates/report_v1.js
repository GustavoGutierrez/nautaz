(function () {
  "use strict";
  var byId = function (id) { return document.getElementById(id); };
  var filters = { space: byId("f-space"), severity: byId("f-severity"), type: byId("f-type") };
  var rows = document.querySelectorAll("[data-filterable]");
  function apply() {
    var shown = 0;
    for (var i = 0; i < rows.length; i++) {
      var row = rows[i], visible = true;
      for (var key in filters) {
        var value = filters[key] ? filters[key].value : "";
        if (value && row.getAttribute("data-" + key) !== value) { visible = false; }
      }
      row.hidden = !visible;
      if (visible) { shown++; }
    }
    var count = byId("f-count");
    if (count) { count.textContent = String(shown); }
  }
  for (var key in filters) {
    if (filters[key]) { filters[key].addEventListener("change", apply); }
  }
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
})();
