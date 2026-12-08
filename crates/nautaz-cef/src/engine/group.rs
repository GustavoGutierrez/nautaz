//! Spec 043-A (R02): the engine side of review group sync. The host (`HostEngine`) owns the
//! groups and decides who follows whom (`nautaz_protocol::group`); this module only reads a
//! member's top document (navigation, committed URL, scroll and an anchor) and scrolls a
//! target to follow. Top document only: iframes and inner scroll containers are not synced.
//! No activity, no evidence, no DOM mutation (only `window.scrollTo`).

use super::{CommandError, Engine, run_probe, unix_time_ms};
use cef::ImplBrowser;
use nautaz_protocol::{
    ANCHOR_MAX_ID_CHARS, ScrollAnchor, ScrollApply, ScrollSample, scroll_target_top,
};
use nautaz_runtime::{ScrollFollow, SyncSample};
use serde_json::Value;
use std::time::Duration;

const SYNC_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Scroll state of the top document plus the anchor: the element with a stable, unique
/// `id` closest to the top of the viewport (its offset is its distance from that top).
const SAMPLE_BODY: &str = r#"
const root = document.scrollingElement || document.documentElement;
const maxId = __MAX_ID__;
const viewport = root.clientHeight || window.innerHeight;
let anchor = null;
let best = Infinity;
const candidates = document.querySelectorAll('[id]');
const limit = Math.min(candidates.length, 3000);
for (let i = 0; i < limit; i++) {
  const el = candidates[i];
  const id = el.id;
  if (!id || id.length > maxId || /\d{4,}/.test(id) || el.closest('nautaz-canopy')) continue;
  const rect = el.getBoundingClientRect();
  if (rect.height <= 0 || rect.bottom <= 0 || rect.top >= viewport) continue;
  const distance = Math.abs(rect.top);
  if (distance >= best) continue;
  const selector = '#' + ((window.CSS && CSS.escape) ? CSS.escape(id) : id);
  let unique = false;
  try { unique = document.querySelectorAll(selector).length === 1; } catch (_) {}
  if (!unique) continue;
  best = distance;
  anchor = { selector, offset: rect.top };
}
send({
  top: root.scrollTop,
  scrollHeight: root.scrollHeight,
  clientHeight: root.clientHeight,
  anchor
});
"#;

/// Where the anchor sits in the target's document, and the target's scroll range.
const MEASURE_BODY: &str = r#"
const root = document.scrollingElement || document.documentElement;
const selector = __SELECTOR__;
let anchorTop = null;
if (selector) {
  try {
    const found = document.querySelectorAll(selector);
    if (found.length === 1) {
      const rect = found[0].getBoundingClientRect();
      if (rect.height > 0 || rect.width > 0) anchorTop = rect.top + root.scrollTop;
    }
  } catch (_) {}
}
send({ anchorTop, scrollHeight: root.scrollHeight, clientHeight: root.clientHeight });
"#;

const SCROLL_BODY: &str = r#"
const root = document.scrollingElement || document.documentElement;
window.scrollTo({ left: window.scrollX, top: __TOP__, behavior: 'instant' });
send({ top: root.scrollTop });
"#;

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
            let body = SAMPLE_BODY.replace("__MAX_ID__", &ANCHOR_MAX_ID_CHARS.to_string());
            let value = run_probe(&page.shared, &frame, &body, SYNC_PROBE_TIMEOUT)?;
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
        let measured = run_probe(
            &page.shared,
            &frame,
            &MEASURE_BODY.replace("__SELECTOR__", &selector),
            SYNC_PROBE_TIMEOUT,
        )?;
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
            &SCROLL_BODY.replace("__TOP__", &format!("{top:.1}")),
            SYNC_PROBE_TIMEOUT,
        )?;
        Ok(ScrollFollow::Applied {
            top: number(&scrolled, "top"),
            method,
        })
    }
}
