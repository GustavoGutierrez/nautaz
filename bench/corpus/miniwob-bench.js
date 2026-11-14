// Nautaz benchmark bootstrap for the vendored MiniWoB++ tasks. NOT part of MiniWoB++.
// `bench/server.py` injects it before </body> of /miniwob/miniwob/*.html; the vendored files
// are served byte-for-byte otherwise. It does what the MiniWoB++ Python environment does on
// reset: seed Math.random (seedrandom ships in core.js), set the episode time limit and start
// the episode without the "START" sync cover. It also reports the core's own reward
// (WOB_RAW_REWARD_GLOBAL / WOB_REWARD_GLOBAL / WOB_REWARD_REASON) to the local server, out of
// band, so the success check uses MiniWoB's reward and never a re-implementation.
//
// Query parameters: seed (default "1"), maxTime in ms (default 120000; MiniWoB's default is
// 10000, which a CLI process per call plus a screenshot per step can exceed), countdown
// ("1" keeps MiniWoB's 1 s countdown display; default "0" stops the display only).
(function () {
  var params = new URLSearchParams(location.search);
  var seed = params.get('seed') || '1';
  var maxTime = parseInt(params.get('maxTime') || '120000', 10);
  var originalEnd = core.endEpisode;
  core.endEpisode = function () {
    var active = core.EP_TIMER !== null;
    originalEnd.apply(this, arguments);
    if (!active) return;
    var value = JSON.stringify({
      raw: WOB_RAW_REWARD_GLOBAL,
      reward: WOB_REWARD_GLOBAL,
      reason: WOB_REWARD_REASON || null,
      done: WOB_DONE_GLOBAL
    });
    fetch('/report?tag=miniwob&value=' + encodeURIComponent(value));
  };
  var countdown = params.get('countdown') === '1';
  window.addEventListener('load', function () {
    setTimeout(function () {
      Math.seedrandom('nautaz-bench-' + seed);
      core.EPISODE_MAX_TIME = maxTime;
      core.startEpisodeReal();
      // The 1 s "Time left" countdown rewrites the DOM every second, which invalidates every
      // snapshot ref (gap G1). countdown=0 (bench default) stops only that display; the
      // episode timeout itself (core.EP_TIMER) keeps running.
      if (!countdown) core.clearTimer();
      // The utterance is what the MiniWoB++ environment hands the agent on reset.
      fetch('/report?tag=miniwob-utterance&value=' + encodeURIComponent(core.getUtterance()));
      document.body.setAttribute('data-bench-ready', '1');
    }, 0);
  });
})();
