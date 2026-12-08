//! Spec 043-A (R02): the engine side of review group sync. The host (`HostEngine`) owns the
//! groups and decides who follows whom (`nautaz_protocol::group`); this module only reads a
//! member's top document (navigation, committed URL, scroll and an anchor) and scrolls a
//! target to follow. Top document, or its dominant inner scroll container when the document
//! itself does not scroll (an SPA shell); iframes are not synced.
//! No activity, no evidence, no DOM mutation (only `scrollTo` on the synced scroller).

use super::{CommandError, Engine, run_probe, unix_time_ms};
use cef::ImplBrowser;
use nautaz_protocol::{
    ANCHOR_MAX_ID_CHARS, DOMINANT_SCROLLER_FRACTION, ScrollAnchor, ScrollApply, ScrollCandidate,
    ScrollSample, pick_scroll_container, scroll_target_top,
};
use nautaz_runtime::{ScrollFollow, SyncSample};
use serde_json::Value;
use std::time::Duration;

const SYNC_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Shared by the three probes: the document scroller and, when the document itself does
/// not scroll, the vertical scroll containers around the viewport center (an SPA shell's
/// `main`), innermost first. Which one is synced is decided in Rust
/// (`pick_scroll_container`); the target finds the same list again by the same walk.
const SCROLLER_HELPERS: &str = r#"
const docRoot = document.scrollingElement || document.documentElement;
const vw = window.innerWidth || docRoot.clientWidth;
const vh = window.innerHeight || docRoot.clientHeight;
const docScrolls = docRoot.scrollHeight - docRoot.clientHeight > 1;
const scrollers = () => {
  const list = [];
  if (docScrolls) return list;
  let el = document.elementFromPoint(vw / 2, vh / 2);
  for (; el && el !== document.body && el !== document.documentElement; el = el.parentElement) {
    const overflowY = getComputedStyle(el).overflowY;
    if (overflowY !== 'auto' && overflowY !== 'scroll' && overflowY !== 'overlay') continue;
    const r = el.getBoundingClientRect();
    const w = Math.max(0, Math.min(r.right, vw) - Math.max(r.left, 0));
    const h = Math.max(0, Math.min(r.bottom, vh) - Math.max(r.top, 0));
    list.push({ el, scrollHeight: el.scrollHeight, clientHeight: el.clientHeight,
      visible: (w * h) / Math.max(1, vw * vh) });
    if (list.length >= 8) break;
  }
  return list;
};
const dominant = (c) => c.scrollHeight - c.clientHeight > 1 && c.visible >= __DOMINANT__;
"#;

/// Scroll state of the document (and of the dominant-looking containers) plus the anchor
/// of each: the element with a stable, unique `id` closest to the scroller's top edge
/// (its offset is its distance from that edge).
const SAMPLE_BODY: &str = r#"
const maxId = __MAX_ID__;
const anchorIn = (container) => {
  const box = container ? container.getBoundingClientRect() : null;
  const topEdge = box ? box.top : 0;
  const bottomEdge = box ? Math.min(box.bottom, vh) : vh;
  let anchor = null;
  let best = Infinity;
  const candidates = (container || document).querySelectorAll('[id]');
  const limit = Math.min(candidates.length, 3000);
  for (let i = 0; i < limit; i++) {
    const el = candidates[i];
    const id = el.id;
    if (!id || id.length > maxId || /\d{4,}/.test(id) || el.closest('nautaz-canopy')) continue;
    const rect = el.getBoundingClientRect();
    if (rect.height <= 0 || rect.bottom <= topEdge || rect.top >= bottomEdge) continue;
    const distance = Math.abs(rect.top - topEdge);
    if (distance >= best) continue;
    const selector = '#' + ((window.CSS && CSS.escape) ? CSS.escape(id) : id);
    let unique = false;
    try { unique = document.querySelectorAll(selector).length === 1; } catch (_) {}
    if (!unique) continue;
    best = distance;
    anchor = { selector, offset: rect.top - topEdge };
  }
  return anchor;
};
send({
  top: docRoot.scrollTop,
  scrollHeight: docRoot.scrollHeight,
  clientHeight: docRoot.clientHeight,
  anchor: docScrolls ? anchorIn(null) : null,
  candidates: scrollers().map((c) => ({
    scrollHeight: c.scrollHeight, clientHeight: c.clientHeight, visible: c.visible,
    top: c.el.scrollTop, anchor: dominant(c) ? anchorIn(c.el) : null
  }))
});
"#;

/// Where the anchor sits in the target's scroller content, and each scroller's range.
const MEASURE_BODY: &str = r#"
const selector = __SELECTOR__;
const anchorTopIn = (container) => {
  if (!selector) return null;
  try {
    const found = document.querySelectorAll(selector);
    if (found.length !== 1) return null;
    if (container && !container.contains(found[0])) return null;
    const rect = found[0].getBoundingClientRect();
    if (rect.height <= 0 && rect.width <= 0) return null;
    return container
      ? rect.top - container.getBoundingClientRect().top + container.scrollTop
      : rect.top + docRoot.scrollTop;
  } catch (_) { return null; }
};
send({
  anchorTop: anchorTopIn(null),
  scrollHeight: docRoot.scrollHeight,
  clientHeight: docRoot.clientHeight,
  candidates: scrollers().map((c) => ({
    scrollHeight: c.scrollHeight, clientHeight: c.clientHeight, visible: c.visible,
    anchorTop: dominant(c) ? anchorTopIn(c.el) : null
  }))
});
"#;

