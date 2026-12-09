//! Spec 015: `canopy` command — injects the Canopy runtime into the page, keeps the
//! overlay state per space on the host and renders it after every change or navigation.
//!
//! The page only renders: every state change goes through `CanopyState` (pure, tested in
//! `nautaz-protocol`), so overlays survive navigation when opted in, layers coexist and a
//! re-created document gets the same scene back.

use super::devtools::{DEVTOOLS_ID_BASE, DevTools};
use super::find::scan_dom;
use super::{
    CommandError, Engine, FIRST_FRAME_TIMEOUT, Page, Phase, check_ref, probe_error,
    require_top_level_ref, run_probe, unix_time_ms, wait_capture_frame, wait_first_frame,
};
use cef::{ImplBrowser, ImplBrowserHost};
use nautaz_protocol::{
    AlignElement, CanopyEffect, CanopyElements, CanopyPalette, CanopyQuery, CanopyRect,
    CanopyRequest, CanopyRgba, CanopyState, CanopyTarget, CanopyTool, Command, FindElementsQuery,
    FontFaceInfo, PaletteSample, SnapshotMode, TechFingerprint, align_assertion, align_finding,
    align_pairs, canopy_capability, collapse_style, compare_canopy, contrast_report,
    detect_technologies, font_match_report_for_text, font_request, frame_pixel, measure_rects,
    palette_summary, parse_face_stretch, parse_face_style, parse_face_weight, parse_unicode_range,
    redact_url, summarize_breakpoints,
};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::time::Duration;

const RUNTIME: &str = include_str!("../canopy_runtime.js");

/// Probe body: install (or reuse) the runtime of this document, hand it the probe helpers
/// and run one op. Options are one JSON literal (page or agent strings are never spliced
/// into the script source).
const CANOPY_BODY: &str = r#"
const C = (() => {
  const existing = window.__nautazCanopy;
  if (existing && existing.v === __CANOPY_VERSION__) return existing;
  if (existing && existing.destroy) { try { existing.destroy(); } catch (_) {} }
  return (__CANOPY_RUNTIME__)(window, document, __CANOPY_VERSION__);
})();
C.h = { resolveRef, refFor, info, frameOffset, styleOf, isVisible, isRendered, deepRoots, deepHit, roleOf, nameOf, isSensitiveField };
send(C.run(__CANOPY_OPTIONS__));
"#;

#[path = "canopy_agents.rs"]
mod agents;

const CANOPY_PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// Host-side Canopy state of one space.
#[derive(Default)]
pub struct CanopySpace {
    pub state: CanopyState,
    /// `navigationId` whose document the state belongs to (pruned on change).
    seen_navigation: Option<u64>,
    /// The scene was rendered into the current document at least once.
    rendered: bool,
    /// Bumped on every scene change; the runtime re-renders when it holds another one.
    scene_version: u64,
    devtools_ids: i32,
    /// Spec 049 R05: reads kept with `save` (dropped with the space).
    checks: nautaz_protocol::SavedChecks,
    /// Spec 049 R08: identity of the last reference image handed to the runtime.
    reference_key: u64,
}

fn hex(rgb: nautaz_protocol::Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb.r, rgb.g, rgb.b)
}

/// Default overlay colors: brand tokens (`nautaz_theme::CANOPY_OVERLAY`).
pub fn canopy_palette() -> CanopyPalette {
    let o = theme::CANOPY_OVERLAY;
    CanopyPalette {
        guide: hex(o.guide),
        measure: hex(o.measure),
        margin: hex(o.margin),
        padding: hex(o.padding),
        content: hex(o.content),
        annotation: hex(o.annotation),
        label_background: hex(o.label_background),
        label_text: hex(o.label_text),
    }
}

fn canopy_error(value: &Value) -> Option<CommandError> {
    let message = value.get("error")?.as_str().unwrap_or("canopy error");
    if message.starts_with("OUT_OF_VIEWPORT") {
        return Some(CommandError::new("OUT_OF_VIEWPORT", message));
    }
    probe_error(value)
}

fn run_canopy_probe(page: &Page, options: Value) -> Result<Value, CommandError> {
    let frame = page.browser.main_frame().ok_or("Missing frame")?;
    let body = CANOPY_BODY
        .replace("__CANOPY_RUNTIME__", RUNTIME.trim().trim_end_matches(';'))
        .replace(
            "__CANOPY_VERSION__",
            &nautaz_protocol::CANOPY_RUNTIME_VERSION.to_string(),
        )
        .replace(
            "__CANOPY_OPTIONS__",
            &serde_json::to_string(&options).expect("options serialize"),
        );
    let value = run_probe(&page.shared, &frame, &body, CANOPY_PROBE_TIMEOUT)?;
    if let Some(error) = canopy_error(&value) {
        return Err(error);
    }
    Ok(value)
}

fn color(value: &Value) -> Option<CanopyRgba> {
    let items: Vec<f64> = value.as_array()?.iter().filter_map(Value::as_f64).collect();
    CanopyRgba::from_array(&items)
}

/// Replace raw `[r,g,b,a]` arrays by hex/rgb/hsl reports and add WCAG contrast.
fn color_reports(element: &mut Value) {
    let colors = element["colors"].clone();
    let report = |key: &str| color(&colors[key]).map(CanopyRgba::report);
    let font_px = element["fontPx"].as_f64().unwrap_or(16.0);
    let weight = element["fontWeight"].as_f64().unwrap_or(400.0);
    let contrast = match (
        color(&colors["text"]),
        color(&colors["effectiveBackground"]),
    ) {
        (Some(text), Some(background)) => {
            let mut report = contrast_report(text, background, font_px, weight);
            if element["backgroundUncertain"] == json!(true) {
                report["uncertain"] = json!("background image behind the text");
            }
            report
        }
        _ => Value::Null,
    };
    element["colors"] = json!({
        "text": report("text"),
        "background": report("background"),
        "effectiveBackground": report("effectiveBackground"),
        "border": report("border"),
    });
    element["contrast"] = contrast;
    if let Some(object) = element.as_object_mut() {
        object.remove("fontPx");
        object.remove("fontWeight");
        object.remove("backgroundUncertain");
    }
}

fn target_json(target: &CanopyTarget) -> Value {
    target.to_json()
}

fn rect(value: &Value) -> CanopyRect {
    serde_json::from_value(value.clone()).unwrap_or_default()
}

/// The fonts Chromium actually used to render the runtime's `fontTarget`.
fn platform_fonts(page: &Page, first_id: i32) -> Result<Value, String> {
    let mut tools = DevTools::open(&page.browser, first_id)?;
    let group = "nautaz-canopy-font";
    let result = (|| {
        tools.call("DOM.getDocument", json!({"depth": 0}))?;
        let evaluated = tools.call(
            "Runtime.evaluate",
            json!({
                "expression": "window.__nautazCanopy && window.__nautazCanopy.fontTarget",
                "objectGroup": group,
                "returnByValue": false,
            }),
        )?;
        let object_id = evaluated["result"]["objectId"]
            .as_str()
            .ok_or("the font target is gone")?
            .to_string();
        let node = tools.call("DOM.requestNode", json!({"objectId": object_id}))?;
        let node_id = node["nodeId"]
            .as_i64()
            .filter(|id| *id > 0)
            .ok_or("DOM.requestNode returned no node")?;
        tools.call("CSS.enable", json!({}))?;
        let fonts = tools.call("CSS.getPlatformFontsForNode", json!({"nodeId": node_id}))?;
        Ok(fonts["fonts"].clone())
    })();
    let _ = tools.call("Runtime.releaseObjectGroup", json!({"objectGroup": group}));
    let _ = tools.call("CSS.disable", json!({}));
    let _ = tools.call("DOM.disable", json!({}));
    result
}

/// Spec 041 R2: a font `src` for the report: sensitive query values redacted like other
/// URLs; `data:` URLs reduced to their media type.
fn font_src(value: &str) -> String {
    if let Some(rest) = value.strip_prefix("data:") {
        let media = rest.split([';', ',']).next().unwrap_or("");
        return format!("data:{media},…");
    }
    let redacted = redact_url(value);
    if redacted.chars().count() > 300 {
        format!("{}…", redacted.chars().take(300).collect::<String>())
    } else {
        redacted
    }
}