const SCROLL_BODY: &str = r#"
const index = __INDEX__;
const list = index >= 0 ? scrollers() : [];
if (index >= 0 && index < list.length) {
  list[index].el.scrollTo({ left: list[index].el.scrollLeft, top: __TOP__, behavior: 'instant' });
  send({ top: list[index].el.scrollTop, container: true });
} else {
  window.scrollTo({ left: window.scrollX, top: __TOP__, behavior: 'instant' });
  send({ top: docRoot.scrollTop, container: false });
}
"#;

fn probe_body(body: &str) -> String {
    let helpers = SCROLLER_HELPERS.replace("__DOMINANT__", &DOMINANT_SCROLLER_FRACTION.to_string());
    format!("{helpers}{body}")
}

/// The candidates of a probe reply, as the pure picker reads them.
fn candidates(value: &Value) -> Vec<(ScrollCandidate, Value)> {
    value
        .get("candidates")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    (
                        ScrollCandidate {
                            scroll_height: number(item, "scrollHeight"),
                            client_height: number(item, "clientHeight"),
                            visible: number(item, "visible"),
                        },
                        item.clone(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The scroller a probe reply describes: its reading (document or the dominant container)
/// and the container's index for the scroll step (`-1` = document).
fn scroller(value: &Value) -> (Value, i64) {
    let found = candidates(value);
    let list: Vec<ScrollCandidate> = found.iter().map(|(c, _)| *c).collect();
    match pick_scroll_container(
        number(value, "scrollHeight"),
        number(value, "clientHeight"),
        &list,
    ) {
        Some(index) => (found[index].1.clone(), index as i64),
        None => (value.clone(), -1),
    }
}

fn number(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

impl Engine {
    pub(super) fn group_sync_sample(
        &mut self,
        space: &str,
        scroll: bool,
    ) -> Result<SyncSample, CommandError> {
        let page = self.pages.get(space).ok_or("Unknown space")?;
        let (navigation_id, url) = {
            let surface = page.shared.lock().unwrap();
            (surface.state.navigation_id, surface.state.url.clone())
        };
        let scroll = if scroll {
            let frame = page.browser.main_frame().ok_or("Missing frame")?;
            let body =
                probe_body(&SAMPLE_BODY.replace("__MAX_ID__", &ANCHOR_MAX_ID_CHARS.to_string()));
            let read = run_probe(&page.shared, &frame, &body, SYNC_PROBE_TIMEOUT)?;
            let (value, _) = scroller(&read);
            let anchor = value
                .get("anchor")
                .filter(|anchor| !anchor.is_null())
                .and_then(|anchor| serde_json::from_value::<ScrollAnchor>(anchor.clone()).ok());
            Some(ScrollSample {
                navigation_id,
                top: number(&value, "top"),
                scroll_height: number(&value, "scrollHeight"),
                client_height: number(&value, "clientHeight"),
                anchor,
            })
        } else {
            None
        };
        Ok(SyncSample {
            navigation_id,
            url,
            scroll,
        })
    }

    pub(super) fn group_scroll_follow(
        &mut self,
        apply: &ScrollApply,
    ) -> Result<ScrollFollow, CommandError> {
        let page = self.pages.get(&apply.target).ok_or("Unknown space")?;
        let navigation_id = {
            let mut surface = page.shared.lock().unwrap();
            // A member held by a lease is never moved by the group.
            surface.state.check_lease(None, unix_time_ms())?;
            surface.state.navigation_id
        };
        if let Err(reason) = apply.check(navigation_id, apply.group_generation) {
            return Ok(ScrollFollow::Discarded(reason));
        }
        let frame = page.browser.main_frame().ok_or("Missing frame")?;
        let selector = apply
            .anchor
            .as_ref()
            .map(|anchor| serde_json::to_string(&anchor.selector).unwrap())
            .unwrap_or_else(|| "null".into());
        let read = run_probe(
            &page.shared,
            &frame,
            &probe_body(&MEASURE_BODY.replace("__SELECTOR__", &selector)),
            SYNC_PROBE_TIMEOUT,
        )?;
        let (measured, index) = scroller(&read);
        let (top, method) = scroll_target_top(
            measured.get("anchorTop").and_then(Value::as_f64),
            apply.anchor.as_ref(),
            apply.fraction,
            number(&measured, "scrollHeight"),
            number(&measured, "clientHeight"),
        );
        // The page may have navigated while measuring.
        if page.shared.lock().unwrap().state.navigation_id != navigation_id {
            return Ok(ScrollFollow::Discarded(
                nautaz_protocol::ScrollDiscard::NavigationChanged,
            ));
        }
        let scrolled = run_probe(
            &page.shared,
            &frame,
            &probe_body(
                &SCROLL_BODY
                    .replace("__TOP__", &format!("{top:.1}"))
                    .replace("__INDEX__", &index.to_string()),
            ),
            SYNC_PROBE_TIMEOUT,
        )?;
        Ok(ScrollFollow::Applied {
            top: number(&scrolled, "top"),
            method,
        })
    }
}