/// Spec 041 R2: `font.matching` from the runtime's face candidates and computed style.
fn font_matching(font: &Value) -> Value {
    let text = |key: &str| font[key].as_str().unwrap_or("").to_string();
    let request = font_request(&text("weight"), &text("style"), &text("stretch"));
    let faces: Vec<FontFaceInfo> = font["faceCandidates"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|face| {
                    Some(FontFaceInfo {
                        weight: parse_face_weight(face["weight"].as_str().unwrap_or("normal"))?,
                        slope: parse_face_style(face["style"].as_str().unwrap_or("normal"))?,
                        stretch: parse_face_stretch(face["stretch"].as_str().unwrap_or("normal"))?,
                        src: face["src"].as_str().map(font_src),
                        status: face["status"].as_str().map(str::to_string),
                        unicode_range: face["unicodeRange"].as_str().and_then(parse_unicode_range),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let allowed = |key: &str| font["synthesis"][key].as_str() != Some("none");
    let text: Vec<u32> = font["textCodePoints"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|cp| cp.as_u64().and_then(|cp| u32::try_from(cp).ok()))
                .take(512)
                .collect()
        })
        .unwrap_or_default();
    font_match_report_for_text(
        font["matchFamily"].as_str(),
        request,
        &faces,
        &text,
        allowed("weight"),
        allowed("style"),
    )
}

/// Spec 041 R1: force `state` on the runtime's style targets (`count` of them) with
/// DevTools `CSS.forcePseudoState`, run `read`, and clear the forced state again on every
/// path (success, read error, partial forcing). Returns the read and how many nodes were
/// forced.
fn with_forced_state(
    page: &Page,
    count: usize,
    state: &str,
    read: impl FnOnce() -> Result<Value, CommandError>,
    settle: impl FnOnce() -> Option<Value>,
) -> Result<(Value, usize, Option<Value>), CommandError> {
    let mut tools = DevTools::open_shared(&page.browser)
        .map_err(|error| CommandError::new("DEVTOOLS_UNAVAILABLE", error))?;
    let group = "nautaz-canopy-style";
    let mut forced: Vec<i64> = Vec::new();
    let forcing = (|| -> Result<(), String> {
        tools.call("DOM.getDocument", json!({"depth": 0}))?;
        tools.call("CSS.enable", json!({}))?;
        for index in 0..count {
            let evaluated = tools.call(
                "Runtime.evaluate",
                json!({
                    "expression": format!("window.__nautazCanopy.styleTargets[{index}]"),
                    "objectGroup": group,
                    "returnByValue": false,
                }),
            )?;
            let Some(object_id) = evaluated["result"]["objectId"].as_str() else {
                continue;
            };
            let node = tools.call("DOM.requestNode", json!({"objectId": object_id}))?;
            let Some(node_id) = node["nodeId"].as_i64().filter(|id| *id > 0) else {
                continue;
            };
            tools.call(
                "CSS.forcePseudoState",
                json!({"nodeId": node_id, "forcedPseudoClasses": [state]}),
            )?;
            forced.push(node_id);
        }
        Ok(())
    })();
    let result = match forcing {
        Ok(()) => read(),
        Err(error) => Err(CommandError::new(
            "DEVTOOLS_UNAVAILABLE",
            format!("could not force :{state}: {error}"),
        )),
    };
    // Never leave a forced state behind: clear every node that was forced, then disable
    // the agents (disabling CSS also drops forced states in Chromium).
    for node_id in &forced {
        let _ = tools.call(
            "CSS.forcePseudoState",
            json!({"nodeId": node_id, "forcedPseudoClasses": []}),
        );
    }
    // Then finish the transitions back to the normal style while nothing is forced.
    let settled = if forced.is_empty() { None } else { settle() };
    let _ = tools.call("Runtime.releaseObjectGroup", json!({"objectGroup": group}));
    let _ = tools.call("CSS.disable", json!({}));
    let _ = tools.call("DOM.disable", json!({}));
    result.map(|value| (value, forced.len(), settled))
}

impl Engine {
    /// Spec 015: layers currently drawing something in `space` (empty when unknown). Cheap:
    /// host state only, no probe; the desktop chrome reads it every frame.
    pub fn canopy_active(&self, space: &str) -> Vec<CanopyTool> {
        self.canopy
            .get(space)
            .map(|entry| entry.state.active())
            .unwrap_or_default()
    }

    pub(super) fn canopy_capabilities(mut capabilities: Value) -> Value {
        if let Some(commands) = capabilities["commands"].as_array_mut() {
            commands.push(json!("canopy"));
        }
        capabilities["canopy"] = canopy_capability();
        capabilities
    }

    fn canopy_entry(&mut self, space: &str) -> &mut CanopySpace {
        let navigation = self
            .pages
            .get(space)
            .map(|page| page.shared.lock().unwrap().state.navigation_id);
        self.canopy
            .entry(space.to_string())
            .or_insert_with(|| CanopySpace {
                seen_navigation: navigation,
                ..CanopySpace::default()
            })
    }

    /// Options sent with every probe: the current scene (when there is one), so a document
    /// that lost the runtime gets it back before any op runs.
    fn canopy_options(&mut self, space: &str, mut options: Value) -> Value {
        let palette = canopy_palette();
        let entry = self.canopy_entry(space);
        options["palette"] = json!(palette);
        if !entry.state.is_idle() || entry.rendered {
            options["scene"] = entry.state.scene(&palette);
            options["sceneVersion"] = json!(entry.scene_version);
        }
        options
    }

    fn canopy_probe(&mut self, space: &str, options: Value) -> Result<Value, CommandError> {
        let options = self.canopy_options(space, options);
        let page = self.pages.get(space).ok_or("Unknown space")?;
        run_canopy_probe(page, options)
    }

    fn frame_generation(&self, space: &str) -> u64 {
        self.pages
            .get(space)
            .map_or(0, |page| page.shared.lock().unwrap().frame.generation)
    }

    /// After an overlay change, wait (bounded) for a frame painted with it, so the next
    /// `screenshot`/`record` frame shows what the result describes. Best effort.
    /// Spec 016: `baseline` is the generation before the change; `FrameSettle` already wants
    /// a newer one (passing `baseline + 1` waited for two paints, and a static page repaints
    /// once, so `screenshot hideOverlays` timed out after 3 s and draws waited 1 s).
    fn settle_overlay_frame(&self, space: &str, baseline: u64) {
        let Some(page) = self.pages.get(space) else {
            return;
        };
        if let Some(host) = page.browser.host() {
            host.invalidate(cef::PaintElementType::VIEW);
        }
        let _ = wait_capture_frame(page, baseline, Duration::from_millis(1000));
    }

    /// A probe that changes what the page shows (marks, laser), then a settled frame.
    fn canopy_draw_probe(&mut self, space: &str, options: Value) -> Result<Value, CommandError> {
        let baseline = self.frame_generation(space);
        let value = self.canopy_probe(space, options)?;
        self.settle_overlay_frame(space, baseline);
        Ok(value)
    }

    fn canopy_render(&mut self, space: &str) -> Result<Value, CommandError> {
        let palette = canopy_palette();
        let entry = self.canopy_entry(space);
        entry.scene_version += 1;
        let scene = entry.state.scene(&palette);
        let version = entry.scene_version;
        let baseline = self.frame_generation(space);
        let page = self.pages.get(space).ok_or("Unknown space")?;
        let result = run_canopy_probe(
            page,
            json!({"op":"render","scene":scene,"sceneVersion":version,"palette":palette}),
        )?;
        self.canopy_entry(space).rendered = true;
        self.settle_overlay_frame(space, baseline);
        Ok(result)
    }

    /// Prune the state of a space whose document changed (navigation).
    fn canopy_follow_navigation(&mut self, space: &str) {
        let Some(navigation) = self
            .pages
            .get(space)
            .map(|page| page.shared.lock().unwrap().state.navigation_id)
        else {
            return;
        };
        if let Some(entry) = self.canopy.get_mut(space)
            && entry.seen_navigation != Some(navigation)
        {
            entry.state.on_navigation();
            entry.seen_navigation = Some(navigation);
            entry.rendered = false;
        }
    }

    /// Spec 015: after a navigation finishes, re-render the persisted scene in the new
    /// document (tool layers, persisted rulers/shapes). Called from `tick`.
    pub(super) fn canopy_tick(&mut self) {
        let due: Vec<String> = self
            .canopy
            .iter()
            .filter_map(|(space, entry)| {
                let page = self.pages.get(space)?;
                let state = &page.shared.lock().unwrap().state;
                (entry.seen_navigation != Some(state.navigation_id) && state.phase == Phase::Loaded)
                    .then(|| space.clone())
            })
            .collect();
        for space in due {
            self.canopy_follow_navigation(&space);
            if !self.canopy_entry(&space).state.needs_replay() {
                continue;
            }
            if self.canopy_entry(&space).state.breakpoints_on()
                && let Ok(media) = self.canopy_probe(&space, json!({"op":"media"}))
            {
                let lines = breakpoint_lines(&media);
                self.canopy_entry(&space).state.set_breakpoint_lines(lines);
            }
            if let Err(error) = self.canopy_render(&space) {
                eprintln!(
                    "nautaz canopy: replay after navigation failed: {}",
                    error.message
                );
            }
        }
    }

    /// Spec 015: `screenshot` with `hideOverlays:true` — hide the overlay, wait for a frame
    /// painted without it, capture, show it again.
    pub(super) fn screenshot_without_overlays(
        &mut self,
        command: Command,
    ) -> Result<Value, CommandError> {
        let Command::Screenshot { space, .. } = &command else {
            unreachable!("screenshot dispatch")
        };
        let space = space.clone();
        let shown = self.canopy.get(&space).is_some_and(|entry| entry.rendered);
        if !shown {
            return self.execute_inner(without_hide(command));
        }
        let baseline = self.hide_overlays(&space)?;
        let result = (|| {
            let page = self.pages.get(&space).ok_or("Unknown space")?;
            wait_capture_frame(page, baseline, Duration::from_millis(3000))?;
            self.execute_inner(without_hide(command))
        })();
        let _ = self.canopy_draw_probe(&space, json!({"op":"show"}));
        result.map(|mut value| {
            value["overlaysHidden"] = json!(true);
            value
        })
    }

    /// Spec 023: run `work` with the Canopy overlays of `space` hidden (when shown) so a
    /// visual assertion compares the page, not the overlay. Returns whether they were.
    pub(super) fn with_overlays_hidden<T>(
        &mut self,
        space: &str,
        work: impl FnOnce(&mut Self) -> Result<T, CommandError>,
    ) -> Result<(T, bool), CommandError> {
        let shown = self.canopy.get(space).is_some_and(|entry| entry.rendered);
        if !shown {
            return work(self).map(|value| (value, false));
        }
        let baseline = self.hide_overlays(space)?;
        if let Some(page) = self.pages.get(space) {
            let _ = wait_capture_frame(page, baseline, Duration::from_millis(3000));
        }
        let result = work(self);
        let _ = self.canopy_draw_probe(space, json!({"op":"show"}));
        result.map(|value| (value, true))
    }

    fn hide_overlays(&mut self, space: &str) -> Result<u64, CommandError> {
        let baseline = self
            .pages
            .get(space)
            .map_or(0, |page| page.shared.lock().unwrap().frame.generation);
        self.canopy_probe(space, json!({"op":"hide"}))?;
        // A static page may not repaint on its own: ask for the frame without the overlay.
        if let Some(host) = self.pages.get(space).and_then(|page| page.browser.host()) {
            host.invalidate(cef::PaintElementType::VIEW);
        }
        Ok(baseline)
    }

    pub(super) fn execute_canopy(&mut self, query: CanopyQuery) -> Result<Value, CommandError> {
        self.execute_canopy_inner(query).map_err(agents::with_hint)
    }

    fn execute_canopy_inner(&mut self, query: CanopyQuery) -> Result<Value, CommandError> {
        let space = query.space.clone();
        let request = query.parse()?;
        if let CanopyRequest::Compare { spaces, .. } = request {
            return self.canopy_compare(&query, spaces);
        }
        {
            let page = self.pages.get(&space).ok_or("Unknown space")?;
            if request.is_mutating() {
                page.shared
                    .lock()
                    .unwrap()
                    .state
                    .check_lease(query.lease.as_deref(), unix_time_ms())?;
            }
            for target in request_targets(&request) {
                if let Some(reference) = target.reference() {
                    require_top_level_ref(reference, "canopy")?;
                    let revision = match target {
                        CanopyTarget::Ref { revision, .. } => *revision,
                        _ => None,
                    };
                    check_ref(page, reference, revision)?;
                }
            }
            for (reference, revision) in element_refs(&request) {
                require_top_level_ref(reference, "canopy")?;
                check_ref(page, reference, revision)?;
            }
            if let CanopyRequest::DrawAdd(spec) = &request
                && let Some(reference) = &spec.reference
            {
                require_top_level_ref(reference, "canopy")?;
            }
            if let CanopyRequest::AnnotateAdd { items, .. } = &request {
                for item in items {
                    if let CanopyTarget::Ref {
                        reference,
                        revision,
                    } = &item.target
                    {
                        require_top_level_ref(reference, "canopy")?;
                        check_ref(page, reference, *revision)?;
                    }
                }
            }
        }
        // Spec 049 R06: role/name/text targets become the ref of their one visible match.
        let request = self.canopy_resolve(&space, request)?;
        self.canopy_follow_navigation(&space);
        let palette = canopy_palette();
        let applied = {
            let entry = self.canopy_entry(&space);
            entry.state.apply(&request, &palette)?
        };
        let mut result = match applied {
            Some(effect) => self.canopy_effect(&space, &request, effect)?,
            None => self.canopy_page_request(&space, &request)?,
        };
        // Spec 043 R06: an alignment with a tolerance is also a structured finding with
        // the re-runnable check; `assert:true` turns an out-of-tolerance result into
        // `EXPECT_FAILED` (a missing side already failed above with `NO_MATCH`).
        if let CanopyRequest::Align { assert, .. } = &request {
            let page = self.pages.get(&space).ok_or("Unknown space")?;
            let profile = super::audit::viewport_profile(page);
            if let Some((finding, check)) = align_finding(&space, profile, &query, &result["align"])
            {
                result["finding"] = json!(finding);
                if let Some(check) = check {
                    result["proposedCheck"] = check;
                } else {
                    result["proposedCheckNote"] =
                        json!("refs are ephemeral: pass selector, text or role (+ name)");
                }
            }
            if *assert {
                align_assertion(&result["align"]).map_err(|error| {
                    let mut details = error.details.clone().unwrap_or(Value::Null);
                    details["finding"] = result["finding"].clone();
                    error.with_details(details)
                })?;
            }
        }
        // Spec 043 R06 (043-C): a style read with `expect` is an assertion; one without
        // proposes the check that freezes the values it read.
        if let CanopyRequest::Style { .. } = &request {
            match &query.expect {
                Some(expected) => nautaz_protocol::style_assertion(expected, &result)?,
                None => {
                    if let Some(check) = nautaz_protocol::style_check(&query, &result) {
                        result["proposedCheck"] = check;
                    }
                }
            }
        }
        self.canopy_finish(&query, &mut result)?;
        if let Some(object) = result.as_object_mut() {
            object.insert("action".into(), json!(query.action));
            object.insert(
                "active".into(),
                json!(
                    self.canopy_active(&space)
                        .iter()
                        .map(|t| t.as_str())
                        .collect::<Vec<_>>()
                ),
            );
        }
        Ok(result)
    }

    /// Spec 043 R03: run one `style`/`align` read in each space (base first) and diff
    /// them. Read-only; every space answers on its own (`ok`, `notFound`, `ambiguous` with
    /// the matches, or `error`).
    fn canopy_compare(
        &mut self,
        query: &CanopyQuery,
        spaces: Vec<String>,
    ) -> Result<Value, CommandError> {
        for space in &spaces {
            if !self.pages.contains_key(space) {
                return Err(CommandError::new(
                    "UNKNOWN_SPACE",
                    format!("compare: unknown space {space:?}"),
                ));
            }
        }
        let read = query.read.clone().unwrap_or_default();
        let mut results = Vec::new();
        let mut profiles = Vec::new();
        for space in &spaces {
            let result = self.execute_canopy(query.compare_read_query(space));
            let page = self.pages.get(space).ok_or("Unknown space")?;
            profiles.push(super::audit::viewport_profile(page));
            results.push((space.clone(), result));
        }
        let mut report = compare_canopy(&read, &results);
        if let Some(entries) = report["spaces"].as_array_mut() {
            for (entry, profile) in entries.iter_mut().zip(profiles) {
                entry["viewport"] = json!(profile);
            }
        }
        report["action"] = json!("compare");
        Ok(report)
    }

    fn canopy_effect(
        &mut self,
        space: &str,
        request: &CanopyRequest,
        effect: CanopyEffect,
    ) -> Result<Value, CommandError> {
        let mut result = effect.result;
        let needs_page = effect.render
            && (self.canopy_entry(space).rendered || !self.canopy_entry(space).state.is_idle());
        if effect.clear_marks {
            self.canopy_draw_probe(space, json!({"op":"clearMarks"}))?;
        }
        if needs_page {
            let rendered = self.canopy_render(space)?;
            let missing = rendered["missing"].clone();
            if let CanopyRequest::DrawAdd(_) = request
                && let Some(id) = result["shape"]["id"].as_str().map(str::to_string)
                && missing
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|m| m.as_str() == Some(id.as_str())))
            {
                result["resolved"] = json!(false);
                result["note"] = json!(
                    "the selector matches nothing in this document yet; the shape stays and is drawn when it matches"
                );
            }
            if missing.as_array().is_some_and(|m| !m.is_empty()) {
                result["unresolvedShapes"] = missing;
            }
        }
        Ok(result)
    }

    fn canopy_page_request(
        &mut self,
        space: &str,
        request: &CanopyRequest,
    ) -> Result<Value, CommandError> {
        match request {
            CanopyRequest::Inspect { target, highlight } => {
                let options =
                    json!({"op":"inspect","target":target_json(target),"highlight":highlight});
                let value = if *highlight {
                    self.canopy_draw_probe(space, options)?
                } else {
                    self.canopy_probe(space, options)?
                };
                if *highlight {
                    self.canopy_entry(space).state.note_marks();
                }
                let mut element = value["element"].clone();
                color_reports(&mut element);
                Ok(json!({"element": element}))
            }
            CanopyRequest::Measure { from, to, draw } => {
                let value = self.canopy_probe(
                    space,
                    json!({"op":"rects","from":target_json(from),"to":target_json(to)}),
                )?;
                let (a, b) = (rect(&value["from"]), rect(&value["to"]));
                let mut measurement = measure_rects(a, b);
                if *draw {
                    self.canopy_draw_probe(
                        space,
                        json!({"op":"drawMeasure","segments":measurement["segments"],"from":value["from"],"to":value["to"]}),
                    )?;
                    self.canopy_entry(space).state.note_marks();
                }
                measurement["fromElement"] = value["fromElement"].clone();
                measurement["toElement"] = value["toElement"].clone();
                if !value["toBox"].is_null() {
                    measurement["toBox"] = value["toBox"].clone();
                }
                measurement["coordinates"] = json!("document");
                Ok(json!({"measure": measurement}))
            }
            CanopyRequest::Color {
                target,
                include_overlays,
            } => self.canopy_color(space, target, *include_overlays),
            CanopyRequest::Font { target } => {
                let value =
                    self.canopy_probe(space, json!({"op":"font","target":target_json(target)}))?;
                let mut font = value["font"].clone();
                if let Some(rgba) = color(&font["colorRgba"]) {
                    font["colorHex"] = json!(rgba.hex());
                }
                if let Some(object) = font.as_object_mut() {
                    object.remove("colorRgba");
                }
                let first_id = {
                    let entry = self.canopy_entry(space);
                    entry.devtools_ids += 100;
                    DEVTOOLS_ID_BASE + entry.devtools_ids
                };
                let page = self.pages.get(space).ok_or("Unknown space")?;
                match platform_fonts(page, first_id) {
                    Ok(fonts) => {
                        font["rendered"] = fonts;
                        font["renderedSource"] = json!("DevTools CSS.getPlatformFontsForNode");
                    }
                    Err(error) => {
                        font["rendered"] = Value::Null;
                        font["renderedError"] = json!(error);
                    }
                }
                font["renderedNote"] = json!(
                    "rendered = the platform font name from the font file; for a variable font it is the default instance name (e.g. Thin), not the weight in use: see matching"
                );
                font["matching"] = font_matching(&font);
                // Font URLs are page data: sensitive query values redacted like other URLs.
                if let Some(faces) = font["fontFaces"].as_array_mut() {
                    for face in faces {
                        if let Some(urls) = face["urls"].as_array_mut() {
                            for url in urls {
                                *url = json!(font_src(url.as_str().unwrap_or_default()));
                            }
                        }
                    }
                }
                if let Some(urls) = font["preloads"].as_array_mut() {
                    for url in urls {
                        *url = json!(font_src(url.as_str().unwrap_or_default()));
                    }
                }
                if let Some(object) = font.as_object_mut() {
                    object.remove("faceCandidates");
                    object.remove("matchFamily");
                    object.remove("textCodePoints");
                }
                Ok(json!({"font": font}))
            }
            CanopyRequest::CssGrid { target } => {
                let value =
                    self.canopy_probe(space, json!({"op":"cssGrid","target":target_json(target)}))?;
                Ok(json!({"cssGrid": value["cssGrid"]}))
            }
            CanopyRequest::Xray {
                on: true,
                max_elements,
            } => {
                self.canopy_entry(space).state.set_xray(*max_elements);
                let value =
                    self.canopy_probe(space, json!({"op":"xray","maxElements":max_elements}))?;
                self.canopy_render(space)?;
                Ok(
                    json!({"xray": {"on": true, "maxElements": max_elements}, "summary": value["summary"]}),
                )
            }
            CanopyRequest::Find {
                query,
                limit,
                highlight,
                frames,
            } => {
                // Spec 030 R5: the core `find` decides what matches (same roles, same name
                // rule as `find`/`expect`); Canopy numbers, describes and highlights.
                let refs = {
                    let page = self.pages.get(space).ok_or("Unknown space")?;
                    let core = FindElementsQuery {
                        space: space.to_string(),
                        locator: query.core_locator(),
                        mode: SnapshotMode::Dom,
                        limit: 1,
                        include_hidden: true,
                        as_var: None,
                    };
                    let (matches, scan_truncated, _) = scan_dom(page, &core, *frames)?;
                    json!({
                        "refs": matches.into_iter().map(|found| found.reference).collect::<Vec<_>>(),
                        "scanTruncated": scan_truncated,
                    })
                };
                let options = json!({"op":"find","limit":limit,"highlight":highlight,"frames":frames,
                                     "refs":refs["refs"],"scanTruncated":refs["scanTruncated"]});
                let value = if *highlight {
                    self.canopy_draw_probe(space, options)?
                } else {
                    self.canopy_probe(space, options)?
                };
                if *highlight && value["total"].as_u64().unwrap_or(0) > 0 {
                    self.canopy_entry(space).state.note_marks();
                }
                Ok(json!({
                    "matches": value["matches"],
                    "total": value["total"],
                    "truncated": value["truncated"],
                    "limit": limit,
                    "coordinates": "rect: document, viewport: viewport",
                }))
            }
            CanopyRequest::Breakpoints { draw } => {
                let media = self.canopy_probe(space, json!({"op":"media"}))?;
                let summary = breakpoint_summary(&media);
                if *draw {
                    let lines = breakpoint_lines(&media);
                    self.canopy_entry(space).state.set_breakpoint_lines(lines);
                    self.canopy_render(space)?;
                }
                Ok(json!({"breakpoints": summary, "drawn": draw}))
            }
            CanopyRequest::Viewport => {
                let mut value = self.canopy_probe(space, json!({"op":"viewport"}))?;
                let summary = breakpoint_summary(&value["media"]);
                if let Some(object) = value.as_object_mut() {
                    object.remove("media");
                }
                value["breakpoint"] = summary["current"].clone();
                value["breakpointCount"] =
                    json!(summary["breakpoints"].as_array().map_or(0, Vec::len));
                Ok(json!({"viewport": value}))
            }
            CanopyRequest::Page { palette, limit } => {
                let value = self.canopy_probe(space, json!({"op":"page","palette":palette}))?;
                let fingerprint: TechFingerprint =
                    serde_json::from_value(value["fingerprint"].clone()).unwrap_or_default();
                let samples: Vec<PaletteSample> =
                    serde_json::from_value(value["samples"].clone()).unwrap_or_default();
                let mut result = json!({
                    "title": value["title"],
                    "lang": value["lang"],
                    "technologies": detect_technologies(&fingerprint),
                    "technologiesNote": "heuristic: script/link URLs, head markup, globals and meta generator",
                    "meta": "use the meta command for SEO and head details",
                });
                if *palette {
                    result["palette"] = palette_summary(&samples, *limit as usize);
                }
                Ok(result)
            }
            CanopyRequest::Laser { x, y, duration_ms } => self.canopy_draw_probe(
                space,
                json!({"op":"laser","x":x,"y":y,"durationMs":duration_ms}),
            ),
            CanopyRequest::Style {
                elements,
                properties,
                pseudo,
                state,
                limit,
            } => {
                let (targets, total, scan_truncated) =
                    self.canopy_element_targets(space, elements, true)?;
                let strict = matches!(elements, CanopyElements::Ref { .. });
                let prepared = self.canopy_probe(
                    space,
                    json!({"op":"styleTargets","targets":targets,"limit":limit,"strict":strict}),
                )?;
                let count = prepared["count"].as_u64().unwrap_or(0) as usize;
                let read_options = self.canopy_options(
                    space,
                    json!({"op":"styleRead","properties":properties.longhands,"pseudo":pseudo,"settle":state.is_some()}),
                );
                let settle_options = self.canopy_options(space, json!({"op":"styleSettle"}));
                let page = self.pages.get(space).ok_or("Unknown space")?;
                let outcome = match state {
                    Some(state) if count > 0 => with_forced_state(
                        page,
                        count,
                        state,
                        || run_canopy_probe(page, read_options),
                        || run_canopy_probe(page, settle_options).ok(),
                    ),
                    _ => run_canopy_probe(page, read_options).map(|value| (value, 0, None)),
                };
                let _ = run_canopy_probe(page, json!({"op":"styleClear"}));
                let (value, forced, settled_after) = outcome?;
                let matches: Vec<Value> = value["matches"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|mut found| {
                        let values: serde_json::Map<String, Value> =
                            serde_json::from_value(found["values"].clone()).unwrap_or_default();
                        found["values"] =
                            Value::Object(collapse_style(&properties.requested, &values));
                        found
                    })
                    .collect();
                let mut result = json!({
                    "matches": matches,
                    "total": total,
                    "truncated": total > matches.len() || scan_truncated,
                    "limit": limit,
                    "properties": properties.requested,
                    "pseudo": pseudo,
                    "coordinates": "rect: document",
                });
                if let Some(state) = state {
                    result["state"] = json!({
                        "forced": state,
                        "nodes": forced,
                        "restored": true,
                        "via": "DevTools CSS.forcePseudoState, cleared after the read",
                        // End-state values: the transitions the forced state started are
                        // finished before the read, and the ones back are finished after.
                        "transitions": "finished",
                        "transitionsFinished": value["settled"]["transitions"].as_u64().unwrap_or(0),
                        "transitionsFinishedAfter": settled_after
                            .as_ref()
                            .and_then(|s| s["transitions"].as_u64())
                            .unwrap_or(0),
                        "runningAnimations": value["settled"]["animations"].as_u64().unwrap_or(0),
                    });
                }
                Ok(result)
            }
            CanopyRequest::Align {
                from,
                to,
                axis,
                mode,
                tolerance,
                limit,
                ..
            } => {
                let mut sides = Vec::new();
                for elements in [from, to] {
                    let (targets, _, _) = self.canopy_element_targets(space, elements, false)?;
                    let value = if targets.is_empty() {
                        json!({"rects": []})
                    } else {
                        self.canopy_probe(space, json!({"op":"rectsOf","targets":targets}))?
                    };
                    let side: Vec<AlignElement> = value["rects"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .iter()
                        .map(|item| AlignElement {
                            reference: item["ref"].as_str().map(str::to_string),
                            rect: rect(&item["rect"]),
                        })
                        .collect();
                    sides.push(side);
                }
                let align = align_pairs(
                    &sides[0],
                    &sides[1],
                    *axis,
                    *mode,
                    *tolerance,
                    *limit as usize,
                )?;
                Ok(json!({"align": align}))
            }
            CanopyRequest::Xray { .. } => unreachable!("xray off is state-only"),
            CanopyRequest::Diagnose { .. } => self.canopy_diagnose(space, request),
            CanopyRequest::Spacing { .. } => self.canopy_spacing(space, request),
            CanopyRequest::Cascade { target, properties } => {
                self.canopy_cascade(space, target, properties)
            }
            CanopyRequest::Reference {
                file,
                overlay,
                opacity,
                threshold,
                limit,
                draw,
            } => self.canopy_reference(space, file, *overlay, *opacity, *threshold, *limit, *draw),
            other => Err(CommandError::new(
                "UNSUPPORTED_ACTION",
                format!("canopy request {other:?} has no page step"),
            )),
        }
    }

    /// Spec 041: the `{ref, revision}` targets of an element set. A query runs the core
    /// `find` probe (shadow roots and same-origin iframes included, Canopy's substring name
    /// rule); `include_hidden:false` keeps visible elements only. Returns the targets, the
    /// total and whether the scan stopped at its cap.
    fn canopy_element_targets(
        &mut self,
        space: &str,
        elements: &CanopyElements,
        include_hidden: bool,
    ) -> Result<(Vec<Value>, usize, bool), CommandError> {
        match elements {
            CanopyElements::Ref {
                reference,
                revision,
            } => Ok((
                vec![json!({"ref": reference, "revision": revision})],
                1,
                false,
            )),
            CanopyElements::Query(query) => {
                let page = self.pages.get(space).ok_or("Unknown space")?;
                let core = FindElementsQuery {
                    space: space.to_string(),
                    locator: query.core_locator(),
                    mode: SnapshotMode::Dom,
                    limit: 1,
                    include_hidden: true,
                    as_var: None,
                };
                let (matches, truncated, _) = scan_dom(page, &core, true)?;
                let targets: Vec<Value> = matches
                    .into_iter()
                    .filter(|found| include_hidden || found.visible)
                    .map(|found| json!({"ref": found.reference}))
                    .collect();
                let total = targets.len();
                Ok((targets, total, truncated))
            }
        }
    }

    fn canopy_color(
        &mut self,
        space: &str,
        target: &CanopyTarget,
        include_overlays: bool,
    ) -> Result<Value, CommandError> {
        {
            let page = self.pages.get(space).ok_or("Unknown space")?;
            wait_first_frame(page, FIRST_FRAME_TIMEOUT);
        }
        let probe = self.canopy_probe(
            space,
            json!({"op":"colorProbe","target":target_json(target)}),
        )?;
        let hide = !include_overlays && probe["overlaysShown"] == json!(true);
        if hide {
            let baseline = self.hide_overlays(space)?;
            let page = self.pages.get(space).ok_or("Unknown space")?;
            let waited = wait_capture_frame(page, baseline, Duration::from_millis(3000));
            if let Err(error) = waited {
                let _ = self.canopy_draw_probe(space, json!({"op":"show"}));
                return Err(error);
            }
        }
        let sampled = {
            let page = self.pages.get(space).ok_or("Unknown space")?;
            let surface = page.shared.lock().unwrap();
            let frame = &surface.frame;
            let x = probe["point"]["x"].as_f64().unwrap_or(-1.0);
            let y = probe["point"]["y"].as_f64().unwrap_or(-1.0);
            let css_w = probe["cssViewport"]["width"].as_f64().unwrap_or(0.0);
            let css_h = probe["cssViewport"]["height"].as_f64().unwrap_or(0.0);
            frame_pixel(frame.width, frame.height, css_w, css_h, x, y).map(|(px, py)| {
                let index = ((py * frame.width + px) * 4) as usize;
                let bgra = &frame.bgra[index..index + 4];
                (
                    CanopyRgba {
                        r: bgra[2] as f64,
                        g: bgra[1] as f64,
                        b: bgra[0] as f64,
                        a: 1.0,
                    },
                    px,
                    py,
                    frame.generation,
                )
            })
        };
        if hide {
            let _ = self.canopy_draw_probe(space, json!({"op":"show"}));
        }
        let Some((rendered, px, py, generation)) = sampled else {
            return Err(CommandError::new(
                "OUT_OF_VIEWPORT",
                "the point is outside the painted frame",
            ));
        };
        let mut element = json!({
            "colors": probe["colors"], "fontPx": probe["fontPx"], "fontWeight": probe["fontWeight"],
            "backgroundUncertain": probe["backgroundUncertain"],
        });
        color_reports(&mut element);
        Ok(json!({
            "color": {
                "rendered": rendered.report(),
                "source": "OSR frame pixel (what Chromium painted)",
                "point": probe["point"],
                "devicePixel": {"x": px, "y": py},
                "frameGeneration": generation,
                "overlaysHidden": hide,
                "element": probe["element"],
                "css": probe["css"],
                "cssColors": element["colors"],
                "contrast": element["contrast"],
            }
        }))
    }
}

fn without_hide(command: Command) -> Command {
    match command {
        Command::Screenshot {
            space,
            mode,
            reference,
            revision,
            clip,
            cursor,
            format,
            min_generation,
            ..
        } => Command::Screenshot {
            space,
            mode,
            reference,
            revision,
            clip,
            cursor,
            format,
            min_generation,
            hide_overlays: false,
        },
        other => other,
    }
}

fn request_targets(request: &CanopyRequest) -> Vec<&CanopyTarget> {
    match request {
        CanopyRequest::Inspect { target, .. }
        | CanopyRequest::Color { target, .. }
        | CanopyRequest::Font { target }
        | CanopyRequest::CssGrid { target }
        | CanopyRequest::Cascade { target, .. } => vec![target],
        CanopyRequest::Measure { from, to, .. } => vec![from, to],
        _ => Vec::new(),
    }
}

/// Spec 041: refs named directly by `style`/`align` (checked like other Canopy refs).
fn element_refs(request: &CanopyRequest) -> Vec<(&str, Option<u64>)> {
    match request {
        CanopyRequest::Style { elements, .. }
        | CanopyRequest::Diagnose { elements, .. }
        | CanopyRequest::Spacing { elements, .. } => elements.reference().into_iter().collect(),
        CanopyRequest::Align { from, to, .. } => {
            from.reference().into_iter().chain(to.reference()).collect()
        }
        _ => Vec::new(),
    }
}

fn media_conditions(media: &Value) -> Vec<String> {
    media["conditions"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|c| c.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn breakpoint_summary(media: &Value) -> Value {
    let mut summary = summarize_breakpoints(
        &media_conditions(media),
        media["rootPx"].as_f64().unwrap_or(16.0),
        media["width"].as_f64().unwrap_or(0.0),
        media["unreadable"].as_u64().unwrap_or(0) as u32,
    );
    summary["note"] = json!(
        "media queries of readable stylesheets; cross-origin stylesheets without CORS cannot be read"
    );
    summary
}

fn breakpoint_lines(media: &Value) -> Vec<f64> {
    breakpoint_summary(media)["breakpoints"]
        .as_array()
        .map(|items| items.iter().filter_map(|b| b["px"].as_f64()).collect())
        .unwrap_or_default()
}
